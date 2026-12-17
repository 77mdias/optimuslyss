//! Events from the core to the interface (SRS §7.3). They live here, not in
//! `oly-api`, because the core publishes them and never depends on `oly-api`
//! (SRS §4). The hosts carry them over a Tauri `Channel` or WebSocket notifications.

use std::sync::Arc;

use crate::{ApiError, Billing, ModelRef, ProviderStatus, TokenUsage};
use serde::{Deserialize, Serialize};
use specta::Type;

/// Envelope of every event: `{topic, seq, at, data}` (SRS §7.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct CoreEvent {
    /// `task.stream:<task_id>`, `task.updated`, `usage.recorded`, `provider.status`.
    pub topic: String,
    /// Per topic (each `task.stream:<id>` is its own topic): the first event of a
    /// topic has `seq == 1` and each next one adds 1. A gap means events were
    /// dropped and the interface reloads the state with the matching command.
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
    /// Topic `vault.status`: the master key became available, locked or lost.
    VaultStatus(VaultStatus),
}

/// State of the instance's master key (SRS ADR-08, threat model M1 S-01).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum VaultState {
    /// The key is loaded; secrets can be opened.
    Unlocked,
    /// Password mode: waiting for `vault.unlock`.
    Locked,
    /// No OS vault on this desktop and no password yet: `vault.set_password` creates the key.
    NeedsPassword,
    /// The OS vault did not answer (locked keyring, service down). Retry; never a new key.
    KeyringUnavailable,
    /// Secrets exist but their key is gone. Nothing is deleted; keys are pasted again.
    KeyLost,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct VaultStatus {
    pub state: VaultState,
    /// `os_keyring`, `password`, `file` or `env`.
    pub source: String,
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
///
/// `key` names the subscriber: `tauri:<webview label>` or `ws:<connection id>`.
/// The hub keeps one subscription per key, so subscribing again (React StrictMode,
/// a webview reload, a reconnect) replaces the previous one instead of doubling events.
#[derive(Clone)]
pub struct EventSink {
    key: Arc<str>,
    send: Arc<dyn Fn(CoreEvent) -> bool + Send + Sync>,
}

impl EventSink {
    pub fn new(
        key: impl Into<Arc<str>>,
        f: impl Fn(CoreEvent) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            key: key.into(),
            send: Arc::new(f),
        }
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn send(&self, event: CoreEvent) -> bool {
        (self.send)(event)
    }
}

impl std::fmt::Debug for EventSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("EventSink").field(&self.key).finish()
    }
}
