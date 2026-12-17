//! HTTP client, limits, retries and the HTTP → [`ProviderError`] mapping
//! (`docs/arquitetura/m1-plano.md` §4, threat model S-09, S-10, S-13, S-14).

use std::time::Duration;

use reqwest::{Client, RequestBuilder, Response, StatusCode, redirect, tls};
use serde_json::Value;

use crate::base_url::{AddrClass, BaseUrl, GuardedResolver};
use crate::{ProviderError, ProviderErrorKind, UntrustedDetail};

/// Times and retry pacing. `Default` is the M1 plan (§4); tests shrink them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub connect: Duration,
    /// Until the response headers and then until the first body byte.
    pub first_byte: Duration,
    /// Between two body chunks of a stream.
    pub idle: Duration,
    /// Whole `list_models` call (also the key test).
    pub list_total: Duration,
    /// Whole turn; past it the stream ends with `output_truncated`.
    pub max_turn: Duration,
    /// First retry wait; doubles per attempt with jitter, capped at 8 s.
    pub retry_base: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(10),
            first_byte: Duration::from_secs(120),
            idle: Duration::from_secs(60),
            list_total: Duration::from_secs(15),
            max_turn: Duration::from_secs(30 * 60),
            retry_base: Duration::from_millis(500),
        }
    }
}

pub(crate) const MAX_ATTEMPTS: u32 = 3;
const MAX_RETRY_WAIT: Duration = Duration::from_secs(8);
const MAX_RETRY_AFTER: Duration = Duration::from_secs(30);
pub(crate) const MAX_ERROR_BODY: usize = 64 * 1024;
pub(crate) const MAX_LIST_BODY: usize = 8 * 1024 * 1024;
/// Text plus reasoning of one turn; past it the turn ends with `output_truncated`.
pub(crate) const MAX_TURN_TEXT: usize = 16 * 1024 * 1024;
/// Raw stream bytes of one turn (events with no text still count).
pub(crate) const MAX_TURN_RAW: usize = 64 * 1024 * 1024;
pub(crate) const MAX_MODELS: usize = 5_000;
const DETAIL_CHARS: usize = 300;

/// Every provider client: no redirects (S-10), TLS ≥ 1.2 with the OS roots (S-13),
/// the anti-rebinding resolver (S-11) and no proxy for plain `http`.
pub(crate) fn client(
    base: &BaseUrl,
    connect: Duration,
    pinned: std::sync::Arc<std::sync::OnceLock<AddrClass>>,
) -> Result<Client, ProviderError> {
    let mut b = Client::builder()
        .redirect(redirect::Policy::none())
        .connect_timeout(connect)
        .min_tls_version(tls::Version::TLS_1_2)
        .dns_resolver(std::sync::Arc::new(GuardedResolver::new(
            base.is_plain_http(),
            pinned,
        )));
    if base.is_plain_http() {
        b = b.no_proxy();
    }
    b.build().map_err(|e| transport_error(e, None))
}

pub(crate) fn err(
    kind: ProviderErrorKind,
    status: Option<u16>,
    detail: impl Into<String>,
) -> ProviderError {
    ProviderError {
        kind,
        status,
        detail: UntrustedDetail::new(detail),
        retry_after_ms: None,
    }
}

/// Removes the full key from the detail (OpenAI echoes it), then cuts it at 300
/// characters, in that order so a cut cannot leave half a key behind. Partial
/// echoes are the redactor's job (`oly-secrets`). Every error with vendor or
/// network text goes through here before it leaves the crate.
pub(crate) fn scrub(mut e: ProviderError, key: Option<&str>) -> ProviderError {
    let text = e.detail.inner_mut();
    if let Some(k) = key.filter(|k| !k.is_empty()) {
        *text = text.replace(k, "[REDACTED]");
    }
    *text = text.chars().take(DETAIL_CHARS).collect();
    e
}

/// `reqwest` failure without a response. The URL is dropped (`without_url`, S-09).
pub(crate) fn transport_error(e: reqwest::Error, key: Option<&str>) -> ProviderError {
    let e = e.without_url();
    let kind = if e.is_timeout() {
        ProviderErrorKind::Timeout
    } else if is_tls(&e) {
        ProviderErrorKind::Tls
    } else if e.is_decode() {
        ProviderErrorKind::Protocol
    } else {
        ProviderErrorKind::Network
    };
    scrub(err(kind, None, error_chain(&e)), key)
}

