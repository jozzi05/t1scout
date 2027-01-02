//! In-process change feed: one broadcast message per committed write transaction.
//!
//! Each message is an [`Arc<[ChangeEvent]>`] of the per-document events recorded in that
//! transaction, in record order. Listeners load the stored row after commit. The feed is
//! in-process only: it adds no route and does not persist events.
//!
//! [`CHANGE_FEED_CAPACITY`] is 64. Worst-case memory is 64 batches × 5 000 events × ~40 B
//! ≈ 13 MB, held only while a receiver lags. A caught-up listener sees every batch. A
//! listener that falls behind more than 64 committed transactions gets
//! [`RecvError::Lagged`] and must resync from storage (`Lagged`). Listeners must not block
//! in the `recv` loop.
//!
//! Order is per commit. `srvModified` is not monotonic across batches: two overlapping
//! writers serialize on SQLite's write lock, and each commit sends its own batch. Listeners
//! that keep a history cursor advance it with `max(srvModified)` over the events they apply.
//! A lower stamp is not a gap.
//!
//! A process crash between SQLite COMMIT and the send loses that batch. Runtime shutdown
//! drops spawned tasks and is the same case. Listeners treat a reconnect, a `Lagged` error,
//! or a missed stamp as a signal to resync from storage (history / REST).
//!
//! Nobody listening is normal until realtime and the UI subscribe. [`WriteTx::commit`]
//! ignores a send with no receivers. The feed keeps no dummy receiver.

use std::sync::Arc;

use tokio::sync::broadcast;

use crate::id::CoreId;
use crate::time::EpochMillis;

/// Ring size of committed transaction batches. Tokio rounds this to a power of two and
/// pre-allocates that many slots. See the module docs for the memory bound.
pub const CHANGE_FEED_CAPACITY: usize = 64;

/// Collection a change belongs to. Nightscout `ns_*` tables are not named here (ADR 0006 §1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Collection {
    Entries,
    Treatments,
    DeviceStatus,
    Profile,
    Activity,
    AppSettings,
    Food,
}

impl Collection {
    /// The core table of this collection. Equal to `AuditSubject::as_str` for all seven (tested) and to
    /// `query::Table::TABLE` for the six that implement it (`app_settings` has no query table).
    pub(crate) const fn table(self) -> &'static str {
        match self {
            Self::Entries => "entries",
            Self::Treatments => "treatments",
            Self::DeviceStatus => "devicestatus",
            Self::Profile => "profile",
            Self::Activity => "activity",
            Self::AppSettings => "app_settings",
            Self::Food => "food",
        }
    }
}

/// Document change. Soft delete is [`Op::Delete`], matching Nightscout `delete` for soft and
/// permanent deletes; an imported row that the source had soft-deleted is announced as [`Op::Delete`] too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Op {
    Create,
    Update,
    Delete,
}

/// Thin committed change: collection, operation, core id, and the row's `modified_at`.
///
/// Create, update and soft delete carry the stamp written on that row. Hard delete carries
/// the last stored `modified_at` (`RETURNING`); hard delete does not tick the clock.
/// Imported rows with NULL `modified_at` carry `None` until a later write stamps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChangeEvent {
    pub collection: Collection,
    pub op: Op,
    pub id: CoreId,
    pub srv_modified: Option<EpochMillis>,
}

/// Fan-out of committed write batches. Clone shares the same channel.
#[derive(Debug, Clone)]
pub struct ChangeFeed {
    tx: broadcast::Sender<Arc<[ChangeEvent]>>,
}

impl ChangeFeed {
    /// Sender with zero receivers. Capacity is [`CHANGE_FEED_CAPACITY`].
    pub fn new() -> Self {
        Self::with_capacity(CHANGE_FEED_CAPACITY)
    }

    fn with_capacity(capacity: usize) -> Self {
        Self {
            tx: broadcast::Sender::new(capacity),
        }
    }

    /// Subscribe to batches sent after this call.
    ///
    /// A slow receiver that falls behind the ring gets [`RecvError::Lagged`] and stays
    /// subscribed; the next `recv` returns the oldest batch still held.
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<[ChangeEvent]>> {
        self.tx.subscribe()
    }

