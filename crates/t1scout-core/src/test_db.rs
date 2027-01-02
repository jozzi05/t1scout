//! A migrated database in a temporary directory, opened with the production settings from [`crate::db`].
//! Compiled for the core's own tests and, through the `test-support` feature, for other crates' tests.

use std::fs;
use std::path::{Path, PathBuf};

use sqlx::SqlitePool;
use tempfile::TempDir;

use crate::db;

pub struct TestDb {
    pub pool: SqlitePool,
    // Keeps the database, `-wal` and `-shm` files alive while the pool uses them.
    dir: TempDir,
}

impl TestDb {
    /// Closes the pool first, then removes the temporary directory.
    pub async fn close(self) {
        self.pool.close().await;
        drop(self.dir);
    }
}

#[expect(
    clippy::expect_used,
    reason = "test helper: a failed setup should stop the test"
)]
pub async fn open() -> TestDb {
    let dir = TempDir::new().expect("temp dir should be created");
    let path = dir.path().join("test.sqlite");
    let pool = db::sqlite_pool_options()
        .connect_with(db::sqlite_connect_options(&path))
        .await
        .expect("test database should open");
    sqlx::migrate!("../../migrations")
        .run(&pool)
        .await
        .expect("migrations should apply");
    TestDb { pool, dir }
}

/// Workspace `migrations/` directory.
pub fn migrations_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations")
}

/// Sorted `.sql` files in [`migrations_dir`].
#[expect(
    clippy::expect_used,
    reason = "test helper: a failed setup should stop the test"
)]
pub fn migration_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(migrations_dir())
        .expect("migrations dir")
        .map(|entry| entry.expect("dir entry").path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("sql"))
        .collect();
    files.sort();
    files
}

/// Apply one migration SQL file to `pool`.
#[expect(
    clippy::expect_used,
    reason = "test helper: a failed setup should stop the test"
)]
pub async fn apply_sql_file(pool: &SqlitePool, path: &Path) {
    let sql = fs::read_to_string(path).expect("read migration");
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(pool)
        .await
        .expect("apply migration");
}

#[cfg(feature = "test-support")]
mod capture {
    use std::io::{self, Write};
    use std::sync::{Arc, LazyLock, Mutex};

    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::fmt::MakeWriter;

    /// In-memory log sink for tests.
    #[derive(Clone, Default)]
    pub struct Capture(Arc<Mutex<Vec<u8>>>);

    impl Write for Capture {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for Capture {
        type Writer = Self;
        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    impl Capture {
        #[expect(
            clippy::expect_used,
            reason = "test helper: a failed setup should stop the test"
        )]
        pub fn text(&self) -> String {
            String::from_utf8(
                self.0
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone(),
            )
            .expect("utf-8 logs")
        }
    }

    /// Works around tracing-core's `has_just_one` interest race with thread-local defaults; must live
    /// for the whole process (keeps >= 2 dispatchers registered so interest is combined over all
    /// dispatchers → `sometimes`). A thread could take the just-one path at the exact moment this
    /// static is first created, only on the first capture per binary; closing that needs pre-harness
    /// code, which is not justified.
    static KEEP_REBUILDER: LazyLock<tracing::Dispatch> =
        LazyLock::new(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));

    /// Plain-text DEBUG logs written on this thread while the returned guard is alive.
    pub fn capture_logs() -> (Capture, tracing::subscriber::DefaultGuard) {
        capture_logs_with(EnvFilter::new("debug"))
    }

    /// Plain-text logs of every level (TRACE up) written on this thread while the returned guard is alive. For
    /// "this value is never logged" checks in crates without `tracing-subscriber`.
    pub fn capture_trace_logs() -> (Capture, tracing::subscriber::DefaultGuard) {
        capture_logs_with(EnvFilter::new("trace"))
    }

    /// Plain-text logs written on this thread while the returned guard is alive, filtered by `filter`.
    pub fn capture_logs_with(filter: EnvFilter) -> (Capture, tracing::subscriber::DefaultGuard) {
        LazyLock::force(&KEEP_REBUILDER);
        let capture = Capture::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(capture.clone())
            .with_env_filter(filter)
            .with_ansi(false)
            .finish();
        #[expect(
            clippy::disallowed_methods,
            reason = "the one place allowed to install a thread-local subscriber (after KEEP_REBUILDER)"
        )]
        let guard = tracing::subscriber::set_default(subscriber);
        (capture, guard)
    }
}

#[cfg(feature = "test-support")]
pub use capture::{Capture, capture_logs, capture_logs_with, capture_trace_logs};
