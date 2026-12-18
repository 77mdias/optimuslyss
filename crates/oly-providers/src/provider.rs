//! [`HttpProvider`]: the one [`ModelProvider`] for the three wire formats.

use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use futures_core::future::BoxFuture;
use futures_core::stream::BoxStream;
use oly_domain::{ReasoningEffort, Vendor};
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use reqwest::{Client, Response, StatusCode, Url};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;

use crate::base_url::{AddrClass, BaseUrl};
use crate::http::{self, Limits, err};
use crate::sse::{SseEvent, SseParser};
use crate::{
    FinishReason, ModelProvider, ProviderError, ProviderErrorKind, ProviderEvent, RemoteModel,
    ToolCall, TurnRequest, WireState, anthropic, gemini, openai,
};

/// `max_tokens` when the catalog has none for the model (plan §4: always sent).
pub const DEFAULT_MAX_OUTPUT_TOKENS: u32 = 8_192;

/// What a reasoning level becomes on the wire for one model, from the catalog
/// (`oly-catalog` model meta, plan §4 and D11): a JSON object deep-merged into the
/// request body, e.g. `{"thinking":{"type":"adaptive","display":"summarized"},
/// "output_config":{"effort":"high"}}` or `{"generationConfig":{"thinkingConfig":
/// {"thinkingLevel":"low","includeThoughts":true}}}`. Called with the model id;
/// `None` sends nothing, so the model's default applies.
pub type ReasoningWire = Arc<dyn Fn(&str, ReasoningEffort) -> Option<Value> + Send + Sync>;

pub struct ProviderConfig {
    pub vendor: Vendor,
    pub base_url: BaseUrl,
    /// `None` for Ollama and LM Studio, which never get a key (S-16).
    pub api_key: Option<SecretString>,
    pub reasoning: Option<ReasoningWire>,
    pub limits: Limits,
    /// Address class stored when the provider was added. `None` only on the first
    /// connection (`provider.add_api_key`, local detection): the first lookup pins
    /// it, and [`HttpProvider::address_class`] gives it to store after the test.
    pub address_class: Option<AddrClass>,
}

/// Fixed endpoint of each API vendor, with the version path. `None` for the ones
/// whose URL the user gives (`openai_compat`) or detection finds (local).
pub fn default_base_url(vendor: Vendor) -> Option<BaseUrl> {
    let url = match vendor {
        Vendor::Anthropic => "https://api.anthropic.com/v1",
        Vendor::Openai => "https://api.openai.com/v1",
        Vendor::Gemini => "https://generativelanguage.googleapis.com/v1beta",
        Vendor::Openrouter => "https://openrouter.ai/api/v1",
        _ => return None,
    };
    BaseUrl::parse(url).ok()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wire {
    Anthropic,
    /// With the name of the max-output field the server accepts.
    OpenAi(&'static str),
    Gemini,
}

/// HTTP client of one configured provider. Cheap to clone.
#[derive(Clone)]
pub struct HttpProvider(Arc<Inner>);

struct Inner {
    wire: Wire,
    base: BaseUrl,
    client: Client,
    headers: HeaderMap,
    key: Option<SecretString>,
    reasoning: Option<ReasoningWire>,
    limits: Limits,
    pinned: Arc<OnceLock<AddrClass>>,
}

impl std::fmt::Debug for HttpProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpProvider")
            .field("base_url", &self.0.base.as_str())
            .finish_non_exhaustive()
    }
}

