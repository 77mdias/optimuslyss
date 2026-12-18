//! `messages`. The body is JSON: `{"v":1,"text":…,"reasoning_text"?:…,"turn"?:{…}}`.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use super::{Page, bad_cursor, from_json, from_text, to_json, to_text};

pub const BODY_VERSION: u32 = 1;

/// What `messages.body` holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessageBody {
    pub v: u32,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_text: Option<String>,
    /// Agent messages: the `oly_api::Turn` serialized as is (model, reasoning,
    /// status, error, usage, billing, cost, price version, duration). A snapshot
    /// for display; the real cost lives in `usage_events`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<serde_json::Value>,
    /// Agent messages with tool calls: `oly_agents::transcript::SavedRounds`
    /// (`{"v": 1, "rounds": [...]}`), replayed to the model as it saw them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rounds: Option<serde_json::Value>,
    /// `system` messages: `{tokens_before, tokens_after, untrusted, covers_until,
    /// low_gain}` of a compaction; the summary is `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction: Option<serde_json::Value>,
    /// Agent messages: the task ended tainted (A-01). The next turns replay this
    /// content, so they start tainted too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tainted: Option<bool>,
}

impl MessageBody {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            v: BODY_VERSION,
            text: text.into(),
            reasoning_text: None,
            turn: None,
            rounds: None,
            compaction: None,
            tainted: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Agent,
    /// A compaction summary (M2, plan §3.4).
    System,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewMessage {
    pub id: String,
    pub thread_id: String,
    pub role: Role,
    pub body: MessageBody,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MessageRow {
    pub id: String,
    pub role: Role,
    pub body: MessageBody,
    pub created_at: String,
}

/// Saves the message and moves the thread to the top of `thread.list`.
/// User messages are `owner`/`human`; agent messages `agent:<agent_id>`/`agent`.
pub fn insert(conn: &Connection, m: &NewMessage) -> rusqlite::Result<()> {
    conn.execute(
        concat!(
            "INSERT INTO messages (id, thread_id, role, principal, provenance, body, created_at)
             SELECT ?1, x.id, ?3,
                    CASE ?3 WHEN 'user' THEN 'owner' WHEN 'system' THEN 'app'
                         ELSE 'agent:' || COALESCE(t.agent_id, '') END,
                    CASE ?3 WHEN 'user' THEN 'human' WHEN 'system' THEN 'app' ELSE 'agent' END,
                    ?4, ",
            now!(),
            " FROM (SELECT ?2 AS id) x LEFT JOIN threads t ON t.id = x.id"
        ),
        params![m.id, m.thread_id, to_text(&m.role), to_json(&m.body)?],
    )?;
    conn.execute(
        concat!("UPDATE threads SET updated_at = ", now!(), " WHERE id = ?1"),
        [&m.thread_id],
    )?;
    Ok(())
}

/// Newest page first, oldest first within the page; `next_cursor` points to older messages.
pub fn page(
    conn: &Connection,
    thread_id: &str,
    cursor: Option<&str>,
    limit: u32,
) -> rusqlite::Result<Page<MessageRow>> {
    let limit = super::page_limit(Some(limit));
    // Cursor = rowid of the oldest message of the previous page (insertion order).
    // Not stable across `VACUUM` (it may renumber rowids): cursors are short-lived
    // and the store never vacuums the live database.
    let before = match cursor {
        None => i64::MAX,
        Some(c) => c.parse::<i64>().map_err(|_| bad_cursor())?,
    };
    let mut stmt = conn.prepare_cached(
        "SELECT rowid, id, role, body, created_at FROM messages
         WHERE thread_id = ?1 AND rowid < ?2 ORDER BY rowid DESC LIMIT ?3",
    )?;
    let mut rows = stmt
        .query_map(params![thread_id, before, limit + 1], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                MessageRow {
                    id: r.get(1)?,
                    role: from_text(2, r.get(2)?)?,
                    body: from_json(3, &r.get::<_, String>(3)?)?,
                    created_at: r.get(4)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let next_cursor = if rows.len() > limit as usize {
        rows.truncate(limit as usize);
        rows.last().map(|(rowid, _)| rowid.to_string())
    } else {
        None
    };
    let items = rows.into_iter().rev().map(|(_, m)| m).collect();
    Ok(Page { items, next_cursor })
}

/// Replaces the body. `false` if the id does not exist.
pub fn set_body(conn: &Connection, id: &str, body: &MessageBody) -> rusqlite::Result<bool> {
    Ok(conn.execute(
        "UPDATE messages SET body = ?2 WHERE id = ?1",
        params![id, to_json(body)?],
    )? == 1)
}

/// Agent messages still `running` become `failed` with `error_json` (an
/// `ApiError` as JSON): message `id`, or every one at start after a crash.
pub fn fail_running(
    conn: &Connection,
    id: Option<&str>,
    error_json: &str,
) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE messages SET body = json_set(body, '$.turn.status', 'failed', '$.turn.error', json(?2))
         WHERE role = 'agent' AND json_extract(body, '$.turn.status') = 'running'
           AND (?1 IS NULL OR id = ?1)",
        params![id, error_json],
    )
}
