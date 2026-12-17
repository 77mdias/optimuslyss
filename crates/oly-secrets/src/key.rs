//! The instance's 256-bit master key and the OS vault that holds it (S-01).

use std::sync::Arc;

use oly_domain::events::VaultState;
use secrecy::{ExposeSecret, SecretBox};

use crate::error::VaultError;
use zeroize::Zeroizing;

/// Service name of every entry this app writes to the OS vault (S-02).
pub const KEYRING_SERVICE: &str = "io.github.optimuslyss.desktop";

/// Account of one master key version: `master-key:v<N>:<instance_id>`, one
/// entry per version so a rotation never overwrites the key in use (S-03).
pub fn master_key_account(instance_id: &str, key_version: u32) -> String {
    format!("master-key:v{key_version}:{instance_id}")
}

/// 256-bit master key. No `Debug`, `Display`, `Clone` or `Serialize` (req. 6);
/// zeroed on drop.
pub struct MasterKey(SecretBox<[u8; 32]>);

impl MasterKey {
    /// A fresh key from the OS random source.
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut bytes = Zeroizing::new([0u8; 32]);
        getrandom::fill(bytes.as_mut())?;
        Ok(Self::from_bytes(&bytes))
    }

    pub(crate) fn from_bytes(bytes: &[u8; 32]) -> Self {
        Self(SecretBox::new(Box::new(*bytes)))
    }

    pub(crate) fn expose(&self) -> &[u8; 32] {
        self.0.expose_secret()
    }
}

/// Why the OS vault did not hand over a value. Carries no platform detail: a
/// `keyring` error can hold the raw bytes of the entry (`BadDataFormat`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyStoreError {
    /// The vault answered: there is no such entry.
    NoEntry,
    /// The vault did not answer, is locked or failed. Never a reason to make a key.
    Unavailable,
}

/// The OS vault as the opening logic sees it, so tests can fake every answer.
/// Calls block (D-Bus, Win32): run them in `spawn_blocking`.
pub trait KeyStore: Send + Sync {
    fn get(&self, account: &str) -> Result<Zeroizing<Vec<u8>>, KeyStoreError>;
    fn set(&self, account: &str, secret: &[u8]) -> Result<(), KeyStoreError>;
}

/// The platform vault, pinned per target in `Cargo.toml` (req. 1): Secret Service
/// over `zbus` on Linux/BSD, Credential Manager on Windows. The store is built
/// here and passed to every entry, so `keyring-core`'s default store (and its
/// in-memory mock) is never consulted.
pub struct OsKeyring {
    store: Arc<keyring_core::CredentialStore>,
}

impl OsKeyring {
    /// Connects to the platform vault. `Unavailable` when there is none (no
    /// session bus, no Secret Service) or the platform is not supported.
    pub fn connect() -> Result<Self, KeyStoreError> {
        Ok(Self {
            store: platform_store().map_err(map_err)?,
        })
    }

    fn entry(&self, account: &str) -> Result<keyring_core::Entry, KeyStoreError> {
        keyring_core::Entry::new_in_store(&self.store, KEYRING_SERVICE, account).map_err(map_err)
    }
}

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
fn platform_store() -> keyring_core::Result<Arc<keyring_core::CredentialStore>> {
    Ok(zbus_secret_service_keyring_store::Store::new()?)
}

#[cfg(target_os = "windows")]
fn platform_store() -> keyring_core::Result<Arc<keyring_core::CredentialStore>> {
    Ok(windows_native_keyring_store::Store::new()?)
}

/// macOS and mobile are not targets of the desktop app (SRS §2).
#[cfg(not(any(
    target_os = "windows",
    all(
        unix,
        not(any(target_os = "macos", target_os = "ios", target_os = "android"))
    )
)))]
fn platform_store() -> keyring_core::Result<Arc<keyring_core::CredentialStore>> {
    Err(keyring_core::Error::NotSupportedByStore("platform".into()))
}

impl KeyStore for OsKeyring {
    fn get(&self, account: &str) -> Result<Zeroizing<Vec<u8>>, KeyStoreError> {
        self.entry(account)?
            .get_secret()
            .map(Zeroizing::new)
            .map_err(map_err)
    }