impl HttpProvider {
    pub fn new(cfg: ProviderConfig) -> Result<Self, ProviderError> {
        let invalid = |m: &str| err(ProviderErrorKind::InvalidRequest, None, m);
        let wire = match cfg.vendor {
            Vendor::Anthropic => Wire::Anthropic,
            Vendor::Gemini => Wire::Gemini,
            Vendor::Openai | Vendor::Openrouter => Wire::OpenAi("max_completion_tokens"),
            Vendor::OpenaiCompat | Vendor::Ollama | Vendor::Lmstudio => Wire::OpenAi("max_tokens"),
            _ => return Err(invalid("vendor has no HTTP model API")),
        };
        if matches!(cfg.vendor, Vendor::Ollama | Vendor::Lmstudio) && cfg.api_key.is_some() {
            return Err(invalid("local providers never get a key"));
        }
        let mut headers = HeaderMap::new();
        if wire == Wire::Anthropic {
            headers.insert(
                "anthropic-version",
                HeaderValue::from_static(anthropic::VERSION),
            );
        }
        if let Some(key) = &cfg.api_key {
            let (name, value) = match wire {
                Wire::Anthropic => (
                    HeaderName::from_static("x-api-key"),
                    key.expose_secret().to_owned(),
                ),
                Wire::Gemini => (
                    HeaderName::from_static("x-goog-api-key"),
                    key.expose_secret().to_owned(),
                ),
                Wire::OpenAi(_) => (
                    reqwest::header::AUTHORIZATION,
                    format!("Bearer {}", key.expose_secret()),
                ),
            };
            let mut value = HeaderValue::from_str(&value)
                .map_err(|_| invalid("the key has invalid characters"))?;
            value.set_sensitive(true);
            headers.insert(name, value);
        }
        let literal = cfg.base_url.ip_class();
        if literal.is_some() && cfg.address_class.is_some() && literal != cfg.address_class {
            return Err(invalid("the stored address class does not match the URL"));
        }
        let pinned = Arc::new(OnceLock::new());
        if let Some(c) = literal.or(cfg.address_class) {
            let _ = pinned.set(c);
        }
        Ok(Self(Arc::new(Inner {
            wire,
            client: http::client(&cfg.base_url, cfg.limits.connect, pinned.clone())?,
            pinned,
            base: cfg.base_url,
            headers,
            key: cfg.api_key,
            reasoning: cfg.reasoning,
            limits: cfg.limits,
        })))
    }
}

impl HttpProvider {
    /// The host's address class once known (IP literal, stored, or after the
    /// first request). Store it with the provider and pass it back in
    /// [`ProviderConfig::address_class`].
    pub fn address_class(&self) -> Option<AddrClass> {
        self.0.pinned.get().copied()
    }
}

impl ModelProvider for HttpProvider {
    fn list_models(&self) -> BoxFuture<'_, Result<Vec<RemoteModel>, ProviderError>> {
        let inner = &self.0;
        Box::pin(async move {
            tokio::time::timeout(inner.limits.list_total, inner.list_models())
                .await
                .unwrap_or_else(|_| {
                    Err(err(
                        ProviderErrorKind::Timeout,
                        None,
                        "model list took too long",
                    ))
                })
        })
    }

    fn stream(&self, req: TurnRequest) -> BoxStream<'static, Result<ProviderEvent, ProviderError>> {
        Box::pin(futures_util::stream::unfold(
            State::Start(self.0.clone(), req),
            step,
        ))
    }
}

impl Inner {
    fn key(&self) -> Option<&str> {
        self.key.as_ref().map(|k| k.expose_secret())
    }

