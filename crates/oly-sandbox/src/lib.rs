//! Process spawning: Landlock, Job Object, clean environment
//!
//! M2: [`spawn`] is the only way the app starts a process for an agent
//! (`shell_run`, MCP stdio; A-08). Linux applies [`landlock`] (plus the socket
//! filter, A-09); Windows puts the child in a Job Object before it runs (A-22).
//! See `docs/arquitetura/m2-plano.md` §4.4.

use std::path::PathBuf;

#[cfg(target_os = "linux")]
pub mod landlock;

/// What the child may touch. Everything else on the filesystem is denied
/// (Linux; on Windows only `env`, `limits` and the Job Object apply, A-22).
#[derive(Debug, Clone, Default)]
pub struct Policy {
    /// Read and execute (CLI install dir, system dirs, the CLI's config dir).
    pub read_exec: Vec<PathBuf>,
    /// Full access (agent folders, session temp dir, the CLI's state subdirs).
    pub read_write: Vec<PathBuf>,
    /// Pathname UNIX sockets (or dirs holding them) the child may `connect` to.
    pub unix_connect: Vec<PathBuf>,
    /// `None` leaves TCP unrestricted. `Some` denies every TCP bind/connect
    /// except the listed ports (needs Landlock ABI 4, kernel 6.7+).
    pub tcp: Option<TcpAllow>,
    /// Environment variables kept besides [`BASE_ENV`]; all others are dropped.
    pub env: Vec<String>,
    /// Known holes of this CLI's policy; any of them caps the level at `Partial`.
    pub gaps: Vec<Gap>,
    /// Seccomp before Landlock (A-09, decision D-6 of 2026-12-17).
    pub filter: SocketFilter,
    pub limits: Limits,
}

#[derive(Debug, Clone, Default)]
pub struct TcpAllow {
    pub bind: Vec<u16>,
    pub connect: Vec<u16>,
}

/// Seccomp rules for `shell_run` and MCP stdio (A-09), never for the CLIs of M3.
/// D-6 (Jean, 2026-12-17): below kernel 7.1 all three are on; `deny_network` is
/// on everywhere for a process without network permission (it also closes UDP,
/// which Landlock filters only from kernel 7.2). Linux only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SocketFilter {
    /// `socket(AF_UNIX)` → `EPERM` (`socketpair` stays allowed).
    pub deny_unix: bool,
    /// `socket(AF_INET | AF_INET6 | AF_PACKET | AF_NETLINK)` → `EPERM`: no TCP nor UDP.
    pub deny_network: bool,
    /// `io_uring_setup` → `EPERM` (its socket operations bypass seccomp).
    pub deny_io_uring: bool,
}

/// Limits of the whole process tree (A-08 item 4): `RLIMIT_AS`/`RLIMIT_NPROC`
/// on Linux, Job Object limits on Windows. `None`: no limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limits {
    pub memory_bytes: Option<u64>,
    pub max_processes: Option<u32>,
}

/// A child started by [`spawn`]. Dropping it kills the whole tree (Linux:
/// `kill(-pgid)` plus the subreaper sweep; Windows: closing the Job Object with
/// `KILL_ON_JOB_CLOSE`).
#[derive(Debug)]
pub struct Sandboxed {
    pub child: tokio::process::Child,
    /// What the kernel enforces for this child, after the policy's gaps.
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
/// closed, then Landlock + filter (Linux) or the Job Object (Windows, the child
/// created suspended, assigned, then resumed, so it never runs outside the job).
/// The only way the app starts an agent's process (A-08: `Command` is banned
/// elsewhere by `clippy::disallowed_types`).
pub fn spawn(
    _cmd: tokio::process::Command,
    _policy: &Policy,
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
