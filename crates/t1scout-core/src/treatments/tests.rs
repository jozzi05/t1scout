use std::num::NonZeroU32;

use sqlx::SqlitePool;

use super::query_fixture::{self, FOUR_DAY_MS, SERIES_END, T as FIXTURE_T};
use super::repo::{
    build_delete_query, build_find_keys_query, build_get_many_query, build_insert_query,
    build_replace_query, build_soft_delete_query, find_keys_binds_per_row,
    find_keys_rows_per_chunk, insert_binds_per_row, insert_rows_per_chunk, replace_binds_per_row,
    replace_rows_per_chunk, soft_delete_binds_per_row, soft_delete_rows_per_chunk,
};
use super::*;
use crate::change_feed::{ChangeFeed, Collection, Op};
use crate::clock::{DriftWarner, TickError};
use crate::db::{WRITE_BINDS_PER_STATEMENT, WriteTx};
use crate::glucose::{Glucose, GlucoseTargets, GlucoseUnit};
use crate::id::IdSource;
use crate::query::test_support::{
    assert_field_map_names_unique, assert_select_columns_unique, assert_table_contract,
    explain_search, explain_search_page,
};
use crate::query::{
    CmpOp, DEFAULT_STATEMENT_BUDGET, Dir, Field, FieldMap, Filter, InvalidQuery, NoExt, PageQuery,
    Pattern, Query, QueryError, RegexBudget, SortKey, Table, Value, Visibility, search,
    search_page,
};
use crate::row::ids_json;
use crate::test_db;
use crate::time::EpochMillis;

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

fn text1024(s: &str) -> BoundedText<1024> {
    BoundedText::new(s.to_owned()).expect("short text")
}

fn text16384(s: &str) -> BoundedText<16384> {
    BoundedText::new(s.to_owned()).expect("notes")
}

fn text256(s: &str) -> BoundedText<256> {
    BoundedText::new(s.to_owned()).expect("name")
}

fn vals(at: i64) -> TreatmentValues {
    TreatmentValues {
        occurred_at: instant(at),
        utc_offset: None,
        event_type: None,
        insulin: None,
        carbs: None,
        fat: None,
        protein: None,
        duration_min: None,
        rate: None,
        percent: None,
        absolute: None,
        relative: None,
        notes: None,
        author: None,
        glucose: None,
        glucose_source: None,
        targets: None,
        profile_name: None,
    }
}

fn full_values(at: i64) -> TreatmentValues {
    TreatmentValues {
        occurred_at: instant(at),
        utc_offset: Some(UtcOffsetMinutes::new(120).expect("offset")),
        event_type: Some(text1024("Meal Bolus")),
        insulin: finite(2.5),
        carbs: finite(30.0),
        fat: finite(1.0),
        protein: finite(2.0),
        duration_min: finite(60.0),
        rate: finite(0.8),
        percent: finite(10.0),
        absolute: finite(1.1),
        relative: finite(-0.2),
        notes: Some(text16384("synthetic-note")),
        author: Some(text1024("synthetic-tester")),
        glucose: Some(
            Glucose::new(
                FiniteF64::try_from(5.5).expect("finite"),
                GlucoseUnit::MmolL,
            )
            .expect("glucose"),
        ),
        glucose_source: Some(text1024("Finger")),
        targets: Some(
            GlucoseTargets::new(
                GlucoseUnit::MgDl,
                Some(FiniteF64::try_from(180.0).expect("finite")),
                Some(FiniteF64::try_from(70.0).expect("finite")),
            )
            .expect("targets"),
        ),
        profile_name: Some(text256("synthetic-profile")),
    }
}

fn insert(id: CoreId, values: TreatmentValues) -> TreatmentWrite {
    TreatmentWrite::Insert {
        id,
        values,
        validity: Validity::Valid,
    }
}

fn replace(id: CoreId, values: TreatmentValues) -> TreatmentWrite {
    TreatmentWrite::Replace {
        id,
        values,
        validity: Validity::Valid,
    }
}

async fn write_at(
    pool: &SqlitePool,
    now: i64,
    writes: &[TreatmentWrite],
) -> Result<Vec<TreatmentWritten>, TreatmentsError> {
    let mut tx = WriteTx::begin_for_tests(pool, ChangeFeed::new())
        .await
        .expect("begin");
    let result = write(&mut tx, EpochMillis::new(now), &DriftWarner::new(), writes).await;
    match result {
        Ok(written) => {
            tx.commit().await.expect("commit");
            Ok(written)
        }
        Err(err) => {
            tx.rollback().await.expect("rollback");
            Err(err)
        }
    }
}

async fn last(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT last FROM change_clock")
        .fetch_one(pool)
        .await
        .expect("clock row")
}

async fn count(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM treatments")
        .fetch_one(pool)
        .await
        .expect("count")
}

async fn get_ids(pool: &SqlitePool, ids: &[CoreId]) -> Vec<Treatment> {
    let mut conn = pool.acquire().await.expect("acquire");
    get_many(&mut conn, ids).await.expect("get_many")
}

async fn query_plan_sql(pool: &SqlitePool, sql: &str) -> String {
    query_plan_bound(pool, sql, None).await
}

async fn query_plan_bound(pool: &SqlitePool, sql: &str, json: Option<&str>) -> String {
    let placeholders = sql.bytes().filter(|b| *b == b'?').count();
    let mut query = sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")));
    if let Some(json) = json {
        query = query.bind(json.to_owned());
        for _ in 1..placeholders {
            query = query.bind(Option::<i64>::None);
        }
    } else {
        for _ in 0..placeholders {
            query = query.bind(Option::<i64>::None);
        }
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

fn plan_sql(builder: &sqlx::QueryBuilder<sqlx::Sqlite>) -> String {
    builder.sql().as_str().to_owned()
}

fn assert_pk_search(plan: &str, table: &str, pk: &str) {
    let prefix = format!("SEARCH {table} USING ");
    let suffix = format!("({pk}=?)");
    assert!(
        plan.lines()
            .any(|line| line.starts_with(&prefix) && line.ends_with(&suffix)),
        "{plan}"
    );
    assert!(
        plan.lines()
            .all(|line| !line.starts_with(&format!("SCAN {table}"))),
        "{plan}"
    );
}

const VALUE_COLUMN_NAMES: [&str; 21] = [
    "occurred_at",
    "utc_offset_min",
    "event_type",
    "insulin",
    "carbs",
    "fat",
    "protein",
    "duration_min",
    "rate",
    "percent",
    "absolute",
    "relative",
    "notes",
    "author",
    "glucose",
    "glucose_unit",
    "glucose_source",
    "target_top",
    "target_bottom",
    "target_unit",
    "profile_name",
];

#[tokio::test]
async fn treatments_table_is_strict_with_checks() {
    let db = test_db::open().await;
    let strict: i64 =
        sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = 'treatments'")
            .fetch_one(&db.pool)
            .await
            .expect("treatments exists");
    assert_eq!(strict, 1);

    let ok = |sql: &str| {
        let pool = db.pool.clone();
        let sql = sql.to_owned();
        async move { sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&pool).await }
    };
    ok("INSERT INTO treatments (id, occurred_at, event_type) VALUES (randomblob(16), 0, '')")
        .await
        .expect("empty event_type");
    ok("INSERT INTO treatments (id, occurred_at, event_type) VALUES (randomblob(16), 0, NULL)")
        .await
        .expect("null event_type");
    ok("INSERT INTO treatments (id, occurred_at, glucose, glucose_unit) VALUES (randomblob(16), 0, 5.5, 'mmol/L')")
        .await
        .expect("glucose with unit");

    for sql in [
        "INSERT INTO treatments (id, occurred_at, event_type) VALUES (randomblob(16), 0, printf('%.1025c', 'a'))",
        "INSERT INTO treatments (id, occurred_at, notes) VALUES (randomblob(16), 0, printf('%.16385c', 'a'))",
        "INSERT INTO treatments (id, occurred_at, profile_name) VALUES (randomblob(16), 0, printf('%.257c', 'a'))",
        "INSERT INTO treatments (id, occurred_at, glucose, glucose_unit) VALUES (randomblob(16), 0, 5.5, NULL)",
        "INSERT INTO treatments (id, occurred_at, glucose, glucose_unit) VALUES (randomblob(16), 0, NULL, 'mg/dL')",
        "INSERT INTO treatments (id, occurred_at, target_top, target_unit) VALUES (randomblob(16), 0, 7, NULL)",
        "INSERT INTO treatments (id, occurred_at, target_unit) VALUES (randomblob(16), 0, 'mmol/L')",
        "INSERT INTO treatments (id, occurred_at, glucose, glucose_unit) VALUES (randomblob(16), 0, 5.5, 'mg/dl')",
        "INSERT INTO treatments (id, occurred_at, glucose, glucose_unit) VALUES (randomblob(16), 0, 1e308, 'mmol/L')",
        "INSERT INTO treatments (id, occurred_at, carbs) VALUES (randomblob(16), 0, 9e999)",
        "INSERT INTO treatments (id, occurred_at) VALUES (randomblob(16), 253402207201000)",
        "INSERT INTO treatments (id, occurred_at, utc_offset_min) VALUES (randomblob(16), 0, 1441)",
        "INSERT INTO treatments (id, occurred_at, modified_at) VALUES (randomblob(16), 0, 253402300800000)",
    ] {
        let err = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&db.pool)
            .await
            .expect_err(sql);
        assert!(
            err.to_string().contains("CHECK constraint failed"),
            "{sql}: {err}"
        );
    }
    db.close().await;
}

