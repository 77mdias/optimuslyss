//! Agent memory (EST-03; M2 plan §3). Every query is scoped by the agent in
//! the core (A-19): a memory id of another agent behaves as not found.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{ApiError, CallContext, Empty};

#[cfg(test)]
pub(crate) const PENDING: &[&str] = &[
    "memory.list",
    "memory.create",
    "memory.update",
    "memory.delete",
    "memory.search",
];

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
pub async fn memory_list(_ctx: &CallContext, _p: MemoryListParams) -> Result<MemoryPage, ApiError> {
    Err(ApiError::not_implemented())
}

/// `memory.create`: `memory_too_long`, `memory_limit` (5,000 recall).
pub async fn memory_create(_ctx: &CallContext, _p: MemoryCreateParams) -> Result<Memory, ApiError> {
    Err(ApiError::not_implemented())
}

/// `memory.update`.
pub async fn memory_update(_ctx: &CallContext, _p: MemoryUpdateParams) -> Result<Memory, ApiError> {
    Err(ApiError::not_implemented())
}

/// `memory.delete`: deleted for good, FTS included (A-20). The 10 s undo of
/// the design is the interface's: it calls this only when the undo expires.
pub async fn memory_delete(_ctx: &CallContext, _p: MemoryRef) -> Result<Empty, ApiError> {
    Err(ApiError::not_implemented())
}

/// `memory.search`.
pub async fn memory_search(
    _ctx: &CallContext,
    _p: MemorySearchParams,
) -> Result<MemorySearchPage, ApiError> {
    Err(ApiError::not_implemented())
}
