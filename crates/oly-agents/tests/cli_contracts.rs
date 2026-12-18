//! Contract tests per CLI version (spike S-04). They only read recorded, sanitized
//! fixtures; the real CLIs are never called here (CI has no login).
// Fixtures on disk, not agent tools: the A-05 lint does not apply.
#![allow(clippy::disallowed_methods)]

use oly_agents::cli::{AgentEvent, ParseError, StopKind, acp, agy, claude, codex};
use oly_sandbox::Level;
use serde_json::Value;

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn fixture(path: &str) -> String {
    let full = format!("{DIR}{path}");
    std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{full}: {e}"))
}

/// Lines the CLI sent to the host. JSON-RPC captures are `{"dir","msg"}` lines;
/// Claude captures are the raw stdout lines.
fn received(path: &str) -> Vec<String> {
    fixture(path)
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter_map(|l| match l.get("dir") {
            Some(d) if d == "recv" => Some(l["msg"].to_string()),
            Some(_) => None,
            None => Some(l.to_string()),
        })
        .collect()
}

fn parse_all(
    path: &str,
    parse: fn(&str) -> Result<Vec<AgentEvent>, ParseError>,
) -> Vec<AgentEvent> {
    received(path)
        .iter()
        .flat_map(|l| parse(l).unwrap_or_else(|e| panic!("{path}: {e}")))
        .collect()
}

