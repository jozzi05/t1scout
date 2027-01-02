use sqlx::{Connection, Row, SqlitePool};

use super::query_fixture::{self, FOUR_DAY_MS, SERIES_END, T as FIXTURE_T};
use super::repo::{
    SELECT_SQL, build_delete_query, build_soft_delete_query, insert_binds_per_row,
    insert_rows_per_chunk, patch, patch_binds_per_row, patch_query, patch_rows_per_chunk,
    soft_delete_binds_per_row, soft_delete_rows_per_chunk,
};
use super::*;
use crate::change_feed::{ChangeFeed, Collection, Op};
use crate::clock::DriftWarner;
use crate::db::{WRITE_BINDS_PER_STATEMENT, WriteTx};
use crate::id::IdSource;
use crate::query::sql::explain_search;
use crate::query::test_support::{
    assert_field_map_names_unique, assert_select_columns_unique, assert_table_contract,
};
use crate::query::{
    CmpOp, DEFAULT_STATEMENT_BUDGET, Dir, Field, FieldMap, Filter, NoExt, PageQuery, Query,
    QueryError, SortKey, Table, Value, Visibility, search, search_page,
};
use crate::test_db;
use crate::text::TextTooLong;
use crate::time::{EpochMillis, InstantOutOfRange};

const T: i64 = 1_768_464_000_000;
const LIMIT: i64 = EpochMillis::HTTP_DATE_LIMIT.get();

fn ids() -> IdSource {
    IdSource::sequence(T as u64, 1)
}

fn instant(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant in range")
}

fn finite(f: f64) -> Option<FiniteF64> {
    Some(FiniteF64::try_from(f).expect("finite"))
}

fn text(s: &str) -> BoundedText<1024> {
    BoundedText::new(s.to_owned()).expect("short text")
}

fn values(sgv: f64) -> EntryValues {
    EntryValues {
        measured_at: instant(T),
        utc_offset: None,
        kind: Some(EntryKind::Sgv),
        sgv_mgdl: finite(sgv),
        mbg_mgdl: None,
        direction: Some(Direction::Flat),
        trend: None,
        trend_rate: None,
        delta: None,
        noise: None,
        raw_filtered: None,
        raw_unfiltered: None,
        rssi: None,
        device: Some(text("synthetic-cgm")),
        cal_slope: None,
        cal_intercept: None,
        cal_scale: None,
        is_calibration: None,
    }
}

/// Every column set.
fn full_values() -> EntryValues {
    EntryValues {
        measured_at: instant(T),
        utc_offset: Some(UtcOffsetMinutes::new(120).expect("offset")),
        kind: Some(EntryKind::Cal),
        sgv_mgdl: finite(101.5),
        mbg_mgdl: finite(99.0),
        direction: Some(Direction::RateOutOfRange),
        trend: Some(4),
        trend_rate: finite(-0.25),
        delta: finite(1.5),
        noise: Some(1),
        raw_filtered: finite(150_000.0),
        raw_unfiltered: finite(151_000.0),
        rssi: Some(-60),
        device: Some(text("synthetic-cgm")),
        cal_slope: finite(800.0),
        cal_intercept: finite(30_000.0),
        cal_scale: finite(1.0),
        is_calibration: Some(true),
    }
}

fn insert(id: CoreId, values: EntryValues) -> EntryWrite {
    EntryWrite::Insert {
        id,
        values,
        validity: Validity::Valid,
    }
}

async fn begin_write(pool: &SqlitePool) -> WriteTx {
    WriteTx::begin_for_tests(pool, ChangeFeed::new())
        .await
        .expect("begin")
}

async fn write_at(
    pool: &SqlitePool,
    now: i64,
    writes: &[EntryWrite],
) -> Result<Vec<i64>, EntriesError> {
    let mut tx = begin_write(pool).await;
    let result = write(&mut tx, EpochMillis::new(now), &DriftWarner::new(), writes).await;
    match result {
        Ok(stamps) => {
            tx.commit().await.expect("commit");
            Ok(stamps.into_iter().map(EpochMillis::get).collect())
        }
        Err(err) => {
            tx.rollback().await.expect("rollback");
            Err(err)
        }
    }
}

async fn read(pool: &SqlitePool, id: CoreId) -> Option<Entry> {
    let mut conn = pool.acquire().await.expect("acquire");
    get(&mut conn, id).await.expect("get")
}

async fn last(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT last FROM change_clock")
        .fetch_one(pool)
        .await
        .expect("clock row")
}

#[tokio::test]
async fn entries_tables_are_strict_with_checks() {
    let db = test_db::open().await;
    let strict: i64 =
        sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = 'entries'")
            .fetch_one(&db.pool)
            .await
            .expect("entries exists");
    assert_eq!(strict, 1);
    let insert = "INSERT INTO entries (id, measured_at) VALUES (randomblob(16), 0)";
    sqlx::query(insert)
        .execute(&db.pool)
        .await
        .expect("a minimal row is valid");
    for (column, value) in [
        ("kind", "'SGV'"),
        ("direction", "'up'"),
        ("is_calibration", "2"),
        ("utc_offset_min", "1441"),
        ("measured_at", "253402207201000"),
        ("sgv_mgdl", "9e999"),
        ("device", "printf('%.1025c', 'x')"),
        ("modified_at", "253402300800000"),
    ] {
        let sql = format!("UPDATE entries SET {column} = {value}");
        let result = sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(&db.pool)
            .await;
        let err = result.expect_err(&format!("{column} = {value} must fail its CHECK"));
        assert!(
            err.to_string().contains("CHECK constraint failed"),
            "{column} = {value}: {err}"
        );
    }
    db.close().await;
}

#[tokio::test]
async fn write_stamps_follow_slice_order() {
    let db = test_db::open().await;
    let ids = ids();
    let rows: Vec<CoreId> = (0..3).map(|_| ids.next_id()).collect();
    let writes: Vec<EntryWrite> = rows.iter().map(|id| insert(*id, full_values())).collect();
    assert_eq!(
        write_at(&db.pool, T, &writes).await.expect("write"),
        vec![T, T + 1, T + 2]
    );
    for (i, id) in rows.iter().enumerate() {
        let entry = read(&db.pool, *id).await.expect("stored");
        assert_eq!(entry.values, full_values());
        assert_eq!(entry.modified_at, Some(EpochMillis::new(T + i as i64)));
    }
    db.close().await;
}

