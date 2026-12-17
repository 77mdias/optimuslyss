//! Password mode (D-1, req. 3): desktop without an OS vault. A random master
//! key is wrapped with a KEK from Argon2id; the password is never stored and
//! the master key never touches a file.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD as B64;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use oly_domain::events::VaultState;
use zeroize::Zeroizing;

use crate::envelope::SecretValue;
use crate::error::VaultError;
use crate::key::MasterKey;

/// Shortest password `vault.set_password` accepts (characters).
pub const MIN_PASSWORD_CHARS: usize = 12;

/// Argon2id cost of new records: 64 MiB, 3 passes, 1 lane (req. 3).
const M_KIB: u32 = 64 * 1024;
const T: u32 = 3;
const P: u32 = 1;

const VERIFIER: &[u8] = b"oly-password-verifier-v1";

/// What `instance_meta` keeps for password mode: Argon2id parameters, salt,
/// a verifier (a fixed value sealed with the KEK, tells "wrong password" from
/// a damaged record) and the wrapped master key. Not secret without the password.
#[derive(Clone, PartialEq, Eq)]
pub struct PasswordRecord {
    m_kib: u32,
    t: u32,
    p: u32,
    salt: [u8; 16],
    verifier: Wrapped,
    wrapped_key: Wrapped,
}

#[derive(Clone, PartialEq, Eq)]
struct Wrapped {
    nonce: [u8; 24],
    ciphertext: Vec<u8>,
}

impl std::fmt::Debug for PasswordRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PasswordRecord")
    }
}

impl PasswordRecord {
    /// `vault.set_password`: makes a new master key wrapped under `password`.
    /// Only in `NeedsPassword` (`WrongState` otherwise: a new key would orphan
    /// the secrets sealed under the current one).
    ///
    /// Blocking (Argon2id, 64 MiB): run it in `spawn_blocking`, and one at a
    /// time (the caller holds the vault lock), never on a runtime worker.
    pub fn create(
        state: VaultState,
        instance_id: &str,
        password: &SecretValue,
    ) -> Result<(Self, MasterKey), VaultError> {
        if state != VaultState::NeedsPassword {
            return Err(VaultError::WrongState);
        }
        Self::create_with(instance_id, password, M_KIB, T, P)
    }

    fn create_with(
        instance_id: &str,
        password: &SecretValue,
        m_kib: u32,
        t: u32,
        p: u32,
    ) -> Result<(Self, MasterKey), VaultError> {
        if password.expose().chars().count() < MIN_PASSWORD_CHARS {
            return Err(VaultError::WeakPassword);
        }
        let mut salt = [0u8; 16];
        getrandom::fill(&mut salt).map_err(|_| VaultError::Internal)?;
        let key = MasterKey::generate().map_err(|_| VaultError::Internal)?;
        let kek = kek(password, &salt, m_kib, t, p)?;
        let record = Self {
            m_kib,
            t,
            p,
            salt,
            verifier: wrap(&kek, instance_id, "verifier", VERIFIER)?,
            wrapped_key: wrap(&kek, instance_id, "master-key", key.expose())?,
        };
        Ok((record, key))
    }

    /// Opens the master key. Blocking (Argon2id): prefer [`PasswordGate`].
    /// `WrongPassword` carries no wait here; the gate adds it.
    pub fn unlock(
        &self,
        instance_id: &str,
        password: &SecretValue,
    ) -> Result<MasterKey, VaultError> {
        let kek = kek(password, &self.salt, self.m_kib, self.t, self.p)?;
        let verifier = unwrap(&kek, instance_id, "verifier", &self.verifier).ok_or(
            VaultError::WrongPassword {
                retry_after_seconds: 0,
            },
        )?;
        if verifier.as_slice() != VERIFIER {
            return Err(VaultError::KeyLost);
        }
        // Right password but the key does not open: the record is damaged.
        let bytes = unwrap(&kek, instance_id, "master-key", &self.wrapped_key)
            .ok_or(VaultError::KeyLost)?;
        let arr: &[u8; 32] = bytes
            .as_slice()
            .try_into()
            .map_err(|_| VaultError::KeyLost)?;
        Ok(MasterKey::from_bytes(arr))
    }

