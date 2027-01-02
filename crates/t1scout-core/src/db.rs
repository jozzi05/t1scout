//! SQLite connection settings shared by the server and the tests, so both run with the same pragmas.

use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Sqlite, SqliteConnection, SqlitePool, Transaction};
use tracing::Instrument;

use crate::audit::{
    self, AuditAction, AuditContext, AuditEntry, AuditError, AuditSubject, AuditTarget,
};
use crate::change_feed::{ChangeEvent, ChangeFeed};
use crate::import::ImportSource;
use crate::time::EpochMillis;

/// Single-user scale: a handful of concurrent connections.
const MAX_CONNECTIONS: u32 = 4;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);

/// After a checkpoint resets the WAL, SQLite truncates the WAL file to this size. Without the limit
/// the WAL stays at its peak after large imports and the chunked device-status delete (#428).
/// 64 MiB is well above the normal steady-state WAL (SQLite's default autocheckpoint at 1000 pages,
/// about 4 MiB) and small for a self-hosted disk. The limit only truncates; it never blocks writes.
/// Truncation happens only when the WAL is reset after a complete checkpoint, so a long-running
/// reader can let the WAL grow past this size: it is not a hard cap.
const JOURNAL_SIZE_LIMIT_BYTES: i64 = 64 * 1024 * 1024;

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

/// Typed twin of [`build_batch_query`]: decodes each row as `O` (a struct or tuple deriving `FromRow`) and
/// follows the same cache rule.
pub fn build_batch_query_as<'q, O>(
    builder: &'q mut sqlx::QueryBuilder<sqlx::Sqlite>,
    chunk_len: usize,
    rows_per_chunk: usize,
) -> sqlx::query::QueryAs<'q, sqlx::Sqlite, O, sqlx::sqlite::SqliteArguments>
where
    O: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>,
{
    builder
        .build_query_as()
        .persistent(batch_chunk_is_full(chunk_len, rows_per_chunk))
}

/// The connection settings every t1scout database uses, production and tests alike: create if missing, WAL,
/// `synchronous = FULL`, `foreign_keys = ON`, a 5 s busy timeout, `journal_size_limit` of 64 MiB, and REGEXP.
/// `FULL` syncs the WAL at every COMMIT, so a write the client got a 2xx for survives a power cut; `NORMAL` could
/// lose the last commits and the uploader would not resend them (ADR 0006, durability amendment). Patterns are
/// compiled and rejected in Rust before any SQL runs (ADR 0006 §4), so sqlx's "invalid regex" log line never
/// sees user input.
pub fn sqlite_connect_options(path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full)
        .foreign_keys(true)
        .busy_timeout(BUSY_TIMEOUT)
        .pragma("journal_size_limit", JOURNAL_SIZE_LIMIT_BYTES.to_string())
        .with_regexp()
}

/// Failure of [`WriteTx::commit`]. Both variants are internal errors (500), never a client error.
#[derive(Debug, thiserror::Error)]
pub enum CommitError {
    #[error("write commit failed")]
    Db(#[source] sqlx::Error),
    #[error(transparent)]
    Audit(#[from] AuditError),
}

impl CommitError {
    /// Map onto a store's existing database 500. [`AuditError::Invalid`] is not a client error.
    /// Audit failures become [`sqlx::Error::Protocol`] so store logs do not call them I/O errors;
    /// the commit task already logged the cause.
    pub fn into_sqlx_error(self) -> sqlx::Error {
        match self {
            Self::Db(err) => err,
            Self::Audit(err) => sqlx::Error::Protocol(format!("audit commit failed: {err}")),
        }
    }
}

/// How a transaction that belongs to an import run is audited (mig-rep-040: one entry per run).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportAudit {
    /// This transaction records the run's one audit entry: action `import`, count 1, target `run <id> <source>`.
    Record { run: i64, source: ImportSource },
    /// An earlier transaction of the same run recorded it. The caller must have read that fact from its run record
    /// **inside this transaction, before updating it**, never from memory: a commit can fail or be ambiguous.
    Recorded,
}

/// Write transaction that records pending change events and sends them only after COMMIT.
///
/// [`Self::begin`] runs `BEGIN IMMEDIATE`. Collection writes record on this handle. [`Self::commit`]
/// moves the SQL transaction, the pending events and the feed into `tokio::spawn` (in the current
/// tracing span) and awaits the join handle, so dropping the commit future still commits and
/// sends. Dropping `WriteTx` without commit, a failed commit, or [`Self::rollback`] drops the
/// pending events and rolls back. An empty pending list with no explicit audit entry writes no
/// audit row and sends nothing. Role, token and legacy-flag writes set one explicit entry; the composite
/// token create sets several at once.
///
/// The audit INSERT (one statement, one row per entry) runs in that spawned task **before** `COMMIT`. A failed INSERT rolls the
/// transaction back (SQLite only cancels the failed statement) and returns [`CommitError`];
/// [`AuditError::Invalid`] is a 500.
///
/// sqlx-sqlite's worker ignores a rollback after an unacknowledged COMMIT: the data stays
/// committed. Without the spawn, a dropped commit future would lose only the send. Runtime
/// shutdown drops spawned tasks; that is the crash case in the change-feed docs.
pub struct WriteTx {
    tx: Transaction<'static, Sqlite>,
    pending: Vec<ChangeEvent>,
    feed: ChangeFeed,
    ctx: AuditContext,
    at: EpochMillis,
    audit_action: Option<AuditAction>,
    /// One entry from [`Self::set_audit_entry`], or the list from [`Self::set_audit_entries`].
    audit_entries: Vec<AuditEntry>,
    audit_entry_conflict: bool,
    import_audit: Option<ImportAudit>,
}

impl WriteTx {
    /// Open a `BEGIN IMMEDIATE` write transaction that will publish to `feed` after commit.
    /// `at` is the store clock read **before** this call; audit log order is `id`, not `at`.
    pub async fn begin(
        pool: &SqlitePool,
        feed: ChangeFeed,
        ctx: AuditContext,
        at: EpochMillis,
    ) -> Result<Self, sqlx::Error> {
        let tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        Ok(Self {
            tx,
            pending: Vec::new(),
            feed,
            ctx,
            at,
            audit_action: None,
            audit_entries: Vec::new(),
            audit_entry_conflict: false,
            import_audit: None,
        })
    }

