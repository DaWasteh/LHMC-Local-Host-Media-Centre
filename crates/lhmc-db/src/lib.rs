pub mod books;
pub mod franchises;
pub mod media_extras;
pub mod models;
pub mod profiles;
pub mod repo;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags};
use thiserror::Error;
use tracing::info;
use uuid::Uuid;

pub use models::*;

const READER_POOL_SIZE: usize = 4;

const MIGRATIONS: &[(i64, &str, &str)] = &[
    (1, "0001_initial", include_str!("../migrations/0001_initial.sql")),
    (
        2,
        "0002_universal_media_and_playback",
        include_str!("../migrations/0002_universal_media_and_playback.sql"),
    ),
    (
        3,
        "0003_home_videos",
        include_str!("../migrations/0003_home_videos.sql"),
    ),
    (
        4,
        "0004_audio_recordings",
        include_str!("../migrations/0004_audio_recordings.sql"),
    ),
    (
        5,
        "0005_profiles_and_watchlists",
        include_str!("../migrations/0005_profiles_and_watchlists.sql"),
    ),
    (
        6,
        "0006_perf_indexes",
        include_str!("../migrations/0006_perf_indexes.sql"),
    ),
    (
        7,
        "0007_segments_crop_and_music",
        include_str!("../migrations/0007_segments_crop_and_music.sql"),
    ),
];

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("validation error: {0}")]
    Validation(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("lock poisoned")]
    LockPoisoned,
}

pub type DbResult<T> = Result<T, DbError>;

pub(crate) type MembershipMap = HashMap<String, (String, String, i64)>;

#[derive(Default)]
pub(crate) struct DbReadCaches {
    pub stats: Option<(u64, LibraryStats)>,
    pub artwork_coverage: Option<(u64, Vec<ArtworkKindCoverage>)>,
    pub franchise_membership: Option<(u64, Arc<MembershipMap>)>,
    pub book_series_membership: Option<(u64, Arc<MembershipMap>)>,
}

#[derive(Clone)]
pub struct Database {
    path: Option<PathBuf>,
    conn: Arc<Mutex<Connection>>,
    readers: Arc<Vec<Mutex<Connection>>>,
    next_reader: Arc<AtomicUsize>,
    data_gen: Arc<AtomicU64>,
    pub(crate) caches: Arc<RwLock<DbReadCaches>>,
}

impl Database {
    /// Opens (or creates) a persistent SQLite database file in WAL mode with a 4-reader pool and runs all migrations.
    pub fn open(path: impl AsRef<Path>) -> DbResult<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_FULL_MUTEX;
        let conn = Connection::open_with_flags(&path, flags)?;
        configure_pragmas(&conn, true)?;
        run_migrations(&conn)?;

        let mut reader_conns = Vec::with_capacity(READER_POOL_SIZE);
        let ro_flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_FULL_MUTEX;
        for _ in 0..READER_POOL_SIZE {
            if let Ok(rconn) = Connection::open_with_flags(&path, ro_flags) {
                if configure_reader_pragmas(&rconn).is_ok() {
                    reader_conns.push(Mutex::new(rconn));
                }
            }
        }

