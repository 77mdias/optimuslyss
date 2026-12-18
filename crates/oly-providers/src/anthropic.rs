//! Anthropic Messages wire format (`/messages` with `stream: true`). Fields checked
//! on 2026-12-16 against platform.claude.com/docs (streaming, errors, models list);
//! tools on 2026-12-17 (streaming "tool use" sample, tool-use/handle-tool-calls,
//! build-with-claude/thinking "Thinking with tool use" and "Redacted thinking blocks").

use oly_domain::TokenUsage;
use serde_json::{Value, json};

use crate::provider::{
    Args, Decoder, call_id, count, cut_short, own_state, parse_json, sent_input, stream_error,
};
use crate::sse::SseEvent;
use crate::{
    ChatMessage, FinishReason, ProviderError, ProviderEvent, RemoteModel, Role, ToolCall,
    TurnRequest, WireState,
};

/// Documented version on 2026-12-16; it rejects `temperature`/`top_p`/`top_k`, which we never send.
pub(crate) const VERSION: &str = "2026-10-21";

const WIRE: &str = "anthropic";

pub(crate) fn body(req: &TurnRequest, max_tokens: u32) -> Value {
    let messages: Vec<Value> = req.messages.iter().map(message).collect();
    let mut b =
        json!({"model": req.model, "max_tokens": max_tokens, "stream": true, "messages": messages});
    if let Some(s) = &req.system {
        b["system"] = json!(s);
    }
    if !req.tools.is_empty() {
        b["tools"] = req
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.input_schema}))
            .collect();
    }
    b
}

fn message(m: &ChatMessage) -> Value {
    let role = match m.role {
        Role::User => "user",
        Role::Assistant => "assistant",
    };
    let skeleton = own_state(WIRE, &m.state).and_then(|d| d["content"].as_array());
    if m.tool_calls.is_empty() && m.tool_results.is_empty() && skeleton.is_none() {
        return json!({"role": role, "content": m.text});
    }
    // `tool_result` blocks first, any text after them (handle-tool-calls).
    let mut content: Vec<Value> = m
        .tool_results
        .iter()
        .map(|r| {
            let mut b = json!({"type": "tool_result", "tool_use_id": r.call_id});
            if !r.output.is_empty() {
                b["content"] = json!(r.output);
            }
            if r.is_error {
                b["is_error"] = json!(true);
            }
            b
        })
        .collect();
    let tool_use = |c: &ToolCall| json!({"type": "tool_use", "id": c.id, "name": c.name, "input": sent_input(c)});
    match skeleton {
        // The signed thinking blocks go back unchanged and in their place among
        // the text and tool_use blocks: the API rejects reordered or edited ones.
        Some(blocks) => {
            let mut placed = Vec::new();
            for b in blocks {
                match b["type"].as_str() {
                    Some("tool_use") => {
                        if let Some(c) = m.tool_calls.iter().find(|c| b["id"] == c.id.as_str()) {
                            content.push(tool_use(c));
                            placed.push(c.id.as_str());
                        }
                    }
                    Some("text") if b["text"].as_str().is_none_or(str::is_empty) => {}
                    _ => content.push(b.clone()),
                }
            }
            content.extend(
                m.tool_calls
                    .iter()
                    .filter(|c| !placed.contains(&c.id.as_str()))
                    .map(tool_use),
            );
        }
        None => {
            if !m.text.is_empty() {
                content.push(json!({"type": "text", "text": m.text}));
            }
            content.extend(m.tool_calls.iter().map(tool_use));
        }
    }
    json!({"role": role, "content": content})
}

/// One content block of the streamed message, by its `index`.
enum Block {
    /// `thinking` (text and signature arrive in deltas) or `redacted_thinking` (whole).
    Signed {
        block: Value,
        thinking: String,
        signature: String,
    },
    Text(String),
    /// `args` is taken when the call goes out.
    Call {
        id: String,
        name: String,
        args: Option<Args>,
    },
    Other,
}

#[derive(Default)]
pub(crate) struct MessagesDecoder {
    usage: TokenUsage,
    finish: Option<FinishReason>,
    blocks: Vec<(u64, Block)>,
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

