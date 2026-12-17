use oly_domain::ApiError;
use oly_domain::events::VaultState;

/// Vault errors, mapped to the M1 codes (`docs/arquitetura/m1-plano.md` §1, §4).
/// No variant carries a secret or a platform message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultError {
    /// `vault.set_password` below [`crate::MIN_PASSWORD_CHARS`].
    WeakPassword,
    /// `vault.unlock` with a wrong password, or inside the wait after one.
    WrongPassword { retry_after_seconds: u32 },
    /// The vault is not `unlocked` and the command needs a secret.
    Locked,
    /// `vault.set_password` outside `needs_password`: a new key would orphan
    /// the secrets sealed under the current one.
    WrongState,
    /// The OS vault did not answer or is locked. Retry; never a new key.
    KeyringUnavailable,
    /// Secrets exist but their key is gone or damaged. Nothing was deleted.
    KeyLost,
    /// `MasterKeySource::File`/`Env`: not built in M1 (M7).
    Unsupported,
    /// No randomness or a task that died: nothing the user can fix.
    Internal,
}

impl VaultError {
    /// The `VaultState` this error leaves the vault in, when it says one.
    pub fn vault_state(self) -> Option<VaultState> {
        match self {
            Self::KeyringUnavailable => Some(VaultState::KeyringUnavailable),
            Self::KeyLost => Some(VaultState::KeyLost),
            _ => None,
        }
    }
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(ApiError::from(*self).code.as_str())
    }
}

impl std::error::Error for VaultError {}

impl From<VaultError> for ApiError {
    fn from(err: VaultError) -> Self {
        let retryable = |e: ApiError| ApiError {
            retryable: true,
            ..e
        };
        match err {
            VaultError::WeakPassword => ApiError::new("weak_password"),
            VaultError::WrongPassword {
                retry_after_seconds,
            } => ApiError::new("wrong_password")
                .with_param("retry_after_seconds", retry_after_seconds),
            // Plan §1: with the vault out of `unlocked`, commands get `vault_locked`.
            VaultError::Locked | VaultError::KeyringUnavailable => {
                retryable(ApiError::new("vault_locked"))
            }
            VaultError::WrongState => ApiError::new("vault_wrong_state"),
            VaultError::KeyLost => ApiError::new("key_lost"),
            VaultError::Unsupported => ApiError::new("source_unsupported"),
            VaultError::Internal => ApiError::new("internal"),
        }
    }
}
