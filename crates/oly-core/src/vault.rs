//! Master key state (ADR-08, D-1, plan "Cofre na interface").

use std::sync::{Arc, RwLock};

use oly_domain::ApiError;
use oly_domain::events::{VaultState, VaultStatus};
use oly_secrets::{
    Envelope, KeyStore, MasterKey, MasterKeySource, OsKeyring, PasswordGate, PasswordRecord,
    SecretValue, VaultError, VaultStart, initial_state, open_master_key,
};
use oly_store::Store;
use rusqlite::OptionalExtension;

use crate::store_err;

/// `instance_meta` keys. shortcut: read and written here with plain SQL because
/// `oly_store::repo::instance` only has `id`; move to the store when it grows.
const META_PASSWORD: &str = "vault_password";
const META_KEY_VERSION: &str = "master_key_version";
pub(crate) const META_CATALOG_SEQ: &str = "catalog_max_applied_seq";

/// The open master key and what is derived from it.
pub struct Keys {
    pub master: MasterKey,
    pub envelope: Envelope,
    /// `secrets.key_version` of what this key seals.
    pub version: u32,
}

pub struct Vault {
    instance_id: String,
    store: Store,
    /// Ask the platform vault (`OsKeyring`), not a password.
    os_source: bool,
    /// `None` in password mode or while the OS vault does not connect.
    keystore: RwLock<Option<Arc<dyn KeyStore>>>,
    state: RwLock<(VaultStatus, Option<Arc<Keys>>)>,
    gate: RwLock<Option<Arc<PasswordGate>>>,
    /// One `set_password` or key creation at a time.
    busy: tokio::sync::Mutex<()>,
}

fn status(state: VaultState, source: &str) -> VaultStatus {
    VaultStatus {
        state,
        source: source.to_owned(),
    }
}

impl Vault {
    /// Picks the state at start with `oly_secrets::initial_state` (plan §1 b1):
    /// a saved password record means password mode; else the OS vault; with no
    /// OS vault, a password if nothing is sealed yet, else a retry. A locked or
    /// silent vault never gets a new key (req. 2). `File`/`Env`: `source_unsupported`.
    pub(crate) async fn open(
        store: Store,
        source: &MasterKeySource,
        keystore: Option<Arc<dyn KeyStore>>,
    ) -> Result<Self, ApiError> {
        source.ensure_supported().map_err(ApiError::from)?;
        let instance_id = store
            .read(oly_store::repo::instance::id)
            .await
            .map_err(store_err)?;
        let record = meta_get(&store, META_PASSWORD).await?;
        let os_source = *source == MasterKeySource::OsKeyring;
        let vault = Self {
            instance_id: instance_id.clone(),
            store,
            os_source,
            keystore: RwLock::new(None),
            state: RwLock::new((status(VaultState::NeedsPassword, "password"), None)),
            gate: RwLock::new(None),
            busy: tokio::sync::Mutex::new(()),
        };
        let ks = match (&record, os_source, keystore) {
            (None, true, Some(ks)) => Some(ks),
            (None, true, None) => connect_os().await,
            _ => None,
        };
        let has_secrets = vault.has_secrets().await?;
        match initial_state(record.is_some(), ks.is_some(), has_secrets) {
            VaultStart::OpenOsKeyring => {
                *vault.keystore.write().unwrap() = ks;
                vault.open_os_key().await?;
            }
            VaultStart::State(VaultState::Locked) => {
                match record.as_deref().and_then(PasswordRecord::parse) {
                    Some(record) => {
                        *vault.gate.write().unwrap() = Some(PasswordGate::new(instance_id, record));
                        vault.set(status(VaultState::Locked, "password"), None);
                    }
                    None => vault.set(status(VaultState::KeyLost, "password"), None),
                }
            }
            VaultStart::State(VaultState::NeedsPassword) => {}
            VaultStart::State(state) => vault.set(status(state, "os_keyring"), None),
        }
        Ok(vault)
    }

    pub fn instance_id(&self) -> &str {
        &self.instance_id
    }

    pub fn status(&self) -> VaultStatus {
        self.state.read().unwrap().0.clone()
    }

