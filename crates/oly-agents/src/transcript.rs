//! What a turn saves so the next turns can send it again (M2 plan §3.3).
//!
//! An agent message keeps, in `messages.body.rounds`, every model round of the
//! turn: its text, the vendor state, the whole tool calls and the whole results
//! exactly as the model saw them (enveloped, redacted, cut to the tool's limit).
//! `Turn.tools` only carries previews for the screen; this is what is resent.
//! `messages.body.text` stays the visible text of the whole turn.
//!
//! Saved as `messages.body.rounds = {"v": 1, "rounds": [...]}` ([`SavedRounds`]);
//! read back only through [`SavedRounds::decode`], which refuses an unknown
//! version and completes calls left without a result.

use oly_providers::{ChatMessage, Role, ToolCall, ToolResult, WireState};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Version of the saved format this build writes and reads.
pub const TRANSCRIPT_VERSION: u32 = 1;

/// Result text given to a call that has none saved (the turn was cancelled or
/// the app stopped mid-round): every vendor needs one result per call.
pub const CANCELLED_RESULT: &str = "cancelled";

/// What goes in `messages.body.rounds`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRounds {
    pub v: u32,
    pub rounds: Vec<AgentRound>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranscriptError {
    /// Written by a newer build: not guessed at.
    UnknownVersion(u32),
    /// Not the saved shape.
    Malformed,
}

impl SavedRounds {
    pub fn new(rounds: Vec<AgentRound>) -> Self {
        Self {
            v: TRANSCRIPT_VERSION,
            rounds,
        }
    }

    /// Reads `messages.body.rounds`. Each call ends up with exactly one result,
    /// in call order: a missing one (cancelled or interrupted round, in the
    /// middle or at the end) becomes an error result [`CANCELLED_RESULT`];
    /// results for unknown calls are dropped. Chosen over refusing the round,
    /// which would make the whole thread impossible to continue.
    pub fn decode(value: &Value) -> Result<Vec<AgentRound>, TranscriptError> {
        match value.get("v").and_then(Value::as_u64) {
            Some(1) => {}
            Some(v) => return Err(TranscriptError::UnknownVersion(v as u32)),
            None => return Err(TranscriptError::Malformed),
        }
        let saved: SavedRounds =
            serde_json::from_value(value.clone()).map_err(|_| TranscriptError::Malformed)?;
        Ok(saved.rounds.into_iter().map(complete).collect())
    }
}

fn complete(mut r: AgentRound) -> AgentRound {
    let mut given = std::mem::take(&mut r.results);
    r.results = r
        .calls
        .iter()
        .map(|c| match given.iter().position(|x| x.call_id == c.id) {
            Some(i) => given.swap_remove(i),
            None => SavedResult {
                call_id: c.id.clone(),
                name: c.name.clone(),
                output: CANCELLED_RESULT.into(),
                is_error: true,
            },
        })
        .collect();
    r
}

/// One model round: the assistant output, then the results of its calls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRound {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<WireState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<SavedCall>,
    /// One per call, same order ([`SavedRounds::decode`] makes it so).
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
        let json = serde_json::to_value(SavedRounds::new(vec![round.clone()])).unwrap();
        assert_eq!(json["v"], 1);
        assert_eq!(json["rounds"][0]["calls"][1]["input_raw"], "{not json");
        let back = SavedRounds::decode(&json).unwrap();
        let msgs = to_messages(&back);
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].tool_calls, vec![call, bad]);
        assert_eq!(msgs[0].state, round.state);
        assert_eq!(msgs[1].role, Role::User);
        assert_eq!(msgs[1].tool_results.len(), 2);
    }

    #[test]
    fn unknown_version_is_refused() {
        let json = serde_json::json!({"v": 2, "rounds": []});
        assert_eq!(
            SavedRounds::decode(&json),
            Err(TranscriptError::UnknownVersion(2))
        );
        assert_eq!(
            SavedRounds::decode(&serde_json::json!({"rounds": []})),
            Err(TranscriptError::Malformed)
        );
    }

    #[test]
    fn calls_without_results_are_completed_as_cancelled() {
        let call = |id: &str| SavedCall {
            id: id.into(),
            name: "shell_run".into(),
            input: Some(json!({})),
            input_raw: None,
            state: None,
        };
        let done = SavedResult {
            call_id: "b".into(),
            name: "shell_run".into(),
            output: "ok".into(),
            is_error: false,
        };
        let rounds = vec![
            // Intermediate round: two calls, only "b" answered, plus a stray result.
            AgentRound {
                text: String::new(),
                state: None,
                calls: vec![call("a"), call("b")],
                results: vec![
                    done.clone(),
                    SavedResult {
                        call_id: "zz".into(),
                        ..done.clone()
                    },
                ],
            },
            AgentRound {
                text: "fim".into(),
                state: None,
                calls: vec![],
                results: vec![],
            },
        ];
        let back =
            SavedRounds::decode(&serde_json::to_value(SavedRounds::new(rounds)).unwrap()).unwrap();
        let ids: Vec<_> = back[0].results.iter().map(|r| r.call_id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(back[0].results[0].output, CANCELLED_RESULT);
        assert!(back[0].results[0].is_error);
        assert_eq!(back[0].results[1], done);
        assert!(back[1].results.is_empty());
        let msgs = to_messages(&back);
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[1].tool_results.len(), 2);
    }
}
