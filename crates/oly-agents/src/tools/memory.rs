//! `memory_save`, `memory_find`, `memory_fix`, `memory_drop` (EST-03, A-02, A-19).
//!
//! Only the arguments and the rules live here; the core runs them on the store
//! (`oly_store::repo::memory`). The agent id comes from the task, never from the
//! arguments: unknown fields are refused, so `agent_id` cannot be smuggled in.

use serde::Deserialize;

/// Saves and edits per turn (A-02): a burst is a sign of an injection.
pub const WRITES_PER_TURN: u32 = 20;
/// Characters of one memory.
pub const BODY_MAX: usize = 2_000;

/// `core` goes into every prompt; `recall` only when a search finds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Core,
    Recall,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveArgs {
    pub body: String,
    #[serde(default)]
    pub tier: Option<Tier>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindArgs {
    pub query: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixArgs {
    pub memory_id: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub tier: Option<Tier>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DropArgs {
    pub memory_id: String,
}

/// What the store gets for a save or an edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub tier: Tier,
    /// Saved in a turn that read outside content (D-8): shown as untrusted.
    pub tainted: bool,
}

/// In a tainted turn a memory never becomes `core` and is marked tainted
/// (D-8, A-02): an instruction planted in a file cannot reach every prompt.
pub fn placement(asked: Option<Tier>, tainted_turn: bool) -> Placement {
    if tainted_turn {
        Placement {
            tier: Tier::Recall,
            tainted: true,
        }
    } else {
        Placement {
            tier: asked.unwrap_or(Tier::Recall),
            tainted: false,
        }
    }
}

/// Counts saves and edits in one turn.
#[derive(Debug, Default)]
pub struct WriteBudget(u32);

impl WriteBudget {
    /// `false` once [`WRITES_PER_TURN`] were used: the call answers
    /// `memory_write_limit` without touching the store.
    pub fn take(&mut self) -> bool {
        if self.0 >= WRITES_PER_TURN {
            return false;
        }
        self.0 += 1;
        true
    }
}

/// A body the store may keep: not empty, at most [`BODY_MAX`] characters.
pub fn check_body(body: &str) -> Result<(), &'static str> {
    if body.trim().is_empty() {
        Err("memory_empty")
    } else if body.chars().count() > BODY_MAX {
        Err("memory_too_long")
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_never_carry_an_agent() {
        assert!(serde_json::from_str::<SaveArgs>(r#"{"body":"x","agent_id":"other"}"#).is_err());
        assert!(serde_json::from_str::<FindArgs>(r#"{"query":"x","agent_id":"o"}"#).is_err());
        assert!(serde_json::from_str::<DropArgs>(r#"{"memory_id":"m","agent_id":"o"}"#).is_err());
        let s: SaveArgs = serde_json::from_str(r#"{"body":"x","tier":"core"}"#).unwrap();
        assert_eq!(s.tier, Some(Tier::Core));
    }

    #[test]
    fn a_tainted_turn_cannot_write_core_memory() {
        assert_eq!(
            placement(Some(Tier::Core), true),
            Placement {
                tier: Tier::Recall,
                tainted: true
            }
        );
        assert_eq!(placement(Some(Tier::Core), false).tier, Tier::Core);
        assert_eq!(placement(None, false).tier, Tier::Recall);
    }

    #[test]
    fn writes_per_turn_are_capped() {
        let mut b = WriteBudget::default();
        for _ in 0..WRITES_PER_TURN {
            assert!(b.take());
        }
        assert!(!b.take());
        assert_eq!(check_body("  "), Err("memory_empty"));
        assert_eq!(
            check_body(&"é".repeat(BODY_MAX + 1)),
            Err("memory_too_long")
        );
        assert_eq!(check_body("ok"), Ok(()));
    }
}
