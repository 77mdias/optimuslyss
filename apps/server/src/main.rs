//! Optimuslyss server host. Spike S-06: JSON-RPC 2.0 over WebSocket on `/rpc`,
//! answering the same `oly-api` catalog the desktop serves over Tauri IPC.
//! M1 does not ship it (S-20): it is the development host of the web build.

use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::{
    Router,
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, header::ORIGIN},
    response::{IntoResponse, Response},
    routing::get,
};
use oly_api::{ApiError, CallContext, Core, CoreEvent, EventSink};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{sync::mpsc, task::JoinSet};

const DEFAULT_ADDR: &str = "127.0.0.1:7878";
/// Vite dev server (`pnpm dev`, `strictPort`); allowed in debug builds only.
const DEV_ORIGINS: [&str; 2] = ["http://localhost:5173", "http://127.0.0.1:5173"];
/// Requests running or waiting to be written, per connection.
const MAX_IN_FLIGHT: usize = 32;
/// Events waiting to be written, per connection; past that they are dropped and
/// the client sees a `seq` gap (SRS §7.3) instead of the core blocking on a slow socket.
const EVENT_QUEUE: usize = 256;

#[derive(Deserialize, Serialize, Clone)]
#[serde(untagged)]
enum Id {
    Number(serde_json::Number),
    String(String),
}

#[derive(Deserialize)]
struct Request {
    jsonrpc: String,
    id: Id,
    method: String,
    #[serde(default)]
    params: Value,
}

/// Browser origins allowed to open the socket.
type Origins = Arc<[String]>;

#[derive(Clone)]
struct AppState {
    origins: Origins,
    core: Arc<Core>,
    /// Offered by the client as the subprotocol `oly.token.<token>` next to
    /// `oly.v1` (debug builds only; sessions arrive in M7). Never in the URL.
    token: Arc<str>,
}

fn router(origins: Origins, core: Arc<Core>, token: Arc<str>) -> Router {
    Router::new()
        .route("/rpc", get(upgrade))
        .with_state(AppState {
            origins,
            core,
            token,
        })
}

/// 128 random bits, hex.
fn new_token() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("OS random source");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The subprotocol the server answers with.
const PROTOCOL: &str = "oly.v1";

