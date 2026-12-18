//! Landlock policy applied to a child process right before `exec` (SRS ADR-07, spike S-03).
//!
//! The ruleset is built in the parent (opening the allowed paths) and only
//! `setsid` and `landlock_restrict_self` run in the forked child, so the child
//! does no allocation between `fork` and `exec`. The restriction is inherited
//! by every descendant of the child.

use std::io;
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use landlock::{
    ABI, Access, AccessFs, AccessNet, LandlockStatus, NetPort, PathFd, Ruleset, RulesetAttr,
    RulesetCreated, RulesetCreatedAttr, RulesetStatus, Scope, path_beneath_rules,
};

use crate::{BASE_ENV, Gap, Level};

/// Filesystem rights are pinned to the ABI we tested, as the crate recommends,
/// so a newer kernel never adds untested denials. V9 adds `ResolveUnix`: without
/// it a sandboxed child can `connect` to any pathname UNIX socket (session D-Bus,
/// docker.sock, ssh-agent) and have a process outside the sandbox act for it.
const FS_ABI: ABI = ABI::V9;

/// What the child may touch. Everything else on the filesystem is denied.
#[derive(Debug, Clone, Default)]
pub struct Policy {
    /// Read and execute (CLI install dir, system dirs, the CLI's config dir).
    pub read_exec: Vec<PathBuf>,
    /// Full access (agent folders, session temp dir, the CLI's state subdirs).
    /// Canonical paths: one that goes through a link gives nothing.
    pub read_write: Vec<PathBuf>,
    /// Read (and execute) of agent folders; canonical, like `read_write`.
    pub read_only: Vec<PathBuf>,
    /// Pathname UNIX sockets (or dirs holding them) the child may `connect` to.
    pub unix_connect: Vec<PathBuf>,
    /// `None` leaves TCP unrestricted. `Some` denies every TCP bind/connect
    /// except the listed ports (needs Landlock ABI 4, kernel 6.7+).
    pub tcp: Option<TcpAllow>,
    /// Environment variables kept besides [`BASE_ENV`]; all others are dropped.
    pub env: Vec<String>,
    /// Known holes of this CLI's policy; any of them caps the level at `Partial`.
    pub gaps: Vec<Gap>,
}

#[derive(Debug, Clone, Default)]
pub struct TcpAllow {
    pub bind: Vec<u16>,
    pub connect: Vec<u16>,
}

