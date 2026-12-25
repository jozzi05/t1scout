//! The wall clock and the change cursor (ADR 0006 §6).
//!
//! [`Clock`] is the wall clock and may jump backwards. Strict monotonicity belongs to [`tick`]: inside the caller's
//! `BEGIN IMMEDIATE` transaction it reserves one block of consecutive stamps for all documents of a write request,
//! starting at `max(now, last + 1)`, from the single `change_clock` row. One statement per request, not one per
//! document: a 5 000-entry upload costs one round trip for its stamps. SQLite's single writer serialises concurrent
//! writers, so block order is commit order, and a rollback hands the whole block back.
//!
//! Stamps stay below [`EpochMillis::HTTP_DATE_LIMIT`] (year 10000): v3 history sends the largest stamp as an HTTP
//! date. The UPDATE only matches when the whole block fits, and the table's CHECK rejects any other writer that goes
//! past it. An exhausted clock is an error, never a wrap or a clamp.

use std::num::NonZeroU32;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sqlx::SqliteConnection;

use crate::time::EpochMillis;

/// Wall-clock source: `System` in production, `Fixed` in tests (set, moved backwards, shared across tasks).
#[derive(Debug, Clone)]
pub enum Clock {
    System,
    Fixed(Arc<AtomicI64>),
}

impl Clock {
    pub fn fixed(at: EpochMillis) -> Self {
        Self::Fixed(Arc::new(AtomicI64::new(at.get())))
    }

    /// Sets a `Fixed` clock for all its clones; it may move backwards. Does nothing on `System`.
    pub fn set(&self, at: EpochMillis) {
        if let Self::Fixed(ms) = self {
            ms.store(at.get(), Ordering::SeqCst);
        }
    }

    /// Current time. A system clock before 1970 reads as 0, one beyond `i64::MAX` ms as `i64::MAX`.
    pub fn now(&self) -> EpochMillis {
        match self {
            Self::System => {
                let ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |since| {
                        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
                    });
                EpochMillis::new(ms)
            }
            Self::Fixed(ms) => EpochMillis::new(ms.load(Ordering::SeqCst)),
        }
    }
}

/// Largest stamp count [`tick`] accepts. Equal to the largest per-request row cap (treatments: two rows per v1
/// document, KD-29). A new `tick` caller must add the same compile-time assertion as the repositories.
pub(crate) const MAX_STAMPS_PER_TICK: u32 = 20_000;

/// Why [`tick`] failed. Callers map every variant (`Exhausted`, `TooMany`, `Db`) to an internal server error (500),
/// never to 404 or 400: the write failed, not the request.
#[derive(Debug, thiserror::Error)]
pub(crate) enum TickError {
    /// The block would reach [`EpochMillis::HTTP_DATE_LIMIT`]; `last` is unchanged.
    #[error("change clock exhausted: stamps must stay below 10000-01-01")]
    Exhausted,
    /// A caller bug: `n` is above [`MAX_STAMPS_PER_TICK`]. `last` is unchanged and no SQL ran.
    #[error("{n} change stamps requested in one tick, more than {MAX_STAMPS_PER_TICK}")]
    TooMany { n: NonZeroU32 },
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// `count` consecutive change stamps starting at `first`, reserved by one [`tick`]. Built only in this module, so
/// the last stamp is always below [`EpochMillis::HTTP_DATE_LIMIT`] and no arithmetic here can overflow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamps {
    first: EpochMillis,
    count: NonZeroU32,
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the block bounds are read by the clock tests only"
    )
)]
impl Stamps {
    fn new(first: EpochMillis, count: NonZeroU32) -> Self {
        debug_assert!(
            first.get() >= 0
                && first.get() <= EpochMillis::HTTP_DATE_LIMIT.get() - i64::from(count.get()),
            "a block must lie in 0..HTTP_DATE_LIMIT"
        );
        Self { first, count }
    }

    pub(crate) fn first(self) -> EpochMillis {
        self.first
    }

