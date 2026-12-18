//! What a turn saves so the next turns can send it again (M2 plan §3.3).
//!
//! An agent message keeps, in `messages.body.rounds`, every model round of the
//! turn: its text, the vendor state, the whole tool calls and the whole results
//! exactly as the model saw them (enveloped, redacted, cut to the tool's limit).
//! `Turn.tools` only carries previews for the screen; this is what is resent.
//! `messages.body.text` stays the visible text of the whole turn.

use oly_providers::{ChatMessage, Role, ToolCall, ToolResult, WireState};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One model round: the assistant output, then the results of its calls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRound {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<WireState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<SavedCall>,
    /// One per call, same order. Empty only for the last round.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<SavedResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedCall {
    pub id: String,
    pub name: String,
    /// Parsed arguments; absent when they were not valid JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<Value>,
    /// The raw arguments when they were not valid JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_raw: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<WireState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedResult {
    pub call_id: String,
    pub name: String,
    pub output: String,
    pub is_error: bool,
}

impl From<&ToolCall> for SavedCall {
    fn from(c: &ToolCall) -> Self {
        let (input, input_raw) = match &c.input {
            Ok(v) => (Some(v.clone()), None),
            Err(raw) => (None, Some(raw.clone())),
        };
        Self {
            id: c.id.clone(),
            name: c.name.clone(),
            input,
            input_raw,
            state: c.state.clone(),
        }
    }
}

/// The messages to send again for these rounds: per round, the assistant
/// message, then a `User` message with the results (the wire format merges it
/// with a following user message when the vendor wants alternation).
pub fn to_messages(rounds: &[AgentRound]) -> Vec<ChatMessage> {
    let mut out = Vec::new();
    for r in rounds {
        let mut m = ChatMessage::text(Role::Assistant, r.text.clone());
        m.state = r.state.clone();
        m.tool_calls = r
            .calls
            .iter()
            .map(|c| ToolCall {
                id: c.id.clone(),
                name: c.name.clone(),
                input: match (&c.input, &c.input_raw) {
                    (Some(v), _) => Ok(v.clone()),
                    (None, raw) => Err(raw.clone().unwrap_or_default()),
                },
                state: c.state.clone(),
            })
            .collect();
        out.push(m);
        if !r.results.is_empty() {
            let mut u = ChatMessage::text(Role::User, "");
            u.tool_results = r
                .results
                .iter()
                .map(|x| ToolResult {
                    call_id: x.call_id.clone(),
                    name: x.name.clone(),
                    output: x.output.clone(),
                    is_error: x.is_error,
                })
                .collect();
            out.push(u);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn saved_rounds_resend_calls_results_and_vendor_state() {
        let call = ToolCall {
            id: "call_1".into(),
            name: "fs_read".into(),
            input: Ok(json!({"path": "a.md"})),
            state: Some(WireState {
                wire: "gemini".into(),
                data: json!({"thoughtSignature": "sig"}),
            }),
        };
        let bad = ToolCall {
            id: "call_2".into(),
            name: "fs_read".into(),
            input: Err("{not json".into()),
            state: None,
        };
        let round = AgentRound {
            text: "lendo".into(),
            state: Some(WireState {
                wire: "anthropic".into(),
                data: json!([{"type": "thinking", "signature": "s"}]),
            }),
            calls: vec![(&call).into(), (&bad).into()],
            results: vec![
                SavedResult {
                    call_id: "call_1".into(),
                    name: "fs_read".into(),
                    output: "<data source=\"file:a.md\" trust=\"untrusted\">x</data>".into(),
                    is_error: false,
                },
                SavedResult {
                    call_id: "call_2".into(),
                    name: "fs_read".into(),
                    output: "invalid_tool_arguments".into(),
                    is_error: true,
                },
            ],
        };
        let json = serde_json::to_value([&round]).unwrap();
        assert_eq!(json[0]["calls"][1]["input_raw"], "{not json");
        let back: Vec<AgentRound> = serde_json::from_value(json).unwrap();
        let msgs = to_messages(&back);
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].tool_calls, vec![call, bad]);
        assert_eq!(msgs[0].state, round.state);
        assert_eq!(msgs[1].role, Role::User);
        assert_eq!(msgs[1].tool_results.len(), 2);
    }
}
