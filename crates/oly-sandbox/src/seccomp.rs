//! Seccomp filter for `shell_run` and MCP stdio (A-09, D-6): compiled in the
//! parent with `seccompiler`, installed in `pre_exec` before Landlock.

use std::collections::BTreeMap;

use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
    SeccompRule, TargetArch,
};

use crate::SocketFilter;

/// x32 syscalls reach the same kernel handlers with this bit set, under the
/// x86_64 audit arch the filter accepts.
const X32_BIT: i64 = 0x4000_0000;

impl SocketFilter {
    /// D-6. `resolve_unix`: Landlock ABI >= 9 (kernel 7.1) filters pathname
    /// UNIX sockets itself. Without network every family but `AF_UNIX` goes,
    /// on every kernel (UDP is filtered by Landlock only from ABI 10).
    /// `io_uring` creates sockets without passing through seccomp, so it goes
    /// whenever a family is denied.
    pub(crate) fn for_kernel(resolve_unix: bool, network: bool) -> Self {
        let deny_unix = !resolve_unix;
        let deny_network = !network;
        Self {
            deny_unix,
            deny_network,
            deny_io_uring: deny_unix || deny_network,
        }
    }
}

/// Syscalls always denied with `EPERM` (review of #44): user namespaces
/// (`unshare`; `clone` with `CLONE_NEWUSER` below) open the kernel's
/// namespace attack surface, `keyctl` & co. read the user's kernel keyring
/// (Kerberos tickets), and the rest inspect or poke other processes.
const ALWAYS_DENIED: &[libc::c_long] = &[
    libc::SYS_setsid,
    libc::SYS_unshare,
    libc::SYS_keyctl,
    libc::SYS_add_key,
    libc::SYS_request_key,
    libc::SYS_bpf,
    libc::SYS_userfaultfd,
    libc::SYS_perf_event_open,
    libc::SYS_ptrace,
    libc::SYS_process_vm_readv,
    libc::SYS_process_vm_writev,
    libc::SYS_pidfd_getfd,
];

/// The programs the child installs, in order. The first answers `EPERM` for
/// the denied socket families, `io_uring_setup`, `clone` with `CLONE_NEWUSER`
/// and [`ALWAYS_DENIED`] (`setsid` keeps the whole tree in the session that
/// `Sandboxed::drop` kills, A-08 item 5). The second answers `ENOSYS` to
/// `clone3`, whose flags live in memory a filter cannot read: libc then falls
/// back to `clone`, which the first filter checks (`EPERM` would break
/// threads). Another syscall ABI than the native one (32-bit `int 0x80`)
/// kills the process.
pub(crate) fn compile(filter: SocketFilter) -> Result<[BpfProgram; 2], seccompiler::BackendError> {
    let domain = |op| SeccompCondition::new(0, SeccompCmpArgLen::Dword, op, libc::AF_UNIX as u64);
    let mut socket = Vec::new();
    if filter.deny_unix {
        socket.push(SeccompRule::new(vec![domain(SeccompCmpOp::Eq)?])?);
    }
    if filter.deny_network {
        socket.push(SeccompRule::new(vec![domain(SeccompCmpOp::Ne)?])?);
    }

    let mut rules = BTreeMap::new();
    // An empty chain denies the syscall whatever its arguments.
    let mut deny = |nr: libc::c_long, chain: Vec<SeccompRule>| {
        if cfg!(target_arch = "x86_64") {
            rules.insert(nr | X32_BIT, chain.clone());
        }
        rules.insert(nr, chain);
    };
    for nr in ALWAYS_DENIED {
        deny(*nr, vec![]);
    }
    // `clone` flags are the first argument on the architectures we ship.
    let new_user = libc::CLONE_NEWUSER as u64;
    deny(
        libc::SYS_clone,
        vec![SeccompRule::new(vec![SeccompCondition::new(
            0,
            SeccompCmpArgLen::Qword,
            SeccompCmpOp::MaskedEq(new_user),
            new_user,
        )?])?],
    );
    if !socket.is_empty() {
        deny(libc::SYS_socket, socket);
    }
    if filter.deny_io_uring {
        deny(libc::SYS_io_uring_setup, vec![]);
    }
    let arch = TargetArch::try_from(std::env::consts::ARCH)?;
    let eperm: BpfProgram = SeccompFilter::new(
        rules,
        SeccompAction::Allow,
        SeccompAction::Errno(libc::EPERM as u32),
        arch,
    )?
    .try_into()?;

    let mut clone3 = BTreeMap::new();
    clone3.insert(libc::SYS_clone3, vec![]);
    if cfg!(target_arch = "x86_64") {
        clone3.insert(libc::SYS_clone3 | X32_BIT, vec![]);
    }
    let enosys: BpfProgram = SeccompFilter::new(
        clone3,
        SeccompAction::Allow,
        SeccompAction::Errno(libc::ENOSYS as u32),
        arch,
    )?
    .try_into()?;
    Ok([eperm, enosys])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_follows_kernel_and_network() {
        let f = SocketFilter::for_kernel;
        // Kernel 7.0 (ABI 8), the CI runner: everything below goes.
        assert_eq!(
            f(false, false),
            SocketFilter {
                deny_unix: true,
                deny_network: true,
                deny_io_uring: true
            }
        );
        assert_eq!(
            f(false, true),
            SocketFilter {
                deny_unix: true,
                deny_network: false,
                deny_io_uring: true
            }
        );
        // Kernel >= 7.1: sockets only when the command has no network.
        assert_eq!(
            f(true, false),
            SocketFilter {
                deny_unix: false,
                deny_network: true,
                deny_io_uring: true
            }
        );
        assert_eq!(
            f(true, true),
            SocketFilter {
                deny_unix: false,
                deny_network: false,
                deny_io_uring: false
            }
        );
        for (unix, net) in [(false, false), (false, true), (true, false), (true, true)] {
            let [eperm, enosys] = compile(f(unix, net)).unwrap();
            assert!(!eperm.is_empty() && !enosys.is_empty());
        }
    }
}