/// `Sec-WebSocket-Protocol: oly.v1, oly.token.<token>`, compared in constant time.
fn token_ok(headers: &HeaderMap, token: &str) -> bool {
    let given = headers
        .get_all(axum::http::header::SEC_WEBSOCKET_PROTOCOL)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .find_map(|p| p.trim().strip_prefix("oly.token."))
        .unwrap_or("");
    given.len() == token.len()
        && given
            .bytes()
            .zip(token.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

/// `<data dir>/server-token` (0600), for the interface's dev server to read.
fn write_token_file(dir: &std::path::Path, token: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(dir.join("server-token"))?
        .write_all(token.as_bytes())
}

/// No native dialogs here: ★ commands and external links wait for M7 (sessions).
struct ServerHost;

impl oly_core::Host for ServerHost {
    fn confirm(
        &self,
        _title: String,
        _message: String,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<bool, ApiError>> + Send + '_>> {
        Box::pin(async { Err(ApiError::new("confirmation_unavailable")) })
    }

    fn open_url(&self, _url: &str) -> Result<(), ApiError> {
        Err(ApiError::new("confirmation_unavailable"))
    }
}

// Browsers do not apply CORS to WebSocket, so any page could reach a local port:
// refuse any `Origin` outside the allowlist (CSWSH). A missing `Origin` means a
// non-browser client, which can reach a loopback port anyway; accepted until
// sessions (SRV-01) land in M7.
async fn upgrade(
    State(state): State<AppState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    // The real core sits behind this socket: no token, no connection, even
    // without an `Origin` (a local non-browser client).
    if !token_ok(&headers, &state.token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if let Some(origin) = headers.get(ORIGIN)
        && !state
            .origins
            .iter()
            .any(|o| o.as_bytes() == origin.as_bytes())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let core = state.core;
    ws.max_message_size(1 << 20)
        .protocols([PROTOCOL])
        .on_upgrade(move |socket| serve(socket, move |text, sink| handle(core.clone(), text, sink)))
}

/// Each request runs in its own task, so a slow command does not hold the
/// connection; replies and events go out through one writer. Every request gets
/// the connection's [`EventSink`]: its events become `method: "event"`
/// notifications (SRS §7.5) and are dropped, never awaited, when the queue is full. A task
/// reserves its reply slot before it starts, so at most `MAX_IN_FLIGHT` run or
/// wait to be written; past that the request gets `busy` at once. The socket is
/// always read, so a disconnect is seen even when full, and leaving aborts the
/// tasks still running (the `JoinSet` is dropped).
async fn serve<F, Fut>(mut socket: WebSocket, handle: F)
where
    F: Fn(String, EventSink) -> Fut,
    Fut: Future<Output = Value> + Send + 'static,
{
    let (tx, mut rx) = mpsc::channel::<String>(MAX_IN_FLIGHT);
    let (ev_tx, mut ev_rx) = mpsc::channel::<String>(EVENT_QUEUE);
    // One key per connection: a second `app.subscribe` on it replaces the first.
    static NEXT_CONNECTION: AtomicU64 = AtomicU64::new(1);
    let key = format!("ws:{}", NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed));
    let sink = EventSink::new(key, move |e| notify(&ev_tx, &e));
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            msg = socket.recv() => match msg {
                Some(Ok(Message::Text(text))) => match tx.clone().try_reserve_owned() {
                    Ok(slot) => {
                        let reply = handle(text.as_str().to_owned(), sink.clone());
                        tasks.spawn(async move { slot.send(reply.await.to_string()); });
                    }
                    Err(_) => {
                        if socket.send(Message::text(busy(text.as_str()).to_string())).await.is_err() {
                            break;
                        }
                    }
                },
                Some(Ok(_)) => {}
                _ => break,
            },
            Some(reply) = rx.recv() => {
                if socket.send(Message::text(reply)).await.is_err() {
                    break;
                }
            }
            Some(event) = ev_rx.recv() => {
                if socket.send(Message::text(event)).await.is_err() {
                    break;
                }
            }
            Some(_) = tasks.join_next() => {}
        }
    }
}

/// Queues one event notification; `false` once the connection is gone.
fn notify(queue: &mpsc::Sender<String>, event: &CoreEvent) -> bool {
    let msg = json!({"jsonrpc": "2.0", "method": "event", "params": event});
    !matches!(
        queue.try_send(msg.to_string()),
        Err(mpsc::error::TrySendError::Closed(_))
    )
}

fn id_of(value: &Value) -> Option<Id> {
    value
        .get("id")
        .and_then(|id| serde_json::from_value(id.clone()).ok())
}

fn busy(text: &str) -> Value {
    let id = id_of(&serde_json::from_str(text).unwrap_or_default());
    let mut e = ApiError::new("busy");
    e.retryable = true;
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": e.code, "data": e}})
}

fn error(id: Option<&Id>, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

// shortcut: batches and client notifications get -32600; add them if a client needs them.
async fn handle(core: Arc<Core>, text: String, events: EventSink) -> Value {
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return error(None, -32700, "parse error");
    };
    let id = id_of(&value);
    let req = match serde_json::from_value::<Request>(value) {
        Ok(req) if req.jsonrpc == "2.0" && matches!(req.params, Value::Null | Value::Object(_)) => {
            req
        }
        _ => return error(id.as_ref(), -32600, "invalid request"),
    };
    let ctx = CallContext::with_events(core, events);
    match oly_api::dispatch(&ctx, &req.method, req.params).await {
        Ok(result) => json!({"jsonrpc": "2.0", "id": req.id, "result": result}),
        Err(e) => {
            let code = match e.code.as_str() {
                "unknown_method" => -32601,
                "invalid_params" => -32602,
                _ => -32000,
            };
            json!({"jsonrpc": "2.0", "id": req.id,
                "error": {"code": code, "message": e.code, "data": e}})
        }
    }
}

