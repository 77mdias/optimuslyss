//! Landlock policy applied to a child process right before `exec` (SRS ADR-07, spike S-03).
//!
//! The ruleset is built in the parent (opening the allowed paths) and only
//! `landlock_restrict_self` runs in the forked child, so the child does no
//! allocation between `fork` and `exec`. The restriction is inherited by every
//! descendant of the child.

use std::io;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use landlock::{
    ABI, Access, AccessFs, AccessNet, LandlockStatus, NetPort, Ruleset, RulesetAttr,
    RulesetCreated, RulesetCreatedAttr, RulesetStatus, Scope, path_beneath_rules,
};

/// Filesystem rights are pinned to the ABI we tested (V5: up to `IoctlDev`),
/// as the crate recommends, so a newer kernel never adds untested denials.
const FS_ABI: ABI = ABI::V5;

/// What the child may touch. Everything else on the filesystem is denied.
#[derive(Debug, Clone, Default)]
pub struct Policy {
    /// Read and execute (CLI install dir, system dirs).
    pub read_exec: Vec<PathBuf>,
    /// Full access (agent folders, session temp dir, the CLI's own config dir).
    pub read_write: Vec<PathBuf>,
    /// `None` leaves TCP unrestricted. `Some` denies every TCP bind/connect
    /// except the listed ports (needs Landlock ABI 4, kernel 6.7+).
    pub tcp: Option<TcpAllow>,
}

#[derive(Debug, Clone, Default)]
pub struct TcpAllow {
    pub bind: Vec<u16>,
    pub connect: Vec<u16>,
}

/// Isolation level shown to the user (ADR-07: "completo", "parcial", "indisponível").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Filesystem and TCP rules enforced.
    Full,
    /// Filesystem enforced, TCP not (kernel without ABI 4).
    Partial,
    /// No Landlock on this kernel (or blocked by the container's seccomp profile).
    Unavailable,
}

#[derive(Debug)]
pub enum Error {
    Unavailable,
    Ruleset(landlock::RulesetError),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unavailable => f.write_str("landlock is not available on this kernel"),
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

/// Level this kernel can give for `policy`.
pub fn level(policy: &Policy) -> Level {
    match kernel_status() {
        LandlockStatus::Available { effective_abi, .. } => {
            if policy.tcp.is_some() && effective_abi < ABI::V4 {
                Level::Partial
            } else {
                Level::Full
            }
        }
        _ => Level::Unavailable,
    }
}

/// Arms `cmd` so that the child restricts itself before `exec`.
///
/// Fails closed: if the kernel cannot enforce the rules, the spawn fails.
/// The command can be spawned again; every child is restricted.
pub fn apply(cmd: &mut Command, policy: &Policy) -> Result<Level, Error> {
    let level = level(policy);
    if level == Level::Unavailable {
        return Err(Error::Unavailable);
    }
    let mut ruleset = Some(build(policy)?);
    let pre_exec = move || -> io::Result<()> {
        // EPERM without allocating (async-signal-safe after fork).
        let denied = || io::Error::from_raw_os_error(1);
        // take() runs on the forked child's copy of memory, so the parent keeps
        // the ruleset and every spawn of `cmd` gets it.
        let ruleset = ruleset.take().ok_or_else(denied)?;
        match ruleset.restrict_self() {
            Ok(status) if status.ruleset != RulesetStatus::NotEnforced => Ok(()),
            _ => Err(denied()),
        }
    };
    // SAFETY: the closure only calls prctl(2) and landlock_restrict_self(2)
    // through the crate, and builds errors from raw OS codes: no allocation or
    // lock is taken between fork and exec.
    #[allow(unsafe_code)]
    unsafe {
        cmd.pre_exec(pre_exec);
    }
    Ok(level)
}

fn build(policy: &Policy) -> Result<RulesetCreated, Error> {
    let fs_all = AccessFs::from_all(FS_ABI);
    let mut ruleset = Ruleset::default().handle_access(fs_all)?;
    if policy.tcp.is_some() {
        ruleset = ruleset.handle_access(AccessNet::BindTcp | AccessNet::ConnectTcp)?;
    }
    // Best effort (ABI 6): no signals to, and no abstract unix sockets of,
    // processes outside the sandbox.
    ruleset = ruleset.scope(Scope::from_all(ABI::V6))?;

    let mut created = ruleset
        .create()?
        .add_rules(path_beneath_rules(
            &policy.read_exec,
            AccessFs::from_read(FS_ABI),
        ))?
        .add_rules(path_beneath_rules(&policy.read_write, fs_all))?;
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