/// Create after the wall clock moves back stores `modified_at` and `server_created_at` from the stamp (v3-common-053).
#[tokio::test]
async fn insert_after_backwards_clock_stores_created_and_modified_from_stamp() {
    let db = test_db::open().await;
    let ids = ids();
    let first = ids.next_id();
    write_at(&db.pool, T, &[insert(first, values(100.0))])
        .await
        .expect("first write");
    let second = ids.next_id();
    let now = T - 3_600_000;
    assert_eq!(
        write_at(&db.pool, now, &[insert(second, values(101.0))])
            .await
            .expect("insert after backwards clock"),
        vec![T + 1]
    );
    let stored = read(&db.pool, second).await.expect("stored");
    assert_eq!(stored.modified_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(stored.server_created_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(stored.deleted_at, None);
    assert!(T + 1 > now);
    db.close().await;
}

#[tokio::test]
async fn mixed_slice_stamps_by_slice_index() {
    let db = test_db::open().await;
    let ids = ids();
    let (a, b, c) = (ids.next_id(), ids.next_id(), ids.next_id());
    write_at(&db.pool, T, &[insert(b, values(100.0))])
        .await
        .expect("store B");
    let writes = [
        insert(a, values(101.0)),
        EntryWrite::Patch {
            id: b,
            patch: EntryPatch {
                sgv_mgdl: Change::Set(finite(102.0)),
                ..EntryPatch::default()
            },
            validity: Validity::Valid,
        },
        insert(c, values(103.0)),
    ];
    assert_eq!(
        write_at(&db.pool, T + 10, &writes).await.expect("mixed"),
        vec![T + 10, T + 11, T + 12]
    );
    assert_eq!(
        read(&db.pool, a).await.expect("a").modified_at,
        Some(EpochMillis::new(T + 10))
    );
    assert_eq!(
        read(&db.pool, b).await.expect("b").modified_at,
        Some(EpochMillis::new(T + 11))
    );
    assert_eq!(
        read(&db.pool, c).await.expect("c").modified_at,
        Some(EpochMillis::new(T + 12))
    );
    db.close().await;
}

#[tokio::test]
async fn chunks_cross_boundaries() {
    let db = test_db::open().await;
    let ids = ids();
    let rows: Vec<CoreId> = (0..1000).map(|_| ids.next_id()).collect();
    let inserts: Vec<EntryWrite> = rows.iter().map(|id| insert(*id, values(100.0))).collect();
    write_at(&db.pool, T, &inserts).await.expect("inserts");
    let patches: Vec<EntryWrite> = rows
        .iter()
        .enumerate()
        .map(|(i, id)| EntryWrite::Patch {
            id: *id,
            patch: EntryPatch {
                sgv_mgdl: Change::Set(finite(i as f64)),
                ..EntryPatch::default()
            },
            validity: Validity::Valid,
        })
        .collect();
    write_at(&db.pool, T, &patches).await.expect("patches");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM entries")
        .fetch_one(&db.pool)
        .await
        .expect("count");
    assert_eq!(count, 1000);
    for (i, id) in rows.iter().enumerate() {
        let entry = read(&db.pool, *id).await.expect("stored");
        assert_eq!(entry.values.sgv_mgdl, finite(i as f64));
        assert_eq!(
            entry.modified_at,
            Some(EpochMillis::new(T + 1000 + i as i64))
        );
    }
    db.close().await;
}

#[tokio::test]
async fn patch_of_missing_row_fails() {
    let db = test_db::open().await;
    let patch = EntryWrite::Patch {
        id: ids().next_id(),
        patch: EntryPatch::default(),
        validity: Validity::Valid,
    };
    let result = write_at(&db.pool, T, &[patch]).await;
    assert!(matches!(result, Err(EntriesError::Missing)), "{result:?}");
    assert_eq!(last(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn batch_cap_is_checked_before_the_clock() {
    let db = test_db::open().await;
    let ids = ids();
    let writes: Vec<EntryWrite> = (0..=MAX_WRITE_ENTRIES)
        .map(|_| insert(ids.next_id(), values(100.0)))
        .collect();
    let result = write_at(&db.pool, T, &writes).await;
    assert!(matches!(result, Err(EntriesError::TooMany)), "{result:?}");
    assert_eq!(last(&db.pool).await, 0);
    assert_eq!(
        write_at(&db.pool, T, &[]).await.expect("empty"),
        Vec::<i64>::new()
    );
    assert_eq!(last(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn validity_maps_to_deleted_at() {
    let db = test_db::open().await;
    let ids = ids();
    let (a, b) = (ids.next_id(), ids.next_id());
    let deleted = EntryWrite::Insert {
        id: a,
        values: values(100.0),
        validity: Validity::Deleted,
    };
    write_at(&db.pool, T, &[deleted, insert(b, values(100.0))])
        .await
        .expect("insert");
    assert_eq!(
        read(&db.pool, a).await.expect("a").deleted_at,
        Some(EpochMillis::new(T))
    );

    let patch = |id, validity| EntryWrite::Patch {
        id,
        patch: EntryPatch::default(),
        validity,
    };
    write_at(
        &db.pool,
        T + 10,
        &[patch(a, Validity::Deleted), patch(b, Validity::Deleted)],
    )
    .await
    .expect("patch deleted");
    assert_eq!(
        read(&db.pool, a).await.expect("a").deleted_at,
        Some(EpochMillis::new(T))
    );
    assert_eq!(
        read(&db.pool, b).await.expect("b").deleted_at,
        Some(EpochMillis::new(T + 11))
    );

    write_at(&db.pool, T + 20, &[patch(a, Validity::Valid)])
        .await
        .expect("patch valid");
    assert_eq!(read(&db.pool, a).await.expect("a").deleted_at, None);
    db.close().await;
}

#[tokio::test]
async fn exhausted_clock_is_clock_exhausted() {
    let db = test_db::open().await;
    sqlx::query("UPDATE change_clock SET last = ?1")
        .bind(LIMIT - 1)
        .execute(&db.pool)
        .await
        .expect("set last");
    let result = write_at(&db.pool, T, &[insert(ids().next_id(), values(100.0))]).await;
    assert!(
        matches!(result, Err(EntriesError::ClockExhausted)),
        "{result:?}"
    );
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM entries")
        .fetch_one(&db.pool)
        .await
        .expect("count");
    assert_eq!(rows, 0);
    db.close().await;
}

#[test]
fn kind_and_direction_from_text() {
    assert_eq!(EntryKind::from_type_text("sgv"), EntryKind::Sgv);
    assert_eq!(EntryKind::from_type_text("mbg"), EntryKind::Mbg);
    assert_eq!(EntryKind::from_type_text("cal"), EntryKind::Cal);
    for other in ["SGV", "", "Sensor", "other"] {
        assert_eq!(
            EntryKind::from_type_text(other),
            EntryKind::Other,
            "{other:?}"
        );
    }
    for (direction, name) in Direction::ALL {
        if direction != Direction::Other {
            assert_eq!(Direction::from_text(name), direction);
            assert_eq!(direction.as_str(), name);
        }
    }
    for other in ["up", "flat", "other", ""] {
        assert_eq!(Direction::from_text(other), Direction::Other, "{other:?}");
    }
}

#[tokio::test]
async fn patch_keeps_unsent_columns() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, full_values())])
        .await
        .expect("insert");
    let patch = EntryPatch {
        sgv_mgdl: Change::Set(finite(140.0)),
        delta: Change::Set(None),
        ..EntryPatch::default()
    };
    write_at(
        &db.pool,
        T + 5,
        &[EntryWrite::Patch {
            id,
            patch,
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("patch");
    let entry = read(&db.pool, id).await.expect("stored");
    let expected = EntryValues {
        sgv_mgdl: finite(140.0),
        delta: None,
        ..full_values()
    };
    assert_eq!(entry.values, expected);
    db.close().await;
}

#[tokio::test]
async fn patch_sets_modified_at_keeps_created() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, values(100.0))])
        .await
        .expect("insert");
    let patch = EntryWrite::Patch {
        id,
        patch: EntryPatch::default(),
        validity: Validity::Valid,
    };
    write_at(&db.pool, T + 5, &[patch]).await.expect("patch");
    let entry = read(&db.pool, id).await.expect("stored");
    assert_eq!(entry.modified_at, Some(EpochMillis::new(T + 5)));
    assert_eq!(entry.server_created_at, Some(EpochMillis::new(T)));
    db.close().await;
}

#[test]
fn bounded_types_match_the_checks() {
    assert!(BoundedText::<1024>::new("x".repeat(1024)).is_ok());
    let accented = BoundedText::<1024>::new("é".repeat(1024)).expect("1 024 chars in 2 048 bytes");
    assert_eq!(accented.as_str().len(), 2048);
    assert_eq!(
        BoundedText::<1024>::new("x".repeat(1025)),
        Err(TextTooLong { max: 1024 })
    );
    assert_eq!(
        BoundedText::<1024>::new("é".repeat(1025)),
        Err(TextTooLong { max: 1024 })
    );
    assert!(BoundedText::<1024>::new("\u{0}abc".to_owned()).is_ok());

    assert_eq!(
        DocInstant::new(DocInstant::MIN).map(|i| i.get().get()),
        Ok(DocInstant::MIN)
    );
    assert_eq!(
        DocInstant::new(DocInstant::MAX).map(|i| i.get().get()),
        Ok(DocInstant::MAX)
    );
    assert_eq!(DocInstant::new(DocInstant::MIN - 1), Err(InstantOutOfRange));
    assert_eq!(DocInstant::new(DocInstant::MAX + 1), Err(InstantOutOfRange));
}

fn bounds_values(measured_at: i64, offset: i16, device: String, real: f64) -> EntryValues {
    EntryValues {
        measured_at: instant(measured_at),
        utc_offset: Some(UtcOffsetMinutes::new(offset).expect("offset")),
        kind: Some(EntryKind::Sgv),
        sgv_mgdl: finite(real),
        mbg_mgdl: finite(real),
        direction: Some(Direction::Flat),
        trend: None,
        trend_rate: finite(real),
        delta: finite(real),
        noise: None,
        raw_filtered: finite(real),
        raw_unfiltered: finite(real),
        rssi: None,
        device: Some(BoundedText::new(device).expect("device")),
        cal_slope: finite(real),
        cal_intercept: finite(real),
        cal_scale: finite(real),
        is_calibration: None,
    }
}

#[tokio::test]
async fn rust_bounds_are_storable() {
    let db = test_db::open().await;
    let ids = ids();
    let min_id = ids.next_id();
    let max_id = ids.next_id();
    let min_values = bounds_values(DocInstant::MIN, -1440, "é".repeat(1024), f64::MAX);
    let max_values = bounds_values(DocInstant::MAX, 1440, "\u{0}abc".to_owned(), -f64::MAX);
    write_at(
        &db.pool,
        T,
        &[
            insert(min_id, min_values.clone()),
            insert(max_id, max_values.clone()),
        ],
    )
    .await
    .expect("bounds are storable");
    assert_eq!(
        read(&db.pool, min_id).await.expect("min row").values,
        min_values
    );
    assert_eq!(
        read(&db.pool, max_id).await.expect("max row").values,
        max_values
    );
    db.close().await;
}

#[tokio::test]
async fn write_chunk_stays_below_sqlite_variable_limit() {
    const SQLITE_MAX_VARIABLE_NUMBER: usize = 32_766;
    const { assert!(WRITE_BINDS_PER_STATEMENT <= SQLITE_MAX_VARIABLE_NUMBER) };
    assert_eq!(insert_binds_per_row(), 22);
    assert_eq!(patch_binds_per_row(), 22);
    assert_eq!(insert_rows_per_chunk(), 372);
    assert_eq!(patch_rows_per_chunk(), 372);
    assert!(insert_rows_per_chunk() * insert_binds_per_row() <= WRITE_BINDS_PER_STATEMENT);
    assert!(patch_rows_per_chunk() * patch_binds_per_row() <= WRITE_BINDS_PER_STATEMENT);

    // The library guarantee the constant relies on, checked once: the bundled SQLite takes 32 766 binds, not more.
    let db = test_db::open().await;
    for (binds, ok) in [
        (SQLITE_MAX_VARIABLE_NUMBER, true),
        (SQLITE_MAX_VARIABLE_NUMBER + 1, false),
    ] {
        let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new("SELECT count(*) FROM (");
        query.push_values(0..binds, |mut row, i| {
            row.push_bind(i as i64);
        });
        query.push(")");
        let result = query.build().fetch_one(&db.pool).await;
        assert_eq!(result.is_ok(), ok, "{binds} binds: {result:?}");
    }
    db.close().await;
}

async fn query_plan(pool: &SqlitePool, sql: impl AsRef<str>, binds: usize) -> String {
    let sql = sql.as_ref();
    let mut query = sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")));
    for _ in 0..binds {
        query = query.bind(Option::<i64>::None);
    }
    let rows = query
        .fetch_all(pool)
        .await
        .expect("EXPLAIN QUERY PLAN should run");
    let details: Vec<String> = rows
        .iter()
        .map(|row| sqlx::Row::get(row, "detail"))
        .collect();
    details.join("\n")
}

fn dummy_id(i: usize) -> CoreId {
    let mut bytes = [0_u8; 16];
    bytes[8..].copy_from_slice(&u64::try_from(i).expect("small").to_be_bytes());
    CoreId::from_bytes(bytes)
}

fn dummy_patch_rows(n: usize) -> (Vec<CoreId>, EntryPatch) {
    let ids = (0..n).map(dummy_id).collect();
    let patch = EntryPatch {
        sgv_mgdl: Change::Set(finite(1.0)),
        ..EntryPatch::default()
    };
    (ids, patch)
}

fn assert_pk_search(plan: &str) {
    let search = plan.lines().any(|line| {
        line.starts_with("SEARCH entries USING ")
            && line.ends_with("sqlite_autoindex_entries_1 (id=?)")
    });
    assert!(search, "{plan}");
    assert!(
        !plan.lines().any(|line| line.starts_with("SCAN entries")),
        "{plan}"
    );
}

async fn populate_entries(pool: &SqlitePool, n: i64) {
    sqlx::query(
        "INSERT INTO entries (id, measured_at, modified_at, server_created_at, kind, sgv_mgdl, device)
         WITH RECURSIVE seq(i) AS (
           SELECT 0
           UNION ALL
           SELECT i + 1 FROM seq WHERE i + 1 < ?1
         )
         SELECT unhex(printf('%032x', i)), ?2, ?2, ?2, 'sgv', 100.0, 'synthetic-cgm' FROM seq",
    )
    .bind(n)
    .bind(T)
    .execute(pool)
    .await
    .expect("populate entries");
}

async fn plan_patch_chunk(pool: &SqlitePool, rows: usize) -> String {
    let (ids, patch_row) = dummy_patch_rows(rows);
    let chunk: Vec<_> = ids
        .iter()
        .map(|id| (id, &patch_row, Validity::Valid, T))
        .collect();
    let query = patch_query(&chunk);
    query_plan(pool, query.sql(), rows * patch_binds_per_row()).await
}

#[tokio::test]
async fn explain_query_plans_use_indexes() {
    let db = test_db::open().await;
    let get_plan = query_plan(&db.pool, SELECT_SQL.as_str(), 1).await;
    assert!(
        get_plan.contains("USING INDEX sqlite_autoindex_entries_1 (id=?)"),
        "{get_plan}"
    );
    db.close().await;
}

#[tokio::test]
async fn patch_plans_pk_search_with_and_without_stats() {
    let db = test_db::open().await;
    populate_entries(&db.pool, 2_000).await;
    let full = patch_rows_per_chunk();

    let before = plan_patch_chunk(&db.pool, full).await;
    assert_pk_search(&before);

    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    let stats: i64 = sqlx::query_scalar("SELECT count(*) FROM sqlite_stat1 WHERE tbl = 'entries'")
        .fetch_one(&db.pool)
        .await
        .expect("sqlite_stat1");
    assert!(stats > 0, "ANALYZE should write sqlite_stat1 for entries");

    let after = plan_patch_chunk(&db.pool, full).await;
    assert_pk_search(&after);
    let half = plan_patch_chunk(&db.pool, full / 2).await;
    assert_pk_search(&half);
    let one = plan_patch_chunk(&db.pool, 1).await;
    assert_pk_search(&one);
    db.close().await;
}

#[tokio::test]
async fn patch_full_and_partial_chunks_on_analyzed_table() {
    let db = test_db::open().await;
    populate_entries(&db.pool, 2_000).await;
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");

    let ids: Vec<CoreId> = sqlx::query_scalar("SELECT id FROM entries ORDER BY id")
        .fetch_all(&db.pool)
        .await
        .expect("ids");
    let full = patch_rows_per_chunk();
    let partial = 10;
    let first = 1;
    let last = first + full + partial - 1;
    let middle = first + (full + partial) / 2;
    assert!(last + 1 < ids.len());

    let writes: Vec<EntryWrite> = ids[first..=last]
        .iter()
        .enumerate()
        .map(|(i, id)| EntryWrite::Patch {
            id: *id,
            patch: EntryPatch {
                sgv_mgdl: Change::Set(finite(200.0 + i as f64)),
                ..EntryPatch::default()
            },
            validity: Validity::Valid,
        })
        .collect();
    let stamps: Vec<EpochMillis> = (0..writes.len())
        .map(|i| EpochMillis::new(T + 1_000 + i64::try_from(i).expect("small")))
        .collect();
    let mut tx = begin_write(&db.pool).await;
    let affected = patch(&mut tx, &writes, &stamps).await.expect("patch");
    tx.commit().await.expect("commit");
    assert_eq!(affected, u64::try_from(writes.len()).expect("small"));

    for (offset, idx) in [(0, first), (middle - first, middle), (last - first, last)] {
        let entry = read(&db.pool, ids[idx]).await.expect("patched");
        assert_eq!(entry.values.sgv_mgdl, finite(200.0 + offset as f64));
        assert_eq!(
            entry.modified_at,
            Some(EpochMillis::new(
                T + 1_000 + i64::try_from(offset).expect("small")
            ))
        );
    }
    for idx in [first - 1, last + 1] {
        let entry = read(&db.pool, ids[idx]).await.expect("neighbour");
        assert_eq!(entry.values.sgv_mgdl, finite(100.0));
        assert_eq!(entry.modified_at, Some(EpochMillis::new(T)));
    }
    db.close().await;
}

#[tokio::test]
async fn migration_creates_query_indexes() {
    let db = test_db::open().await;
    let indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('entries') ORDER BY name")
            .fetch_all(&db.pool)
            .await
            .expect("index list");
    assert_eq!(
        indexes,
        [
            "entries_kind_measured_at",
            "entries_measured_at",
            "entries_modified_at",
            "sqlite_autoindex_entries_1"
        ]
    );
    db.close().await;
}

#[tokio::test]
async fn entries_write_shares_the_callers_warner() {
    let db = test_db::open().await;
    let ids = ids();
    write_at(
        &db.pool,
        T + 600_000,
        &[insert(ids.next_id(), values(100.0))],
    )
    .await
    .expect("advance clock");

    let warner = DriftWarner::new();
    let now = EpochMillis::new(T);
    let mut tx = begin_write(&db.pool).await;
    let stamps = write(
        &mut tx,
        now,
        &warner,
        &[insert(ids.next_id(), values(101.0))],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    let last = *stamps.last().expect("stamp");
    assert!(DriftWarner::new().maybe_warn(last, now));
    assert!(!warner.maybe_warn(last, now));
    db.close().await;
}

async fn soft_delete_at(
    pool: &SqlitePool,
    now: i64,
    ids: &[CoreId],
) -> Result<Vec<i64>, EntriesError> {
    let mut tx = begin_write(pool).await;
    let result = soft_delete(&mut tx, EpochMillis::new(now), &DriftWarner::new(), ids).await;
    match result {
        Ok(stamps) => {
            tx.commit().await.expect("commit");
            Ok(stamps.into_iter().map(EpochMillis::get).collect())
        }
        Err(err) => {
            tx.rollback().await.expect("rollback");
            Err(err)
        }
    }
}

#[tokio::test]
async fn soft_delete_ticks_once_stamps_in_order() {
    let db = test_db::open().await;
    let ids = ids();
    let a = ids.next_id();
    let b = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[insert(a, values(100.0)), insert(b, values(101.0))],
    )
    .await
    .expect("insert");
    let stamps = soft_delete_at(&db.pool, T + 100, &[a, b])
        .await
        .expect("soft_delete");
    assert_eq!(stamps, vec![T + 100, T + 101]);
    assert_eq!(
        read(&db.pool, a).await.expect("a").modified_at,
        Some(EpochMillis::new(T + 100))
    );
    assert_eq!(
        read(&db.pool, b).await.expect("b").modified_at,
        Some(EpochMillis::new(T + 101))
    );
    assert_eq!(last(&db.pool).await, T + 101);
    db.close().await;
}

#[tokio::test]
async fn soft_delete_again_keeps_first_deleted_at() {
    let db = test_db::open().await;
    let ids = ids();
    let a = ids.next_id();
    let b = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[insert(a, values(100.0)), insert(b, values(101.0))],
    )
    .await
    .expect("insert");
    sqlx::query("UPDATE entries SET deleted_at = ?1 WHERE id = ?2")
        .bind(T - 5)
        .bind(b.as_bytes().to_vec())
        .execute(&db.pool)
        .await
        .expect("pre-delete B");
    let stamps = soft_delete_at(&db.pool, T + 100, &[a, b])
        .await
        .expect("soft_delete");
    assert_eq!(stamps, vec![T + 100, T + 101]);
    let stored_a = read(&db.pool, a).await.expect("a");
    let stored_b = read(&db.pool, b).await.expect("b");
    assert_eq!(stored_a.deleted_at, Some(EpochMillis::new(T + 100)));
    assert_eq!(stored_b.modified_at, Some(EpochMillis::new(T + 101)));
    assert_eq!(stored_b.deleted_at, Some(EpochMillis::new(T - 5)));
    db.close().await;
}

/// Soft delete after the wall clock moves back stores `deleted_at` from the stamp (v3-doc-061).
#[tokio::test]
async fn soft_delete_after_backwards_clock_stores_deleted_at_from_stamp() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, values(100.0))])
        .await
        .expect("insert");
    let now = T - 3_600_000;
    assert_eq!(
        soft_delete_at(&db.pool, now, &[id])
            .await
            .expect("soft_delete"),
        vec![T + 1]
    );
    let stored = read(&db.pool, id).await.expect("stored");
    assert_eq!(stored.modified_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(stored.deleted_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(stored.server_created_at, Some(EpochMillis::new(T)));
    assert!(T + 1 > now);
    db.close().await;
}

#[tokio::test]
async fn soft_delete_missing_rolls_back() {
    let db = test_db::open().await;
    let before = last(&db.pool).await;
    let unknown = ids().next_id();
    let err = soft_delete_at(&db.pool, T + 100, &[unknown])
        .await
        .expect_err("missing");
    assert!(matches!(err, EntriesError::Missing), "{err:?}");
    assert_eq!(last(&db.pool).await, before);
    db.close().await;
}

#[tokio::test]
async fn soft_delete_empty_and_cap() {
    let db = test_db::open().await;
    let before = last(&db.pool).await;
    let empty = soft_delete_at(&db.pool, T + 100, &[]).await.expect("empty");
    assert_eq!(empty, Vec::<i64>::new());
    assert_eq!(last(&db.pool).await, before);
    let over: Vec<CoreId> = (0..=MAX_WRITE_ENTRIES).map(dummy_id).collect();
    let err = soft_delete_at(&db.pool, T + 100, &over)
        .await
        .expect_err("cap");
    assert!(matches!(err, EntriesError::TooMany), "{err:?}");
    assert_eq!(last(&db.pool).await, before);
    db.close().await;
}

#[tokio::test]
async fn delete_cascades_and_counts() {
    let db = test_db::open().await;
    let ids = ids();
    let a = ids.next_id();
    let b = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[insert(a, values(100.0)), insert(b, values(101.0))],
    )
    .await
    .expect("insert");
    sqlx::query("INSERT INTO ns_entries (entry_id, ns_id, id_kind) VALUES (?1, 'row-a', 1)")
        .bind(a.as_bytes().to_vec())
        .execute(&db.pool)
        .await
        .expect("ns a");
    sqlx::query("INSERT INTO ns_entries (entry_id, ns_id, id_kind) VALUES (?1, 'row-b', 1)")
        .bind(b.as_bytes().to_vec())
        .execute(&db.pool)
        .await
        .expect("ns b");
    let clock = last(&db.pool).await;
    let unknown = ids.next_id();
    let mut tx = begin_write(&db.pool).await;
    assert_eq!(delete(&mut tx, &[a, unknown]).await.expect("delete"), 1);
    tx.commit().await.expect("commit");
    assert!(read(&db.pool, a).await.is_none());
    let ns_a: i64 = sqlx::query_scalar("SELECT count(*) FROM ns_entries WHERE ns_id = 'row-a'")
        .fetch_one(&db.pool)
        .await
        .expect("ns a");
    assert_eq!(ns_a, 0);
    assert!(read(&db.pool, b).await.is_some());
    assert_eq!(last(&db.pool).await, clock);
    let mut tx = begin_write(&db.pool).await;
    assert_eq!(delete(&mut tx, &[]).await.expect("empty"), 0);
    let over: Vec<CoreId> = (0..=MAX_WRITE_ENTRIES).map(dummy_id).collect();
    let err = delete(&mut tx, &over).await.expect_err("cap");
    assert!(matches!(err, EntriesError::TooMany), "{err:?}");
    tx.rollback().await.expect("rollback");
    db.close().await;
}