    /// Test helper: [`audit::test_audit_context`] and [`audit::TEST_AUDIT_AT`].
    #[cfg(any(test, feature = "test-support"))]
    pub async fn begin_for_tests(pool: &SqlitePool, feed: ChangeFeed) -> Result<Self, sqlx::Error> {
        Self::begin(
            pool,
            feed,
            audit::test_audit_context(),
            audit::TEST_AUDIT_AT,
        )
        .await
    }

    /// Append one pending event. Nightscout stores cannot call this.
    pub(crate) fn record(&mut self, event: ChangeEvent) {
        self.pending.push(event);
    }

    /// Hard delete: record the event and set action [`AuditAction::Delete`].
    pub(crate) fn record_hard_delete(&mut self, event: ChangeEvent) {
        debug_assert_eq!(event.op, crate::change_feed::Op::Delete);
        self.record(event);
        self.audit_action = Some(AuditAction::Delete);
    }

    /// Instant stored at [`Self::begin`]. Role and token rows use this for `created_at`.
    pub fn at(&self) -> EpochMillis {
        self.at
    }

    /// Hard delete and delete-by-filter: the change events only say [`crate::change_feed::Op::Delete`].
    pub(crate) fn set_audit_action(&mut self, action: AuditAction) {
        self.audit_action = Some(action);
    }

    /// Role and token writes: no change events. A second call, or a call after recorded events,
    /// fails the commit ([`AuditError::Invalid`]).
    pub(crate) fn set_audit_entry(&mut self, entry: AuditEntry) {
        // Core tests call this twice to exercise the commit conflict path. Library debug
        // builds still fail at the call site.
        #[cfg(not(test))]
        debug_assert!(
            self.audit_entries.is_empty(),
            "one explicit audit entry per WriteTx"
        );
        if !self.audit_entries.is_empty() {
            self.audit_entry_conflict = true;
        }
        self.audit_entries = vec![entry];
    }

    /// Composite core services only (a token and its role assignments): several explicit entries, written
    /// by one multi-row INSERT with the same `at`. Call once with a non-empty list. An empty list, a second
    /// call, a call after [`Self::set_audit_entry`], recorded events or an audit action fail the commit
    /// ([`AuditError::Invalid`]).
    pub(crate) fn set_audit_entries(&mut self, entries: Vec<AuditEntry>) {
        if entries.is_empty() || !self.audit_entries.is_empty() {
            self.audit_entry_conflict = true;
        }
        self.audit_entries = entries;
    }

    /// Marks the transaction as part of an import run. At commit no `write` row is derived from the change events;
    /// [`ImportAudit::Record`] inserts the run's entry instead, [`ImportAudit::Recorded`] inserts none. Events are
    /// still sent to the change feed (mig-doc-008). Combined with an explicit entry, a hard delete or an audit
    /// action, or called twice on one transaction, the commit fails ([`AuditError::Invalid`]).
    pub fn set_import_audit(&mut self, audit: ImportAudit) {
        if self.import_audit.is_some() {
            self.audit_entry_conflict = true;
        }
        self.import_audit = Some(audit);
    }

    /// The events recorded so far, for [`crate::import::restamp`]: which rows this transaction wrote, and the
    /// stamp rewrite of their events.
    pub(crate) fn pending_mut(&mut self) -> &mut [ChangeEvent] {
        &mut self.pending
    }

