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

pub use base_url::{BaseUrl, BaseUrlError};
pub use http::Limits;
pub use local::{LocalServer, SocketOwner, detect_local, probe_local};
pub use provider::{
    DEFAULT_MAX_OUTPUT_TOKENS, HttpProvider, ProviderConfig, ReasoningWire, default_base_url,
};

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
    /// Whole history, oldest first; text only in M1 (no tools, no images).
    pub messages: Vec<ChatMessage>,
    pub max_output_tokens: Option<u32>,
    /// `None`: the model's default.
    pub reasoning: Option<ReasoningEffort>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: Role,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProviderEvent {
    TextDelta(String),
    ReasoningDelta(String),
    /// Usage so far for the whole turn; a later one replaces an earlier one.
    Usage(TokenUsage),
    Finish(FinishReason),
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FinishReason {
    EndTurn,
    MaxTokens,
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
    /// Vendor's own message. May echo part of a key (OpenAI does): it must go
    /// through the redactor (`oly-secrets`) before any log, UI or export.
    pub detail: String,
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
    /// Worth retrying before the first byte (never after: it would duplicate output and cost).
    pub fn retryable(self) -> bool {
        matches!(
            self,
            Self::RateLimited | Self::Overloaded | Self::Timeout | Self::Network | Self::Server
        )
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
            detail: "Incorrect API key provided: sk-canary".into(),
            retry_after_ms: None,
        };
        assert!(!format!("{e:?} {e}").contains("canary"));
    }
}