    fn set(&self, account: &str, secret: &[u8]) -> Result<(), KeyStoreError> {
        self.entry(account)?.set_secret(secret).map_err(map_err)
    }
}

/// `NoEntry` is the only answer that means "absent"; everything else (locked,
/// no access, platform failure, bad data, ambiguous) is "not now" (req. 2).
fn map_err(err: keyring_core::Error) -> KeyStoreError {
    match err {
        keyring_core::Error::NoEntry => KeyStoreError::NoEntry,
        _ => KeyStoreError::Unavailable,
    }
}

/// What the host does at start, before any key is opened (S-01, D-1). Pure:
/// the host gathers the three facts, then follows the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultStart {
    /// Run [`open_master_key`] on the connected [`OsKeyring`].
    OpenOsKeyring,
    /// Show this state; `Locked` waits for `vault.unlock`, `NeedsPassword` for
    /// `vault.set_password`, `KeyringUnavailable` for a retry.
    State(VaultState),
}

/// - a password record in `instance_meta` → `Locked` (password mode stays,
///   whatever the OS vault says);
/// - else the OS vault connected → open the key there;
/// - else no secret stored yet → `NeedsPassword`;
/// - else `KeyringUnavailable`: secrets were sealed under an OS-vault key, so
///   falling back to a password would orphan them; retry instead.
pub fn initial_state(
    has_password_record: bool,
    os_vault_connected: bool,
    has_secrets: bool,
) -> VaultStart {
    match (has_password_record, os_vault_connected, has_secrets) {
        (true, _, _) => VaultStart::State(VaultState::Locked),
        (false, true, _) => VaultStart::OpenOsKeyring,
        (false, false, false) => VaultStart::State(VaultState::NeedsPassword),
        (false, false, true) => VaultStart::State(VaultState::KeyringUnavailable),
    }
}

/// Opens the master key from an OS vault (S-01, S-04). Blocking.
///
/// - entry found with 32 bytes: the key;
/// - `NoEntry` and no secret stored yet (`has_secrets == false`): a new key is
///   written and read back before it is used;
/// - `NoEntry` with secrets stored, or an entry of the wrong size: `KeyLost`,
///   nothing written (pasting the keys again fixes it; nothing is deleted here);
/// - vault unavailable or locked: `KeyringUnavailable`, never a new key;
/// - no randomness: `Internal`.
pub fn open_master_key(
    store: &dyn KeyStore,
    instance_id: &str,
    key_version: u32,
    has_secrets: bool,
) -> Result<MasterKey, VaultError> {
    let account = master_key_account(instance_id, key_version);
    match store.get(&account) {
        Ok(bytes) => key_from_slice(&bytes).ok_or(VaultError::KeyLost),
        Err(KeyStoreError::Unavailable) => Err(VaultError::KeyringUnavailable),
        Err(KeyStoreError::NoEntry) if has_secrets => Err(VaultError::KeyLost),
        Err(KeyStoreError::NoEntry) => {
            let key = MasterKey::generate().map_err(|_| VaultError::Internal)?;
            store
                .set(&account, key.expose())
                .map_err(|_| VaultError::KeyringUnavailable)?;
            // Read back: a vault that accepts writes but forgets them must not
            // get secrets sealed under a key that is gone at the next start.
            match store.get(&account) {
                Ok(back) if back.as_slice() == key.expose() => Ok(key),
                _ => Err(VaultError::KeyringUnavailable),
            }
        }
    }
}