#[tokio::test]
async fn write_stamps_follow_slice_order() {
    let db = test_db::open().await;
    let ids = ids();
    let rows: Vec<CoreId> = (0..3).map(|_| ids.next_id()).collect();
    let writes: Vec<TreatmentWrite> = rows.iter().map(|id| insert(*id, vals(T))).collect();
    let written = write_at(&db.pool, T, &writes).await.expect("write");
    assert_eq!(
        written.iter().map(|w| w.stamp.get()).collect::<Vec<_>>(),
        vec![T, T + 1, T + 2]
    );
    for (i, id) in rows.iter().enumerate() {
        assert_eq!(
            written[i].server_created_at,
            Some(EpochMillis::new(T + i as i64))
        );
        let got = get_ids(&db.pool, &[*id]).await;
        assert_eq!(got[0].values, vals(T));
        assert_eq!(got[0].modified_at, Some(EpochMillis::new(T + i as i64)));
        // Create stamps: stored `server_created_at` equals the row stamp (v3-common-053).
        assert_eq!(
            got[0].server_created_at,
            Some(EpochMillis::new(T + i as i64))
        );
        assert_eq!(got[0].deleted_at, None);
    }
    db.close().await;
}

#[tokio::test]
async fn v1_treatments_007_absent_amounts_stay_null() {
    let db = test_db::open().await;
    let ids = ids();
    let a = ids.next_id();
    let b = ids.next_id();
    let mut with_zero = vals(T);
    with_zero.carbs = finite(0.0);
    write_at(&db.pool, T, &[insert(a, vals(T)), insert(b, with_zero)])
        .await
        .expect("insert");
    let carbs_type: String =
        sqlx::query_scalar("SELECT typeof(carbs) FROM treatments WHERE id = ?1")
            .bind(a.as_bytes().to_vec())
            .fetch_one(&db.pool)
            .await
            .expect("typeof carbs");
    let insulin_type: String =
        sqlx::query_scalar("SELECT typeof(insulin) FROM treatments WHERE id = ?1")
            .bind(a.as_bytes().to_vec())
            .fetch_one(&db.pool)
            .await
            .expect("typeof insulin");
    assert_eq!(carbs_type, "null");
    assert_eq!(insulin_type, "null");
    let row_a = get_ids(&db.pool, &[a]).await;
    assert_eq!(row_a[0].values.carbs, None);
    assert_eq!(row_a[0].values.insulin, None);
    let row_b = get_ids(&db.pool, &[b]).await;
    assert_eq!(row_b[0].values.carbs, finite(0.0));
    db.close().await;
}

#[tokio::test]
async fn v1_treatments_028_replace_overwrites_every_value_column() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, full_values(T))])
        .await
        .expect("insert");
    let mut replacement = vals(T + 5);
    replacement.event_type = Some(text1024("Note"));
    write_at(&db.pool, T + 10, &[replace(id, replacement.clone())])
        .await
        .expect("replace");
    let row = get_ids(&db.pool, &[id]).await;
    assert_eq!(row[0].values, replacement);
    assert_eq!(row[0].modified_at, Some(EpochMillis::new(T + 10)));
    assert_eq!(row[0].server_created_at, Some(EpochMillis::new(T)));
    assert_eq!(row[0].id, id);
    let mut nulls = 0;
    for name in VALUE_COLUMN_NAMES {
        if name == "occurred_at" || name == "event_type" {
            continue;
        }
        let sql = format!("SELECT typeof({name}) FROM treatments WHERE id = ?1");
        let kind: String = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(id.as_bytes().to_vec())
            .fetch_one(&db.pool)
            .await
            .expect("typeof");
        assert_eq!(kind, "null", "{name}");
        nulls += 1;
    }
    assert_eq!(nulls, 19);
    db.close().await;
}

#[tokio::test]
async fn replace_and_insert_validity() {
    let db = test_db::open().await;
    let ids = ids();
    let a = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[TreatmentWrite::Insert {
            id: a,
            values: vals(T),
            validity: Validity::Deleted,
        }],
    )
    .await
    .expect("insert deleted");
    assert_eq!(
        get_ids(&db.pool, &[a]).await[0].deleted_at,
        Some(EpochMillis::new(T))
    );
    write_at(&db.pool, T + 10, &[replace(a, vals(T))])
        .await
        .expect("replace valid");
    assert_eq!(get_ids(&db.pool, &[a]).await[0].deleted_at, None);

    sqlx::query("UPDATE treatments SET deleted_at = ?1 WHERE id = ?2")
        .bind(T + 1)
        .bind(a.as_bytes().to_vec())
        .execute(&db.pool)
        .await
        .expect("set deleted_at");
    write_at(
        &db.pool,
        T + 20,
        &[TreatmentWrite::Replace {
            id: a,
            values: vals(T),
            validity: Validity::Deleted,
        }],
    )
    .await
    .expect("replace deleted");
    assert_eq!(
        get_ids(&db.pool, &[a]).await[0].deleted_at,
        Some(EpochMillis::new(T + 1))
    );
    db.close().await;
}

#[tokio::test]
async fn replace_of_missing_row_fails_and_rolls_back() {
    let db = test_db::open().await;
    let ids = ids();
    let unknown = ids.next_id();
    let result = write_at(&db.pool, T, &[replace(unknown, vals(T))]).await;
    assert!(
        matches!(result, Err(TreatmentsError::Missing)),
        "{result:?}"
    );
    assert_eq!(last(&db.pool).await, 0);
    assert_eq!(count(&db.pool).await, 0);

    let inserted = ids.next_id();
    let mixed = write_at(
        &db.pool,
        T,
        &[insert(inserted, vals(T)), replace(unknown, vals(T))],
    )
    .await;
    assert!(matches!(mixed, Err(TreatmentsError::Missing)), "{mixed:?}");
    assert_eq!(last(&db.pool).await, 0);
    assert_eq!(count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn cap_and_empty_are_checked_before_the_clock() {
    let db = test_db::open().await;
    let ids = ids();
    let over: Vec<TreatmentWrite> = (0..=MAX_WRITE_TREATMENTS)
        .map(|_| insert(ids.next_id(), vals(T)))
        .collect();
    let result = write_at(&db.pool, T, &over).await;
    assert!(
        matches!(result, Err(TreatmentsError::TooMany)),
        "{result:?}"
    );
    assert_eq!(last(&db.pool).await, 0);
    assert_eq!(
        write_at(&db.pool, T, &[]).await.expect("empty"),
        Vec::<TreatmentWritten>::new()
    );
    assert_eq!(last(&db.pool).await, 0);

    let exact: Vec<TreatmentWrite> = (0..MAX_WRITE_TREATMENTS)
        .map(|_| insert(ids.next_id(), vals(T)))
        .collect();
    let written = write_at(&db.pool, T, &exact).await.expect("cap");
    assert_eq!(written.len(), MAX_WRITE_TREATMENTS);
    assert_eq!(written[0].stamp.get(), T);
    assert_eq!(
        written[MAX_WRITE_TREATMENTS - 1].stamp.get(),
        T + MAX_WRITE_TREATMENTS as i64 - 1
    );
    assert_eq!(last(&db.pool).await, T + MAX_WRITE_TREATMENTS as i64 - 1);
    db.close().await;
}

#[tokio::test]
async fn soft_delete_cap_and_empty() {
    let db = test_db::open().await;
    let ids = ids();
    let over: Vec<CoreId> = (0..=MAX_WRITE_TREATMENTS).map(|_| ids.next_id()).collect();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let result = soft_delete(&mut tx, EpochMillis::new(T), &DriftWarner::new(), &over).await;
    tx.rollback().await.expect("rollback");
    assert!(
        matches!(result, Err(TreatmentsError::TooMany)),
        "{result:?}"
    );
    assert_eq!(last(&db.pool).await, 0);

    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let empty = soft_delete(&mut tx, EpochMillis::new(T), &DriftWarner::new(), &[])
        .await
        .expect("empty");
    tx.commit().await.expect("commit");
    assert_eq!(empty, Vec::<EpochMillis>::new());
    assert_eq!(last(&db.pool).await, 0);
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
    let result = write_at(&db.pool, T, &[insert(ids().next_id(), vals(T))]).await;
    assert!(
        matches!(result, Err(TreatmentsError::ClockExhausted)),
        "{result:?}"
    );
    assert_eq!(count(&db.pool).await, 0);
    db.close().await;
}

#[test]
fn tick_too_many_maps_to_too_many() {
    let n = NonZeroU32::new(20_001).expect("non-zero");
    assert!(matches!(
        TreatmentsError::from(TickError::TooMany { n }),
        TreatmentsError::TooMany
    ));
}

#[tokio::test]
async fn writes_at_the_bind_limit() {
    let db = test_db::open().await;
    let ids = ids();
    for n in [327, 328, 1000] {
        let rows: Vec<CoreId> = (0..n).map(|_| ids.next_id()).collect();
        let inserts: Vec<TreatmentWrite> = rows
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let mut v = vals(T + i as i64);
                v.carbs = finite(i as f64);
                insert(*id, v)
            })
            .collect();
        write_at(&db.pool, T, &inserts).await.expect("inserts");
        assert_eq!(count(&db.pool).await, n as i64);
        let stored = get_ids(&db.pool, &rows).await;
        assert_eq!(stored[0].values.carbs, finite(0.0));
        if n > 327 {
            assert_eq!(stored[327].values.carbs, finite(327.0));
        }
        assert_eq!(stored[n - 1].values.carbs, finite((n - 1) as f64));
        sqlx::query("DELETE FROM treatments")
            .execute(&db.pool)
            .await
            .expect("clear");
        sqlx::query("UPDATE change_clock SET last = 0")
            .execute(&db.pool)
            .await
            .expect("reset clock");
    }

    let rows: Vec<CoreId> = (0..1000).map(|_| ids.next_id()).collect();
    write_at(
        &db.pool,
        T,
        &rows
            .iter()
            .map(|id| insert(*id, vals(T)))
            .collect::<Vec<_>>(),
    )
    .await
    .expect("seed 1000");
    for r in [341, 342, 1000] {
        let replaces: Vec<TreatmentWrite> = rows
            .iter()
            .take(r)
            .enumerate()
            .map(|(i, id)| {
                let mut v = vals(T + 10_000 + i as i64);
                v.insulin = finite(i as f64);
                replace(*id, v)
            })
            .collect();
        let written = write_at(&db.pool, T, &replaces).await.expect("replaces");
        assert_eq!(written.len(), r);
        let stored = get_ids(&db.pool, &rows[..r]).await;
        assert_eq!(stored[0].values.insulin, finite(0.0));
        if r > 341 {
            assert_eq!(stored[341].values.insulin, finite(341.0));
        }
        assert_eq!(stored[r - 1].values.insulin, finite((r - 1) as f64));
    }

    let a = ids.next_id();
    let b = ids.next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[insert(a, vals(T)), insert(b, vals(T))],
    )
    .await
    .expect("insert in tx");
    let mut replaced = vals(T + 1);
    replaced.notes = Some(text16384("replaced-in-same-tx"));
    write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[replace(a, replaced)],
    )
    .await
    .expect("replace rows inserted earlier in the same transaction");
    tx.commit().await.expect("commit");
    let stored = get_ids(&db.pool, &[a, b]).await;
    assert_eq!(
        stored[0].values.notes.as_ref().map(BoundedText::as_str),
        Some("replaced-in-same-tx")
    );
    db.close().await;
}