    async fn list_models(&self) -> Result<Vec<RemoteModel>, ProviderError> {
        let key = self.key();
        let mut all = Vec::new();
        let mut page: Option<String> = None;
        loop {
            let mut url = self.base.join(&["models"]);
            match (self.wire, &page) {
                (Wire::Anthropic, p) => {
                    url.query_pairs_mut().append_pair("limit", "1000");
                    if let Some(p) = p {
                        url.query_pairs_mut().append_pair("after_id", p);
                    }
                }
                (Wire::Gemini, p) => {
                    url.query_pairs_mut().append_pair("pageSize", "1000");
                    if let Some(p) = p {
                        url.query_pairs_mut().append_pair("pageToken", p);
                    }
                }
                (Wire::OpenAi(_), _) => {}
            }
            let mut resp = self
                .client
                .get(url)
                .headers(self.headers.clone())
                .send()
                .await
                .map_err(|e| http::transport_error(e, key))?;
            if resp.status() != StatusCode::OK {
                return Err(http::status_error(resp, self.limits.idle, key).await);
            }
            let body = http::read_capped(&mut resp, http::MAX_LIST_BODY, key).await?;
            let v: Value = serde_json::from_slice(&body)
                .ok()
                .filter(Value::is_object)
                .ok_or_else(|| {
                    err(
                        ProviderErrorKind::Protocol,
                        Some(200),
                        "model list is not a JSON object",
                    )
                })?;
            let (models, next) = match self.wire {
                Wire::Anthropic => anthropic::models(&v),
                Wire::Gemini => gemini::models(&v),
                Wire::OpenAi(_) if v.get("data").is_none() => {
                    return Err(err(
                        ProviderErrorKind::Protocol,
                        Some(200),
                        "model list has no `data`",
                    ));
                }
                Wire::OpenAi(_) => (openai::models(&v), None),
            };
            // Page size before the chat-model filter: a Gemini page of embeddings is not the end.
            let list_key = if self.wire == Wire::Gemini {
                "models"
            } else {
                "data"
            };
            let empty = v[list_key].as_array().is_none_or(Vec::is_empty);
            all.extend(models);
            if all.len() >= http::MAX_MODELS {
                all.truncate(http::MAX_MODELS);
                return Ok(all);
            }
            match next {
                Some(n) if !empty => page = Some(n),
                _ => return Ok(all),
            }
        }
    }

    async fn open(self: Arc<Self>, req: TurnRequest) -> Result<Open, ProviderError> {
        let max = req.max_output_tokens.unwrap_or(DEFAULT_MAX_OUTPUT_TOKENS);
        let (url, mut body, decoder): (Url, Value, Box<dyn Decoder>) = match self.wire {
            Wire::Anthropic => (
                self.base.join(&["messages"]),
                anthropic::body(&req, max),
                Box::<anthropic::MessagesDecoder>::default(),
            ),
            Wire::OpenAi(field) => (
                self.base.join(&["chat", "completions"]),
                openai::body(&req, field, max),
                Box::<openai::ChatDecoder>::default(),
            ),
            Wire::Gemini => {
                let model = req.model.strip_prefix("models/").unwrap_or(&req.model);
                let mut url = self
                    .base
                    .join(&["models", &format!("{model}:streamGenerateContent")]);
                url.query_pairs_mut().append_pair("alt", "sse");
                (
                    url,
                    gemini::body(&req, max),
                    Box::<gemini::GenerateDecoder>::default(),
                )
            }
        };
        if let (Some(effort), Some(wire)) = (req.reasoning, &self.reasoning)
            && let Some(extra) = wire(&req.model, effort)
        {
            merge(&mut body, extra);
        }
        let bytes = serde_json::to_vec(&body).unwrap_or_default();
        let resp = http::send_with_retry(
            || {
                self.client
                    .post(url.clone())
                    .headers(self.headers.clone())
                    .header(CONTENT_TYPE, "application/json")
                    .body(bytes.clone())
            },
            &self.limits,
            self.key(),
        )
        .await?;
        let sse = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/event-stream"));
        if !sse {
            return Err(err(
                ProviderErrorKind::Protocol,
                Some(200),
                "expected an event stream",
            ));
        }
        Ok(Open {
            deadline: Instant::now() + self.limits.max_turn,
            inner: self,
            resp,
            sse: SseParser::default(),
            decoder,
            queue: VecDeque::new(),
            got_byte: false,
            text: 0,
            raw: 0,
            ended: false,
        })
    }
}

/// Deep-merges `src` into `dst` (objects key by key, anything else replaced).
fn merge(dst: &mut Value, src: Value) {
    match (dst, src) {
        (Value::Object(d), Value::Object(s)) => {
            for (k, v) in s {
                merge(d.entry(k).or_insert(Value::Null), v);
            }
        }
        (d, s) => *d = s,
    }
}

/// One wire format's event decoder.
pub(crate) trait Decoder: Send {
    /// One SSE event → provider events; `Ok(true)` at the format's end marker.
    fn event(&mut self, ev: &SseEvent, out: &mut Vec<ProviderEvent>)
    -> Result<bool, ProviderError>;
    /// The body ended without an end marker.
    fn eof(&mut self, out: &mut Vec<ProviderEvent>) -> Result<(), ProviderError>;
}

