//! OpenAI Chat Completions wire format (`/chat/completions`, SSE), used by OpenAI,
//! OpenRouter, Ollama, LM Studio and any compatible endpoint (ADR-09, D10).
//! Fields checked on 2026-12-16 against developers.openai.com (chat completions
//! create + streaming events), openrouter.ai/docs (streaming, reasoning tokens),
//! the Ollama OpenAI compatibility source and lmstudio.ai/docs. Tools checked on
//! 2026-12-17 against developers.openai.com (chat completions create, streaming
//! events `delta.tool_calls`), openrouter.ai/docs (tool calling, reasoning tokens
//! `reasoning_details`) and a live Ollama 0.20.2 capture.

use oly_domain::TokenUsage;
use serde_json::{Value, json};

use crate::provider::{Args, Decoder, call_id, count, own_state, sent_input, stream_error};
use crate::sse::SseEvent;
use crate::{
    FinishReason, ProviderError, ProviderEvent, RemoteModel, Role, ToolCall, TurnRequest, WireState,
};

const WIRE: &str = "openai";

/// `max_tokens_field`: OpenAI and OpenRouter deprecated `max_tokens` (rejected by
/// o-series models) for `max_completion_tokens`; LM Studio only documents `max_tokens`.
pub(crate) fn body(req: &TurnRequest, max_tokens_field: &str, max_tokens: u32) -> Value {
    let mut messages = Vec::with_capacity(req.messages.len() + 1);
    if let Some(s) = &req.system {
        messages.push(json!({"role": "system", "content": s}));
    }
    for m in &req.messages {
        match m.role {
            Role::User => {
                // One `role: "tool"` message per result, right after the calls.
                for r in &m.tool_results {
                    messages.push(
                        json!({"role": "tool", "tool_call_id": r.call_id, "content": r.output}),
                    );
                }
                if m.tool_results.is_empty() || !m.text.is_empty() {
                    messages.push(json!({"role": "user", "content": m.text}));
                }
            }
            Role::Assistant => {
                let mut msg = json!({"role": "assistant", "content": m.text});
                if !m.tool_calls.is_empty() {
                    msg["tool_calls"] = m
                        .tool_calls
                        .iter()
                        .map(|c| {
                            json!({"id": c.id, "type": "function",
                                "function": {"name": c.name, "arguments": sent_input(c).to_string()}})
                        })
                        .collect();
                    if m.text.is_empty() {
                        msg["content"] = Value::Null;
                    }
                }
                if let Some(d) = own_state(WIRE, &m.state).and_then(|d| d.get("reasoning_details"))
                {
                    msg["reasoning_details"] = d.clone();
                }
                messages.push(msg);
            }
        }
    }
    let mut b = json!({
        "model": req.model,
        "messages": messages,
        "stream": true,
        // OpenRouter always sends usage and ignores this; the others need it.
        "stream_options": {"include_usage": true},
        max_tokens_field: max_tokens,
    });
    if !req.tools.is_empty() {
        b["tools"] = req
            .tools
            .iter()
            .map(|t| {
                json!({"type": "function", "function":
                    {"name": t.name, "description": t.description, "parameters": t.input_schema}})
            })
            .collect();
    }
    b
}

/// A tool call being streamed: `delta.tool_calls[i]` pieces joined by `index`.
struct Pending {
    /// `None` when the server sent no `index` (then pieces join by `id`).
    index: Option<u64>,
    id: String,
    name: String,
    args: Args,
}

#[derive(Default)]
pub(crate) struct ChatDecoder {
    finish: Option<FinishReason>,
    calls: Vec<Pending>,
    called: bool,
    /// OpenRouter `reasoning_details`, sent back with the assistant message
    /// (required for signed reasoning during tool use).
    details: Vec<Value>,
}

impl ChatDecoder {
    /// `truncated`: the answer stopped at the token limit, so every call of it
    /// may be incomplete and comes out as `Err`.
    fn flush_calls(&mut self, truncated: bool, out: &mut Vec<ProviderEvent>) {
        for c in self.calls.drain(..) {
            self.called = true;
            out.push(ProviderEvent::ToolCall(ToolCall {
                id: if c.id.is_empty() { call_id() } else { c.id },
                name: c.name,
                input: c.args.finish(truncated),
                state: None,
            }));
        }
    }

    /// Calls still pending, the reasoning state, then the finish.
    fn close(&mut self, finish: FinishReason, out: &mut Vec<ProviderEvent>) {
        self.flush_calls(finish == FinishReason::MaxTokens, out);
        if !self.details.is_empty() {
            out.push(ProviderEvent::State(WireState {
                wire: WIRE.into(),
                data: json!({"reasoning_details": std::mem::take(&mut self.details)}),
            }));
        }
        out.push(ProviderEvent::Finish(match finish {
            FinishReason::EndTurn if self.called => FinishReason::ToolUse,
            f => f,
        }));
    }