    /// Send one committed batch. No receivers is success: the write already committed.
    pub(crate) fn send(&self, batch: Arc<[ChangeEvent]>) {
        let _no_receivers = self.tx.send(batch);
    }
}

impl Default for ChangeFeed {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::WriteTx;
    use crate::test_db;
    use std::time::Duration;
    use tokio::sync::broadcast::error::{RecvError, TryRecvError};

    fn event(n: u8) -> ChangeEvent {
        ChangeEvent {
            collection: Collection::Entries,
            op: Op::Create,
            id: CoreId::from_bytes([n; 16]),
            srv_modified: Some(EpochMillis::new(i64::from(n))),
        }
    }

    #[tokio::test]
    async fn commit_sends_after_commit_only() {
        let db = test_db::open().await;
        let feed = ChangeFeed::new();
        let mut rx = feed.subscribe();
        let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
            .await
            .expect("begin");
        tx.record(event(1));
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
        tx.commit().await.expect("commit");
        let batch = rx.try_recv().expect("batch after commit");
        assert_eq!(&*batch, &[event(1)]);
        db.close().await;
    }

    #[tokio::test]
    async fn dropped_commit_future_still_commits_and_sends() {
        let db = test_db::open().await;
        let feed = ChangeFeed::new();
        let mut rx = feed.subscribe();
        let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
            .await
            .expect("begin");
        tx.record(event(2));
        sqlx::query("INSERT INTO entries (id, measured_at) VALUES (?1, 0)")
            .bind([2_u8; 16].as_slice())
            .execute(&mut *tx)
            .await
            .expect("insert");
        let _timed = tokio::time::timeout(Duration::ZERO, tx.commit()).await;
        let batch = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("recv wait")
            .expect("batch");
        assert_eq!(&*batch, &[event(2)]);
        let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM entries WHERE id = ?1")
            .bind([2_u8; 16].as_slice())
            .fetch_one(&db.pool)
            .await
            .expect("count");
        assert_eq!(stored, 1);
        db.close().await;
    }

    #[tokio::test]
    async fn failed_commit_sends_nothing() {
        let db = test_db::open().await;
        let feed = ChangeFeed::new();
        let mut rx = feed.subscribe();
        let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
            .await
            .expect("begin");
        tx.record(event(3));
        sqlx::query("INSERT INTO entries (id, measured_at) VALUES (?1, 0)")
            .bind([3_u8; 16].as_slice())
            .execute(&mut *tx)
            .await
            .expect("insert");
        sqlx::query("PRAGMA defer_foreign_keys = ON")
            .execute(&mut *tx)
            .await
            .expect("defer");
        sqlx::query(
            "INSERT INTO profile_store (profile_id, position, name, units) VALUES (?1, 0, 'x', 'mg/dL')",
        )
        .bind([9_u8; 16].as_slice())
        .execute(&mut *tx)
        .await
        .expect("orphan store");
        tx.commit().await.expect_err("fk");
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
        let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM entries WHERE id = ?1")
            .bind([3_u8; 16].as_slice())
            .fetch_one(&db.pool)
            .await
            .expect("count");
        assert_eq!(stored, 0);
        let next = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
            .await
            .expect("begin after failed commit");
        next.rollback().await.expect("rollback");
        db.close().await;
    }

    #[tokio::test]
    async fn write_succeeds_with_no_subscribers() {
        let db = test_db::open().await;
        let feed = ChangeFeed::new();
        let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
            .await
            .expect("begin");
        tx.record(event(4));
        tx.commit().await.expect("commit with no receivers");
        db.close().await;
    }

    #[tokio::test]
    async fn lagged_subscriber_resumes() {
        let feed = ChangeFeed::with_capacity(2);
        let mut rx = feed.subscribe();
        feed.send(Arc::from(vec![event(1)]));
        feed.send(Arc::from(vec![event(2)]));
        feed.send(Arc::from(vec![event(3)]));
        let lagged = rx.recv().await;
        assert!(matches!(lagged, Err(RecvError::Lagged(_))), "{lagged:?}");
        let retained = rx.recv().await.expect("retained batch");
        assert_eq!(&*retained, &[event(2)]);
        let last = rx.recv().await.expect("last batch");
        assert_eq!(&*last, &[event(3)]);
    }
}
