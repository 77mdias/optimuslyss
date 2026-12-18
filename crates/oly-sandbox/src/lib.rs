//! Process spawning: Landlock, Job Object, clean environment
//!
//! M2: [`spawn`] is the only way the app starts a process for an agent
//! (`shell_run`, MCP stdio; A-08). Linux applies [`landlock`] (plus the socket
//! filter, A-09); Windows puts the child in a Job Object before it runs (A-22).
//! See `docs/arquitetura/m2-plano.md` §4.4.

use std::path::PathBuf;

#[cfg(target_os = "linux")]
pub mod landlock;
// Filled by the M2 slices (plan §1): (b2) the seccomp filter, (e) the Job Object.
#[cfg(target_os = "linux")]
mod seccomp;
#[cfg(windows)]
mod windows;

/// What an agent's process (`shell_run`, MCP stdio) may touch. No `Default`:
/// every field is chosen by the caller, and what is left out is denied. The
/// socket filter is not here: [`spawn`] derives it from the kernel (D-6).
#[derive(Debug, Clone)]
pub struct SpawnPolicy {
    /// Read and execute (system dirs, the resolved program's dir).
    pub read_exec: Vec<PathBuf>,
    /// Read and write (granted folders with write, the task's `run/` dir, the
    /// MCP state dir).
    pub read_write: Vec<PathBuf>,
    /// Read only (granted folders without write).
    pub read_only: Vec<PathBuf>,
    /// `false`: no network socket at all (seccomp, any kernel). `true`: TCP
    /// connect to ports 80 and 443 only (Landlock ABI >= 4).
    pub network: bool,
    /// Environment variables kept besides [`BASE_ENV`] and `TMPDIR`; values
    /// come from `envs` (MCP secrets), never from the app's environment.
    pub envs: Vec<(String, String)>,
    pub limits: Limits,
}

/// Limits of the whole process tree (A-08 item 4): `RLIMIT_AS`/`RLIMIT_NPROC`
/// on Linux, Job Object limits on Windows. No `Default`: use [`Limits::AGENT`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub memory_bytes: u64,
    pub max_processes: u32,
}

impl Limits {
    /// `shell_run` and MCP stdio (plan §4.3).
    pub const AGENT: Limits = Limits {
        memory_bytes: 2 << 30,
        max_processes: 256,
    };
}

/// Seccomp rules derived by [`spawn`] (A-09, D-6 of 2026-12-17): below kernel
/// 7.1 (Landlock ABI < 9) `deny_unix` and `deny_io_uring`; without network,
/// `deny_network` on every kernel (it also closes UDP, filtered by Landlock only
/// from ABI 10). Never for the CLIs of M3.
// Built by `spawn` once the (b2) slice lands.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SocketFilter {
    pub deny_unix: bool,
    pub deny_network: bool,
    pub deny_io_uring: bool,
}

/// A child started by [`spawn`]. Dropping it kills the whole tree (Linux:
/// `kill(-pgid)` plus the subreaper sweep; Windows: closing the Job Object with
/// `KILL_ON_JOB_CLOSE`).
#[derive(Debug)]
pub struct Sandboxed {
    pub child: tokio::process::Child,
    /// What the kernel enforces for this child.
    pub level: Level,
}

#[derive(Debug)]
#[non_exhaustive]
pub enum SpawnError {
    /// The kernel gives less than the caller requires.
    BelowMinimum {
        got: Level,
        required: Level,
    },
    /// Landlock, seccomp or Job Object setup failed; the child did not start.
    Sandbox(String),
    Io(std::io::Error),
    /// Contract placeholder until the sandbox slices land.
    NotImplemented,
}

impl std::fmt::Display for SpawnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BelowMinimum { got, required } => {
                write!(f, "isolation {got:?} is below the required {required:?}")
            }
            Self::Sandbox(e) => write!(f, "sandbox setup: {e}"),
            Self::Io(e) => write!(f, "spawn: {e}"),
            Self::NotImplemented => f.write_str("sandboxed spawn not implemented yet"),
        }
    }
}

impl std::error::Error for SpawnError {}

/// Starts `cmd` under `policy`: clean environment, new session and no terminal,
/// `stdin` null unless the caller piped it (MCP stdio), inherited descriptors
/// closed, then seccomp + Landlock (Linux) or the Job Object (Windows: created
/// suspended, assigned, then resumed, so it never runs outside the job). The
/// only way the app starts an agent's process (A-08: `Command` is banned
/// elsewhere by `clippy::disallowed_types`).
pub fn spawn(
    _cmd: tokio::process::Command,
    _policy: &SpawnPolicy,
    _min_level: Level,
) -> Result<Sandboxed, SpawnError> {
    Err(SpawnError::NotImplemented)
}

/// Isolation level shown to the user (ADR-07: "completo", "parcial", "indisponível").
/// Ordered: `Unavailable < Partial < Full`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// No OS sandbox (Windows/macOS in the MVP, or Linux without Landlock).
    Unavailable,
    /// Landlock enforced, but the kernel lacks part of the rights we require
    /// (e.g. pathname UNIX sockets or TCP ports stay reachable).
    Partial,
    /// Every right of the policy is enforced by the kernel and the CLI's
    /// policy has no known gap.
    Full,
}

/// A known hole in a CLI's policy that the kernel cannot close (spike S-03).
/// Any gap caps the level at `Partial`, so the UI never says "completo" for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gap {
    /// The CLI's config root must stay writable (Codex: SQLite files next to
    /// `config.toml` and `hooks.json`), so hooks or MCP servers can be planted.
    WritableConfigRoot,
    /// `/dev/pts` is granted (agy's shell tool): the user's other terminals are reachable.
    SharedTerminals,
    /// TCP is not filtered (OpenCode connects to its own ephemeral port).
    NoNetworkFilter,
}

impl Level {
    /// The level after the policy's known gaps: any gap caps it at `Partial`.
    pub fn with_gaps(self, gaps: &[Gap]) -> Level {
        if gaps.is_empty() {
            self
        } else {
            self.min(Level::Partial)
        }
    }
}

/// Variables every sandboxed child keeps; everything else is dropped (ADR-07,
/// SRS §8.3 rule 1c). Callers add the few a CLI needs.
pub const BASE_ENV: &[&str] = &[
    "PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "TERM", "TZ",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_gap_caps_full_at_partial() {
        assert_eq!(Level::Full.with_gaps(&[]), Level::Full);
        assert_eq!(
            Level::Full.with_gaps(&[Gap::NoNetworkFilter]),
            Level::Partial
        );
        assert_eq!(
            Level::Unavailable.with_gaps(&[Gap::SharedTerminals]),
            Level::Unavailable
        );
    }
}
