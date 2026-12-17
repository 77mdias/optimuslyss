//! Stand-ins for tests and the dev demo (`OLY_FAKE_PROVIDER=1` in debug builds):
//! a scripted model endpoint, a host that answers confirmations, and, behind
//! `test-util`, an in-memory OS vault. None of them is picked by a release build.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use futures_util::stream::{self, BoxStream, StreamExt};
use oly_domain::{ApiError, TokenUsage, Vendor};
use oly_providers::{
    FinishReason, ModelProvider, ProviderError, ProviderErrorKind, ProviderEvent, RemoteModel,
    Role, TurnRequest,
};

use crate::Host;
use crate::connector::{Client, ConnectRequest, Connector, Endpoint, LocalFound};
use oly_providers::SocketOwner;

/// One step of a scripted turn.
#[derive(Debug, Clone)]
pub enum Step {
    Event(ProviderEvent),
    Error(ProviderError),
    Sleep(Duration),
    /// Waits forever (until the turn is cancelled).
    Hang,
    /// Panics inside the turn task (tests the cleanup of a crashed turn).
    Panic,
}

#[derive(Default)]
struct Shared {
    turns: Mutex<VecDeque<Vec<Step>>>,
    requests: Mutex<Vec<TurnRequest>>,
    owner: Mutex<Option<SocketOwner>>,
    models: Mutex<Vec<String>>,
}

/// Offline endpoint: plays the scripts given with [`Self::push_turn`], else
/// echoes the last user message in small deltas. A key containing `invalid`
/// fails the model list with `Auth`, echoing the key in the vendor detail
/// (as OpenAI does), so the redaction can be tested.
#[derive(Clone, Default)]
pub struct FakeConnector(Arc<Shared>);

impl FakeConnector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_turn(&self, steps: Vec<Step>) {
        self.0.turns.lock().unwrap().push_back(steps);
    }

    /// Every turn request received, in order.
    pub fn requests(&self) -> Vec<TurnRequest> {
        self.0.requests.lock().unwrap().clone()
    }

    pub fn set_local_owner(&self, owner: SocketOwner) {
        *self.0.owner.lock().unwrap() = Some(owner);
    }

    /// Models listed by every provider (default: `fake-model`).
    pub fn set_models(&self, models: &[&str]) {
        *self.0.models.lock().unwrap() = models.iter().map(|m| m.to_string()).collect();
    }

    fn owner(&self) -> SocketOwner {
        self.0
            .owner
            .lock()
            .unwrap()
            .unwrap_or(SocketOwner::SameUser)
    }
}

impl Connector for FakeConnector {
    fn endpoint(&self, vendor: Vendor, base_url: Option<&str>) -> Result<Endpoint, ApiError> {
        let default = match vendor {
            Vendor::Anthropic => Some("https://api.anthropic.com/v1"),
            Vendor::Openai => Some("https://api.openai.com/v1"),
            Vendor::Gemini => Some("https://generativelanguage.googleapis.com/v1beta"),
            Vendor::Openrouter => Some("https://openrouter.ai/api/v1"),
            _ => None,
        };
        let bad = || ApiError::new("invalid_base_url");
        let url = url::Url::parse(base_url.or(default).ok_or_else(bad)?).map_err(|_| bad())?;
        let loopback = matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
        if !(url.scheme() == "https" || url.scheme() == "http" && loopback)
            || !url.username().is_empty()
            || url.query().is_some()
        {
            return Err(bad());
        }
        Ok(Endpoint {
            base_url: url.as_str().trim_end_matches('/').to_owned(),
            origin: url.origin().ascii_serialization(),
            host: url.host_str().unwrap_or_default().to_owned(),
        })
    }

    fn connect(&self, req: ConnectRequest<'_>) -> Result<Client, ProviderError> {
        Ok(Client {
            model: Arc::new(FakeProvider {
                shared: self.0.clone(),
                bad_key: req
                    .key
                    .filter(|k| k.expose().contains("invalid"))
                    .map(|k| k.expose().to_owned()),
            }),
            pinned: Arc::new(|| Some(oly_providers::AddrClass::Public)),
        })
    }

    fn detect_local(
        &self,
        endpoint: Option<(Vendor, String, u16)>,
    ) -> BoxFuture<'_, Result<Vec<LocalFound>, ApiError>> {
        let found = match endpoint {
            None => LocalFound {
                vendor: Vendor::Ollama,
                base_url: "http://127.0.0.1:11434/v1".into(),
                owner: self.owner(),
            },
            Some((vendor, host, port)) => LocalFound {
                vendor,
                base_url: format!("http://{host}:{port}/v1"),
                owner: self.owner(),
            },
        };
        Box::pin(async move { Ok(vec![found]) })
    }

    fn local_owner(&self, _base_url: &str) -> BoxFuture<'_, SocketOwner> {
        let owner = self.owner();
        Box::pin(async move { owner })
    }
}

