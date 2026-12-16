//! Master key (OS keyring or file), envelope encryption, redactor (SRS ADR-08).

use std::path::PathBuf;

/// Where the instance's 256-bit master key comes from. The host picks one at
/// start; nothing else in the core knows which (M1 plan, section 1 b1).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MasterKeySource {
    /// Desktop: the OS vault through `keyring` with the platform store pinned
    /// (Credential Manager, Secret Service); never the in-memory mock.
    OsKeyring,
    /// Desktop Linux without Secret Service: a password asked at every start,
    /// stretched with Argon2id; the key never touches a file (decision D-1).
    Password,
    /// Server/headless: a file injected at run time by a secrets manager,
    /// e.g. a Docker secret under `/run/secrets` (`OLY_MASTER_KEY_FILE`).
    File(PathBuf),
    /// Server/headless, last resort: `OLY_MASTER_KEY`, removed from the process
    /// environment right after it is read so no child inherits it.
    Env,
}
