//! Envelope encryption of the stored secrets (SRS ADR-08, S-05, D-2, D12).

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use secrecy::{ExposeSecret, SecretString};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::key::MasterKey;

/// A plaintext secret (API key, token). No `Debug`, `Display`, `Clone` or
/// `Serialize` (req. 6); zeroed on drop.
pub struct SecretValue(SecretString);

impl SecretValue {
    pub fn new(value: String) -> Self {
        Self(SecretString::from(value))
    }

    /// The value, for the one place that needs it (the request header).
    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }
}

/// What a sealed secret is bound to (req. 5). Changing any field makes
/// [`Envelope::open`] fail: a ciphertext copied to another row, kind,
/// instance or origin is useless (D-2).
#[derive(Debug, Clone, Copy)]
pub struct SecretAad<'a> {
    pub instance_id: &'a str,
    pub secret_id: &'a str,
    /// `secrets.kind`, e.g. `api_key`.
    pub kind: &'a str,
    pub key_version: u32,
    /// `scheme://host:port` with the port always written, e.g.
    /// `https://api.anthropic.com:443`. The caller builds it the same way at
    /// seal and open time, or the key will not open.
    pub bound_origin: &'a str,
}

impl SecretAad<'_> {
    /// `"oly-sec-v1" ‖ instance_id ‖ secret_id ‖ kind ‖ key_version ‖ bound_origin`,
    /// every field prefixed by its length (u32 big endian).
    fn encode(&self) -> Vec<u8> {
        let version = self.key_version.to_be_bytes();
        let mut out = Vec::new();
        for field in [
            b"oly-sec-v1".as_slice(),
            self.instance_id.as_bytes(),
            self.secret_id.as_bytes(),
            self.kind.as_bytes(),
            &version,
            self.bound_origin.as_bytes(),
        ] {
            push_field(&mut out, field);
        }
        out
    }
}

fn push_field(out: &mut Vec<u8>, field: &[u8]) {
    let len = u32::try_from(field.len()).expect("AAD field under 4 GiB");
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(field);
}

/// `secrets.nonce` and `secrets.ciphertext` of one row. Not secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub nonce: [u8; 24],
    pub ciphertext: Vec<u8>,
}

/// Sealing failed (no randomness) or opening failed (wrong key, wrong AAD,
/// tampered row). Says nothing else on purpose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvelopeError {
    Random,
    Open,
}

impl std::fmt::Display for EnvelopeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Random => "no randomness for the nonce",
            Self::Open => "secret did not open",
        })
    }
}

impl std::error::Error for EnvelopeError {}

/// XChaCha20-Poly1305 with a key derived from the master key by HKDF-SHA256
/// (`info = "oly/secrets/v1"`); a fresh random 192-bit nonce per seal (S-05).
pub struct Envelope {
    cipher: XChaCha20Poly1305,
}

impl Envelope {
    pub fn new(master: &MasterKey) -> Self {
        let key = derive(master, b"oly/secrets/v1");
        Self {
            cipher: XChaCha20Poly1305::new_from_slice(key.as_ref()).expect("32-byte key"),
        }
    }

    pub fn seal(&self, aad: &SecretAad<'_>, value: &SecretValue) -> Result<Sealed, EnvelopeError> {
        let mut nonce = [0u8; 24];
        getrandom::fill(&mut nonce).map_err(|_| EnvelopeError::Random)?;
        Ok(self.seal_with_nonce(aad, value, nonce))
    }

    fn seal_with_nonce(&self, aad: &SecretAad<'_>, value: &SecretValue, nonce: [u8; 24]) -> Sealed {
        let aad = aad.encode();
        let payload = Payload {
            msg: value.expose().as_bytes(),
            aad: &aad,
        };
        let ciphertext = self
            .cipher
            .encrypt(&XNonce::from(nonce), payload)
            .expect("XChaCha20-Poly1305 seals any length under 256 GiB");
        Sealed { nonce, ciphertext }
    }

    pub fn open(&self, aad: &SecretAad<'_>, sealed: &Sealed) -> Result<SecretValue, EnvelopeError> {
        let aad = aad.encode();
        let payload = Payload {
            msg: &sealed.ciphertext,
            aad: &aad,
        };
        let plain = Zeroizing::new(
            self.cipher
                .decrypt(&XNonce::from(sealed.nonce), payload)
                .map_err(|_| EnvelopeError::Open)?,
        );
        let text = std::str::from_utf8(&plain).map_err(|_| EnvelopeError::Open)?;
        Ok(SecretValue::new(text.to_owned()))
    }
}

