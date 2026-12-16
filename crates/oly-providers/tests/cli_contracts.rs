//! Contract tests per CLI version (spike S-04). They only read recorded, sanitized
//! fixtures; the real CLIs are never called here (CI has no login).

use oly_providers::cli::{AgentEvent, acp, claude, codex};
use serde_json::Value;

fn fixture(path: &str) -> String {
    let full = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/").to_owned() + path;
    std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{full}: {e}"))
}

/// Messages the CLI sent to the host in a JSON-RPC capture (`{"dir","msg"}` lines).
fn received(path: &str) -> Vec<Value> {
    fixture(path)
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|l| l["dir"] == "recv")
        .map(|l| l["msg"].clone())
        .collect()
}

fn claude_events(path: &str) -> Vec<AgentEvent> {
    fixture(path)
        .lines()
        .flat_map(|l| claude::parse_line(l).unwrap())
        .collect()
}

fn deltas(events: &[AgentEvent]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

fn texts(events: &[AgentEvent]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

fn count(events: &[AgentEvent], pred: impl Fn(&AgentEvent) -> bool) -> usize {
    events.iter().filter(|e| pred(e)).count()
}

fn has_usage(events: &[AgentEvent]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, AgentEvent::Usage(u) if u.input_tokens > 0 && u.output_tokens > 0))
}

fn turn_ends(events: &[AgentEvent]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TurnEnd { stop_reason, .. } => Some(stop_reason.as_str()),
            _ => None,
        })
        .collect()
}

fn tool_results(events: &[AgentEvent]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::ToolResult { output, .. } => Some(output.as_str()),
            _ => None,
        })
        .collect()
}

// --- Claude Code 2.1.347 -----------------------------------------------------

#[test]
fn claude_2_1_347_print_stream_json() {
    let ev = claude_events("claude/2.1.347/print-basic.jsonl");
    assert!(matches!(&ev[0], AgentEvent::SessionStarted { session_id } if !session_id.is_empty()));
    assert_eq!(deltas(&ev), "OK");
    assert_eq!(texts(&ev), ["OK"]);
    assert!(has_usage(&ev));
    assert_eq!(turn_ends(&ev), ["end_turn"]);
    assert!(
        ev.iter()
            .any(|e| matches!(e, AgentEvent::TurnEnd { cost_usd: Some(c), .. } if *c > 0.0))
    );
    // Subscription quota comes in rate_limit_event (five_hour and seven_day windows).
    let quotas = count(
        &ev,
        |e| matches!(e, AgentEvent::Quota(q) if q.resets_at.is_some()),
    );
    assert_eq!(quotas, 2);
}

#[test]
fn claude_2_1_347_stream_json_input_runs_one_turn_per_line() {
    let ev = claude_events("claude/2.1.347/stream-input-two-turns.jsonl");
    assert_eq!(texts(&ev), ["OK", "OK"]);
    assert_eq!(turn_ends(&ev), ["end_turn", "end_turn"]);
}

#[test]
fn claude_2_1_347_resume_with_bash_tool_denied_by_landlock() {
    let ev = claude_events("claude/2.1.347/resume-bash-tool.jsonl");
    let call = ev
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolCall { id, name, .. } => Some((id.clone(), name.clone())),
            _ => None,
        })
        .unwrap();
    assert_eq!(call.1, "Bash");
    let result_id = ev.iter().find_map(|e| match e {
        AgentEvent::ToolResult { id, output, .. } => Some((id.clone(), output.clone())),
        _ => None,
    });
    let (id, output) = result_id.unwrap();
    assert_eq!(id, call.0, "tool_result points to its tool_use");
    assert!(
        output.contains("out=1") && output.contains("in=0"),
        "{output}"
    );
}