struct FakeProvider {
    shared: Arc<Shared>,
    bad_key: Option<String>,
}

impl ModelProvider for FakeProvider {
    fn list_models(&self) -> BoxFuture<'_, Result<Vec<RemoteModel>, ProviderError>> {
        let result = match &self.bad_key {
            Some(key) => Err(ProviderError {
                kind: ProviderErrorKind::Auth,
                status: Some(401),
                detail: oly_providers::UntrustedDetail::new(format!(
                    "Incorrect API key provided: {key}"
                )),
                retry_after_ms: None,
            }),
            None => {
                let mut ids = self.shared.models.lock().unwrap().clone();
                if ids.is_empty() {
                    ids.push("fake-model".into());
                }
                Ok(ids
                    .into_iter()
                    .map(|id| RemoteModel {
                        id,
                        label: None,
                        context_window: None,
                    })
                    .collect())
            }
        };
        Box::pin(async move { result })
    }

    fn stream(&self, req: TurnRequest) -> BoxStream<'static, Result<ProviderEvent, ProviderError>> {
        let script = self.shared.turns.lock().unwrap().pop_front();
        let steps = script.unwrap_or_else(|| echo(&req));
        self.shared.requests.lock().unwrap().push(req);
        stream::iter(steps)
            .then(|step| async move {
                match step {
                    Step::Event(e) => Some(Ok(e)),
                    Step::Error(e) => Some(Err(e)),
                    Step::Sleep(d) => {
                        tokio::time::sleep(d).await;
                        None
                    }
                    Step::Hang => std::future::pending().await,
                    Step::Panic => panic!("scripted panic"),
                }
            })
            .filter_map(|e| async move { e })
            .boxed()
    }
}

/// "Eco: <last user message>" in 4-character deltas, 15 ms apart, then usage.
fn echo(req: &TurnRequest) -> Vec<Step> {
    let last = req
        .messages
        .iter()
        .rev()
        .find(|m| m.role == Role::User)
        .map_or("", |m| m.text.as_str());
    let answer: Vec<char> = format!("Eco: {last}").chars().collect();
    let mut steps = Vec::new();
    for chunk in answer.chunks(4) {
        steps.push(Step::Event(ProviderEvent::TextDelta(
            chunk.iter().collect(),
        )));
        steps.push(Step::Sleep(Duration::from_millis(15)));
    }
    let input: usize = req.messages.iter().map(|m| m.text.len()).sum();
    steps.push(Step::Event(ProviderEvent::Usage(TokenUsage {
        input: u32::try_from(input.div_ceil(4)).unwrap_or(u32::MAX),
        output: u32::try_from(answer.len().div_ceil(4)).unwrap_or(u32::MAX),
        ..TokenUsage::default()
    })));
    steps.push(Step::Event(ProviderEvent::Finish(FinishReason::EndTurn)));
    steps
}

/// Answers every confirmation with `answer` and records the opened URLs.
#[derive(Default)]
pub struct FakeHost {
    pub answer: AtomicBool,
    pub confirmations: Mutex<Vec<String>>,
    pub opened: Mutex<Vec<String>>,
}

impl FakeHost {
    pub fn new(answer: bool) -> Arc<Self> {
        Arc::new(Self {
            answer: AtomicBool::new(answer),
            ..Self::default()
        })
    }
}

impl Host for FakeHost {
    fn confirm(&self, _title: String, message: String) -> BoxFuture<'_, Result<bool, ApiError>> {
        self.confirmations.lock().unwrap().push(message);
        let answer = self.answer.load(Ordering::SeqCst);
        Box::pin(async move { Ok(answer) })
    }

    fn open_url(&self, url: &str) -> Result<(), ApiError> {
        self.opened.lock().unwrap().push(url.to_owned());
        Ok(())
    }
}

/// In-memory OS vault, for tests only (never in a shipped build, req. 1).
#[cfg(any(test, feature = "test-util"))]
#[derive(Default)]
pub struct MemoryKeyStore {
    entries: Mutex<std::collections::HashMap<String, Vec<u8>>>,
    /// Answer `Unavailable` to everything (a locked keyring).
    pub unavailable: AtomicBool,
}

