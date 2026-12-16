use oly_domain::ApiError;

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
    /// Secrets exist but their key is gone or damaged. Nothing was deleted.
    KeyLost,
    /// No randomness or a task that died: nothing the user can fix.
    Internal,
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(ApiError::from(*self).code.as_str())
    }
}

impl std::error::Error for VaultError {}

impl From<VaultError> for ApiError {
    fn from(err: VaultError) -> Self {
        match err {
            VaultError::WeakPassword => ApiError::new("weak_password"),
            VaultError::WrongPassword {
                retry_after_seconds,
            } => ApiError::new("wrong_password")
                .with_param("retry_after_seconds", retry_after_seconds),
            VaultError::Locked => ApiError {
                retryable: true,
                ..ApiError::new("vault_locked")
            },
            VaultError::KeyLost => ApiError::new("key_lost"),
            VaultError::Internal => ApiError::new("internal"),
        }
    }
}
