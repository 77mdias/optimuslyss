//! Tool calls on the three wire formats (M2 c1): calls out of the stream, then the
//! second request carrying the calls, their results and the vendor state back.

mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use common::{Reply, fixture, provider, serve};
use futures_util::StreamExt;
use oly_domain::Vendor;
use oly_providers::{
    ChatMessage, FinishReason, HttpProvider, ModelProvider, ProviderError, ProviderErrorKind,
    ProviderEvent, Role, ToolCall, ToolResult, ToolSpec, TurnRequest, WireState,
};
use serde_json::{Value, json};

fn weather_tool() -> ToolSpec {
    ToolSpec {
        name: "get_weather".into(),
        description: "Current weather for a city".into(),
        input_schema: json!({"type": "object", "properties": {"city": {"type": "string"}}, "required": ["city"]}),
    }
}

fn ask(text: &str) -> TurnRequest {
    TurnRequest {
        model: "m".into(),
        system: None,
        messages: vec![ChatMessage::text(Role::User, text)],
        max_output_tokens: None,
        reasoning: None,
        tools: vec![weather_tool()],
    }
}

/// The request after a tool round: the question, the model's message, the results.
fn second(calls: Vec<ToolCall>, state: Option<WireState>, results: Vec<ToolResult>) -> TurnRequest {
    let mut req = ask("Weather?");
    req.messages.push(ChatMessage {
        tool_calls: calls,
        state,
        ..ChatMessage::text(Role::Assistant, "")
    });
    req.messages.push(ChatMessage {
        tool_results: results,
        ..ChatMessage::text(Role::User, "")
    });
    req
}

fn result(call: &ToolCall, output: &str, is_error: bool) -> ToolResult {
    ToolResult {
        call_id: call.id.clone(),
        name: call.name.clone(),
        output: output.into(),
        is_error,
    }
}

async fn run(p: &HttpProvider, req: TurnRequest) -> Vec<Result<ProviderEvent, ProviderError>> {
    p.stream(req).collect().await
}

async fn run_ok(p: &HttpProvider, req: TurnRequest) -> Vec<ProviderEvent> {
    run(p, req).await.into_iter().map(Result::unwrap).collect()
}

fn calls(events: &[ProviderEvent]) -> Vec<ToolCall> {
    events
        .iter()
        .filter_map(|e| match e {
            ProviderEvent::ToolCall(c) => Some(c.clone()),
            _ => None,
        })
        .collect()
}

fn state(events: &[ProviderEvent]) -> Option<WireState> {
    let mut found = events.iter().filter_map(|e| match e {
        ProviderEvent::State(s) => Some(s.clone()),
        _ => None,
    });
    let s = found.next();
    assert!(found.next().is_none(), "at most one State");
    s
}

fn call(id: &str, name: &str, input: Value) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: name.into(),
        input: Ok(input),
        state: None,
    }
}

/// Serves `fixture` and then a plain text answer for the second request.
async fn two_rounds(vendor: Vendor, path: &str, sse: &str) -> (common::Fake, HttpProvider) {
    let answer = match vendor {
        Vendor::Anthropic => fixture("anthropic/text.sse"),
        Vendor::Gemini => fixture("gemini/stream.sse"),
        _ => fixture("openai/stream.sse"),
    };
    let fake = serve(vec![Reply::sse(sse), Reply::sse(&answer)]).await;
    let p = provider(vendor, &fake.url(path), Some("k"));
    (fake, p)
}

