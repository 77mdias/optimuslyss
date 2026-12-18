//! SQLite: single writer, readers, migrations, repositories (ADR-04).
//!
//! [`Store::open`] prepares the private data directory, backs up and migrates the
//! database, then starts one writer thread and a small pool of readers. The
//! repositories in [`repo`] are plain functions over `&Connection`, called inside
//! [`Store::write`] or [`Store::read`]. Secrets only ever arrive here encrypted.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rusqlite::{Connection, Transaction, TransactionBehavior};
use tokio::sync::{Semaphore, mpsc, oneshot};

mod migrate;
pub mod repo;

/// How long a connection waits for a lock before failing with `SQLITE_BUSY`.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// Database file inside the data directory.
pub const DB_FILE: &str = "oly.db";
/// Lock file inside the data directory: one process per directory.
pub const LOCK_FILE: &str = "oly.lock";
/// Writes queued for the writer before `write` waits.
const WRITE_QUEUE: usize = 64;

/// Why the store could not open or run an operation. Carries no row content.
#[derive(Debug)]
pub enum StoreError {
    Io(io::Error),
    Sqlite(rusqlite::Error),
    /// The database was migrated by a newer build; opening it could lose data.
    SchemaTooNew {
        found: usize,
        supported: usize,
    },
    /// The backup before a migration failed, so nothing was migrated (RNF 7.3).
    Backup(Box<StoreError>),
    /// Another process (or another `Store` in this one) has this data directory open.
    Locked,
    /// The operation did not finish: its closure panicked or the store is shutting down.
    Aborted,
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "store i/o: {e}"),
            Self::Sqlite(e) => write!(f, "sqlite: {e}"),
            Self::SchemaTooNew { found, supported } => {
                write!(
                    f,
                    "database schema v{found} is newer than this build (v{supported})"
                )
            }
            Self::Backup(e) => write!(f, "backup before migration failed: {e}"),
            Self::Locked => f.write_str("the data directory is in use by another process"),
            Self::Aborted => f.write_str("store operation aborted"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Sqlite(e) => Some(e),
            Self::Backup(e) => Some(e.as_ref()),
            _ => None,
        }
    }
}

impl From<io::Error> for StoreError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sqlite(e)
    }
}

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// Handle to the database. Cheap to clone. Dropping the last clone waits for the
/// queued writes, closes the writer and then releases the directory lock.
#[derive(Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

struct Inner {
    writer: Option<mpsc::Sender<Job>>,
    thread: Option<std::thread::JoinHandle<()>>,
    readers: Arc<Mutex<Vec<Connection>>>,
    permits: Arc<Semaphore>,
    /// Held while the store lives; dropped last.
    _lock: fs::File,
}

impl Drop for Inner {
    fn drop(&mut self) {
        // Closing the channel ends the writer loop once the queue is empty.
        drop(self.writer.take());
        if let Some(t) = self.thread.take() {
            // A write closure that captured the last clone drops it on the writer itself.
            if t.thread().id() != std::thread::current().id() {
                let _ = t.join();
            }
        }
    }
}

impl Store {
    /// Creates the directory with 0700 (fixes it if more open), the file with 0600,
    /// backs up an existing database that has a pending migration, migrates and
    /// starts the writer.
    ///
    /// Takes `<dir>/oly.lock` first: a second `open` on the same directory, from
    /// any process, fails with [`StoreError::Locked`] until this store is dropped.
    ///
    /// Blocking (file I/O, backup, migration): call it outside the async runtime
    /// or in `spawn_blocking`.
    pub fn open(dir: &Path) -> Result<Store, StoreError> {
        private_dir(dir)?;
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(LOCK_FILE))?;
        restrict(&dir.join(LOCK_FILE), 0o600)?;
        lock.try_lock().map_err(|e| match e {
            fs::TryLockError::WouldBlock => StoreError::Locked,
            fs::TryLockError::Error(e) => StoreError::Io(e),
        })?;
        let path = dir.join(DB_FILE);
        let existed = fs::metadata(&path).is_ok_and(|m| m.len() > 0);
        create_private_file(&path, false)?;
        // Files left by an older run with a wider umask.
        for suffix in ["", "-wal", "-shm"] {
            let mut p = path.clone().into_os_string();
            p.push(suffix);
            let p = PathBuf::from(p);
            if p.exists() {
                restrict(&p, 0o600)?;
            }
        }

        let mut conn = open(&path)?;
        let from = migrate::version(&conn)?;
        if existed && from < migrate::LATEST {
            migrate::backup(&conn, dir, from).map_err(|e| StoreError::Backup(Box::new(e)))?;
        }
        migrate::migrate(&mut conn)?;