fn sources(e: &reqwest::Error) -> impl Iterator<Item = &(dyn std::error::Error + 'static)> {
    std::iter::successors(std::error::Error::source(e), |s| s.source())
}

fn is_tls(e: &reqwest::Error) -> bool {
    sources(e).any(is_rustls)
}

/// tokio-rustls nests the rustls error in io::Errors, whose source() skips it.
fn is_rustls(e: &(dyn std::error::Error + 'static)) -> bool {
    e.is::<rustls::Error>()
        || e.downcast_ref::<std::io::Error>()
            .and_then(|io| io.get_ref())
            .is_some_and(|inner| is_rustls(inner))
}

fn error_chain(e: &reqwest::Error) -> String {
    let mut s = e.to_string();
    for src in sources(e) {
        s.push_str(": ");
        s.push_str(&src.to_string());
    }
    s
}

/// Reads at most `max` bytes of the body; more is `Protocol` (S-14).
pub(crate) async fn read_capped(
    resp: &mut Response,
    max: usize,
    key: Option<&str>,
) -> Result<Vec<u8>, ProviderError> {
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| transport_error(e, key))? {
        if body.len() + chunk.len() > max {
            return Err(err(
                ProviderErrorKind::Protocol,
                Some(resp.status().as_u16()),
                "response body too large",
            ));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn retry_after_ms(resp: &Response) -> Option<u32> {
    let secs: u32 = resp
        .headers()
        .get("retry-after")?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(secs.saturating_mul(1000))
}

/// Non-2xx response → typed error; reads at most 64 KiB within `stall` and keeps
/// only the vendor's message, cut at 300 characters (S-09, S-14).
pub(crate) async fn status_error(
    mut resp: Response,
    stall: Duration,
    key: Option<&str>,
) -> ProviderError {
    let status = resp.status().as_u16();
    let retry_after = retry_after_ms(&resp);
    if resp.status().is_redirection() {
        // Never followed (S-10); only the target host, never the full Location.
        let host = resp
            .headers()
            .get("location")
            .and_then(|l| l.to_str().ok())
            .and_then(|l| reqwest::Url::parse(l).ok())
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_default();
        return scrub(
            err(
                ProviderErrorKind::Protocol,
                Some(status),
                format!("redirect to {host} refused"),
            ),
            key,
        );
    }
    // A server that sends the headers of an error and then trickles the body
    // must not hold the turn.
    let body = match tokio::time::timeout(stall, read_capped(&mut resp, MAX_ERROR_BODY, key)).await
    {
        Ok(body) => body.unwrap_or_default(),
        Err(_) => {
            // Keep the status's own kind (401 stays Auth, never retried).
            let mut e = err(
                kind_for(Some(status), "", ""),
                Some(status),
                "error body stalled",
            );
            e.retry_after_ms = retry_after;
            return e;
        }
    };
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let (hint, msg) = error_fields(&v);
    let msg = if msg.is_empty() {
        String::from_utf8_lossy(&body).into_owned()
    } else {
        msg
    };
    let mut e = err(kind_for(Some(status), &hint, &msg), Some(status), msg);
    e.retry_after_ms = retry_after;
    scrub(e, key)
}

/// `(type/code/status hints, message)` from the three vendors' error bodies:
/// `{"error":{"type"|"code"|"status","message","details":[{"reason"}]}}`,
/// also wrapped in an array (Gemini streaming).
pub(crate) fn error_fields(v: &Value) -> (String, String) {
    let v = v.as_array().and_then(|a| a.first()).unwrap_or(v);
    let e = v.get("error").unwrap_or(v);
    let mut hint = String::new();
    for k in ["type", "code", "status"] {
        match e.get(k) {
            Some(Value::String(s)) => hint.push_str(s),
            Some(Value::Number(n)) => hint.push_str(&n.to_string()),
            _ => {}
        }
        hint.push(' ');
    }
    for d in e
        .get("details")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(r) = d.get("reason").and_then(Value::as_str) {
            hint.push_str(r);
            hint.push(' ');
        }
    }
    let msg = match e.get("message") {
        Some(Value::String(s)) => s.clone(),
        _ => match e {
            Value::String(s) => s.clone(),
            _ => String::new(),
        },
    };
    (hint, msg)
}

/// Error kind from the HTTP status, refined by the vendor's type/code and message.
/// Without a status (error inside a 200 stream), only the hints decide.
pub(crate) fn kind_for(status: Option<u16>, hint: &str, msg: &str) -> ProviderErrorKind {
    use ProviderErrorKind::*;
    let hint = hint.to_ascii_lowercase();
    let msg = msg.to_ascii_lowercase();
    // OpenAI 429 codes since 2026: `credit_balance_exhausted`, `*_spend_limit_exceeded`,
    // `organization_usage_limit_exceeded`; Anthropic says "credit balance" in a 400.
    let quota = [
        "insufficient_quota",
        "credit_balance",
        "spend_limit",
        "usage_limit",
    ]
    .iter()
    .any(|q| hint.contains(q))
        || msg.contains("credit balance");
    let too_long = hint.contains("context_length_exceeded")
        || hint.contains("request_too_large")
        || msg.contains("prompt is too long")
        || msg.contains("maximum context length")
        || msg.contains("context window")
        || msg.contains("exceeds the maximum number of tokens");
    let bad_key = hint.contains("api_key_invalid") || hint.contains("invalid_api_key");
    // OpenRouter puts the HTTP code inside a 200 stream: `{"error":{"code":502}}`.
    let status = status.or_else(|| hint.split_whitespace().find_map(|w| w.parse::<u16>().ok()));
    match status {
        Some(401) => Auth,
        Some(402) => InsufficientQuota,
        Some(403) => Forbidden,
        Some(404) => NotFound,
        Some(408) => Timeout,
        Some(413) => ContextTooLong,
        Some(429) if quota => InsufficientQuota,
        Some(429) => RateLimited,
        Some(503 | 529) => Overloaded,
        Some(500..=599) => Server,
        Some(300..=399) => Protocol,
        Some(400..=499) if bad_key => Auth,
        Some(400..=499) if quota => InsufficientQuota,
        Some(400..=499) if too_long => ContextTooLong,
        Some(400..=499) => InvalidRequest,
        Some(_) => Protocol,
        None if bad_key || hint.contains("authentication") => Auth,
        None if hint.contains("permission") => Forbidden,
        None if quota => InsufficientQuota,
        None if hint.contains("overloaded") || hint.contains("unavailable") => Overloaded,
        None if hint.contains("rate_limit") || hint.contains("resource_exhausted") => RateLimited,
        None if hint.contains("not_found") => NotFound,
        None if too_long => ContextTooLong,
        None if hint.contains("invalid_request") || hint.contains("invalid_argument") => {
            InvalidRequest
        }
        None => Server,
    }
}

/// Sends with retries (plan §4): up to [`MAX_ATTEMPTS`], `Retry-After` honoured up
/// to 30 s. Only when the request surely did not run, so a turn is never billed
/// twice: a connection that never opened (refused, DNS, connect timeout), or an
/// error status with a `retryable()` kind (429, 5xx, 529). A reset or a timeout
/// after the request went out is returned as is.
pub(crate) async fn send_with_retry(
    build: impl Fn() -> RequestBuilder,
    limits: &Limits,
    key: Option<&str>,
) -> Result<Response, ProviderError> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let (e, may_retry) = match tokio::time::timeout(limits.first_byte, build().send()).await {
            Err(_) => {
                let e = err(
                    ProviderErrorKind::Timeout,
                    None,
                    "no response headers in time",
                );
                (e, false)
            }
            Ok(Err(e)) => {
                let never_connected = e.is_connect();
                let e = transport_error(e, key);
                let retry = never_connected && e.kind.retryable();
                (e, retry)
            }
            Ok(Ok(r)) if r.status() == StatusCode::OK => return Ok(r),
            Ok(Ok(r)) => {
                let e = status_error(r, limits.idle, key).await;
                let retry = e.kind.retryable();
                (e, retry)
            }
        };
        let after = e.retry_after_ms.map(|ms| Duration::from_millis(ms.into()));
        if attempt >= MAX_ATTEMPTS || !may_retry || after.is_some_and(|a| a > MAX_RETRY_AFTER) {
            return Err(e);
        }
        tokio::time::sleep(after.unwrap_or_else(|| backoff(limits.retry_base, attempt))).await;
    }
}