#[tokio::test]
async fn anthropic_parallel_calls_with_split_arguments() {
    let (fake, p) = two_rounds(
        Vendor::Anthropic,
        "/v1",
        &fixture("anthropic/tools-parallel.sse"),
    )
    .await;
    let events = run_ok(&p, ask("Weather in SF and Paris?")).await;
    let got = calls(&events);
    assert_eq!(
        got,
        vec![
            call(
                "toolu_01T1x1fJ34qAmk2tNTrN7Up6",
                "get_weather",
                json!({"location": "San Francisco, CA"})
            ),
            call(
                "toolu_01PqYq3vQ5cRk8sPt2fWb9Lh",
                "get_weather",
                json!({"location": "Paris"})
            ),
        ]
    );
    assert_eq!(state(&events), None, "no thinking, no state");
    assert_eq!(
        events.last(),
        Some(&ProviderEvent::Finish(FinishReason::ToolUse))
    );
    let body = fake.requests()[0].json();
    assert_eq!(
        body["tools"],
        json!([{"name": "get_weather", "description": "Current weather for a city",
            "input_schema": {"type": "object", "properties": {"city": {"type": "string"}}, "required": ["city"]}}])
    );

    // Second request: the text and both tool_use blocks, then both results first in the user message.
    let mut req = second(
        got.clone(),
        None,
        vec![
            result(&got[0], "15 C", false),
            result(&got[1], "boom", true),
        ],
    );
    req.messages[1].text = "Okay, let's check the weather for both cities:".into();
    req.messages[2].text = "Also tomorrow?".into();
    let events = run_ok(&p, req).await;
    assert_eq!(
        events.last(),
        Some(&ProviderEvent::Finish(FinishReason::EndTurn))
    );
    let body = fake.requests()[1].json();
    assert_eq!(
        body["messages"][1],
        json!({"role": "assistant", "content": [
            {"type": "text", "text": "Okay, let's check the weather for both cities:"},
            {"type": "tool_use", "id": "toolu_01T1x1fJ34qAmk2tNTrN7Up6", "name": "get_weather", "input": {"location": "San Francisco, CA"}},
            {"type": "tool_use", "id": "toolu_01PqYq3vQ5cRk8sPt2fWb9Lh", "name": "get_weather", "input": {"location": "Paris"}}
        ]})
    );
    assert_eq!(
        body["messages"][2],
        json!({"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "toolu_01T1x1fJ34qAmk2tNTrN7Up6", "content": "15 C"},
            {"type": "tool_result", "tool_use_id": "toolu_01PqYq3vQ5cRk8sPt2fWb9Lh", "content": "boom", "is_error": true},
            {"type": "text", "text": "Also tomorrow?"}
        ]})
    );
}

#[tokio::test]
async fn anthropic_signed_thinking_goes_back_unchanged_and_in_place() {
    let (fake, p) = two_rounds(
        Vendor::Anthropic,
        "/v1",
        &fixture("anthropic/tools-thinking.sse"),
    )
    .await;
    let events = run_ok(&p, ask("The login test fails after an hour.")).await;
    let got = calls(&events);
    assert_eq!(got.len(), 2);
    let st = state(&events).expect("signed blocks kept");
    assert_eq!(st.wire, "anthropic");
    assert!(
        !format!("{st:?}").contains("token expiry"),
        "Debug hides the data"
    );
    // State comes after the calls and right before the finish.
    let n = events.len();
    assert!(matches!(events[n - 2], ProviderEvent::State(_)));
    assert_eq!(events[n - 1], ProviderEvent::Finish(FinishReason::ToolUse));

    let results = got.iter().map(|c| result(c, "file text", false)).collect();
    run_ok(&p, second(got, Some(st), results)).await;
    let body = fake.requests()[1].json();
    assert_eq!(
        body["messages"][1]["content"],
        json!([
            {"type": "redacted_thinking", "data": "EmwKAhgBEgy3va3pzix/LafPsn4aDFIT2Xlxh0L5L8rLVyIwxtE3rAFBa8cr3qpPkNRj2YfWXGmKDxH4mPnZ5sQ7vB5URj"},
            {"type": "thinking", "thinking": "The login test fails after an hour: probably the token expiry.", "signature": "EqMBCkYICxIM..."},
            {"type": "tool_use", "id": "toolu_01A09q90qw90lq917835lq9", "name": "read_file", "input": {"path": "auth.py"}},
            {"type": "thinking", "thinking": "", "signature": "Es8CCkYICxIM..."},
            {"type": "tool_use", "id": "toolu_01D7FLrfh4GYq7yT1ULFeyMV", "name": "read_file", "input": {"path": "test_login.py"}}
        ])
    );
}

#[tokio::test]
async fn state_of_another_wire_is_dropped() {
    let st = WireState {
        wire: "anthropic".into(),
        data: json!({"content": [{"type": "thinking", "thinking": "secret", "signature": "s"}]}),
    };
    let c = call("toolu_1", "get_weather", json!({"city": "Paris"}));
    let results = vec![result(&c, "15 C", false)];
    let (fake, p) = two_rounds(Vendor::Openai, "/v1", &fixture("openai/stream.sse")).await;
    run_ok(&p, second(vec![c], Some(st), results)).await;
    assert!(!fake.requests()[0].body.contains("secret"));
}

