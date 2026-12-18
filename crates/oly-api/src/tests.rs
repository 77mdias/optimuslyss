use std::sync::{Arc, Mutex};
use std::time::Duration;

use oly_core::fake::TestCore;
use serde_json::{Value, json};

use super::*;

async fn call(t: &TestCore, method: &str, params: Value) -> Result<Value, ApiError> {
    dispatch(&CallContext::new(t.core.clone()), method, params).await
}

#[tokio::test]
async fn dispatch_runs_command() {
    let t = TestCore::start().await;
    let out = call(
        &t,
        "app.hello",
        json!({"protocol_version": 1, "client": "test"}),
    )
    .await
    .unwrap();
    assert_eq!(out["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(out["protocol_version"], PROTOCOL_VERSION);
}

#[tokio::test]
async fn dispatch_rejects_unknown_method_and_bad_params() {
    let t = TestCore::start().await;
    let err = call(&t, "nope.nope", json!({})).await.unwrap_err();
    assert_eq!(err.code, "unknown_method");
    let err = call(&t, "app.hello", json!({"client": 3}))
        .await
        .unwrap_err();
    assert_eq!(err.code, "invalid_params");
    let err = call(
        &t,
        "usage.summary",
        json!({"group_by": ["vendor; DROP"], "from": "", "to": "", "utc_offset_minutes": 0}),
    )
    .await
    .unwrap_err();
    assert_eq!(
        err.code, "invalid_params",
        "group_by is a closed enum (S-22)"
    );
}

#[tokio::test]
async fn hello_refuses_newer_protocol() {
    let t = TestCore::start().await;
    let err = call(
        &t,
        "app.hello",
        json!({"protocol_version": PROTOCOL_VERSION + 1, "client": "test"}),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, "protocol_unsupported");
}

/// M2 commands each slice has not built yet; each module lists its own, so the
/// slices never edit the same line.
fn pending() -> Vec<&'static str> {
    [
        agent::PENDING,
        app::PENDING,
        approval::PENDING,
        audit::PENDING,
        mcp::PENDING,
        memory::PENDING,
    ]
    .concat()
}

#[tokio::test]
async fn every_command_has_a_body_except_the_pending_ones() {
    let t = TestCore::start().await;
    let pending = pending();
    for c in COMMANDS {
        let code = call(&t, c.method, json!({})).await.err().map(|e| e.code);
        assert!(
            code.as_deref() != Some("not_implemented") || pending.contains(&c.method),
            "{} has no body",
            c.method
        );
    }
    for p in &pending {
        assert!(
            COMMANDS.iter().any(|c| c.method == *p),
            "PENDING names {p}, which is not in the catalog"
        );
    }
    let streams: Vec<_> = COMMANDS
        .iter()
        .filter(|c| c.stream)
        .map(|c| c.method)
        .collect();
    assert_eq!(streams, ["app.subscribe"]);
}

#[test]
fn catalog_names_follow_convention() {
    // SRS §7.1: `domain.action` in the catalog becomes `domain_action` in Tauri.
    for c in COMMANDS {
        assert_eq!(c.method.replace('.', "_"), c.tauri);
    }
}

/// The core writes `messages.body.turn` as JSON; the history must read it back
/// as `Turn` in every state (running, then done) or the interface loses the cost.
#[tokio::test]
async fn subscribe_send_and_read_back_the_turn() {
    let t = TestCore::start().await;
    let events: Arc<Mutex<Vec<CoreEvent>>> = Arc::default();
    let e = events.clone();
    let sink = EventSink::new("ws:test", move |ev| {
        e.lock().unwrap().push(ev);
        true
    });
    let ctx = CallContext::with_events(t.core.clone(), sink);
    let sub = dispatch(
        &ctx,
        "app.subscribe",
        json!({"topics": ["task.updated", "usage.recorded", "x"]}),
    )
    .await
    .unwrap();
    assert_eq!(sub["topics"], json!(["task.updated", "usage.recorded"]));
    let err = call(&t, "app.subscribe", json!({"topics": []}))
        .await
        .unwrap_err();
    assert_eq!(
        err.code, "invalid_request",
        "a stream command needs the host's sink"
    );

    let found = call(&t, "provider.detect_local", json!({"endpoint": null}))
        .await
        .unwrap();
    let pid = found["providers"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(found["providers"][0]["billing"], "local");
    let models = call(&t, "model.list", json!({"provider_id": pid}))
        .await
        .unwrap();
    assert_eq!(models["models"][0]["price"]["input"], 0, "local is free");
    let sent = call(
        &t,
        "chat.send",
        json!({"thread_id": null, "text": "oi", "model": {"provider_id": pid, "model_id": "fake-model"}, "reasoning": null}),
    )
    .await
    .unwrap();
    let thread_id = sent["thread_id"].clone();
    assert_eq!(sent["text"], "oi");
    tokio::time::timeout(Duration::from_secs(10), async {
        while events.lock().unwrap().len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("task.updated and usage.recorded");
    let page = call(
        &t,
        "chat.history",
        json!({"thread_id": thread_id, "cursor": null, "limit": null}),
    )
    .await
    .unwrap();
    let turn = &page["messages"][1]["turn"];
    assert_eq!(page["messages"][1]["role"], "agent");
    assert_eq!(turn["status"], "done");
    assert_eq!(turn["billing"], "local");
    assert_eq!(turn["est_cost_musd"], 0);
    assert!(turn["usage"]["input"].is_u64());
    let threads = call(&t, "thread.list", json!({"cursor": null, "limit": null}))
        .await
        .unwrap();
    assert_eq!(threads["threads"][0]["last_model"]["provider_id"], pid);
    let summary = call(&t, "usage.summary", json!({"group_by": ["provider"], "from": "2000-01-01", "to": "2999-12-31", "utc_offset_minutes": -180}))
        .await
        .unwrap();
    assert_eq!(summary["rows"][0]["turns"], 1);
    assert_eq!(summary["currency"], "USD");
    let status = call(&t, "catalog.status", json!({})).await.unwrap();
    assert_eq!(status["source"], "embedded");
    let vault = call(&t, "vault.status", json!({})).await.unwrap();
    assert_eq!(vault, json!({"state": "unlocked", "source": "os_keyring"}));
}

#[tokio::test]
async fn provider_errors_carry_vendor_and_host_but_never_the_key() {
    let t = TestCore::start().await;
    let err = call(
        &t,
        "provider.add_api_key",
        json!({"provider_id": null, "vendor": "openai", "label": "", "base_url": null, "key": "sk-invalid-canary-0123"}),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, "invalid_api_key");
    assert_eq!(err.params["vendor"], "OpenAI");
    assert_eq!(err.params["host"], "api.openai.com");
    assert!(!serde_json::to_string(&err).unwrap().contains("canary"));
}

#[tokio::test]
async fn errors_go_out_redacted() {
    let t = TestCore::start().await;
    let key = "sk-wire-canary-0123456789";
    call(
        &t,
        "provider.add_api_key",
        json!({"provider_id": null, "vendor": "openai", "label": "", "base_url": null, "key": key}),
    )
    .await
    .unwrap();
    let err = call(&t, key, json!({})).await.unwrap_err();
    assert_eq!(err.code, "unknown_method");
    assert!(
        !serde_json::to_string(&err).unwrap().contains("canary"),
        "{err:?}"
    );
}
