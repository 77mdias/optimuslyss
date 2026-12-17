//! `instance_meta`.

use rusqlite::Connection;

/// This instance's id (`ins_…`), created by the first migration and never changed;
/// it is part of the AAD of every secret.
pub fn id(conn: &Connection) -> rusqlite::Result<String> {
    conn.query_row(
        "SELECT value FROM instance_meta WHERE key = 'instance_id'",
        [],
        |r| r.get(0),
    )
}
