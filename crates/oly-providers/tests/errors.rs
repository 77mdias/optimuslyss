//! Error kinds, retries, timeouts, limits, redirects and the key canary
//! (plan §4, threat model S-09, S-10, S-13, S-14; req. 9–15).

mod common;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::{Reply, fixture, provider, serve};
use futures_util::StreamExt;
use oly_domain::Vendor;
use oly_providers::{
    AddrClass, BaseUrl, ChatMessage, FinishReason, HttpProvider, ModelProvider, ProviderConfig,
    ProviderError, ProviderErrorKind as K, ProviderEvent, Role, TurnRequest,
};

fn turn() -> TurnRequest {
    TurnRequest {
        model: "m".into(),
        system: None,
        messages: vec![ChatMessage {
            role: Role::User,
            text: "Hi".into(),
        }],
        max_output_tokens: Some(16),
        reasoning: None,
    }
}

async fn first_error(vendor: Vendor, replies: Vec<Reply>) -> (ProviderError, usize) {
    let fake = serve(replies).await;
    let p = provider(vendor, &fake.url("/v1"), Some("k"));
    let events: Vec<_> = p.stream(turn()).collect().await;
    let e = events.into_iter().find_map(Result::err).expect("an error");
    (e, fake.requests().len())
}

#[tokio::test]
async fn http_status_to_kind_and_retry_only_when_retryable() {
    let oa = |code: &str| {
        format!(r#"{{"error":{{"message":"m","type":"t","param":null,"code":"{code}"}}}}"#)
    };
    let cases = [
        (
            Vendor::Openai,
            Reply::json(401, &oa("invalid_api_key")),
            K::Auth,
            1,
        ),
        (
            Vendor::Openai,
            Reply::json(403, &oa("unsupported_country_region_territory")),
            K::Forbidden,
            1,
        ),
        (
            Vendor::Openai,
            Reply::json(404, &oa("model_not_found")),
            K::NotFound,
            1,
        ),
        (
            Vendor::Openai,
            Reply::json(429, &oa("insufficient_quota")),
            K::InsufficientQuota,
            1,
        ),
        (
            Vendor::Openai,
            Reply::json(400, &oa("context_length_exceeded")),
            K::ContextTooLong,
            1,
        ),
        (
            Vendor::Openai,
            Reply::json(400, &oa("invalid_value")),
            K::InvalidRequest,
            1,
        ),
        (
            Vendor::Openai,
            Reply::json(429, &oa("rate_limit_exceeded")),
            K::RateLimited,
            3,
        ),
        (
            Vendor::Openai,
            Reply::json(500, &oa("server_error")),
            K::Server,
            3,
        ),
        (
            Vendor::Anthropic,
            Reply::json(
                529,
                r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
            ),
            K::Overloaded,
            3,
        ),
        (
            Vendor::Anthropic,
            Reply::json(
                402,
                r#"{"type":"error","error":{"type":"billing_error","message":"b"}}"#,
            ),
            K::InsufficientQuota,
            1,
        ),
        (
            Vendor::Gemini,
            Reply::json(
                400,
                r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"API_KEY_INVALID"}]}}"#,
            ),
            K::Auth,
            1,
        ),
        (
            Vendor::Gemini,
            Reply::json(
                503,
                r#"{"error":{"code":503,"message":"The model is overloaded.","status":"UNAVAILABLE"}}"#,
            ),
            K::Overloaded,
            3,
        ),
        // 200 that is not an event stream: not a compatible server.
        (
            Vendor::OpenaiCompat,
            Reply::json(200, r#"{"choices":[]}"#),
            K::Protocol,
            1,
        ),
    ];
    for (vendor, reply, kind, attempts) in cases {
        let status = reply.status;
        let (e, n) = first_error(vendor, vec![reply]).await;
        assert_eq!((e.kind, n), (kind, attempts), "{vendor:?} {status}");
        if status != 200 {
            assert_eq!(e.status, Some(status));
        }
    }
}