#[tokio::test]
async fn anthropic_invalid_arguments_keep_the_raw_text() {
    let (fake, p) = two_rounds(
        Vendor::Anthropic,
        "/v1",
        &fixture("anthropic/tools-invalid.sse"),
    )
    .await;
    let events = run_ok(&p, ask("Weather?")).await;
    let got = calls(&events);
    assert_eq!(got[0].input, Err("{\"location\": \"San Francisco".into()));
    assert_eq!(
        events.last(),
        Some(&ProviderEvent::Finish(FinishReason::ToolUse))
    );
    // The call is still answered; its arguments go back as an empty object.
    let results = vec![result(&got[0], "invalid_tool_arguments", true)];
    run_ok(&p, second(got, None, results)).await;
    assert_eq!(
        fake.requests()[1].json()["messages"][1]["content"][0]["input"],
        json!({})
    );
}

#[tokio::test]
async fn anthropic_error_in_the_middle_of_a_call_emits_no_call() {
    let full = fixture("anthropic/tools-parallel.sse");
    let cut = &full[..full.find("o,").unwrap()];
    let cut = &cut[..cut.rfind("event:").unwrap()];
    let sse = format!(
        "{cut}event: error\ndata: {{\"type\": \"error\", \"error\": {{\"type\": \"overloaded_error\", \"message\": \"Overloaded\"}}}}\n\n"
    );
    let fake = serve(vec![Reply::sse(&sse)]).await;
    let p = provider(Vendor::Anthropic, &fake.url("/v1"), Some("k"));
    let events = run(&p, ask("Weather?")).await;
    let last = events.last().unwrap().as_ref().unwrap_err();
    assert_eq!(last.kind, ProviderErrorKind::Overloaded);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Ok(ProviderEvent::ToolCall(_))))
    );
}

#[tokio::test]
async fn dropping_the_stream_during_a_call_closes_the_connection() {
    let start = "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"get_weather\",\"input\":{}}}\n\n";
    let piece = "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\" \"}}\n\n";
    let fake = serve(vec![Reply {
        forever: Some(piece.repeat(100).into_bytes()),
        ..Reply::sse(&format!(
            "event: message_start\ndata: {{\"type\":\"message_start\",\"message\":{{\"usage\":{{\"input_tokens\":1}}}}}}\n\n{start}"
        ))
    }])
    .await;
    let p = provider(Vendor::Anthropic, &fake.url("/v1"), Some("k"));
    let mut s = p.stream(ask("Weather?"));
    assert!(matches!(s.next().await, Some(Ok(ProviderEvent::Usage(_)))));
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
async fn openai_parallel_calls_joined_by_index_and_sent_back() {
    let (fake, p) = two_rounds(Vendor::Openai, "/v1", &fixture("openai/tools-parallel.sse")).await;
    let events = run_ok(&p, ask("Boston and Tokyo?")).await;
    let got = calls(&events);
    assert_eq!(
        got,
        vec![
            call(
                "call_abc123",
                "get_current_weather",
                json!({"location": "Boston, MA"})
            ),
            call(
                "call_def456",
                "get_current_weather",
                json!({"location": "Tokyo"})
            ),
        ]
    );
    assert!(matches!(events[2], ProviderEvent::Usage(_)));
    assert_eq!(events[3], ProviderEvent::Finish(FinishReason::ToolUse));
    assert_eq!(state(&events), None);
    assert_eq!(
        fake.requests()[0].json()["tools"],
        json!([{"type": "function", "function": {"name": "get_weather", "description": "Current weather for a city",
            "parameters": {"type": "object", "properties": {"city": {"type": "string"}}, "required": ["city"]}}}])
    );

    let results = vec![
        result(&got[0], "12 C", false),
        result(&got[1], "boom", true),
    ];
    run_ok(&p, second(got, None, results)).await;
    let msgs = fake.requests()[1].json()["messages"].clone();
    assert_eq!(
        msgs[1],
        json!({"role": "assistant", "content": null, "tool_calls": [
            {"id": "call_abc123", "type": "function", "function": {"name": "get_current_weather", "arguments": "{\"location\":\"Boston, MA\"}"}},
            {"id": "call_def456", "type": "function", "function": {"name": "get_current_weather", "arguments": "{\"location\":\"Tokyo\"}"}}
        ]})
    );
    assert_eq!(
        msgs[2],
        json!({"role": "tool", "tool_call_id": "call_abc123", "content": "12 C"})
    );
    assert_eq!(
        msgs[3],
        json!({"role": "tool", "tool_call_id": "call_def456", "content": "boom"})
    );
    assert_eq!(
        msgs.as_array().unwrap().len(),
        4,
        "no empty user message after the results"
    );
}

#[tokio::test]
async fn openai_invalid_arguments_and_error_mid_call() {
    let fake = serve(vec![Reply::sse(&fixture("openai/tools-invalid.sse"))]).await;
    let p = provider(Vendor::Openai, &fake.url("/v1"), Some("k"));
    let events = run_ok(&p, ask("Weather?")).await;
    assert_eq!(
        calls(&events)[0].input,
        Err("{\"location\": Boston}".into())
    );
    assert_eq!(
        events.last(),
        Some(&ProviderEvent::Finish(FinishReason::ToolUse))
    );

    // OpenRouter's mid-stream error after a call started: the turn fails, no call comes out.
    let full = fixture("openai/tools-parallel.sse");
    let head: String = full.split("\n\n").take(2).collect::<Vec<_>>().join("\n\n");
    let error = fixture("openrouter/error.sse");
    let error = error.split("\n\n").nth(1).unwrap();
    let fake = serve(vec![Reply::sse(&format!("{head}\n\n{error}\n\n"))]).await;
    let p = provider(Vendor::Openrouter, &fake.url("/api/v1"), Some("k"));
    let events = run(&p, ask("Weather?")).await;
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].as_ref().unwrap_err().kind,
        ProviderErrorKind::Server
    );
}

