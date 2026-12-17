//! A scripted HTTP/1.1 server on loopback: one request per connection, replies
//! served in order (the last one repeats), every request recorded.

#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use oly_domain::Vendor;
use oly_providers::{BaseUrl, HttpProvider, Limits, ProviderConfig};
use secrecy::SecretString;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Clone, Default)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// Written in order, each after its delay.
    pub chunks: Vec<(Duration, Vec<u8>)>,
    /// Written forever after `chunks` until the client goes away.
    pub forever: Option<Vec<u8>>,
    /// Keep the connection open without writing anything else.
    pub hang: bool,
    /// Read the request, then close without answering (reset after send).
    pub close: bool,
}

impl Reply {
    pub fn sse(body: &str) -> Self {
        Self::with(200, "text/event-stream", body)
    }

    pub fn json(status: u16, body: &str) -> Self {
        Self::with(status, "application/json", body)
    }

    pub fn with(status: u16, content_type: &str, body: &str) -> Self {
        Self {
            status,
            headers: vec![("content-type".into(), content_type.into())],
            chunks: vec![(Duration::ZERO, body.as_bytes().to_vec())],
            ..Self::default()
        }
    }

    pub fn header(mut self, k: &str, v: &str) -> Self {
        self.headers.push((k.into(), v.into()));
        self
    }
}

#[derive(Debug, Clone)]
pub struct Recorded {
    /// Request line and headers, lowercase header names as sent.
    pub head: String,
    pub body: String,
}

impl Recorded {
    pub fn path(&self) -> &str {
        self.head.split_whitespace().nth(1).unwrap_or_default()
    }

    pub fn header(&self, name: &str) -> Option<String> {
        self.head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case(name).then(|| v.trim().to_owned())
        })
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap()
    }
}

pub struct Fake {
    pub addr: std::net::SocketAddr,
    pub requests: Arc<Mutex<Vec<Recorded>>>,
    /// Set when a `forever` reply could not write any more (client dropped).
    pub client_gone: Arc<AtomicBool>,
}

impl Fake {
    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }
}

pub async fn serve(replies: Vec<Reply>) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let client_gone = Arc::new(AtomicBool::new(false));
    let next = Arc::new(AtomicUsize::new(0));
    let (reqs, gone) = (requests.clone(), client_gone.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let reply = replies[next.fetch_add(1, Ordering::SeqCst).min(replies.len() - 1)].clone();
            let (reqs, gone) = (reqs.clone(), gone.clone());
            tokio::spawn(async move {
                let Some(rec) = read_request(&mut sock).await else {
                    return;
                };
                reqs.lock().unwrap().push(rec);
                if reply.close {
                    return;
                }
                let mut head = format!("HTTP/1.1 {} X\r\nconnection: close\r\n", reply.status);
                for (k, v) in &reply.headers {
                    head.push_str(&format!("{k}: {v}\r\n"));
                }
                head.push_str("\r\n");
                if sock.write_all(head.as_bytes()).await.is_err() {
                    return;
                }
                for (delay, bytes) in &reply.chunks {
                    tokio::time::sleep(*delay).await;
                    if sock.write_all(bytes).await.is_err() || sock.flush().await.is_err() {
                        return;
                    }
                }
                if let Some(bytes) = &reply.forever {
                    loop {
                        if sock.write_all(bytes).await.is_err() {
                            gone.store(true, Ordering::SeqCst);
                            return;
                        }
                    }
                }
                if reply.hang {
                    tokio::time::sleep(Duration::from_secs(3600)).await;
                }
            });
        }
    });
    Fake {
        addr,
        requests,
        client_gone,
    }
}

async fn read_request(sock: &mut tokio::net::TcpStream) -> Option<Recorded> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 8192];
    let head_end = loop {
        let n = sock.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let len: usize = head
        .lines()
        .find_map(|l| {
            l.split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        })
        .and_then(|(_, v)| v.trim().parse().ok())
        .unwrap_or(0);
    while buf.len() < head_end + len {
        let n = sock.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body = String::from_utf8_lossy(&buf[head_end..]).into_owned();
    Some(Recorded { head, body })
}

/// Fixture text without the `#` source header lines.
pub fn fixture(path: &str) -> String {
    let full = format!("{}/tests/fixtures/{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(full)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| format!("{l}\n"))
        .collect()
}

pub fn fast_limits() -> Limits {
    Limits {
        first_byte: Duration::from_millis(600),
        idle: Duration::from_millis(400),
        retry_base: Duration::from_millis(20),
        ..Limits::default()
    }
}

pub fn provider(vendor: Vendor, base: &str, key: Option<&str>) -> HttpProvider {
    HttpProvider::new(ProviderConfig {
        vendor,
        base_url: BaseUrl::parse(base).unwrap(),
        api_key: key.map(SecretString::from),
        reasoning: None,
        limits: fast_limits(),
        address_class: None,
    })
    .unwrap()
}