    /// Streamed entries with the same `index` are pieces of one entry
    /// ("built by concatenating all chunks in order").
    fn add_details(&mut self, list: &[Value]) {
        for d in list {
            match self.details.last_mut() {
                Some(last)
                    if last.get("index").is_some()
                        && last["index"] == d["index"]
                        && last["type"] == d["type"] =>
                {
                    for (k, v) in d.as_object().into_iter().flatten() {
                        match (&mut last[k], v) {
                            (Value::String(a), Value::String(b))
                                if matches!(k.as_str(), "text" | "summary" | "data") =>
                            {
                                a.push_str(b)
                            }
                            (_, Value::Null) => {}
                            (a, b) => *a = b.clone(),
                        }
                    }
                }
                _ => self.details.push(d.clone()),
            }
        }
    }
}

impl Decoder for ChatDecoder {
    fn event(
        &mut self,
        ev: &SseEvent,
        out: &mut Vec<ProviderEvent>,
    ) -> Result<bool, ProviderError> {
        if ev.data == "[DONE]" {
            let f = self.finish.take().unwrap_or(FinishReason::EndTurn);
            self.close(f, out);
            return Ok(true);
        }
        let v: Value = crate::provider::parse_json(&ev.data)?;
        // OpenRouter: top-level `error` with `finish_reason: "error"`; Ollama: `error` then `[DONE]`.
        if v.get("error").is_some_and(|e| !e.is_null()) {
            return Err(stream_error(&v));
        }
        if let Some(choice) = v.pointer("/choices/0") {
            let delta = &choice["delta"];
            // OpenRouter, Ollama and LM Studio ≥ 0.3.23 say `reasoning`; older LM Studio `reasoning_content`.
            for k in ["reasoning", "reasoning_content"] {
                if let Some(t) = delta[k].as_str().filter(|t| !t.is_empty()) {
                    out.push(ProviderEvent::ReasoningDelta(t.to_owned()));
                    break;
                }
            }
            if let Some(t) = delta["content"].as_str().filter(|t| !t.is_empty()) {
                out.push(ProviderEvent::TextDelta(t.to_owned()));
            }
            if let Some(list) = delta["reasoning_details"].as_array() {
                self.add_details(list);
            }
            for tc in delta["tool_calls"].as_array().into_iter().flatten() {
                let index = tc["index"].as_u64();
                let slot = match (index, tc["id"].as_str()) {
                    (Some(_), _) => self.calls.iter().position(|c| c.index == index),
                    // No index: a new id is a new call, no id continues the last one.
                    (None, Some(id)) => self.calls.iter().position(|c| c.id == id),
                    (None, None) => self.calls.len().checked_sub(1),
                };
                let c = match slot {
                    Some(i) => &mut self.calls[i],
                    None => {
                        self.calls.push(Pending {
                            index,
                            id: String::new(),
                            name: String::new(),
                            args: Args::default(),
                        });
                        self.calls.last_mut().expect("just pushed")
                    }
                };
                let f = &tc["function"];
                // Some servers repeat `id` and `name` in every piece: keep the first.
                if let (true, Some(id)) = (c.id.is_empty(), tc["id"].as_str()) {
                    c.id = id.to_owned();
                }
                if let (true, Some(n)) = (c.name.is_empty(), f["name"].as_str()) {
                    c.name = n.to_owned();
                }
                c.args.push(f["arguments"].as_str().unwrap_or_default());
            }
            if let Some(r) = choice["finish_reason"].as_str() {
                self.flush_calls(r == "length", out);
                self.finish = Some(match r {
                    "stop" => FinishReason::EndTurn,
                    "tool_calls" => FinishReason::ToolUse,
                    "length" => FinishReason::MaxTokens,
                    "content_filter" => FinishReason::ContentFilter,
                    other => FinishReason::Other(other.to_owned()),
                });
            }
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            out.push(ProviderEvent::Usage(usage(u)));
        }
        Ok(false)
    }

    fn eof(&mut self, out: &mut Vec<ProviderEvent>) -> Result<(), ProviderError> {
        // The answer is complete once a finish reason came, even if the body ends
        // before `[DONE]` (only the usage chunk may be missing).
        let f = self.finish.take().ok_or_else(crate::provider::cut_short)?;
        self.close(f, out);
        Ok(())
    }
}

/// `prompt_tokens` includes the cached and cache-written parts; `completion_tokens`
/// includes reasoning (plan §4 table).
fn usage(u: &Value) -> TokenUsage {
    let n = |p: &str| u.pointer(p).and_then(Value::as_u64).unwrap_or(0);
    let cached = n("/prompt_tokens_details/cached_tokens");
    let written = n("/prompt_tokens_details/cache_write_tokens");
    TokenUsage {
        input: count(
            n("/prompt_tokens")
                .saturating_sub(cached)
                .saturating_sub(written),
        ),
        output: count(n("/completion_tokens")),
        cache_read: count(cached),
        cache_write: count(written),
        reasoning: count(n("/completion_tokens_details/reasoning_tokens")),
    }
}

/// `GET /models`: `{data: [{id, name?, context_length?}]}`; OpenRouter adds
/// `name` and `context_length`; Ollama answers `"data": null` with no model.
pub(crate) fn models(v: &Value) -> Vec<RemoteModel> {
    v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            Some(RemoteModel {
                id: m["id"].as_str()?.to_owned(),
                label: m["name"].as_str().map(str::to_owned),
                context_window: m["context_length"].as_u64().map(count),
            })
        })
        .collect()
}
