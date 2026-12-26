//! Realistic treatments query fixture for EXPLAIN tests. Shared with the Nightscout crate through
//! `test-support` so later query slices reuse the same spread.
//!
//! Generated values only: one treatment every 15 minutes over 30 days, mixed event types, some
//! carbs/insulin, a few mmol/L glucose and target rows, a few soft-deleted rows, and a live
//! `occurred_at` tie. Seeds `treatments` only; Nightscout rows are added in the Nightscout crate.

use sqlx::SqlitePool;

/// Fixture epoch (same `T` as the treatments store tests).
pub const T: i64 = 1_768_464_000_000;
/// Fifteen-minute treatment interval.
pub const STEP_MS: i64 = 15 * 60_000;
/// Days of series samples.
pub const DAYS: i64 = 30;
/// Series rows: one every [`STEP_MS`] over [`DAYS`].
pub const SERIES_ROWS: i64 = DAYS * 24 * 4;
const _: () = assert!(DAYS >= 30);
const _: () = assert!(SERIES_ROWS >= 2_880);

/// Instant of the last series sample.
pub const SERIES_END: i64 = T + (SERIES_ROWS - 1) * STEP_MS;

/// Four-day window used by the default v1 treatments list (345_600_000 ms).
pub const FOUR_DAY_MS: i64 = 345_600_000;

const EXTRA_ROWS: i64 = 8;

/// Inserts the realistic spread into `treatments`.
#[expect(
    clippy::expect_used,
    reason = "test helper: a failed seed should stop the test"
)]
pub async fn seed(pool: &SqlitePool) {
    sqlx::query(
        "INSERT INTO treatments (id, modified_at, server_created_at, deleted_at, occurred_at, event_type, insulin, carbs)
         SELECT unhex(printf('%032x', x + 1)),
                ?1 + x,
                ?1 + x,
                CASE WHEN x % 400 = 0 THEN ?1 + x ELSE NULL END,
                ?1 + x * ?2,
                CASE x % 4
                  WHEN 0 THEN 'Note'
                  WHEN 1 THEN 'Meal Bolus'
                  WHEN 2 THEN 'Temp Basal'
                  ELSE NULL
                END,
                CASE WHEN x % 5 = 0 THEN 1.5 ELSE NULL END,
                CASE WHEN x % 3 = 0 THEN 20.0 ELSE NULL END
         FROM (
           WITH RECURSIVE seq(x) AS (
             SELECT 0
             UNION ALL
             SELECT x + 1 FROM seq WHERE x + 1 < ?3
           )
           SELECT x FROM seq
         )",
    )
    .bind(T)
    .bind(STEP_MS)
    .bind(SERIES_ROWS)
    .execute(pool)
    .await
    .expect("seed series treatments");

    sqlx::query(
        "INSERT INTO treatments (id, modified_at, server_created_at, deleted_at, occurred_at, event_type, carbs, insulin, glucose, glucose_unit, target_top, target_unit)
         VALUES
           (unhex(printf('%032x', ?2 + 1)), ?1 + ?2 + 1, ?1 + ?2 + 1, NULL, ?3, 'Note', 15.0, NULL, NULL, NULL, NULL, NULL),
           (unhex(printf('%032x', ?2 + 2)), ?1 + ?2 + 2, ?1 + ?2 + 2, NULL, ?3, 'Note', NULL, 0.8, NULL, NULL, NULL, NULL),
           (unhex(printf('%032x', ?2 + 3)), ?1 + ?2 + 3, ?1 + ?2 + 3, NULL, ?3 + 60000, 'Notes', NULL, NULL, 5.5, 'mmol/L', NULL, NULL),
           (unhex(printf('%032x', ?2 + 4)), ?1 + ?2 + 4, ?1 + ?2 + 4, NULL, ?3 + 120000, 'Note', NULL, NULL, 5.5, 'mmol/L', NULL, NULL),
           (unhex(printf('%032x', ?2 + 5)), ?1 + ?2 + 5, ?1 + ?2 + 5, NULL, ?3 + 180000, 'Meal Bolus', 30.0, 2.0, NULL, NULL, 5.5, 'mmol/L'),
           (unhex(printf('%032x', ?2 + 6)), ?1 + ?2 + 6, ?1 + ?2 + 6, NULL, ?3 + 240000, 'Temp Basal', NULL, NULL, NULL, NULL, 5.5, 'mmol/L'),
           (unhex(printf('%032x', ?2 + 7)), ?1 + ?2 + 7, ?1 + ?2 + 7, ?1 + ?2 + 7, ?3 + 300000, 'Note', NULL, NULL, NULL, NULL, NULL, NULL),
           (unhex(printf('%032x', ?2 + 8)), ?1 + ?2 + 8, ?1 + ?2 + 8, NULL, ?3 + 360000, '', 0.0, 0.0, NULL, NULL, NULL, NULL)",
    )
    .bind(T)
    .bind(SERIES_ROWS)
    .bind(SERIES_END)
    .execute(pool)
    .await
    .expect("seed extra treatments");

    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM treatments")
        .fetch_one(pool)
        .await
        .expect("treatment count");
    assert_eq!(n, SERIES_ROWS + EXTRA_ROWS);
    let deleted: i64 =
        sqlx::query_scalar("SELECT count(*) FROM treatments WHERE deleted_at IS NOT NULL")
            .fetch_one(pool)
            .await
            .expect("deleted count");
    assert!(deleted >= 1, "fixture needs a few soft-deleted rows");
    let live_ties: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM treatments WHERE occurred_at = ? AND deleted_at IS NULL",
    )
    .bind(SERIES_END)
    .fetch_one(pool)
    .await
    .expect("live tie count");
    assert!(
        live_ties >= 2,
        "fixture needs at least two live rows that share one occurred_at"
    );
}