    /// `vault.status`: in `keyring_unavailable`, tries the OS vault again ("Tentar de novo").
    pub(crate) async fn refresh(&self) -> Result<VaultStatus, ApiError> {
        if self.status().state == VaultState::KeyringUnavailable && self.os_source {
            let _one = self.busy.lock().await;
            if self.status().state == VaultState::KeyringUnavailable {
                if self.keystore.read().unwrap().is_none() {
                    let ks = connect_os().await;
                    *self.keystore.write().unwrap() = ks;
                }
                self.open_os_key().await?;
            }
        }
        Ok(self.status())
    }

    /// The key to open stored secrets; `vault_locked` or `key_lost` otherwise.
    pub fn keys(&self) -> Result<Arc<Keys>, ApiError> {
        let s = self.state.read().unwrap();
        match (&s.1, s.0.state) {
            (Some(k), _) => Ok(k.clone()),
            (None, VaultState::KeyLost) => Err(VaultError::KeyLost.into()),
            _ => Err(VaultError::Locked.into()),
        }
    }

    /// The key to seal a new secret. After `key_lost` with an OS vault, makes a
    /// key under the next `key_version` (one entry per version, req. 4): the old
    /// rows stay as they are and their providers stay `key_lost` until re-pasted.
    pub(crate) async fn keys_for_write(&self) -> Result<(Arc<Keys>, bool), ApiError> {
        if let Ok(k) = self.keys() {
            return Ok((k, false));
        }
        let ks = self.keystore.read().unwrap().clone();
        let (Some(ks), VaultState::KeyLost) = (ks, self.status().state) else {
            return self.keys().map(|k| (k, false));
        };
        let _one = self.busy.lock().await;
        if let Ok(k) = self.keys() {
            return Ok((k, false));
        }
        let version = self.key_version().await? + 1;
        let id = self.instance_id.clone();
        let opened =
            tokio::task::spawn_blocking(move || open_master_key(&*ks, &id, version, false))
                .await
                .map_err(|_| ApiError::new("internal"))?;
        match opened {
            Ok(master) => {
                meta_set(&self.store, META_KEY_VERSION, &version.to_string()).await?;
                self.unlocked(master, version, "os_keyring");
                Ok((self.keys()?, true))
            }
            Err(e) => {
                let state = e.vault_state().unwrap_or(VaultState::KeyringUnavailable);
                self.set(status(state, "os_keyring"), None);
                self.keys().map(|k| (k, false))
            }
        }
    }

    /// `vault.unlock`. `Ok(true)` when this call unlocked it.
    pub(crate) async fn unlock(&self, password: SecretValue) -> Result<bool, ApiError> {
        if self.status().state != VaultState::Locked {
            return match self.status().state {
                VaultState::Unlocked => Ok(false),
                _ => Err(VaultError::WrongState.into()),
            };
        }
        let gate = self.gate.read().unwrap().clone();
        let gate = gate.ok_or_else(|| ApiError::from(VaultError::WrongState))?;
        let master = gate.unlock(password).await.map_err(ApiError::from)?;
        let version = self.key_version().await?;
        self.unlocked(master, version, "password");
        Ok(true)
    }

    /// `vault.set_password`: only in `needs_password`.
    pub(crate) async fn set_password(&self, password: SecretValue) -> Result<(), ApiError> {
        let _one = self.busy.lock().await;
        let state = self.status().state;
        let id = self.instance_id.clone();
        // Argon2id (64 MiB, t=3) off the runtime workers, one at a time (`busy`);
        // outside `needs_password` it refuses with `vault_wrong_state`.
        let (record, master) =
            tokio::task::spawn_blocking(move || PasswordRecord::create(state, &id, &password))
                .await
                .map_err(|_| ApiError::new("internal"))?
                .map_err(ApiError::from)?;
        meta_set(&self.store, META_PASSWORD, &record.encode()).await?;
        let version = self.key_version().await?;
        *self.gate.write().unwrap() = Some(PasswordGate::new(self.instance_id.clone(), record));
        self.unlocked(master, version, "password");
        Ok(())
    }