#[test]
fn chunks_stay_below_bind_limit() {
    assert_eq!(insert_binds_per_row(), 25);
    assert_eq!(replace_binds_per_row(), 24);
    assert_eq!(find_keys_binds_per_row(), 3);
    assert_eq!(soft_delete_binds_per_row(), 2);
    assert_eq!(insert_rows_per_chunk(), 327);
    assert_eq!(replace_rows_per_chunk(), 341);
    assert_eq!(find_keys_rows_per_chunk(), 2_730);
    assert_eq!(soft_delete_rows_per_chunk(), 4_096);
    assert_eq!(327 * 25, 8_175);
    assert_eq!(341 * 24, 8_184);
    assert_eq!(2_730 * 3, 8_190);
    assert_eq!(4_096 * 2, 8_192);
    assert!(insert_rows_per_chunk() * insert_binds_per_row() <= WRITE_BINDS_PER_STATEMENT);
    assert!(replace_rows_per_chunk() * replace_binds_per_row() <= WRITE_BINDS_PER_STATEMENT);
    assert!(find_keys_rows_per_chunk() * find_keys_binds_per_row() <= WRITE_BINDS_PER_STATEMENT);
    assert!(
        soft_delete_rows_per_chunk() * soft_delete_binds_per_row() <= WRITE_BINDS_PER_STATEMENT
    );
}

#[tokio::test]
async fn find_keys_matches_instant_and_event_type_exactly() {
    let db = test_db::open().await;
    let ids = ids();
    let a = ids.next_id();
    let b = ids.next_id();
    let c = ids.next_id();
    let d = ids.next_id();
    let e = ids.next_id();
    let f = ids.next_id();
    let g = ids.next_id();
    let mut va = vals(T);
    va.event_type = Some(text1024("Meal Bolus"));
    va.carbs = finite(30.0);
    let mut vb = vals(T);
    vb.event_type = Some(text1024("Meal Bolus"));
    let vc = vals(T);
    let mut vd = vals(T);
    vd.event_type = Some(text1024(""));
    let mut ve = vals(T + 1);
    ve.event_type = Some(text1024("Meal Bolus"));
    let mut vf = vals(T);
    vf.event_type = Some(text1024("Meal Bolus\0x"));
    let mut vg = vals(T);
    vg.event_type = Some(text1024("Note"));
    write_at(
        &db.pool,
        T,
        &[
            insert(a, va),
            insert(b, vb),
            insert(c, vc),
            insert(d, vd),
            insert(e, ve),
            insert(f, vf),
            TreatmentWrite::Insert {
                id: g,
                values: vg,
                validity: Validity::Deleted,
            },
        ],
    )
    .await
    .expect("insert");

    let keys = [
        TreatmentKey {
            occurred_at: instant(T),
            event_type: Some("Meal Bolus"),
        },
        TreatmentKey {
            occurred_at: instant(T),
            event_type: None,
        },
        TreatmentKey {
            occurred_at: instant(T),
            event_type: Some(""),
        },
        TreatmentKey {
            occurred_at: instant(T),
            event_type: Some("Note"),
        },
        TreatmentKey {
            occurred_at: instant(T),
            event_type: Some("Meal"),
        },
    ];
    let mut conn = db.pool.acquire().await.expect("acquire");
    let hits = find_keys(&mut conn, &keys).await.expect("find_keys");
    let of = |k: usize| {
        hits.iter()
            .filter(|h| h.key == k)
            .map(|h| h.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(of(0), vec![a, b]);
    assert_eq!(
        hits.iter().find(|h| h.id == a).map(|h| h.carbs),
        Some(finite(30.0))
    );
    assert_eq!(of(1), vec![c]);
    assert_eq!(of(2), vec![d]);
    assert_eq!(of(3), vec![g]);
    assert_eq!(of(4), Vec::<CoreId>::new());
    assert!(hits.iter().all(|h| h.id != f));
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn nul_bytes_round_trip() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut values = vals(T);
    values.event_type = Some(text1024("a\0b"));
    values.notes = Some(text16384("\0"));
    values.author = Some(text1024("x\0"));
    write_at(&db.pool, T, &[insert(id, values.clone())])
        .await
        .expect("insert");
    assert_eq!(get_ids(&db.pool, &[id]).await[0].values, values);
    db.close().await;
}

#[tokio::test]
async fn soft_delete_ticks_once_and_keeps_first_deletion() {
    let db = test_db::open().await;
    let ids = ids();
    let rows: Vec<CoreId> = (0..3).map(|_| ids.next_id()).collect();
    write_at(
        &db.pool,
        T,
        &rows
            .iter()
            .map(|id| insert(*id, vals(T)))
            .collect::<Vec<_>>(),
    )
    .await
    .expect("insert");
    sqlx::query("UPDATE treatments SET deleted_at = ?1 WHERE id = ?2")
        .bind(T - 5)
        .bind(rows[1].as_bytes().to_vec())
        .execute(&db.pool)
        .await
        .expect("pre-delete row 2");

    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let stamps = soft_delete(
        &mut tx,
        EpochMillis::new(T + 100),
        &DriftWarner::new(),
        &rows,
    )
    .await
    .expect("soft_delete");
    tx.commit().await.expect("commit");
    assert_eq!(
        stamps.iter().map(|s| s.get()).collect::<Vec<_>>(),
        vec![T + 100, T + 101, T + 102]
    );
    let stored = get_ids(&db.pool, &rows).await;
    assert_eq!(stored[0].deleted_at, Some(EpochMillis::new(T + 100)));
    assert_eq!(stored[1].deleted_at, Some(EpochMillis::new(T - 5)));
    assert_eq!(stored[2].deleted_at, Some(EpochMillis::new(T + 102)));
    assert_eq!(stored[0].modified_at, Some(EpochMillis::new(T + 100)));
    assert_eq!(stored[1].modified_at, Some(EpochMillis::new(T + 101)));
    assert_eq!(stored[2].modified_at, Some(EpochMillis::new(T + 102)));

    let unknown = ids.next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let missing = soft_delete(
        &mut tx,
        EpochMillis::new(T + 200),
        &DriftWarner::new(),
        &[unknown],
    )
    .await;
    tx.rollback().await.expect("rollback");
    assert!(
        matches!(missing, Err(TreatmentsError::Missing)),
        "{missing:?}"
    );
    db.close().await;
}

#[tokio::test]
async fn delete_removes_and_counts() {
    let db = test_db::open().await;
    let ids = ids();
    let a = ids.next_id();
    let b = ids.next_id();
    write_at(&db.pool, T, &[insert(a, vals(T)), insert(b, vals(T))])
        .await
        .expect("insert");
    let clock = last(&db.pool).await;
    let unknown = ids.next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    assert_eq!(delete(&mut tx, &[a, unknown]).await.expect("delete"), 1);
    assert_eq!(delete(&mut tx, &[]).await.expect("empty"), 0);
    tx.commit().await.expect("commit");
    assert_eq!(count(&db.pool).await, 1);
    assert_eq!(get_ids(&db.pool, &[b]).await.len(), 1);
    assert_eq!(last(&db.pool).await, clock);
    db.close().await;
}

#[tokio::test]
async fn glucose_values_keep_their_unit_and_bits() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut values = vals(T);
    values.glucose = Some(
        Glucose::new(
            FiniteF64::try_from(5.5).expect("finite"),
            GlucoseUnit::MmolL,
        )
        .expect("glucose"),
    );
    values.targets = Some(
        GlucoseTargets::new(
            GlucoseUnit::MgDl,
            Some(FiniteF64::try_from(80.0).expect("finite")),
            None,
        )
        .expect("targets"),
    );
    let carbs = 0.1 + 0.2;
    values.carbs = finite(carbs);
    write_at(&db.pool, T, &[insert(id, values)])
        .await
        .expect("insert");
    let row = get_ids(&db.pool, &[id]).await;
    let glucose = row[0].values.glucose.expect("glucose");
    assert_eq!(glucose.unit(), GlucoseUnit::MmolL);
    assert_eq!(glucose.value().get().to_bits(), 5.5f64.to_bits());
    let targets = row[0].values.targets.expect("targets");
    assert_eq!(targets.unit(), GlucoseUnit::MgDl);
    assert_eq!(targets.top().map(FiniteF64::get), Some(80.0));
    assert_eq!(targets.bottom(), None);
    assert_eq!(
        row[0].values.carbs.expect("carbs").get().to_bits(),
        carbs.to_bits()
    );
    assert_eq!(
        GlucoseTargets::new(GlucoseUnit::MgDl, None, None),
        Err(crate::glucose::GlucoseError::OutOfRange)
    );
    assert_eq!(
        GlucoseTargets::new(
            GlucoseUnit::MmolL,
            Some(FiniteF64::try_from(1e308).expect("finite")),
            None
        ),
        Err(crate::glucose::GlucoseError::OutOfRange)
    );
    db.close().await;
}

async fn seed_rows(pool: &SqlitePool, n: usize) -> Vec<CoreId> {
    let ids = ids();
    let rows: Vec<CoreId> = (0..n).map(|_| ids.next_id()).collect();
    let writes: Vec<TreatmentWrite> = rows
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let mut v = vals(T + i as i64);
            v.event_type = Some(text1024("Meal Bolus"));
            insert(*id, v)
        })
        .collect();
    write_at(pool, T, &writes).await.expect("seed");
    rows
}

