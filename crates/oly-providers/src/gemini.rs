//! Gemini `models/{model}:streamGenerateContent?alt=sse`. Each SSE `data:` is one
//! `GenerateContentResponse`; there is no end marker, the body just ends. Fields
//! checked on 2026-12-16 against aistudio.google.com/api-reference (generate-content,
//! models.list). The key goes only in the `x-goog-api-key` header (S-09). Tools
//! checked on 2026-12-17 against aistudio.google.com/docs/function-calling.md and
//! thought-signatures.md (`?generate-content=true`) and the generate-content
//! reference (FunctionDeclaration, FunctionCall, FunctionResponse, Part).

use std::collections::HashSet;

use oly_domain::TokenUsage;
use serde_json::{Value, json};

use crate::provider::{
    Decoder, call_id, count, cut_short, own_state, parse_json, sent_input, stream_error,
    whole_input,
};
use crate::sse::SseEvent;
use crate::{
    ChatMessage, FinishReason, ProviderError, ProviderEvent, RemoteModel, Role, ToolCall,
    TurnRequest, WireState,
};

const WIRE: &str = "gemini";

pub(crate) fn body(req: &TurnRequest, max_tokens: u32) -> Value {
    // Ids Gemini itself gave: only those go back in `functionCall`/`functionResponse`.
    let vendor_ids: HashSet<&str> = req
        .messages
        .iter()
        .flat_map(|m| &m.tool_calls)
        .filter(|c| own_state(WIRE, &c.state).is_some_and(|d| d["id"] == c.id.as_str()))
        .map(|c| c.id.as_str())
        .collect();
    let contents: Vec<Value> = req
        .messages
        .iter()
        .map(|m| content(m, &vendor_ids))
        .collect();
    let mut b = json!({"contents": contents, "generationConfig": {"maxOutputTokens": max_tokens}});
    if let Some(s) = &req.system {
        b["systemInstruction"] = json!({"parts": [{"text": s}]});
    }
    if !req.tools.is_empty() {
        // `parametersJsonSchema` takes plain JSON Schema: no conversion to the OpenAPI subset.
        let decls: Vec<Value> = req
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "parametersJsonSchema": t.input_schema}))
            .collect();
        b["tools"] = json!([{ "functionDeclarations": decls }]);
    }
    b
}

fn content(m: &ChatMessage, vendor_ids: &HashSet<&str>) -> Value {
    let mut parts: Vec<Value> = m
        .tool_results
        .iter()
        .map(|r| {
            let key = if r.is_error { "error" } else { "output" };
            let mut f = json!({"name": r.name, "response": {key: r.output}});
            if vendor_ids.contains(r.call_id.as_str()) {
                f["id"] = json!(r.call_id);
            }
            json!({ "functionResponse": f })
        })
        .collect();
    let sig = own_state(WIRE, &m.state)
        .map(|d| &d["thoughtSignature"])
        .filter(|s| s.is_string());
    if (parts.is_empty() && m.tool_calls.is_empty()) || !m.text.is_empty() || sig.is_some() {
        let mut p = json!({"text": m.text});
        if let Some(s) = sig {
            p["thoughtSignature"] = s.clone();
        }
        parts.push(p);
    }
    for c in &m.tool_calls {
        let state = own_state(WIRE, &c.state);
        let mut f = json!({"name": c.name, "args": sent_input(c)});
        if vendor_ids.contains(c.id.as_str()) {
            f["id"] = json!(c.id);
        }
        let mut p = json!({ "functionCall": f });
        // Back in the exact part it came in; a missing one is a 400 on Gemini 3+.
        if let Some(s) = state
            .map(|d| &d["thoughtSignature"])
            .filter(|s| s.is_string())
        {
            p["thoughtSignature"] = s.clone();
        }
        parts.push(p);
    }
    let role = match m.role {
        Role::User => "user",
        Role::Assistant => "model",
    };
    json!({"role": role, "parts": parts})
}

#[derive(Default)]
pub(crate) struct GenerateDecoder {
    finish: Option<FinishReason>,
    /// Calls wait for the finish reason: at `MAX_TOKENS` they all become `Err`.
    calls: Vec<(Value, Value)>,
    /// Signature on a non-call part (the last part of an answer without calls,
    /// possibly an empty text part when streaming).
    signature: Option<Value>,
}

