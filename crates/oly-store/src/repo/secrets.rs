//! `secrets`: envelopes produced by `oly-secrets` (ADR-08). This module never
//! sees a secret in clear and its types never print the nonce or ciphertext.

use rusqlite::{Connection, OptionalExtension, params};

/// An envelope to store; `id` is the `sec_…` the AAD was built with.
#[derive(Clone)]
pub struct NewSecret {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
    pub key_version: u32,
    /// Last 4 characters for display, never the value.
    pub fingerprint: String,
    /// D12: HMAC of key + origin under a master subkey; unique when set.
    pub dedup_mac: Option<String>,
}

#[derive(Clone)]
pub struct Secret {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
    pub key_version: u32,
    pub fingerprint: String,
    pub dedup_mac: Option<String>,
    pub created_at: String,
    pub rotated_at: Option<String>,
}

impl std::fmt::Debug for NewSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewSecret")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Secret")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

pub fn insert(conn: &Connection, s: &NewSecret) -> rusqlite::Result<()> {
    conn.execute(
        concat!(
            "INSERT INTO secrets (id, kind, label, nonce, ciphertext, key_version, fingerprint, dedup_mac, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ",
            now!(),
            ")"
        ),
        params![
            s.id,
            s.kind,
            s.label,
            s.nonce,
            s.ciphertext,
            s.key_version,
            s.fingerprint,
            s.dedup_mac
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> rusqlite::Result<Option<Secret>> {
    conn.query_row(
        "SELECT id, kind, label, nonce, ciphertext, key_version, fingerprint, dedup_mac, created_at, rotated_at
         FROM secrets WHERE id = ?1",
        [id],
        |r| {
            Ok(Secret {
                id: r.get(0)?,
                kind: r.get(1)?,
                label: r.get(2)?,
                nonce: r.get(3)?,
                ciphertext: r.get(4)?,
                key_version: r.get(5)?,
                fingerprint: r.get(6)?,
                dedup_mac: r.get(7)?,
                created_at: r.get(8)?,
                rotated_at: r.get(9)?,
            })
        },
    )
    .optional()
}

/// New envelope for the same `id` (re-pasted key, rotation); sets `rotated_at`.
/// `false` if the id does not exist.
pub fn replace(conn: &Connection, s: &NewSecret) -> rusqlite::Result<bool> {
    let n = conn.execute(
        concat!(
            "UPDATE secrets SET kind = ?2, label = ?3, nonce = ?4, ciphertext = ?5, key_version = ?6,
             fingerprint = ?7, dedup_mac = ?8, rotated_at = ",
            now!(),
            " WHERE id = ?1"
        ),
        params![
            s.id,
            s.kind,
            s.label,
            s.nonce,
            s.ciphertext,
            s.key_version,
            s.fingerprint,
            s.dedup_mac
        ],
    )?;
    Ok(n == 1)
}

pub fn delete(conn: &Connection, id: &str) -> rusqlite::Result<bool> {
    Ok(conn.execute("DELETE FROM secrets WHERE id = ?1", [id])? == 1)
}

/// Id of the secret with this MAC: the same key on the same origin (D12).
pub fn find_by_dedup_mac(conn: &Connection, mac: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT id FROM secrets WHERE dedup_mac = ?1", [mac], |r| {
        r.get(0)
    })
    .optional()
}

/// Whether any secret is stored.
pub fn any(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS (SELECT 1 FROM secrets)", [], |r| r.get(0))
}
