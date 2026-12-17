//! How the core reaches model endpoints, and how provider failures become `ApiError`s.
//!
//! [`Connector`] is the seam over `oly-providers`: the HTTP implementation
//! (`HttpProvider`, `BaseUrl`, local discovery) plugs in here; tests and the dev
//! demo use [`crate::fake::FakeConnector`].

use std::sync::Arc;

use futures_util::future::BoxFuture;
use oly_domain::{ApiError, Vendor};
use oly_providers::{ModelProvider, ProviderError, ProviderErrorKind};
use oly_secrets::SecretValue;

/// A validated base URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// With the version path, e.g. `https://api.openai.com/v1`.
    pub base_url: String,
    /// `scheme://host:port`, the origin the key is sealed to (S-12, D-2).
    pub origin: String,
    /// For error params; never the full URL.
    pub host: String,
}

/// Who owns a local listening socket (decision D6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocketOwner {
    SameUser,
    OtherUser,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFound {
    pub vendor: Vendor,
    pub base_url: String,
    pub owner: SocketOwner,
}

pub trait Connector: Send + Sync + 'static {
    /// The vendor's default endpoint, or `base_url` checked against the `BaseUrl`
    /// rules; `invalid_base_url` otherwise.
    fn endpoint(&self, vendor: Vendor, base_url: Option<&str>) -> Result<Endpoint, ApiError>;

    /// A client for one provider; `key` is `None` for local ones.
    fn connect(
        &self,
        vendor: Vendor,
        base_url: &str,
        key: Option<SecretValue>,
    ) -> Result<Arc<dyn ModelProvider>, ProviderError>;

    /// Probes loopback (`None`) or the endpoint the user typed (plan §6).
    fn detect_local(
        &self,
        endpoint: Option<(Vendor, String, u16)>,
    ) -> BoxFuture<'_, Result<Vec<LocalFound>, ApiError>>;

    /// Owner of the socket behind a local base URL, checked again before each
    /// turn on a provider that was connected without asking (D6).
    fn local_owner(&self, base_url: &str) -> BoxFuture<'_, SocketOwner>;
}

/// The connector a host uses: the fake endpoint when `OLY_FAKE_PROVIDER=1` in
/// a debug build (dev demo), else [`NoConnector`].
///
/// shortcut: the HTTP connector over `oly-providers` (`HttpProvider`, `BaseUrl`,
/// local discovery) replaces `NoConnector` when that slice (PR #26) lands.
pub fn default_connector() -> Arc<dyn Connector> {
    if cfg!(debug_assertions) && std::env::var("OLY_FAKE_PROVIDER").is_ok_and(|v| v == "1") {
        tracing::warn!("OLY_FAKE_PROVIDER=1: model calls go to the offline fake endpoint");
        return Arc::new(crate::fake::FakeConnector::new());
    }
    Arc::new(NoConnector)
}

/// No model endpoint yet: adding a key fails, local discovery finds nothing.
pub struct NoConnector;

impl Connector for NoConnector {
    fn endpoint(&self, _vendor: Vendor, _base_url: Option<&str>) -> Result<Endpoint, ApiError> {
        Err(ApiError::new("not_implemented"))
    }

    fn connect(
        &self,
        _vendor: Vendor,
        _base_url: &str,
        _key: Option<SecretValue>,
    ) -> Result<Arc<dyn ModelProvider>, ProviderError> {
        Err(ProviderError {
            kind: ProviderErrorKind::Protocol,
            status: None,
            detail: "no HTTP client in this build yet".into(),
            retry_after_ms: None,
        })
    }

    fn detect_local(
        &self,
        _endpoint: Option<(Vendor, String, u16)>,
    ) -> BoxFuture<'_, Result<Vec<LocalFound>, ApiError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn local_owner(&self, _base_url: &str) -> BoxFuture<'_, SocketOwner> {
        Box::pin(async { SocketOwner::Unknown })
    }
}

/// What the error happened in, for the codes of plan §4.
#[derive(Debug, Clone)]
pub struct ErrorContext {
    pub vendor: Vendor,
    pub host: String,
    pub local: bool,
    /// `provider.add_api_key`: a 404 or a bad wire format means "not compatible".
    pub adding: bool,
    pub after_first_byte: bool,
}