    /// `argon2id$v1$<m>$<t>$<p>$<salt>$<verifier nonce>$<verifier>$<key nonce>$<key>`, base64 without padding.
    pub fn encode(&self) -> String {
        format!(
            "argon2id$v1${}${}${}${}${}${}${}${}",
            self.m_kib,
            self.t,
            self.p,
            B64.encode(self.salt),
            B64.encode(self.verifier.nonce),
            B64.encode(&self.verifier.ciphertext),
            B64.encode(self.wrapped_key.nonce),
            B64.encode(&self.wrapped_key.ciphertext),
        )
    }

    /// `None` for anything that is not a record written by [`Self::encode`].
    pub fn parse(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.split('$').collect();
        let ["argon2id", "v1", m, t, p, salt, vn, vc, kn, kc] = parts.as_slice() else {
            return None;
        };
        Some(Self {
            m_kib: m.parse().ok()?,
            t: t.parse().ok()?,
            p: p.parse().ok()?,
            salt: arr(salt)?,
            verifier: Wrapped {
                nonce: arr(vn)?,
                ciphertext: B64.decode(vc).ok()?,
            },
            wrapped_key: Wrapped {
                nonce: arr(kn)?,
                ciphertext: B64.decode(kc).ok()?,
            },
        })
    }
}

fn arr<const N: usize>(s: &str) -> Option<[u8; N]> {
    B64.decode(s).ok()?.try_into().ok()
}

fn kek(
    password: &SecretValue,
    salt: &[u8],
    m_kib: u32,
    t: u32,
    p: u32,
) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    // A stored record with absurd costs is refused instead of exhausting memory.
    if m_kib > 1024 * 1024 || t > 16 || p > 8 {
        return Err(VaultError::KeyLost);
    }
    let params = Params::new(m_kib, t, p, Some(32)).map_err(|_| VaultError::KeyLost)?;
    let mut out = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.expose().as_bytes(), salt, out.as_mut())
        .map_err(|_| VaultError::Internal)?;
    Ok(out)
}

fn aad(instance_id: &str, purpose: &str) -> Vec<u8> {
    format!("oly-pw-v1\0{instance_id}\0{purpose}").into_bytes()
}

fn wrap(
    kek: &[u8; 32],
    instance_id: &str,
    purpose: &str,
    msg: &[u8],
) -> Result<Wrapped, VaultError> {
    let mut nonce = [0u8; 24];
    getrandom::fill(&mut nonce).map_err(|_| VaultError::Internal)?;
    let aad = aad(instance_id, purpose);
    let ciphertext = XChaCha20Poly1305::new_from_slice(kek)
        .expect("32-byte key")
        .encrypt(&XNonce::from(nonce), Payload { msg, aad: &aad })
        .map_err(|_| VaultError::Internal)?;
    Ok(Wrapped { nonce, ciphertext })
}

fn unwrap(
    kek: &[u8; 32],
    instance_id: &str,
    purpose: &str,
    w: &Wrapped,
) -> Option<Zeroizing<Vec<u8>>> {
    let aad = aad(instance_id, purpose);
    XChaCha20Poly1305::new_from_slice(kek)
        .expect("32-byte key")
        .decrypt(
            &XNonce::from(w.nonce),
            Payload {
                msg: &w.ciphertext,
                aad: &aad,
            },
        )
        .ok()
        .map(Zeroizing::new)
}

/// Runs `vault.unlock` for one instance: one Argon2id at a time, in
/// `spawn_blocking`, never on a runtime worker; after a wrong password the
/// wait doubles (1 s, 2 s, 4 s… up to 60 s) and attempts during the wait are
/// refused at once, without sleeping and without running Argon2id.
///
/// The wait lives in memory only: restarting the app resets it (the Argon2id
/// cost still bounds guessing).
pub struct PasswordGate {
    instance_id: String,
    record: PasswordRecord,
    backoff: Mutex<Backoff>,
    /// Serialises the Argon2id runs: a queued attempt checks the wait again.
    running: tokio::sync::Mutex<()>,
}

