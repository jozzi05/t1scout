//! Nightscout rows for the shared core entries query fixture.

use sqlx::SqlitePool;
use t1scout_core::entries::query_fixture::{self, SGV_ROWS};

/// Seeds the core fixture, then one `ns_entries` row per entry.
///
/// `date_string_at` is set on most rows, `client_id` on a small subset, `identifier` on a few.
/// `type_text` is `Sensor` when `kind` is `other`, otherwise the core `kind`.
pub(crate) async fn seed_ns(pool: &SqlitePool) {
    query_fixture::seed(pool).await;
    sqlx::query(
        "INSERT INTO ns_entries (
             entry_id, ns_id, id_kind, type_text, sys_time_at, date_string_at, client_id, identifier, app
         )
         SELECT id,
                lower(hex(id)),
                1,
                CASE kind WHEN 'other' THEN 'Sensor' ELSE kind END,
                measured_at,
                CASE WHEN (rowid % 20) != 0 THEN measured_at ELSE NULL END,
                CASE WHEN (rowid % 200) = 0 THEN 'trio-client' ELSE NULL END,
                CASE WHEN (rowid % 150) = 0 THEN printf('ident-%d', rowid) ELSE NULL END,
                'synthetic-app'
         FROM entries",
    )
    .execute(pool)
    .await
    .expect("seed ns_entries");

    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM ns_entries")
        .fetch_one(pool)
        .await
        .expect("ns count");
    assert_eq!(n, SGV_ROWS + 7);
    let with_client: i64 =
        sqlx::query_scalar("SELECT count(*) FROM ns_entries WHERE client_id IS NOT NULL")
            .fetch_one(pool)
            .await
            .expect("client_id count");
    assert!(with_client >= 1, "fixture needs a small client_id subset");
    let with_date_string: i64 =
        sqlx::query_scalar("SELECT count(*) FROM ns_entries WHERE date_string_at IS NOT NULL")
            .fetch_one(pool)
            .await
            .expect("date_string count");
    assert!(
        with_date_string > n / 2,
        "fixture needs date_string_at on most rows"
    );
}
