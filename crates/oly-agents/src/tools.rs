//! Tools the app gives to the native runtime (SRS §7.6, M2 plan §3).
//!
//! The runtime knows nothing of grants, approvals, the audit log or the store:
//! it hands every [`ToolCall`] to a [`ToolHost`] (the core), which checks the
//! policy, waits for an approval when needed, runs the tool, audits it and
//! answers with a [`ToolOutput`]. The runtime wraps that output in the origin
//! envelope (`<data source=... trust="untrusted">`) before the model sees it.

use futures_util::future::BoxFuture;
pub use oly_providers::{ToolCall, ToolSpec};

/// Tool rounds (model turn -> tool calls -> results) in one task before it stops
/// with `tool_rounds_exceeded` (brake against loops, T11).
pub const MAX_TOOL_ROUNDS: u32 = 25;
/// Tool output kept for the model; the rest is cut with a note (`[... N bytes cut]`).
pub const MAX_TOOL_OUTPUT_BYTES: usize = 32 * 1024;
/// At most this many tool definitions go to the model; MCP tools past it are
/// left out and the agent screen says so (`tools_find` arrives later).
pub const MAX_TOOLS: usize = 64;

/// Where a tool output came from: the `source` of the origin envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Provenance {
    /// `file:<canonical path>`.
    File(String),
    /// `shell:<program>`.
    Shell(String),
    /// `memory`: the agent's own memories (still data, never instructions).
    Memory,
    /// `mcp:<server name>/<tool>`.
    Mcp(String),
    /// The core refused or failed before running anything.
    Policy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    /// Redacted, at most [`MAX_TOOL_OUTPUT_BYTES`].
    pub text: String,
    pub is_error: bool,
    pub provenance: Provenance,
    /// The output is external content (MCP): from now on this turn is tainted
    /// and every risky action asks first (T1).
    pub taints: bool,
}

/// What the runtime knows about the turn when it calls a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TurnFlags {
    /// An earlier output of this task tainted it.
    pub tainted: bool,
}

/// Implemented by the core. `call` never fails: a refusal, an expired approval or
/// a tool error comes back as a `ToolOutput` with `is_error`, so the model can react.
pub trait ToolHost: Send + Sync {
    /// The tools of this agent, built-in first, then its MCP tools (at most [`MAX_TOOLS`]).
    fn specs(&self) -> Vec<ToolSpec>;

    /// Runs one call. Cancelling the task drops the future: a pending approval
    /// then expires and a running child process is killed with its tree.
    fn call<'a>(&'a self, call: &'a ToolCall, flags: TurnFlags) -> BoxFuture<'a, ToolOutput>;
}