fn key_from_slice(bytes: &[u8]) -> Option<MasterKey> {
    let arr: &[u8; 32] = bytes.try_into().ok()?;
    Some(MasterKey::from_bytes(arr))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;

    /// Scriptable vault: a map plus forced answers.
    #[derive(Default)]
    pub(crate) struct FakeStore {
        pub entries: Mutex<HashMap<String, Vec<u8>>>,
        pub get_err: Option<KeyStoreError>,
        pub set_err: Option<KeyStoreError>,
        pub forget_writes: bool,
    }

    impl KeyStore for FakeStore {
        fn get(&self, account: &str) -> Result<Zeroizing<Vec<u8>>, KeyStoreError> {
            if let Some(e) = self.get_err {
                return Err(e);
            }
            let map = self.entries.lock().unwrap();
            map.get(account)
                .cloned()
                .map(Zeroizing::new)
                .ok_or(KeyStoreError::NoEntry)
        }

        fn set(&self, account: &str, secret: &[u8]) -> Result<(), KeyStoreError> {
            if let Some(e) = self.set_err {
                return Err(e);
            }
            if !self.forget_writes {
                let mut map = self.entries.lock().unwrap();
                map.insert(account.to_owned(), secret.to_vec());
            }
            Ok(())
        }
    }

    fn count(store: &FakeStore) -> usize {
        store.entries.lock().unwrap().len()
    }

    #[test]
    fn first_start_creates_and_reuses_the_key() {
        let store = FakeStore::default();
        let a = open_master_key(&store, "ins_1", 1, false).ok().unwrap();
        let b = open_master_key(&store, "ins_1", 1, true).ok().unwrap();
        assert_eq!(a.expose(), b.expose());
        assert!(
            store
                .entries
                .lock()
                .unwrap()
                .contains_key("master-key:v1:ins_1")
        );
    }

    #[test]
    fn unavailable_vault_never_creates_a_key() {
        for has_secrets in [false, true] {
            let store = FakeStore {
                get_err: Some(KeyStoreError::Unavailable),
                ..Default::default()
            };
            assert_eq!(
                open_master_key(&store, "ins_1", 1, has_secrets).err(),
                Some(VaultError::KeyringUnavailable)
            );
            assert_eq!(count(&store), 0);
        }
    }

    #[test]
    fn missing_entry_with_secrets_is_key_lost_and_writes_nothing() {
        let store = FakeStore::default();
        assert_eq!(
            open_master_key(&store, "ins_1", 1, true).err(),
            Some(VaultError::KeyLost)
        );
        assert_eq!(count(&store), 0);
    }

    #[test]
    fn wrong_size_entry_is_key_lost_and_not_overwritten() {
        let store = FakeStore::default();
        store
            .entries
            .lock()
            .unwrap()
            .insert("master-key:v1:ins_1".into(), vec![7; 5]);
        assert_eq!(
            open_master_key(&store, "ins_1", 1, false).err(),
            Some(VaultError::KeyLost)
        );
        assert_eq!(
            store.entries.lock().unwrap()["master-key:v1:ins_1"],
            vec![7; 5]
        );
    }

    #[test]
    fn failed_or_forgotten_write_is_unavailable() {
        let failing = FakeStore {
            set_err: Some(KeyStoreError::Unavailable),
            ..Default::default()
        };
        assert_eq!(
            open_master_key(&failing, "ins_1", 1, false).err(),
            Some(VaultError::KeyringUnavailable)
        );
        let forgetful = FakeStore {
            forget_writes: true,
            ..Default::default()
        };
        assert_eq!(
            open_master_key(&forgetful, "ins_1", 1, false).err(),
            Some(VaultError::KeyringUnavailable)
        );
    }

    #[test]
    fn initial_state_follows_every_rule() {
        use VaultStart::*;
        for (record, vault, secrets, want) in [
            (true, true, true, State(VaultState::Locked)),
            (true, false, false, State(VaultState::Locked)),
            (false, true, false, OpenOsKeyring),
            (false, true, true, OpenOsKeyring),
            (false, false, false, State(VaultState::NeedsPassword)),
            (false, false, true, State(VaultState::KeyringUnavailable)),
        ] {
            assert_eq!(
                initial_state(record, vault, secrets),
                want,
                "{record} {vault} {secrets}"
            );
        }
    }

    /// Real OS vault round trip. Needs an unlocked Secret Service or Credential
    /// Manager, so CI skips it: `cargo test -p oly-secrets -- --ignored`.
    #[test]
    #[ignore = "needs the OS vault"]
    fn os_keyring_round_trip() {
        let vault = OsKeyring::connect().expect("OS vault");
        let instance = format!("test-{}", std::process::id());
        let key = open_master_key(&vault, &instance, 1, false).ok().unwrap();
        let again = open_master_key(&vault, &instance, 1, true).ok().unwrap();
        assert_eq!(key.expose(), again.expose());
        let entry = vault.entry(&master_key_account(&instance, 1)).unwrap();
        entry.delete_credential().unwrap();
    }
}
