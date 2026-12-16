//! Gemini `models/{model}:streamGenerateContent?alt=sse`. Each SSE `data:` is one
//! `GenerateContentResponse`; there is no end marker, the body just ends. Fields
//! checked on 2026-12-16 against aistudio.google.com/api-reference (generate-content,
//! models.list). The key goes only in the `x-goog-api-key` header (S-09).

use oly_domain::TokenUsage;
use serde_json::{Value, json};

use crate::provider::{Decoder, count, cut_short, parse_json, stream_error};
use crate::sse::SseEvent;
use crate::{FinishReason, ProviderError, ProviderEvent, RemoteModel, Role, TurnRequest};

pub(crate) fn body(req: &TurnRequest, max_tokens: u32) -> Value {
    let contents: Vec<Value> = req
        .messages
        .iter()
        .map(|m| {
            let role = match m.role {
                Role::User => "user",
                Role::Assistant => "model",
            };
            json!({"role": role, "parts": [{"text": m.text}]})
        })
        .collect();
    let mut b = json!({"contents": contents, "generationConfig": {"maxOutputTokens": max_tokens}});
    if let Some(s) = &req.system {
        b["systemInstruction"] = json!({"parts": [{"text": s}]});
    }
    b
}

#[derive(Default)]
pub(crate) struct GenerateDecoder {
    finish: Option<FinishReason>,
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
        out.push(ProviderEvent::Finish(f));
        Ok(())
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