async fn plan_soft_delete_chunk(pool: &SqlitePool, rows: usize) -> String {
    let chunk: Vec<_> = (0..rows).map(|i| (dummy_id(i), T)).collect();
    let query = build_soft_delete_query(&chunk);
    query_plan(pool, query.sql(), rows * soft_delete_binds_per_row()).await
}

async fn plan_delete_ids(pool: &SqlitePool, n: usize) -> String {
    let ids: Vec<CoreId> = (0..n).map(dummy_id).collect();
    let query = build_delete_query(&ids);
    query_plan(pool, query.sql(), 1).await
}

async fn assert_delete_plans(pool: &SqlitePool) {
    let full = soft_delete_rows_per_chunk();
    assert_pk_search(&plan_soft_delete_chunk(pool, full).await);
    assert_pk_search(&plan_soft_delete_chunk(pool, full / 2).await);
    assert_pk_search(&plan_soft_delete_chunk(pool, 1).await);
    assert_pk_search(&plan_delete_ids(pool, 1).await);
    assert_pk_search(&plan_delete_ids(pool, 1_000).await);
}

#[tokio::test]
async fn soft_delete_and_delete_explain() {
    let db = test_db::open().await;
    populate_entries(&db.pool, 4_096).await;
    assert_delete_plans(&db.pool).await;
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_delete_plans(&db.pool).await;
    db.close().await;
}