    pub(crate) fn last(self) -> EpochMillis {
        EpochMillis::new(self.first.get() + i64::from(self.count.get()) - 1)
    }

    pub(crate) fn count(self) -> NonZeroU32 {
        self.count
    }

    /// The stamps in increasing order, one per written row.
    pub(crate) fn iter(self) -> StampsIter {
        StampsIter {
            first: self.first.get(),
            offsets: 0..self.count.get(),
        }
    }
}

impl IntoIterator for Stamps {
    type Item = EpochMillis;
    type IntoIter = StampsIter;

    fn into_iter(self) -> StampsIter {
        self.iter()
    }
}

/// Iterator over the stamps of a [`Stamps`] block.
#[derive(Debug, Clone)]
pub(crate) struct StampsIter {
    first: i64,
    offsets: Range<u32>,
}

impl Iterator for StampsIter {
    type Item = EpochMillis;

    fn next(&mut self) -> Option<EpochMillis> {
        self.offsets
            .next()
            .map(|i| EpochMillis::new(self.first + i64::from(i)))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.offsets.size_hint()
    }
}

impl ExactSizeIterator for StampsIter {}

/// Reserves `n` consecutive change stamps for one write request: `max(now, last + 1) ..= max(now, last + 1) + n - 1`.
/// Call it once per request, with `n` = the number of rows written (documents of one request that
/// update one row share its stamp), inside the caller's `BEGIN IMMEDIATE` transaction, so the block commits or rolls
/// back with the rows.
///
/// Stamps are unique and strictly increasing across calls, and consecutive within a block. Readers rely only on
/// that order (v3-history-011): gaps between blocks, and reserved stamps a caller leaves unused, are allowed.
///
/// Like Nightscout's per-document `max(now, last + 1)` (v3-common-053), the cursor can run ahead of the wall clock:
/// each block ends at most `n - 1` ms after `max(now, last + 1)`, and back-to-back blocks add up (the drift is about
/// the stamps reserved minus the milliseconds elapsed), shrinking again as the wall clock catches up. Ahead is the
/// safe direction for clients polling with `lastModified`: they may get a row again, never miss one. Since the
/// cursor never goes back, `n` must be the real row count.
///
/// `n` is never 0: an empty request writes nothing and never reaches `tick`. `n` must be at most
/// [`MAX_STAMPS_PER_TICK`]; a larger count is a caller bug and returns [`TickError::TooMany`] without running SQL
/// or changing `last`. The per-request document cap is checked earlier with a 400; a document count that then fails
/// to convert to `NonZeroU32` is a bug (500).
///
/// When the block would reach [`EpochMillis::HTTP_DATE_LIMIT`] (a wall clock or cursor near year 10000) this returns
/// [`TickError::Exhausted`] and leaves `last` unchanged.
pub(crate) async fn tick(
    conn: &mut SqliteConnection,
    now: EpochMillis,
    n: NonZeroU32,
) -> Result<Stamps, TickError> {
    if n.get() > MAX_STAMPS_PER_TICK {
        return Err(TickError::TooMany { n });
    }
    // `first + n - 1 < limit` is written as `first <= limit - n` so no expression can overflow into REAL: `last + 1`
    // is bounded by the CHECK, `limit - n` by `n <= MAX_STAMPS_PER_TICK`, and the SET runs only on a row where the
    // block fits.
    let first: Option<i64> = sqlx::query_scalar(
        "UPDATE change_clock SET last = max(?1, last + 1) + ?2 - 1 \
         WHERE id = 1 AND max(?1, last + 1) <= ?3 - ?2 \
         RETURNING last - ?2 + 1",
    )
    .bind(now.get())
    .bind(i64::from(n.get()))
    .bind(EpochMillis::HTTP_DATE_LIMIT.get())
    .fetch_optional(conn)
    .await?;
    let first = first.ok_or(TickError::Exhausted)?;
    Ok(Stamps::new(EpochMillis::new(first), n))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use sqlx::SqlitePool;

    use super::*;
    use crate::test_db;

    const T: i64 = 1_768_464_000_000;
    const LIMIT: i64 = EpochMillis::HTTP_DATE_LIMIT.get();

    fn n(count: u32) -> NonZeroU32 {
        NonZeroU32::new(count).expect("count should be non-zero")
    }

    fn values(stamps: Stamps) -> Vec<i64> {
        stamps.iter().map(EpochMillis::get).collect()
    }

    /// Reserves `count` stamps in its own committed transaction and returns them.
    async fn reserve(pool: &SqlitePool, now: i64, count: u32) -> Stamps {
        let mut tx = pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .expect("transaction should begin");
        let stamps = tick(&mut tx, EpochMillis::new(now), n(count))
            .await
            .expect("tick should succeed");
        tx.commit().await.expect("commit should succeed");
        stamps
    }

    async fn tick_at(pool: &SqlitePool, now: i64) -> i64 {
        let stamps = reserve(pool, now, 1).await;
        assert_eq!(stamps.first(), stamps.last());
        stamps.first().get()
    }

    /// Runs `tick` in a transaction that is rolled back.
    async fn try_reserve(pool: &SqlitePool, now: i64, count: u32) -> Result<Stamps, TickError> {
        let mut tx = pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .expect("transaction should begin");
        let result = tick(&mut tx, EpochMillis::new(now), n(count)).await;
        tx.rollback().await.expect("rollback should succeed");
        result
    }

    /// Runs `tick` in a `BEGIN IMMEDIATE` transaction that is committed even if `tick` fails.
    async fn tick_committed(pool: &SqlitePool, now: i64, count: u32) -> Result<Stamps, TickError> {
        let mut tx = pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .expect("transaction should begin");
        let result = tick(&mut tx, EpochMillis::new(now), n(count)).await;
        tx.commit().await.expect("commit should succeed");
        result
    }

    async fn last(pool: &SqlitePool) -> i64 {
        sqlx::query_scalar("SELECT last FROM change_clock WHERE id = 1")
            .fetch_one(pool)
            .await
            .expect("change_clock row should exist")
    }

    async fn set_last(pool: &SqlitePool, value: i64) {
        sqlx::query("UPDATE change_clock SET last = ?1 WHERE id = 1")
            .bind(value)
            .execute(pool)
            .await
            .expect("cursor should be set");
    }

    #[tokio::test]
    async fn change_clock_table_is_strict_single_row() {
        let db = test_db::open().await;
        let strict: i64 =
            sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = 'change_clock'")
                .fetch_one(&db.pool)
                .await
                .expect("change_clock should exist");
        assert_eq!(strict, 1);
        assert_eq!(last(&db.pool).await, 0);

        let second_row = sqlx::query("INSERT INTO change_clock (id, last) VALUES (2, 0)")
            .execute(&db.pool)
            .await;
        assert!(second_row.is_err(), "a second row must fail the CHECK");
        let negative = sqlx::query("UPDATE change_clock SET last = -1 WHERE id = 1")
            .execute(&db.pool)
            .await;
        assert!(negative.is_err(), "a negative cursor must fail the CHECK");
        assert_eq!(last(&db.pool).await, 0);
        db.close().await;
    }

    #[tokio::test]
    async fn check_rejects_last_at_or_above_the_limit() {
        let db = test_db::open().await;
        for value in [LIMIT, LIMIT + 1, i64::MAX] {
            let result = sqlx::query("UPDATE change_clock SET last = ?1 WHERE id = 1")
                .bind(value)
                .execute(&db.pool)
                .await;
            assert!(result.is_err(), "last = {value} must fail the CHECK");
        }
        assert_eq!(last(&db.pool).await, 0);

        set_last(&db.pool, LIMIT - 1).await;
        assert_eq!(last(&db.pool).await, LIMIT - 1);
        db.close().await;
    }

    #[tokio::test]
    async fn tick_takes_wall_clock_when_ahead() {
        let db = test_db::open().await;
        assert_eq!(tick_at(&db.pool, T).await, T);
        db.close().await;
    }

    #[tokio::test]
    async fn tick_is_strictly_increasing_with_frozen_clock() {
        let db = test_db::open().await;
        assert_eq!(tick_at(&db.pool, T).await, T);
        assert_eq!(tick_at(&db.pool, T).await, T + 1);
        assert_eq!(tick_at(&db.pool, T).await, T + 2);
        db.close().await;
    }

    #[tokio::test]
    async fn one_call_reserves_a_block_for_a_batch() {
        let db = test_db::open().await;
        let stamps = reserve(&db.pool, T, 5000).await;
        assert_eq!(stamps.first(), EpochMillis::new(T));
        assert_eq!(stamps.last(), EpochMillis::new(T + 4999));
        assert_eq!(stamps.count(), n(5000));
        assert_eq!(stamps.iter().len(), 5000);
        assert_eq!(values(stamps), (T..T + 5000).collect::<Vec<_>>());
        assert_eq!(last(&db.pool).await, T + 4999);

        assert_eq!(tick_at(&db.pool, T).await, T + 5000);
        db.close().await;
    }

    #[tokio::test]
    async fn tick_accepts_exactly_the_cap() {
        let db = test_db::open().await;
        let stamps = reserve(&db.pool, T, MAX_STAMPS_PER_TICK).await;
        assert_eq!(stamps.first(), EpochMillis::new(T));
        assert_eq!(
            stamps.last(),
            EpochMillis::new(T + i64::from(MAX_STAMPS_PER_TICK) - 1)
        );
        assert_eq!(stamps.count(), n(MAX_STAMPS_PER_TICK));
        assert_eq!(last(&db.pool).await, T + i64::from(MAX_STAMPS_PER_TICK) - 1);
        db.close().await;
    }

    #[tokio::test]
    async fn tick_rejects_above_the_cap_and_leaves_last_unchanged() {
        let db = test_db::open().await;
        set_last(&db.pool, T).await;

        let above = tick_committed(&db.pool, T, MAX_STAMPS_PER_TICK + 1).await;
        assert!(
            matches!(
                above,
                Err(TickError::TooMany { n }) if n.get() == MAX_STAMPS_PER_TICK + 1
            ),
            "{above:?}"
        );
        assert_eq!(last(&db.pool).await, T);

        let huge = tick_committed(&db.pool, T, u32::MAX).await;
        assert!(
            matches!(huge, Err(TickError::TooMany { n }) if n.get() == u32::MAX),
            "{huge:?}"
        );
        assert_eq!(last(&db.pool).await, T);

        assert_eq!(tick_at(&db.pool, T).await, T + 1);
        db.close().await;
    }

    #[tokio::test]
    async fn tick_survives_backwards_wall_clock() {
        let db = test_db::open().await;
        assert_eq!(tick_at(&db.pool, T).await, T);
        assert_eq!(tick_at(&db.pool, T - 3_600_000).await, T + 1);
        assert_eq!(tick_at(&db.pool, T - 1).await, T + 2);
        assert_eq!(tick_at(&db.pool, T + 10).await, T + 10);
        db.close().await;
    }

    #[tokio::test]
    async fn block_after_backwards_wall_clock_continues_above_last() {
        let db = test_db::open().await;
        assert_eq!(values(reserve(&db.pool, T, 3).await), vec![T, T + 1, T + 2]);
        assert_eq!(
            values(reserve(&db.pool, T - 3_600_000, 3).await),
            vec![T + 3, T + 4, T + 5]
        );
        assert_eq!(
            values(reserve(&db.pool, T + 100, 2).await),
            vec![T + 100, T + 101]
        );
        assert_eq!(last(&db.pool).await, T + 101);
        db.close().await;
    }

    #[tokio::test]
    async fn rolled_back_block_is_handed_out_again() {
        let db = test_db::open().await;
        let rolled_back = try_reserve(&db.pool, T, 100)
            .await
            .expect("tick should succeed");
        assert_eq!(values(rolled_back), (T..T + 100).collect::<Vec<_>>());
        assert_eq!(last(&db.pool).await, 0);

        assert_eq!(reserve(&db.pool, T, 100).await, rolled_back);
        assert_eq!(last(&db.pool).await, T + 99);
        db.close().await;
    }

    #[tokio::test]
    async fn block_reaching_the_limit_errors_and_keeps_last() {
        let db = test_db::open().await;
        set_last(&db.pool, LIMIT - 10).await;

        let too_big = try_reserve(&db.pool, T, 10).await;
        assert!(matches!(too_big, Err(TickError::Exhausted)), "{too_big:?}");
        assert_eq!(last(&db.pool).await, LIMIT - 10);

        let fits = reserve(&db.pool, T, 9).await;
        assert_eq!(fits.first(), EpochMillis::new(LIMIT - 9));
        assert_eq!(fits.last(), EpochMillis::new(LIMIT - 1));
        assert_eq!(last(&db.pool).await, LIMIT - 1);

        let exhausted = try_reserve(&db.pool, T, 1).await;
        assert!(
            matches!(exhausted, Err(TickError::Exhausted)),
            "{exhausted:?}"
        );
        assert_eq!(last(&db.pool).await, LIMIT - 1);
        db.close().await;
    }

    #[tokio::test]
    async fn wall_clock_at_or_beyond_the_limit_errors() {
        let db = test_db::open().await;
        assert_eq!(tick_at(&db.pool, T).await, T);
        for now in [LIMIT, i64::MAX] {
            for count in [1, MAX_STAMPS_PER_TICK] {
                let result = try_reserve(&db.pool, now, count).await;
                assert!(
                    matches!(result, Err(TickError::Exhausted)),
                    "now {now}, n {count}: {result:?}"
                );
            }
        }
        let just_fits = try_reserve(&db.pool, LIMIT - 1, 1)
            .await
            .expect("a stamp at LIMIT - 1 should fit");
        assert_eq!(just_fits.first(), EpochMillis::new(LIMIT - 1));
        assert_eq!(last(&db.pool).await, T);
        db.close().await;
    }

    /// Runs 8 tasks of 50 transactions; task `k` reserves `k + 1` stamps per transaction with `now = now_of(k)` and
    /// logs the block inside the same transaction, so `tick_log.seq` is commit order. Returns the blocks per task
    /// and the blocks in commit order.
    async fn concurrent_blocks(
        pool: &SqlitePool,
        now_of: fn(i64) -> i64,
    ) -> (Vec<Vec<Stamps>>, Vec<(i64, i64)>) {
        sqlx::query(
            "CREATE TABLE tick_log (seq INTEGER PRIMARY KEY AUTOINCREMENT, first INTEGER, last INTEGER)",
        )
        .execute(pool)
        .await
        .expect("tick_log should be created");
        let tasks: Vec<_> = (0..8_u32)
            .map(|k| {
                let pool = pool.clone();
                tokio::spawn(async move {
                    let mut blocks = Vec::with_capacity(50);
                    for _ in 0..50 {
                        let mut tx = pool
                            .begin_with("BEGIN IMMEDIATE")
                            .await
                            .expect("transaction should begin");
                        let stamps = tick(&mut tx, EpochMillis::new(now_of(k.into())), n(k + 1))
                            .await
                            .expect("tick should succeed");
                        sqlx::query("INSERT INTO tick_log (first, last) VALUES (?1, ?2)")
                            .bind(stamps.first().get())
                            .bind(stamps.last().get())
                            .execute(&mut *tx)
                            .await
                            .expect("block should be logged");
                        tx.commit().await.expect("commit should succeed");
                        blocks.push(stamps);
                    }
                    blocks
                })
            })
            .collect();
        let mut per_task = Vec::with_capacity(8);
        for task in tasks {
            per_task.push(task.await.expect("task should finish"));
        }
        let in_commit_order = sqlx::query_as("SELECT first, last FROM tick_log ORDER BY seq")
            .fetch_all(pool)
            .await
            .expect("tick_log should be read");
        (per_task, in_commit_order)
    }

    /// Blocks are increasing per task and in commit order, never overlap, and the table holds the last stamp.
    async fn assert_ordered_and_disjoint(
        pool: &SqlitePool,
        per_task: &[Vec<Stamps>],
        in_commit_order: &[(i64, i64)],
    ) -> Vec<i64> {
        for blocks in per_task {
            assert!(
                blocks
                    .windows(2)
                    .all(|pair| pair[0].last() < pair[1].first()),
                "{blocks:?}"
            );
        }
        assert_eq!(in_commit_order.len(), 400);
        assert!(
            in_commit_order
                .windows(2)
                .all(|pair| pair[0].0 <= pair[0].1 && pair[0].1 < pair[1].0),
            "{in_commit_order:?}"
        );
        let all: Vec<i64> = per_task
            .iter()
            .flatten()
            .flat_map(|s| s.iter())
            .map(EpochMillis::get)
            .collect();
        assert_eq!(all.len(), 1800);
        assert_eq!(all.iter().collect::<HashSet<_>>().len(), 1800);
        assert_eq!(Some(last(pool).await), all.iter().copied().max());
        all
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_blocks_never_overlap_and_follow_commit_order() {
        let db = test_db::open().await;
        let (per_task, in_commit_order) = concurrent_blocks(&db.pool, |_| T).await;
        let mut all = assert_ordered_and_disjoint(&db.pool, &per_task, &in_commit_order).await;
        all.sort_unstable();
        assert_eq!(all, (T..T + 1800).collect::<Vec<_>>());
        db.close().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_blocks_with_backwards_clocks() {
        let db = test_db::open().await;
        let (per_task, in_commit_order) = concurrent_blocks(&db.pool, |k| T - k * 60_000).await;
        assert_ordered_and_disjoint(&db.pool, &per_task, &in_commit_order).await;
        db.close().await;
    }

    #[test]
    fn stamps_iterate_in_order() {
        let stamps = Stamps::new(EpochMillis::new(T), n(4));
        assert_eq!(stamps.first(), EpochMillis::new(T));
        assert_eq!(stamps.last(), EpochMillis::new(T + 3));
        assert_eq!(stamps.iter().len(), 4);
        assert_eq!(values(stamps), vec![T, T + 1, T + 2, T + 3]);
        assert_eq!(
            stamps.into_iter().collect::<Vec<_>>(),
            stamps.iter().collect::<Vec<_>>()
        );

        let single = Stamps::new(EpochMillis::new(T), n(1));
        assert_eq!(single.first(), single.last());
        assert_eq!(values(single), vec![T]);
    }

    #[test]
    fn stamps_ending_just_below_the_limit() {
        let stamps = Stamps::new(EpochMillis::new(LIMIT - 1000), n(1000));
        assert_eq!(stamps.last(), EpochMillis::new(LIMIT - 1));
        assert_eq!(stamps.iter().len(), 1000);
        assert_eq!(stamps.iter().last(), Some(EpochMillis::new(LIMIT - 1)));
    }

    #[test]
    fn fixed_clock_returns_and_shares_its_value() {
        let clock = Clock::fixed(EpochMillis::new(T));
        let shared = clock.clone();
        assert_eq!(clock.now(), EpochMillis::new(T));
        clock.set(EpochMillis::new(T + 5));
        assert_eq!(shared.now(), EpochMillis::new(T + 5));
    }

    #[test]
    fn fixed_clock_moves_backwards() {
        let clock = Clock::fixed(EpochMillis::new(T));
        clock.set(EpochMillis::new(T - 3_600_000));
        assert_eq!(clock.now(), EpochMillis::new(T - 3_600_000));
    }

    #[test]
    fn system_clock_is_between_two_system_times() {
        let millis = || {
            let since = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time should be after 1970");
            i64::try_from(since.as_millis()).expect("millis should fit i64")
        };
        let before = millis();
        let now = Clock::System.now().get();
        let after = millis();
        assert!(
            before <= now && now <= after,
            "{before} <= {now} <= {after}"
        );
    }
}