impl PasswordGate {
    pub fn new(instance_id: String, record: PasswordRecord) -> Arc<Self> {
        Arc::new(Self {
            instance_id,
            record,
            backoff: Mutex::new(Backoff::default()),
            running: tokio::sync::Mutex::new(()),
        })
    }

    /// The attempt runs in its own task, started by this call: dropping the
    /// returned future (a cancelled command) neither frees the lock early nor
    /// skips counting a wrong password. Call it inside a tokio runtime.
    pub fn unlock(
        self: &Arc<Self>,
        password: SecretValue,
    ) -> impl Future<Output = Result<MasterKey, VaultError>> + Send + 'static {
        let gate = Arc::clone(self);
        let task = tokio::spawn(async move { gate.attempt(password).await });
        async move { task.await.map_err(|_| VaultError::Internal)? }
    }

    async fn attempt(&self, password: SecretValue) -> Result<MasterKey, VaultError> {
        let _one_at_a_time = self.running.lock().await;
        if let Some(wait) = self.backoff.lock().unwrap().remaining(Instant::now()) {
            return Err(VaultError::WrongPassword {
                retry_after_seconds: ceil_secs(wait),
            });
        }
        let record = self.record.clone();
        let instance_id = self.instance_id.clone();
        let result = tokio::task::spawn_blocking(move || record.unlock(&instance_id, &password))
            .await
            .map_err(|_| VaultError::Internal)?;
        let mut backoff = self.backoff.lock().unwrap();
        match result {
            Err(VaultError::WrongPassword { .. }) => {
                let wait = backoff.fail(Instant::now());
                Err(VaultError::WrongPassword {
                    retry_after_seconds: ceil_secs(wait),
                })
            }
            Ok(key) => {
                *backoff = Backoff::default();
                Ok(key)
            }
            other => other,
        }
    }
}

fn ceil_secs(d: Duration) -> u32 {
    u32::try_from(d.as_millis().div_ceil(1000)).unwrap_or(u32::MAX)
}

#[derive(Default)]
struct Backoff {
    failures: u32,
    until: Option<Instant>,
}

impl Backoff {
    const MAX: Duration = Duration::from_secs(60);

    fn remaining(&self, now: Instant) -> Option<Duration> {
        self.until
            .and_then(|u| u.checked_duration_since(now))
            .filter(|d| !d.is_zero())
    }