pub(crate) fn count(n: u64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// `call_<ULID>` (48-bit milliseconds + 80 random bits, Crockford base32) for a
/// call the vendor sent without an id; unique across turns. Same scheme as
/// `oly_core::new_id`, which this crate cannot depend on.
pub(crate) fn call_id() -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        & ((1 << 48) - 1);
    let mut rand = [0u8; 16];
    getrandom::fill(&mut rand[6..]).expect("OS random source");
    let mut n = (ms << 80) | u128::from_be_bytes(rand);
    let mut out = [0u8; 26];
    for c in out.iter_mut().rev() {
        *c = ALPHABET[(n & 31) as usize];
        n >>= 5;
    }
    format!("call_{}", String::from_utf8_lossy(&out))
}

/// Tool arguments as the model wrote them: a JSON object, or the raw text.
/// Nothing at all means no arguments (Anthropic streams `""` for an empty input).
pub(crate) fn tool_input(raw: &str) -> Result<Value, String> {
    if raw.trim().is_empty() {
        return Ok(Value::Object(Default::default()));
    }
    match serde_json::from_str::<Value>(raw) {
        Ok(v) if v.is_object() => Ok(v),
        _ => Err(raw.to_owned()),
    }
}

/// Arguments to send back with a past call. Invalid ones go back as `{}`: the
/// vendors want an object there (Ollama answers 400 to unparsable arguments in
/// the history), and the call's result already says `invalid_tool_arguments`.
pub(crate) fn sent_input(c: &ToolCall) -> Value {
    c.input
        .clone()
        .unwrap_or_else(|_| Value::Object(Default::default()))
}

/// The state's data when `wire` produced it; another wire format's state is dropped.
pub(crate) fn own_state<'a>(wire: &str, s: &'a Option<WireState>) -> Option<&'a Value> {
    s.as_ref().filter(|s| s.wire == wire).map(|s| &s.data)
}

pub(crate) fn parse_json(data: &str) -> Result<Value, ProviderError> {
    serde_json::from_str(data).map_err(|_| {
        err(
            ProviderErrorKind::Protocol,
            None,
            "stream event is not JSON",
        )
    })
}

pub(crate) fn cut_short() -> ProviderError {
    err(
        ProviderErrorKind::Network,
        None,
        "stream ended before its end marker",
    )
}

/// Error object sent inside a 200 stream.
pub(crate) fn stream_error(v: &Value) -> ProviderError {
    let (hint, msg) = http::error_fields(v);
    err(http::kind_for(None, &hint, &msg), None, msg)
}

enum State {
    Start(Arc<Inner>, TurnRequest),
    Open(Box<Open>),
    Done,
}

struct Open {
    inner: Arc<Inner>,
    resp: Response,
    sse: SseParser,
    decoder: Box<dyn Decoder>,
    queue: VecDeque<Result<ProviderEvent, ProviderError>>,
    got_byte: bool,
    /// Text and reasoning bytes so far.
    text: usize,
    /// Raw body bytes so far.
    raw: usize,
    deadline: Instant,
    ended: bool,
}

type Item = Result<ProviderEvent, ProviderError>;

async fn step(state: State) -> Option<(Item, State)> {
    let mut open = match state {
        State::Done => return None,
        State::Start(inner, req) => match inner.open(req).await {
            Ok(o) => Box::new(o),
            Err(e) => return Some((Err(e), State::Done)),
        },
        State::Open(o) => o,
    };
    loop {
        if let Some(item) = open.queue.pop_front() {
            let last = matches!(item, Err(_) | Ok(ProviderEvent::Finish(_)));
            return Some((item, if last { State::Done } else { State::Open(open) }));
        }
        if open.ended {
            return None;
        }
        open.read().await;
    }
}

impl Open {
    fn end(&mut self, item: Item) {
        let key = self.inner.key.as_ref().map(|k| k.expose_secret());
        self.queue.push_back(item.map_err(|e| http::scrub(e, key)));
        self.ended = true;
    }