#[tokio::test]
async fn entries_soft_delete_shares_the_callers_warner() {
    let db = test_db::open().await;
    let ids = ids();
    let id = ids.next_id();
    write_at(&db.pool, T + 600_000, &[insert(id, values(100.0))])
        .await
        .expect("advance clock");

    let warner = DriftWarner::new();
    let now = EpochMillis::new(T);
    let mut tx = begin_write(&db.pool).await;
    let stamps = soft_delete(&mut tx, now, &warner, &[id])
        .await
        .expect("soft_delete");
    tx.commit().await.expect("commit");
    let last = *stamps.last().expect("stamp");
    assert!(DriftWarner::new().maybe_warn(last, now));
    assert!(!warner.maybe_warn(last, now));
    db.close().await;
}

type EntryField = Field<EntryColumn, crate::query::NoColumn>;

const CORE_FIELD_NAMES: &[(&str, EntryColumn)] = &[
    ("modified_at", EntryColumn::ModifiedAt),
    ("server_created_at", EntryColumn::ServerCreatedAt),
    ("deleted_at", EntryColumn::DeletedAt),
    ("measured_at", EntryColumn::MeasuredAt),
    ("utc_offset_min", EntryColumn::UtcOffsetMin),
    ("kind", EntryColumn::Kind),
    ("sgv_mgdl", EntryColumn::SgvMgdl),
    ("mbg_mgdl", EntryColumn::MbgMgdl),
    ("direction", EntryColumn::Direction),
    ("trend", EntryColumn::Trend),
    ("trend_rate", EntryColumn::TrendRate),
    ("delta", EntryColumn::Delta),
    ("noise", EntryColumn::Noise),
    ("raw_filtered", EntryColumn::RawFiltered),
    ("raw_unfiltered", EntryColumn::RawUnfiltered),
    ("rssi", EntryColumn::Rssi),
    ("device", EntryColumn::Device),
    ("cal_slope", EntryColumn::CalSlope),
    ("cal_intercept", EntryColumn::CalIntercept),
    ("cal_scale", EntryColumn::CalScale),
    ("is_calibration", EntryColumn::IsCalibration),
    ("is_live", EntryColumn::IsLive),
];