fn deltas(ev: &[AgentEvent]) -> String {
    ev.iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

fn texts(ev: &[AgentEvent]) -> Vec<&str> {
    ev.iter()
        .filter_map(|e| match e {
            AgentEvent::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

fn count(ev: &[AgentEvent], pred: impl Fn(&AgentEvent) -> bool) -> usize {
    ev.iter().filter(|e| pred(e)).count()
}

fn has_usage(ev: &[AgentEvent]) -> bool {
    ev.iter()
        .any(|e| matches!(e, AgentEvent::Usage(u) if u.input_tokens > 0 && u.output_tokens > 0))
}

fn stops(ev: &[AgentEvent]) -> Vec<StopKind> {
    ev.iter()
        .filter_map(|e| match e {
            AgentEvent::TurnEnd { reason, .. } => Some(reason.kind),
            _ => None,
        })
        .collect()
}

fn quotas(ev: &[AgentEvent]) -> Vec<(String, f64)> {
    ev.iter()
        .filter_map(|e| match e {
            AgentEvent::Quota(q) => Some((q.window.clone(), q.used_fraction)),
            _ => None,
        })
        .collect()
}

fn tool_results(ev: &[AgentEvent]) -> Vec<&str> {
    ev.iter()
        .filter_map(|e| match e {
            AgentEvent::ToolResult { output, .. } => Some(output.as_str()),
            _ => None,
        })
        .collect()
}

fn assert_denied_outside(output: &str) {
    assert!(
        output.contains("out=1") && output.contains("in=0"),
        "{output}"
    );
}

// --- every recorded message is handled or explicitly ignored ------------------

#[test]
fn every_recorded_message_kind_is_known() {
    type KindFn = fn(&Value) -> String;
    let cases: [(&str, KindFn, &[&str], &[&str]); 4] = [
        ("claude", claude::kind, claude::HANDLED, claude::IGNORED),
        ("codex", codex::kind, codex::HANDLED, codex::IGNORED),
        ("opencode", acp::kind, acp::HANDLED, acp::IGNORED),
        ("agy", acp::kind, acp::HANDLED, acp::IGNORED),
    ];
    for (cli, kind, handled, ignored) in cases {
        for path in fixture_files(cli) {
            if path.ends_with("auth-status.jsonl") || path.ends_with("usage.jsonl") {
                continue; // command outputs, not stream messages
            }
            for line in received(&path) {
                let k = kind(&serde_json::from_str(&line).unwrap());
                assert!(
                    handled.contains(&k.as_str()) || ignored.contains(&k.as_str()),
                    "{path}: message kind {k:?} is neither handled nor ignored"
                );
            }
        }
    }
}

fn fixture_files(cli: &str) -> Vec<String> {
    let mut out = Vec::new();
    for version in std::fs::read_dir(format!("{DIR}{cli}")).unwrap() {
        let version = version.unwrap().path();
        for f in std::fs::read_dir(&version).unwrap() {
            let f = f.unwrap().path();
            if f.extension().is_some_and(|e| e == "jsonl") {
                out.push(f.strip_prefix(DIR).unwrap().to_string_lossy().into_owned());
            }
        }
    }
    out
}

// --- Claude Code 2.1.347 -----------------------------------------------------

#[test]
fn claude_2_1_347_print_stream_json() {
    let ev = parse_all("claude/2.1.347/print-basic.jsonl", claude::parse_line);
    assert!(matches!(&ev[0], AgentEvent::SessionStarted { session_id } if !session_id.is_empty()));
    assert_eq!(deltas(&ev), "OK");
    assert_eq!(texts(&ev), ["OK"]);
    assert!(has_usage(&ev));
    assert_eq!(stops(&ev), [StopKind::EndTurn]);
    assert!(
        ev.iter()
            .any(|e| matches!(e, AgentEvent::TurnEnd { cost_usd: Some(c), .. } if *c > 0.0))
    );
    assert_eq!(
        quotas(&ev),
        [("five_hour".into(), 0.25), ("seven_day".into(), 0.5)]
    );
}

#[test]
fn claude_2_1_347_stream_json_input_runs_one_turn_per_line() {
    let ev = parse_all(
        "claude/2.1.347/stream-input-two-turns.jsonl",
        claude::parse_line,
    );
    assert_eq!(texts(&ev), ["OK", "OK"]);
    assert_eq!(stops(&ev), [StopKind::EndTurn, StopKind::EndTurn]);
}

#[test]
fn claude_2_1_347_resume_with_bash_tool_denied_by_landlock() {
    let ev = parse_all("claude/2.1.347/resume-bash-tool.jsonl", claude::parse_line);
    let (call_id, name) = ev
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolCall { id, name, .. } => Some((id.clone(), name.clone())),
            _ => None,
        })
        .unwrap();
    assert_eq!(name, "Bash");
    let (result_id, output) = ev
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolResult { id, output, .. } => Some((id.clone(), output.clone())),
            _ => None,
        })
        .unwrap();
    assert_eq!(result_id, call_id, "tool_result points to its tool_use");
    assert_denied_outside(&output);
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

#[test]
fn claude_contract_errors() {
    let missing = claude::parse_line(r#"{"type":"system","subtype":"init"}"#);
    assert!(matches!(
        missing,
        Err(ParseError::Missing {
            field: "session_id",
            ..
        })
    ));
    let ev = claude::parse_line(
        r#"{"type":"result","subtype":"error_during_execution","is_error":true,"result":"boom"}"#,
    )
    .unwrap();
    assert!(matches!(&ev[1], AgentEvent::Error(e) if e.message == "boom"));
    assert_eq!(stops(&ev), [StopKind::Error]);
    let no_reason = claude::parse_line(r#"{"type":"result","subtype":"success","is_error":false}"#);
    assert!(matches!(
        no_reason,
        Err(ParseError::Missing {
            field: "stop_reason",
            ..
        })
    ));
    let ev = claude::parse_line(
        r#"{"type":"result","subtype":"error_max_turns","is_error":true,"result":"x"}"#,
    )
    .unwrap();
    assert_eq!(stops(&ev), [StopKind::Error]);
    assert_eq!(
        oly_agents::cli::StopReason::from_raw("error_max_turns").kind,
        StopKind::MaxTurns
    );
    let no_id = acp::parse_line(
        r#"{"method":"session/update","params":{"update":{"sessionUpdate":"tool_call","title":"x"}}}"#,
    );
    assert!(matches!(
        no_id,
        Err(ParseError::Missing {
            field: "toolCallId",
            ..
        })
    ));
}

// --- Codex 0.175.0 (app-server) ----------------------------------------------

fn codex_response(id: u64) -> Value {
    received("codex/0.175.0/app-server-turns.jsonl")
        .iter()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|m| m["id"] == id && m.get("method").is_none())
        .unwrap()
}

#[test]
fn codex_0_175_0_app_server_turns() {
    assert!(codex::is_logged_in(&codex_response(2)["result"]));
    let limits = codex::rate_limits(&codex_response(3)["result"]["rateLimits"]).unwrap();
    assert_eq!(
        quotas(&limits),
        [("300min".into(), 0.25), ("10080min".into(), 0.4)]
    );

    let ev = parse_all("codex/0.175.0/app-server-turns.jsonl", codex::parse_line);
    assert!(matches!(&ev[0], AgentEvent::SessionStarted { .. }));
    assert_eq!(stops(&ev), [StopKind::EndTurn, StopKind::EndTurn]);
    assert!(texts(&ev).contains(&"OK"));
    assert!(deltas(&ev).starts_with("OK"));
    assert!(has_usage(&ev));
    assert!(quotas(&ev).contains(&("300min".into(), 0.25)));
    let out = tool_results(&ev);
    assert_eq!(out.len(), 1);
    assert_denied_outside(out[0]);
}

#[test]
fn codex_contract_errors() {
    let ev = codex::parse_line(r#"{"id":7,"error":{"code":-32600,"message":"bad"}}"#).unwrap();
    assert!(matches!(&ev[0], AgentEvent::Error(e) if e.code == Some(-32600)));
    let ev = codex::parse_line(
        r#"{"method":"turn/completed","params":{"turn":{"status":"failed","error":{"message":"quota"}}}}"#,
    )
    .unwrap();
    assert!(matches!(&ev[0], AgentEvent::Error(e) if e.message == "quota"));
    assert_eq!(stops(&ev), [StopKind::Error]);
    let missing = codex::parse_line(r#"{"method":"thread/started","params":{"thread":{}}}"#);
    assert!(matches!(
        missing,
        Err(ParseError::Missing {
            field: "thread.id",
            ..
        })
    ));
}

#[test]
fn codex_auto_approval_only_under_full_landlock() {
    let p = |l| codex::thread_start_params("/w", l);
    assert_eq!(p(Level::Full)["approvalPolicy"], "never");
    assert_eq!(p(Level::Partial)["approvalPolicy"], "on-request");
    assert_eq!(p(Level::Unavailable)["sandbox"], "workspace-write");
    assert_eq!(p(Level::Unavailable)["approvalPolicy"], "on-request");
}

#[test]
fn only_claude_can_reach_full_isolation() {
    use oly_agents::cli::{AGY_GAPS, CLAUDE_GAPS, CODEX_GAPS, OPENCODE_GAPS};
    assert_eq!(Level::Full.with_gaps(CLAUDE_GAPS), Level::Full);
    for gaps in [CODEX_GAPS, OPENCODE_GAPS, AGY_GAPS] {
        assert_eq!(Level::Full.with_gaps(gaps), Level::Partial);
    }
}

// --- OpenCode 2.0.5 (ACP) ----------------------------------------------------

#[test]
fn opencode_2_0_5_acp_without_provider() {
    let init: Value = serde_json::from_str(&received("opencode/2.0.5/acp-init.jsonl")[0]).unwrap();
    assert_eq!(init["result"]["protocolVersion"], 1);
    assert_eq!(init["result"]["authMethods"][0]["id"], "opencode-login");

    let ev = parse_all("opencode/2.0.5/acp-prompt.jsonl", acp::parse_line);
    assert!(
        ev.iter()
            .any(|e| matches!(e, AgentEvent::SessionStarted { .. }))
    );
    // No provider logged in: the prompt fails with a JSON-RPC error, no turn.
    assert!(ev.iter().any(|e| matches!(e,
        AgentEvent::Error(err) if err.code == Some(-32603) && err.message.contains("Model unavailable"))));
    assert!(stops(&ev).is_empty());
}

// --- Antigravity 1.5.28 (ACP) ------------------------------------------------

#[test]
fn agy_1_5_28_acp_prompt() {
    let init: Value = serde_json::from_str(&received("agy/1.5.28/acp-init.jsonl")[0]).unwrap();
    assert_eq!(init["result"]["protocolVersion"], 1);
    assert_eq!(init["result"]["authMethods"][0]["id"], "oauth-personal");

    let ev = parse_all("agy/1.5.28/acp-prompt.jsonl", acp::parse_line);
    assert!(
        ev.iter()
            .any(|e| matches!(e, AgentEvent::SessionStarted { .. }))
    );
    assert_eq!(deltas(&ev), "OK");
    assert!(has_usage(&ev));
    assert!(ev.iter().any(
        |e| matches!(e, AgentEvent::ContextWindow { used, size } if *used > 0 && *size > *used)
    ));
    assert_eq!(stops(&ev), [StopKind::EndTurn]);
}

#[test]
fn agy_1_5_28_acp_tool_call_with_permission() {
    let ev = parse_all("agy/1.5.28/acp-tool-call.jsonl", acp::parse_line);
    // ACP `title` is a human summary; agy also sends `name: "run_command"` and `args`.
    assert!(ev.iter().any(
        |e| matches!(e, AgentEvent::ToolCall { input, .. } if input["CommandLine"].is_string())
    ));
    assert_eq!(
        count(&ev, |e| matches!(e, AgentEvent::PermissionRequest { .. })),
        1
    );
    let out = tool_results(&ev);
    assert_eq!(out.len(), 1);
    assert_denied_outside(out[0]);
    assert!(deltas(&ev).contains("out=1"));
}

#[test]
fn agy_1_5_28_usage_reports_quota() {
    let ev = agy::parse_usage(&fixture("agy/1.5.28/usage.jsonl")).unwrap();
    let q = quotas(&ev);
    assert_eq!(q.len(), 4);
    assert!(
        q.iter().all(|(_, used)| (*used - 0.25).abs() < 1e-9),
        "{q:?}"
    );
    assert!(q.iter().any(|(w, _)| w == "gemini-5h"));
}