#[tokio::test]
async fn ollama_parallel_calls_live_capture() {
    let fake = serve(vec![Reply::sse(&fixture("ollama/tools-parallel.sse"))]).await;
    let p = provider(Vendor::Ollama, &fake.url("/v1"), None);
    let events = run_ok(&p, ask("Paris and Tokyo?")).await;
    assert_eq!(
        calls(&events),
        vec![
            call("call_0cfiigm9", "get_weather", json!({"city": "Paris"})),
            call("call_7n5h9ra2", "get_weather", json!({"city": "Tokyo"})),
        ]
    );
    assert_eq!(
        events.last(),
        Some(&ProviderEvent::Finish(FinishReason::ToolUse))
    );
}

#[tokio::test]
async fn openrouter_reasoning_details_are_joined_and_sent_back() {
    let (fake, p) = two_rounds(
        Vendor::Openrouter,
        "/api/v1",
        &fixture("openrouter/tools-reasoning.sse"),
    )
    .await;
    let events = run_ok(&p, ask("Paris?")).await;
    let st = state(&events).expect("reasoning_details kept");
    assert_eq!(st.wire, "openai");
    let details = json!([{"type": "reasoning.text", "text": "Let me check the weather.",
        "signature": "sha256:abc123def456", "id": "reasoning-text-1", "format": "anthropic-claude-v1", "index": 0}]);
    assert_eq!(st.data, json!({ "reasoning_details": details }));
    let got = calls(&events);
    let results = vec![result(&got[0], "15 C", false)];
    run_ok(&p, second(got, Some(st), results)).await;
    assert_eq!(
        fake.requests()[1].json()["messages"][1]["reasoning_details"],
        details
    );
}

#[tokio::test]
async fn gemini_parallel_calls_signature_on_the_first_part() {
    let (fake, p) = two_rounds(
        Vendor::Gemini,
        "/v1beta",
        &fixture("gemini/tools-parallel.sse"),
    )
    .await;
    let events = run_ok(&p, ask("Party mode")).await;
    let got = calls(&events);
    assert_eq!(
        got.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["power_disco_ball", "start_music", "dim_lights"]
    );
    // No id from Gemini: `call_<ULID>`, all different.
    assert!(
        got.iter()
            .all(|c| c.id.starts_with("call_") && c.id.len() == 31)
    );
    assert_ne!(got[0].id, got[1].id);
    assert_eq!(got[1].input, Ok(json!({"energetic": true, "loud": true})));
    assert_eq!(
        got[0].state,
        Some(WireState {
            wire: "gemini".into(),
            data: json!({"thoughtSignature": "CiQBVKhc7pXv9JsFgYmhSc..."})
        })
    );
    assert_eq!(got[1].state, None);
    assert_eq!(
        events.last(),
        Some(&ProviderEvent::Finish(FinishReason::ToolUse)),
        "STOP after calls"
    );
    assert_eq!(
        fake.requests()[0].json()["tools"],
        json!([{"functionDeclarations": [{"name": "get_weather", "description": "Current weather for a city",
            "parametersJsonSchema": {"type": "object", "properties": {"city": {"type": "string"}}, "required": ["city"]}}]}])
    );

    let results = vec![
        result(&got[0], "on", false),
        result(&got[1], "playing", false),
        result(&got[2], "no dimmer", true),
    ];
    run_ok(&p, second(got, None, results)).await;
    let contents = fake.requests()[1].json()["contents"].clone();
    assert_eq!(
        contents[1],
        json!({"role": "model", "parts": [
            {"functionCall": {"name": "power_disco_ball", "args": {"power": true}}, "thoughtSignature": "CiQBVKhc7pXv9JsFgYmhSc..."},
            {"functionCall": {"name": "start_music", "args": {"energetic": true, "loud": true}}},
            {"functionCall": {"name": "dim_lights", "args": {"brightness": 0.5}}}
        ]})
    );
    assert_eq!(
        contents[2],
        json!({"role": "user", "parts": [
            {"functionResponse": {"name": "power_disco_ball", "response": {"output": "on"}}},
            {"functionResponse": {"name": "start_music", "response": {"output": "playing"}}},
            {"functionResponse": {"name": "dim_lights", "response": {"error": "no dimmer"}}}
        ]})
    );
}