    /// Nightscout legacy-flag writer: one `legacy_flag` entry for `switch_id`.
    pub fn set_legacy_flag_audit(&mut self, switch_id: &'static str) {
        self.set_audit_entry(AuditEntry {
            action: AuditAction::LegacyFlag,
            subject: Some(AuditSubject::LegacyFlags),
            document_ids: Vec::new(),
            count: 1,
            target: Some(AuditTarget::LegacySwitch(switch_id)),
        });
    }

    /// Derive one audit row from pending events, INSERT it, commit, then send.
    ///
    /// [`AuditError::Invalid`] (mixed collections, mixed create/delete, a CHECK the Rust side
    /// rejects) rolls back and is returned as [`CommitError::Audit`]. Stores map that to their
    /// existing 500 variant, never a 400.
    pub async fn commit(self) -> Result<(), CommitError> {
        let Self {
            mut tx,
            pending,
            feed,
            ctx,
            at,
            audit_action,
            audit_entries,
            audit_entry_conflict,
            import_audit,
        } = self;
        let handle = tokio::spawn(
            async move {
                let audit_result = if audit_entry_conflict
                    || (!audit_entries.is_empty()
                        && (!pending.is_empty() || audit_action.is_some()))
                    || (import_audit.is_some()
                        && (!audit_entries.is_empty() || audit_action.is_some()))
                {
                    Err(AuditError::Invalid)
                } else if let Some(import_audit) = import_audit {
                    match import_audit {
                        ImportAudit::Record { run, source } => {
                            let entry = AuditEntry {
                                action: AuditAction::Import,
                                subject: None,
                                document_ids: Vec::new(),
                                count: 1,
                                target: Some(AuditTarget::ImportRun { run, source }),
                            };
                            audit::insert(&mut tx, ctx, at, &[entry]).await
                        }
                        ImportAudit::Recorded => Ok(()),
                    }
                } else if !audit_entries.is_empty() {
                    audit::insert(&mut tx, ctx, at, &audit_entries).await
                } else {
                    match audit::entry_from_events(&pending, audit_action) {
                        Ok(None) => Ok(()),
                        Ok(Some(entry)) => audit::insert(&mut tx, ctx, at, &[entry]).await,
                        Err(err) => Err(err),
                    }
                };
                if let Err(err) = audit_result {
                    tracing::error!(error = %err, "audit write failed");
                    if let Err(rollback_err) = tx.rollback().await {
                        tracing::error!(error = %rollback_err, "audit rollback failed");
                    }
                    return Err(CommitError::Audit(err));
                }
                tx.commit().await.map_err(CommitError::Db)?;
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
            Err(err) => Err(CommitError::Db(sqlx::Error::Io(std::io::Error::other(err)))),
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

    #[test]
    fn typed_batch_statements_follow_the_same_cache_rule() {
        use sqlx::Execute;
        let mut full = sqlx::QueryBuilder::<Sqlite>::new("SELECT 1");
        assert!(Execute::persistent(&build_batch_query_as::<(i64,)>(
            &mut full, 372, 372
        )));
        let mut tail = sqlx::QueryBuilder::<Sqlite>::new("SELECT 1");
        assert!(!Execute::persistent(&build_batch_query_as::<(i64,)>(
            &mut tail, 371, 372
        )));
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
        assert_eq!(synchronous, 2, "expected synchronous = FULL (2)");
        assert_eq!(busy_timeout, 5000);
        assert_eq!(regexp, 1);

        drop(conn);
        db.close().await;
    }

    #[tokio::test]
    async fn two_pooled_connections_report_production_pragmas() {
        let dir = tempfile::TempDir::new().expect("temp dir should be created");
        let path = dir.path().join("production-pragmas.sqlite");
        let pool = sqlite_pool_options()
            .connect_with(sqlite_connect_options(&path))
            .await
            .expect("pool should open");

        let mut first = pool
            .acquire()
            .await
            .expect("should acquire the first connection");
        let mut second = pool
            .acquire()
            .await
            .expect("should acquire the second connection");

        for conn in [&mut first, &mut second] {
            let synchronous: i64 = sqlx::query_scalar("PRAGMA synchronous")
                .fetch_one(&mut **conn)
                .await
                .expect("PRAGMA synchronous should succeed");
            let limit: i64 = sqlx::query_scalar("PRAGMA journal_size_limit")
                .fetch_one(&mut **conn)
                .await
                .expect("PRAGMA journal_size_limit should succeed");

            assert_eq!(synchronous, 2, "expected synchronous = FULL (2)");
            assert_eq!(limit, JOURNAL_SIZE_LIMIT_BYTES);
        }

        drop(first);
        drop(second);
        pool.close().await;
    }
}