/// Plan §4 table. The vendor's `detail` never goes into the error: `params` only
/// carry `vendor`, `host`, `status` and `seconds`.
pub fn provider_error(e: &ProviderError, cx: &ErrorContext) -> ApiError {
    use ProviderErrorKind as K;
    let vendor = vendor_name(cx.vendor);
    let mut retryable = false;
    let mut err = match e.kind {
        K::Network | K::Timeout if cx.after_first_byte => {
            retryable = true;
            ApiError::new("stream_interrupted")
        }
        K::Auth => ApiError::new("invalid_api_key"),
        K::Forbidden => ApiError::new("permission_denied"),
        K::InsufficientQuota => ApiError::new("insufficient_quota"),
        K::RateLimited => {
            retryable = true;
            let err = ApiError::new("rate_limited");
            match e.retry_after_ms {
                Some(ms) => err.with_param("seconds", ms.div_ceil(1000)),
                None => err,
            }
        }
        K::Network if cx.local => {
            retryable = true;
            ApiError::new("local_unreachable")
        }
        K::Network => {
            retryable = true;
            ApiError::new("network_unreachable")
        }
        K::Timeout => {
            retryable = true;
            ApiError::new("timeout")
        }
        K::Tls => ApiError::new("tls_error"),
        K::Overloaded | K::Server => {
            retryable = true;
            ApiError::new("provider_unavailable")
        }
        K::NotFound if cx.adding => ApiError::new("not_openai_compatible"),
        K::NotFound => ApiError::new("model_not_found"),
        K::ContextTooLong => ApiError::new("context_length_exceeded"),
        K::InvalidRequest => ApiError::new("invalid_request"),
        // `oly-providers` never follows a redirect (S-10): a 3xx arrives as `Protocol`.
        K::Protocol if e.status.is_some_and(|s| (300..400).contains(&s)) => {
            ApiError::new("provider_redirect")
        }
        K::Protocol if cx.adding => ApiError::new("not_openai_compatible"),
        _ => ApiError::new("provider_protocol"),
    };
    err.retryable = retryable;
    if let Some(status) = e.status {
        err = err.with_param("status", status);
    }
    err.with_param("vendor", vendor)
        .with_param("host", &cx.host)
}

/// The serde name, e.g. `openai_compat`.
pub fn vendor_name(v: Vendor) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(kind: ProviderErrorKind, status: Option<u16>) -> ProviderError {
        ProviderError {
            kind,
            status,
            detail: "sk-canary-detail".into(),
            retry_after_ms: Some(1500),
        }
    }

    fn cx(local: bool, adding: bool, after: bool) -> ErrorContext {
        ErrorContext {
            vendor: Vendor::OpenaiCompat,
            host: "api.example".into(),
            local,
            adding,
            after_first_byte: after,
        }
    }

    #[test]
    fn plan_table() {
        use ProviderErrorKind as K;
        let code = |k, s, c| provider_error(&err(k, s), &c).code;
        assert_eq!(
            code(K::Auth, Some(401), cx(false, true, false)),
            "invalid_api_key"
        );
        assert_eq!(
            code(K::Network, None, cx(true, false, false)),
            "local_unreachable"
        );
        assert_eq!(
            code(K::Network, None, cx(false, false, false)),
            "network_unreachable"
        );
        assert_eq!(
            code(K::Timeout, None, cx(false, false, true)),
            "stream_interrupted"
        );
        assert_eq!(
            code(K::NotFound, Some(404), cx(false, true, false)),
            "not_openai_compatible"
        );
        assert_eq!(
            code(K::NotFound, Some(404), cx(false, false, false)),
            "model_not_found"
        );
        assert_eq!(
            code(K::Protocol, Some(302), cx(false, true, false)),
            "provider_redirect"
        );
        assert_eq!(
            code(K::Protocol, None, cx(false, false, false)),
            "provider_protocol"
        );
        assert_eq!(
            code(K::Server, Some(500), cx(false, false, false)),
            "provider_unavailable"
        );
        let rl = provider_error(&err(K::RateLimited, Some(429)), &cx(false, false, false));
        assert!(rl.retryable);
        assert_eq!(rl.params["seconds"], "2");
        let json = serde_json::to_string(&rl).unwrap();
        assert!(!json.contains("canary"), "the vendor detail never goes out");
    }
}
