//! MCP over streamable HTTP against a local HTTP/1.1 server of the test (A-15):
//! JSON and SSE answers, the session id, secret headers and 401, no redirects,
//! the 8 MiB body cap and the M1 URL rules. No network beyond loopback.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use oly_agents::mcp::{
    AgentScope, McpDeps, McpError, McpHost, McpLimits, McpManager, ServerConfig, Transport,
};
use oly_domain::policy::McpState;
use oly_sandbox::Level;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const TOKEN: &str = "Bearer good-token-4d1f9e";

/// Every request the server saw: (method, path, headers lowercased).
type Seen = Arc<Mutex<Vec<(String, String, Vec<(String, String)>)>>>;

async fn serve() -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let seen: Seen = Arc::default();
    let log = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let log = log.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                let head_end = loop {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                };
                let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
                let mut lines = head.lines();
                let mut first = lines.next().unwrap_or("").split(' ');
                let method = first.next().unwrap_or("").to_owned();
                let path = first.next().unwrap_or("").to_owned();
                let headers: Vec<(String, String)> = lines
                    .filter_map(|l| l.split_once(':'))
                    .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
                    .collect();
                let header = |k: &str| headers.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
                let len: usize = header("content-length")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                while buf.len() < head_end + len {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let body: Value = serde_json::from_slice(&buf[head_end..]).unwrap_or(Value::Null);
                log.lock()
                    .unwrap()
                    .push((method.clone(), path.clone(), headers.clone()));
                let reply = answer(&method, &path, &body, &header);
                let _ = sock.write_all(&reply).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), seen)
}

fn response(status: &str, extra: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 {status}\r\nconnection: close\r\ncontent-length: {}\r\n{extra}\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

fn answer(
    method: &str,
    path: &str,
    body: &Value,
    header: &dyn Fn(&str) -> Option<String>,
) -> Vec<u8> {
    if path == "/redirect" {
        return response("307 Temporary Redirect", "location: /mcp\r\n", b"");
    }
    if path == "/auth" && header("authorization").as_deref() != Some(TOKEN) {
        return response("401 Unauthorized", "", b"");
    }
    match method {
        "GET" => return response("405 Method Not Allowed", "", b""),
        "DELETE" => return response("200 OK", "", b""),
        _ => {}
    }
    let rpc = body["method"].as_str().unwrap_or("");
    // `/v2026` speaks the client's (sessionless) version; the others answer as
    // a 2025-06-18 server, which hands out a session the client must echo.
    let legacy = path != "/v2026";
    if legacy && rpc != "initialize" && header("mcp-session-id").as_deref() != Some("s-1") {
        return response("400 Bad Request", "", b"missing session");
    }
    let Some(id) = body.get("id").cloned() else {
        return response("202 Accepted", "", b""); // notification
    };
    let result = match rpc {
        "initialize" => json!({
            "protocolVersion": if legacy { json!("2025-06-18") } else { body["params"]["protocolVersion"].clone() },
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "http-fixture", "version": "1"}
        }),
        "tools/list" if path == "/big" => json!({"tools": [{
            "name": "echo", "description": "x".repeat(9 * 1024 * 1024),
            "inputSchema": {"type": "object"}
        }]}),
        "tools/list" => json!({"tools": [{
            "name": "echo", "description": "Echoes text",
            "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}},
            "annotations": {"readOnlyHint": true}
        }]}),
        "tools/call" => json!({"content": [{"type": "text",
            "text": body["params"]["arguments"]["text"]}]}),
        _ => json!({}),
    };
    let msg = json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
    let session = if legacy {
        "mcp-session-id: s-1\r\n"
    } else {
        ""
    };
    if path == "/sse" && rpc == "tools/call" {
        let events = format!(": keep-alive\n\nevent: message\ndata: {msg}\n\n");
        return response(
            "200 OK",
            &format!("{session}content-type: text/event-stream\r\n"),
            events.as_bytes(),
        );
    }
    response(
        "200 OK",
        &format!("{session}content-type: application/json\r\n"),
        msg.as_bytes(),
    )
}

fn manager() -> (McpManager, Arc<Mutex<Vec<String>>>) {
    let errors = Arc::new(Mutex::new(Vec::new()));
    let sink = errors.clone();
    let deps = McpDeps {
        host: Arc::new(|| McpHost {
            system_dirs: vec![],
            min_level: Level::Unavailable,
        }),
        events: Arc::new(move |e| sink.lock().unwrap().push(format!("{e:?}"))),
        redact: Arc::new(|s: &str| s.to_owned()),
        now: || "2026-12-18T00:00:00Z".to_owned(),
        limits: McpLimits {
            handshake: Duration::from_secs(5),
            call: Duration::from_secs(5),
            idle: Duration::from_secs(600),
            backoff: Duration::from_millis(20),
        },
    };
    (McpManager::new(deps), errors)
}