/// Loopback only: no auth until sessions (SRV-01) land in M7.
fn bind_addr(addr: Option<&str>) -> Result<SocketAddr, String> {
    let addr = addr.unwrap_or(DEFAULT_ADDR);
    let parsed: SocketAddr = addr
        .parse()
        .map_err(|_| format!("OLY_SERVER_ADDR must be ip:port, got {addr:?}"))?;
    if !parsed.ip().is_loopback() {
        return Err(format!(
            "refusing to listen on non-loopback {parsed}: the server has no auth until M7"
        ));
    }
    Ok(parsed)
}

/// `OLY_SERVER_ALLOWED_ORIGINS` (comma-separated) or this server's own origin,
/// plus the Vite dev server in debug builds.
fn allowed_origins(addr: SocketAddr, env: Option<&str>) -> Origins {
    match env {
        Some(list) => list
            .split(',')
            .map(str::trim)
            .filter(|o| !o.is_empty())
            .map(str::to_owned)
            .collect(),
        None => {
            let mut o = vec![
                format!("http://{addr}"),
                format!("http://localhost:{}", addr.port()),
            ];
            if cfg!(debug_assertions) {
                o.extend(DEV_ORIGINS.map(str::to_owned));
            }
            o.into()
        }
    }
}

/// `OLY_DATA_DIR`, else `$XDG_DATA_HOME/optimuslyss-server`, else
/// `~/.local/share/optimuslyss-server` (apart from the desktop's, which it would lock).
fn data_dir() -> std::io::Result<std::path::PathBuf> {
    let var = |k| std::env::var_os(k).filter(|v| !v.is_empty());
    if let Some(dir) = var("OLY_DATA_DIR") {
        return Ok(dir.into());
    }
    let base = match var("XDG_DATA_HOME") {
        Some(d) => std::path::PathBuf::from(d),
        None => std::path::PathBuf::from(
            var("HOME").ok_or_else(|| std::io::Error::other("set OLY_DATA_DIR or HOME"))?,
        )
        .join(".local/share"),
    };
    Ok(base.join("optimuslyss-server"))
}

fn main() -> std::io::Result<()> {
    // Before any thread or file (req. 21, 25).
    oly_core::harden_process();
    // M1 does not ship the server (S-20): without sessions (M7) a release build
    // would expose the core to every local process.
    if !cfg!(debug_assertions) {
        return Err(std::io::Error::other(
            "oly-server is a development host in M1; build it in debug (sessions arrive in M7)",
        ));
    }
    let redactor = oly_core::oly_secrets::Redactor::new();
    oly_core::init_logging(&redactor);
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run(redactor))
}

