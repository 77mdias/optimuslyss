//! Codex: `codex app-server` (JSON-RPC 2.0 over stdio, one message per line).
//!
//! Host flow: `initialize` -> `initialized` (notification) -> `account/read` ->
//! `thread/start` -> `turn/start` ... until the `turn/completed` notification.

use super::{AgentEvent, Quota, Usage, str_at, string, u64_at};
use serde_json::Value;

/// Parses one message received from the app-server (notification or server request).
pub fn parse_message(msg: &Value) -> Vec<AgentEvent> {
    let p = &msg["params"];
    let mut out = Vec::new();
    match str_at(msg, "/method").unwrap_or_default() {
        "thread/started" => out.push(AgentEvent::SessionStarted {
            session_id: string(str_at(p, "/thread/id")),
        }),
        "item/agentMessage/delta" => out.push(AgentEvent::TextDelta(string(str_at(p, "/delta")))),
        "item/reasoning/textDelta" | "item/reasoning/summaryTextDelta" => {
            out.push(AgentEvent::ReasoningDelta(string(str_at(p, "/delta"))))
        }
        "item/started" if str_at(p, "/item/type") == Some("commandExecution") => {
            out.push(AgentEvent::ToolCall {
                id: string(str_at(p, "/item/id")),
                name: "commandExecution".into(),
                input: serde_json::json!({ "command": p["item"]["command"] }),
            })
        }
        "item/completed" => match str_at(p, "/item/type").unwrap_or_default() {
            "agentMessage" => out.push(AgentEvent::Text(string(str_at(p, "/item/text")))),
            "commandExecution" => out.push(AgentEvent::ToolResult {
                id: string(str_at(p, "/item/id")),
                output: string(str_at(p, "/item/aggregatedOutput")),
                is_error: p["item"]["exitCode"].as_i64().is_some_and(|c| c != 0),
            }),
            _ => {}
        },
        "thread/tokenUsage/updated" => {
            let last = &p["tokenUsage"]["last"];
            out.push(AgentEvent::Usage(Usage {
                input_tokens: u64_at(last, "/inputTokens"),
                output_tokens: u64_at(last, "/outputTokens"),
                cache_read_tokens: u64_at(last, "/cachedInputTokens"),
                cache_write_tokens: u64_at(last, "/cacheWriteInputTokens"),
            }));
        }
        "account/rateLimits/updated" => out.extend(rate_limits(&p["rateLimits"])),
        "turn/completed" => out.push(AgentEvent::TurnEnd {
            stop_reason: string(str_at(p, "/turn/status")),
            cost_usd: None,
        }),
        "error" => out.push(AgentEvent::Error(p.to_string())),
        m @ ("item/commandExecution/requestApproval"
        | "item/fileChange/requestApproval"
        | "item/permissions/requestApproval") => out.push(AgentEvent::PermissionRequest {
            request_id: msg["id"].clone(),
            tool: m.to_owned(),
        }),
        _ => {}
    }
    out
}

/// `account/read` result: logged in when an account is present.
pub fn is_logged_in(account_read_result: &Value) -> bool {
    !account_read_result["account"].is_null()
}

/// Windows of a `RateLimitSnapshot` (from `account/rateLimits/read` or its notification).
pub fn rate_limits(snapshot: &Value) -> Vec<AgentEvent> {
    ["primary", "secondary"]
        .iter()
        .filter_map(|k| snapshot.get(*k).filter(|w| !w.is_null()))
        .map(|w| {
            AgentEvent::Quota(Quota {
                window: format!("{}min", w["windowDurationMins"].as_i64().unwrap_or(0)),
                used_fraction: w["usedPercent"].as_f64().unwrap_or(0.0) / 100.0,
                resets_at: w["resetsAt"].as_i64(),
            })
        })
        .collect()
}
