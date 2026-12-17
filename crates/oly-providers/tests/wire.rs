//! The three wire formats against a fake server replaying the documented SSE.

mod common;

use std::sync::Arc;

use common::{Reply, fixture, provider, serve};
use futures_util::StreamExt;
use oly_domain::{ReasoningEffort, TokenUsage, Vendor};
use oly_providers::{
    BaseUrl, ChatMessage, FinishReason, HttpProvider, ModelProvider, ProviderConfig, ProviderError,
    ProviderEvent, Role, TurnRequest,
};
use serde_json::json;

fn turn(model: &str) -> TurnRequest {
    TurnRequest {
        model: model.into(),
        system: Some("Be brief.".into()),
        messages: vec![
            ChatMessage {
                role: Role::User,
                text: "Hi".into(),
            },
            ChatMessage {
                role: Role::Assistant,
                text: "Hello".into(),
            },
            ChatMessage {
                role: Role::User,
                text: "Again".into(),
            },
        ],
        max_output_tokens: None,
        reasoning: None,
    }
}

async fn collect(p: &HttpProvider, req: TurnRequest) -> Vec<Result<ProviderEvent, ProviderError>> {
    p.stream(req).collect().await
}

fn ok(events: Vec<Result<ProviderEvent, ProviderError>>) -> Vec<ProviderEvent> {
    events.into_iter().map(|e| e.unwrap()).collect()
}

fn text(s: &str) -> ProviderEvent {
    ProviderEvent::TextDelta(s.into())
}

fn usage(
    input: u32,
    output: u32,
    cache_read: u32,
    cache_write: u32,
    reasoning: u32,
) -> ProviderEvent {
    ProviderEvent::Usage(TokenUsage {
        input,
        output,
        cache_read,
        cache_write,
        reasoning,
    })
}

#[tokio::test]
async fn anthropic_text_stream_and_request() {
    let fake = serve(vec![Reply::sse(&fixture("anthropic/text.sse"))]).await;
    let p = provider(Vendor::Anthropic, &fake.url("/v1"), Some("sk-ant-test"));
    let events = ok(collect(&p, turn("claude-opus-5-5")).await);
    assert_eq!(
        events,
        vec![
            usage(25, 1, 0, 0, 0),
            text("Hello"),
            text("!"),
            usage(25, 15, 0, 0, 0),
            ProviderEvent::Finish(FinishReason::EndTurn)
        ]
    );
    let r = &fake.requests()[0];
    assert!(r.head.starts_with("POST /v1/messages "));
    assert_eq!(r.header("x-api-key").as_deref(), Some("sk-ant-test"));
    assert_eq!(r.header("anthropic-version").as_deref(), Some("2026-10-21"));
    assert_eq!(r.header("authorization"), None);
    assert_eq!(
        r.json(),
        json!({
            "model": "claude-opus-5-5", "max_tokens": 8192, "stream": true, "system": "Be brief.",
            "messages": [
                {"role": "user", "content": "Hi"},
                {"role": "assistant", "content": "Hello"},
                {"role": "user", "content": "Again"}
            ]
        })
    );
}