        let n = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 4));
        let mut readers = Vec::with_capacity(n);
        for _ in 0..n {
            let r = open(&path)?;
            r.pragma_update(None, "query_only", "ON")?;
            readers.push(r);
        }

        let (writer, mut rx) = mpsc::channel::<Job>(WRITE_QUEUE);
        let thread = std::thread::Builder::new()
            .name("oly-store-writer".into())
            .spawn(move || {
                while let Some(job) = rx.blocking_recv() {
                    // A panicking closure rolls its transaction back; the writer keeps serving.
                    let _ =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&mut conn)));
                }
            })?;

        Ok(Store {
            inner: Arc::new(Inner {
                writer: Some(writer),
                thread: Some(thread),
                readers: Arc::new(Mutex::new(readers)),
                permits: Arc::new(Semaphore::new(n)),
                _lock: lock,
            }),
        })
    }

    /// Runs on the single writer, in one transaction: committed if `f` returns `Ok`.
    ///
    /// Once the job is queued, dropping the returned future does not cancel it:
    /// the write still runs and commits, only its result is lost.
    pub async fn write<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Transaction) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T, StoreError> {
        self.on_writer(move |conn| {
            let t = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let v = f(&t)?;
            t.commit()?;
            Ok(v)
        })
        .await
    }

    /// `PRAGMA wal_checkpoint(TRUNCATE)` on the writer, outside any transaction.
    /// Call it after a deletion the user asked for, so the old pages leave the
    /// WAL too (A-20). `false` when a reader kept it from finishing.
    pub async fn checkpoint(&self) -> Result<bool, StoreError> {
        self.on_writer(|conn| {
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                r.get::<_, i64>(0)
            })
            .map(|busy| busy == 0)
        })
        .await
    }

    async fn on_writer<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T, StoreError> {
        let (tx, rx) = oneshot::channel();
        let job: Job = Box::new(move |conn| {
            let _ = tx.send(f(conn));
        });
        self.inner
            .writer
            .as_ref()
            .ok_or(StoreError::Aborted)?
            .send(job)
            .await
            .map_err(|_| StoreError::Aborted)?;
        rx.await
            .map_err(|_| StoreError::Aborted)?
            .map_err(StoreError::Sqlite)
    }

    /// Runs on a reader from the pool (`spawn_blocking`); readers are `query_only`.
    pub async fn read<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T, StoreError> {
        let permit = self
            .inner
            .permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| StoreError::Aborted)?;
        let pool = self.inner.readers.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let lease = Lease::take(&pool);
            f(lease.conn.as_ref().expect("leased"))
        })
        .await
        .map_err(|_| StoreError::Aborted)?
        .map_err(StoreError::Sqlite)
    }
}

/// A reader taken from the pool, given back on drop (also when the closure panics).
struct Lease<'a> {
    pool: &'a Mutex<Vec<Connection>>,
    conn: Option<Connection>,
}

impl<'a> Lease<'a> {
    fn take(pool: &'a Mutex<Vec<Connection>>) -> Self {
        let conn = pool.lock().unwrap_or_else(|e| e.into_inner()).pop();
        // The semaphore has as many permits as the pool has readers.
        assert!(conn.is_some(), "a permit guarantees a free reader");
        Self { pool, conn }
    }
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        if let Some(c) = self.conn.take() {
            // A closure that left a transaction open would pin an old WAL snapshot.
            if !c.is_autocommit() {
                let _ = c.execute_batch("ROLLBACK");
            }
            self.pool.lock().unwrap_or_else(|e| e.into_inner()).push(c);
        }
    }
}

/// Creates `dir` (and parents) and makes sure it is 0700 on Unix (S-21).
fn private_dir(dir: &Path) -> io::Result<()> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)?;
    restrict(dir, 0o700)
}

/// Creates `path` with 0600 on Unix; `new` fails if it already exists.
fn create_private_file(path: &Path, new: bool) -> io::Result<()> {
    let mut o = fs::OpenOptions::new();
    o.write(true);
    if new {
        o.create_new(true);
    } else {
        o.create(true);
    }
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(path).map(drop)
}

/// Sets `mode` when group or others have any access. Windows relies on the
/// ACL inherited from the user profile directory (S-21).
fn restrict(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(path)?.permissions().mode() & 0o077 != 0 {
            fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
        }
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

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
/// A new file gets the process umask: [`Store::open`] creates it 0600 first.
pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    register_sqlite_vec()?;
    let conn = Connection::open(path)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    // Deleted rows are zeroed in the file, not left in free pages (A-20).
    conn.pragma_update(None, "secure_delete", "ON")?;
    Ok(conn)
}

#[cfg(test)]
mod tests;
