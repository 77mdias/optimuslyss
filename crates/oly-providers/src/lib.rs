//! Model HTTP clients (SRS ADR-09, §8.1): Anthropic Messages, OpenAI-compatible
//! (OpenAI, OpenRouter, Ollama, LM Studio, any compatible endpoint) and Gemini.
//!
//! Only the API and local families implement [`ModelProvider`]; CLI adapters never
//! do (SRS §8.1, type rule against the "model proxy"). Timeouts, retries and the
//! reasoning mapping are specified in `docs/arquitetura/m1-plano.md`.

mod anthropic;
mod base_url;
mod gemini;
mod http;
mod local;
mod openai;
mod provider;
mod sse;

pub use base_url::{AddrClass, BaseUrl, BaseUrlError};
pub use http::Limits;
pub use local::{LocalServer, SocketOwner, detect_local, probe_local, socket_owner_of};
pub use provider::{
    DEFAULT_MAX_OUTPUT_TOKENS, HttpProvider, ProviderConfig, ReasoningWire, default_base_url,
};
pub use sse::{SseEvent, SseParser};

/// An HTTP client for `base`'s host under the M1 rules, for other HTTP users
/// such as the MCP client (A-15): no redirects (S-10), the guarded resolver
/// against rebinding pinned to `class` or to the first lookup (S-11), TLS 1.2+
/// with the OS roots and no `danger_*` (S-13). The returned lock holds the
/// address class once known, to store with the server.
pub fn guarded_client(
    base: &BaseUrl,
    connect: std::time::Duration,
    class: Option<AddrClass>,
) -> Result<
    (
        reqwest::Client,
        std::sync::Arc<std::sync::OnceLock<AddrClass>>,
    ),
    ProviderError,
> {
    let pinned = std::sync::Arc::new(std::sync::OnceLock::new());
    if let Some(c) = base.ip_class().or(class) {
        let _ = pinned.set(c);
    }
    Ok((http::client(base, connect, pinned.clone())?, pinned))
}

use futures_core::future::BoxFuture;
use futures_core::stream::BoxStream;
use oly_domain::{ReasoningEffort, TokenUsage};

/// One model endpoint with its credentials already resolved.
pub trait ModelProvider: Send + Sync {
    /// Models the endpoint serves. Also the credential test of HUB-01: listing
    /// models is free on every M1 vendor, so testing a key spends no tokens.
    fn list_models(&self) -> BoxFuture<'_, Result<Vec<RemoteModel>, ProviderError>>;

    /// Streams one model turn. The stream yields deltas, then usage, then exactly
    /// one [`ProviderEvent::Finish`], or stops at the first error. Retries happen
    /// inside, only before the first byte. Dropping the stream aborts the HTTP request.
    fn stream(&self, req: TurnRequest) -> BoxStream<'static, Result<ProviderEvent, ProviderError>>;
}

/// A model as the endpoint lists it; the core joins it with the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteModel {
    pub id: String,
    /// Display name when the endpoint gives one.
    pub label: Option<String>,
    /// Context window when the endpoint reports it (Ollama, LM Studio, Gemini do).
    pub context_window: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnRequest {
    pub model: String,
    pub system: Option<String>,
    /// History the runtime chose to send, oldest first (after compaction, M2).
    /// Text and tool calls; no images.
    pub messages: Vec<ChatMessage>,
    pub max_output_tokens: Option<u32>,
    /// `None`: the model's default.
    pub reasoning: Option<ReasoningEffort>,
    /// Tools the model may call (M2). Empty: the request carries no tool field.
    pub tools: Vec<ToolSpec>,
}

/// One message of the history. `Assistant` messages may carry `tool_calls`;
/// the `User` message right after them carries one `tool_results` entry per call,
/// in the same order (Anthropic shape). Each wire format maps it: OpenAI sends
/// the results as `role: "tool"` messages, Gemini as `functionResponse` parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: Role,
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub tool_results: Vec<ToolResult>,
    /// What the vendor requires back with this assistant message (Anthropic:
    /// the signed `thinking`/`redacted_thinking` blocks that came with the
    /// `tool_use`). Set from [`ProviderEvent::State`].
    pub state: Option<WireState>,
}

impl ChatMessage {
    /// A text-only message.
    pub fn text(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            text: text.into(),
            tool_calls: Vec::new(),
            tool_results: Vec::new(),
            state: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

/// Opaque vendor state that must go back unchanged in the next request of the
/// same turn and on later turns (signed thinking blocks, Gemini
/// `thoughtSignature`, OpenRouter `reasoning_details`). The provider stamps it
/// (`data.by`) with the vendor, endpoint and model that made it and sends it
/// back only to the same three; any other drops it (switching models
/// mid-thread loses it, by design).
/// Saved with the message (`oly_agents::transcript`). May hold reasoning text:
/// never logged.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WireState {
    /// `anthropic`, `openai` or `gemini`.
    pub wire: String,
    pub data: serde_json::Value,
}

impl std::fmt::Debug for WireState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WireState")
            .field("wire", &self.wire)
            .finish_non_exhaustive()
    }
}

/// A tool offered to the model (SRS §7.6). `input_schema` is a JSON Schema object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSpec {
    /// `^[a-zA-Z0-9_-]{1,64}$`, the strictest of the three wire formats.
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
}

