//! OpenAI Chat Completions wire format (`/chat/completions`, SSE), used by OpenAI,
//! OpenRouter, Ollama, LM Studio and any compatible endpoint (ADR-09, D10).
//! Fields checked on 2026-12-16 against developers.openai.com (chat completions
//! create + streaming events), openrouter.ai/docs (streaming, reasoning tokens),
//! the Ollama OpenAI compatibility source and lmstudio.ai/docs.

use oly_domain::TokenUsage;
use serde_json::{Value, json};

use crate::provider::{Decoder, count, stream_error};
use crate::sse::SseEvent;
use crate::{FinishReason, ProviderError, ProviderEvent, RemoteModel, Role, TurnRequest};

/// `max_tokens_field`: OpenAI and OpenRouter deprecated `max_tokens` (rejected by
/// o-series models) for `max_completion_tokens`; LM Studio only documents `max_tokens`.
pub(crate) fn body(req: &TurnRequest, max_tokens_field: &str, max_tokens: u32) -> Value {
    let mut messages = Vec::with_capacity(req.messages.len() + 1);
    if let Some(s) = &req.system {
        messages.push(json!({"role": "system", "content": s}));
    }
    for m in &req.messages {
        let role = match m.role {
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        messages.push(json!({"role": role, "content": m.text}));
    }
    json!({
        "model": req.model,
        "messages": messages,
        "stream": true,
        // OpenRouter always sends usage and ignores this; the others need it.
        "stream_options": {"include_usage": true},
        max_tokens_field: max_tokens,
    })
}

#[derive(Default)]
pub(crate) struct ChatDecoder {
    finish: Option<FinishReason>,
}

impl Decoder for ChatDecoder {
    fn event(
        &mut self,
        ev: &SseEvent,
        out: &mut Vec<ProviderEvent>,
    ) -> Result<bool, ProviderError> {
        if ev.data == "[DONE]" {
            out.push(ProviderEvent::Finish(
                self.finish.take().unwrap_or(FinishReason::EndTurn),
            ));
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
            if let Some(r) = choice["finish_reason"].as_str() {
                self.finish = Some(match r {
                    "stop" => FinishReason::EndTurn,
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
        out.push(ProviderEvent::Finish(f));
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