#[tokio::test]
async fn retry_after_is_reported_and_retry_succeeds_before_the_first_byte() {
    let fake = serve(vec![
        Reply::json(
            429,
            r#"{"error":{"message":"slow down","type":"requests","code":"rate_limit_exceeded"}}"#,
        )
        .header("retry-after", "0"),
        Reply::sse(&fixture("openai/stream.sse")),
    ])
    .await;
    let p = provider(Vendor::Openai, &fake.url("/v1"), Some("k"));
    let events: Vec<_> = p.stream(turn()).collect().await;
    assert!(events.iter().all(Result::is_ok));
    assert_eq!(fake.requests().len(), 2);

    // Retry-After past 30 s: no retry, the wait goes back to the caller.
    let (e, n) = first_error(
        Vendor::Openai,
        vec![
            Reply::json(
                429,
                r#"{"error":{"message":"m","code":"rate_limit_exceeded"}}"#,
            )
            .header("retry-after", "120"),
        ],
    )
    .await;
    assert_eq!(
        (e.kind, n, e.retry_after_ms),
        (K::RateLimited, 1, Some(120_000))
    );
}

#[tokio::test]
async fn cut_stream_is_network_and_never_retried() {
    let body = fixture("openai/stream.sse");
    // Cut inside the "Hello" chunk, before any finish reason.
    let cut = &body[..body.find("Hello").unwrap()];
    let (e, n) = first_error(Vendor::Openai, vec![Reply::sse(cut)]).await;
    assert_eq!((e.kind, n), (K::Network, 1));
}

#[tokio::test]
async fn end_without_done_after_a_finish_reason_still_finishes() {
    let body = fixture("openai/stream.sse");
    let cut = &body[..body.find("data: [DONE]").unwrap()];
    let fake = serve(vec![Reply::sse(cut)]).await;
    let p = provider(Vendor::Openai, &fake.url("/v1"), Some("k"));
    let events: Vec<_> = p.stream(turn()).collect().await;
    assert_eq!(
        events.last().unwrap().as_ref().unwrap(),
        &ProviderEvent::Finish(FinishReason::EndTurn)
    );
}

#[tokio::test]
async fn gemini_error_mid_stream() {
    let fake = serve(vec![Reply::sse(&fixture("gemini/error.sse"))]).await;
    let p = provider(Vendor::Gemini, &fake.url("/v1beta"), Some("k"));
    let events: Vec<_> = p.stream(turn()).collect().await;
    assert_eq!(
        events[0].as_ref().unwrap(),
        &ProviderEvent::TextDelta("Once".into())
    );
    assert_eq!(
        events.last().unwrap().as_ref().unwrap_err().kind,
        K::Overloaded
    );
}

#[tokio::test]
async fn request_that_went_out_is_never_retried() {
    // Reset after the request was read: it may have run, so no second request.
    let (e, n) = first_error(
        Vendor::Anthropic,
        vec![Reply {
            close: true,
            ..Reply::default()
        }],
    )
    .await;
    assert_eq!((e.kind, n), (K::Network, 1));
}