async fn explain_built(pool: &SqlitePool, sql: &str) -> String {
    query_plan_sql(pool, sql).await
}

async fn assert_plans(pool: &SqlitePool, rows: &[CoreId], chunk: usize) {
    let values = vals(T);
    let insert_chunk: Vec<_> = rows
        .iter()
        .take(chunk.min(insert_rows_per_chunk()))
        .map(|id| (id, &values, Validity::Valid, T))
        .collect();
    let _ = explain_built(pool, &plan_sql(&build_insert_query(&insert_chunk))).await;

    let replace_n = chunk.min(replace_rows_per_chunk()).min(rows.len());
    let replace_chunk: Vec<_> = rows
        .iter()
        .take(replace_n)
        .map(|id| (id, &values, Validity::Valid, T))
        .collect();
    let replace_plan = explain_built(pool, &plan_sql(&build_replace_query(&replace_chunk))).await;
    assert!(
        replace_plan.contains("sqlite_autoindex_treatments_1 (id=?)"),
        "{replace_plan}"
    );
    assert_pk_search(&replace_plan, "treatments", "id");

    let soft_n = chunk.min(soft_delete_rows_per_chunk()).min(rows.len());
    let soft_chunk: Vec<_> = rows.iter().take(soft_n).map(|id| (*id, T)).collect();
    let soft_plan = explain_built(pool, &plan_sql(&build_soft_delete_query(&soft_chunk))).await;
    assert!(
        soft_plan.contains("sqlite_autoindex_treatments_1 (id=?)"),
        "{soft_plan}"
    );
    assert_pk_search(&soft_plan, "treatments", "id");

    let get_n = chunk.min(1_000).min(rows.len());
    let get_ids = &rows[..get_n];
    let get_plan = query_plan_bound(
        pool,
        &plan_sql(&build_get_many_query(get_ids)),
        Some(&ids_json(get_ids)),
    )
    .await;
    assert!(
        get_plan.contains("sqlite_autoindex_treatments_1 (id=?)"),
        "{get_plan}"
    );
    assert_pk_search(&get_plan, "t", "id");

    let delete_plan = query_plan_bound(
        pool,
        &plan_sql(&build_delete_query(get_ids)),
        Some(&ids_json(get_ids)),
    )
    .await;
    assert!(
        delete_plan.contains("sqlite_autoindex_treatments_1 (id=?)"),
        "{delete_plan}"
    );
    assert_pk_search(&delete_plan, "treatments", "id");

    let key_n = chunk.min(find_keys_rows_per_chunk());
    let keys: Vec<(i64, TreatmentKey<'_>)> = (0..key_n)
        .map(|i| {
            (
                i as i64,
                TreatmentKey {
                    occurred_at: instant(T + i as i64),
                    event_type: Some("Meal Bolus"),
                },
            )
        })
        .collect();
    let find_plan = explain_built(pool, &plan_sql(&build_find_keys_query(&keys))).await;
    assert!(
        find_plan.contains(
            "SEARCH t USING INDEX treatments_event_type_occurred_at (event_type=? AND occurred_at=?)"
        ),
        "{find_plan}"
    );
    assert!(
        find_plan
            .lines()
            .all(|line| !line.starts_with("SCAN treatments") && !line.starts_with("SCAN t")),
        "{find_plan}"
    );
}

#[tokio::test]
async fn explain_query_plans_use_indexes() {
    let db = test_db::open().await;
    let rows = seed_rows(&db.pool, 4_096).await;
    assert!(rows.len() >= 2_000);
    assert_plans(&db.pool, &rows, 4_096).await;
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_plans(&db.pool, &rows, 4_096).await;
    assert_plans(&db.pool, &rows, 1).await;
    db.close().await;
}

#[tokio::test]
async fn write_returns_server_created_at_per_row() {
    let db = test_db::open().await;
    let ids = ids();
    let first = ids.next_id();
    write_at(&db.pool, T, &[insert(first, vals(T))])
        .await
        .expect("insert");
    let imported = ids.next_id();
    sqlx::query(
        "INSERT INTO treatments (id, modified_at, server_created_at, occurred_at) VALUES (?1, NULL, NULL, ?2)",
    )
    .bind(imported.as_bytes().to_vec())
    .bind(T)
    .execute(&db.pool)
    .await
    .expect("imported");

    let fresh = ids.next_id();
    let written = write_at(
        &db.pool,
        T + 10,
        &[
            insert(fresh, vals(T)),
            replace(first, vals(T + 1)),
            replace(imported, vals(T + 2)),
        ],
    )
    .await
    .expect("mixed write");
    let k = T + 10;
    assert_eq!(
        written,
        vec![
            TreatmentWritten {
                stamp: EpochMillis::new(k),
                server_created_at: Some(EpochMillis::new(k)),
            },
            TreatmentWritten {
                stamp: EpochMillis::new(k + 1),
                server_created_at: Some(EpochMillis::new(T)),
            },
            TreatmentWritten {
                stamp: EpochMillis::new(k + 2),
                server_created_at: None,
            },
        ]
    );

    let rows: Vec<CoreId> = (0..342).map(|_| ids.next_id()).collect();
    write_at(
        &db.pool,
        T,
        &rows
            .iter()
            .map(|id| insert(*id, vals(T)))
            .collect::<Vec<_>>(),
    )
    .await
    .expect("seed 342");
    let replaces: Vec<TreatmentWrite> = rows.iter().map(|id| replace(*id, vals(T + 3))).collect();
    let written = write_at(&db.pool, T + 50, &replaces)
        .await
        .expect("342 replaces");
    assert_eq!(written.len(), 342);
    let first_stamp = written[0].stamp.get();
    for (i, id) in rows.iter().enumerate() {
        assert_eq!(written[i].stamp.get(), first_stamp + i as i64);
        let row = get_ids(&db.pool, &[*id]).await;
        assert_eq!(row[0].values.occurred_at, instant(T + 3));
        assert_eq!(written[i].server_created_at, row[0].server_created_at);
    }

    let before: Vec<(Vec<u8>, Option<i64>, i64)> =
        sqlx::query_as("SELECT id, server_created_at, occurred_at FROM treatments ORDER BY id")
            .fetch_all(&db.pool)
            .await
            .expect("snapshot");
    let clock = last(&db.pool).await;
    let mut bad = replaces.clone();
    let last_idx = bad.len() - 1;
    bad[last_idx] = replace(ids.next_id(), vals(T + 9));
    let missing = write_at(&db.pool, T + 80, &bad).await;
    assert!(
        matches!(missing, Err(TreatmentsError::Missing)),
        "{missing:?}"
    );
    let after: Vec<(Vec<u8>, Option<i64>, i64)> =
        sqlx::query_as("SELECT id, server_created_at, occurred_at FROM treatments ORDER BY id")
            .fetch_all(&db.pool)
            .await
            .expect("after");
    assert_eq!(before, after);
    assert_eq!(last(&db.pool).await, clock);
    db.close().await;
}

#[tokio::test]
async fn find_keys_crosses_a_chunk_boundary() {
    let db = test_db::open().await;
    let ids = ids();
    let a0 = ids.next_id();
    let a1 = ids.next_id();
    let b0 = ids.next_id();
    let b1 = ids.next_id();
    let mut v0 = vals(T);
    v0.event_type = Some(text1024("K0"));
    let mut v1 = vals(T);
    v1.event_type = Some(text1024("K0"));
    let mut v2 = vals(T + 2_730);
    v2.event_type = Some(text1024("K2730"));
    let mut v3 = vals(T + 2_730);
    v3.event_type = Some(text1024("K2730"));
    write_at(
        &db.pool,
        T,
        &[
            insert(a0, v0),
            insert(a1, v1),
            insert(b0, v2),
            insert(b1, v3),
        ],
    )
    .await
    .expect("insert");

    let mut keys: Vec<TreatmentKey<'_>> = (0..2_731)
        .map(|i| TreatmentKey {
            occurred_at: instant(T + i as i64),
            event_type: Some("none"),
        })
        .collect();
    keys[0] = TreatmentKey {
        occurred_at: instant(T),
        event_type: Some("K0"),
    };
    keys[2_730] = TreatmentKey {
        occurred_at: instant(T + 2_730),
        event_type: Some("K2730"),
    };
    let mut conn = db.pool.acquire().await.expect("acquire");
    let hits = find_keys(&mut conn, &keys).await.expect("find_keys");
    assert_eq!(
        hits.iter()
            .filter(|h| h.key == 0)
            .map(|h| h.id)
            .collect::<Vec<_>>(),
        vec![a0, a1]
    );
    assert_eq!(
        hits.iter()
            .filter(|h| h.key == 2_730)
            .map(|h| h.id)
            .collect::<Vec<_>>(),
        vec![b0, b1]
    );
    assert!(
        hits.windows(2)
            .all(|pair| (pair[0].key, pair[0].id) <= (pair[1].key, pair[1].id))
    );
    let empty = find_keys(&mut conn, &[]).await.expect("empty");
    assert!(empty.is_empty());
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn get_many_dedups_and_keeps_first_order() {
    let db = test_db::open().await;
    let ids = ids();
    let a = ids.next_id();
    let b = ids.next_id();
    let c = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[
            insert(a, vals(T)),
            insert(b, vals(T)),
            TreatmentWrite::Insert {
                id: c,
                values: vals(T),
                validity: Validity::Deleted,
            },
        ],
    )
    .await
    .expect("insert");
    let unknown = ids.next_id();
    let got = get_ids(&db.pool, &[c, a, c, unknown, b]).await;
    assert_eq!(
        got.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![c, a, b]
    );
    assert!(got[0].deleted_at.is_some());
    db.close().await;
}

#[tokio::test]
async fn soft_delete_crosses_a_chunk_boundary() {
    let db = test_db::open().await;
    let ids = ids();
    let rows: Vec<CoreId> = (0..4_097).map(|_| ids.next_id()).collect();
    write_at(
        &db.pool,
        T,
        &rows
            .iter()
            .map(|id| insert(*id, vals(T)))
            .collect::<Vec<_>>(),
    )
    .await
    .expect("insert");
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let stamps = soft_delete(
        &mut tx,
        EpochMillis::new(T + 10_000),
        &DriftWarner::new(),
        &rows,
    )
    .await
    .expect("soft_delete");
    tx.commit().await.expect("commit");
    assert_eq!(stamps.len(), 4_097);
    assert_eq!(stamps[0].get(), T + 10_000);
    assert_eq!(stamps[4_096].get(), T + 10_000 + 4_096);
    let stored = get_ids(&db.pool, &rows).await;
    assert_eq!(stored.len(), 4_097);
    for (i, (row, stamp)) in stored.iter().zip(&stamps).enumerate() {
        assert_eq!(row.id, rows[i], "row {i} order");
        assert_eq!(row.modified_at, Some(*stamp), "row {i} modified_at");
        assert_eq!(row.deleted_at, Some(*stamp), "row {i} deleted_at");
    }
    db.close().await;
}

#[tokio::test]
async fn migration_creates_only_used_indexes() {
    let db = test_db::open().await;
    let indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('treatments') ORDER BY name")
            .fetch_all(&db.pool)
            .await
            .expect("index list");
    assert_eq!(
        indexes,
        [
            "sqlite_autoindex_treatments_1",
            "treatments_event_type_occurred_at",
            "treatments_modified_at",
            "treatments_occurred_at"
        ]
    );
    db.close().await;
}

#[cfg(debug_assertions)]
#[tokio::test]
#[should_panic(expected = "must be unique")]
async fn duplicate_ids_are_caller_bugs_write() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let _ = write_at(&db.pool, T, &[insert(id, vals(T)), insert(id, vals(T + 1))]).await;
}