#[tokio::test]
async fn gemini_vendor_id_and_text_signature_round_trip() {
    // Shapes per the generate-content reference (FunctionCall.id, Part.thoughtSignature)
    // and thought-signatures FAQ 3 (signature on an empty text part when streaming).
    let sse = concat!(
        r#"data: {"candidates":[{"content":{"parts":[{"functionCall":{"id":"fc_7Qx","name":"get_weather","args":{"city":"Paris"}},"thoughtSignature":"sigA"}],"role":"model"},"finishReason":"STOP","index":0}]}"#,
        "\n\n"
    );
    let (fake, p) = two_rounds(Vendor::Gemini, "/v1beta", sse).await;
    let events = run_ok(&p, ask("Paris?")).await;
    let got = calls(&events);
    assert_eq!(got[0].id, "fc_7Qx");
    let results = vec![result(&got[0], "15 C", false)];
    run_ok(&p, second(got, None, results)).await;
    let contents = fake.requests()[1].json()["contents"].clone();
    assert_eq!(
        contents[1]["parts"][0]["functionCall"]["id"],
        json!("fc_7Qx")
    );
    assert_eq!(
        contents[2]["parts"][0]["functionResponse"]["id"],
        json!("fc_7Qx")
    );

    let sse = concat!(
        r#"data: {"candidates":[{"content":{"parts":[{"text":"Sunny."}],"role":"model"},"index":0}]}"#,
        "\n\n",
        r#"data: {"candidates":[{"content":{"parts":[{"text":"","thoughtSignature":"sigB"}],"role":"model"},"finishReason":"STOP","index":0}]}"#,
        "\n\n"
    );
    let (fake, p) = two_rounds(Vendor::Gemini, "/v1beta", sse).await;
    let events = run_ok(&p, ask("Paris?")).await;
    let st = state(&events).expect("text signature kept");
    assert_eq!(
        events.last(),
        Some(&ProviderEvent::Finish(FinishReason::EndTurn))
    );
    let mut req = ask("Paris?");
    req.messages.push(ChatMessage {
        state: Some(st),
        ..ChatMessage::text(Role::Assistant, "Sunny.")
    });
    req.messages.push(ChatMessage::text(Role::User, "Thanks"));
    run_ok(&p, req).await;
    assert_eq!(
        fake.requests()[1].json()["contents"][1],
        json!({"role": "model", "parts": [{"text": "Sunny.", "thoughtSignature": "sigB"}]})
    );
}

/// Against a real Ollama with `llama3.2:3b`: `cargo test -p oly-providers -- --ignored`.
#[tokio::test]
#[ignore = "needs a running Ollama on 127.0.0.1:11434 with llama3.2:3b"]
async fn real_ollama_tool_round_trip() {
    let p = HttpProvider::new(oly_providers::ProviderConfig {
        vendor: Vendor::Ollama,
        base_url: oly_providers::BaseUrl::parse("http://127.0.0.1:11434/v1").unwrap(),
        api_key: None,
        reasoning: None,
        limits: oly_providers::Limits::default(),
        address_class: None,
    })
    .unwrap();
    let mut req = ask("What is the weather in Paris? Use the get_weather tool.");
    req.model = "llama3.2:3b".into();
    let events = run_ok(&p, req.clone()).await;
    let got = calls(&events);
    assert!(!got.is_empty(), "the model called no tool: {events:?}");
    assert!(
        got.iter()
            .all(|c| c.name == "get_weather" && c.input.is_ok())
    );
    assert_eq!(
        events.last(),
        Some(&ProviderEvent::Finish(FinishReason::ToolUse))
    );
    let results = got
        .iter()
        .map(|c| result(c, "15 C and sunny", false))
        .collect();
    let mut next = second(got, None, results);
    next.model = req.model;
    let events = run_ok(&p, next).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ProviderEvent::TextDelta(_)))
    );
    assert_eq!(
        events.last(),
        Some(&ProviderEvent::Finish(FinishReason::EndTurn))
    );
}