/// A whole tool call: the provider emits it once its argument JSON is complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    /// The vendor's id; Gemini sends none, so the provider makes `call_<ULID>`.
    pub id: String,
    pub name: String,
    /// Parsed arguments (a JSON object), or the raw text when it is not a JSON
    /// object, is over 1 MiB (then only its first KiB), or the turn stopped at
    /// `MaxTokens` (every call of it): the call still gets a result (`invalid_tool_arguments`), because
    /// every vendor requires one result per call. Untrusted either way.
    pub input: Result<serde_json::Value, String>,
    /// Per-call vendor state (Gemini `thoughtSignature` on the `functionCall` part).
    pub state: Option<WireState>,
}

/// The answer to a [`ToolCall`], already wrapped in the origin envelope by the runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResult {
    pub call_id: String,
    /// Gemini needs the name back in `functionResponse`.
    pub name: String,
    pub output: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProviderEvent {
    TextDelta(String),
    ReasoningDelta(String),
    /// Usage so far for the whole turn; a later one replaces an earlier one.
    Usage(TokenUsage),
    /// A complete tool call (M2). Comes before `Finish(ToolUse)`.
    ToolCall(ToolCall),
    /// Message-level vendor state to keep with this assistant message (M2);
    /// at most one, before `Finish`.
    State(WireState),
    Finish(FinishReason),
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FinishReason {
    EndTurn,
    MaxTokens,
    /// The model stopped to get the results of its tool calls (M2).
    ToolUse,
    /// The vendor's safety filter stopped the answer.
    ContentFilter,
    /// Anything else; keeps the vendor's text.
    Other(String),
}

/// Typed provider failure. `Debug` and `Display` show only the kind and status,
/// never `detail`, so `tracing::error!(?err)` cannot leak it before the redactor.
#[derive(Clone, PartialEq, Eq)]
pub struct ProviderError {
    pub kind: ProviderErrorKind,
    /// HTTP status, when there was a response.
    pub status: Option<u16>,
    /// Vendor's own message. May echo part of a key (OpenAI does), so it only
    /// comes out through the redactor: [`UntrustedDetail::redact_with`].
    pub detail: UntrustedDetail,
    /// From `Retry-After`, when the vendor sent it.
    pub retry_after_ms: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProviderErrorKind {
    /// 401: missing or invalid key.
    Auth,
    /// 403: key valid but not allowed (region, plan, model access).
    Forbidden,
    /// Unknown model or endpoint path (404).
    NotFound,
    /// 429.
    RateLimited,
    /// The account has no credit or hit its spending limit (OpenAI 429
    /// `insufficient_quota`, Anthropic "credit balance"): retrying will not help.
    InsufficientQuota,
    /// Vendor busy (Anthropic 529, 503).
    Overloaded,
    /// Prompt larger than the context window.
    ContextTooLong,
    /// Other 400/422: the request is wrong; retrying will not help.
    InvalidRequest,
    /// Connect, first-byte or idle timeout.
    Timeout,
    /// DNS, connection refused or reset.
    Network,
    /// Certificate refused or TLS handshake failed.
    Tls,
    /// Other 5xx.
    Server,
    /// The response did not follow the wire format.
    Protocol,
}

impl ProviderErrorKind {
    /// Worth retrying (the `retryable` flag of the error). The provider itself retries
    /// only when the request surely did not run (plan §4), never after it went out.
    pub fn retryable(self) -> bool {
        matches!(
            self,
            Self::RateLimited | Self::Overloaded | Self::Timeout | Self::Network | Self::Server
        )
    }
}

/// Text from the vendor or the network, cut at 300 characters, with the provider's
/// own key already removed. No `Display`, `Deref` or `Serialize`, and `Debug` shows
/// only the length: the one way out is through the redactor (`oly-secrets`).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct UntrustedDetail(String);

impl UntrustedDetail {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// Passes the text to `redact` (e.g. `|t| redactor.redact(t)`) and returns its output.
    pub fn redact_with(&self, redact: impl FnOnce(&str) -> String) -> String {
        redact(&self.0)
    }

    pub(crate) fn inner_mut(&mut self) -> &mut String {
        &mut self.0
    }
}

impl std::fmt::Debug for UntrustedDetail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "UntrustedDetail({} bytes)", self.0.len())
    }
}

impl std::fmt::Debug for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderError")
            .field("kind", &self.kind)
            .field("status", &self.status)
            .field("retry_after_ms", &self.retry_after_ms)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.status {
            Some(s) => write!(f, "provider error {:?} (HTTP {s})", self.kind),
            None => write!(f, "provider error {:?}", self.kind),
        }
    }
}

impl std::error::Error for ProviderError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_and_display_never_show_detail() {
        let e = ProviderError {
            kind: ProviderErrorKind::Auth,
            status: Some(401),
            detail: UntrustedDetail::new("Incorrect API key provided: sk-canary"),
            retry_after_ms: None,
        };
        assert!(!format!("{e:?} {e} {:?}", e.detail).contains("canary"));
        assert_eq!(
            e.detail.redact_with(|t| t.replace("sk-canary", "[k]")),
            "Incorrect API key provided: [k]"
        );
    }
}