fn remote(id: &str, url: String, headers: Vec<(&str, &str)>) -> ServerConfig {
    ServerConfig {
        id: id.into(),
        name: id.into(),
        transport: Transport::Http {
            url,
            headers: headers
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        },
    }
}

fn scope() -> AgentScope {
    AgentScope {
        agent_id: Some("a1".into()),
        folders: vec![],
        state_dir: PathBuf::from("/nonexistent-state-unused-for-http"),
    }
}

async fn echo(m: &McpManager, s: &ServerConfig, text: &str) -> Result<String, McpError> {
    let a = scope();
    let tools = m.tools(s, &a).await?;
    let sha = &tools
        .iter()
        .find(|t| t.name == "echo")
        .expect("echo")
        .sha256;
    let out = m
        .call(
            s,
            &a,
            "echo",
            sha,
            json!({"text": text}),
            &CancellationToken::new(),
        )
        .await?;
    Ok(out.text)
}

#[tokio::test]
async fn json_and_sse_answers_with_the_session_id() {
    let (base, seen) = serve().await;
    let (m, _) = manager();
    let s = remote("r", format!("{base}/mcp"), vec![]);
    assert_eq!(echo(&m, &s, "json").await.expect("json"), "json");
    assert_eq!(m.status("r").state, McpState::Reachable);
    let s = remote("sse", format!("{base}/sse"), vec![]);
    assert_eq!(echo(&m, &s, "sse").await.expect("sse"), "sse");
    let s = remote("new", format!("{base}/v2026"), vec![]);
    assert_eq!(echo(&m, &s, "2026").await.expect("2026"), "2026");
    // Every request after initialize carried the session the server gave.
    let seen = seen.lock().unwrap();
    assert!(seen.iter().filter(|(m, _, _)| m == "POST").count() >= 6);
}

#[tokio::test]
async fn secret_headers_go_sensitive_and_401_is_auth_failed() {
    let (base, seen) = serve().await;
    let (m, events) = manager();
    let ok = remote("ok", format!("{base}/auth"), vec![("Authorization", TOKEN)]);
    assert_eq!(echo(&m, &ok, "in").await.expect("authorized"), "in");
    assert!(seen.lock().unwrap().iter().all(|(_, path, headers)| {
        path != "/auth"
            || headers
                .iter()
                .any(|(k, v)| k == "authorization" && v == TOKEN)
    }));

    let bad = remote(
        "bad",
        format!("{base}/auth"),
        vec![("Authorization", "Bearer wrong-token-0000")],
    );
    let r = m.tools(&bad, &scope()).await;
    assert!(matches!(r, Err(McpError::AuthFailed)), "{r:?}");
    assert_eq!(m.status("bad").state, McpState::AuthFailed);
    let events = events.lock().unwrap().join("\n");
    assert!(!events.contains("wrong-token-0000") && !events.contains("good-token"));

    let reserved = remote(
        "res",
        format!("{base}/mcp"),
        vec![("Mcp-Session-Id", "forged")],
    );
    assert!(m.tools(&reserved, &scope()).await.is_err());
}

#[tokio::test]
async fn redirects_are_not_followed_and_bodies_are_capped() {
    let (base, seen) = serve().await;
    let (m, _) = manager();
    let r = m
        .tools(
            &remote("redir", format!("{base}/redirect"), vec![]),
            &scope(),
        )
        .await;
    assert!(r.is_err(), "a 307 must not be followed");
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|(_, path, _)| path != "/mcp")
    );

    let r = m
        .tools(&remote("big", format!("{base}/big"), vec![]), &scope())
        .await;
    assert!(r.is_err(), "a 9 MiB tools/list must be refused: {r:?}");
}

#[tokio::test]
async fn urls_follow_the_m1_rules() {
    let (m, _) = manager();
    for url in [
        "http://8.8.8.8/mcp",
        "https://user:pw@example.com/mcp",
        "https://example.com/mcp?token=x",
        "ftp://example.com/mcp",
    ] {
        let r = m.tools(&remote("u", url.into(), vec![]), &scope()).await;
        assert!(matches!(r, Err(McpError::InsecureUrl)), "{url}: {r:?}");
    }
    let r = m
        .tools(
            &remote("down", "http://127.0.0.1:1/mcp".into(), vec![]),
            &scope(),
        )
        .await;
    assert!(matches!(r, Err(McpError::Unreachable(_))), "{r:?}");
    assert_eq!(m.status("down").state, McpState::Unreachable);
}