/// `base × 2^(attempt-1)`, capped at 8 s, scaled by a jitter in [0.5, 1).
fn backoff(base: Duration, attempt: u32) -> Duration {
    use std::hash::{BuildHasher, Hasher};
    let exp = base
        .saturating_mul(1 << (attempt - 1).min(16))
        .min(MAX_RETRY_WAIT);
    let r = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    exp.mul_f64(0.5 + (r % 1000) as f64 / 2000.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ProviderErrorKind::*;

    fn kind(status: Option<u16>, body: &str) -> ProviderErrorKind {
        let (h, m) = error_fields(&serde_json::from_str(body).unwrap());
        kind_for(status, &h, &m)
    }

    #[test]
    fn vendor_error_bodies_map_to_kinds() {
        let openai = |code: &str, t: &str| {
            format!(r#"{{"error":{{"message":"m","type":"{t}","param":null,"code":"{code}"}}}}"#)
        };
        assert_eq!(
            kind(
                Some(401),
                &openai("invalid_api_key", "invalid_request_error")
            ),
            Auth
        );
        assert_eq!(
            kind(
                Some(429),
                &openai("insufficient_quota", "insufficient_quota")
            ),
            InsufficientQuota
        );
        assert_eq!(
            kind(Some(429), &openai("rate_limit_exceeded", "requests")),
            RateLimited
        );
        assert_eq!(
            kind(
                Some(429),
                &openai("credit_balance_exhausted", "insufficient_quota")
            ),
            InsufficientQuota
        );
        assert_eq!(
            kind(
                Some(429),
                &openai("monthly_spend_limit_exceeded", "requests")
            ),
            InsufficientQuota
        );
        assert_eq!(
            kind(
                Some(400),
                &openai("context_length_exceeded", "invalid_request_error")
            ),
            ContextTooLong
        );
        let anthropic = |t: &str, m: &str| {
            format!(r#"{{"type":"error","error":{{"type":"{t}","message":"{m}"}}}}"#)
        };
        assert_eq!(
            kind(Some(529), &anthropic("overloaded_error", "Overloaded")),
            Overloaded
        );
        assert_eq!(
            kind(
                Some(400),
                &anthropic(
                    "invalid_request_error",
                    "Your credit balance is too low to access the Anthropic API."
                )
            ),
            InsufficientQuota
        );
        assert_eq!(
            kind(
                Some(400),
                &anthropic(
                    "invalid_request_error",
                    "prompt is too long: 210000 tokens > 200000 maximum"
                )
            ),
            ContextTooLong
        );
        assert_eq!(
            kind(Some(404), &anthropic("not_found_error", "model: x")),
            NotFound
        );
        assert_eq!(
            kind(None, &anthropic("overloaded_error", "Overloaded")),
            Overloaded
        );
        assert_eq!(kind(None, &anthropic("api_error", "Internal")), Server);
        let gemini = r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"API_KEY_INVALID"}]}}"#;
        assert_eq!(kind(Some(400), gemini), Auth);
        assert_eq!(
            kind(
                Some(429),
                r#"[{"error":{"code":429,"message":"q","status":"RESOURCE_EXHAUSTED"}}]"#
            ),
            RateLimited
        );
        assert_eq!(
            kind(
                Some(503),
                r#"{"error":{"code":503,"message":"overloaded","status":"UNAVAILABLE"}}"#
            ),
            Overloaded
        );
        assert_eq!(
            kind(
                Some(400),
                r#"{"error":{"code":400,"message":"bad","status":"INVALID_ARGUMENT"}}"#
            ),
            InvalidRequest
        );
        assert_eq!(
            kind(
                None,
                r#"{"error":{"code":502,"message":"Provider returned error"}}"#
            ),
            Server
        );
        assert_eq!(
            kind(
                Some(402),
                r#"{"error":{"code":402,"message":"Insufficient credits"}}"#
            ),
            InsufficientQuota
        );
        assert_eq!(kind(Some(500), "null"), Server);
        assert_eq!(kind(Some(302), "null"), Protocol);
    }

    #[test]
    fn backoff_doubles_with_jitter_and_caps() {
        let b = Duration::from_millis(500);
        for _ in 0..50 {
            let d1 = backoff(b, 1);
            assert!(d1 >= Duration::from_millis(250) && d1 < b);
            let d2 = backoff(b, 2);
            assert!(d2 >= b && d2 < 2 * b);
            assert!(backoff(b, 10) < MAX_RETRY_WAIT);
        }
    }

    #[test]
    fn scrub_removes_the_full_key_before_cutting() {
        let key = "sk-canary-0123456789";
        // The key straddles the 300-character cut: cutting first would keep "sk-canary-".
        let e = scrub(
            err(Auth, Some(401), format!("{}{key} tail", "x".repeat(290))),
            Some(key),
        );
        let shown = e.detail.redact_with(str::to_owned);
        assert!(!shown.contains("sk-can"), "{shown}");
        assert_eq!(shown.chars().count(), DETAIL_CHARS);
    }
}
