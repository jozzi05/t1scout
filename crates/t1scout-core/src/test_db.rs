//! A migrated database in a temporary directory, opened with the production settings from [`crate::db`].
//! Compiled for the core's own tests and, through the `test-support` feature, for other crates' tests.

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