    fn truncated(&mut self) {
        self.end(Ok(ProviderEvent::Finish(FinishReason::Other(
            "output_truncated".into(),
        ))));
    }

    /// Reads one body chunk (first-byte, idle and turn timers) and decodes it.
    async fn read(&mut self) {
        let now = Instant::now();
        if now >= self.deadline {
            return self.truncated();
        }
        let wait = if self.got_byte {
            self.inner.limits.idle
        } else {
            self.inner.limits.first_byte
        };
        let chunk =
            match tokio::time::timeout(wait.min(self.deadline - now), self.resp.chunk()).await {
                Err(_) if Instant::now() >= self.deadline => return self.truncated(),
                Err(_) => {
                    return self.end(Err(err(
                        ProviderErrorKind::Timeout,
                        None,
                        "the stream stopped sending data",
                    )));
                }
                Ok(Err(e)) => return self.end(Err(http::transport_error(e, None))),
                Ok(Ok(c)) => c,
            };
        let mut events = Vec::new();
        let parsed = match &chunk {
            Some(bytes) => {
                self.got_byte = true;
                self.raw += bytes.len();
                if self.raw > http::MAX_TURN_RAW {
                    return self.end(Err(err(
                        ProviderErrorKind::Protocol,
                        None,
                        "stream too large",
                    )));
                }
                self.sse.push(bytes, &mut events)
            }
            None => {
                self.sse.finish();
                Ok(())
            }
        };
        if let Err(m) = parsed {
            return self.end(Err(err(ProviderErrorKind::Protocol, None, m)));
        }
        for ev in &events {
            let mut out = Vec::new();
            let result = self.decoder.event(ev, &mut out);
            for e in out {
                if let ProviderEvent::TextDelta(t) | ProviderEvent::ReasoningDelta(t) = &e {
                    self.text += t.len();
                    if self.text > http::MAX_TURN_TEXT {
                        return self.truncated();
                    }
                }
                self.queue.push_back(Ok(e));
            }
            match result {
                Ok(false) => {}
                Ok(true) => {
                    self.ended = true;
                    return;
                }
                Err(e) => return self.end(Err(e)),
            }
        }
        if chunk.is_none() {
            let mut out = Vec::new();
            let result = self.decoder.eof(&mut out);
            self.queue.extend(out.into_iter().map(Ok));
            match result {
                Ok(()) => self.ended = true,
                Err(e) => self.end(Err(e)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merge_is_deep() {
        let mut b = json!({"model": "m", "generationConfig": {"maxOutputTokens": 10}});
        merge(
            &mut b,
            json!({"generationConfig": {"thinkingConfig": {"thinkingLevel": "low"}}}),
        );
        assert_eq!(
            b,
            json!({"model": "m", "generationConfig": {"maxOutputTokens": 10, "thinkingConfig": {"thinkingLevel": "low"}}})
        );
    }

    #[test]
    fn call_ids_are_ulids_and_unique() {
        let (a, b) = (call_id(), call_id());
        assert_ne!(a, b);
        assert_eq!(a.len(), 5 + 26);
        assert!(a.starts_with("call_"));
    }

    #[test]
    fn tool_input_keeps_raw_text_when_not_an_object() {
        assert_eq!(tool_input(""), Ok(json!({})));
        assert_eq!(tool_input(r#"{"a":1}"#), Ok(json!({"a": 1})));
        assert_eq!(tool_input("{\"a\":"), Err("{\"a\":".into()));
        assert_eq!(tool_input("[1]"), Err("[1]".into()));
    }

    #[test]
    fn local_vendor_refuses_a_key() {
        let cfg = ProviderConfig {
            vendor: Vendor::Ollama,
            base_url: BaseUrl::parse("http://127.0.0.1:11434/v1").unwrap(),
            api_key: Some(SecretString::from("sk-x")),
            reasoning: None,
            limits: Limits::default(),
            address_class: None,
        };
        assert_eq!(
            HttpProvider::new(cfg).unwrap_err().kind,
            ProviderErrorKind::InvalidRequest
        );
    }
}
