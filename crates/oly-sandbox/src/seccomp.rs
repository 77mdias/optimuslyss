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

/// The program the child installs: `EPERM` for the denied socket families,
/// `io_uring_setup` and, always, `setsid`, so the whole tree stays in the
/// session that `Sandboxed::drop` kills (A-08 item 5). Another syscall ABI
/// than the native one (32-bit `int 0x80`) kills the process.
pub(crate) fn compile(filter: SocketFilter) -> Result<BpfProgram, seccompiler::BackendError> {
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
    deny(libc::SYS_setsid, vec![]);
    if !socket.is_empty() {
        deny(libc::SYS_socket, socket);
    }
    if filter.deny_io_uring {
        deny(libc::SYS_io_uring_setup, vec![]);
    }
    SeccompFilter::new(
        rules,
        SeccompAction::Allow,
        SeccompAction::Errno(libc::EPERM as u32),
        TargetArch::try_from(std::env::consts::ARCH)?,
    )?
    .try_into()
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
            assert!(!compile(f(unix, net)).unwrap().is_empty());
        }
    }
}
