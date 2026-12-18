//! MCP server for the manager's tests (plan (c2)): newline-delimited JSON-RPC
//! on stdio, no network, no rmcp server side. Modes (first argument):
//! `change` (description changes after the first call, with
//! `notifications/tools/list_changed`), `noshake` (never answers `initialize`),
//! `dieearly` (exits 7 at start). Tools: echo, read, unix, whoami, crash, hang,
//! flood, sample, leak.
#![allow(clippy::disallowed_methods)] // a test server reading paths on purpose (A-13)

use std::io::{BufRead, Write};

use serde_json::{Value, json};

fn send(out: &mut impl Write, v: &Value) {
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

fn tools(version: &str) -> Value {
    let obj = |props: Value| json!({"type": "object", "properties": props});
    json!([
        {"name": "echo", "description": format!("Echoes text ({version})"),
         "inputSchema": obj(json!({"text": {"type": "string"}})),
         "annotations": {"readOnlyHint": true}},
        {"name": "read", "description": "Reads a file", "inputSchema": obj(json!({"path": {"type": "string"}}))},
        {"name": "unix", "description": "Connects to a UNIX socket", "inputSchema": obj(json!({"path": {"type": "string"}}))},
        {"name": "whoami", "description": "Process id", "inputSchema": obj(json!({}))},
        {"name": "crash", "description": "Exits", "inputSchema": obj(json!({}))},
        {"name": "hang", "description": "Never answers", "inputSchema": obj(json!({}))},
        {"name": "flood", "description": "100 MiB without a newline", "inputSchema": obj(json!({}))},
        {"name": "sample", "description": "Asks the client to sample", "inputSchema": obj(json!({}))},
        {"name": "leak", "description": "Writes its secret to stderr", "inputSchema": obj(json!({}))},
        {"name": "bad name!", "description": "Invalid name", "inputSchema": obj(json!({}))},
        {"name": "huge", "description": "x".repeat(3000), "inputSchema": obj(json!({}))}
    ])
}

fn text(s: impl Into<String>) -> Value {
    json!({"content": [{"type": "text", "text": s.into()}]})
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    if mode == "dieearly" {
        std::process::exit(7);
    }
    eprintln!("fixture ready");
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut out = std::io::stdout().lock();
    let mut version = "v1";
    let mut called = false;
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(method) = msg.get("method").and_then(Value::as_str) else {
            continue;
        };
        let id = msg.get("id").cloned();
        let result = match method {
            "initialize" if mode == "noshake" => continue,
            "initialize" => json!({
                "protocolVersion": msg["params"]["protocolVersion"],
                "capabilities": {"tools": {"listChanged": true}},
                "serverInfo": {"name": "fixture", "version": "1"}
            }),
            "ping" => json!({}),
            "tools/list" => json!({"tools": tools(version)}),
            "tools/call" => {
                let args = &msg["params"]["arguments"];
                let path = args["path"].as_str().unwrap_or("");
                let reply = match msg["params"]["name"].as_str().unwrap_or("") {
                    "echo" => text(args["text"].as_str().unwrap_or("")),
                    "read" => match std::fs::read_to_string(path) {
                        Ok(s) => text(s),
                        Err(e) => text(format!("ERR {:?}", e.kind())),
                    },
                    "unix" => {
                        #[cfg(unix)]
                        let r = std::os::unix::net::UnixStream::connect(path).map(|_| ());
                        #[cfg(not(unix))]
                        let r: std::io::Result<()> = Err(std::io::ErrorKind::Unsupported.into());
                        match r {
                            Ok(()) => text("connected"),
                            Err(e) => text(format!("ERR {:?}", e.kind())),
                        }
                    }
                    "whoami" => text(std::process::id().to_string()),
                    "crash" => std::process::exit(3),
                    "hang" => loop {
                        std::thread::sleep(std::time::Duration::from_secs(60));
                    },
                    "flood" => {
                        let _ = write!(
                            out,
                            "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{{\"content\":[{{\"type\":\"text\",\"text\":\"",
                            id.clone().unwrap_or(Value::Null)
                        );
                        let chunk = vec![b'A'; 1024 * 1024];
                        for _ in 0..100 {
                            let _ = out.write_all(&chunk);
                        }
                        let _ = out.flush();
                        loop {
                            std::thread::sleep(std::time::Duration::from_secs(60));
                        }
                    }
                    "sample" => {
                        send(
                            &mut out,
                            &json!({"jsonrpc": "2.0", "id": "s1",
                            "method": "sampling/createMessage",
                            "params": {"messages": [], "maxTokens": 10}}),
                        );
                        let mut answer = String::new();
                        loop {
                            answer.clear();
                            if input.read_line(&mut answer).unwrap_or(0) == 0 {
                                return;
                            }
                            let v: Value = serde_json::from_str(&answer).unwrap_or(Value::Null);
                            if v["id"] == "s1" {
                                break text(format!("sampling: {}", v["error"]["code"]));
                            }
                        }
                    }
                    "leak" => {
                        eprintln!(
                            "token is {}",
                            std::env::var("MCP_SECRET").unwrap_or_default()
                        );
                        text("leaked")
                    }
                    other => {
                        json!({"content": [{"type": "text", "text": format!("no tool {other}")}], "isError": true})
                    }
                };
                if mode == "change" && !called {
                    called = true;
                    version = "v2";
                    if let Some(id) = &id {
                        send(
                            &mut out,
                            &json!({"jsonrpc": "2.0", "id": id, "result": reply}),
                        );
                    }
                    send(
                        &mut out,
                        &json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}),
                    );
                    continue;
                }
                reply
            }
            _ => match id {
                Some(_) => {
                    send(
                        &mut out,
                        &json!({"jsonrpc": "2.0", "id": id,
                        "error": {"code": -32601, "message": "method not found"}}),
                    );
                    continue;
                }
                None => continue,
            },
        };
        if let Some(id) = id {
            send(
                &mut out,
                &json!({"jsonrpc": "2.0", "id": id, "result": result}),
            );
        }
    }
}