const CORE_FIELDS: FieldMap<EntryColumn> = FieldMap::new(CORE_FIELD_NAMES);

fn instant_value(ms: i64) -> Value {
    Value::Instant(EpochMillis::new(ms))
}

fn kind_and_date_query(from: i64, to: i64, limit: u32) -> Query<EntryField> {
    Query {
        filter: Filter::And(vec![
            Filter::Cmp {
                col: Field::Core(EntryColumn::Kind),
                op: CmpOp::Eq,
                value: Value::Text("sgv".into()),
            },
            Filter::Cmp {
                col: Field::Core(EntryColumn::MeasuredAt),
                op: CmpOp::Gte,
                value: instant_value(from),
            },
            Filter::Cmp {
                col: Field::Core(EntryColumn::MeasuredAt),
                op: CmpOp::Lt,
                value: instant_value(to),
            },
        ]),
        visibility: Visibility::Live,
        sort: vec![SortKey {
            col: Field::Core(EntryColumn::MeasuredAt),
            dir: Dir::Desc,
        }],
        limit,
        skip: 0,
    }
}

fn history_query(since: i64) -> Query<EntryField> {
    crate::query::history_query(
        Field::Core(EntryColumn::ModifiedAt),
        EpochMillis::new(since),
        true,
        1_000,
    )
    .expect("history")
}

async fn plan_entries(pool: &SqlitePool, q: &Query<EntryField>) -> String {
    let mut conn = pool.acquire().await.expect("acquire");
    explain_search::<NoExt<EntryTable>>(&mut conn, q).await
}

async fn analyze(pool: &SqlitePool) {
    sqlx::query("ANALYZE").execute(pool).await.expect("ANALYZE");
}

fn date_window_query(from: i64, to: i64, limit: u32) -> Query<EntryField> {
    Query {
        filter: Filter::And(vec![
            Filter::Cmp {
                col: Field::Core(EntryColumn::MeasuredAt),
                op: CmpOp::Gte,
                value: instant_value(from),
            },
            Filter::Cmp {
                col: Field::Core(EntryColumn::MeasuredAt),
                op: CmpOp::Lt,
                value: instant_value(to),
            },
        ]),
        visibility: Visibility::Live,
        sort: vec![SortKey {
            col: Field::Core(EntryColumn::MeasuredAt),
            dir: Dir::Desc,
        }],
        limit,
        skip: 0,
    }
}

