//! SQLite storage handle and schema migrations.
//!
//! Opens a single SQLite database file with the connection and pool settings from `t1scout_core::db`
//! (WAL, `synchronous = FULL`, `foreign_keys = ON`, busy timeout, REGEXP, a small pool), the same
//! settings the core tests use.
//!
//! Repository methods (ADR 0001) hang off [`Store`]. Any write transaction on SQLite must start with
//! `pool.begin_with("BEGIN IMMEDIATE")` rather than a deferred `pool.begin()`: upgrading a deferred
//! read transaction to a write transaction in WAL mode fails immediately with `SQLITE_BUSY`
//! regardless of `busy_timeout`.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sqlx::SqlitePool;
use sqlx::migrate::{MigrateError, Migrator};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{self, Clock, ClockHealth};
use t1scout_core::db;
use t1scout_core::time::EpochMillis;

mod upgrade_copy;

pub use upgrade_copy::{CopyError, UpgradeCopy};

const PING_TIMEOUT: Duration = Duration::from_secs(1);

/// The workspace migrations, embedded once.
static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("cannot create the data directory '{}'", path.display())]
    CreateDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("cannot create the database file '{}'", path.display())]
    CreateFile {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("cannot open database '{}'; check that it is readable and the disk is not full", path.display())]
    Open {
        path: PathBuf,
        #[source]
        source: sqlx::Error,
    },
    #[error("database migration failed for '{}'{}", path.display(), copy_note(before.as_deref()))]
    Migrate {
        path: PathBuf,
        before: Option<Box<UpgradeCopy>>,
        #[source]
        source: MigrateError,
    },
    #[error(
        "cannot copy the database '{}' to '{}' before upgrading it; the database was not changed. The copy needs \
         about {needed_mib} MiB free next to the database: free disk space and start again, or start the previous \
         version",
        path.display(),
        copy.display()
    )]
    Copy {
        path: PathBuf,
        copy: PathBuf,
        needed_mib: u64,
        #[source]
        source: CopyError,
    },
    #[error(
        "the database needs an upgrade, but there are already {} copies from earlier ones, probably because earlier \
         starts failed; the database was not changed. Start the previous version, or delete the copies you no \
         longer need and start again: {}",
        copies.len(),
        upgrade_copy::list(copies)
    )]
    TooManyCopies { copies: Vec<PathBuf> },
    #[error(
        "the database '{}' is up to date, but this could not be recorded in it; check that the disk is not full and \
         start again",
        path.display()
    )]
    MarkComplete {
        path: PathBuf,
        #[source]
        source: sqlx::Error,
    },
    #[error("cannot list the files in '{}' to find the database copies", dir.display())]
    ListCopies {
        dir: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("database is unavailable")]
    Unavailable,
    #[error("cannot read the change clock")]
    ReadClock(#[source] sqlx::Error),
}

/// Handle to the SQLite database pool. Cheap to clone and passed through axum state.
#[derive(Debug, Clone)]
pub struct Store {
    pool: SqlitePool,
    feed: ChangeFeed,
}

impl Store {
    /// Open (or create) the SQLite database at `path` with the shared connection settings
    /// (`t1scout_core::db`) and apply all embedded schema migrations.
    ///
    /// Missing parent directories are created with mode `0700` on Unix and a missing database file
    /// is created with mode `0600` (SQLite inherits the file mode for `-wal` and `-shm`). Existing
    /// directories and files keep their permissions.
    ///
    /// When migrations are pending on a database that already has a schema, a checked copy of it is written
    /// next to it first (`upgrade_copy`); if that fails, nothing is migrated.
    pub async fn open(path: &Path) -> Result<Self, StoreError> {
        Self::open_with(
            path,
            db::sqlite_pool_options(),
            &MIGRATOR,
            Clock::System.now(),
        )
        .await
    }

    /// Check that the database responds to a trivial query within [`PING_TIMEOUT`].
    pub async fn ping(&self) -> Result<(), StoreError> {
        let query = sqlx::query_scalar::<_, i64>("SELECT 1").fetch_one(&self.pool);
        match tokio::time::timeout(PING_TIMEOUT, query).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(err)) => {
                tracing::warn!(error = %err, "database is unavailable");
                Err(StoreError::Unavailable)
            }
            Err(_elapsed) => {
                tracing::warn!(error = "ping timed out", "database is unavailable");
                Err(StoreError::Unavailable)
            }
        }
    }

    /// Measures the change cursor against the wall time `now` (one primary-key read). Callers log the result, never
    /// serve it on an unauthenticated route: it reveals the last write time.
    pub async fn clock_health(&self, now: EpochMillis) -> Result<ClockHealth, StoreError> {
        let last = clock::last_stamp(&self.pool)
            .await
            .map_err(StoreError::ReadClock)?;
        Ok(clock::clock_health(last, now))
    }

    /// Close the connection pool cleanly on shutdown so SQLite can checkpoint the WAL.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    pub(crate) fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Open with a custom pool size. Tests that prove the auth extractor releases its connection
    /// use a pool of one.
    #[cfg(test)]
    pub(crate) async fn open_with_max_connections(
        path: &Path,
        max_connections: u32,
    ) -> Result<Self, StoreError> {
        Self::open_with(
            path,
            db::sqlite_pool_options().max_connections(max_connections),
            &MIGRATOR,
            Clock::System.now(),
        )
        .await
    }

    async fn open_with(
        path: &Path,
        options: sqlx::sqlite::SqlitePoolOptions,
        migrator: &Migrator,
        now: EpochMillis,
    ) -> Result<Self, StoreError> {
        ensure_owner_only_paths(path).await?;

        let open_error = |source| StoreError::Open {
            path: path.to_path_buf(),
            source,
        };
        let pool = options
            .connect_with(db::sqlite_connect_options(path))
            .await
            .map_err(open_error)?;

        let before = match pool.acquire().await {
            Ok(mut conn) => upgrade_copy::before_migrations(&mut conn, path, migrator, now).await,
            Err(source) => Err(open_error(source)),
        };
        let before = match before {
            Ok(before) => before,
            Err(err) => {
                pool.close().await;
                return Err(err);
            }
        };

        if let Err(source) = migrator.run(&pool).await {
            pool.close().await;
            return Err(StoreError::Migrate {
                path: path.to_path_buf(),
                before: before.map(Box::new),
                source,
            });
        }
        let marked = match pool.acquire().await {
            Ok(mut conn) => upgrade_copy::mark_complete(&mut conn, migrator).await,
            Err(source) => Err(source),
        };
        if let Err(source) = marked {
            pool.close().await;
            return Err(StoreError::MarkComplete {
                path: path.to_path_buf(),
                source,
            });
        }
        if let Some(before) = &before {
            upgrade_copy::prune(path, before).await;
        }

        Ok(Self {
            pool,
            feed: ChangeFeed::new(),
        })
    }

    /// In-process change feed. Realtime, alarms and the UI subscribe here.
    /// Every Nightscout store must be built with this handle, never a fresh [`ChangeFeed`]:
    /// a store built with a fresh feed publishes to nobody.
    pub fn change_feed(&self) -> ChangeFeed {
        self.feed.clone()
    }
}

