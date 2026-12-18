//! Master key (OS keyring or file), envelope encryption, redactor (SRS ADR-08).
//!
//! What the core (b4) wires together, in `docs/arquitetura/m1-plano.md` §1:
//! - [`open_master_key`] with [`OsKeyring`] (desktop) or [`PasswordGate`] /
//!   [`PasswordRecord`] (desktop without an OS vault) gives the [`MasterKey`];
//! - [`Envelope`] seals and opens each row of `secrets`, bound by [`SecretAad`];
//! - [`dedup_mac`] fills `secrets.dedup_mac` (D12);
//! - [`Redactor`] (plus [`StreamRedactor`] for deltas, [`Redactor::writer`] for
//!   `tracing`, [`Redactor::install_panic_hook`]) hides every loaded secret.

use std::path::PathBuf;

mod envelope;
mod error;
mod key;
mod password;
mod redact;

pub use envelope::{Envelope, EnvelopeError, Sealed, SecretAad, SecretValue, audit_key, dedup_mac};
pub use error::VaultError;
pub use key::{
    KEYRING_SERVICE, KeyStore, KeyStoreError, MasterKey, OsKeyring, VaultStart, initial_state,
    master_key_account, open_master_key,
};
pub use password::{MIN_PASSWORD_CHARS, PasswordGate, PasswordRecord};
pub use redact::{
    MIN_SECRET_LEN, REDACTED, RedactingWriter, Redactor, SecretTooShort, StreamRedactor,
};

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
    /// Not implemented in M1 (M7).
    File(PathBuf),
    /// Server/headless, last resort: `OLY_MASTER_KEY`, removed from the process
    /// environment right after it is read so no child inherits it.
    /// Not implemented in M1 (M7).
    Env,
}

impl MasterKeySource {
    /// `VaultStatus.source`.
    pub fn name(&self) -> &'static str {
        match self {
            Self::OsKeyring => "os_keyring",
            Self::Password => "password",
            Self::File(_) => "file",
            Self::Env => "env",
        }
    }

    /// `File` and `Env` are declared but not built in M1: an explicit
    /// `source_unsupported`, never a panic.
    pub fn ensure_supported(&self) -> Result<(), VaultError> {
        match self {
            Self::OsKeyring | Self::Password => Ok(()),
            Self::File(_) | Self::Env => Err(VaultError::Unsupported),
        }
    }
}

#[cfg(test)]
mod tests {
    use static_assertions::assert_not_impl_any;

    use super::*;

    // Req. 6: secret types never print or serialise (checked at compile time).
    assert_not_impl_any!(MasterKey: std::fmt::Debug, std::fmt::Display, Clone);
    assert_not_impl_any!(SecretValue: std::fmt::Debug, std::fmt::Display, Clone);
    assert_not_impl_any!(Envelope: std::fmt::Debug, std::fmt::Display, Clone);

    #[test]
    fn file_and_env_are_unsupported_in_m1() {
        assert_eq!(MasterKeySource::OsKeyring.ensure_supported(), Ok(()));
        assert_eq!(MasterKeySource::Password.ensure_supported(), Ok(()));
        for source in [
            MasterKeySource::File("/run/secrets/k".into()),
            MasterKeySource::Env,
        ] {
            let err = source.ensure_supported().unwrap_err();
            assert_eq!(oly_domain::ApiError::from(err).code, "source_unsupported");
        }
    }
}