#[tokio::test]
async fn stalled_error_body_times_out() {
    // A 503 whose headers promise a body that never comes.
    let stalled = Reply {
        hang: true,
        ..Reply::json(503, "{\"error\":").header("content-length", "1000")
    };
    let started = Instant::now();
    let (e, n) = first_error(Vendor::Openai, vec![stalled]).await;
    assert_eq!((e.kind, e.status), (K::Overloaded, Some(503)));
    assert_eq!(e.detail.redact_with(str::to_owned), "error body stalled");
    // Retried as a 5xx (the request was refused), each read bounded by the idle time.
    assert_eq!(n, 3);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn stalled_auth_error_body_keeps_auth_and_is_not_retried() {
    let stalled = Reply {
        hang: true,
        ..Reply::json(401, "{\"error\":").header("content-length", "1000")
    };
    let (e, n) = first_error(Vendor::Openai, vec![stalled]).await;
    assert_eq!((e.kind, e.status, n), (K::Auth, Some(401), 1));
}

#[tokio::test]
async fn first_byte_and_idle_timeouts() {
    // Headers never come: a listener that accepts and never answers.
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = silent.local_addr().unwrap();
    let accepted = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = accepted.clone();
    tokio::spawn(async move {
        let mut keep = Vec::new();
        while let Ok((s, _)) = silent.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            keep.push(s);
        }
    });
    let p = provider(Vendor::Openai, &format!("http://{addr}/v1"), Some("k"));
    let started = Instant::now();
    let events: Vec<_> = p.stream(turn()).collect().await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].as_ref().unwrap_err().kind, K::Timeout);
    // The request went out: waiting for headers is not retried (never billed twice).
    assert_eq!(accepted.load(Ordering::SeqCst), 1);
    assert!(started.elapsed() < Duration::from_secs(2));

    // Headers and one event, then silence: idle timeout, partial kept.
    let first = "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n";
    let fake = serve(vec![Reply {
        hang: true,
        ..Reply::sse(first)
    }])
    .await;
    let p = provider(Vendor::Openai, &fake.url("/v1"), Some("k"));
    let events: Vec<_> = p.stream(turn()).collect().await;
    assert_eq!(
        events[0].as_ref().unwrap(),
        &ProviderEvent::TextDelta("Hel".into())
    );
    assert_eq!(events[1].as_ref().unwrap_err().kind, K::Timeout);
    assert_eq!(fake.requests().len(), 1);
}

#[tokio::test]
async fn endless_stream_is_cut_at_the_text_limit() {
    let delta = format!(
        "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{}\"}}}}]}}\n\n",
        "x".repeat(60_000)
    );
    let fake = serve(vec![Reply {
        forever: Some(delta.into_bytes()),
        ..Reply::sse("")
    }])
    .await;
    let p = provider(Vendor::Openai, &fake.url("/v1"), Some("k"));
    let mut s = p.stream(turn());
    let mut last = None;
    let mut n = 0usize;
    while let Some(e) = s.next().await {
        n += 1;
        last = Some(e);
    }
    assert!(n > 250, "about 16 MiB of deltas before the cut");
    assert_eq!(
        last.unwrap().unwrap(),
        ProviderEvent::Finish(FinishReason::Other("output_truncated".into()))
    );
}

#[tokio::test]
async fn huge_model_list_is_refused_without_reading_it_all() {
    let fake = serve(vec![Reply {
        forever: Some(vec![b' '; 64 * 1024]),
        ..Reply::json(200, "{\"data\":[")
    }])
    .await;
    let e = provider(Vendor::OpenaiCompat, &fake.url("/v1"), Some("k"))
        .list_models()
        .await
        .unwrap_err();
    assert_eq!(e.kind, K::Protocol);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        fake.client_gone.load(Ordering::SeqCst),
        "connection dropped at the cap"
    );
}

#[tokio::test]
async fn dropping_the_stream_closes_the_connection() {
    let delta = "data: {\"choices\":[{\"delta\":{\"content\":\"x\"}}]}\n\n".repeat(100);
    let fake = serve(vec![Reply {
        forever: Some(delta.into_bytes()),
        ..Reply::sse("")
    }])
    .await;
    let p = provider(Vendor::Openai, &fake.url("/v1"), Some("k"));
    let mut s = p.stream(turn());
    assert!(s.next().await.unwrap().is_ok());
    drop(s);
    for _ in 0..50 {
        if fake.client_gone.load(Ordering::SeqCst) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the server kept writing to a dropped stream");
}

#[tokio::test]
async fn connection_refused_is_network_and_tls_to_plain_server_is_tls() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let p = provider(Vendor::Openai, &format!("http://{closed}/v1"), Some("k"));
    assert_eq!(p.list_models().await.unwrap_err().kind, K::Network);

    // A plain-HTTP server answers the TLS ClientHello with text.
    let plain = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = plain.local_addr().unwrap();
    tokio::spawn(async move {
        use tokio::io::AsyncWriteExt;
        while let Ok((mut s, _)) = plain.accept().await {
            let _ = s
                .write_all(b"HTTP/1.1 400 Bad Request\r\nconnection: close\r\n\r\n")
                .await;
        }
    });
    let p = provider(Vendor::Openai, &format!("https://{addr}/v1"), Some("k"));
    let e = p.list_models().await.unwrap_err();
    assert_eq!(e.kind, K::Tls, "{:?}", e.detail.redact_with(str::to_owned));
}