        let db = Self {
            path: Some(path.clone()),
            conn: Arc::new(Mutex::new(conn)),
            readers: Arc::new(reader_conns),
            next_reader: Arc::new(AtomicUsize::new(0)),
            data_gen: Arc::new(AtomicU64::new(1)),
            caches: Arc::new(RwLock::new(DbReadCaches::default())),
        };
        let server_id = db.ensure_server_id()?;
        info!(
            path = %path.display(),
            server_id = %server_id,
            readers = db.readers.len(),
            "SQLite database initialized (WAL + 4-reader pool + FTS5 + mmap)"
        );
        Ok(db)
    }

    /// Creates an in-memory SQLite database (ideal for automated unit & integration tests).
    pub fn open_in_memory() -> DbResult<Self> {
        let conn = Connection::open_in_memory()?;
        configure_pragmas(&conn, false)?;
        run_migrations(&conn)?;
        let db = Self {
            path: None,
            conn: Arc::new(Mutex::new(conn)),
            readers: Arc::new(Vec::new()),
            next_reader: Arc::new(AtomicUsize::new(0)),
            data_gen: Arc::new(AtomicU64::new(1)),
            caches: Arc::new(RwLock::new(DbReadCaches::default())),
        };
        db.ensure_server_id()?;
        Ok(db)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub(crate) fn data_generation(&self) -> u64 {
        self.data_gen.load(Ordering::Acquire)
    }

    /// Executes a mutating (or read+write) closure on the serialized WAL writer connection and
    /// bumps the cache generation counter so cached aggregates/indexes stay strictly coherent.
    pub(crate) fn with_conn<T>(&self, f: impl FnOnce(&mut Connection) -> DbResult<T>) -> DbResult<T> {
        let mut guard = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let res = f(&mut guard);
        if res.is_ok() {
            self.data_gen.fetch_add(1, Ordering::Release);
        }
        res
    }

    /// Executes a read-only query concurrently on the WAL reader pool (never blocked by background scans/writes!).
    pub(crate) fn with_read_conn<T>(&self, f: impl FnOnce(&Connection) -> DbResult<T>) -> DbResult<T> {
        if self.readers.is_empty() {
            let guard = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
            return f(&guard);
        }
        let idx = self.next_reader.fetch_add(1, Ordering::Relaxed) % self.readers.len();
        let guard = self.readers[idx].lock().map_err(|_| DbError::LockPoisoned)?;
        f(&guard)
    }

    /// Ensures a persistent local UUIDv4 identifies this LHMC Media-Core instance across restarts.
    pub fn ensure_server_id(&self) -> DbResult<String> {
        self.with_conn(|conn| {
            let existing: Option<String> = conn
                .query_row(
                    "SELECT value FROM server_meta WHERE key = 'server_id'",
                    [],
                    |row| row.get(0),
                )
                .ok();
            if let Some(id) = existing {
                return Ok(id);
            }
            let new_id = Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO server_meta (key, value, updated_at) VALUES ('server_id', ?1, ?2)",
                rusqlite::params![&new_id, now_unix_secs()],
            )?;
            Ok(new_id)
        })
    }

    /// Runs a WAL checkpoint before graceful shutdown.
    pub fn checkpoint(&self) -> DbResult<()> {
        if self.path.is_none() {
            return Ok(());
        }
        self.with_conn(|conn| {
            conn.execute_batch("PRAGMA optimize; PRAGMA wal_checkpoint(TRUNCATE);")?;
            Ok(())
        })
    }
}

fn configure_pragmas(conn: &Connection, persistent: bool) -> DbResult<()> {
    conn.execute_batch(
        "
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 5000;
        PRAGMA temp_store = MEMORY;
        PRAGMA cache_size = -131072;
        ",
    )?;
    if persistent {
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA mmap_size = 268435456;
            PRAGMA wal_autocheckpoint = 2000;
            ",
        )?;
    }
    Ok(())
}

fn configure_reader_pragmas(conn: &Connection) -> DbResult<()> {
    conn.execute_batch(
        "
        PRAGMA query_only = ON;
        PRAGMA busy_timeout = 5000;
        PRAGMA temp_store = MEMORY;
        PRAGMA cache_size = -65536;
        PRAGMA mmap_size = 268435456;
        ",
    )?;
    Ok(())
}

fn run_migrations(conn: &Connection) -> DbResult<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _lhmc_migrations (
            version     INTEGER PRIMARY KEY NOT NULL,
            name        TEXT NOT NULL,
            applied_at  INTEGER NOT NULL DEFAULT (unixepoch())
        );",
    )?;

    for &(version, name, sql) in MIGRATIONS {
        let already_applied: i64 = conn.query_row(
            "SELECT COUNT(*) FROM _lhmc_migrations WHERE version = ?1",
            rusqlite::params![version],
            |row| row.get(0),
        )?;

        if already_applied == 0 {
            // Note: Migration 0002 toggles PRAGMA foreign_keys=OFF for safe SQLite table rebuilds,
            // which must be changed outside an active transaction.
            conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(sql)?;
            tx.execute(
                "INSERT INTO _lhmc_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
                rusqlite::params![version, name, now_unix_secs()],
            )?;
            tx.commit()?;
            conn.execute_batch("PRAGMA foreign_keys = ON;")?;
            info!(version = version, migration = name, "Applied SQLite schema migration");
        }
    }

    Ok(())
}

pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
