//! `settings`: instance settings as JSON values (`utility_model`,
//! `audit_retention_days`...). Display preferences stay in the interface.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{from_json, to_json};

pub fn get<T: DeserializeOwned>(conn: &Connection, key: &str) -> rusqlite::Result<Option<T>> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
        from_json(0, &r.get::<_, String>(0)?)
    })
    .optional()
}

pub fn set<T: Serialize>(conn: &Connection, key: &str, value: &T) -> rusqlite::Result<()> {
    conn.execute(
        concat!(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ",
            now!(),
            ") ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at"
        ),
        params![key, to_json(value)?],
    )
    .map(drop)
}