    /// The calls go out once the stop reason is known: at `max_tokens` every call
    /// of the message may be incomplete, so all of them come out as `Err`.
    fn flush_calls(&mut self, out: &mut Vec<ProviderEvent>) {
        let truncated = self.finish == Some(FinishReason::MaxTokens);
        for (_, b) in &mut self.blocks {
            if let Block::Call { id, name, args } = b
                && let Some(a) = args.take()
            {
                out.push(ProviderEvent::ToolCall(ToolCall {
                    id: id.clone(),
                    name: name.clone(),
                    input: a.finish(truncated),
                    state: None,
                }));
            }
        }
    }

    /// With thinking blocks, the message's block layout: the signed blocks whole,
    /// text blocks with their text, tool_use blocks by id (filled from the calls).
    fn state(&mut self) -> Option<WireState> {
        if !self
            .blocks
            .iter()
            .any(|(_, b)| matches!(b, Block::Signed { .. }))
        {
            return None;
        }
        let content: Vec<Value> = std::mem::take(&mut self.blocks)
            .into_iter()
            .filter_map(|(_, b)| match b {
                Block::Signed {
                    mut block,
                    thinking,
                    signature,
                } => {
                    if block["type"] == "thinking" {
                        block["thinking"] = json!(thinking);
                        block["signature"] = json!(signature);
                    }
                    Some(block)
                }
                Block::Text(t) => Some(json!({"type": "text", "text": t})),
                Block::Call { id, .. } => Some(json!({"type": "tool_use", "id": id})),
                Block::Other => None,
            })
            .collect();
        Some(WireState {
            wire: WIRE.into(),
            data: json!({ "content": content }),
        })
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
            "content_block_start" => {
                let b = &v["content_block"];
                let s = |k: &str| b[k].as_str().unwrap_or_default().to_owned();
                let block = match b["type"].as_str() {
                    Some("thinking" | "redacted_thinking") => Block::Signed {
                        block: b.clone(),
                        thinking: s("thinking"),
                        signature: s("signature"),
                    },
                    Some("text") => Block::Text(String::new()),
                    Some("tool_use") => Block::Call {
                        id: b["id"].as_str().map_or_else(call_id, str::to_owned),
                        name: s("name"),
                        args: Some(Args::default()),
                    },
                    _ => Block::Other,
                };
                self.blocks.push((v["index"].as_u64().unwrap_or(0), block));
            }
            "content_block_delta" => {
                let d = &v["delta"];
                let i = v["index"].as_u64().unwrap_or(0);
                let block = self.blocks.iter_mut().rev().find(|(n, _)| *n == i);
                let piece = |k: &str| d[k].as_str().unwrap_or_default();
                match (d["type"].as_str(), block) {
                    (Some("text_delta"), b) => {
                        if let Some((_, Block::Text(t))) = b {
                            t.push_str(piece("text"));
                        }
                        push_text(out, ProviderEvent::TextDelta, &d["text"]);
                    }
                    // Empty with `display: "omitted"` (default on Claude 5+).
                    (Some("thinking_delta"), b) => {
                        if let Some((_, Block::Signed { thinking, .. })) = b {
                            thinking.push_str(piece("thinking"));
                        }
                        push_text(out, ProviderEvent::ReasoningDelta, &d["thinking"]);
                    }
                    (Some("signature_delta"), Some((_, Block::Signed { signature, .. }))) => {
                        signature.push_str(piece("signature"));
                    }
                    (Some("input_json_delta"), Some((_, Block::Call { args: Some(a), .. }))) => {
                        a.push(piece("partial_json"))
                    }
                    _ => {} // citations_delta, unknown future deltas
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
                        "tool_use" => FinishReason::ToolUse,
                        "refusal" => FinishReason::ContentFilter,
                        other => FinishReason::Other(other.to_owned()),
                    });
                    self.flush_calls(out);
                }
            }
            "message_stop" => {
                self.flush_calls(out);
                if let Some(s) = self.state() {
                    out.push(ProviderEvent::State(s));
                }
                out.push(ProviderEvent::Finish(
                    self.finish.take().unwrap_or(FinishReason::EndTurn),
                ));
                return Ok(true);
            }
            "error" => return Err(stream_error(&v)),
            _ => {} // ping, unknown future events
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
