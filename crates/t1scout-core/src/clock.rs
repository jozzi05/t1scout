//! The wall clock and the change cursor (ADR 0006 §6).
//!
//! [`Clock`] is the wall clock and may jump backwards. Strict monotonicity belongs to [`tick`]: it hands out
//! `max(now, last + 1)` from the single `change_clock` row inside the caller's `BEGIN IMMEDIATE` transaction, so
//! SQLite's single writer serialises concurrent writers and a rollback returns the tick.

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

/// Advances the change cursor and returns it: `max(now, last + 1)`. Call once per document, inside the caller's
/// `BEGIN IMMEDIATE` transaction, so the tick commits or rolls back with the document.
///
/// Once `last` is `i64::MAX` no row matches and this returns `RowNotFound`: the cursor never wraps and `last` is
/// left unchanged. Anything that raises `last` directly (the import) must keep it within the instant range.
///
/// Callers must map every error from this function, `RowNotFound` included, to an internal server error
/// (500), never to 404: it means the write failed, not that a document is missing.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first caller is the entries service (#126)")
)]
pub(crate) async fn tick(
    conn: &mut SqliteConnection,
    now: EpochMillis,
) -> Result<EpochMillis, sqlx::Error> {
    let last: i64 = sqlx::query_scalar(
        "UPDATE change_clock SET last = max(?1, last + 1) \
         WHERE id = 1 AND last < 9223372036854775807 RETURNING last",
    )
    .bind(now.get())
    .fetch_one(conn)
    .await?;
    Ok(EpochMillis::new(last))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use sqlx::SqlitePool;

    use super::*;
    use crate::test_db;

    const T: i64 = 1_768_464_000_000;

    async fn tick_at(pool: &SqlitePool, now: i64) -> i64 {
        let mut tx = pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .expect("transaction should begin");
        let at = tick(&mut tx, EpochMillis::new(now))
            .await
            .expect("tick should succeed");
        tx.commit().await.expect("commit should succeed");
        at.get()
    }

    async fn last(pool: &SqlitePool) -> i64 {
        sqlx::query_scalar("SELECT last FROM change_clock WHERE id = 1")
            .fetch_one(pool)
            .await
            .expect("change_clock row should exist")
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
    async fn one_tick_per_document_in_one_transaction() {
        let db = test_db::open().await;
        let mut tx = db
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .expect("transaction should begin");
        let mut ticks = Vec::with_capacity(5000);
        for _ in 0..5000 {
            ticks.push(
                tick(&mut tx, EpochMillis::new(T))
                    .await
                    .expect("tick should succeed")
                    .get(),
            );
        }
        tx.commit().await.expect("commit should succeed");

        assert_eq!(ticks, (T..T + 5000).collect::<Vec<_>>());
        assert_eq!(last(&db.pool).await, T + 4999);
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
    async fn rolled_back_tick_is_returned() {
        let db = test_db::open().await;
        let mut tx = db
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .expect("transaction should begin");
        assert_eq!(
            tick(&mut tx, EpochMillis::new(T))
                .await
                .expect("tick should succeed")
                .get(),
            T
        );
        tx.rollback().await.expect("rollback should succeed");

        assert_eq!(tick_at(&db.pool, T).await, T);
        assert_eq!(last(&db.pool).await, T);
        db.close().await;
    }

    #[tokio::test]
    async fn tick_at_max_errors_and_keeps_last() {
        let db = test_db::open().await;
        sqlx::query("UPDATE change_clock SET last = 9223372036854775807 WHERE id = 1")
            .execute(&db.pool)
            .await
            .expect("cursor should be set");

        let mut tx = db
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .expect("transaction should begin");
        let result = tick(&mut tx, EpochMillis::new(T)).await;
        assert!(
            matches!(result, Err(sqlx::Error::RowNotFound)),
            "{result:?}"
        );
        tx.rollback().await.expect("rollback should succeed");

        assert_eq!(last(&db.pool).await, i64::MAX);
        db.close().await;
    }

    /// Runs 8 tasks of 100 single-tick transactions; task `k` ticks with `now = now_of(k)`.
    async fn concurrent_ticks(pool: &SqlitePool, now_of: fn(i64) -> i64) -> Vec<Vec<i64>> {
        let tasks: Vec<_> = (0..8)
            .map(|k| {
                let pool = pool.clone();
                tokio::spawn(async move {
                    let mut ticks = Vec::with_capacity(100);
                    for _ in 0..100 {
                        ticks.push(tick_at(&pool, now_of(k)).await);
                    }
                    ticks
                })
            })
            .collect();
        let mut all = Vec::with_capacity(8);
        for task in tasks {
            all.push(task.await.expect("task should finish"));
        }
        all
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_writers_never_share_a_tick() {
        let db = test_db::open().await;
        let per_task = concurrent_ticks(&db.pool, |_| T).await;

        let mut all: Vec<i64> = per_task.into_iter().flatten().collect();
        assert_eq!(all.len(), 800);
        all.sort_unstable();
        assert_eq!(all, (T..T + 800).collect::<Vec<_>>());
        db.close().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_writers_with_backwards_clocks() {
        let db = test_db::open().await;
        let per_task = concurrent_ticks(&db.pool, |k| T - k * 60_000).await;

        for ticks in &per_task {
            assert!(ticks.windows(2).all(|pair| pair[0] < pair[1]), "{ticks:?}");
        }
        let all: Vec<i64> = per_task.into_iter().flatten().collect();
        assert_eq!(all.len(), 800);
        assert_eq!(all.iter().collect::<HashSet<_>>().len(), 800);
        assert_eq!(Some(last(&db.pool).await), all.iter().copied().max());
        db.close().await;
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