    /// Records a failure and returns the wait: 1 s × 2ⁿ, capped at 60 s.
    fn fail(&mut self, now: Instant) -> Duration {
        let wait = Duration::from_secs(1u64 << self.failures.min(6)).min(Self::MAX);
        self.failures = self.failures.saturating_add(1);
        self.until = Some(now + wait);
        wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pw(s: &str) -> SecretValue {
        SecretValue::new(s.into())
    }

    /// Low cost so debug tests stay fast; production cost is checked apart.
    fn record(password: &str) -> (PasswordRecord, MasterKey) {
        PasswordRecord::create_with("ins_1", &pw(password), 8, 1, 1).unwrap()
    }

    #[test]
    fn production_cost_is_the_required_one() {
        assert_eq!((M_KIB, T, P), (65_536, 3, 1));
    }

    #[test]
    fn right_password_opens_the_same_key() {
        let (rec, key) = record("correct horse battery");
        let again = PasswordRecord::parse(&rec.encode()).unwrap();
        assert!(again == rec);
        let opened = again.unlock("ins_1", &pw("correct horse battery")).unwrap();
        assert_eq!(opened.expose(), key.expose());
    }

    #[test]
    fn wrong_password_is_told_apart_from_a_damaged_record() {
        let (rec, _) = record("correct horse battery");
        assert!(matches!(
            rec.unlock("ins_1", &pw("wrong horse battery")),
            Err(VaultError::WrongPassword { .. })
        ));
        // Other instance: the verifier is bound to the instance id.
        assert!(matches!(
            rec.unlock("ins_2", &pw("correct horse battery")),
            Err(VaultError::WrongPassword { .. })
        ));
        let mut damaged = rec.clone();
        damaged.wrapped_key.ciphertext[0] ^= 1;
        assert!(matches!(
            damaged.unlock("ins_1", &pw("correct horse battery")),
            Err(VaultError::KeyLost)
        ));
    }

    #[test]
    fn create_only_when_a_password_is_needed() {
        for state in [
            VaultState::Unlocked,
            VaultState::Locked,
            VaultState::KeyringUnavailable,
            VaultState::KeyLost,
        ] {
            assert!(matches!(
                PasswordRecord::create(state, "ins_1", &pw("correct horse battery")),
                Err(VaultError::WrongState)
            ));
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cancelled_attempt_still_counts_and_holds_the_lock() {
        // Costlier record so the attempt is still running when it is dropped.
        let (rec, _) =
            PasswordRecord::create_with("ins_1", &pw("correct horse battery"), 8 * 1024, 2, 1)
                .unwrap();
        let gate = PasswordGate::new("ins_1".into(), rec);
        drop(gate.unlock(pw("wrong horse battery")));
        let t = Instant::now();
        while gate.backoff.lock().unwrap().failures == 0 {
            assert!(
                t.elapsed() < Duration::from_secs(30),
                "failure never counted"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(
            gate.unlock(pw("correct horse battery")).await,
            Err(VaultError::WrongPassword { .. })
        ));
    }

    #[test]
    fn short_password_is_weak() {
        assert!(matches!(
            PasswordRecord::create_with("ins_1", &pw("elevenchars"), 8, 1, 1),
            Err(VaultError::WeakPassword)
        ));
        // Counted in characters, not bytes.
        assert!(PasswordRecord::create_with("ins_1", &pw("ááááááááááá"), 8, 1, 1).is_err());
    }

    #[test]
    fn parse_refuses_garbage_and_absurd_costs() {
        assert!(PasswordRecord::parse("").is_none());
        assert!(PasswordRecord::parse("argon2id$v2$1$1$1$a$b$c$d$e").is_none());
        let (rec, _) = record("correct horse battery");
        let greedy = rec.encode().replacen("$8$", "$99999999$", 1);
        let greedy = PasswordRecord::parse(&greedy).unwrap();
        assert!(matches!(
            greedy.unlock("ins_1", &pw("correct horse battery")),
            Err(VaultError::KeyLost)
        ));
    }

    #[test]
    fn backoff_doubles_up_to_a_minute() {
        let mut b = Backoff::default();
        let now = Instant::now();
        let waits: Vec<u64> = (0..9).map(|_| b.fail(now).as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
        assert!(b.remaining(now + Duration::from_secs(61)).is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn gate_refuses_during_the_wait_and_resets_on_success() {
        let (rec, key) = record("correct horse battery");
        let gate = PasswordGate::new("ins_1".into(), rec);
        let first = gate.unlock(pw("wrong horse battery")).await;
        assert!(matches!(
            first,
            Err(VaultError::WrongPassword {
                retry_after_seconds: 1
            })
        ));
        // Inside the wait: refused at once, even with the right password.
        let t = Instant::now();
        let second = gate.unlock(pw("correct horse battery")).await;
        assert!(matches!(second, Err(VaultError::WrongPassword { .. })));
        assert!(t.elapsed() < Duration::from_millis(500));
        std::thread::sleep(Duration::from_millis(1100));
        let opened = gate.unlock(pw("correct horse battery")).await.unwrap();
        assert_eq!(opened.expose(), key.expose());
        assert_eq!(gate.backoff.lock().unwrap().failures, 0);
    }
}
