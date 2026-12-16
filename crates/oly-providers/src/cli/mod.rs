//! Minimal parsers for the agent CLIs' wire formats (spike S-04).
//!
//! Each parser turns one vendor message into zero or more [`AgentEvent`]s, the
//! internal language of ADR-09. Parsing works on `serde_json::Value` and only
//! reads the fields it needs, so fields added by newer CLI versions are ignored.
//! Contract tests run them against recorded fixtures (`tests/fixtures/<cli>/<version>/`).

pub mod acp;
pub mod claude;
pub mod codex;

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum AgentEvent {
    /// Id to resume the conversation later (Claude session, Codex thread, ACP session).
    SessionStarted {
        session_id: String,
    },
    TextDelta(String),
    /// A complete assistant text block (also sent after its deltas).
    Text(String),
    ReasoningDelta(String),
    ToolCall {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        id: String,
        output: String,
        is_error: bool,
    },
    /// The CLI asks the host to approve a tool call; the JSON-RPC id must be answered.
    PermissionRequest {
        request_id: Value,
        tool: String,
    },
    Usage(Usage),
    /// Subscription quota as reported by the CLI itself (D5).
    Quota(Quota),
    TurnEnd {
        stop_reason: String,
        cost_usd: Option<f64>,
    },
    Error(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Quota {
    /// Vendor window name ("five_hour", "seven_day", "300min"...).
    pub window: String,
    /// 0.0 to 1.0.
    pub used_fraction: f64,
    /// Unix seconds.
    pub resets_at: Option<i64>,
}

fn str_at<'a>(v: &'a Value, ptr: &str) -> Option<&'a str> {
    v.pointer(ptr).and_then(Value::as_str)
}

fn u64_at(v: &Value, ptr: &str) -> u64 {
    v.pointer(ptr).and_then(Value::as_u64).unwrap_or(0)
}

fn string(v: Option<&str>) -> String {
    v.unwrap_or_default().to_owned()
}
