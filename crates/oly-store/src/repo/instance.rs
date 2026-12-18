//! `instance_meta`.

use rusqlite::{Connection, OptionalExtension};

/// This instance's id (`ins_…`), created by the first migration and never changed;
/// it is part of the AAD of every secret.
pub fn id(conn: &Connection) -> rusqlite::Result<String> {
    conn.query_row(
        "SELECT value FROM instance_meta WHERE key = 'instance_id'",
        [],
        |r| r.get(0),
    )
}

/// A value of `instance_meta` (vault password record, key version, catalog seq...).
pub fn meta_get(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT value FROM instance_meta WHERE key = ?1",
        [key],
        |r| r.get(0),
    )
    .optional()
}

pub fn meta_set(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO instance_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [key, value],
    )
    .map(drop)
}