#[cfg(debug_assertions)]
#[tokio::test]
#[should_panic(expected = "must be unique")]
async fn duplicate_ids_are_caller_bugs_soft_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, vals(T))])
        .await
        .expect("insert");
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let _ = soft_delete(
        &mut tx,
        EpochMillis::new(T + 1),
        &DriftWarner::new(),
        &[id, id],
    )
    .await;
}

#[cfg(debug_assertions)]
#[tokio::test]
#[should_panic(expected = "must be unique")]
async fn duplicate_ids_are_caller_bugs_find_keys() {
    let db = test_db::open().await;
    let key = TreatmentKey {
        occurred_at: instant(T),
        event_type: Some("Meal Bolus"),
    };
    let mut conn = db.pool.acquire().await.expect("acquire");
    let _ = find_keys(&mut conn, &[key, key]).await;
}

#[tokio::test]
async fn treatments_write_shares_the_callers_warner() {
    let db = test_db::open().await;
    let ids = ids();
    write_at(&db.pool, T + 600_000, &[insert(ids.next_id(), vals(T))])
        .await
        .expect("advance clock");

    let warner = DriftWarner::new();
    let now = EpochMillis::new(T);
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let written = write(&mut tx, now, &warner, &[insert(ids.next_id(), vals(T))])
        .await
        .expect("write");
    tx.commit().await.expect("commit");
    let stamps: Vec<EpochMillis> = written.into_iter().map(|row| row.stamp).collect();
    let last = *stamps.last().expect("stamp");
    assert!(DriftWarner::new().maybe_warn(last, now));
    assert!(!warner.maybe_warn(last, now));
    db.close().await;
}

#[tokio::test]
async fn treatments_soft_delete_shares_the_callers_warner() {
    let db = test_db::open().await;
    let ids = ids();
    let id = ids.next_id();
    write_at(&db.pool, T + 600_000, &[insert(id, vals(T))])
        .await
        .expect("advance clock");

    let warner = DriftWarner::new();
    let now = EpochMillis::new(T);
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let stamps = soft_delete(&mut tx, now, &warner, &[id])
        .await
        .expect("soft_delete");
    tx.commit().await.expect("commit");
    let last = *stamps.last().expect("stamp");
    assert!(DriftWarner::new().maybe_warn(last, now));
    assert!(!warner.maybe_warn(last, now));
    db.close().await;
}

type TreatmentField = Field<TreatmentColumn, crate::query::NoColumn>;

const CORE_FIELD_NAMES: &[(&str, TreatmentColumn)] = &[
    ("modified_at", TreatmentColumn::ModifiedAt),
    ("server_created_at", TreatmentColumn::ServerCreatedAt),
    ("deleted_at", TreatmentColumn::DeletedAt),
    ("occurred_at", TreatmentColumn::OccurredAt),
    ("utc_offset_min", TreatmentColumn::UtcOffsetMin),
    ("event_type", TreatmentColumn::EventType),
    ("insulin", TreatmentColumn::Insulin),
    ("carbs", TreatmentColumn::Carbs),
    ("fat", TreatmentColumn::Fat),
    ("protein", TreatmentColumn::Protein),
    ("duration_min", TreatmentColumn::DurationMin),
    ("rate", TreatmentColumn::Rate),
    ("percent", TreatmentColumn::Percent),
    ("absolute", TreatmentColumn::Absolute),
    ("relative", TreatmentColumn::Relative),
    ("notes", TreatmentColumn::Notes),
    ("author", TreatmentColumn::Author),
    ("glucose", TreatmentColumn::Glucose),
    ("glucose_unit", TreatmentColumn::GlucoseUnit),
    ("glucose_source", TreatmentColumn::GlucoseSource),
    ("target_top", TreatmentColumn::TargetTop),
    ("target_bottom", TreatmentColumn::TargetBottom),
    ("target_unit", TreatmentColumn::TargetUnit),
    ("profile_name", TreatmentColumn::ProfileName),
    ("is_live", TreatmentColumn::IsLive),
];

const CORE_FIELDS: FieldMap<TreatmentColumn> = FieldMap::new(CORE_FIELD_NAMES);

fn instant_value(ms: i64) -> Value {
    Value::Instant(EpochMillis::new(ms))
}

fn real_value(f: f64) -> Value {
    Value::Real(FiniteF64::try_from(f).expect("finite"))
}

fn text_value(s: &str) -> Value {
    Value::Text(s.to_owned())
}

fn ids_of(rows: &[Treatment]) -> Vec<CoreId> {
    rows.iter().map(|row| row.id).collect()
}

fn cmp(col: TreatmentColumn, op: CmpOp, value: Value) -> Filter<TreatmentField> {
    Filter::Cmp {
        col: Field::Core(col),
        op,
        value,
    }
}

fn core_query(
    filter: Filter<TreatmentField>,
    visibility: Visibility,
    dir: Dir,
    limit: u32,
) -> Query<TreatmentField> {
    Query {
        filter,
        visibility,
        sort: vec![SortKey {
            col: Field::Core(TreatmentColumn::OccurredAt),
            dir,
        }],
        limit,
        skip: 0,
    }
}

fn occurred_window(from: i64, to: i64) -> Filter<TreatmentField> {
    Filter::And(vec![
        cmp(TreatmentColumn::OccurredAt, CmpOp::Gte, instant_value(from)),
        cmp(TreatmentColumn::OccurredAt, CmpOp::Lt, instant_value(to)),
    ])
}

async fn seed_live_and_deleted(pool: &SqlitePool) -> (CoreId, CoreId) {
    let ids = ids();
    let live = ids.next_id();
    let deleted = ids.next_id();
    write_at(
        pool,
        T,
        &[
            insert(live, full_values(T)),
            TreatmentWrite::Insert {
                id: deleted,
                values: full_values(T + 1),
                validity: Validity::Deleted,
            },
        ],
    )
    .await
    .expect("insert");
    (live, deleted)
}

