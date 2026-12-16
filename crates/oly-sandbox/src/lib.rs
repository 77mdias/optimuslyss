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