fn assert_kind_measured_at(plan: &str) {
    assert!(
        plan.contains("SEARCH e USING INDEX entries_kind_measured_at (kind=? AND measured_at>"),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
}

fn assert_measured_at_window(plan: &str) {
    assert!(
        plan.contains("SEARCH e USING INDEX entries_measured_at (measured_at>"),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
}

fn assert_history_modified_at(plan: &str) {
    assert!(
        plan.contains("SEARCH e USING INDEX entries_modified_at (modified_at>"),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
}

/// A1. Table contract with the test-local native map; select names unique.
#[tokio::test]
async fn entry_table_contract() {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    assert_table_contract::<EntryTable>(&mut conn, &CORE_FIELDS).await;
    drop(conn);
    assert_select_columns_unique::<NoExt<EntryTable>>("ext_");
    assert_field_map_names_unique(&CORE_FIELDS);
    for col in EntryTable::columns() {
        assert!(
            CORE_FIELD_NAMES.iter().any(|(_, mapped)| mapped == col),
            "{col:?} missing from the native map"
        );
    }
    assert_eq!(EntryTable::columns().len(), CORE_FIELD_NAMES.len());
    db.close().await;
}

/// Stream-decode: search returns the same decoded rows `get` reads, including a soft-deleted row
/// when visibility is `All`.
#[tokio::test]
async fn search_decodes_entry_rows() {
    let db = test_db::open().await;
    let ids = ids();
    let live = ids.next_id();
    let deleted = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[
            insert(live, values(100.0)),
            EntryWrite::Insert {
                id: deleted,
                values: values(110.0),
                validity: Validity::Deleted,
            },
        ],
    )
    .await
    .expect("insert");
    let q = Query {
        filter: Filter::And(vec![]),
        visibility: Visibility::All,
        sort: vec![SortKey {
            col: Field::Core(EntryColumn::MeasuredAt),
            dir: Dir::Asc,
        }],
        limit: 10,
        skip: 0,
    };
    let mut conn = db.pool.acquire().await.expect("acquire");
    let rows = search::<NoExt<EntryTable>>(&mut conn, &q, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("search");
    drop(conn);
    assert_eq!(rows.len(), 2);
    for (entry, _) in &rows {
        let stored = read(&db.pool, entry.id).await.expect("get");
        assert_eq!(*entry, stored);
    }
    db.close().await;
}

/// Stream-decode paging: walking `search_page` returns every live row once, in search order.
#[tokio::test]
async fn search_page_does_not_drop_or_repeat() {
    let db = test_db::open().await;
    query_fixture::seed(&db.pool).await;
    let filter = Filter::Cmp {
        col: Field::Core(EntryColumn::Kind),
        op: CmpOp::Eq,
        value: Value::Text("sgv".into()),
    };
    let search_q = Query {
        filter: filter.clone(),
        visibility: Visibility::Live,
        sort: vec![SortKey {
            col: Field::Core(EntryColumn::MeasuredAt),
            dir: Dir::Desc,
        }],
        limit: 1_000,
        skip: 0,
    };
    let page_q = PageQuery {
        filter,
        visibility: Visibility::Live,
        sort: search_q.sort.clone(),
        limit: 100,
        residual_leading_sort: false,
    };
    let mut conn = db.pool.acquire().await.expect("acquire");
    let searched: Vec<CoreId> =
        search::<NoExt<EntryTable>>(&mut conn, &search_q, DEFAULT_STATEMENT_BUDGET)
            .await
            .expect("search")
            .into_iter()
            .map(|(row, _)| row.id)
            .collect();
    let mut after = None;
    let mut paged = Vec::new();
    loop {
        let page = search_page::<NoExt<EntryTable>>(
            &mut conn,
            &page_q,
            after.as_ref(),
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("page");
        paged.extend(
            page.rows
                .iter()
                .map(|(row, _)| (row.values.measured_at.get().get(), row.id)),
        );
        match page.next {
            Some(cursor) => after = Some(cursor),
            None => break,
        }
    }
    drop(conn);
    let live_sgv: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM entries WHERE kind = 'sgv' AND deleted_at IS NULL",
    )
    .fetch_one(&db.pool)
    .await
    .expect("live sgv count");
    assert_eq!(i64::try_from(paged.len()).expect("page length"), live_sgv);
    for pair in paged.windows(2) {
        let (prev_at, prev_id) = pair[0];
        let (next_at, next_id) = pair[1];
        assert!(
            prev_at > next_at || (prev_at == next_at && prev_id > next_id),
            "page order must be measured_at DESC, id DESC"
        );
    }
    let paged_ids: Vec<CoreId> = paged.iter().map(|(_, id)| *id).collect();
    assert!(paged_ids.len() > searched.len());
    assert_eq!(&paged_ids[..searched.len()], searched.as_slice());
    let unique: std::collections::HashSet<_> = paged_ids.iter().copied().collect();
    assert_eq!(unique.len(), paged_ids.len());
    db.close().await;
}

/// E1. `/entries/sgv` + 4-day window, count 10, uses `entries_kind_measured_at`.
#[tokio::test]
async fn explain_entries_sgv_four_day_window() {
    let db = test_db::open().await;
    query_fixture::seed(&db.pool).await;
    let q = kind_and_date_query(SERIES_END - FOUR_DAY_MS, SERIES_END + 1, 10);
    assert_kind_measured_at(&plan_entries(&db.pool, &q).await);
    analyze(&db.pool).await;
    assert_kind_measured_at(&plan_entries(&db.pool, &q).await);
    db.close().await;
}

/// E2. Kind + wide date range uses `entries_kind_measured_at`.
#[tokio::test]
async fn explain_type_and_wide_date() {
    let db = test_db::open().await;
    query_fixture::seed(&db.pool).await;
    let q = kind_and_date_query(FIXTURE_T, SERIES_END + 1, 10);
    assert_kind_measured_at(&plan_entries(&db.pool, &q).await);
    analyze(&db.pool).await;
    assert_kind_measured_at(&plan_entries(&db.pool, &q).await);
    db.close().await;
}

/// E3. History searches `entries_modified_at` with no temp B-tree for ORDER BY.
#[tokio::test]
async fn explain_history_uses_modified_at() {
    let db = test_db::open().await;
    query_fixture::seed(&db.pool).await;
    let q = history_query(FIXTURE_T + 10 * 24 * 60 * 60 * 1_000);
    assert_history_modified_at(&plan_entries(&db.pool, &q).await);
    analyze(&db.pool).await;
    assert_history_modified_at(&plan_entries(&db.pool, &q).await);
    db.close().await;
}

/// Date-only window: `measured_at` range, newest first, uses `entries_measured_at`.
#[tokio::test]
async fn explain_date_only_window_uses_measured_at() {
    let db = test_db::open().await;
    query_fixture::seed(&db.pool).await;
    let q = date_window_query(SERIES_END - FOUR_DAY_MS, SERIES_END + 1, 10);
    assert_measured_at_window(&plan_entries(&db.pool, &q).await);
    analyze(&db.pool).await;
    assert_measured_at_window(&plan_entries(&db.pool, &q).await);
    db.close().await;
}

#[tokio::test]
async fn insert_and_patch_without_repeated_patch_id_does_not_panic() {
    let db = test_db::open().await;
    let ids = ids();
    let existing = ids.next_id();
    let fresh = ids.next_id();
    write_at(&db.pool, T, &[insert(existing, values(100.0))])
        .await
        .expect("insert");
    write_at(
        &db.pool,
        T + 10,
        &[
            insert(fresh, values(101.0)),
            EntryWrite::Patch {
                id: existing,
                patch: EntryPatch {
                    sgv_mgdl: Change::Set(finite(110.0)),
                    ..EntryPatch::default()
                },
                validity: Validity::Valid,
            },
        ],
    )
    .await
    .expect("insert and patch");
    assert_eq!(
        read(&db.pool, existing)
            .await
            .expect("patched")
            .values
            .sgv_mgdl,
        finite(110.0)
    );
    assert!(read(&db.pool, fresh).await.is_some());
    db.close().await;
}

/// Only Patch ids must be unique: inserting an id and patching it in the same batch is allowed.
#[tokio::test]
async fn insert_then_patch_of_the_same_id_in_one_batch_is_allowed() {
    let db = test_db::open().await;
    let ids = ids();
    let fresh = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[
            insert(fresh, values(101.0)),
            EntryWrite::Patch {
                id: fresh,
                patch: EntryPatch {
                    sgv_mgdl: Change::Set(finite(110.0)),
                    ..EntryPatch::default()
                },
                validity: Validity::Valid,
            },
        ],
    )
    .await
    .expect("insert and patch of the same id");
    assert_eq!(
        read(&db.pool, fresh)
            .await
            .expect("patched")
            .values
            .sgv_mgdl,
        finite(110.0)
    );
    db.close().await;
}

#[cfg(debug_assertions)]
#[tokio::test]
#[should_panic(expected = "must be unique")]
async fn duplicate_patch_ids_panic_in_debug() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, values(100.0))])
        .await
        .expect("insert");
    let patch = |sgv| EntryWrite::Patch {
        id,
        patch: EntryPatch {
            sgv_mgdl: Change::Set(finite(sgv)),
            ..EntryPatch::default()
        },
        validity: Validity::Valid,
    };
    let _ = write_at(&db.pool, T + 1, &[patch(110.0), patch(120.0)]).await;
}