#[derive(Debug)]
pub enum Error {
    /// The kernel gives a lower level than the caller requires.
    BelowMinimum {
        got: Level,
        required: Level,
    },
    Ruleset(landlock::RulesetError),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::BelowMinimum { got, required } => {
                write!(
                    f,
                    "landlock level {got:?} is below the required {required:?}"
                )
            }
            Error::Ruleset(e) => write!(f, "landlock ruleset: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<landlock::RulesetError> for Error {
    fn from(e: landlock::RulesetError) -> Self {
        Error::Ruleset(e)
    }
}

/// Landlock support of the running kernel (effective ABI for this crate, and
/// the kernel's own ABI number when it is newer than the crate knows).
///
/// Probes by restricting a short-lived thread: Landlock domains are per thread,
/// so the rest of the process stays unrestricted.
pub fn kernel_status() -> LandlockStatus {
    std::thread::spawn(|| {
        Ruleset::default()
            .handle_access(AccessFs::Execute)
            .ok()?
            .create()
            .ok()?
            .restrict_self()
            .ok()
            .map(|s| s.landlock)
    })
    .join()
    .ok()
    .flatten()
    .unwrap_or(LandlockStatus::NotImplemented)
}

/// Level this kernel gives: `Full` only when every right we handle exists
/// (ABI 9, which also covers TCP); any older Landlock is `Partial`.
pub fn level() -> Level {
    match kernel_status() {
        LandlockStatus::Available { effective_abi, .. } if effective_abi >= FS_ABI => Level::Full,
        LandlockStatus::Available { .. } => Level::Partial,
        _ => Level::Unavailable,
    }
}

/// Arms `cmd` so that the child starts a new session (no controlling terminal),
/// keeps only the allowed environment and restricts itself before `exec`.
///
/// Call it before setting explicit variables with `cmd.env`: it clears the
/// environment. Fails with [`Error::BelowMinimum`] when the kernel cannot give
/// `min_level`; `min_level` below `Partial` is treated as `Partial` (there is
/// nothing to apply without Landlock). The child fails to spawn if the kernel
/// enforces less than the level returned here.
pub fn apply(cmd: &mut Command, policy: &Policy, min_level: Level) -> Result<Level, Error> {
    let level = level().with_gaps(&policy.gaps);
    let required = min_level.max(Level::Partial);
    if level < required {
        return Err(Error::BelowMinimum {
            got: level,
            required,
        });
    }
    let mut ruleset = Some(build(policy)?);

    cmd.env_clear();
    for name in BASE_ENV
        .iter()
        .copied()
        .chain(policy.env.iter().map(String::as_str))
    {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }

    let pre_exec = move || -> io::Result<()> {
        // No controlling terminal: /dev/tty and the parent's terminal are out of reach.
        // SAFETY (see below): setsid(2) is async-signal-safe.
        #[allow(unsafe_code)]
        let sid = unsafe { libc::setsid() };
        if sid < 0 {
            return Err(io::Error::last_os_error());
        }
        restrict(&mut ruleset, level)
    };
    // SAFETY: the closure only calls setsid(2), prctl(2) and
    // landlock_restrict_self(2), and builds errors from raw OS codes: no
    // allocation or lock is taken between fork and exec.
    #[allow(unsafe_code)]
    unsafe {
        cmd.pre_exec(pre_exec);
    }
    Ok(level)
}

/// Restricts the forked child before `exec`; fails unless the kernel enforces
/// `level`. Only raw syscalls and errors from OS codes: nothing allocates.
pub(crate) fn restrict(ruleset: &mut Option<RulesetCreated>, level: Level) -> io::Result<()> {
    // EPERM without allocating (async-signal-safe after fork).
    let denied = || io::Error::from_raw_os_error(1);
    // take() runs on the forked child's copy of memory, so the parent keeps
    // the ruleset and every spawn of the command gets it.
    let ruleset = ruleset.take().ok_or_else(denied)?;
    match ruleset.restrict_self() {
        Ok(s) if s.ruleset == RulesetStatus::FullyEnforced => Ok(()),
        Ok(s) if level == Level::Partial && s.ruleset != RulesetStatus::NotEnforced => Ok(()),
        _ => Err(denied()),
    }
}

/// Opens the folders the agent was granted. One that is gone, or whose path now
/// leads somewhere else (the agent swapped it for a link), is left out: no access.
fn open_paths(paths: &[PathBuf]) -> Vec<PathFd> {
    paths
        .iter()
        .filter_map(|p| {
            let fd = PathFd::new(p).ok()?;
            std::fs::read_link(fd_path(&fd))
                .is_ok_and(|real| real == *p)
                .then_some(fd)
        })
        .collect()
}

fn fd_path(fd: &PathFd) -> PathBuf {
    format!("/proc/self/fd/{}", fd.as_fd().as_raw_fd()).into()
}

/// Paths that reach exactly what is open, whatever happens to the names.
fn in_place(fds: &[PathFd]) -> impl Iterator<Item = PathBuf> {
    fds.iter().map(fd_path)
}

pub(crate) fn build(policy: &Policy) -> Result<RulesetCreated, Error> {
    let fs_all = AccessFs::from_all(FS_ABI);
    let mut ruleset = Ruleset::default().handle_access(fs_all)?;
    if policy.tcp.is_some() {
        ruleset = ruleset.handle_access(AccessNet::BindTcp | AccessNet::ConnectTcp)?;
    }
    // ABI 6: no signals to, and no abstract UNIX sockets of, processes outside the sandbox.
    ruleset = ruleset.scope(Scope::from_all(ABI::V6))?;

    let (writable, readable) = (
        open_paths(&policy.read_write),
        open_paths(&policy.read_only),
    );
    let mut created = ruleset
        .create()?
        .add_rules(path_beneath_rules(
            &policy.read_exec,
            AccessFs::from_read(FS_ABI),
        ))?
        .add_rules(path_beneath_rules(in_place(&writable), fs_all))?
        .add_rules(path_beneath_rules(
            in_place(&readable),
            AccessFs::from_read(FS_ABI),
        ))?
        .add_rules(path_beneath_rules(
            &policy.unix_connect,
            AccessFs::ResolveUnix,
        ))?;
    if let Some(tcp) = &policy.tcp {
        for &port in &tcp.bind {
            created = created.add_rule(NetPort::new(port, AccessNet::BindTcp))?;
        }
        for &port in &tcp.connect {
            created = created.add_rule(NetPort::new(port, AccessNet::ConnectTcp))?;
        }
    }
    Ok(created)
}
