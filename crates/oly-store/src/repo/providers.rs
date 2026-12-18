//! `providers`.

use oly_domain::{Billing, ProviderKind, ProviderStatus, Vendor};
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{from_json, from_text, to_json, to_text};

#[derive(Debug, Clone, PartialEq)]
pub struct NewProvider {
    pub id: String,
    pub kind: ProviderKind,
    pub vendor: Vendor,
    pub billing: Billing,
    pub label: String,
    pub base_url: Option<String>,
    pub secret_id: Option<String>,
    pub status: ProviderStatus,
    /// Already redacted.
    pub status_detail: Option<String>,
    pub config: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Provider {
    pub id: String,
    pub kind: ProviderKind,
    pub vendor: Vendor,
    pub billing: Billing,
    pub label: String,
    pub base_url: Option<String>,
    pub secret_id: Option<String>,
    pub status: ProviderStatus,
    pub status_detail: Option<String>,
    pub config: serde_json::Value,
    pub created_at: String,
    pub updated_at: String,
}

const COLUMNS: &str = "SELECT id, kind, vendor, billing, label, base_url, secret_id, status, status_detail, config, created_at, updated_at FROM providers";

fn row(r: &Row) -> rusqlite::Result<Provider> {
    Ok(Provider {
        id: r.get(0)?,
        kind: from_text(1, r.get(1)?)?,
        vendor: from_text(2, r.get(2)?)?,
        billing: from_text(3, r.get(3)?)?,
        label: r.get(4)?,
        base_url: r.get(5)?,
        secret_id: r.get(6)?,
        status: from_text(7, r.get(7)?)?,
        status_detail: r.get(8)?,
        config: from_json(9, &r.get::<_, String>(9)?)?,
        created_at: r.get(10)?,
        updated_at: r.get(11)?,
    })
}

pub fn insert(conn: &Connection, p: &NewProvider) -> rusqlite::Result<()> {
    conn.execute(
        concat!(
            "INSERT INTO providers (id, kind, vendor, billing, label, base_url, secret_id, status, status_detail, config, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ",
            now!(),
            ", ",
            now!(),
            ")"
        ),
        params![
            p.id,
            to_text(&p.kind),
            to_text(&p.vendor),
            to_text(&p.billing),
            p.label,
            p.base_url,
            p.secret_id,
            to_text(&p.status),
            p.status_detail,
            to_json(&p.config)?,
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> rusqlite::Result<Option<Provider>> {
    conn.prepare_cached(&[COLUMNS, " WHERE id = ?1"].concat())?
        .query_row([id], row)
        .optional()
}

/// Oldest first.
pub fn list(conn: &Connection) -> rusqlite::Result<Vec<Provider>> {
    conn.prepare_cached(&[COLUMNS, " ORDER BY created_at, id"].concat())?
        .query_map([], row)?
        .collect()
}

/// `detail` must already be redacted. `false` if the id does not exist.
pub fn set_status(
    conn: &Connection,
    id: &str,
    status: ProviderStatus,
    detail: Option<&str>,
) -> rusqlite::Result<bool> {
    let n = conn.execute(
        concat!(
            "UPDATE providers SET status = ?2, status_detail = ?3, updated_at = ",
            now!(),
            " WHERE id = ?1"
        ),
        params![id, to_text(&status), detail],
    )?;
    Ok(n == 1)
}

/// Deletes the provider and its secret; usage rows stay (CUS-01). Call it in a
/// write so both go in one transaction. `false` if the id does not exist.
pub fn delete(conn: &Connection, id: &str) -> rusqlite::Result<bool> {
    let secret: Option<Option<String>> = conn
        .query_row("SELECT secret_id FROM providers WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    let Some(secret) = secret else {
        return Ok(false);
    };
    conn.execute("DELETE FROM providers WHERE id = ?1", [id])?;
    if let Some(s) = secret {
        super::secrets::delete(conn, &s)?;
    }
    Ok(true)
}

/// Merges `patch` into `config` (`json_patch`, RFC 7396). `false` if the id does not exist.
pub fn merge_config(
    conn: &Connection,
    id: &str,
    patch: &serde_json::Value,
) -> rusqlite::Result<bool> {
    Ok(conn.execute(
        "UPDATE providers SET config = json_patch(config, ?2) WHERE id = ?1",
        params![id, to_json(patch)?],
    )? == 1)
}
