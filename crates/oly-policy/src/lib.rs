//! Permissions, provider terms gate, approvals (EST-04, SRS §11.3, §8.5).
//!
//! M2: [`decide`] says whether one tool call of an agent may run, must ask the
//! owner, or is refused. Pure and synchronous: the core resolves paths first
//! (with `cap-std`, relative to an opened granted root, A-05) and passes the
//! canonical result here, then audits the decision in the same transaction as
//! the action (A-21). Rules: `docs/arquitetura/m2-plano.md` §4 and
//! `docs/seguranca/ameacas-m2.md` (A-01, A-05, A-06, A-08, A-12).

use std::path::{Path, PathBuf};
use std::time::Duration;

use oly_domain::policy::{ApprovalAction, ApprovalPolicy, RiskLevel, RiskReason};

/// Policy refusals in one task before it ends with `policy_abuse` (A-01).
pub const MAX_DENIALS_PER_TASK: u32 = 20;
/// A pending approval expires after this, as a refusal (A-12).
pub const APPROVAL_TTL: Duration = Duration::from_secs(15 * 60);
/// Pending approvals of one task before it is paused (A-12).
pub const MAX_PENDING_PER_TASK: u32 = 10;
/// Approvals asked by one task in [`APPROVAL_BURST_WINDOW`] before it is paused (A-12).
pub const MAX_APPROVALS_PER_BURST: u32 = 30;
pub const APPROVAL_BURST_WINDOW: Duration = Duration::from_secs(10 * 60);

/// Everything the policy knows about one agent, built by the core from the
/// store. Paths are canonical (symlinks resolved, case-folded on Windows).
#[derive(Debug, Clone)]
pub struct AgentRules {
    /// `<data>/agents/<id>/work/`: read and write, always.
    pub work_dir: PathBuf,
    /// Granted folders; the most specific one decides.
    pub folders: Vec<FolderRule>,
    /// Paths no tool may touch, applied after resolution (A-05 item 4).
    pub deny: Vec<PathBuf>,
    pub exec_enabled: bool,
    /// "Rodar sem perguntar": `argv` prefixes.
    pub exec_allow: Vec<Vec<String>>,
    pub confirm: ApprovalPolicy,
    /// Saved by "Sempre" on an approval card.
    pub always: Vec<AlwaysRule>,
    /// Every command asks (Windows, D-7; Linux without Landlock, A-08.6).
    pub exec_always_asks: bool,
}

#[derive(Debug, Clone)]
pub struct FolderRule {
    pub path: PathBuf,
    pub read: bool,
    pub write: bool,
}

#[derive(Debug, Clone)]
pub struct AlwaysRule {
    pub action: ApprovalAction,
    /// Folder (canonical), command prefix, or `mcp:<server>/<tool>`.
    pub scope: String,
}

/// One tool call, as the core resolved it.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Request<'a> {
    Read {
        path: &'a Path,
    },
    List {
        path: &'a Path,
    },
    /// `exists`: replacing a file, not creating one.
    Write {
        path: &'a Path,
        exists: bool,
    },
    Delete {
        path: &'a Path,
    },
    Exec {
        argv: &'a [String],
        cwd: &'a Path,
        network: bool,
        /// Pipes, `;`, `&&`, `$()`, redirections, `bash -c`: asks every time (A-08).
        shell_syntax: bool,
    },
    McpTool {
        server: &'a str,
        tool: &'a str,
        /// Marked read-only by the user (server hints do not count, A-16).
        user_read_only: bool,
    },
}

/// State of the task the call belongs to.
#[derive(Debug, Clone, Copy, Default)]
pub struct TaskState {
    /// The task read outside content (D-8): risky actions ask whatever the policy says.
    pub tainted: bool,
    /// Policy refusals so far in this task.
    pub denials: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny(DenyReason),
    /// Ask the owner; the card and the native dialog show this.
    Ask {
        action: ApprovalAction,
        risk: RiskLevel,
        reasons: Vec<RiskReason>,
        /// Narrowest scope "Sempre" would save; `None` when not offered.
        always_scope: Option<String>,
    },
}

/// Why a call was refused; [`DenyReason::code`] goes to the audit log and to
/// the model as the tool error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DenyReason {
    /// No granted folder covers the path, or it lacks the right.
    OutsideGrants,
    /// On the deny list (instance data, CLI credentials, `~/.ssh`...).
    ForbiddenPath,
    /// The agent may not run commands.
    ExecDisabled,
    /// [`MAX_DENIALS_PER_TASK`] reached: the task ends.
    PolicyAbuse,
    /// Contract placeholder until the policy slice lands: refuse everything.
    NotImplemented,
}

impl DenyReason {
    pub fn code(self) -> &'static str {
        match self {
            Self::OutsideGrants => "outside_grants",
            Self::ForbiddenPath => "forbidden_path",
            Self::ExecDisabled => "exec_disabled",
            Self::PolicyAbuse => "policy_abuse",
            Self::NotImplemented => "not_implemented",
        }
    }
}

/// Decides one call. Fails closed: anything not covered is denied.
pub fn decide(_rules: &AgentRules, _request: &Request<'_>, _task: TaskState) -> Decision {
    Decision::Deny(DenyReason::NotImplemented)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_stub_fails_closed() {
        let rules = AgentRules {
            work_dir: PathBuf::from("/w"),
            folders: vec![],
            deny: vec![],
            exec_enabled: false,
            exec_allow: vec![],
            confirm: ApprovalPolicy::default(),
            always: vec![],
            exec_always_asks: false,
        };
        let d = decide(
            &rules,
            &Request::Read {
                path: Path::new("/w/a"),
            },
            TaskState::default(),
        );
        assert!(matches!(d, Decision::Deny(_)));
    }
}