#[cfg(debug_assertions)]
#[tokio::test]
#[should_panic(expected = "must be unique")]
async fn duplicate_ids_panic_in_debug_soft_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, values(100.0))])
        .await
        .expect("insert");
    let _ = soft_delete_at(&db.pool, T + 1, &[id, id]).await;
}

#[tokio::test]
async fn committed_event_carries_stored_srv_modified() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[insert(id, values(100.0))],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    let batch = rx.try_recv().expect("batch");
    let stored = read(&db.pool, id).await.expect("stored");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("event");
    assert_eq!(event.collection, Collection::Entries);
    assert_eq!(event.op, Op::Create);
    assert_eq!(event.id, id);
    assert_eq!(event.srv_modified, stored.modified_at);
    db.close().await;
}

#[tokio::test]
async fn dropped_writetx_after_recorded_write_sends_nothing() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[insert(id, values(100.0))],
    )
    .await
    .expect("write");
    drop(tx);
    assert!(rx.try_recv().is_err());
    assert!(read(&db.pool, id).await.is_none());
    db.close().await;
}

#[tokio::test]
async fn missing_patch_rolls_back_and_sends_nothing() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    let err = write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[EntryWrite::Patch {
            id: ids().next_id(),
            patch: EntryPatch::default(),
            validity: Validity::Valid,
        }],
    )
    .await
    .expect_err("missing");
    assert!(matches!(err, EntriesError::Missing), "{err:?}");
    drop(tx);
    assert!(rx.try_recv().is_err());
    db.close().await;
}

#[tokio::test]
async fn bulk_write_over_one_chunk_is_one_batch_of_n_events() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let n = insert_rows_per_chunk() + 28;
    assert!(n > insert_rows_per_chunk());
    let ids = ids();
    let row_ids: Vec<CoreId> = (0..n).map(|_| ids.next_id()).collect();
    let writes: Vec<EntryWrite> = row_ids
        .iter()
        .map(|id| insert(*id, values(100.0)))
        .collect();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    let stamps = write(&mut tx, EpochMillis::new(T), &DriftWarner::new(), &writes)
        .await
        .expect("write");
    tx.commit().await.expect("commit");
    let batch = rx.try_recv().expect("one batch");
    assert!(rx.try_recv().is_err());
    assert_eq!(batch.len(), n);
    assert_eq!(stamps.len(), n);
    for (i, event) in batch.iter().enumerate() {
        let id = row_ids.get(i).expect("id");
        let stamp = stamps.get(i).expect("stamp");
        assert_eq!(event.op, Op::Create);
        assert_eq!(event.id, *id);
        assert_eq!(event.srv_modified, Some(*stamp));
    }
    db.close().await;
}

#[tokio::test]
async fn entry_kind_decodes_from_sqlite() {
    let mut conn = sqlx::SqliteConnection::connect("sqlite::memory:")
        .await
        .expect("memory sqlite");
    sqlx::query("CREATE TABLE t (v TEXT) STRICT")
        .execute(&mut conn)
        .await
        .expect("create");

    for (text, kind) in [
        ("sgv", EntryKind::Sgv),
        ("mbg", EntryKind::Mbg),
        ("cal", EntryKind::Cal),
        ("other", EntryKind::Other),
    ] {
        sqlx::query("DELETE FROM t")
            .execute(&mut conn)
            .await
            .expect("clear");
        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind(text)
            .execute(&mut conn)
            .await
            .expect("insert");
        let row = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select");
        let got: EntryKind = row.try_get("v").expect("decode");
        assert_eq!(got, kind, "{text}");
        assert_eq!(kind.as_str(), text, "write spelling matches decode");
    }

    for text in ["SGV", "Sensor"] {
        sqlx::query("DELETE FROM t")
            .execute(&mut conn)
            .await
            .expect("clear");
        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind(text)
            .execute(&mut conn)
            .await
            .expect("insert");
        let row = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select");
        let src = crate::row::column_decode_source(row.try_get::<EntryKind, _>("v"));
        assert!(src.to_string().contains("EntryKind"), "{src}");
    }
}

#[tokio::test]
async fn direction_decodes_from_sqlite() {
    let mut conn = sqlx::SqliteConnection::connect("sqlite::memory:")
        .await
        .expect("memory sqlite");
    sqlx::query("CREATE TABLE t (v TEXT) STRICT")
        .execute(&mut conn)
        .await
        .expect("create");

    for (direction, name) in Direction::ALL {
        sqlx::query("DELETE FROM t")
            .execute(&mut conn)
            .await
            .expect("clear");
        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind(name)
            .execute(&mut conn)
            .await
            .expect("insert");
        let row = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select");
        let got: Direction = row.try_get("v").expect("decode");
        assert_eq!(got, direction, "{name}");
    }

    for text in ["flat", "none", "NOT_COMPUTABLE"] {
        sqlx::query("DELETE FROM t")
            .execute(&mut conn)
            .await
            .expect("clear");
        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind(text)
            .execute(&mut conn)
            .await
            .expect("insert");
        let row = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select");
        let src = crate::row::column_decode_source(row.try_get::<Direction, _>("v"));
        assert!(src.to_string().contains("Direction"), "{src}");
    }
}

#[tokio::test]
async fn stored_device_over_char_cap_is_column_decode() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let device = format!("\0{}", "a".repeat(1025));
    sqlx::query("INSERT INTO entries (id, measured_at, device) VALUES (?1, 0, ?2)")
        .bind(id.as_bytes().to_vec())
        .bind(&device)
        .execute(&db.pool)
        .await
        .expect("insert over-long device past CHECK via NUL");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let get_err = get(&mut conn, id)
        .await
        .expect_err("get rejects stored device");
    match get_err {
        EntriesError::Db(sqlx::Error::ColumnDecode { index, .. }) => {
            assert_eq!(index, "\"device\"");
        }
        other => panic!("expected EntriesError::Db(ColumnDecode), got {other:?}"),
    }

    let search_err = search::<NoExt<EntryTable>>(
        &mut conn,
        &Query {
            filter: Filter::And(vec![]),
            visibility: Visibility::All,
            sort: vec![SortKey {
                col: Field::Core(EntryColumn::MeasuredAt),
                dir: Dir::Asc,
            }],
            limit: 1_000,
            skip: 0,
        },
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect_err("search rejects stored device");
    match search_err {
        QueryError::Db(sqlx::Error::ColumnDecode { index, .. }) => {
            assert_eq!(index, "\"device\"");
        }
        other => panic!("expected QueryError::Db(ColumnDecode), got {other:?}"),
    }
    drop(conn);
    db.close().await;
}