#[test]
fn claude_2_1_347_auth_status() {
    let json = fixture("claude/2.1.347/auth-status.jsonl");
    assert_eq!(claude::parse_auth_status(&json), Some(true));
    assert_eq!(
        claude::parse_auth_status(r#"{"loggedIn":false}"#),
        Some(false)
    );
}

// --- Codex 0.175.0 (app-server) ----------------------------------------------

#[test]
fn codex_0_175_0_app_server_turns() {
    let msgs = received("codex/0.175.0/app-server-turns.jsonl");
    let account = msgs.iter().find(|m| m["id"] == 2).unwrap();
    assert!(codex::is_logged_in(&account["result"]));
    let limits = msgs.iter().find(|m| m["id"] == 3).unwrap();
    assert_eq!(codex::rate_limits(&limits["result"]["rateLimits"]).len(), 2);

    let ev: Vec<_> = msgs.iter().flat_map(codex::parse_message).collect();
    assert!(matches!(&ev[0], AgentEvent::SessionStarted { .. }));
    assert_eq!(turn_ends(&ev), ["completed", "completed"]);
    assert!(texts(&ev).contains(&"OK"));
    assert!(deltas(&ev).starts_with("OK"));
    assert!(has_usage(&ev));
    assert!(count(&ev, |e| matches!(e, AgentEvent::Quota(_))) >= 2);
    let out = tool_results(&ev);
    assert_eq!(out.len(), 1);
    assert!(
        out[0].contains("out=1") && out[0].contains("in=0"),
        "{}",
        out[0]
    );
}

// --- OpenCode 2.0.5 (ACP) ----------------------------------------------------

#[test]
fn opencode_2_0_5_acp_without_provider() {
    let init = received("opencode/2.0.5/acp-init.jsonl");
    assert_eq!(init[0]["result"]["protocolVersion"], 1);
    assert_eq!(init[0]["result"]["authMethods"][0]["id"], "opencode-login");

    let ev: Vec<_> = received("opencode/2.0.5/acp-prompt.jsonl")
        .iter()
        .flat_map(acp::parse_message)
        .collect();
    assert!(
        ev.iter()
            .any(|e| matches!(e, AgentEvent::SessionStarted { .. }))
    );
    // No provider logged in: the prompt fails with a JSON-RPC error, no turn.
    assert!(
        ev.iter()
            .any(|e| matches!(e, AgentEvent::Error(m) if m.contains("Model unavailable")))
    );
    assert!(turn_ends(&ev).is_empty());
}

// --- Antigravity 1.5.28 (ACP) ------------------------------------------------

#[test]
fn agy_1_5_28_acp_prompt() {
    let init = received("agy/1.5.28/acp-init.jsonl");
    assert_eq!(init[0]["result"]["protocolVersion"], 1);
    assert_eq!(init[0]["result"]["authMethods"][0]["id"], "oauth-personal");

    let ev: Vec<_> = received("agy/1.5.28/acp-prompt.jsonl")
        .iter()
        .flat_map(acp::parse_message)
        .collect();
    assert!(
        ev.iter()
            .any(|e| matches!(e, AgentEvent::SessionStarted { .. }))
    );
    assert_eq!(deltas(&ev), "OK");
    assert!(has_usage(&ev));
    assert_eq!(turn_ends(&ev), ["end_turn"]);
}

#[test]
fn agy_1_5_28_acp_tool_call_with_permission() {
    let ev: Vec<_> = received("agy/1.5.28/acp-tool-call.jsonl")
        .iter()
        .flat_map(acp::parse_message)
        .collect();
    // ACP standard `title` is a human summary; agy also sends `name: "run_command"`.
    assert!(ev.iter().any(
        |e| matches!(e, AgentEvent::ToolCall { input, .. } if input["CommandLine"].is_string())
    ));
    assert_eq!(
        count(&ev, |e| matches!(e, AgentEvent::PermissionRequest { .. })),
        1
    );
    let out = tool_results(&ev);
    assert_eq!(out.len(), 1);
    assert!(
        out[0].contains("out=1") && out[0].contains("in=0"),
        "{}",
        out[0]
    );
    assert!(deltas(&ev).contains("out=1"));
}

#[test]
fn agy_1_5_28_usage_reports_quota() {
    let v: Value = serde_json::from_str(&fixture("agy/1.5.28/usage.jsonl")).unwrap();
    let buckets: Vec<_> = v["command"]["data"]["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["buckets"].as_array().unwrap())
        .collect();
    assert_eq!(buckets.len(), 4);
    assert!(buckets.iter().all(|b| b["remaining_fraction"].is_number()));
}