async fn search_treatments(pool: &SqlitePool, q: &Query<TreatmentField>) -> Vec<Treatment> {
    let mut conn = pool.acquire().await.expect("acquire");
    search::<NoExt<TreatmentTable>>(&mut conn, q, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("search")
        .into_iter()
        .map(|(row, _)| row)
        .collect()
}

async fn plan_treatments(pool: &SqlitePool, q: &Query<TreatmentField>) -> String {
    let mut conn = pool.acquire().await.expect("acquire");
    explain_search::<NoExt<TreatmentTable>>(&mut conn, q).await
}

async fn analyze(pool: &SqlitePool) {
    sqlx::query("ANALYZE").execute(pool).await.expect("ANALYZE");
}

fn four_day_query() -> Query<TreatmentField> {
    core_query(
        occurred_window(SERIES_END - FOUR_DAY_MS, SERIES_END + 1),
        Visibility::Live,
        Dir::Desc,
        10,
    )
}

fn assert_occurred_at_window(plan: &str) {
    assert!(
        plan.contains(
            "SEARCH t USING INDEX treatments_occurred_at (occurred_at>? AND occurred_at<?)"
        ),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
}

fn assert_event_type_occurred_at(plan: &str) {
    assert!(
        plan.contains(
            "SEARCH t USING INDEX treatments_event_type_occurred_at (event_type=? AND occurred_at>"
        ),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
}

fn assert_occurred_at_gt(plan: &str) {
    assert!(
        plan.contains("SEARCH t USING INDEX treatments_occurred_at (occurred_at>?)"),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
}

/// Table contract with the native map; select names unique; 25 columns.
#[tokio::test]
async fn treatment_table_contract() {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    assert_table_contract::<TreatmentTable>(&mut conn, &CORE_FIELDS).await;
    drop(conn);
    assert_select_columns_unique::<NoExt<TreatmentTable>>("ext_");
    assert_field_map_names_unique(&CORE_FIELDS);
    for col in TreatmentTable::columns() {
        assert!(
            CORE_FIELD_NAMES.iter().any(|(_, mapped)| mapped == col),
            "{col:?} missing from the native map"
        );
    }
    assert_eq!(TreatmentTable::columns().len(), 25);
    assert_eq!(TreatmentTable::columns().len(), CORE_FIELD_NAMES.len());
    db.close().await;
}

/// Search rows equal `get_many` for the same ids, including a soft-deleted row under `All`.
#[tokio::test]
async fn search_decodes_treatment_rows() {
    let db = test_db::open().await;
    let (live, deleted) = seed_live_and_deleted(&db.pool).await;
    let q = core_query(Filter::And(vec![]), Visibility::All, Dir::Asc, 10);
    let rows = search_treatments(&db.pool, &q).await;
    assert_eq!(rows.len(), 2);
    assert_eq!(ids_of(&rows), vec![live, deleted]);
    assert_eq!(rows, get_ids(&db.pool, &[live, deleted]).await);
    db.close().await;
}

#[tokio::test]
async fn search_live_hides_soft_deleted() {
    let db = test_db::open().await;
    let (live, _) = seed_live_and_deleted(&db.pool).await;
    let q = core_query(Filter::And(vec![]), Visibility::Live, Dir::Desc, 10);
    assert_eq!(ids_of(&search_treatments(&db.pool, &q).await), vec![live]);
    db.close().await;
}

/// Walking pages of live rows yields each id once, `occurred_at DESC, id DESC`.
#[tokio::test]
async fn search_page_does_not_drop_or_repeat() {
    let db = test_db::open().await;
    query_fixture::seed(&db.pool).await;
    let filter = Filter::And(vec![]);
    let search_q = core_query(filter.clone(), Visibility::Live, Dir::Desc, 1_000);
    let page_q = PageQuery {
        filter,
        visibility: Visibility::Live,
        sort: search_q.sort.clone(),
        // Live DESC: five later extras, then the first of the three-row occurred_at tie at
        // SERIES_END, so page 1 ends inside that tie.
        limit: 6,
        residual_leading_sort: false,
    };
    let mut conn = db.pool.acquire().await.expect("acquire");
    let searched: Vec<CoreId> =
        search::<NoExt<TreatmentTable>>(&mut conn, &search_q, DEFAULT_STATEMENT_BUDGET)
            .await
            .expect("search")
            .into_iter()
            .map(|(row, _)| row.id)
            .collect();
    let mut after = None;
    let mut paged = Vec::new();
    loop {
        let page = search_page::<NoExt<TreatmentTable>>(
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
                .map(|(row, _)| (row.values.occurred_at.get().get(), row.id)),
        );
        match page.next {
            Some(cursor) => after = Some(cursor),
            None => break,
        }
    }
    drop(conn);
    let live: i64 = sqlx::query_scalar("SELECT count(*) FROM treatments WHERE deleted_at IS NULL")
        .fetch_one(&db.pool)
        .await
        .expect("live count");
    assert_eq!(i64::try_from(paged.len()).expect("page length"), live);
    for pair in paged.windows(2) {
        let (prev_at, prev_id) = pair[0];
        let (next_at, next_id) = pair[1];
        assert!(
            prev_at > next_at || (prev_at == next_at && prev_id > next_id),
            "page order must be occurred_at DESC, id DESC"
        );
    }
    let paged_ids: Vec<CoreId> = paged.iter().map(|(_, id)| *id).collect();
    assert!(paged_ids.len() > searched.len());
    assert_eq!(&paged_ids[..searched.len()], searched.as_slice());
    let unique: std::collections::HashSet<_> = paged_ids.iter().copied().collect();
    assert_eq!(unique.len(), paged_ids.len());
    db.close().await;
}

#[tokio::test]
async fn count_matches_search_len() {
    let db = test_db::open().await;
    query_fixture::seed(&db.pool).await;
    let filter = occurred_window(SERIES_END - FOUR_DAY_MS, SERIES_END + 1);
    let q = core_query(filter.clone(), Visibility::Live, Dir::Desc, 1_000);
    let rows = search_treatments(&db.pool, &q).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let n = crate::query::count::<NoExt<TreatmentTable>>(
        &mut conn,
        &filter,
        Visibility::Live,
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect("count");
    drop(conn);
    assert_eq!(n, u64::try_from(rows.len()).expect("search length"));
    db.close().await;
}

#[tokio::test]
async fn filter_occurred_at_range() {
    let db = test_db::open().await;
    let ids = ids();
    let (a, b, c) = (ids.next_id(), ids.next_id(), ids.next_id());
    let writes = [
        insert(a, vals(T)),
        insert(b, vals(T + 10)),
        insert(c, vals(T + 20)),
    ];
    write_at(&db.pool, T, &writes).await.expect("insert");
    let q = core_query(
        occurred_window(T + 10, T + 20),
        Visibility::Live,
        Dir::Desc,
        10,
    );
    assert_eq!(ids_of(&search_treatments(&db.pool, &q).await), vec![b]);
    db.close().await;
}

#[tokio::test]
async fn filter_insulin() {
    let db = test_db::open().await;
    let ids = ids();
    let (zero, missing, dose) = (ids.next_id(), ids.next_id(), ids.next_id());
    let mut zero_vals = vals(T);
    zero_vals.insulin = finite(0.0);
    let mut dose_vals = vals(T + 1);
    dose_vals.insulin = finite(2.5);
    let writes = [
        insert(zero, zero_vals),
        insert(missing, vals(T + 2)),
        insert(dose, dose_vals),
    ];
    write_at(&db.pool, T, &writes).await.expect("insert");
    let q = core_query(
        cmp(TreatmentColumn::Insulin, CmpOp::Eq, real_value(0.0)),
        Visibility::Live,
        Dir::Desc,
        10,
    );
    assert_eq!(ids_of(&search_treatments(&db.pool, &q).await), vec![zero]);
    db.close().await;
}

#[tokio::test]
async fn filter_carbs() {
    let db = test_db::open().await;
    let ids = ids();
    let (zero, missing, meal) = (ids.next_id(), ids.next_id(), ids.next_id());
    let mut zero_vals = vals(T);
    zero_vals.carbs = finite(0.0);
    let mut meal_vals = vals(T + 1);
    meal_vals.carbs = finite(30.0);
    let writes = [
        insert(zero, zero_vals),
        insert(missing, vals(T + 2)),
        insert(meal, meal_vals),
    ];
    write_at(&db.pool, T, &writes).await.expect("insert");
    let eq = core_query(
        cmp(TreatmentColumn::Carbs, CmpOp::Eq, real_value(0.0)),
        Visibility::Live,
        Dir::Desc,
        10,
    );
    assert_eq!(ids_of(&search_treatments(&db.pool, &eq).await), vec![zero]);
    let exists = core_query(
        Filter::Exists {
            col: Field::Core(TreatmentColumn::Carbs),
            exists: true,
        },
        Visibility::Live,
        Dir::Asc,
        10,
    );
    assert_eq!(
        ids_of(&search_treatments(&db.pool, &exists).await),
        vec![zero, meal]
    );
    db.close().await;
}

#[tokio::test]
async fn filter_duration_min() {
    let db = test_db::open().await;
    let ids = ids();
    let (zero, missing, timed) = (ids.next_id(), ids.next_id(), ids.next_id());
    let mut zero_vals = vals(T);
    zero_vals.duration_min = finite(0.0);
    let mut timed_vals = vals(T + 1);
    timed_vals.duration_min = finite(30.0);
    let writes = [
        insert(zero, zero_vals),
        insert(missing, vals(T + 2)),
        insert(timed, timed_vals),
    ];
    write_at(&db.pool, T, &writes).await.expect("insert");
    let eq = core_query(
        cmp(TreatmentColumn::DurationMin, CmpOp::Eq, real_value(0.0)),
        Visibility::Live,
        Dir::Desc,
        10,
    );
    assert_eq!(ids_of(&search_treatments(&db.pool, &eq).await), vec![zero]);
    let exists = core_query(
        Filter::Exists {
            col: Field::Core(TreatmentColumn::DurationMin),
            exists: true,
        },
        Visibility::Live,
        Dir::Asc,
        10,
    );
    assert_eq!(
        ids_of(&search_treatments(&db.pool, &exists).await),
        vec![zero, timed]
    );
    db.close().await;
}

#[tokio::test]
async fn filter_absolute() {
    let db = test_db::open().await;
    let ids = ids();
    let (zero, missing) = (ids.next_id(), ids.next_id());
    let mut zero_vals = vals(T);
    zero_vals.absolute = finite(0.0);
    let writes = [insert(zero, zero_vals), insert(missing, vals(T + 1))];
    write_at(&db.pool, T, &writes).await.expect("insert");
    let q = core_query(
        cmp(TreatmentColumn::Absolute, CmpOp::Eq, real_value(0.0)),
        Visibility::Live,
        Dir::Desc,
        10,
    );
    assert_eq!(ids_of(&search_treatments(&db.pool, &q).await), vec![zero]);
    db.close().await;
}

#[tokio::test]
async fn filter_event_type_exact() {
    let db = test_db::open().await;
    let ids = ids();
    let (empty, missing, note) = (ids.next_id(), ids.next_id(), ids.next_id());
    let mut empty_vals = vals(T);
    empty_vals.event_type = Some(text1024(""));
    let mut note_vals = vals(T + 1);
    note_vals.event_type = Some(text1024("Note"));
    let writes = [
        insert(empty, empty_vals),
        insert(missing, vals(T + 2)),
        insert(note, note_vals),
    ];
    write_at(&db.pool, T, &writes).await.expect("insert");
    let empty_q = core_query(
        cmp(TreatmentColumn::EventType, CmpOp::Eq, text_value("")),
        Visibility::Live,
        Dir::Desc,
        10,
    );
    assert_eq!(
        ids_of(&search_treatments(&db.pool, &empty_q).await),
        vec![empty]
    );
    let missing_q = core_query(
        Filter::Exists {
            col: Field::Core(TreatmentColumn::EventType),
            exists: false,
        },
        Visibility::Live,
        Dir::Desc,
        10,
    );
    assert_eq!(
        ids_of(&search_treatments(&db.pool, &missing_q).await),
        vec![missing]
    );
    db.close().await;
}

#[tokio::test]
async fn filter_event_type_regex() {
    let db = test_db::open().await;
    let ids = ids();
    let (note, notes, meal) = (ids.next_id(), ids.next_id(), ids.next_id());
    let mut note_vals = vals(T);
    note_vals.event_type = Some(text1024("Note"));
    let mut notes_vals = vals(T + 1);
    notes_vals.event_type = Some(text1024("Notes"));
    let mut meal_vals = vals(T + 2);
    meal_vals.event_type = Some(text1024("Meal Bolus"));
    let writes = [
        insert(note, note_vals),
        insert(notes, notes_vals),
        insert(meal, meal_vals),
    ];
    write_at(&db.pool, T, &writes).await.expect("insert");
    let mut budget = RegexBudget::new();
    let unanchored = core_query(
        Filter::Regex {
            col: Field::Core(TreatmentColumn::EventType),
            pattern: Pattern::new("Note", false, &mut budget).expect("pattern"),
        },
        Visibility::Live,
        Dir::Asc,
        10,
    );
    assert_eq!(
        ids_of(&search_treatments(&db.pool, &unanchored).await),
        vec![note, notes]
    );
    let mut budget = RegexBudget::new();
    let anchored = core_query(
        Filter::Regex {
            col: Field::Core(TreatmentColumn::EventType),
            pattern: Pattern::new("^Note$", false, &mut budget).expect("pattern"),
        },
        Visibility::Live,
        Dir::Asc,
        10,
    );
    assert_eq!(
        ids_of(&search_treatments(&db.pool, &anchored).await),
        vec![note]
    );
    db.close().await;
}

#[tokio::test]
async fn filter_deleted_at() {
    let db = test_db::open().await;
    let (_, deleted) = seed_live_and_deleted(&db.pool).await;
    let stamp = get_ids(&db.pool, &[deleted]).await[0]
        .deleted_at
        .expect("deleted_at")
        .get();
    let q = core_query(
        cmp(TreatmentColumn::DeletedAt, CmpOp::Eq, instant_value(stamp)),
        Visibility::All,
        Dir::Desc,
        10,
    );
    assert_eq!(
        ids_of(&search_treatments(&db.pool, &q).await),
        vec![deleted]
    );
    db.close().await;
}

#[tokio::test]
async fn filter_glucose_matches_stored_number_not_mgdl() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut values = vals(T);
    values.glucose = Some(
        Glucose::new(
            FiniteF64::try_from(5.5).expect("finite"),
            GlucoseUnit::MmolL,
        )
        .expect("glucose"),
    );
    write_at(&db.pool, T, &[insert(id, values)])
        .await
        .expect("insert");
    let matched = search_treatments(
        &db.pool,
        &core_query(
            cmp(TreatmentColumn::Glucose, CmpOp::Eq, real_value(5.5)),
            Visibility::Live,
            Dir::Desc,
            10,
        ),
    )
    .await;
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].id, id);
    let glucose = matched[0].values.glucose.expect("glucose");
    assert_eq!(glucose.value().get(), 5.5);
    assert_eq!(glucose.unit(), GlucoseUnit::MmolL);
    let missed = search_treatments(
        &db.pool,
        &core_query(
            cmp(TreatmentColumn::Glucose, CmpOp::Eq, real_value(99.0)),
            Visibility::Live,
            Dir::Desc,
            10,
        ),
    )
    .await;
    assert!(missed.is_empty());
    db.close().await;
}

#[tokio::test]
async fn filter_targets_match_stored_number_not_mgdl() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut values = vals(T);
    values.targets = Some(
        GlucoseTargets::new(
            GlucoseUnit::MmolL,
            Some(FiniteF64::try_from(5.5).expect("finite")),
            None,
        )
        .expect("targets"),
    );
    write_at(&db.pool, T, &[insert(id, values)])
        .await
        .expect("insert");
    let matched_q = core_query(
        cmp(TreatmentColumn::TargetTop, CmpOp::Eq, real_value(5.5)),
        Visibility::Live,
        Dir::Desc,
        10,
    );
    assert_eq!(
        ids_of(&search_treatments(&db.pool, &matched_q).await),
        vec![id]
    );
    let missed = search_treatments(
        &db.pool,
        &core_query(
            cmp(TreatmentColumn::TargetTop, CmpOp::Eq, real_value(99.0)),
            Visibility::Live,
            Dir::Desc,
            10,
        ),
    )
    .await;
    assert!(missed.is_empty());
    db.close().await;
}

#[tokio::test]
async fn search_sort_occurred_at_desc_appends_id() {
    let db = test_db::open().await;
    query_fixture::seed(&db.pool).await;
    let q = core_query(
        occurred_window(SERIES_END - FOUR_DAY_MS, SERIES_END + 1),
        Visibility::Live,
        Dir::Desc,
        20,
    );
    let rows = search_treatments(&db.pool, &q).await;
    assert!(rows.len() >= 2);
    for pair in rows.windows(2) {
        let prev_at = pair[0].values.occurred_at.get().get();
        let next_at = pair[1].values.occurred_at.get().get();
        assert!(
            prev_at > next_at || (prev_at == next_at && pair[0].id > pair[1].id),
            "occurred_at DESC, id DESC"
        );
    }
    db.close().await;
}

#[tokio::test]
async fn search_sort_occurred_at_asc() {
    let db = test_db::open().await;
    let ids = ids();
    let (a, b) = (ids.next_id(), ids.next_id());
    write_at(&db.pool, T, &[insert(a, vals(T)), insert(b, vals(T))])
        .await
        .expect("insert");
    let q = core_query(Filter::And(vec![]), Visibility::Live, Dir::Asc, 10);
    assert_eq!(ids_of(&search_treatments(&db.pool, &q).await), vec![a, b]);
    db.close().await;
}

#[tokio::test]
async fn search_sort_event_type_asc_appends_id() {
    let db = test_db::open().await;
    let ids = ids();
    let (missing, meal, note) = (ids.next_id(), ids.next_id(), ids.next_id());
    let mut meal_vals = vals(T + 1);
    meal_vals.event_type = Some(text1024("Meal Bolus"));
    let mut note_vals = vals(T + 2);
    note_vals.event_type = Some(text1024("Note"));
    let writes = [
        insert(missing, vals(T)),
        insert(meal, meal_vals),
        insert(note, note_vals),
    ];
    write_at(&db.pool, T, &writes).await.expect("insert");
    let rows = search_treatments(
        &db.pool,
        &Query {
            filter: Filter::And(vec![]),
            visibility: Visibility::Live,
            sort: vec![SortKey {
                col: Field::Core(TreatmentColumn::EventType),
                dir: Dir::Asc,
            }],
            limit: 10,
            skip: 0,
        },
    )
    .await;
    assert_eq!(ids_of(&rows), vec![missing, meal, note]);
    db.close().await;
}

#[tokio::test]
async fn explain_occurred_at_four_day_window() {
    let db = test_db::open().await;
    query_fixture::seed(&db.pool).await;
    let q = four_day_query();
    assert_occurred_at_window(&plan_treatments(&db.pool, &q).await);
    analyze(&db.pool).await;
    assert_occurred_at_window(&plan_treatments(&db.pool, &q).await);
    db.close().await;
}

#[tokio::test]
async fn explain_event_type_and_occurred_at() {
    let db = test_db::open().await;
    query_fixture::seed(&db.pool).await;
    let q = core_query(
        Filter::And(vec![
            cmp(TreatmentColumn::EventType, CmpOp::Eq, text_value("Note")),
            cmp(
                TreatmentColumn::OccurredAt,
                CmpOp::Gte,
                instant_value(FIXTURE_T),
            ),
        ]),
        Visibility::Live,
        Dir::Desc,
        10,
    );
    assert_event_type_occurred_at(&plan_treatments(&db.pool, &q).await);
    analyze(&db.pool).await;
    assert_event_type_occurred_at(&plan_treatments(&db.pool, &q).await);
    db.close().await;
}

#[tokio::test]
async fn explain_occurred_at_page_2() {
    let db = test_db::open().await;
    query_fixture::seed(&db.pool).await;
    let page_q = PageQuery {
        filter: occurred_window(SERIES_END - FOUR_DAY_MS, SERIES_END + 1),
        visibility: Visibility::Live,
        sort: vec![SortKey {
            col: Field::Core(TreatmentColumn::OccurredAt),
            dir: Dir::Desc,
        }],
        limit: 10,
        residual_leading_sort: false,
    };
    let mut conn = db.pool.acquire().await.expect("acquire");
    let first =
        search_page::<NoExt<TreatmentTable>>(&mut conn, &page_q, None, DEFAULT_STATEMENT_BUDGET)
            .await
            .expect("page 1");
    let cursor = first.next.expect("page 2 cursor");
    let plan =
        explain_search_page::<NoExt<TreatmentTable>>(&mut conn, &page_q, Some(&cursor)).await;
    assert_occurred_at_window(&plan);
    analyze(&db.pool).await;
    let plan =
        explain_search_page::<NoExt<TreatmentTable>>(&mut conn, &page_q, Some(&cursor)).await;
    assert_occurred_at_window(&plan);
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn explain_occurred_at_gt_asc() {
    let db = test_db::open().await;
    query_fixture::seed(&db.pool).await;
    let q = core_query(
        cmp(
            TreatmentColumn::OccurredAt,
            CmpOp::Gt,
            instant_value(FIXTURE_T),
        ),
        Visibility::Live,
        Dir::Asc,
        500,
    );
    assert_occurred_at_gt(&plan_treatments(&db.pool, &q).await);
    analyze(&db.pool).await;
    assert_occurred_at_gt(&plan_treatments(&db.pool, &q).await);
    db.close().await;
}

#[tokio::test]
async fn search_wrong_value_type_no_sql() {
    let db = test_db::open().await;
    sqlx::query("DROP TABLE ns_treatments")
        .execute(&db.pool)
        .await
        .expect("drop ns_treatments");
    sqlx::query("DROP TABLE treatments")
        .execute(&db.pool)
        .await
        .expect("drop treatments");
    let q = core_query(
        cmp(
            TreatmentColumn::OccurredAt,
            CmpOp::Eq,
            text_value("not-an-instant"),
        ),
        Visibility::Live,
        Dir::Desc,
        10,
    );
    let mut conn = db.pool.acquire().await.expect("acquire");
    let err = search::<NoExt<TreatmentTable>>(&mut conn, &q, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect_err("wrong type");
    drop(conn);
    assert!(matches!(err, QueryError::Invalid(InvalidQuery::ValueType)));
    db.close().await;
}

#[tokio::test]
async fn treatments_hard_delete_returning_carries_last_stored_stamp() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let ids = ids();
    let a = ids.next_id();
    let b = ids.next_id();
    write_at(&db.pool, T, &[insert(a, vals(T)), insert(b, vals(T))])
        .await
        .expect("insert");
    let stored_a = get_ids(&db.pool, &[a]).await;
    sqlx::query("UPDATE treatments SET modified_at = NULL WHERE id = ?1")
        .bind(b.as_bytes().to_vec())
        .execute(&db.pool)
        .await
        .expect("null stamp");
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    assert_eq!(delete(&mut tx, &[a, b]).await.expect("delete"), 2);
    tx.commit().await.expect("commit");
    let batch = rx.try_recv().expect("batch");
    assert_eq!(batch.len(), 2);
    let a_event = batch.iter().find(|event| event.id == a).expect("a");
    let b_event = batch.iter().find(|event| event.id == b).expect("b");
    assert_eq!(a_event.op, Op::Delete);
    assert_eq!(a_event.collection, Collection::Treatments);
    assert_eq!(a_event.srv_modified, stored_a[0].modified_at);
    assert_eq!(b_event.srv_modified, None);
    db.close().await;
}

#[tokio::test]
async fn stored_author_over_char_cap_is_column_decode() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let author = format!("\0{}", "a".repeat(1025));
    sqlx::query("INSERT INTO treatments (id, occurred_at, author) VALUES (?1, 0, ?2)")
        .bind(id.as_bytes().to_vec())
        .bind(&author)
        .execute(&db.pool)
        .await
        .expect("insert over-long author past CHECK via NUL");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let get_err = get_many(&mut conn, &[id])
        .await
        .expect_err("get_many rejects stored author");
    match get_err {
        TreatmentsError::Db(sqlx::Error::ColumnDecode { index, .. }) => {
            assert_eq!(index, "\"author\"");
        }
        other => panic!("expected TreatmentsError::Db(ColumnDecode), got {other:?}"),
    }

    let search_err = search::<NoExt<TreatmentTable>>(
        &mut conn,
        &core_query(Filter::And(vec![]), Visibility::All, Dir::Asc, 1_000),
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect_err("search rejects stored author");
    match search_err {
        QueryError::Db(sqlx::Error::ColumnDecode { index, .. }) => {
            assert_eq!(index, "\"author\"");
        }
        other => panic!("expected QueryError::Db(ColumnDecode), got {other:?}"),
    }
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn stored_unit_out_of_check_is_column_decode() {
    let db = test_db::open().await;
    let ids = ids();
    let glucose_id = ids.next_id();
    let target_id = ids.next_id();
    let mut conn = db.pool.acquire().await.expect("acquire");
    sqlx::query("PRAGMA ignore_check_constraints = ON")
        .execute(&mut *conn)
        .await
        .expect("ignore checks");
    sqlx::query(
        "INSERT INTO treatments (id, occurred_at, glucose, glucose_unit) VALUES (?1, 0, 100.0, 'mg/dl')",
    )
    .bind(glucose_id.as_bytes().to_vec())
    .execute(&mut *conn)
    .await
    .expect("insert glucose_unit outside CHECK");
    sqlx::query(
        "INSERT INTO treatments (id, occurred_at, target_top, target_unit) VALUES (?1, 0, 180.0, 'mg/dl')",
    )
    .bind(target_id.as_bytes().to_vec())
    .execute(&mut *conn)
    .await
    .expect("insert target_unit outside CHECK");

    let glucose_err = super::repo::get_many(&mut conn, &[glucose_id])
        .await
        .expect_err("get_many rejects stored glucose_unit");
    match glucose_err {
        sqlx::Error::ColumnDecode { index, .. } => {
            assert_eq!(index, "\"glucose_unit\"");
        }
        other => panic!("expected ColumnDecode, got {other:?}"),
    }

    let target_err = super::repo::get_many(&mut conn, &[target_id])
        .await
        .expect_err("get_many rejects stored target_unit");
    match target_err {
        sqlx::Error::ColumnDecode { index, .. } => {
            assert_eq!(index, "\"target_unit\"");
        }
        other => panic!("expected ColumnDecode, got {other:?}"),
    }

    sqlx::query("PRAGMA ignore_check_constraints = OFF")
        .execute(&mut *conn)
        .await
        .expect("restore checks");
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn unpaired_glucose_or_targets_is_column_decode() {
    let db = test_db::open().await;
    let ids = ids();
    let glucose_id = ids.next_id();
    let top_id = ids.next_id();
    let unit_id = ids.next_id();
    let mut conn = db.pool.acquire().await.expect("acquire");
    sqlx::query("PRAGMA ignore_check_constraints = ON")
        .execute(&mut *conn)
        .await
        .expect("ignore checks");
    sqlx::query("INSERT INTO treatments (id, occurred_at, glucose) VALUES (?1, 0, 100.0)")
        .bind(glucose_id.as_bytes().to_vec())
        .execute(&mut *conn)
        .await
        .expect("insert glucose without unit");
    sqlx::query("INSERT INTO treatments (id, occurred_at, target_top) VALUES (?1, 0, 180.0)")
        .bind(top_id.as_bytes().to_vec())
        .execute(&mut *conn)
        .await
        .expect("insert target_top without unit");
    sqlx::query("INSERT INTO treatments (id, occurred_at, target_unit) VALUES (?1, 0, 'mg/dL')")
        .bind(unit_id.as_bytes().to_vec())
        .execute(&mut *conn)
        .await
        .expect("insert target_unit without top or bottom");

    let glucose_err = super::repo::get_many(&mut conn, &[glucose_id])
        .await
        .expect_err("get_many rejects unpaired glucose");
    match glucose_err {
        sqlx::Error::ColumnDecode { index, .. } => {
            assert_eq!(index, "glucose");
        }
        other => panic!("expected ColumnDecode, got {other:?}"),
    }

    let top_err = super::repo::get_many(&mut conn, &[top_id])
        .await
        .expect_err("get_many rejects target_top without unit");
    match top_err {
        sqlx::Error::ColumnDecode { index, .. } => {
            assert_eq!(index, "targets");
        }
        other => panic!("expected ColumnDecode, got {other:?}"),
    }

    let unit_err = super::repo::get_many(&mut conn, &[unit_id])
        .await
        .expect_err("get_many rejects target_unit without top or bottom");
    match unit_err {
        sqlx::Error::ColumnDecode { index, .. } => {
            assert_eq!(index, "targets");
        }
        other => panic!("expected ColumnDecode, got {other:?}"),
    }

    sqlx::query("PRAGMA ignore_check_constraints = OFF")
        .execute(&mut *conn)
        .await
        .expect("restore checks");
    drop(conn);
    db.close().await;
}
