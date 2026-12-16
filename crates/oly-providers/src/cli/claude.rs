//! Claude Code: `claude -p --output-format stream-json --verbose` (one JSON object per line).

use super::{AgentEvent, Quota, Usage, str_at, string, u64_at};
use serde_json::Value;

/// Parses one stdout line.
pub fn parse_line(line: &str) -> Result<Vec<AgentEvent>, serde_json::Error> {
    let v: Value = serde_json::from_str(line)?;
    let mut out = Vec::new();
    match str_at(&v, "/type").unwrap_or_default() {
        "system" if str_at(&v, "/subtype") == Some("init") => {
            out.push(AgentEvent::SessionStarted {
                session_id: string(str_at(&v, "/session_id")),
            });
        }
        // Only with --include-partial-messages.
        "stream_event" => {
            if str_at(&v, "/event/delta/type") == Some("text_delta") {
                out.push(AgentEvent::TextDelta(string(str_at(
                    &v,
                    "/event/delta/text",
                ))));
            } else if str_at(&v, "/event/delta/type") == Some("thinking_delta") {
                out.push(AgentEvent::ReasoningDelta(string(str_at(
                    &v,
                    "/event/delta/thinking",
                ))));
            }
        }
        "assistant" | "user" => {
            for block in content(&v) {
                match str_at(block, "/type").unwrap_or_default() {
                    "text" => out.push(AgentEvent::Text(string(str_at(block, "/text")))),
                    "tool_use" => out.push(AgentEvent::ToolCall {
                        id: string(str_at(block, "/id")),
                        name: string(str_at(block, "/name")),
                        input: block.get("input").cloned().unwrap_or_default(),
                    }),
                    "tool_result" => out.push(AgentEvent::ToolResult {
                        id: string(str_at(block, "/tool_use_id")),
                        output: tool_output(block),
                        is_error: block["is_error"].as_bool().unwrap_or(false),
                    }),
                    _ => {}
                }
            }
        }
        "rate_limit_event" => {
            if let Some(windows) = v.pointer("/rate_limit_info/unifiedWindows") {
                for (name, w) in windows.as_object().into_iter().flatten() {
                    out.push(AgentEvent::Quota(Quota {
                        window: name.clone(),
                        used_fraction: w["utilization"].as_f64().unwrap_or(0.0),
                        resets_at: w["resetsAt"].as_i64(),
                    }));
                }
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
            if v["is_error"].as_bool() == Some(true) {
                out.push(AgentEvent::Error(string(
                    str_at(&v, "/result").or(str_at(&v, "/subtype")),
                )));
            }
            out.push(AgentEvent::TurnEnd {
                stop_reason: string(str_at(&v, "/stop_reason").or(str_at(&v, "/subtype"))),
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
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p["text"].as_str())
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}
