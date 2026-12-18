//! `audit_log` (RNF-SEG-05, A-21; plan §7). Each row carries
//! `hash = HMAC-SHA-256(key, prev_hash ‖ JSON of its fields)`, so rewriting a
//! row and recomputing plain hashes is caught without the key. `key` is
//! derived by the caller from the master key (HKDF, info `oly/audit/v1`).
//! [`append`] runs in the transaction of the action it records: if it fails,
//! the action does not happen.
//!
//! `seq` never repeats: the last `(seq, hash)` lives in `instance_meta`
//! (`audit_head`), so removing the newest rows breaks the next link. Someone
//! who can write the database can still drop the tail *and* that row; the core
//! therefore keeps the head ([`Integrity::head_seq`], [`Integrity::head_hash`])
//! outside the database, in the OS vault next to the master key, where the
//! agent does not reach, and passes it to [`verify`] as `anchor` (Atlas decision).

use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{Connection, OptionalExtension, Row, params};
use sha2::Sha256;

use super::{Page, bad_cursor, to_json};

/// `instance_meta` key holding `<seq>:<hash>` of the last appended record.
const HEAD_KEY: &str = "audit_head";
/// Shortest retention (C-26): `prune` refuses a newer cut.
pub const MIN_RETENTION_DAYS: u32 = 30;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Integrity {
    pub ok: bool,
    pub checked: u32,
    /// First record that is wrong or missing; the ones after it are not trustworthy.
    pub first_bad_seq: Option<u32>,
    /// Records before this one were removed by the retention.
    pub pruned_before: Option<u32>,
    /// Newest record in the table: the anchor the core keeps in the vault.
    pub head_seq: Option<u32>,
    pub head_hash: Option<String>,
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

/// Appends a record after the last one appended; returns its `seq`.
pub fn append(conn: &Connection, key: &[u8; 32], e: &NewAuditRow) -> rusqlite::Result<u32> {
    let at: String = conn.query_row(concat!("SELECT ", now!()), [], |r| r.get(0))?;
    append_at(conn, key, e, at)
}

/// [`append`] with a given time (tests build old records with it).
pub(crate) fn append_at(
    conn: &Connection,
    key: &[u8; 32],
    e: &NewAuditRow,
    at: String,
) -> rusqlite::Result<u32> {
    let (last, prev) = head(conn)?.unwrap_or((0, GENESIS.to_owned()));
    let a = AuditRow {
        seq: last + 1,
        at,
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
    super::instance::meta_set(conn, HEAD_KEY, &format!("{}:{hash}", a.seq))?;
    Ok(a.seq)
}

/// `(seq, hash)` of the last appended record: `instance_meta`, else the table.
fn head(conn: &Connection) -> rusqlite::Result<Option<(u32, String)>> {
    if let Some(v) = super::instance::meta_get(conn, HEAD_KEY)? {
        let parsed = v
            .split_once(':')
            .and_then(|(n, h)| Some((n.parse().ok()?, h.to_owned())));
        return parsed.map(Some).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                "audit_head".into(),
            )
        });
    }
    conn.query_row(
        "SELECT seq, hash FROM audit_log ORDER BY seq DESC LIMIT 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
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
    // The period becomes a `seq` range found through `audit_by_at` (one writer
    // stamps `at` as it appends, so `at` grows with `seq`).
    const REST: &str = " AND seq >= CASE WHEN ?2 IS NULL THEN 0
            ELSE COALESCE((SELECT seq FROM audit_log WHERE at >= ?2 ORDER BY at, seq LIMIT 1), 9223372036854775807) END
        AND seq < min(?7, CASE WHEN ?3 IS NULL THEN 9223372036854775807
            ELSE COALESCE((SELECT seq FROM audit_log WHERE at < ?3 ORDER BY at DESC, seq DESC LIMIT 1), 0) + 1 END)
        AND (?4 IS NULL OR decision IN (SELECT value FROM json_each(?4)))
        AND (?5 IS NULL OR kind = ?5) AND (?6 IS NULL OR instr(resource, ?6) > 0)
        ORDER BY seq DESC LIMIT ?8";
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
/// genesis) and stops at the first record whose `seq`, link or MAC is wrong.
/// The newest rows must reach the last appended one (`audit_head`) and, when
/// given, `anchor`: the `(head_seq, head_hash)` the core saved in the vault
/// after an earlier `verify` or `append`. That catches removing the tail, or
/// the whole table.
pub fn verify(
    conn: &Connection,
    key: &[u8; 32],
    anchor: Option<(u32, &str)>,
) -> rusqlite::Result<Integrity> {
    let checkpoint: Option<(u32, String)> = conn
        .query_row(
            "SELECT json_extract(detail, '$.through_seq'), json_extract(detail, '$.last_hash')
             FROM audit_log WHERE action = 'audit.checkpoint' ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let pruned_before = checkpoint.as_ref().map(|c| c.0 + 1);
    let mut next = pruned_before.unwrap_or(1);
    let mut prev = checkpoint.map_or_else(|| GENESIS.to_owned(), |c| c.1);
    let mut v = Integrity {
        ok: false,
        checked: 0,
        first_bad_seq: None,
        pruned_before,
        head_seq: None,
        head_hash: None,
    };
    let mut anchor_seen = false;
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
        v.checked += 1;
        if a.seq != next || prev_hash != prev || mac(key, &prev, &a) != hash {
            v.first_bad_seq = Some(a.seq.min(next));
            return Ok(v);
        }
        anchor_seen |= anchor == Some((a.seq, hash.as_str()));
        (v.head_seq, v.head_hash) = (Some(a.seq), Some(hash.clone()));
        prev = hash;
        next += 1;
    }
    let last = head(conn)?.map(|h| h.0);
    // `anchor` older than the retention cut cannot be checked.
    let anchor_lost = anchor.is_some_and(|(s, _)| s >= pruned_before.unwrap_or(1) && !anchor_seen);
    if last.is_some_and(|l| l >= next) || anchor_lost {
        v.first_bad_seq = Some(match anchor {
            Some((s, _)) if anchor_lost => s.min(next),
            _ => next,
        });
        return Ok(v);
    }
    v.ok = true;
    Ok(v)
}

/// Deletes the records older than `older_than` (UTC ISO-8601), never the
/// newest one, and appends an `audit.checkpoint` (in the chain like any
/// record) holding the cut, the last removed `seq` and `hash`, where [`verify`]
/// starts again. A cut newer than [`MIN_RETENTION_DAYS`] ago is refused
/// (`InvalidParameterName`). Returns how many were removed.
pub fn prune(conn: &Connection, key: &[u8; 32], older_than: &str) -> rusqlite::Result<u32> {
    let too_recent: bool = conn.query_row(
        "SELECT ?1 > strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-' || ?2 || ' days')",
        params![older_than, MIN_RETENTION_DAYS],
        |r| r.get(0),
    )?;
    if too_recent {
        return Err(rusqlite::Error::InvalidParameterName("older_than".into()));
    }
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
                "older_than": older_than,
                "through_seq": through,
                "last_hash": last_hash,
                "removed": removed,
            })),
            ..Default::default()
        },
    )?;
    Ok(removed)
}
