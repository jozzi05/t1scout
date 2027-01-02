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
use sqlx::migrate::{Migrate, MigrateError, Migrator};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{self, ClockHealth};
use t1scout_core::db;
use t1scout_core::time::EpochMillis;

const PING_TIMEOUT: Duration = Duration::from_secs(1);

/// The embedded schema migrations. The server applies them in [`Store::open`]; host commands only check them
/// ([`Store::open_existing`]).
static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

/// sqlx's migration table (its default name; not read from the `#[doc(hidden)]` `Migrator::table_name`).
const MIGRATIONS_TABLE: &str = "_sqlx_migrations";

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
    #[error("cannot open database '{}'", path.display())]
    Open {
        path: PathBuf,
        #[source]
        source: sqlx::Error,
    },
    #[error("database migration failed for '{}'", path.display())]
    Migrate {
        path: PathBuf,
        #[source]
        source: MigrateError,
    },
    #[error("database '{}' does not exist: check T1SCOUT_DATA_DIR / T1SCOUT_DATABASE_PATH", path.display())]
    Missing { path: PathBuf },
    #[error("database '{}' is not fully migrated: start the server once to migrate the database", path.display())]
    NotMigrated { path: PathBuf },
    #[error("database '{}' was migrated by a newer t1scout (migration {version} is unknown to this binary)", path.display())]
    NewerDatabase { path: PathBuf, version: i64 },
    #[error("database '{}' has a failed migration {version}: restore a backup", path.display())]
    DirtyMigration { path: PathBuf, version: i64 },
    #[error("database '{}' has migration {version} with a different checksum than this binary", path.display())]
    ChecksumMismatch { path: PathBuf, version: i64 },
    #[error("cannot read the migration state of '{}'", path.display())]
    MigrationState {
        path: PathBuf,
        #[source]
        source: MigrateError,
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
    pub async fn open(path: &Path) -> Result<Self, StoreError> {
        Self::open_with(path, db::sqlite_pool_options()).await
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
        )
        .await
    }

    async fn open_with(
        path: &Path,
        options: sqlx::sqlite::SqlitePoolOptions,
    ) -> Result<Self, StoreError> {
        ensure_owner_only_paths(path).await?;

        let pool = options
            .connect_with(db::sqlite_connect_options(path))
            .await
            .map_err(|source| StoreError::Open {
                path: path.to_path_buf(),
                source,
            })?;

        if let Err(source) = MIGRATOR.run(&pool).await {
            pool.close().await;
            return Err(StoreError::Migrate {
                path: path.to_path_buf(),
                source,
            });
        }

        Ok(Self {
            pool,
            feed: ChangeFeed::new(),
        })
    }

    /// Open an existing database for a host command (`t1scout admin …`), with the shared connection settings but
    /// without creating it, changing file modes or migrating. Refuses a database whose applied migrations are not
    /// exactly the embedded ones (the server migrates; a side command must not), and closes the pool then.
    pub async fn open_existing(path: &Path) -> Result<Self, StoreError> {
        Self::open_existing_with(path, db::sqlite_pool_options()).await
    }

    pub(crate) async fn open_existing_with(
        path: &Path,
        options: sqlx::sqlite::SqlitePoolOptions,
    ) -> Result<Self, StoreError> {
        let missing = || StoreError::Missing {
            path: path.to_path_buf(),
        };
        // `create_if_missing(false)` refuses a missing file too; this check only gives it a clearer message. An error
        // here (such as no permission) falls through to the open, which reports it.
        if matches!(tokio::fs::try_exists(path).await, Ok(false)) {
            return Err(missing());
        }
        let pool = options
            .connect_with(db::sqlite_connect_options(path).create_if_missing(false))
            .await
            .map_err(|source| StoreError::Open {
                path: path.to_path_buf(),
                source,
            })?;
        if let Err(err) = check_migrations(&pool, path).await {
            pool.close().await;
            return Err(err);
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

/// The applied migrations must be exactly the embedded up-migrations, with the same checksums and none failed. Two
/// reads; never `ensure_migrations_table` (that would create the table). sqlx has no validate-only API.
async fn check_migrations(pool: &SqlitePool, path: &Path) -> Result<(), StoreError> {
    let state = |source: MigrateError| StoreError::MigrationState {
        path: path.to_path_buf(),
        source,
    };
    let mut conn = pool
        .acquire()
        .await
        .map_err(|source| state(MigrateError::Execute(source)))?;
    let has_table: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
    )
    .bind(MIGRATIONS_TABLE)
    .fetch_one(&mut *conn)
    .await
    .map_err(|source| state(MigrateError::Execute(source)))?;
    if !has_table {
        return Err(StoreError::NotMigrated {
            path: path.to_path_buf(),
        });
    }
    if let Some(version) = conn.dirty_version(MIGRATIONS_TABLE).await.map_err(state)? {
        return Err(StoreError::DirtyMigration {
            path: path.to_path_buf(),
            version,
        });
    }
    let applied = conn
        .list_applied_migrations(MIGRATIONS_TABLE)
        .await
        .map_err(state)?;
    let embedded: Vec<_> = MIGRATOR
        .iter()
        .filter(|migration| !migration.migration_type.is_down_migration())
        .collect();
    for migration in &applied {
        match embedded.iter().find(|m| m.version == migration.version) {
            None => {
                return Err(StoreError::NewerDatabase {
                    path: path.to_path_buf(),
                    version: migration.version,
                });
            }
            Some(known) if known.checksum != migration.checksum => {
                return Err(StoreError::ChecksumMismatch {
                    path: path.to_path_buf(),
                    version: migration.version,
                });
            }
            Some(_) => {}
        }
    }
    if applied.len() != embedded.len() {
        return Err(StoreError::NotMigrated {
            path: path.to_path_buf(),
        });
    }
    Ok(())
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

    /// A database migrated by the server, closed again; `change` then edits its migration table.
    async fn migrated(dir: &TempDir, change: &'static str) -> PathBuf {
        let path = dir.path().join(DATABASE_FILE_NAME);
        let store = Store::open(&path).await.expect("store should open");
        if !change.is_empty() {
            sqlx::query(change)
                .execute(&store.pool)
                .await
                .expect("migration table edit");
        }
        store.close().await;
        path
    }

    async fn migrations_table_exists(path: &Path) -> bool {
        let pool = SqlitePool::connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(false),
        )
        .await
        .expect("plain connection");
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = '_sqlx_migrations')",
        )
        .fetch_one(&pool)
        .await
        .expect("schema query");
        pool.close().await;
        exists
    }

    #[tokio::test]
    async fn open_existing_accepts_a_fully_migrated_database() {
        let dir = TempDir::new().expect("temp dir");
        let path = migrated(&dir, "").await;
        let store = Store::open_existing(&path)
            .await
            .expect("migrated database");
        store.ping().await.expect("ping");
        store.close().await;
    }

    #[tokio::test]
    async fn open_existing_refuses_a_missing_file_and_creates_nothing() {
        let dir = TempDir::new().expect("temp dir");
        let path = dir.path().join(DATABASE_FILE_NAME);
        let err = Store::open_existing(&path).await.expect_err("missing file");
        assert!(matches!(err, StoreError::Missing { .. }), "{err:?}");
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert!(left.is_empty(), "nothing created: {left:?}");
    }

    #[tokio::test]
    async fn open_existing_refuses_a_database_with_a_pending_migration() {
        let dir = TempDir::new().expect("temp dir");
        let path = migrated(
            &dir,
            "DELETE FROM _sqlx_migrations WHERE version = (SELECT MAX(version) FROM _sqlx_migrations)",
        )
        .await;
        let err = Store::open_existing(&path).await.expect_err("pending");
        assert!(matches!(err, StoreError::NotMigrated { .. }), "{err:?}");
        assert!(
            err.to_string()
                .contains("start the server once to migrate the database"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn open_existing_refuses_a_changed_checksum() {
        let dir = TempDir::new().expect("temp dir");
        let path = migrated(
            &dir,
            "UPDATE _sqlx_migrations SET checksum = x'00' WHERE version = (SELECT MIN(version) FROM _sqlx_migrations)",
        )
        .await;
        let err = Store::open_existing(&path).await.expect_err("checksum");
        assert!(
            matches!(err, StoreError::ChecksumMismatch { .. }),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn open_existing_refuses_a_failed_migration() {
        let dir = TempDir::new().expect("temp dir");
        let path = migrated(
            &dir,
            "UPDATE _sqlx_migrations SET success = false WHERE version = (SELECT MAX(version) FROM _sqlx_migrations)",
        )
        .await;
        let err = Store::open_existing(&path).await.expect_err("dirty");
        assert!(matches!(err, StoreError::DirtyMigration { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn open_existing_names_a_database_from_a_newer_binary() {
        let dir = TempDir::new().expect("temp dir");
        let path = migrated(
            &dir,
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
             VALUES (99991231000000, 'from the future', true, x'00', 0)",
        )
        .await;
        let err = Store::open_existing(&path).await.expect_err("newer");
        assert!(
            matches!(
                err,
                StoreError::NewerDatabase {
                    version: 99991231000000,
                    ..
                }
            ),
            "{err:?}"
        );
        assert!(err.to_string().contains("newer t1scout"), "{err}");
    }

    #[tokio::test]
    async fn open_existing_refuses_a_database_without_migrations_and_does_not_create_the_table() {
        let dir = TempDir::new().expect("temp dir");
        let path = dir.path().join(DATABASE_FILE_NAME);
        let pool = SqlitePool::connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true),
        )
        .await
        .expect("plain database");
        sqlx::query("CREATE TABLE unrelated (id INTEGER PRIMARY KEY)")
            .execute(&pool)
            .await
            .expect("table");
        pool.close().await;

        let err = Store::open_existing(&path).await.expect_err("not migrated");
        assert!(matches!(err, StoreError::NotMigrated { .. }), "{err:?}");
        assert!(!migrations_table_exists(&path).await);
    }
}