fn replace(id: CoreId, values: EntryValues, validity: Validity) -> EntryWrite {
    EntryWrite::Replace {
        id,
        values,
        validity,
    }
}

/// mig-id-014: fields the replacement lacks are NULL afterwards, `server_created_at` stays.
#[tokio::test]
async fn replace_sets_every_column_and_keeps_server_created_at() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, full_values())])
        .await
        .expect("insert");
    let bare = EntryValues {
        measured_at: instant(T + 60_000),
        utc_offset: None,
        kind: None,
        sgv_mgdl: None,
        mbg_mgdl: None,
        direction: None,
        trend: None,
        trend_rate: None,
        delta: None,
        noise: None,
        raw_filtered: None,
        raw_unfiltered: None,
        rssi: None,
        device: None,
        cal_slope: None,
        cal_intercept: None,
        cal_scale: None,
        is_calibration: None,
    };
    let stamps = write_at(
        &db.pool,
        T + 5,
        &[replace(id, bare.clone(), Validity::Valid)],
    )
    .await
    .expect("replace by a bare row");
    assert_eq!(stamps, vec![T + 5]);
    let entry = read(&db.pool, id).await.expect("stored");
    assert_eq!(entry.values, bare);
    assert_eq!(entry.modified_at, Some(EpochMillis::new(T + 5)));
    assert_eq!(entry.server_created_at, Some(EpochMillis::new(T)));

    write_at(
        &db.pool,
        T + 10,
        &[replace(id, full_values(), Validity::Valid)],
    )
    .await
    .expect("replace by a full row");
    let entry = read(&db.pool, id).await.expect("stored");
    assert_eq!(entry.values, full_values());
    assert_eq!(entry.server_created_at, Some(EpochMillis::new(T)));
    db.close().await;
}

#[tokio::test]
async fn replace_maps_validity_to_deleted_at() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, values(100.0))])
        .await
        .expect("insert");
    write_at(
        &db.pool,
        T + 10,
        &[replace(id, values(101.0), Validity::Deleted)],
    )
    .await
    .expect("replace by a deleted row");
    assert_eq!(
        read(&db.pool, id).await.expect("stored").deleted_at,
        Some(EpochMillis::new(T + 10))
    );
    write_at(
        &db.pool,
        T + 20,
        &[replace(id, values(102.0), Validity::Deleted)],
    )
    .await
    .expect("replace a deleted row");
    assert_eq!(
        read(&db.pool, id).await.expect("stored").deleted_at,
        Some(EpochMillis::new(T + 10)),
        "the first deletion time stays"
    );
    write_at(
        &db.pool,
        T + 30,
        &[replace(id, values(103.0), Validity::Valid)],
    )
    .await
    .expect("restore");
    assert_eq!(read(&db.pool, id).await.expect("stored").deleted_at, None);
    db.close().await;
}

#[tokio::test]
async fn replace_of_a_missing_row_rolls_back() {
    let db = test_db::open().await;
    let ids = ids();
    let (stored, missing) = (ids.next_id(), ids.next_id());
    write_at(&db.pool, T, &[insert(stored, values(100.0))])
        .await
        .expect("insert");
    let result = write_at(
        &db.pool,
        T + 10,
        &[
            replace(stored, values(101.0), Validity::Valid),
            replace(missing, values(102.0), Validity::Valid),
        ],
    )
    .await;
    assert!(matches!(result, Err(EntriesError::Missing)), "{result:?}");
    assert_eq!(
        read(&db.pool, stored).await.expect("stored").values,
        values(100.0)
    );
    assert!(read(&db.pool, missing).await.is_none());
    assert_eq!(last(&db.pool).await, T);
    db.close().await;
}

#[tokio::test]
async fn replace_sends_an_update_event() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, values(100.0))])
        .await
        .expect("insert");
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    write(
        &mut tx,
        EpochMillis::new(T + 5),
        &DriftWarner::new(),
        &[replace(id, values(101.0), Validity::Valid)],
    )
    .await
    .expect("replace");
    tx.commit().await.expect("commit");
    let batch = rx.try_recv().expect("batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("event");
    assert_eq!(event.op, Op::Update);
    assert_eq!(event.id, id);
    assert_eq!(event.srv_modified, Some(EpochMillis::new(T + 5)));
    db.close().await;
}

/// The rows of the Insert and the Patch are the same whether or not a Replace is in the write.
#[tokio::test]
async fn insert_and_patch_are_unchanged_next_to_a_replace() {
    let db = test_db::open().await;
    let ids = ids();
    let (fresh, patched, replaced) = (ids.next_id(), ids.next_id(), ids.next_id());
    write_at(
        &db.pool,
        T,
        &[
            insert(patched, full_values()),
            insert(replaced, full_values()),
        ],
    )
    .await
    .expect("insert");
    let stamps = write_at(
        &db.pool,
        T + 10,
        &[
            insert(fresh, full_values()),
            replace(replaced, values(101.0), Validity::Valid),
            EntryWrite::Patch {
                id: patched,
                patch: EntryPatch {
                    sgv_mgdl: Change::Set(finite(140.0)),
                    ..EntryPatch::default()
                },
                validity: Validity::Valid,
            },
        ],
    )
    .await
    .expect("mixed write");
    assert_eq!(stamps, vec![T + 10, T + 11, T + 12]);

    let fresh = read(&db.pool, fresh).await.expect("inserted");
    assert_eq!(fresh.values, full_values());
    assert_eq!(fresh.server_created_at, Some(EpochMillis::new(T + 10)));
    let patched = read(&db.pool, patched).await.expect("patched");
    assert_eq!(
        patched.values,
        EntryValues {
            sgv_mgdl: finite(140.0),
            ..full_values()
        }
    );
    assert_eq!(patched.modified_at, Some(EpochMillis::new(T + 12)));
    let replaced = read(&db.pool, replaced).await.expect("replaced");
    assert_eq!(replaced.values, values(101.0));
    assert_eq!(replaced.modified_at, Some(EpochMillis::new(T + 11)));
    db.close().await;
}

/// Replaces spanning a full and a partial statement each land on their own row.
#[tokio::test]
async fn replace_full_and_partial_chunks() {
    let db = test_db::open().await;
    let ids = ids();
    let rows: Vec<CoreId> = (0..patch_rows_per_chunk() + 3)
        .map(|_| ids.next_id())
        .collect();
    let inserts: Vec<EntryWrite> = rows.iter().map(|id| insert(*id, full_values())).collect();
    write_at(&db.pool, T, &inserts).await.expect("insert");
    let replaces: Vec<EntryWrite> = rows
        .iter()
        .enumerate()
        .map(|(i, id)| replace(*id, values(i as f64), Validity::Valid))
        .collect();
    let stamps = write_at(&db.pool, T + 10_000, &replaces)
        .await
        .expect("replace");
    for (i, (id, stamp)) in rows.iter().zip(stamps).enumerate() {
        let entry = read(&db.pool, *id).await.expect("stored");
        assert_eq!(entry.values, values(i as f64));
        assert_eq!(entry.modified_at, Some(EpochMillis::new(stamp)));
    }
    db.close().await;
}

#[cfg(debug_assertions)]
#[tokio::test]
#[should_panic(expected = "must be unique")]
async fn duplicate_replace_ids_panic_in_debug() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, values(100.0))])
        .await
        .expect("insert");
    let writes = [110.0, 120.0].map(|sgv| replace(id, values(sgv), Validity::Valid));
    let _ = write_at(&db.pool, T + 1, &writes).await;
}
