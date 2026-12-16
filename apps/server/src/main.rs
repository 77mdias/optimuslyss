//! Optimuslyss server host. Spike S-06: JSON-RPC 2.0 over WebSocket on `/rpc`,
//! answering the same `oly-api` catalog the desktop serves over Tauri IPC.

use std::net::SocketAddr;
use std::sync::Arc;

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
use oly_api::CallContext;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Semaphore, mpsc};

const DEFAULT_ADDR: &str = "127.0.0.1:7878";
/// Vite dev server (`pnpm dev`, `strictPort`).
const DEV_ORIGINS: [&str; 2] = ["http://localhost:5173", "http://127.0.0.1:5173"];
/// Requests running at once per connection; the reply channel holds as many.
const MAX_IN_FLIGHT: usize = 32;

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

fn router(origins: Origins) -> Router {
    Router::new()
        .route("/rpc", get(upgrade))
        .with_state(origins)
}

// Browsers do not apply CORS to WebSocket, so any page could reach a local port:
// refuse any `Origin` outside the allowlist (CSWSH). A missing `Origin` means a
// non-browser client, which can reach a loopback port anyway; accepted until
// sessions (SRV-01) land in M7.
async fn upgrade(
    State(origins): State<Origins>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if let Some(origin) = headers.get(ORIGIN)
        && !origins.iter().any(|o| o.as_bytes() == origin.as_bytes())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.max_message_size(1 << 20).on_upgrade(serve)
}

/// Each request runs in its own task, so a slow command does not hold the
/// connection; replies (and later events) go out through one writer.
async fn serve(mut socket: WebSocket) {
    let (tx, mut rx) = mpsc::channel::<String>(MAX_IN_FLIGHT);
    let slots = Arc::new(Semaphore::new(MAX_IN_FLIGHT));
    loop {
        tokio::select! {
            msg = socket.recv() => match msg {
                Some(Ok(Message::Text(text))) => {
                    let Ok(slot) = slots.clone().acquire_owned().await else { break };
                    let tx = tx.clone();
                    tokio::spawn(async move {
                        let reply = handle(text.as_str()).await;
                        drop(slot);
                        let _ = tx.send(reply.to_string()).await;
                    });
                }
                Some(Ok(_)) => {}
                _ => break,
            },
            Some(reply) = rx.recv() => {
                if socket.send(Message::text(reply)).await.is_err() {
                    break;
                }
            }
        }
    }
}

fn error(id: Option<&Id>, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

// shortcut: batches and client notifications get -32600; add them if a client needs them.
async fn handle(text: &str) -> Value {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return error(None, -32700, "parse error");
    };
    let id = value
        .get("id")
        .and_then(|id| serde_json::from_value::<Id>(id.clone()).ok());
    let req = match serde_json::from_value::<Request>(value) {
        Ok(req) if req.jsonrpc == "2.0" && matches!(req.params, Value::Null | Value::Object(_)) => {
            req
        }
        _ => return error(id.as_ref(), -32600, "invalid request"),
    };
    match oly_api::dispatch(&CallContext::default(), &req.method, req.params).await {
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

/// Loopback only, unless `allow_remote` (`OLY_SERVER_ALLOW_REMOTE=1`).
fn bind_addr(addr: Option<&str>, allow_remote: bool) -> Result<SocketAddr, String> {
    let addr = addr.unwrap_or(DEFAULT_ADDR);
    let parsed: SocketAddr = addr
        .parse()
        .map_err(|_| format!("OLY_SERVER_ADDR must be ip:port, got {addr:?}"))?;
    if !parsed.ip().is_loopback() && !allow_remote {
        return Err(format!(
            "refusing to listen on non-loopback {parsed}: the server has no auth yet (M7); \
             set OLY_SERVER_ALLOW_REMOTE=1 to override"
        ));
    }
    Ok(parsed)
}

/// `OLY_SERVER_ALLOWED_ORIGINS` (comma-separated) or this server's own origin
/// plus the Vite dev server.
fn allowed_origins(addr: SocketAddr, env: Option<&str>) -> Origins {
    match env {
        Some(list) => list
            .split(',')
            .map(str::trim)
            .filter(|o| !o.is_empty())
            .map(str::to_owned)
            .collect(),
        None => {
            let mut o = vec![format!("http://{addr}")];
            if addr.ip().is_loopback() {
                o.push(format!("http://localhost:{}", addr.port()));
            }
            o.extend(DEV_ORIGINS.map(str::to_owned));
            o.into()
        }
    }
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let allow_remote = std::env::var("OLY_SERVER_ALLOW_REMOTE").is_ok_and(|v| v == "1");
    let addr = bind_addr(
        std::env::var("OLY_SERVER_ADDR").ok().as_deref(),
        allow_remote,
    )
    .map_err(std::io::Error::other)?;
    if !addr.ip().is_loopback() {
        eprintln!(
            "warning: listening on {addr} without authentication (OLY_SERVER_ALLOW_REMOTE=1)"
        );
    }
    let origins = allowed_origins(
        addr,
        std::env::var("OLY_SERVER_ALLOWED_ORIGINS").ok().as_deref(),
    );
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!(
        "oly-server {} on ws://{addr}/rpc",
        env!("CARGO_PKG_VERSION")
    );
    axum::serve(listener, router(origins)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{
        Error as WsError, Message as WsMessage, client::IntoClientRequest,
    };

    async fn server() -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let origins = allowed_origins(addr, None);
        tokio::spawn(async move { axum::serve(listener, router(origins)).await });
        addr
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
        if let Some(o) = origin {
            req.headers_mut().insert("origin", o.parse().unwrap());
        }
        tokio_tungstenite::connect_async(req)
            .await
            .map(|(ws, _)| ws)
    }

    async fn call(text: &str) -> Value {
        let mut ws = connect(server().await, None).await.unwrap();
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
        let mut ws = connect(server().await, None).await.unwrap();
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
    async fn foreign_origin_is_refused() {
        let addr = server().await;
        match connect(addr, Some("https://evil.example")).await {
            Err(WsError::Http(resp)) => assert_eq!(resp.status(), 403),
            other => panic!("expected 403, got {:?}", other.map(|_| ())),
        }
        assert!(connect(addr, Some("null")).await.is_err());
    }

    #[tokio::test]
    async fn allowed_origins_are_accepted() {
        let addr = server().await;
        connect(addr, Some(&format!("http://{addr}")))
            .await
            .unwrap();
        connect(addr, Some(&format!("http://localhost:{}", addr.port())))
            .await
            .unwrap();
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
    fn bind_is_loopback_unless_opted_in() {
        assert_eq!(bind_addr(None, false).unwrap().to_string(), DEFAULT_ADDR);
        assert!(bind_addr(Some("[::1]:9000"), false).is_ok());
        assert!(bind_addr(Some("0.0.0.0:7878"), false).is_err());
        assert!(bind_addr(Some("192.168.0.10:7878"), false).is_err());
        assert!(bind_addr(Some("localhost:7878"), false).is_err());
        assert!(bind_addr(Some("0.0.0.0:7878"), true).is_ok());
    }
}