/// The copy part of the migration error; empty when nothing was upgraded.
fn copy_note(before: Option<&UpgradeCopy>) -> String {
    before.map(ToString::to_string).unwrap_or_default()
}

async fn ensure_owner_only_paths(path: &Path) -> Result<(), StoreError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let mut dir_builder = tokio::fs::DirBuilder::new();
        dir_builder.recursive(true);
        #[cfg(unix)]
        dir_builder.mode(0o700);
        dir_builder
            .create(parent)
            .await
            .map_err(|source| StoreError::CreateDir {
                path: parent.to_path_buf(),
                source,
            })?;
    }

    let mut open_options = tokio::fs::OpenOptions::new();
    open_options.write(true).create_new(true);
    #[cfg(unix)]
    open_options.mode(0o600);
    match open_options.open(path).await {
        Ok(_file) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(source) => Err(StoreError::CreateFile {
            path: path.to_path_buf(),
            source,
        }),
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::config::DATABASE_FILE_NAME;

    #[tokio::test]
    async fn pooled_connection_has_expected_pragmas() {
        let dir = TempDir::new().expect("temp dir should be created");
        let path = dir.path().join(DATABASE_FILE_NAME);
        let store = Store::open(&path).await.expect("store should open");

        let mut conn = store
            .pool
            .acquire()
            .await
            .expect("should acquire pooled connection");

        let foreign_keys: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&mut *conn)
            .await
            .expect("PRAGMA foreign_keys should succeed");
        let synchronous: i64 = sqlx::query_scalar("PRAGMA synchronous")
            .fetch_one(&mut *conn)
            .await
            .expect("PRAGMA synchronous should succeed");
        let busy_timeout: i64 = sqlx::query_scalar("PRAGMA busy_timeout")
            .fetch_one(&mut *conn)
            .await
            .expect("PRAGMA busy_timeout should succeed");
        let journal_mode: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(&mut *conn)
            .await
            .expect("PRAGMA journal_mode should succeed");
        let journal_size_limit: i64 = sqlx::query_scalar("PRAGMA journal_size_limit")
            .fetch_one(&mut *conn)
            .await
            .expect("PRAGMA journal_size_limit should succeed");

        assert_eq!(foreign_keys, 1);
        assert_eq!(synchronous, 2, "expected synchronous = FULL (2)");
        assert_eq!(busy_timeout, 5000);
        assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
        assert_eq!(journal_size_limit, 67108864);

        drop(conn);
        store.close().await;
    }

    #[tokio::test]
    async fn pooled_connection_has_regexp() {
        let dir = TempDir::new().expect("temp dir should be created");
        let path = dir.path().join(DATABASE_FILE_NAME);
        let store = Store::open(&path).await.expect("store should open");
        let mut conn = store
            .pool
            .acquire()
            .await
            .expect("should acquire pooled connection");

        let case_insensitive: i64 = sqlx::query_scalar("SELECT 'Site Change' REGEXP '(?i)change'")
            .fetch_one(&mut *conn)
            .await
            .expect("REGEXP should be registered");
        let anchored: i64 = sqlx::query_scalar("SELECT 'Site Change' REGEXP '^change'")
            .fetch_one(&mut *conn)
            .await
            .expect("REGEXP should be registered");
        let null_value: Option<i64> = sqlx::query_scalar("SELECT NULL REGEXP 'a'")
            .fetch_one(&mut *conn)
            .await
            .expect("a NULL value should not fail the statement");
        let null_pattern: Option<i64> = sqlx::query_scalar("SELECT 'x' REGEXP NULL")
            .fetch_one(&mut *conn)
            .await
            .expect("a NULL pattern should not fail the statement");
        let invalid = sqlx::query_scalar::<_, i64>("SELECT 'x' REGEXP '('")
            .fetch_one(&mut *conn)
            .await;

        assert_eq!(case_insensitive, 1);
        assert_eq!(anchored, 0);
        assert_eq!(null_value, None);
        assert_eq!(null_pattern, None);
        assert!(
            invalid.is_err(),
            "an invalid pattern should fail the statement"
        );

        drop(conn);
        store.close().await;
    }
}