#[cfg(any(test, feature = "test-util"))]
impl MemoryKeyStore {
    /// Forgets every entry: the master key is "lost".
    pub fn clear(&self) {
        self.entries.lock().unwrap().clear();
    }
}

#[cfg(any(test, feature = "test-util"))]
impl oly_secrets::KeyStore for MemoryKeyStore {
    fn get(
        &self,
        account: &str,
    ) -> Result<zeroize::Zeroizing<Vec<u8>>, oly_secrets::KeyStoreError> {
        if self.unavailable.load(Ordering::SeqCst) {
            return Err(oly_secrets::KeyStoreError::Unavailable);
        }
        self.entries
            .lock()
            .unwrap()
            .get(account)
            .map(|v| zeroize::Zeroizing::new(v.clone()))
            .ok_or(oly_secrets::KeyStoreError::NoEntry)
    }

    fn set(&self, account: &str, secret: &[u8]) -> Result<(), oly_secrets::KeyStoreError> {
        if self.unavailable.load(Ordering::SeqCst) {
            return Err(oly_secrets::KeyStoreError::Unavailable);
        }
        self.entries
            .lock()
            .unwrap()
            .insert(account.to_owned(), secret.to_vec());
        Ok(())
    }
}

/// A core in a fresh temp directory with the fakes above, for the tests of
/// `oly-api` and the hosts. The directory is removed when the guard drops.
#[cfg(any(test, feature = "test-util"))]
pub struct TestCore {
    pub core: Arc<crate::Core>,
    pub connector: FakeConnector,
    pub host: Arc<FakeHost>,
    pub keys: Arc<MemoryKeyStore>,
    pub dir: std::path::PathBuf,
    /// Remove `dir` on drop (not when the test restarts on it).
    pub cleanup: bool,
}

#[cfg(any(test, feature = "test-util"))]
impl TestCore {
    pub async fn start() -> Self {
        let mut t = Self::start_in(temp_dir(), Arc::default()).await;
        t.cleanup = true;
        t
    }

    /// Starts on `dir` with `keys` (e.g. again after a "restart").
    pub async fn start_in(dir: std::path::PathBuf, keys: Arc<MemoryKeyStore>) -> Self {
        let connector = FakeConnector::new();
        let host = FakeHost::new(true);
        let core = crate::Core::start(crate::CoreConfig {
            data_dir: dir.clone(),
            master_key: oly_secrets::MasterKeySource::OsKeyring,
            key_store: Some(keys.clone()),
            host: host.clone(),
            connector: Arc::new(connector.clone()),
            redactor: oly_secrets::Redactor::new(),
        })
        .await
        .expect("core starts");
        Self {
            core,
            connector,
            host,
            keys,
            dir,
            cleanup: false,
        }
    }
}

#[cfg(any(test, feature = "test-util"))]
impl Drop for TestCore {
    fn drop(&mut self) {
        if self.cleanup {
            // The store may still be closing on its own thread; best effort.
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

#[cfg(any(test, feature = "test-util"))]
pub fn temp_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(crate::new_id("oly-core-test"))
}

/// What one turn looked like on the wire, without timing (batch boundaries,
/// `at`, ids): the streamed text, the final status and the usage record. The
/// host tests compare it across the two transports.
#[cfg(any(test, feature = "test-util"))]
pub fn transcript(events: &[crate::CoreEvent]) -> serde_json::Value {
    use oly_domain::events::EventData;
    let mut text = String::new();
    let mut out = serde_json::json!({});
    for e in events {
        match &e.data {
            EventData::TaskStream(b) => b.deltas.iter().for_each(|d| text.push_str(&d.text)),
            EventData::TaskUpdated(u) => out["updated"] = serde_json::json!(u.status),
            EventData::UsageRecorded(u) => {
                out["usage"] = serde_json::json!({
                    "billing": u.billing,
                    "usage": u.usage,
                    "est_cost_musd": u.est_cost_musd,
                })
            }
            _ => {}
        }
    }
    out["text"] = text.into();
    out
}

/// `transcript` of a turn answered by the echo script to `text` on a local provider.
#[cfg(any(test, feature = "test-util"))]
pub fn expected_echo_transcript(text: &str) -> serde_json::Value {
    let answer = format!("Eco: {text}");
    serde_json::json!({
        "text": answer,
        "updated": "done",
        "usage": {
            "billing": "local",
            "usage": {
                "input": text.len().div_ceil(4),
                "output": answer.chars().count().div_ceil(4),
                "cache_read": 0, "cache_write": 0, "reasoning": 0,
            },
            "est_cost_musd": 0,
        },
    })
}