/// `secrets.dedup_mac` (D12): hex HMAC-SHA256 of `origin ‖ value` (length
/// prefixed) under a subkey of the master key (HKDF, `info = "dedup-v1"`).
/// Finds a duplicate key without opening any row; after `key_lost` the master
/// key differs, so old MACs never match (no false positive).
pub fn dedup_mac(master: &MasterKey, origin: &str, value: &SecretValue) -> String {
    let key = derive(master, b"dedup-v1");
    let mut mac =
        <Hmac<Sha256> as KeyInit>::new_from_slice(key.as_ref()).expect("HMAC takes any key length");
    let mut msg = Zeroizing::new(Vec::new());
    push_field(&mut msg, origin.as_bytes());
    push_field(&mut msg, value.expose().as_bytes());
    mac.update(&msg);
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Key of the audit chain's HMAC (A-21): HKDF of the master key with
/// `info = "oly/audit/v1"`, the same subkey function as the envelope (D12).
pub fn audit_key(master: &MasterKey) -> Zeroizing<[u8; 32]> {
    derive(master, b"oly/audit/v1")
}

pub(crate) fn derive(master: &MasterKey, info: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut out = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(None, master.expose())
        .expand(info, out.as_mut())
        .expect("32 bytes is a valid HKDF-SHA256 length");
    out
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    const AAD: SecretAad<'static> = SecretAad {
        instance_id: "ins_1",
        secret_id: "sec_1",
        kind: "api_key",
        key_version: 1,
        bound_origin: "https://api.anthropic.com:443",
    };

    fn key(byte: u8) -> MasterKey {
        MasterKey::from_bytes(&[byte; 32])
    }

    fn canary() -> SecretValue {
        SecretValue::new("sk-ant-api03-CANARY-not-a-real-key-0000".into())
    }

    #[test]
    fn round_trip() {
        let env = Envelope::new(&key(1));
        let sealed = env.seal(&AAD, &canary()).unwrap();
        assert_eq!(env.open(&AAD, &sealed).unwrap().expose(), canary().expose());
    }

    #[test]
    fn every_aad_field_and_the_key_bind_the_secret() {
        let env = Envelope::new(&key(1));
        let sealed = env.seal(&AAD, &canary()).unwrap();
        let changed = [
            SecretAad {
                instance_id: "ins_2",
                ..AAD
            },
            SecretAad {
                secret_id: "sec_2",
                ..AAD
            },
            SecretAad {
                kind: "bot_token",
                ..AAD
            },
            SecretAad {
                key_version: 2,
                ..AAD
            },
            SecretAad {
                bound_origin: "https://evil.example:443",
                ..AAD
            },
            // Length prefixes: moving bytes between fields changes the AAD.
            SecretAad {
                instance_id: "ins_1sec_1",
                secret_id: "",
                ..AAD
            },
        ];
        for aad in changed {
            assert_eq!(env.open(&aad, &sealed).err(), Some(EnvelopeError::Open));
        }
        assert!(Envelope::new(&key(2)).open(&AAD, &sealed).is_err());
        let mut tampered = sealed.clone();
        tampered.ciphertext[0] ^= 1;
        assert!(env.open(&AAD, &tampered).is_err());
    }

    #[test]
    fn nonces_never_repeat() {
        let env = Envelope::new(&key(1));
        let value = canary();
        let nonces: HashSet<[u8; 24]> = (0..10_000)
            .map(|_| env.seal(&AAD, &value).unwrap().nonce)
            .collect();
        assert_eq!(nonces.len(), 10_000);
    }

    /// Fixed vector of format v1: a change in the KDF, AAD layout or cipher
    /// breaks every stored secret, so it must break this test first.
    #[test]
    fn format_v1_vector() {
        let env = Envelope::new(&key(7));
        let sealed = env.seal_with_nonce(&AAD, &SecretValue::new("sk-test-vector".into()), [9; 24]);
        let hex: String = sealed
            .ciphertext
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(hex, V1_VECTOR);
        assert_eq!(env.open(&AAD, &sealed).unwrap().expose(), "sk-test-vector");
    }

    const V1_VECTOR: &str = "ccfc5cfca42307d4eb2fd8da089e6bf3e7777bf1eb6e950cc3e43a3c8d72";

    #[test]
    fn dedup_mac_depends_on_key_origin_and_value() {
        let a = dedup_mac(&key(1), "https://api.openai.com:443", &canary());
        assert_eq!(a.len(), 64);
        assert_eq!(
            a,
            dedup_mac(&key(1), "https://api.openai.com:443", &canary())
        );
        assert_ne!(
            a,
            dedup_mac(&key(2), "https://api.openai.com:443", &canary())
        );
        assert_ne!(
            a,
            dedup_mac(&key(1), "https://openrouter.ai:443", &canary())
        );
        assert_ne!(
            a,
            dedup_mac(
                &key(1),
                "https://api.openai.com:443",
                &SecretValue::new("sk-other-0000000".into())
            )
        );
        assert!(!a.contains("CANARY"));
    }
}