async fn run(redactor: oly_core::oly_secrets::Redactor) -> std::io::Result<()> {
    let addr = bind_addr(std::env::var("OLY_SERVER_ADDR").ok().as_deref())
        .map_err(std::io::Error::other)?;
    let origins = allowed_origins(
        addr,
        std::env::var("OLY_SERVER_ALLOWED_ORIGINS").ok().as_deref(),
    );
    // shortcut: the server opens the vault like the desktop (OS keyring, else a
    // password) until `File`/`Env` land with server mode in M7.
    let dir = data_dir()?;
    let core = Core::start(oly_core::CoreConfig {
        data_dir: dir.clone(),
        master_key: oly_core::oly_secrets::MasterKeySource::OsKeyring,
        key_store: None,
        host: Arc::new(ServerHost),
        connector: oly_core::default_connector(),
        redactor,
    })
    .await
    .map_err(std::io::Error::other)?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let token = new_token();
    write_token_file(&dir, &token)?;
    println!(
        "oly-server {} on ws://{addr}/rpc (subprotocols \"{PROTOCOL}\", \"oly.token.<token>\")\ntoken: {token} (also in {})",
        env!("CARGO_PKG_VERSION"),
        dir.join("server-token").display()
    );
    axum::serve(listener, router(origins, core, token.into())).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use oly_core::fake::{TestCore, transcript};
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::time::Duration;
    use tokio::sync::Semaphore;
    use tokio_tungstenite::tungstenite::{
        Error as WsError, Message as WsMessage, client::IntoClientRequest,
    };

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    #[tokio::test]
    async fn no_token_no_socket() {
        let (addr, _t) = server().await;
        let url = format!("ws://{addr}/rpc");
        for (url, protocols) in [
            (url.clone(), None),
            (url.clone(), Some("oly.v1, oly.token.nope".to_owned())),
            (
                url.clone(),
                Some(format!("oly.v1, oly.token.{}", &TOKEN[..31])),
            ),
            // In the URL it does not count.
            (format!("{url}?token={TOKEN}"), Some("oly.v1".to_owned())),
        ] {
            let mut req = url.clone().into_client_request().unwrap();
            if let Some(p) = &protocols {
                req.headers_mut()
                    .insert("sec-websocket-protocol", p.parse().unwrap());
            }
            match tokio_tungstenite::connect_async(req).await {
                Err(WsError::Http(resp)) => assert_eq!(resp.status(), 401, "{url} {protocols:?}"),
                other => panic!("{url}: expected 401, got {:?}", other.map(|_| ())),
            }
        }
        let ok = connect(addr, None).await.unwrap();
        drop(ok);
        let dir = std::env::temp_dir().join(oly_core::new_id("oly-token"));
        std::fs::create_dir(&dir).unwrap();
        write_token_file(&dir, TOKEN).unwrap();
        let path = dir.join("server-token");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), TOKEN);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(new_token().len(), 32);
        assert_ne!(new_token(), new_token());
    }

    async fn server() -> (SocketAddr, TestCore) {
        let t = TestCore::start().await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let origins = allowed_origins(addr, None);
        let core = t.core.clone();
        tokio::spawn(
            async move { axum::serve(listener, router(origins, core, TOKEN.into())).await },
        );
        (addr, t)
    }

    /// Server whose every command is `handle`, to test the connection loop.
    async fn server_with<F, Fut>(handle: F) -> SocketAddr
    where
        F: Fn(String, EventSink) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = Value> + Send + 'static,
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = Router::new().route(
            "/rpc",
            get(move |ws: WebSocketUpgrade| {
                let h = handle.clone();
                async move { ws.protocols([PROTOCOL]).on_upgrade(move |s| serve(s, h)) }
            }),
        );
        tokio::spawn(async move { axum::serve(listener, app).await });
        addr
    }

    /// Slow command: counts starts, waits for `open`, counts drops (abort or end).
    struct Gate {
        started: AtomicUsize,
        dropped: AtomicUsize,
        open: Semaphore,
    }

    struct OnDrop(Arc<Gate>);
    impl Drop for OnDrop {
        fn drop(&mut self) {
            self.0.dropped.fetch_add(1, SeqCst);
        }
    }

    async fn slow_server() -> (Arc<Gate>, SocketAddr) {
        let gate = Arc::new(Gate {
            started: AtomicUsize::new(0),
            dropped: AtomicUsize::new(0),
            open: Semaphore::new(0),
        });
        let g = gate.clone();
        let addr = server_with(move |text, _| {
            let g = g.clone();
            async move {
                g.started.fetch_add(1, SeqCst);
                let _guard = OnDrop(g.clone());
                let _permit = g.open.acquire().await.unwrap();
                json!({"jsonrpc": "2.0", "id": id_of(&serde_json::from_str(&text).unwrap()), "result": "ok"})
            }
        })
        .await;
        (gate, addr)
    }

    async fn until(what: &str, f: impl Fn() -> bool) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !f() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
    }

    async fn connect(
        addr: SocketAddr,
        origin: Option<&str>,
    ) -> Result<
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        WsError,
    > {
        let mut req = format!("ws://{addr}/rpc").into_client_request().unwrap();
        req.headers_mut().insert(
            "sec-websocket-protocol",
            format!("{PROTOCOL}, oly.token.{TOKEN}").parse().unwrap(),
        );
        if let Some(o) = origin {
            req.headers_mut().insert("origin", o.parse().unwrap());
        }
        tokio_tungstenite::connect_async(req)
            .await
            .map(|(ws, _)| ws)
    }

    async fn call(text: &str) -> Value {
        let (addr, _t) = server().await;
        let mut ws = connect(addr, None).await.unwrap();
        ws.send(WsMessage::text(text)).await.unwrap();
        let reply = ws.next().await.unwrap().unwrap();
        serde_json::from_str(reply.to_text().unwrap()).unwrap()
    }

    #[tokio::test]
    async fn app_hello_over_websocket() {
        let r = call(r#"{"jsonrpc":"2.0","id":7,"method":"app.hello","params":{"protocol_version":1,"client":"test"}}"#).await;
        assert_eq!(r["id"], 7);
        assert_eq!(r["result"]["version"], env!("CARGO_PKG_VERSION"));
    }

    #[tokio::test]
    async fn errors_carry_api_error() {
        let r = call(r#"{"jsonrpc":"2.0","id":1,"method":"nope","params":{}}"#).await;
        assert_eq!(r["error"]["code"], -32601);
        assert_eq!(r["error"]["data"]["code"], "unknown_method");
    }

    #[tokio::test]
    async fn malformed_requests() {
        let r = call("not json").await;
        assert_eq!(
            (r["error"]["code"].clone(), r["id"].clone()),
            (json!(-32700), Value::Null)
        );
        for (req, id) in [
            (
                r#"{"jsonrpc":"2.0","method":"app.hello","params":{}}"#,
                Value::Null,
            ), // notification
            (r#"{"jsonrpc":"1.0","id":3,"method":"app.hello"}"#, json!(3)),
            (r#"{"id":"a","method":"app.hello"}"#, json!("a")),
            (r#"{"jsonrpc":"2.0","id":4,"method":5}"#, json!(4)),
            (
                r#"{"jsonrpc":"2.0","id":5,"method":"app.hello","params":3}"#,
                json!(5),
            ),
            (
                r#"{"jsonrpc":"2.0","id":{},"method":"app.hello"}"#,
                Value::Null,
            ),
            (
                r#"[{"jsonrpc":"2.0","id":1,"method":"app.hello"}]"#,
                Value::Null,
            ),
        ] {
            let r = call(req).await;
            assert_eq!(r["error"]["code"], -32600, "{req}");
            assert_eq!(r["id"], id, "{req}");
        }
    }

    #[tokio::test]
    async fn replies_keep_their_ids_across_concurrent_requests() {
        let (addr, _t) = server().await;
        let mut ws = connect(addr, None).await.unwrap();
        for id in 1..=10 {
            let req = json!({"jsonrpc": "2.0", "id": id, "method": "app.hello",
                "params": {"protocol_version": 1, "client": "test"}});
            ws.send(WsMessage::text(req.to_string())).await.unwrap();
        }
        let mut ids = Vec::new();
        for _ in 1..=10 {
            let r: Value =
                serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
            ids.push(r["id"].as_i64().unwrap());
        }
        ids.sort_unstable();
        assert_eq!(ids, (1..=10).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn requests_past_the_limit_get_busy_and_saturation_recovers() {
        let (gate, addr) = slow_server().await;
        let mut ws = connect(addr, None).await.unwrap();
        let extra = 8;
        for id in 0..MAX_IN_FLIGHT + extra {
            let req = json!({"jsonrpc": "2.0", "id": id, "method": "slow"});
            ws.send(WsMessage::text(req.to_string())).await.unwrap();
        }
        let mut next = async || -> Value {
            let msg = tokio::time::timeout(Duration::from_secs(5), ws.next()).await;
            serde_json::from_str(msg.expect("reply").unwrap().unwrap().to_text().unwrap()).unwrap()
        };
        // The slots are taken when the request is read: the first 32 run, the rest get busy.
        for id in MAX_IN_FLIGHT..MAX_IN_FLIGHT + extra {
            let r = next().await;
            assert_eq!(
                (r["id"].as_u64(), &r["error"]["data"]["code"]),
                (Some(id as u64), &json!("busy"))
            );
            assert_eq!(r["error"]["data"]["retryable"], true);
        }
        until("32 starts", || gate.started.load(SeqCst) == MAX_IN_FLIGHT).await;
        gate.open.add_permits(MAX_IN_FLIGHT);
        for _ in 0..MAX_IN_FLIGHT {
            assert_eq!(next().await["result"], "ok");
        }
        assert_eq!(gate.started.load(SeqCst), MAX_IN_FLIGHT);
    }

    #[tokio::test]
    async fn disconnect_aborts_running_commands() {
        let (gate, addr) = slow_server().await;
        let mut ws = connect(addr, None).await.unwrap();
        for id in 0..3 {
            let req = json!({"jsonrpc": "2.0", "id": id, "method": "slow"});
            ws.send(WsMessage::text(req.to_string())).await.unwrap();
        }
        until("3 starts", || gate.started.load(SeqCst) == 3).await;
        drop(ws);
        until("3 aborts", || gate.dropped.load(SeqCst) == 3).await;
        assert_eq!(gate.open.available_permits(), 0, "none finished on its own");
    }

    fn event(seq: u32) -> CoreEvent {
        CoreEvent {
            topic: "task.stream:tsk_1".into(),
            seq,
            at: "2026-12-16T00:00:00Z".into(),
            data: oly_api::EventData::TaskStream(oly_api::StreamBatch {
                task_id: "tsk_1".into(),
                deltas: vec![oly_api::StreamDelta {
                    kind: oly_api::StreamKind::Text,
                    text: format!("d{seq}"),
                    tool: None,
                }],
            }),
        }
    }

    #[tokio::test]
    async fn events_arrive_as_notifications_and_never_block() {
        let addr = server_with(|text, events: EventSink| async move {
            // One more than the queue holds: past it events are dropped, never awaited.
            for seq in 1..=EVENT_QUEUE as u32 + 1 {
                assert!(events.send(event(seq)), "sink open");
            }
            json!({"jsonrpc": "2.0", "id": id_of(&serde_json::from_str(&text).unwrap()), "result": "ok"})
        })
        .await;
        let mut ws = connect(addr, None).await.unwrap();
        ws.send(WsMessage::text(r#"{"jsonrpc":"2.0","id":1,"method":"x"}"#))
            .await
            .unwrap();
        // Replies and events share the writer in no fixed order: read until both are in.
        let (mut seqs, mut replied) = (Vec::new(), false);
        while !replied || seqs.len() < EVENT_QUEUE {
            let msg = tokio::time::timeout(Duration::from_secs(5), ws.next()).await;
            let v: Value =
                serde_json::from_str(msg.unwrap().unwrap().unwrap().to_text().unwrap()).unwrap();
            if v["id"] == 1 {
                replied = true;
                continue;
            }
            assert_eq!(v["method"], "event");
            assert_eq!(v["params"]["data"]["kind"], "task_stream");
            seqs.push(v["params"]["seq"].as_u64().unwrap());
        }
        assert!(seqs.windows(2).all(|w| w[0] < w[1]));
    }

    #[tokio::test]
    async fn sink_key_is_stable_per_connection_and_unique_across_connections() {
        let addr = server_with(|text, events: EventSink| async move {
            let id = id_of(&serde_json::from_str(&text).unwrap());
            json!({"jsonrpc": "2.0", "id": id, "result": events.key()})
        })
        .await;
        let mut keys = Vec::new();
        for _ in 0..2 {
            let mut ws = connect(addr, None).await.unwrap();
            for id in 1..=2 {
                let req = json!({"jsonrpc": "2.0", "id": id, "method": "x"});
                ws.send(WsMessage::text(req.to_string())).await.unwrap();
                let r: Value =
                    serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap())
                        .unwrap();
                keys.push(r["result"].as_str().unwrap().to_owned());
            }
        }
        assert!(keys[0].starts_with("ws:"));
        assert_eq!(keys[0], keys[1], "same connection, same key");
        assert_ne!(keys[0], keys[2], "new connection, new key");
    }

    #[tokio::test]
    async fn stream_commands_get_the_connection_sink() {
        let r = call(r#"{"jsonrpc":"2.0","id":2,"method":"app.subscribe","params":{"topics":["task.stream","x"]}}"#).await;
        assert_eq!(r["result"]["topics"], json!(["task.stream"]));
    }

    #[tokio::test]
    async fn no_native_confirmation_on_the_server() {
        use oly_core::Host;
        let err = ServerHost
            .confirm(String::new(), String::new())
            .await
            .unwrap_err();
        assert_eq!(err.code, "confirmation_unavailable");
        assert_eq!(
            ServerHost.open_url("https://x.example").unwrap_err().code,
            "confirmation_unavailable"
        );
    }

    /// The same turn as `oly-desktop`'s `turn_events_over_the_channel`: the two
    /// transports must deliver the same events (plan §1, tests b4).
    #[tokio::test]
    async fn turn_events_over_websocket() {
        let (addr, _t) = server().await;
        let mut ws = connect(addr, None).await.unwrap();
        let mut id = 0;
        let mut rpc =
            async |ws: &mut tokio_tungstenite::WebSocketStream<_>, method: &str, params: Value| {
                id += 1;
                let req = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
                ws.send(WsMessage::text(req.to_string())).await.unwrap();
                id
            };
        rpc(
            &mut ws,
            "app.subscribe",
            json!({"topics": oly_core::FAMILIES}),
        )
        .await;
        let detect = rpc(&mut ws, "provider.detect_local", json!({"endpoint": null})).await;
        let (mut events, mut provider, mut done) = (Vec::new(), None, false);
        while !done {
            let msg = tokio::time::timeout(Duration::from_secs(10), ws.next()).await;
            let v: Value =
                serde_json::from_str(msg.unwrap().unwrap().unwrap().to_text().unwrap()).unwrap();
            if v["method"] == "event" {
                let e: CoreEvent = serde_json::from_value(v["params"].clone()).unwrap();
                done = matches!(e.data, oly_api::EventData::UsageRecorded(_));
                events.push(e);
            } else if v["id"] == detect {
                let pid = v["result"]["providers"][0]["id"].clone();
                provider = Some(pid.clone());
                rpc(
                    &mut ws,
                    "chat.send",
                    json!({"thread_id": null, "text": "oi", "reasoning": null,
                        "model": {"provider_id": pid, "model_id": "fake-model"}}),
                )
                .await;
            }
        }
        assert!(provider.is_some());
        assert_eq!(
            transcript(&events),
            oly_core::fake::expected_echo_transcript("oi")
        );
    }

    #[tokio::test]
    async fn foreign_origin_is_refused() {
        let (addr, _t) = server().await;
        for origin in [
            "https://evil.example".to_owned(),
            "null".to_owned(),
            format!("http://{addr}.evil.example"),
            "http://localhost:51730".to_owned(),
            format!("http://[::1]:{}", addr.port()),
            format!("https://{addr}"),
        ] {
            match connect(addr, Some(&origin)).await {
                Err(WsError::Http(resp)) => assert_eq!(resp.status(), 403, "{origin}"),
                other => panic!("{origin}: expected 403, got {:?}", other.map(|_| ())),
            }
        }
    }

    #[tokio::test]
    async fn allowed_origins_are_accepted() {
        let (addr, _t) = server().await;
        connect(addr, Some(&format!("http://{addr}")))
            .await
            .unwrap();
        connect(addr, Some(&format!("http://localhost:{}", addr.port())))
            .await
            .unwrap();
        // Debug builds (tests) also allow the Vite dev server; release builds do not.
        connect(addr, Some("http://localhost:5173")).await.unwrap();
    }

    #[test]
    fn origins_from_env_replace_the_defaults() {
        let addr = DEFAULT_ADDR.parse().unwrap();
        let o = allowed_origins(addr, Some(" https://oly.example , ,http://x:1"));
        assert_eq!(
            &*o,
            ["https://oly.example".to_owned(), "http://x:1".to_owned()]
        );
    }

    #[test]
    fn bind_is_loopback_only() {
        assert_eq!(bind_addr(None).unwrap().to_string(), DEFAULT_ADDR);
        assert!(bind_addr(Some("[::1]:9000")).is_ok());
        assert!(bind_addr(Some("0.0.0.0:7878")).is_err());
        assert!(bind_addr(Some("192.168.0.10:7878")).is_err());
        assert!(bind_addr(Some("localhost:7878")).is_err());
    }
}
