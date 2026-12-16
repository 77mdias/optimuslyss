//! Conversation with the native agent runtime (M1). Contracts only.

use oly_domain::{Billing, ModelRef, ReasoningEffort, TokenUsage};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{ApiError, CallContext, Empty, TaskStatus};

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ChatSendParams {
    /// `None` starts a new thread.
    pub thread_id: Option<String>,
    pub text: String,
    /// Model for this message, chosen per thread in M1 (agents arrive in M2);
    /// switching it mid-thread keeps the history (HUB-05).
    pub model: ModelRef,
    pub reasoning: Option<ReasoningEffort>,
}

/// The turn runs in the background; its deltas arrive on `task.stream:<task_id>`
/// and its end on `task.updated`.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ChatSent {
    pub task_id: String,
    pub thread_id: String,
    /// The user message just saved.
    pub message_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ChatHistoryParams {
    pub thread_id: String,
    /// Opaque; `None` for the newest page.
    pub cursor: Option<String>,
    /// Default 50, max 200 (SRS §7.1).
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum MessageRole {
    User,
    Agent,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct Message {
    pub id: String,
    pub role: MessageRole,
    /// For a stopped or failed turn, what arrived before the end.
    pub text: String,
    /// Reasoning text, when the vendor sends it (summarised by most).
    pub reasoning_text: Option<String>,
    /// Agent messages only.
    pub turn: Option<Turn>,
    pub created_at: String,
}

/// How an agent message was produced (design L3).
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct Turn {
    pub task_id: String,
    pub model: ModelRef,
    pub reasoning: Option<ReasoningEffort>,
    /// `done`, `failed` or `cancelled` ("parada por você").
    pub status: TaskStatus,
    /// Already redacted.
    pub error: Option<ApiError>,
    /// What the provider reported; `None` when it reported nothing (e.g. stopped early).
    pub usage: Option<TokenUsage>,
    /// `local` means free; `metered` with no cost means "sem preço" (CUS-02).
    pub billing: Billing,
    /// Micro-USD.
    pub est_cost_musd: Option<u32>,
    pub price_version: Option<String>,
    pub duration_ms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MessagePage {
    /// Oldest first within the page.
    pub messages: Vec<Message>,
    /// Older messages; `None` at the start of the thread.
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ThreadListParams {
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ThreadSummary {
    pub id: String,
    /// Set by `thread.rename`, else the first user message cut to 80 characters.
    pub title: String,
    /// Time of the last message.
    pub updated_at: String,
    /// The first thread's is the default for a new one ("último usado").
    pub last_model: Option<ModelRef>,
    /// A turn is running.
    pub busy: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ThreadPage {
    /// Most recently updated first.
    pub threads: Vec<ThreadSummary>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ThreadRef {
    pub thread_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ThreadRenameParams {
    pub thread_id: String,
    /// 1 to 100 characters.
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct TaskRef {
    pub task_id: String,
}

/// `chat.send`: saves the user message and starts a turn (SRS §7.2).
pub async fn chat_send(_ctx: &CallContext, _params: ChatSendParams) -> Result<ChatSent, ApiError> {
    Err(ApiError::not_implemented())
}

/// `chat.history`.
pub async fn chat_history(
    _ctx: &CallContext,
    _params: ChatHistoryParams,
) -> Result<MessagePage, ApiError> {
    Err(ApiError::not_implemented())
}

/// `thread.list`.
pub async fn thread_list(
    _ctx: &CallContext,
    _params: ThreadListParams,
) -> Result<ThreadPage, ApiError> {
    Err(ApiError::not_implemented())
}

/// `thread.rename`.
pub async fn thread_rename(
    _ctx: &CallContext,
    _params: ThreadRenameParams,
) -> Result<Empty, ApiError> {
    Err(ApiError::not_implemented())
}

/// `thread.delete`: deletes the thread, its messages and tasks; usage records stay
/// (CUS-01). Refused with `thread_busy` while a turn runs.
pub async fn thread_delete(_ctx: &CallContext, _params: ThreadRef) -> Result<Empty, ApiError> {
    Err(ApiError::not_implemented())
}

/// `task.cancel`: stops the turn (the HTTP stream is dropped) and saves the
/// partial answer. Cancelling a finished task is a no-op.
pub async fn task_cancel(_ctx: &CallContext, _params: TaskRef) -> Result<Empty, ApiError> {
    Err(ApiError::not_implemented())
}
