//! Process spawning: Landlock, Job Object, clean environment

#[cfg(target_os = "linux")]
pub mod landlock;

/// Isolation level shown to the user (ADR-07: "completo", "parcial", "indisponível").
/// Ordered: `Unavailable < Partial < Full`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// No OS sandbox (Windows/macOS in the MVP, or Linux without Landlock).
    Unavailable,
    /// Landlock enforced, but the kernel lacks part of the rights we require
    /// (e.g. pathname UNIX sockets or TCP ports stay reachable).
    Partial,
    /// Every right of the policy is enforced by the kernel.
    Full,
}

/// Variables every sandboxed child keeps; everything else is dropped (ADR-07,
/// SRS §8.3 rule 1c). Callers add the few a CLI needs.
pub const BASE_ENV: &[&str] = &[
    "PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "TERM", "TZ",
];