impl Decoder for GenerateDecoder {
    fn event(
        &mut self,
        ev: &SseEvent,
        out: &mut Vec<ProviderEvent>,
    ) -> Result<bool, ProviderError> {
        let v = parse_json(&ev.data)?;
        if v.get("error").is_some() {
            return Err(stream_error(&v));
        }
        if v.pointer("/promptFeedback/blockReason")
            .is_some_and(|r| r.is_string())
        {
            self.finish = Some(FinishReason::ContentFilter);
        }
        if let Some(c) = v.pointer("/candidates/0") {
            for p in c
                .pointer("/content/parts")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(f) = p.get("functionCall") {
                    self.calls.push((f.clone(), p["thoughtSignature"].clone()));
                    continue;
                }
                if p["thoughtSignature"].is_string() {
                    self.signature = Some(p["thoughtSignature"].clone());
                }
                if let Some(t) = p["text"].as_str().filter(|t| !t.is_empty()) {
                    out.push(if p["thought"].as_bool() == Some(true) {
                        ProviderEvent::ReasoningDelta(t.to_owned())
                    } else {
                        ProviderEvent::TextDelta(t.to_owned())
                    });
                }
            }
            if let Some(r) = c["finishReason"].as_str() {
                self.finish = Some(match r {
                    "STOP" => FinishReason::EndTurn,
                    "MAX_TOKENS" => FinishReason::MaxTokens,
                    "SAFETY" | "RECITATION" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII"
                    | "IMAGE_SAFETY" => FinishReason::ContentFilter,
                    other => FinishReason::Other(other.to_owned()),
                });
            }
        }
        if let Some(u) = v.get("usageMetadata").filter(|u| u.is_object()) {
            out.push(ProviderEvent::Usage(usage(u)));
        }
        Ok(false)
    }

    fn eof(&mut self, out: &mut Vec<ProviderEvent>) -> Result<(), ProviderError> {
        let f = self.finish.take().ok_or_else(cut_short)?;
        let truncated = f == FinishReason::MaxTokens;
        let called = !self.calls.is_empty();
        for (c, sig) in self.calls.drain(..) {
            out.push(ProviderEvent::ToolCall(call(&c, &sig, truncated)));
        }
        if let Some(s) = self.signature.take() {
            out.push(ProviderEvent::State(WireState {
                wire: WIRE.into(),
                data: json!({ "thoughtSignature": s }),
            }));
        }
        // Gemini says `STOP` after function calls too.
        out.push(ProviderEvent::Finish(match f {
            FinishReason::EndTurn if called => FinishReason::ToolUse,
            f => f,
        }));
        Ok(())
    }
}

/// A `functionCall` part comes whole (no argument streaming unless asked for).
/// Without an id the call gets `call_<ULID>`; the vendor's id and the part's
/// `thoughtSignature` go in the call state, to be sent back as they came.
fn call(f: &Value, signature: &Value, truncated: bool) -> ToolCall {
    let vendor_id = f["id"].as_str().filter(|i| !i.is_empty());
    let mut state = serde_json::Map::new();
    if let Some(i) = vendor_id {
        state.insert("id".into(), json!(i));
    }
    if signature.is_string() {
        state.insert("thoughtSignature".into(), signature.clone());
    }
    ToolCall {
        id: vendor_id.map_or_else(call_id, str::to_owned),
        name: f["name"].as_str().unwrap_or_default().to_owned(),
        input: whole_input(&f["args"], truncated),
        state: (!state.is_empty()).then(|| WireState {
            wire: WIRE.into(),
            data: Value::Object(state),
        }),
    }
}

/// `promptTokenCount` includes the cached part; thoughts are billed as output (plan §4).
fn usage(u: &Value) -> TokenUsage {
    let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
    let cached = n("cachedContentTokenCount");
    let thoughts = n("thoughtsTokenCount");
    TokenUsage {
        input: count(n("promptTokenCount").saturating_sub(cached)),
        output: count(n("candidatesTokenCount").saturating_add(thoughts)),
        cache_read: count(cached),
        cache_write: 0,
        reasoning: count(thoughts),
    }
}

/// `GET /models?pageSize=1000`: `{models: [{name: "models/x", displayName, inputTokenLimit,
/// supportedGenerationMethods}], nextPageToken}`. Keeps only chat models.
pub(crate) fn models(v: &Value) -> (Vec<RemoteModel>, Option<String>) {
    let list = v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| {
            m["supportedGenerationMethods"].as_array().is_some_and(|a| {
                a.iter()
                    .any(|x| x == "generateContent" || x == "streamGenerateContent")
            })
        })
        .filter_map(|m| {
            let name = m["name"].as_str()?;
            Some(RemoteModel {
                id: name.strip_prefix("models/").unwrap_or(name).to_owned(),
                label: m["displayName"].as_str().map(str::to_owned),
                context_window: m["inputTokenLimit"].as_u64().map(count),
            })
        })
        .collect();
    let next = v["nextPageToken"]
        .as_str()
        .filter(|t| !t.is_empty())
        .map(str::to_owned);
    (list, next)
}
