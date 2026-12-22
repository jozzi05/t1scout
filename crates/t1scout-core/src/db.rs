//! SQLite connection settings shared by the server and the tests, so both run with the same pragmas.

use std::path::Path;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

/// Single-user scale: a handful of concurrent connections.
const MAX_CONNECTIONS: u32 = 4;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);

/// The connection settings every t1scout database uses, production and tests alike: create if missing, WAL,
/// `synchronous = NORMAL`, `foreign_keys = ON`, a 5 s busy timeout, and REGEXP. Patterns are compiled and
/// rejected in Rust before any SQL runs (ADR 0006 §4), so sqlx's "invalid regex" log line never sees user input.
pub fn sqlite_connect_options(path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(BUSY_TIMEOUT)
        .with_regexp()
}

/// Pool size and acquire timeout.
pub fn sqlite_pool_options() -> SqlitePoolOptions {
    SqlitePoolOptions::new()
        .max_connections(MAX_CONNECTIONS)
        .acquire_timeout(ACQUIRE_TIMEOUT)
}

#[cfg(test)]
mod tests {
    use crate::test_db;

    #[tokio::test]
    async fn core_test_db_matches_production_options() {
        let db = test_db::open().await;
        let mut conn = db
            .pool
            .acquire()
            .await
            .expect("should acquire a connection");

        let foreign_keys: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&mut *conn)
            .await
            .expect("PRAGMA foreign_keys should succeed");
        let journal_mode: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(&mut *conn)
            .await
            .expect("PRAGMA journal_mode should succeed");
        let synchronous: i64 = sqlx::query_scalar("PRAGMA synchronous")
            .fetch_one(&mut *conn)
            .await
            .expect("PRAGMA synchronous should succeed");
        let busy_timeout: i64 = sqlx::query_scalar("PRAGMA busy_timeout")
            .fetch_one(&mut *conn)
            .await
            .expect("PRAGMA busy_timeout should succeed");
        let regexp: i64 = sqlx::query_scalar("SELECT 'Site Change' REGEXP '(?i)change'")
            .fetch_one(&mut *conn)
            .await
            .expect("REGEXP should be registered");

        assert_eq!(foreign_keys, 1);
        assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
        assert_eq!(synchronous, 1, "expected synchronous = NORMAL (1)");
        assert_eq!(busy_timeout, 5000);
        assert_eq!(regexp, 1);

        drop(conn);
        db.close().await;
    }
}