    async fn open_os_key(&self) -> Result<(), ApiError> {
        let ks = self.keystore.read().unwrap().clone();
        let Some(ks) = ks else {
            return Ok(());
        };
        let has_secrets = self.has_secrets().await?;
        let version = self.key_version().await?;
        let id = self.instance_id.clone();
        let opened =
            tokio::task::spawn_blocking(move || open_master_key(&*ks, &id, version, has_secrets))
                .await
                .map_err(|_| ApiError::new("internal"))?;
        match opened {
            Ok(master) => self.unlocked(master, version, "os_keyring"),
            Err(e) => {
                let state = e.vault_state().unwrap_or(VaultState::KeyringUnavailable);
                self.set(status(state, "os_keyring"), None);
            }
        }
        Ok(())
    }

    async fn has_secrets(&self) -> Result<bool, ApiError> {
        self.store
            .read(|c| c.query_row("SELECT EXISTS (SELECT 1 FROM secrets)", [], |r| r.get(0)))
            .await
            .map_err(store_err)
    }

    async fn key_version(&self) -> Result<u32, ApiError> {
        Ok(meta_get(&self.store, META_KEY_VERSION)
            .await?
            .and_then(|v| v.parse().ok())
            .unwrap_or(1))
    }

    fn unlocked(&self, master: MasterKey, version: u32, source: &str) {
        let keys = Keys {
            envelope: Envelope::new(&master),
            master,
            version,
        };
        self.set(status(VaultState::Unlocked, source), Some(Arc::new(keys)));
    }

    fn set(&self, s: VaultStatus, keys: Option<Arc<Keys>>) {
        *self.state.write().unwrap() = (s, keys);
    }
}

/// The platform vault, or `None` when there is none (no Secret Service, D-1).
async fn connect_os() -> Option<Arc<dyn KeyStore>> {
    tokio::task::spawn_blocking(OsKeyring::connect)
        .await
        .ok()
        .and_then(Result::ok)
        .map(|k| Arc::new(k) as Arc<dyn KeyStore>)
}

pub(crate) async fn meta_get(store: &Store, key: &'static str) -> Result<Option<String>, ApiError> {
    store
        .read(move |c| {
            c.query_row(
                "SELECT value FROM instance_meta WHERE key = ?1",
                [key],
                |r| r.get(0),
            )
            .optional()
        })
        .await
        .map_err(store_err)
}

pub(crate) async fn meta_set(
    store: &Store,
    key: &'static str,
    value: &str,
) -> Result<(), ApiError> {
    let value = value.to_owned();
    store
        .write(move |tx| {
            tx.execute(
                "INSERT INTO instance_meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [key, value.as_str()],
            )
            .map(drop)
        })
        .await
        .map_err(store_err)
}

impl Vault {
    fn anchor_account(&self) -> String {
        format!("audit-anchor:{}", self.instance_id)
    }

    /// `(seq, hash)` of the audit head kept in the OS vault (A-21), outside the
    /// database. `None` without an OS vault (password mode) or before the first save.
    pub(crate) async fn audit_anchor(&self) -> Option<(u32, String)> {
        let ks = self.keystore.read().unwrap().clone()?;
        let account = self.anchor_account();
        let raw = tokio::task::spawn_blocking(move || ks.get(&account).ok())
            .await
            .ok()
            .flatten()?;
        let text = String::from_utf8(raw.to_vec()).ok()?;
        let (seq, hash) = text.split_once(':')?;
        Some((seq.parse().ok()?, hash.to_owned()))
    }

    /// Saves the audit head in the OS vault; without one, nothing happens.
    pub(crate) async fn set_audit_anchor(&self, seq: u32, hash: &str) {
        let Some(ks) = self.keystore.read().unwrap().clone() else {
            return;
        };
        let account = self.anchor_account();
        let value = format!("{seq}:{hash}");
        let saved = tokio::task::spawn_blocking(move || ks.set(&account, value.as_bytes())).await;
        if !matches!(saved, Ok(Ok(()))) {
            tracing::warn!("audit anchor not saved in the OS vault");
        }
    }
}
