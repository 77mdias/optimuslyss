//! SQLite: single writer, readers, migrations, repositories

use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use rusqlite::Connection;

/// How long a connection waits for a lock before failing with `SQLITE_BUSY`.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Registers `sqlite-vec` as an auto extension, so every connection opened
/// afterwards in this process has `vec0` and the `vec_*` functions.
pub fn register_sqlite_vec() -> rusqlite::Result<()> {
    static RC: OnceLock<std::ffi::c_int> = OnceLock::new();
    let rc = *RC.get_or_init(|| {
        // The extension is statically linked; this is the documented way to load it with rusqlite.
        #[allow(unsafe_code)]
        // SAFETY: `sqlite3_vec_init` has the SQLite extension entry point ABI;
        // the crate declares it without arguments, hence the transmute.
        unsafe {
            rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute::<
                *const (),
                unsafe extern "C" fn(
                    *mut rusqlite::ffi::sqlite3,
                    *mut *mut std::ffi::c_char,
                    *const rusqlite::ffi::sqlite3_api_routines,
                ) -> std::ffi::c_int,
            >(
                sqlite_vec::sqlite3_vec_init as *const ()
            )))
        }
    });
    if rc == rusqlite::ffi::SQLITE_OK {
        Ok(())
    } else {
        Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rc),
            Some("sqlite3_auto_extension(sqlite-vec) failed".into()),
        ))
    }
}

/// Opens (or creates) a database file in WAL mode with `sqlite-vec` loaded.
pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    register_sqlite_vec()?;
    let conn = Connection::open(path)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vec_blob(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    #[test]
    fn fts5_and_vec0_work_in_wal() {
        let dir = std::env::temp_dir().join(format!("oly-store-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = open(&dir.join("t.db")).unwrap();

        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        let busy_ms: i64 = conn
            .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
            .unwrap();
        assert_eq!(busy_ms, 5000);

        conn.execute_batch(
            "CREATE VIRTUAL TABLE docs_fts USING fts5(text, tokenize='unicode61 remove_diacritics 2');
             INSERT INTO docs_fts(rowid, text) VALUES (1, 'A animação do botão usa transição suave');
             INSERT INTO docs_fts(rowid, text) VALUES (2, 'Paleta de cores e tipografia do projeto');
             CREATE VIRTUAL TABLE docs_vec USING vec0(id INTEGER PRIMARY KEY, embedding float[3]);",
        )
        .unwrap();

        // remove_diacritics: "animacao" finds "animação".
        let hit: i64 = conn
            .query_row(
                "SELECT rowid FROM docs_fts WHERE docs_fts MATCH 'animacao' ORDER BY rank",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(hit, 1);

        for (id, v) in [(1i64, [1.0f32, 0.0, 0.0]), (2, [0.0, 1.0, 0.0])] {
            conn.execute(
                "INSERT INTO docs_vec(id, embedding) VALUES (?1, ?2)",
                rusqlite::params![id, vec_blob(&v)],
            )
            .unwrap();
        }
        let (nearest, dist): (i64, f64) = conn
            .query_row(
                "SELECT id, distance FROM docs_vec WHERE embedding MATCH ?1 AND k = 1",
                [vec_blob(&[0.1, 0.9, 0.0])],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(nearest, 2);
        assert!(dist < 0.2);

        drop(conn);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
