//! Anthropic Messages wire format (`/messages` with `stream: true`). Fields checked
//! on 2026-12-16 against platform.claude.com/docs (streaming, errors, models list).

use oly_domain::TokenUsage;
use serde_json::{Value, json};

use crate::provider::{Decoder, count, cut_short, parse_json, stream_error};
use crate::sse::SseEvent;
use crate::{FinishReason, ProviderError, ProviderEvent, RemoteModel, Role, TurnRequest};

/// Documented version on 2026-12-16; it rejects `temperature`/`top_p`/`top_k`, which we never send.
pub(crate) const VERSION: &str = "2026-10-21";

pub(crate) fn body(req: &TurnRequest, max_tokens: u32) -> Value {
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|m| {
            let role = match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            json!({"role": role, "content": m.text})
        })
        .collect();
    let mut b =
        json!({"model": req.model, "max_tokens": max_tokens, "stream": true, "messages": messages});
    if let Some(s) = &req.system {
        b["system"] = json!(s);
    }
    b
}

#[derive(Default)]
pub(crate) struct MessagesDecoder {
    usage: TokenUsage,
    finish: Option<FinishReason>,
}

impl MessagesDecoder {
    /// `message_start` has the first counts; each `message_delta` carries cumulative
    /// counts, where `input_tokens` and the cache fields may be absent or null.
    fn merge_usage(&mut self, u: &Value) {
        let n = |k: &str| u.get(k).and_then(Value::as_u64).map(count);
        if let Some(x) = n("input_tokens") {
            self.usage.input = x;
        }
        if let Some(x) = n("cache_read_input_tokens") {
            self.usage.cache_read = x;
        }
        if let Some(x) = n("cache_creation_input_tokens") {
            self.usage.cache_write = x;
        }
        if let Some(x) = n("output_tokens") {
            self.usage.output = x;
        }
        if let Some(x) = u
            .pointer("/output_tokens_details/thinking_tokens")
            .and_then(Value::as_u64)
        {
            // Informational only, never above the output it is part of (plan §4).
            self.usage.reasoning = count(x).min(self.usage.output);
        }
    }
}

impl Decoder for MessagesDecoder {
    fn event(
        &mut self,
        ev: &SseEvent,
        out: &mut Vec<ProviderEvent>,
    ) -> Result<bool, ProviderError> {
        let v = parse_json(&ev.data)?;
        match v["type"].as_str().unwrap_or(&ev.event) {
            "message_start" => {
                self.merge_usage(&v["message"]["usage"]);
                out.push(ProviderEvent::Usage(self.usage));
            }
            "content_block_delta" => {
                let d = &v["delta"];
                match d["type"].as_str() {
                    Some("text_delta") => push_text(out, ProviderEvent::TextDelta, &d["text"]),
                    // Empty with `display: "omitted"` (default on Claude 5+).
                    Some("thinking_delta") => {
                        push_text(out, ProviderEvent::ReasoningDelta, &d["thinking"])
                    }
                    _ => {} // signature_delta, citations_delta, input_json_delta
                }
            }
            "message_delta" => {
                if v["usage"].is_object() {
                    self.merge_usage(&v["usage"]);
                    out.push(ProviderEvent::Usage(self.usage));
                }
                if let Some(r) = v["delta"]["stop_reason"].as_str() {
                    self.finish = Some(match r {
                        "end_turn" | "stop_sequence" => FinishReason::EndTurn,
                        "max_tokens" => FinishReason::MaxTokens,
                        "refusal" => FinishReason::ContentFilter,
                        other => FinishReason::Other(other.to_owned()),
                    });
                }
            }
            "message_stop" => {
                out.push(ProviderEvent::Finish(
                    self.finish.take().unwrap_or(FinishReason::EndTurn),
                ));
                return Ok(true);
            }
            "error" => return Err(stream_error(&v)),
            _ => {} // ping, content_block_start/stop, unknown future events
        }
        Ok(false)
    }

    fn eof(&mut self, _out: &mut Vec<ProviderEvent>) -> Result<(), ProviderError> {
        Err(cut_short())
    }
}

fn push_text(out: &mut Vec<ProviderEvent>, f: fn(String) -> ProviderEvent, v: &Value) {
    if let Some(t) = v.as_str().filter(|t| !t.is_empty()) {
        out.push(f(t.to_owned()));
    }
}

/// `GET /models?limit=1000`: `{data: [{id, display_name, max_input_tokens?}], has_more, last_id}`.
pub(crate) fn models(v: &Value) -> (Vec<RemoteModel>, Option<String>) {
    let list = v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            Some(RemoteModel {
                id: m["id"].as_str()?.to_owned(),
                label: m["display_name"].as_str().map(str::to_owned),
                context_window: m["max_input_tokens"].as_u64().map(count),
            })
        })
        .collect();
    let next = v["has_more"]
        .as_bool()
        .unwrap_or(false)
        .then(|| v["last_id"].as_str().map(str::to_owned))
        .flatten();
    (list, next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasoning_never_exceeds_output() {
        let mut d = MessagesDecoder::default();
        d.merge_usage(&serde_json::json!({
            "output_tokens": 40,
            "output_tokens_details": { "thinking_tokens": 90 }
        }));
        assert_eq!((d.usage.output, d.usage.reasoning), (40, 40));
    }
}
