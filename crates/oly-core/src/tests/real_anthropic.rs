//! The M1 turn against the real Anthropic API, through `Core` (ignored in CI).
//!
//! `OLY_TEST_ANTHROPIC_API_KEY=… cargo test -p oly-core real_anthropic -- --ignored --nocapture`
//! (with `OLY_CATALOG_DEV=1` while the catalog has no production signature).
//! Two short turns on the two cheapest catalog models: a fraction of a cent.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use futures_util::stream::BoxStream;
use oly_catalog::cost_musd;
use oly_domain::events::{EventData, TaskStatus};
use oly_domain::{ApiError, ProviderStatus, ReasoningEffort, Vendor};
use oly_providers::{ModelProvider, ProviderError, ProviderEvent, RemoteModel, TurnRequest};
use oly_secrets::{MasterKeySource, Redactor};

use super::{LogBuf, model, streamed, subscribe, usage_records};
use crate::connector::{Client, ConnectRequest, Connector, Endpoint, LocalFound};
use crate::fake::{FakeHost, MemoryKeyStore, temp_dir};
use crate::{Core, CoreConfig, EventSink, FAMILIES, HttpConnector, SocketOwner};

const ENV: &str = "OLY_TEST_ANTHROPIC_API_KEY";
const PROMPT: &str = "Responda só: OK";
/// "OK" is a token or two; the catalog value would be 128k.
const MAX_TOKENS: u32 = 16;

