//! Versioned, immutable migrations tracked in `PRAGMA user_version`, and the
//! backup taken before migrating an existing database (ADR-04, RNF 7.3).

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::{StoreError, create_private_file, private_dir};

/// `(up, down)` per version; index 0 is v1. `down` is for development and tests:
/// in production the rollback is the backup.
pub(crate) const MIGRATIONS: &[(&str, &str)] = &[(
    include_str!("migrations/0001_m1.sql"),
    include_str!("migrations/0001_m1.down.sql"),
)];
pub(crate) const LATEST: usize = MIGRATIONS.len();
/// Backups kept in `<dir>/backups`.
pub(crate) const KEEP_BACKUPS: usize = 3;

pub(crate) fn version(conn: &Connection) -> rusqlite::Result<usize> {
    conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
        .map(|v| v as usize)
}

/// Applies the pending migrations, one transaction each.
pub(crate) fn migrate(conn: &mut Connection) -> Result<(), StoreError> {
    migrate_to(conn, LATEST)
}

/// Moves the schema to `target`, up or down.
pub(crate) fn migrate_to(conn: &mut Connection, target: usize) -> Result<(), StoreError> {
    let mut v = version(conn)?;
    if v > LATEST {
        return Err(StoreError::SchemaTooNew {
            found: v,
            supported: LATEST,
        });
    }
    while v != target {
        let tx = conn.transaction()?;
        let next = if v < target {
            tx.execute_batch(MIGRATIONS[v].0)?;
            v + 1
        } else {
            tx.execute_batch(MIGRATIONS[v - 1].1)?;
            v - 1
        };
        // user_version lives in the database header, so it commits with the DDL.
        tx.pragma_update(None, "user_version", next as i64)?;
        tx.commit()?;
        v = next;
    }
    Ok(())
}

/// `VACUUM INTO <dir>/backups/oly-<UTC>-v<from>.db`, into a file created 0600
/// beforehand, then keeps the [`KEEP_BACKUPS`] newest. The backup holds the
/// secrets table, encrypted (S-07).
pub(crate) fn backup(conn: &Connection, dir: &Path, from: usize) -> Result<PathBuf, StoreError> {
    let backups = dir.join("backups");
    private_dir(&backups)?;
    let stamp: String =
        conn.query_row("SELECT strftime('%Y%m%dT%H%M%fZ', 'now')", [], |r| r.get(0))?;
    let path = backups.join(format!("oly-{stamp}-v{from}.db"));
    create_private_file(&path, true)?;
    let target = path
        .to_str()
        .ok_or_else(|| StoreError::Io(std::io::Error::other("backup path is not UTF-8")))?;
    if let Err(e) = conn.execute("VACUUM INTO ?1", [target]) {
        let _ = fs::remove_file(&path);
        return Err(e.into());
    }
    prune(&backups)?;
    Ok(path)
}

/// Deletes all but the newest backups; the UTC stamp makes name order time order.
fn prune(backups: &Path) -> std::io::Result<()> {
    let mut names: Vec<_> = fs::read_dir(backups)?
        .filter_map(|e| e.ok().map(|e| e.file_name()))
        .filter(|n| {
            n.to_str()
                .is_some_and(|n| n.starts_with("oly-") && n.ends_with(".db"))
        })
        .collect();
    names.sort();
    let extra = names.len().saturating_sub(KEEP_BACKUPS);
    for n in &names[..extra] {
        fs::remove_file(backups.join(n))?;
    }
    Ok(())
}
