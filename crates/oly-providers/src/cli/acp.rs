//! Agent Client Protocol (`opencode acp`, `agy acp`): JSON-RPC 2.0 over stdio.
//!
//! Host flow: `initialize` -> `session/new` (or `session/load`) -> `session/prompt`,
//! whose response carries `stopReason` (and `usage`, when the agent reports it).

use super::{AgentEvent, Usage, str_at, string, u64_at};
use serde_json::Value;

/// Parses one message received from the agent. Responses are recognised by shape
/// (`sessionId` from `session/new`, `stopReason` from `session/prompt`).
pub fn parse_message(msg: &Value) -> Vec<AgentEvent> {
    let mut out = Vec::new();
    if let Some(err) = msg.get("error") {
        out.push(AgentEvent::Error(string(str_at(err, "/message"))));
        return out;
    }
    let r = &msg["result"];
    if let Some(id) = str_at(r, "/sessionId") {
        out.push(AgentEvent::SessionStarted {
            session_id: id.to_owned(),
        });
    }
    if let Some(stop) = str_at(r, "/stopReason") {
        if let Some(u) = r.get("usage") {
            out.push(AgentEvent::Usage(Usage {
                input_tokens: u64_at(u, "/inputTokens"),
                output_tokens: u64_at(u, "/outputTokens"),
                cache_read_tokens: u64_at(u, "/cachedReadTokens"),
                cache_write_tokens: u64_at(u, "/cachedWriteTokens"),
            }));
        }
        out.push(AgentEvent::TurnEnd {
            stop_reason: stop.to_owned(),
            cost_usd: None,
        });
    }
    match str_at(msg, "/method").unwrap_or_default() {
        "session/update" => out.extend(update(&msg["params"]["update"])),
        "session/request_permission" => out.push(AgentEvent::PermissionRequest {
            request_id: msg["id"].clone(),
            tool: string(
                str_at(msg, "/params/toolCall/title").or(str_at(msg, "/params/toolCall/name")),
            ),
        }),
        _ => {}
    }
    out
}

fn update(u: &Value) -> Option<AgentEvent> {
    let text = || string(str_at(u, "/content/text"));
    Some(match str_at(u, "/sessionUpdate")? {
        "agent_message_chunk" => AgentEvent::TextDelta(text()),
        "agent_thought_chunk" => AgentEvent::ReasoningDelta(text()),
        "tool_call" => AgentEvent::ToolCall {
            id: string(str_at(u, "/toolCallId")),
            name: string(str_at(u, "/title").or(str_at(u, "/name"))),
            input: u
                .get("rawInput")
                .or(u.get("args"))
                .cloned()
                .unwrap_or_default(),
        },
        "tool_call_update" if matches!(str_at(u, "/status"), Some("completed" | "failed")) => {
            AgentEvent::ToolResult {
                id: string(str_at(u, "/toolCallId")),
                output: u["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c.pointer("/content/text").and_then(Value::as_str))
                    .collect(),
                is_error: str_at(u, "/status") == Some("failed"),
            }
        }
        _ => return None,
    })
}
