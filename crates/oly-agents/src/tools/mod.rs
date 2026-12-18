//! Tools the app gives to the native runtime (SRS §7.6, M2 plan §3).
//!
//! The runtime knows nothing of grants, approvals, the audit log or the store:
//! it hands the [`ToolCall`]s of one model round to a [`ToolHost`] (the core),
//! which checks the policy, asks one grouped approval when needed, runs the
//! tools, audits them and answers with one [`ToolOutput`] per call. The runtime
//! wraps each output in the origin envelope (`<data source=... trust="untrusted">`)
//! before the model sees it.

use futures_util::future::BoxFuture;
pub use oly_providers::{ToolCall, ToolSpec};
use tokio_util::sync::CancellationToken;

pub mod fs;
#[cfg(windows)]
pub mod fs_windows;
pub mod memory;
pub mod shell;

/// Tool rounds (model turn -> tool calls -> results) in one task before it stops
/// with `tool_rounds_exceeded` (brake against loops, T11).
pub const MAX_TOOL_ROUNDS: u32 = 25;
/// Ceiling of one tool output sent to the model; each tool cuts lower (`fs_read`
/// 256 KiB, `shell_run` 64 KiB; A-05, A-08), with a note (`[... N bytes cut]`).
pub const MAX_TOOL_OUTPUT_BYTES: usize = 256 * 1024;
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
    /// The core refused, the approval was denied or expired, the task was
    /// cancelled, or the arguments were not valid JSON.
    Policy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    /// Redacted, at most [`MAX_TOOL_OUTPUT_BYTES`]. This exact text is what the
    /// model sees and what `transcript` saves for the next turns.
    pub text: String,
    pub is_error: bool,
    pub provenance: Provenance,
    /// The output is outside content (any MCP result, a file outside the agent's
    /// work folder; D-8): from now on the task is tainted (A-01).
    pub taints: bool,
}

/// What the runtime knows about the task when it calls tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TurnFlags {
    /// An earlier output of this task tainted it.
    pub tainted: bool,
}

/// Implemented by the core.
pub trait ToolHost: Send + Sync {
    /// The tools of this agent, built-in first, then its MCP tools (at most [`MAX_TOOLS`]).
    fn specs(&self) -> Vec<ToolSpec>;

    /// Runs the calls of one model round, in order, and returns exactly one
    /// output per call, in the same order. Calls that need an approval are asked
    /// together: same action in one grouped card, with the hash of each action
    /// saved in `approvals.action_hashes` (plan §5); the runs wait for the answer.
    /// Never fails: a refusal, an expired approval or a tool error is an output
    /// with `is_error`, so the model can react.
    ///
    /// When `cancel` fires, pending approvals become `cancelled`, running
    /// processes are killed with their tree, each unfinished call gets an
    /// output `cancelled` (`ToolStatus::Cancelled` in its step) and its
    /// `*.done` audit record is written with `reason = cancelled`; then it returns.
    fn call_batch<'a>(
        &'a self,
        calls: &'a [ToolCall],
        flags: TurnFlags,
        cancel: &'a CancellationToken,
    ) -> BoxFuture<'a, Vec<ToolOutput>>;
}
