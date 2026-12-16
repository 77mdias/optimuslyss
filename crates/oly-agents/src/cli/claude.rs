//! Claude Code: `claude -p --output-format stream-json --verbose` (one JSON object per line).

use super::{
    AgentEvent, CliError, Quota, Result, StopReason, Usage, required, str_at, text_at, u64_at,
};
use serde_json::Value;

/// Message kinds (`type`, or `type/subtype` for `system`) turned into events.
pub const HANDLED: &[&str] = &[
    "system/init",
    "stream_event",
    "assistant",
    "user",
    "rate_limit_event",
    "result",
];
/// Kinds deliberately ignored: progress and retries only.
pub const IGNORED: &[&str] = &[
    "system/status",
    "system/api_retry",
    "system/session_state_changed",
];

pub fn kind(v: &Value) -> String {
    let t = str_at(v, "/type").unwrap_or_default();
    match (t, str_at(v, "/subtype")) {
        ("system", Some(sub)) => format!("system/{sub}"),
        _ => t.to_owned(),
    }
}

/// Parses one stdout line.
pub fn parse_line(line: &str) -> Result<Vec<AgentEvent>> {
    let v: Value = serde_json::from_str(line)?;
    let kind = kind(&v);
    let mut out = Vec::new();
    match kind.as_str() {
        "system/init" => out.push(AgentEvent::SessionStarted {
            session_id: required(&v, "/session_id", &kind, "session_id")?,
        }),
        // Only with --include-partial-messages.
        "stream_event" => match str_at(&v, "/event/delta/type") {
            Some("text_delta") => out.push(AgentEvent::TextDelta(text_at(&v, "/event/delta/text"))),
            Some("thinking_delta") => out.push(AgentEvent::ReasoningDelta(text_at(
                &v,
                "/event/delta/thinking",
            ))),
            _ => {}
        },
        "assistant" | "user" => {
            for block in content(&v) {
                match str_at(block, "/type").unwrap_or_default() {
                    "text" => out.push(AgentEvent::Text(text_at(block, "/text"))),
                    "tool_use" => out.push(AgentEvent::ToolCall {
                        id: required(block, "/id", &kind, "tool_use.id")?,
                        name: text_at(block, "/name"),
                        input: block.get("input").cloned().unwrap_or_default(),
                    }),
                    "tool_result" => out.push(AgentEvent::ToolResult {
                        id: required(block, "/tool_use_id", &kind, "tool_use_id")?,
                        output: tool_output(block),
                        is_error: block["is_error"].as_bool().unwrap_or(false),
                    }),
                    _ => {}
                }
            }
        }
        "rate_limit_event" => {
            let windows = v.pointer("/rate_limit_info/unifiedWindows");
            for (name, w) in windows.and_then(Value::as_object).into_iter().flatten() {
                out.push(AgentEvent::Quota(Quota {
                    window: name.clone(),
                    used_fraction: w["utilization"].as_f64().unwrap_or(0.0),
                    resets_at: w["resetsAt"].as_i64(),
                }));
            }
        }
        "result" => {
            let u = &v["usage"];
            out.push(AgentEvent::Usage(Usage {
                input_tokens: u64_at(u, "/input_tokens"),
                output_tokens: u64_at(u, "/output_tokens"),
                cache_read_tokens: u64_at(u, "/cache_read_input_tokens"),
                cache_write_tokens: u64_at(u, "/cache_creation_input_tokens"),
            }));
            let is_error = v["is_error"].as_bool() == Some(true);
            if is_error {
                out.push(AgentEvent::Error(CliError {
                    code: None,
                    message: text_at(&v, "/result"),
                }));
            }
            let raw = if is_error {
                required(&v, "/subtype", &kind, "subtype")?
            } else {
                str_at(&v, "/stop_reason")
                    .or(str_at(&v, "/subtype"))
                    .unwrap_or_default()
                    .to_owned()
            };
            let mut reason = StopReason::from_raw(&raw);
            if is_error {
                reason.kind = super::StopKind::Error;
            }
            out.push(AgentEvent::TurnEnd {
                reason,
                cost_usd: v["total_cost_usd"].as_f64(),
            });
        }
        _ => {}
    }
    Ok(out)
}

/// `claude auth status --json`: `Some(true)` when logged in. No credential file is read.
pub fn parse_auth_status(json: &str) -> Option<bool> {
    serde_json::from_str::<Value>(json).ok()?["loggedIn"].as_bool()
}

fn content(v: &Value) -> impl Iterator<Item = &Value> {
    v.pointer("/message/content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn tool_output(block: &Value) -> String {
    match &block["content"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect(),
        _ => String::new(),
    }
}
