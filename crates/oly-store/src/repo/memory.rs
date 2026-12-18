//! `memories` and `memories_fts` (EST-03, plan §3.3). Every function takes the
//! agent from the caller's task context and filters by it in the same query: a
//! memory of another agent behaves as missing (A-19). Deletes reach the FTS
//! index through the triggers and its `secure-delete` option (A-20); after a
//! deletion the user asked for, call [`crate::Store::checkpoint`].

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use super::{Page, bad_cursor, from_text, to_text};

/// Recall memories per agent (A-02).
pub const RECALL_LIMIT: u32 = 5_000;
/// Characters per memory (also a CHECK in the schema).
pub const MAX_CHARS: usize = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Core,
    Recall,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    Agent,
    User,
}

#[derive(Clone, PartialEq)]
pub struct MemoryRow {
    pub id: String,
    pub agent_id: String,
    pub body: String,
    pub tier: Tier,
    pub author: Author,
    pub user_locked: bool,
    pub tainted: bool,
    pub source_task_id: Option<String>,
    /// UTF-8 bytes ÷ 4, rounded up (D-M2-6).
    pub tokens: u32,
    /// A core memory over the budget. Set by `list(Core)` and `core_for_prompt`
    /// only; `false` elsewhere.
    pub excluded: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// Without the body: memories hold personal data and must not reach logs.
impl std::fmt::Debug for MemoryRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryRow")
            .field("id", &self.id)
            .field("agent_id", &self.agent_id)
            .field("tier", &self.tier)
            .field("author", &self.author)
            .field("user_locked", &self.user_locked)
            .field("tainted", &self.tainted)
            .field("tokens", &self.tokens)
            .field("excluded", &self.excluded)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewMemory {
    pub id: String,
    pub body: String,
    pub tier: Tier,
    pub author: Author,
    pub user_locked: bool,
    /// Saved in a tainted turn (A-02): an agent's memory is then kept `recall`.
    pub tainted: bool,
    pub source_task_id: Option<String>,
}

/// The whole memory after the edit, and who edits it. `user_locked` from the
/// agent is ignored.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryEdit {
    pub body: String,
    pub tier: Tier,
    pub user_locked: bool,
    pub by: Author,
    /// The agent edits it in a tainted turn: the memory becomes tainted.
    pub tainted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryRefused {
    /// `memory_not_found` (also another agent's id).
    NotFound,
    /// `memory_locked`: the agent cannot change or delete a user-locked memory.
    Locked,
    /// `memory_too_long`.
    TooLong,
    /// `memory_invalid_text`: empty, bidi or control characters (A-02).
    InvalidText,
    /// `memory_limit`: [`RECALL_LIMIT`].
    Limit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryStats {
    /// All core memories, in or out of the budget.
    pub core_tokens: u32,
    pub core_budget_tokens: u32,
    pub recall_count: u32,
    pub recall_limit: u32,
}

pub fn estimate_tokens(text: &str) -> u32 {
    (text.len() as u32).div_ceil(4)
}

/// Unicode tag characters removed; bidi controls and other control characters
/// (but tab and newlines) refused (A-02); 1 to [`MAX_CHARS`] characters.
pub fn clean_body(body: &str) -> Result<String, MemoryRefused> {
    let body: String = body
        .chars()
        .filter(|c| !('\u{E0000}'..='\u{E007F}').contains(c))
        .collect();
    let bad = |c: char| {
        matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
            || (c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
    };
    if body.trim().is_empty() || body.chars().any(bad) {
        return Err(MemoryRefused::InvalidText);
    }
    if body.chars().count() > MAX_CHARS {
        return Err(MemoryRefused::TooLong);
    }
    Ok(body)
}

/// `(tier, user_locked)` to save. The agent never locks a memory and keeps a
/// tainted one `recall`; only the user promotes it to core, which locks it (A-01, A-02).
fn settle(tier: Tier, user_locked: bool, tainted: bool, by: Author) -> (Tier, bool) {
    match by {
        Author::Agent if tainted => (Tier::Recall, false),
        Author::Agent => (tier, false),
        Author::User => (tier, user_locked || (tainted && tier == Tier::Core)),
    }
}

const COLUMNS: &str = "SELECT m.id, m.agent_id, m.body, m.tier, m.author, m.user_locked, m.tainted,
        m.source_task_id, m.created_at, m.updated_at FROM memories m";
/// Budget order (C-6): user-locked first, then the most recently updated.
const CORE_ORDER: &str = " ORDER BY m.user_locked DESC, m.updated_at DESC, m.id DESC";

fn row(r: &Row) -> rusqlite::Result<MemoryRow> {
    let body: String = r.get(2)?;
    Ok(MemoryRow {
        id: r.get(0)?,
        agent_id: r.get(1)?,
        tokens: estimate_tokens(&body),
        body,
        tier: from_text(3, r.get(3)?)?,
        author: from_text(4, r.get(4)?)?,
        user_locked: r.get(5)?,
        tainted: r.get(6)?,
        source_task_id: r.get(7)?,
        excluded: false,
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
    })
}

/// `None` if the id does not exist or belongs to another agent (A-19).
pub fn get(conn: &Connection, agent_id: &str, id: &str) -> rusqlite::Result<Option<MemoryRow>> {
    conn.prepare_cached(&[COLUMNS, " WHERE m.id = ?1 AND m.agent_id = ?2"].concat())?
        .query_row([id, agent_id], row)
        .optional()
}

/// Core: every memory in one page, budget order, `excluded` set. Recall: most
/// recently updated first, keyset cursor.
pub fn list(
    conn: &Connection,
    agent_id: &str,
    tier: Tier,
    cursor: Option<&str>,
    limit: u32,
) -> rusqlite::Result<Page<MemoryRow>> {
    if tier == Tier::Core {
        let (mut items, out) = core_for_prompt(conn, agent_id, budget(conn, agent_id)?)?;
        items.extend(out);
        return Ok(Page {
            items,
            next_cursor: None,
        });
    }
    let limit = super::page_limit(Some(limit));
    // Cursor = "<updated_at>|<id>" of the last row of the previous page.
    let (after_at, after_id) = match cursor {
        None => ("9999", ""),
        Some(c) => c.split_once('|').ok_or_else(bad_cursor)?,
    };
    let mut items = conn
        .prepare_cached(
            &[
                COLUMNS,
                " WHERE m.agent_id = ?1 AND m.tier = 'recall' AND (m.updated_at, m.id) < (?2, ?3)
                  ORDER BY m.updated_at DESC, m.id DESC LIMIT ?4",
            ]
            .concat(),
        )?
        .query_map(params![agent_id, after_at, after_id, limit + 1], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let next_cursor = if items.len() > limit as usize {
        items.truncate(limit as usize);
        items.last().map(|m| [&m.updated_at, "|", &m.id].concat())
    } else {
        None
    };
    Ok(Page { items, next_cursor })
}

fn budget(conn: &Connection, agent_id: &str) -> rusqlite::Result<u32> {
    conn.query_row(
        "SELECT memory_budget_tokens FROM agents WHERE id = ?1",
        [agent_id],
        |r| r.get(0),
    )
    .optional()
    .map(Option::unwrap_or_default)
}

/// Core memories split by the budget, in budget order: `(in, out)`. Once one
/// does not fit, it and every later one stay out (`excluded`).
pub fn core_for_prompt(
    conn: &Connection,
    agent_id: &str,
    budget_tokens: u32,
) -> rusqlite::Result<(Vec<MemoryRow>, Vec<MemoryRow>)> {
    let all = conn
        .prepare_cached(
            &[
                COLUMNS,
                " WHERE m.agent_id = ?1 AND m.tier = 'core'",
                CORE_ORDER,
            ]
            .concat(),
        )?
        .query_map([agent_id], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut used = 0u32;
    let fits = all
        .iter()
        .take_while(|m| {
            used += m.tokens;
            used <= budget_tokens
        })
        .count();
    let (fit, mut out) = (all[..fits].to_vec(), all[fits..].to_vec());
    out.iter_mut().for_each(|m| m.excluded = true);
    Ok((fit, out))
}

pub fn stats(conn: &Connection, agent_id: &str) -> rusqlite::Result<MemoryStats> {
    let (core_tokens, recall_count) = conn.query_row(
        "SELECT COALESCE(sum(CASE tier WHEN 'core' THEN (length(CAST(body AS BLOB)) + 3) / 4 END), 0),
                count(*) FILTER (WHERE tier = 'recall')
         FROM memories WHERE agent_id = ?1",
        [agent_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(MemoryStats {
        core_tokens,
        core_budget_tokens: budget(conn, agent_id)?,
        recall_count,
        recall_limit: RECALL_LIMIT,
    })
}

fn recall_full(conn: &Connection, agent_id: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT count(*) >= ?2 FROM memories WHERE agent_id = ?1 AND tier = 'recall'",
        params![agent_id, RECALL_LIMIT],
        |r| r.get(0),
    )
}

/// Cleans the body (see [`clean_body`]); an agent's memory saved in a tainted
/// turn is kept `recall` (A-02).
pub fn insert(
    conn: &Connection,
    agent_id: &str,
    m: &NewMemory,
) -> rusqlite::Result<Result<MemoryRow, MemoryRefused>> {
    let body = match clean_body(&m.body) {
        Ok(b) => b,
        Err(e) => return Ok(Err(e)),
    };
    let (tier, user_locked) = settle(m.tier, m.user_locked, m.tainted, m.author);
    if tier == Tier::Recall && recall_full(conn, agent_id)? {
        return Ok(Err(MemoryRefused::Limit));
    }
    conn.execute(
        concat!(
            "INSERT INTO memories (id, agent_id, body, tier, author, user_locked, tainted, source_task_id,
                                   created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ",
            now!(),
            ", ",
            now!(),
            ")"
        ),
        params![
            m.id,
            agent_id,
            body,
            to_text(&tier),
            to_text(&m.author),
            user_locked,
            m.tainted,
            m.source_task_id,
        ],
    )?;
    get(conn, agent_id, &m.id)?
        .ok_or(rusqlite::Error::QueryReturnedNoRows)
        .map(Ok)
}

/// The agent cannot touch a user-locked memory; a tainted edit by the agent
/// taints the memory and keeps it `recall`. What the agent rewrites is the
/// agent's from then on: the owner's `trust="user"` covers only their own words.
pub fn update(
    conn: &Connection,
    agent_id: &str,
    id: &str,
    e: &MemoryEdit,
) -> rusqlite::Result<Result<MemoryRow, MemoryRefused>> {
    let Some(old) = get(conn, agent_id, id)? else {
        return Ok(Err(MemoryRefused::NotFound));
    };
    if e.by == Author::Agent && old.user_locked {
        return Ok(Err(MemoryRefused::Locked));
    }
    let body = match clean_body(&e.body) {
        Ok(b) => b,
        Err(e) => return Ok(Err(e)),
    };
    let tainted = old.tainted || (e.by == Author::Agent && e.tainted);
    let (tier, user_locked) = settle(e.tier, e.user_locked, tainted, e.by);
    if tier == Tier::Recall && old.tier == Tier::Core && recall_full(conn, agent_id)? {
        return Ok(Err(MemoryRefused::Limit));
    }
    conn.execute(
        concat!(
            "UPDATE memories SET body = ?3, tier = ?4, user_locked = ?5, tainted = ?6,
             author = CASE WHEN ?7 THEN 'agent' ELSE author END, updated_at = ",
            now!(),
            " WHERE id = ?1 AND agent_id = ?2"
        ),
        params![
            id,
            agent_id,
            body,
            to_text(&tier),
            user_locked,
            tainted,
            e.by == Author::Agent
        ],
    )?;
    get(conn, agent_id, id)?
        .ok_or(rusqlite::Error::QueryReturnedNoRows)
        .map(Ok)
}

/// Deletes for good, FTS index included (A-20). The agent cannot delete a
/// user-locked memory.
pub fn delete(
    conn: &Connection,
    agent_id: &str,
    id: &str,
    by: Author,
) -> rusqlite::Result<Result<(), MemoryRefused>> {
    let Some(old) = get(conn, agent_id, id)? else {
        return Ok(Err(MemoryRefused::NotFound));
    };
    if by == Author::Agent && old.user_locked {
        return Ok(Err(MemoryRefused::Locked));
    }
    conn.execute(
        "DELETE FROM memories WHERE id = ?1 AND agent_id = ?2",
        [id, agent_id],
    )?;
    Ok(Ok(()))
}

/// A search result and its matched ranges, `[start, end)` in UTF-16 units.
pub type Hit = (MemoryRow, Vec<(u32, u32)>);

/// The query as an FTS5 expression of plain terms: each whitespace-separated
/// word quoted (inner quotes doubled), all required. No FTS5 syntax (`OR`,
/// `NEAR`, `*`, `^`, `:`) is interpreted (A-19). `None` when there is no term.
pub fn fts_query(query: &str) -> Option<String> {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|t| ["\"", &t.replace('"', "\"\""), "\""].concat())
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

/// Core and recall memories of `agent_id` matching every term, best first
/// (`bm25`), with the matched ranges in UTF-16 code units. Cursor = offset.
pub fn search(
    conn: &Connection,
    agent_id: &str,
    query: &str,
    cursor: Option<&str>,
    limit: u32,
) -> rusqlite::Result<Page<Hit>> {
    let Some(expr) = fts_query(query) else {
        return Ok(Page {
            items: Vec::new(),
            next_cursor: None,
        });
    };
    let limit = super::page_limit(Some(limit));
    let offset = match cursor {
        None => 0,
        Some(c) => c.parse::<u32>().map_err(|_| bad_cursor())?,
    };
    // The agent filter and the MATCH are one query (A-19): the FTS table has no agent_id.
    let mut items = conn
        .prepare_cached(
            "SELECT m.id, m.agent_id, m.body, m.tier, m.author, m.user_locked, m.tainted,
                    m.source_task_id, m.created_at, m.updated_at,
                    highlight(memories_fts, 0, char(1), char(2))
             FROM memories_fts JOIN memories m ON m.seq = memories_fts.rowid
             WHERE memories_fts MATCH ?1 AND m.agent_id = ?2
             ORDER BY bm25(memories_fts), m.seq LIMIT ?3 OFFSET ?4",
        )?
        .query_map(params![expr, agent_id, limit + 1, offset], |r| {
            Ok((row(r)?, marks(&r.get::<_, String>(10)?)))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let next_cursor = (items.len() > limit as usize).then(|| {
        items.truncate(limit as usize);
        (offset + limit).to_string()
    });
    Ok(Page { items, next_cursor })
}

/// `[start, end)` in UTF-16 units of the text between `\x01` and `\x02`
/// markers. Bodies never hold control characters ([`clean_body`]).
fn marks(highlighted: &str) -> Vec<(u32, u32)> {
    let (mut pos, mut start, mut out) = (0u32, 0u32, Vec::new());
    for c in highlighted.chars() {
        match c {
            '\u{1}' => start = pos,
            '\u{2}' => out.push((start, pos)),
            c => pos += c.len_utf16() as u32,
        }
    }
    out
}

/// The agent a memory belongs to (the owner's commands take only its id).
pub fn agent_of(conn: &Connection, id: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT agent_id FROM memories WHERE id = ?1", [id], |r| {
        r.get(0)
    })
    .optional()
}
