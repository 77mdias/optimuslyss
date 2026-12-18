//! Agent memory (EST-03; M2 plan §3). Every query is scoped by the agent in
//! the core (A-19): a memory id of another agent behaves as not found.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{ApiError, CallContext, Empty};

#[cfg(test)]
pub(crate) const PENDING: &[&str] = &[];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum MemoryTier {
    /// "Essencial": always in the context, within the agent's token budget.
    Core,
    /// "Pesquisável": found by search.
    Recall,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum MemoryAuthor {
    Agent,
    User,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct Memory {
    pub id: String,
    pub agent_id: String,
    /// At most 1,000 characters; Unicode tag characters removed, bidi controls refused (A-02).
    pub body: String,
    pub tier: MemoryTier,
    pub author: MemoryAuthor,
    /// Fixed by the user: the agent cannot change or delete it.
    pub user_locked: bool,
    /// Saved in a turn that had read outside content (A-02): kept `recall`;
    /// only the user can make it core.
    pub tainted: bool,
    /// Task that saved it, for "Ver conversa".
    pub source_task_id: Option<String>,
    /// Estimate (UTF-8 bytes ÷ 4).
    pub tokens: u32,
    /// Core memory left out of the next conversation because the budget is
    /// full (C-6). Order kept: user-locked first, then the most recently updated.
    pub excluded: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MemoryStats {
    pub core_tokens: u32,
    pub core_budget_tokens: u32,
    pub recall_count: u32,
    /// 5,000 per agent (A-02).
    pub recall_limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MemoryListParams {
    pub agent_id: String,
    pub tier: MemoryTier,
    /// Opaque; core memories come in one page.
    pub cursor: Option<String>,
    /// Default 50, max 200.
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MemoryPage {
    /// Core: budget order. Recall: most recently updated first.
    pub memories: Vec<Memory>,
    pub next_cursor: Option<String>,
    pub stats: MemoryStats,
}

/// Created by the user: author `user`, `user_locked`.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MemoryCreateParams {
    pub agent_id: String,
    pub body: String,
    pub tier: MemoryTier,
}

/// Whole memory as the row saves it. Editing an agent's memory locks it.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MemoryUpdateParams {
    pub memory_id: String,
    pub body: String,
    pub tier: MemoryTier,
    pub user_locked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MemoryRef {
    pub memory_id: String,
}

/// Same search the agent uses (FTS5, recall and core). The query is plain text:
/// FTS5 syntax (`OR`, `NEAR`, `*`, quotes) is escaped, never interpreted.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MemorySearchParams {
    pub agent_id: String,
    /// At least 2 characters.
    pub query: String,
    pub cursor: Option<String>,
    /// Default 50, max 200.
    pub limit: Option<u32>,
}

/// `[start, end)` in UTF-16 code units of `body` (JavaScript string indexes).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type)]
pub struct TextRange {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MemoryHit {
    pub memory: Memory,
    /// Matched terms, for `<mark>` (C-8).
    pub marks: Vec<TextRange>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MemorySearchPage {
    /// Best match first.
    pub hits: Vec<MemoryHit>,
    pub next_cursor: Option<String>,
}

/// `memory.list`.
pub async fn memory_list(ctx: &CallContext, p: MemoryListParams) -> Result<MemoryPage, ApiError> {
    let (page, stats) = ctx
        .core
        .memory_list(&p.agent_id, tier_in(p.tier), p.cursor, p.limit)
        .await?;
    Ok(MemoryPage {
        memories: page.items.into_iter().map(memory).collect(),
        next_cursor: page.next_cursor,
        stats: MemoryStats {
            core_tokens: stats.core_tokens,
            core_budget_tokens: stats.core_budget_tokens,
            recall_count: stats.recall_count,
            recall_limit: stats.recall_limit,
        },
    })
}

/// `memory.create`: `memory_too_long`, `memory_limit` (5,000 recall).
pub async fn memory_create(ctx: &CallContext, p: MemoryCreateParams) -> Result<Memory, ApiError> {
    ctx.core
        .memory_create(&p.agent_id, &p.body, tier_in(p.tier))
        .await
        .map(memory)
}

/// `memory.update`.
pub async fn memory_update(ctx: &CallContext, p: MemoryUpdateParams) -> Result<Memory, ApiError> {
    ctx.core
        .memory_update(&p.memory_id, &p.body, tier_in(p.tier), p.user_locked)
        .await
        .map(memory)
}

/// `memory.delete`: deleted for good, FTS included (A-20). The 10 s undo of
/// the design is the interface's: it calls this only when the undo expires.
pub async fn memory_delete(ctx: &CallContext, p: MemoryRef) -> Result<Empty, ApiError> {
    ctx.core.memory_delete(&p.memory_id).await?;
    Ok(Empty {})
}

/// `memory.search`.
pub async fn memory_search(
    ctx: &CallContext,
    p: MemorySearchParams,
) -> Result<MemorySearchPage, ApiError> {
    let page = ctx
        .core
        .memory_search(&p.agent_id, &p.query, p.cursor, p.limit)
        .await?;
    Ok(MemorySearchPage {
        hits: page
            .items
            .into_iter()
            .map(|(m, ranges)| MemoryHit {
                memory: memory(m),
                marks: ranges
                    .into_iter()
                    .map(|(start, end)| TextRange { start, end })
                    .collect(),
            })
            .collect(),
        next_cursor: page.next_cursor,
    })
}

fn tier_in(t: MemoryTier) -> oly_core::memory::Tier {
    match t {
        MemoryTier::Core => oly_core::memory::Tier::Core,
        MemoryTier::Recall => oly_core::memory::Tier::Recall,
    }
}

fn memory(m: oly_core::memory::MemoryRow) -> Memory {
    Memory {
        id: m.id,
        agent_id: m.agent_id,
        body: m.body,
        tier: match m.tier {
            oly_core::memory::Tier::Core => MemoryTier::Core,
            oly_core::memory::Tier::Recall => MemoryTier::Recall,
        },
        author: match m.author {
            oly_core::memory::Author::Agent => MemoryAuthor::Agent,
            oly_core::memory::Author::User => MemoryAuthor::User,
        },
        user_locked: m.user_locked,
        tainted: m.tainted,
        source_task_id: m.source_task_id,
        tokens: m.tokens,
        excluded: m.excluded,
        created_at: m.created_at,
        updated_at: m.updated_at,
    }
}
