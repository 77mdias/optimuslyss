//! Events from the core to the interface (SRS §7.3), over a Tauri `Channel` on
//! the desktop and JSON-RPC notifications (`method: "event"`) on the WebSocket.

use std::sync::Arc;

use oly_domain::{Billing, ModelRef, ProviderStatus, TokenUsage};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::ApiError;

/// Envelope of every event: `{topic, seq, at, data}` (SRS §7.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct CoreEvent {
    /// `task.stream:<task_id>`, `task.updated`, `usage.recorded`, `provider.status`.
    pub topic: String,
    /// Grows by one per topic; a gap means events were dropped and the interface
    /// reloads the state with the matching `get`/`history` command.
    pub seq: u32,
    /// UTC, ISO-8601 with milliseconds. For `task.stream`, when the core received the
    /// batch's first delta, so the interface can measure delta-to-paint (SRS §12.2).
    pub at: String,
    pub data: EventData,
}

/// Payload, tagged by `kind` so the interface can switch on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum EventData {
    /// Topic `task.stream:<task_id>`: deltas coalesced every 16–33 ms (SRS §12.2).
    TaskStream(StreamBatch),
    /// Topic `task.updated`.
    TaskUpdated(TaskUpdate),
    /// Topic `usage.recorded`: one per model turn (CUS-01).
    UsageRecorded(UsageRecord),
    /// Topic `provider.status`.
    ProviderStatus(ProviderStatusChange),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct StreamBatch {
    pub task_id: String,
    /// In arrival order; consecutive deltas of the same kind are already merged.
    pub deltas: Vec<StreamDelta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct StreamDelta {
    pub kind: StreamKind,
    pub text: String,
}

/// M1 has text and reasoning; `tool_call`/`tool_result` arrive with tools (M2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum StreamKind {
    Text,
    Reasoning,
}

/// Task status (SRS §5 `tasks.status`, M1 subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum TaskStatus {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct TaskUpdate {
    pub task_id: String,
    pub thread_id: String,
    pub status: TaskStatus,
    /// The agent message saved when the turn ends (done, failed or cancelled with partial text).
    pub message_id: Option<String>,
    /// Why it failed; already redacted.
    pub error: Option<ApiError>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct UsageRecord {
    pub id: String,
    pub at: String,
    pub model: ModelRef,
    pub billing: Billing,
    pub usage: TokenUsage,
    pub duration_ms: u32,
    /// Micro-USD; `None` when the catalog has no price for the model (never invented, CUS-02).
    pub est_cost_musd: Option<u32>,
    /// Catalog version whose prices were used.
    pub price_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ProviderStatusChange {
    pub provider_id: String,
    pub status: ProviderStatus,
    /// Already redacted.
    pub detail: Option<String>,
}

/// Where a subscription's events go; built by the host, never by the interface.
/// `send` must not block: it returns `false` once the other end is gone, and the
/// core then drops the subscription.
#[derive(Clone)]
pub struct EventSink(Arc<dyn Fn(CoreEvent) -> bool + Send + Sync>);

impl EventSink {
    pub fn new(f: impl Fn(CoreEvent) -> bool + Send + Sync + 'static) -> Self {
        Self(Arc::new(f))
    }

    pub fn send(&self, event: CoreEvent) -> bool {
        (self.0)(event)
    }
}

impl std::fmt::Debug for EventSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EventSink")
    }
}
