//! Antigravity-specific commands outside ACP.

use super::{AgentEvent, ParseError, Quota, Result};
use serde_json::Value;

/// `agy usage --json`: quota per model group and window. Costs no quota, and a
/// `SUCCESS` status also tells that the CLI is logged in.
pub fn parse_usage(json: &str) -> Result<Vec<AgentEvent>> {
    let v: Value = serde_json::from_str(json)?;
    let groups = v
        .pointer("/command/data/groups")
        .and_then(Value::as_array)
        .ok_or_else(|| ParseError::Missing {
            kind: "usage".into(),
            field: "command.data.groups",
        })?;
    Ok(groups
        .iter()
        .flat_map(|g| g["buckets"].as_array().into_iter().flatten())
        .map(|b| {
            AgentEvent::Quota(Quota {
                window: b["id"].as_str().unwrap_or_default().to_owned(),
                used_fraction: 1.0 - b["remaining_fraction"].as_f64().unwrap_or(1.0),
                resets_at: None, // RFC 3339 text in `reset_time`; parsed by the caller if shown
            })
        })
        .collect())
}
