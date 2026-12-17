//! Master key state and the desktop password mode (ADR-08, decision D-1).

use oly_domain::events::VaultStatus;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{ApiError, CallContext, Empty};

/// The password crosses the webview once, here; it is never stored or sent back.
#[derive(Clone, Serialize, Deserialize, Type)]
pub struct VaultPasswordParams {
    pub password: String,
}

impl std::fmt::Debug for VaultPasswordParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultPasswordParams")
            .finish_non_exhaustive()
    }
}

/// `vault.status`.
/// In `keyring_unavailable` it asks the OS vault again ("Tentar de novo").
pub async fn vault_status(ctx: &CallContext, _params: Empty) -> Result<VaultStatus, ApiError> {
    ctx.core.vault_refresh().await
}

/// `vault.unlock`: only in `locked`. A wrong password gets `wrong_password`
/// with `params.retry_after_seconds` (the wait doubles after each miss).
pub async fn vault_unlock(
    ctx: &CallContext,
    params: VaultPasswordParams,
) -> Result<VaultStatus, ApiError> {
    ctx.core.vault_unlock(params.password).await
}

/// `vault.set_password`: only in `needs_password`; creates the master key from
/// the password (at least 12 characters, else `weak_password`).
pub async fn vault_set_password(
    ctx: &CallContext,
    params: VaultPasswordParams,
) -> Result<VaultStatus, ApiError> {
    ctx.core.vault_set_password(params.password).await
}