#[test]
#[ignore = "needs OLY_TEST_ANTHROPIC_API_KEY"]
fn real_anthropic() {
    // Never `expect` the `VarError`: `NotUnicode` would print the value.
    let key = std::env::var(ENV).unwrap_or_else(|_| panic!("{ENV} is not set"));
    // SAFETY: before the runtime starts and run alone (`real_anthropic` filter),
    // so no other thread reads the environment meanwhile.
    #[allow(unsafe_code)]
    unsafe {
        std::env::remove_var(ENV)
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(run(key));
}

async fn run(key: String) {
    let dir = RemoveOnDrop(temp_dir());
    let redactor = Redactor::new();
    let logs = Arc::new(Mutex::new(Vec::<u8>::new()));
    let (l, r) = (logs.clone(), redactor.clone());
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(move || r.writer(LogBuf(l.clone())))
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let core = Core::start(CoreConfig {
        data_dir: dir.0.clone(),
        master_key: MasterKeySource::OsKeyring,
        // In-memory vault: the system keychain is never touched.
        key_store: Some(Arc::new(MemoryKeyStore::default())),
        host: FakeHost::new(false),
        connector: Arc::new(Capped(HttpConnector)),
        redactor,
    })
    .await
    .unwrap_or_else(|e| panic!("core starts: {e}"));
    let ev = subscribe(&core);
    let first_delta: Arc<Mutex<HashMap<String, Instant>>> = Arc::default();
    let f = first_delta.clone();
    let sink = EventSink::new("test:ttft", move |e| {
        if let EventData::TaskStream(b) = &e.data {
            f.lock()
                .unwrap()
                .entry(b.task_id.clone())
                .or_insert_with(Instant::now);
        }
        true
    });
    core.subscribe(sink, &FAMILIES.map(String::from));

    // A wrong key: the API refuses it and the error must not echo it.
    let bad = format!("{}XXXX", &key[..key.len() - 4]);
    let err = core
        .provider_add_api_key(None, Vendor::Anthropic, String::new(), None, bad)
        .await
        .expect_err("a wrong key is refused");
    eprintln!("wrong key refused: {}", err.code);

    let pid = core
        .provider_add_api_key(None, Vendor::Anthropic, String::new(), None, key.clone())
        .await
        .expect("provider.add_api_key")
        .row
        .id;
    let tested = core.provider_test(&pid).await.expect("provider.test");
    assert_eq!(tested.row.status, ProviderStatus::Connected);
    let (vendor, listed) = core.models(&pid).await.expect("models.list");
    assert_eq!(vendor, Vendor::Anthropic);
    // Cheapest first, among the priced catalog models this key can use.
    let mut cheap: Vec<(u64, String)> = core
        .catalog()
        .models(Vendor::Anthropic)
        .iter()
        .filter(|m| listed.iter().any(|r| r.id == m.id))
        .filter_map(|m| {
            let p = m.price.as_ref()?;
            Some((u64::from(p.input) + u64::from(p.output), m.id.clone()))
        })
        .collect();
    cheap.sort();
    eprintln!(
        "models.list: {} models; cheapest in the catalog: {:?}",
        listed.len(),
        cheap.iter().map(|c| &c.1).collect::<Vec<_>>()
    );
    assert!(!cheap.is_empty(), "no priced catalog model is listed");

    // The cheapest model, then the next one on the same thread (model switch).
    let mut thread = None;
    for (_, model_id) in cheap.iter().take(2) {
        let start = Instant::now();
        let sent = core
            .chat_send(
                thread.clone(),
                PROMPT.into(),
                model(&pid, model_id),
                Some(ReasoningEffort::Off),
            )
            .await
            .expect("chat.send");
        thread = Some(sent.thread_id.clone());
        let up = wait(|| {
            ev.lock().unwrap().iter().find_map(|e| match &e.data {
                EventData::TaskUpdated(u) if u.task_id == sent.task_id => Some(u.clone()),
                _ => None,
            })
        })
        .await;
        assert_eq!(up.status, TaskStatus::Done, "{:?}", up.error);
        let u = wait(|| {
            usage_records(&ev)
                .into_iter()
                .find(|u| u.model.model_id == *model_id)
        })
        .await;
        let text = streamed(&ev, &sent.task_id);
        assert!(!text.trim().is_empty(), "empty answer");
        assert!(u.usage.input > 0 && u.usage.output > 0, "{:?}", u.usage);
        let price = core.catalog().price(Vendor::Anthropic, model_id).unwrap();
        assert!(u.est_cost_musd.is_some_and(|c| c > 0), "{u:?}");
        assert_eq!(u.est_cost_musd.map(u64::from), cost_musd(&u.usage, &price));
        let ttft = first_delta.lock().unwrap()[&sent.task_id] - start;
        eprintln!(
            "{model_id}: {text:?}; tokens in {} out {} (cache read {} write {}); \
             {} µUSD; first token {} ms; turn {} ms",
            u.usage.input,
            u.usage.output,
            u.usage.cache_read,
            u.usage.cache_write,
            u.est_cost_musd.unwrap(),
            ttft.as_millis(),
            u.duration_ms,
        );
    }
    let page = core
        .chat_history(thread.unwrap(), None, None)
        .await
        .unwrap();
    assert_eq!(page.items.len(), 2 * cheap.len().min(2));

    // Canary (req. 10) with the real key: logs, the error, events and every file.
    let mut outputs = vec![
        ("ipc error".to_owned(), serde_json::to_string(&err).unwrap()),
        (
            "events".into(),
            serde_json::to_string(&*ev.lock().unwrap()).unwrap(),
        ),
        (
            "logs".into(),
            String::from_utf8_lossy(&logs.lock().unwrap()).into_owned(),
        ),
    ];
    let mut paths = vec![dir.0.clone()];
    while let Some(p) = paths.pop() {
        if p.is_dir() {
            paths.extend(std::fs::read_dir(&p).unwrap().flatten().map(|e| e.path()));
        } else {
            let bytes = std::fs::read(&p).unwrap();
            outputs.push((
                p.display().to_string(),
                String::from_utf8_lossy(&bytes).into(),
            ));
        }
    }
    for f in ["oly.db", "oly.db-wal"] {
        assert!(outputs.iter().any(|(w, _)| w.ends_with(f)), "{f} missing");
    }
    let mid = &key[key.len() / 2 - 8..key.len() / 2 + 8];
    for (what, out) in &outputs {
        // Never print `out`: a leak would print the key.
        assert!(
            !out.contains(key.as_str()) && !out.contains(mid),
            "{what} leaks the key"
        );
    }
    eprintln!("canary: {} outputs checked, no key", outputs.len());
    drop(core);
}

async fn wait<T>(mut f: impl FnMut() -> Option<T>) -> T {
    tokio::time::timeout(Duration::from_secs(120), async {
        loop {
            if let Some(v) = f() {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("timed out")
}

struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The real connector with `max_tokens` cut to [`MAX_TOKENS`]; everything else as is.
struct Capped(HttpConnector);

impl Connector for Capped {
    fn endpoint(&self, vendor: Vendor, base_url: Option<&str>) -> Result<Endpoint, ApiError> {
        self.0.endpoint(vendor, base_url)
    }

    fn connect(&self, req: ConnectRequest<'_>) -> Result<Client, ProviderError> {
        let c = self.0.connect(req)?;
        Ok(Client {
            model: Arc::new(CappedModel(c.model)),
            pinned: c.pinned,
        })
    }

    fn detect_local(
        &self,
        endpoint: Option<(Vendor, String, u16)>,
    ) -> BoxFuture<'_, Result<Vec<LocalFound>, ApiError>> {
        self.0.detect_local(endpoint)
    }

    fn local_owner(&self, base_url: &str) -> BoxFuture<'_, SocketOwner> {
        self.0.local_owner(base_url)
    }
}

struct CappedModel(Arc<dyn ModelProvider>);

impl ModelProvider for CappedModel {
    fn list_models(&self) -> BoxFuture<'_, Result<Vec<RemoteModel>, ProviderError>> {
        self.0.list_models()
    }

    fn stream(
        &self,
        mut req: TurnRequest,
    ) -> BoxStream<'static, Result<ProviderEvent, ProviderError>> {
        req.max_output_tokens = Some(MAX_TOKENS);
        self.0.stream(req)
    }
}
