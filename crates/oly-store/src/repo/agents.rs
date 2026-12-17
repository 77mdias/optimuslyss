//! `agents`. M1 has only the invisible default agent (D1).

use rusqlite::Connection;

pub const DEFAULT_ID: &str = "agt_default";

/// Creates the default agent once; returns its id.
pub fn ensure_default(conn: &Connection, workdir: &str) -> rusqlite::Result<String> {
    conn.execute(
        concat!(
            "INSERT OR IGNORE INTO agents (id, name, workdir, created_at, updated_at)
             VALUES (?1, 'Optimuslyss', ?2, ",
            now!(),
            ", ",
            now!(),
            ")"
        ),
        [DEFAULT_ID, workdir],
    )?;
    Ok(DEFAULT_ID.to_owned())
}
