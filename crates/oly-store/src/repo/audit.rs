//! `audit_log` (RNF-SEG-05, A-21; plan §7). Each row carries
//! `hash = HMAC-SHA-256(key, prev_hash ‖ JSON of its fields)`, so rewriting a
//! row and recomputing plain hashes is caught without the key. `key` is
//! derived by the caller from the master key (HKDF, info `oly/audit/v1`).
//! [`append`] runs in the transaction of the action it records: if it fails,
//! the action does not happen.

use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{Connection, OptionalExtension, Row, params};
use sha2::Sha256;

use super::{Page, bad_cursor, to_json};

/// `prev_hash` of the first record.
pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// A record to append. `kind` and `decision` are the stable names of the
/// schema; `detail` is redacted: sizes, hashes, exit code, never content.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewAuditRow {
    /// `agent:<id>`, `owner` or `app`.
    pub actor: String,
    pub agent_id: Option<String>,
    pub action: String,
    pub kind: String,
    pub resource: String,
    pub decision: String,
    pub reason: Option<String>,
    pub task_id: Option<String>,
    pub thread_id: Option<String>,
    pub detail: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AuditRow {
    pub seq: u32,
    pub at: String,
    pub actor: String,
    pub agent_id: Option<String>,
    pub action: String,
    pub kind: String,
    pub resource: String,
    pub decision: String,
    pub reason: Option<String>,
    pub task_id: Option<String>,
    pub thread_id: Option<String>,
    /// JSON text as stored (and MACed).
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AuditFilter {
    pub agent_id: Option<String>,
    /// UTC ISO-8601, inclusive.
    pub from: Option<String>,
    /// UTC ISO-8601, exclusive.
    pub to: Option<String>,
    /// Empty: every decision.
    pub decisions: Vec<String>,
    pub kind: Option<String>,
    /// Substring of the resource, taken literally.
    pub text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Integrity {
    pub ok: bool,
    pub checked: u32,
    pub first_bad_seq: Option<u32>,
    /// Records before this one were removed by the retention.
    pub pruned_before: Option<u32>,
}

const FIELDS: &str = "seq, at, actor, agent_id, action, kind, resource, decision, reason, task_id,
        thread_id, detail";

fn row(r: &Row) -> rusqlite::Result<AuditRow> {
    Ok(AuditRow {
        seq: r.get(0)?,
        at: r.get(1)?,
        actor: r.get(2)?,
        agent_id: r.get(3)?,
        action: r.get(4)?,
        kind: r.get(5)?,
        resource: r.get(6)?,
        decision: r.get(7)?,
        reason: r.get(8)?,
        task_id: r.get(9)?,
        thread_id: r.get(10)?,
        detail: r.get(11)?,
    })
}

/// Hex HMAC of `prev ‖ [seq, at, actor, …, detail]` (JSON array, v1: never reorder).
fn mac(key: &[u8; 32], prev: &str, a: &AuditRow) -> String {
    let fields = serde_json::to_vec(&(
        a.seq,
        &a.at,
        &a.actor,
        &a.agent_id,
        &a.action,
        &a.kind,
        &a.resource,
        &a.decision,
        &a.reason,
        &a.task_id,
        &a.thread_id,
        &a.detail,
    ))
    .expect("strings and numbers serialize");
    let mut m = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC takes any key length");
    m.update(prev.as_bytes());
    m.update(&fields);
    m.finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Appends a record after the newest one; returns its `seq`.
pub fn append(conn: &Connection, key: &[u8; 32], e: &NewAuditRow) -> rusqlite::Result<u32> {
    let (last, prev) = conn
        .query_row(
            "SELECT seq, hash FROM audit_log ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get::<_, u32>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
        .unwrap_or((0, GENESIS.to_owned()));
    let a = AuditRow {
        seq: last + 1,
        at: conn.query_row(concat!("SELECT ", now!()), [], |r| r.get(0))?,
        actor: e.actor.clone(),
        agent_id: e.agent_id.clone(),
        action: e.action.clone(),
        kind: e.kind.clone(),
        resource: e.resource.clone(),
        decision: e.decision.clone(),
        reason: e.reason.clone(),
        task_id: e.task_id.clone(),
        thread_id: e.thread_id.clone(),
        detail: e.detail.as_ref().map(to_json).transpose()?,
    };
    let hash = mac(key, &prev, &a);
    conn.execute(
        &[
            "INSERT INTO audit_log (",
            FIELDS,
            ", prev_hash, hash)
           VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        ]
        .concat(),
        params![
            a.seq,
            a.at,
            a.actor,
            a.agent_id,
            a.action,
            a.kind,
            a.resource,
            a.decision,
            a.reason,
            a.task_id,
            a.thread_id,
            a.detail,
            prev,
            hash
        ],
    )?;
    Ok(a.seq)
}

/// Newest first; cursor = `seq` of the last row of the previous page.
pub fn query(
    conn: &Connection,
    f: &AuditFilter,
    cursor: Option<&str>,
    limit: u32,
) -> rusqlite::Result<Page<AuditRow>> {
    let limit = super::page_limit(Some(limit));
    let before = match cursor {
        None => u32::MAX,
        Some(c) => c.parse::<u32>().map_err(|_| bad_cursor())?,
    };
    const REST: &str = " AND (?2 IS NULL OR at >= ?2) AND (?3 IS NULL OR at < ?3)
        AND (?4 IS NULL OR decision IN (SELECT value FROM json_each(?4)))
        AND (?5 IS NULL OR kind = ?5) AND (?6 IS NULL OR instr(resource, ?6) > 0)
        AND seq < ?7 ORDER BY seq DESC LIMIT ?8";
    // Two static statements so the agent filter can use `audit_by_agent`.
    let by_agent = if f.agent_id.is_some() {
        " WHERE agent_id = ?1"
    } else {
        " WHERE ?1 IS NULL"
    };
    let decisions = (!f.decisions.is_empty())
        .then(|| to_json(&f.decisions))
        .transpose()?;
    let mut items = conn
        .prepare_cached(&["SELECT ", FIELDS, " FROM audit_log", by_agent, REST].concat())?
        .query_map(
            params![
                f.agent_id,
                f.from,
                f.to,
                decisions,
                f.kind,
                f.text,
                before,
                limit + 1
            ],
            row,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let next_cursor = (items.len() > limit as usize).then(|| {
        items.truncate(limit as usize);
        items.last().map(|a| a.seq.to_string())
    });
    Ok(Page {
        items,
        next_cursor: next_cursor.flatten(),
    })
}

/// Walks the whole chain in `seq` order from the newest checkpoint (or the
/// genesis) and stops at the first record whose link or MAC is wrong.
pub fn verify(conn: &Connection, key: &[u8; 32]) -> rusqlite::Result<Integrity> {
    let checkpoint: Option<(u32, String)> = conn
        .query_row(
            "SELECT json_extract(detail, '$.through_seq'), json_extract(detail, '$.last_hash')
             FROM audit_log WHERE action = 'audit.checkpoint' ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let pruned_before = checkpoint.as_ref().map(|c| c.0 + 1);
    let mut prev = checkpoint.map_or_else(|| GENESIS.to_owned(), |c| c.1);
    let mut checked = 0;
    // One statement, one snapshot; rows stream, nothing is held in memory.
    let mut stmt = conn.prepare(
        &[
            "SELECT ",
            FIELDS,
            ", prev_hash, hash FROM audit_log ORDER BY seq",
        ]
        .concat(),
    )?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let a = row(r)?;
        let (prev_hash, hash): (String, String) = (r.get(12)?, r.get(13)?);
        checked += 1;
        if prev_hash != prev || mac(key, &prev, &a) != hash {
            return Ok(Integrity {
                ok: false,
                checked,
                first_bad_seq: Some(a.seq),
                pruned_before,
            });
        }
        prev = hash;
    }
    Ok(Integrity {
        ok: true,
        checked,
        first_bad_seq: None,
        pruned_before,
    })
}

/// Deletes the records older than `older_than` (UTC ISO-8601), never the
/// newest one, and appends an `audit.checkpoint` holding the last removed
/// `seq` and `hash`, where [`verify`] starts again. Returns how many were removed.
pub fn prune(conn: &Connection, key: &[u8; 32], older_than: &str) -> rusqlite::Result<u32> {
    let Some((through, last_hash)) = conn
        .query_row(
            "SELECT seq, hash FROM audit_log
             WHERE at < ?1 AND seq < (SELECT max(seq) FROM audit_log)
             ORDER BY seq DESC LIMIT 1",
            [older_than],
            |r| Ok((r.get::<_, u32>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    else {
        return Ok(0);
    };
    let removed = conn.execute("DELETE FROM audit_log WHERE seq <= ?1", [through])? as u32;
    append(
        conn,
        key,
        &NewAuditRow {
            actor: "app".into(),
            action: "audit.checkpoint".into(),
            kind: "checkpoint".into(),
            resource: "audit_log".into(),
            decision: "allow".into(),
            detail: Some(serde_json::json!({
                "through_seq": through,
                "last_hash": last_hash,
                "removed": removed,
            })),
            ..Default::default()
        },
    )?;
    Ok(removed)
}
