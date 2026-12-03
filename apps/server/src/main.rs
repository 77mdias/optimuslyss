//! Optimuslyss server host. Spike S-06: JSON-RPC 2.0 over WebSocket on `/rpc`,
//! answering the same `oly-api` catalog the desktop serves over Tauri IPC.

use axum::{
    Router,
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    response::Response,
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Request {
    id: Value,
    method: String,
    #[serde(default)]
    params: Value,
}

fn router() -> Router {
    Router::new().route("/rpc", get(upgrade))
}

// shortcut: no auth and no Origin check; loopback only until SRV-01 sessions land in M7.
async fn upgrade(ws: WebSocketUpgrade) -> Response {
    ws.max_message_size(1 << 20).on_upgrade(serve)
}

async fn serve(mut socket: WebSocket) {
    while let Some(Ok(msg)) = socket.recv().await {
        let Message::Text(text) = msg else { continue };
        let reply = handle(text.as_str()).await;
        if socket.send(Message::text(reply.to_string())).await.is_err() {
            break;
        }
    }
}

async fn handle(text: &str) -> Value {
    let Ok(req) = serde_json::from_str::<Request>(text) else {
        return json!({"jsonrpc": "2.0", "id": null,
            "error": {"code": -32700, "message": "parse error"}});
    };
    match oly_api::dispatch(&req.method, req.params).await {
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

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let addr = std::env::var("OLY_SERVER_ADDR").unwrap_or_else(|_| "127.0.0.1:7878".into());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    println!(
        "oly-server {} on ws://{addr}/rpc",
        env!("CARGO_PKG_VERSION")
    );
    axum::serve(listener, router()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message as WsMessage;

    async fn call(text: &str) -> Value {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router()).await });
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/rpc"))
            .await
            .unwrap();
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
        let r = call("not json").await;
        assert_eq!(r["error"]["code"], -32700);
    }
}
