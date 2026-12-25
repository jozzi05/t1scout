//! Realistic entries query fixture for EXPLAIN tests. Shared with the Nightscout crate through
//! `test-support` so later query slices reuse the same spread.
//!
//! Generated values only: sgv every 5 minutes over 30 days, a few mbg/cal/other rows, a few
//! soft-deleted rows. Seeds `entries` only; Nightscout rows are added in the Nightscout crate.

use sqlx::SqlitePool;

/// Fixture epoch (same `T` as the entries store tests).
pub const T: i64 = 1_768_464_000_000;
/// Five-minute CGM interval.
pub const STEP_MS: i64 = 5 * 60_000;
/// Days of sgv samples.
pub const DAYS: i64 = 30;
/// sgv rows: one every [`STEP_MS`] over [`DAYS`].
pub const SGV_ROWS: i64 = DAYS * 24 * 12;
const _: () = assert!(DAYS >= 30);
const _: () = assert!(SGV_ROWS >= 8_640);

/// Instant of the last sgv sample.
pub const SERIES_END: i64 = T + (SGV_ROWS - 1) * STEP_MS;

/// Four-day window used by `/entries/sgv` (345_600_000 ms).
pub const FOUR_DAY_MS: i64 = 345_600_000;

/// Inserts the realistic spread into `entries`.
#[expect(
    clippy::expect_used,
    reason = "test helper: a failed seed should stop the test"
)]
pub async fn seed(pool: &SqlitePool) {
    sqlx::query(
        "INSERT INTO entries (id, modified_at, server_created_at, deleted_at, measured_at, kind, sgv_mgdl, mbg_mgdl, device)
         SELECT unhex(printf('%032x', x + 1)),
                ?1 + x * ?2,
                ?1 + x * ?2,
                CASE WHEN x % 400 = 0 THEN ?1 + x * ?2 ELSE NULL END,
                ?1 + x * ?2,
                'sgv',
                100.0 + (x % 50),
                NULL,
                'synthetic-cgm'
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
    .bind(SGV_ROWS)
    .execute(pool)
    .await
    .expect("seed sgv entries");

    sqlx::query(
        "INSERT INTO entries (id, modified_at, server_created_at, deleted_at, measured_at, kind, sgv_mgdl, mbg_mgdl, device)
         VALUES
           (unhex(printf('%032x', ?2 + 1)), ?1, ?1, NULL, ?1 + 60000, 'mbg', NULL, 90.0, 'synthetic-meter'),
           (unhex(printf('%032x', ?2 + 2)), ?1, ?1, NULL, ?1 + 120000, 'mbg', NULL, 95.0, 'synthetic-meter'),
           (unhex(printf('%032x', ?2 + 3)), ?1, ?1, NULL, ?1 + 180000, 'cal', NULL, NULL, 'synthetic-cgm'),
           (unhex(printf('%032x', ?2 + 4)), ?1, ?1, NULL, ?1 + 240000, 'cal', NULL, NULL, 'synthetic-cgm'),
           (unhex(printf('%032x', ?2 + 5)), ?1, ?1, NULL, ?1 + 300000, 'other', 110.0, NULL, 'synthetic-cgm'),
           (unhex(printf('%032x', ?2 + 6)), ?1, ?1, NULL, ?1 + 360000, 'other', 111.0, NULL, 'synthetic-cgm'),
           (unhex(printf('%032x', ?2 + 7)), ?1, ?1, ?1, ?1 + 420000, 'mbg', NULL, 88.0, 'synthetic-meter')",
    )
    .bind(T)
    .bind(SGV_ROWS)
    .execute(pool)
    .await
    .expect("seed mbg/cal/other entries");

    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM entries")
        .fetch_one(pool)
        .await
        .expect("entry count");
    assert_eq!(n, SGV_ROWS + 7);
    let deleted: i64 =
        sqlx::query_scalar("SELECT count(*) FROM entries WHERE deleted_at IS NOT NULL")
            .fetch_one(pool)
            .await
            .expect("deleted count");
    assert!(deleted >= 1, "fixture needs a few soft-deleted rows");
}