#[tokio::test]
async fn anthropic_thinking_with_catalog_reasoning_wire() {
    let fake = serve(vec![Reply::sse(&fixture("anthropic/thinking.sse"))]).await;
    let p = HttpProvider::new(ProviderConfig {
        vendor: Vendor::Anthropic,
        base_url: BaseUrl::parse(&fake.url("/v1")).unwrap(),
        api_key: Some("k".into()),
        reasoning: Some(Arc::new(|model, effort| {
            assert_eq!(model, "claude-opus-5-5");
            let effort = match effort {
                ReasoningEffort::High => "high",
                _ => "low",
            };
            Some(json!({"thinking": {"type": "adaptive", "display": "summarized"}, "output_config": {"effort": effort}}))
        })),
        limits: common::fast_limits(),
        address_class: None,
    })
    .unwrap();
    let mut req = turn("claude-opus-5-5");
    req.reasoning = Some(ReasoningEffort::High);
    req.max_output_tokens = Some(20_000);
    let events = ok(collect(&p, req).await);
    let reasoning: String = events
        .iter()
        .filter_map(|e| match e {
            ProviderEvent::ReasoningDelta(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        reasoning.starts_with("I need to find the GCD")
            && reasoning.ends_with("GCD(1071, 462) = 21.")
    );
    assert!(events.contains(&text(
        "The greatest common divisor of 1071 and 462 is **21**."
    )));
    assert_eq!(
        events.last(),
        Some(&ProviderEvent::Finish(FinishReason::EndTurn))
    );
    let body = fake.requests()[0].json();
    assert_eq!(
        body["thinking"],
        json!({"type": "adaptive", "display": "summarized"})
    );
    assert_eq!(body["output_config"], json!({"effort": "high"}));
    assert_eq!(body["max_tokens"], 20_000);
}

#[tokio::test]
async fn anthropic_cumulative_usage_with_cache() {
    let fake = serve(vec![Reply::sse(&fixture("anthropic/usage.sse"))]).await;
    let p = provider(Vendor::Anthropic, &fake.url("/v1"), Some("k"));
    let events = ok(collect(&p, turn("m")).await);
    assert_eq!(
        events,
        vec![
            usage(2679, 3, 0, 0, 0),
            text("Found it."),
            usage(10682, 510, 0, 0, 0),
            ProviderEvent::Finish(FinishReason::EndTurn)
        ]
    );
}

#[tokio::test]
async fn anthropic_error_event_mid_stream_keeps_the_partial() {
    let fake = serve(vec![Reply::sse(&fixture("anthropic/error.sse"))]).await;
    let p = provider(Vendor::Anthropic, &fake.url("/v1"), Some("k"));
    let events = collect(&p, turn("m")).await;
    assert_eq!(events.len(), 3);
    assert_eq!(events[1].as_ref().unwrap(), &text("Hello"));
    let e = events[2].as_ref().unwrap_err();
    assert_eq!(e.kind, oly_providers::ProviderErrorKind::Overloaded);
    assert_eq!(e.status, None);
    assert_eq!(fake.requests().len(), 1, "no retry after the first byte");
}

#[tokio::test]
async fn openai_stream_usage_and_request() {
    let fake = serve(vec![Reply::sse(&fixture("openai/stream.sse"))]).await;
    let p = provider(Vendor::Openai, &fake.url("/v1"), Some("sk-proj-test"));
    let events = ok(collect(&p, turn("gpt-6.3-astra")).await);
    assert_eq!(
        events,
        vec![
            text("Hello"),
            usage(200, 300, 1000, 0, 128),
            ProviderEvent::Finish(FinishReason::EndTurn)
        ]
    );
    let r = &fake.requests()[0];
    assert!(r.head.starts_with("POST /v1/chat/completions "));
    assert_eq!(
        r.header("authorization").as_deref(),
        Some("Bearer sk-proj-test")
    );
    let body = r.json();
    assert_eq!(body["stream_options"], json!({"include_usage": true}));
    assert_eq!(body["max_completion_tokens"], 8192);
    assert!(body.get("max_tokens").is_none());
    assert_eq!(
        body["messages"][0],
        json!({"role": "system", "content": "Be brief."})
    );
    assert_eq!(body["messages"].as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn openrouter_reasoning_comment_and_cache_write() {
    let fake = serve(vec![Reply::sse(&fixture("openrouter/stream.sse"))]).await;
    let p = provider(Vendor::Openrouter, &fake.url("/api/v1"), Some("sk-or-test"));
    let events = ok(collect(&p, turn("anthropic/claude-opus-5-5")).await);
    assert_eq!(
        events,
        vec![
            ProviderEvent::ReasoningDelta("Let me think about this step by step...".into()),
            text("Hi!"),
            usage(94, 2, 0, 100, 0),
            ProviderEvent::Finish(FinishReason::MaxTokens)
        ]
    );
}

#[tokio::test]
async fn openrouter_error_chunk_mid_stream() {
    let fake = serve(vec![Reply::sse(&fixture("openrouter/error.sse"))]).await;
    let p = provider(Vendor::Openrouter, &fake.url("/api/v1"), Some("k"));
    let events = collect(&p, turn("m")).await;
    assert_eq!(events[0].as_ref().unwrap(), &text("Partial"));
    let e = events[1].as_ref().unwrap_err();
    assert_eq!(e.kind, oly_providers::ProviderErrorKind::Server);
    assert_eq!(events.len(), 2);
}

#[tokio::test]
async fn ollama_and_lmstudio_reasoning_fields() {
    let fake = serve(vec![Reply::sse(&fixture("ollama/stream.sse"))]).await;
    let p = provider(Vendor::Ollama, &fake.url("/v1"), None);
    let events = ok(collect(&p, turn("qwen3:0.6b")).await);
    assert_eq!(
        events,
        vec![
            ProviderEvent::ReasoningDelta("The user greets me.".into()),
            text("Hi"),
            usage(11, 9, 0, 0, 0),
            ProviderEvent::Finish(FinishReason::EndTurn)
        ]
    );
    let r = &fake.requests()[0];
    assert_eq!(r.header("authorization"), None);
    assert_eq!(r.json()["max_tokens"], 8192);

    let fake = serve(vec![Reply::sse(&fixture("lmstudio/stream.sse"))]).await;
    let p = provider(Vendor::Lmstudio, &fake.url("/v1"), None);
    let events = ok(collect(&p, turn("deepseek-r1-distill-qwen-7b")).await);
    assert_eq!(
        events,
        vec![
            ProviderEvent::ReasoningDelta("Short answer.".into()),
            text("Hello"),
            usage(5, 7, 0, 0, 0),
            ProviderEvent::Finish(FinishReason::EndTurn)
        ]
    );
}

#[tokio::test]
async fn gemini_stream_thoughts_usage_and_request() {
    let fake = serve(vec![Reply::sse(&fixture("gemini/stream.sse"))]).await;
    let p = provider(Vendor::Gemini, &fake.url("/v1beta"), Some("AIza-test"));
    let events = ok(collect(&p, turn("gemini-3.8-flash")).await);
    assert_eq!(
        events[0],
        ProviderEvent::ReasoningDelta("**Planning the story**".into())
    );
    assert_eq!(events[2], text("She opened the old book."));
    let n = events.len();
    assert_eq!(events[n - 2], usage(8, 460, 0, 0, 398));
    assert_eq!(events[n - 1], ProviderEvent::Finish(FinishReason::EndTurn));
    let r = &fake.requests()[0];
    assert_eq!(
        r.path(),
        "/v1beta/models/gemini-3.8-flash:streamGenerateContent?alt=sse"
    );
    assert_eq!(r.header("x-goog-api-key").as_deref(), Some("AIza-test"));
    assert!(!r.head.contains("key="), "the key never goes in the URL");
    assert_eq!(
        r.json(),
        json!({
            "contents": [
                {"role": "user", "parts": [{"text": "Hi"}]},
                {"role": "model", "parts": [{"text": "Hello"}]},
                {"role": "user", "parts": [{"text": "Again"}]}
            ],
            "systemInstruction": {"parts": [{"text": "Be brief."}]},
            "generationConfig": {"maxOutputTokens": 8192}
        })
    );
}

#[tokio::test]
async fn gemini_blocked_prompt_is_content_filter() {
    let fake = serve(vec![Reply::sse(&fixture("gemini/blocked.sse"))]).await;
    let p = provider(Vendor::Gemini, &fake.url("/v1beta"), Some("k"));
    let events = ok(collect(&p, turn("m")).await);
    assert_eq!(
        events,
        vec![
            usage(12, 0, 0, 0, 0),
            ProviderEvent::Finish(FinishReason::ContentFilter)
        ]
    );
}

#[tokio::test]
async fn list_models_per_vendor() {
    // Anthropic: two pages through `after_id`; fields per platform.claude.com models list (2026-12-16).
    let fake = serve(vec![
        Reply::json(200, r#"{"data":[{"type":"model","id":"claude-opus-5-5","display_name":"Claude Opus 5.5","created_at":"2026-11-01T00:00:00Z","max_input_tokens":1000000,"max_tokens":128000}],"has_more":true,"first_id":"claude-opus-5-5","last_id":"claude-opus-5-5"}"#),
        Reply::json(200, r#"{"data":[{"type":"model","id":"claude-haiku-5","display_name":"Claude Haiku 5","created_at":"2026-10-01T00:00:00Z"}],"has_more":false,"first_id":"claude-haiku-5","last_id":"claude-haiku-5"}"#),
    ])
    .await;
    let models = provider(Vendor::Anthropic, &fake.url("/v1"), Some("k"))
        .list_models()
        .await
        .unwrap();
    assert_eq!(
        models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["claude-opus-5-5", "claude-haiku-5"]
    );
    assert_eq!(models[0].label.as_deref(), Some("Claude Opus 5.5"));
    assert_eq!(models[0].context_window, Some(1_000_000));
    let reqs = fake.requests();
    assert_eq!(reqs[0].path(), "/v1/models?limit=1000");
    assert_eq!(
        reqs[1].path(),
        "/v1/models?limit=1000&after_id=claude-opus-5-5"
    );

    // Gemini: chat models only, `models/` prefix dropped; fields per aistudio.google.com models.list.
    let fake = serve(vec![Reply::json(200, r#"{"models":[{"name":"models/gemini-3.8-flash","displayName":"Gemini 3.8 Flash","inputTokenLimit":1048576,"outputTokenLimit":65536,"supportedGenerationMethods":["generateContent","countTokens"]},{"name":"models/text-embedding-005","displayName":"Embedding","inputTokenLimit":2048,"supportedGenerationMethods":["embedContent"]}]}"#)]).await;
    let models = provider(Vendor::Gemini, &fake.url("/v1beta"), Some("k"))
        .list_models()
        .await
        .unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "gemini-3.8-flash");
    assert_eq!(models[0].context_window, Some(1_048_576));
    assert_eq!(fake.requests()[0].path(), "/v1beta/models?pageSize=1000");

    // A page with no chat model is not the last page: follow `nextPageToken`.
    let fake = serve(vec![
        Reply::json(200, r#"{"models":[{"name":"models/text-embedding-005","supportedGenerationMethods":["embedContent"]}],"nextPageToken":"p2"}"#),
        Reply::json(200, r#"{"models":[{"name":"models/gemini-3.8-pro","supportedGenerationMethods":["generateContent"]}]}"#),
    ])
    .await;
    let models = provider(Vendor::Gemini, &fake.url("/v1beta"), Some("k"))
        .list_models()
        .await
        .unwrap();
    assert_eq!(
        models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["gemini-3.8-pro"]
    );
    assert_eq!(
        fake.requests()[1].path(),
        "/v1beta/models?pageSize=1000&pageToken=p2"
    );

    // OpenRouter: `name` and `context_length`.
    let fake = serve(vec![Reply::json(
        200,
        r#"{"data":[{"id":"openai/gpt-6","name":"OpenAI: GPT-6","context_length":400000}]}"#,
    )])
    .await;
    let models = provider(Vendor::Openrouter, &fake.url("/api/v1"), Some("k"))
        .list_models()
        .await
        .unwrap();
    assert_eq!(models[0].label.as_deref(), Some("OpenAI: GPT-6"));
    assert_eq!(models[0].context_window, Some(400_000));

    // Ollama with no model answers `"data": null` (live capture, 0.20.2).
    let fake = serve(vec![Reply::json(200, &fixture("ollama/models_empty.json"))]).await;
    assert!(
        provider(Vendor::Ollama, &fake.url("/v1"), None)
            .list_models()
            .await
            .unwrap()
            .is_empty()
    );

    // Something that is not an OpenAI-compatible server.
    let fake = serve(vec![Reply::with(
        200,
        "text/html",
        "<html>router login</html>",
    )])
    .await;
    let e = provider(Vendor::OpenaiCompat, &fake.url("/v1"), Some("k"))
        .list_models()
        .await
        .unwrap_err();
    assert_eq!(e.kind, oly_providers::ProviderErrorKind::Protocol);
}