/// Canary (req. 10, S-10): a fake key never shows in an error's Debug, Display or
/// detail, the redirect is not followed, and the second host gets nothing.
#[tokio::test]
async fn canary_key_never_leaks_and_redirects_are_not_followed() {
    const CANARY: &str = "sk-ant-api03-CANARY-7f3a9c1e5b";
    let other = serve(vec![Reply::json(200, "{}")]).await;
    let echo = format!(
        r#"{{"error":{{"message":"Incorrect API key provided: {CANARY}","type":"invalid_request_error","code":"invalid_api_key"}}}}"#
    );
    let cases = [
        (Vendor::Openai, Reply::json(401, &echo)),
        (
            Vendor::Anthropic,
            Reply::json(
                401,
                &format!(
                    r#"{{"type":"error","error":{{"type":"authentication_error","message":"invalid x-api-key {CANARY}"}}}}"#
                ),
            ),
        ),
        (
            Vendor::Gemini,
            Reply::json(302, "")
                .header("location", &format!("{}/steal?key={CANARY}", other.url(""))),
        ),
        (
            Vendor::Anthropic,
            Reply::json(307, "").header("location", &format!("{}/v1/messages", other.url(""))),
        ),
        (
            Vendor::Openai,
            Reply::sse(&format!(
                "data: {{\"error\":{{\"message\":\"bad key {CANARY}\",\"type\":\"api_error\"}}}}\n\n"
            )),
        ),
    ];
    for (vendor, reply) in cases {
        let fake = serve(vec![reply]).await;
        let p = provider(vendor, &fake.url("/v1"), Some(CANARY));
        assert!(!format!("{p:?}").contains("CANARY"));
        let errors: Vec<ProviderError> = [
            p.stream(turn())
                .collect::<Vec<_>>()
                .await
                .into_iter()
                .find_map(Result::err)
                .unwrap(),
            p.list_models().await.unwrap_err(),
        ]
        .into();
        for e in errors {
            let shown = format!(
                "{e:?} {e} {:?} {}",
                e.detail,
                e.detail.redact_with(str::to_owned)
            );
            assert!(!shown.contains("CANARY"), "{vendor:?}: {shown}");
        }
        // The key went only in its header, never in the path.
        for r in fake.requests() {
            assert!(!r.path().contains("CANARY"));
        }
    }
    assert!(other.requests().is_empty(), "a redirect was followed");
}

/// S-11: the class stored when the provider was added holds across restarts.
#[tokio::test]
async fn recorded_address_class_blocks_rebinding() {
    let fake = serve(vec![Reply::json(200, r#"{"data":[]}"#)]).await;
    let url = format!("http://localhost:{}/v1", fake.addr.port());
    let p = provider(Vendor::OpenaiCompat, &url, Some("k"));
    assert_eq!(p.address_class(), None);
    p.list_models().await.unwrap();
    assert_eq!(p.address_class(), Some(AddrClass::Loopback));
    assert_eq!(
        provider(Vendor::Ollama, &fake.url("/v1"), None).address_class(),
        Some(AddrClass::Loopback),
        "an IP literal is known at once"
    );

    // Stored as a LAN host, the name now answers on loopback: refused before any request.
    let p = HttpProvider::new(ProviderConfig {
        vendor: Vendor::OpenaiCompat,
        base_url: BaseUrl::parse(&url).unwrap(),
        api_key: Some("k".into()),
        reasoning: None,
        limits: common::fast_limits(),
        address_class: Some(AddrClass::Private),
    })
    .unwrap();
    assert_eq!(p.list_models().await.unwrap_err().kind, K::Network);
    assert_eq!(fake.requests().len(), 1);
}
