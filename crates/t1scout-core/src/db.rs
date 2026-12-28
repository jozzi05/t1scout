//! SQLite connection settings shared by the server and the tests, so both run with the same pragmas.

use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Sqlite, SqliteConnection, SqlitePool, Transaction};
use tracing::Instrument;

use crate::change_feed::{ChangeEvent, ChangeFeed};

/// Single-user scale: a handful of concurrent connections.
const MAX_CONNECTIONS: u32 = 4;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);

/// Binds per server-built batch write statement (entries now, later collections too). ADR 0006 §7's 512 caps
/// client-driven queries; batch writes built by the server use this instead. Measured in the #126 design review
/// (5 000 entries, 105 000 stored): 512 binds → 81 ms in 375 statements, about 8 000 → 41 ms in 24 statements. It stays
/// well below SQLite's SQLITE_MAX_VARIABLE_NUMBER (32 766 in the bundled build; test
/// `write_chunk_stays_below_sqlite_variable_limit`).
/// Varying-length batch statements are cached only when the chunk is full ([`build_batch_query`]).
pub const WRITE_BINDS_PER_STATEMENT: usize = 8_192;

/// Whether a batch chunk is full, so its statement may stay in the connection's prepared-statement cache.
fn batch_chunk_is_full(chunk_len: usize, rows_per_chunk: usize) -> bool {
    chunk_len == rows_per_chunk
}

/// Builds a server-side batch statement. A full chunk has one SQL text and stays cached; a partial tail is
/// prepared once and dropped, so varying chunk lengths don't fill the cache.
pub fn build_batch_query<'q>(
    builder: &'q mut sqlx::QueryBuilder<sqlx::Sqlite>,
    chunk_len: usize,
    rows_per_chunk: usize,
) -> sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments> {
    builder
        .build()
        .persistent(batch_chunk_is_full(chunk_len, rows_per_chunk))
}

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

/// Write transaction that records pending change events and sends them only after COMMIT.
///
/// [`Self::begin`] runs `BEGIN IMMEDIATE`. Collection writes record on this handle. [`Self::commit`]
/// moves the SQL transaction, the pending events and the feed into `tokio::spawn` (in the current
/// tracing span) and awaits the join handle, so dropping the commit future still commits and
/// sends. Dropping `WriteTx` without commit, a failed commit, or [`Self::rollback`] drops the
/// pending events and rolls back. An empty pending list sends nothing.
///
/// sqlx-sqlite's worker ignores a rollback after an unacknowledged COMMIT: the data stays
/// committed. Without the spawn, a dropped commit future would lose only the send. Runtime
/// shutdown drops spawned tasks; that is the crash case in the change-feed docs.
pub struct WriteTx {
    tx: Transaction<'static, Sqlite>,
    pending: Vec<ChangeEvent>,
    feed: ChangeFeed,
}

impl WriteTx {
    /// Open a `BEGIN IMMEDIATE` write transaction that will publish to `feed` after commit.
    pub async fn begin(pool: &SqlitePool, feed: ChangeFeed) -> Result<Self, sqlx::Error> {
        let tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        Ok(Self {
            tx,
            pending: Vec::new(),
            feed,
        })
    }

    /// Append one pending event. Nightscout stores cannot call this.
    pub(crate) fn record(&mut self, event: ChangeEvent) {
        self.pending.push(event);
    }

    /// Commit, then send one [`Arc<[ChangeEvent]>`] if any events were recorded.
    pub async fn commit(self) -> Result<(), sqlx::Error> {
        let Self { tx, pending, feed } = self;
        let handle = tokio::spawn(
            async move {
                tx.commit().await?;
                if !pending.is_empty() {
                    feed.send(Arc::from(pending));
                }
                Ok(())
            }
            .in_current_span(),
        );
        match handle.await {
            Ok(result) => result,
            // A panicked commit task or runtime shutdown becomes Io; COMMIT may or may not have happened.
            Err(err) => Err(sqlx::Error::Io(std::io::Error::other(err))),
        }
    }

    /// Roll back and drop pending events without sending.
    pub async fn rollback(self) -> Result<(), sqlx::Error> {
        self.tx.rollback().await
    }
}

impl Deref for WriteTx {
    type Target = SqliteConnection;

    fn deref(&self) -> &Self::Target {
        &self.tx
    }
}

impl DerefMut for WriteTx {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.tx
    }
}

/// Pool size and acquire timeout.
///
/// A dropped query future skips in-function cleanup, so the progress handler is removed here
/// before the connection is reused. `lock_handle` queues behind an abandoned statement: the old
/// deadline still interrupts that statement, then this callback clears the handler.
pub fn sqlite_pool_options() -> SqlitePoolOptions {
    SqlitePoolOptions::new()
        .max_connections(MAX_CONNECTIONS)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .after_release(|conn, _| {
            Box::pin(async move {
                conn.lock_handle().await?.remove_progress_handler();
                Ok(true)
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_db;

    #[test]
    fn batch_statements_are_cached_only_when_the_chunk_is_full() {
        assert!(batch_chunk_is_full(372, 372));
        assert!(!batch_chunk_is_full(371, 372));
        assert!(!batch_chunk_is_full(1, 372));
    }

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
