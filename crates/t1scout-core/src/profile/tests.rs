use sqlx::SqlitePool;

use super::repo::{
    build_delete_query, build_delete_stores_query, build_get_many_query,
    build_load_schedules_query, build_load_stores_query, build_replace_query,
    build_schedule_insert_query, build_store_insert_query, current_sql, newest_ids_sql,
    replace_rows_per_chunk, schedule_rows_per_chunk, store_rows_per_chunk,
};
use super::*;
use crate::change_feed::{ChangeFeed, Collection, Op};
use crate::clock::DriftWarner;
use crate::db::WriteTx;
use crate::glucose::{Glucose, GlucoseUnit};
use crate::id::IdSource;
use crate::number::FiniteF64;
use crate::row::ids_json;
use crate::test_db;
use crate::time::EpochMillis;

const T: i64 = 1_768_464_000_000;
const DAY_MS: i64 = 86_400_000;
const LIMIT: i64 = EpochMillis::HTTP_DATE_LIMIT.get();

fn id_source() -> IdSource {
    IdSource::sequence(T as u64, 1)
}

fn instant(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant in range")
}

fn text256(s: &str) -> BoundedText<256> {
    BoundedText::new(s.to_owned()).expect("name")
}

fn vals() -> ProfileValues {
    ProfileValues {
        recorded_at: instant(T),
        valid_from: Some(instant(T)),
        default_store: Some(text256("Synthetic")),
        units: GlucoseUnit::MmolL,
        stores: Vec::new(),
    }
}

fn finite(f: f64) -> FiniteF64 {
    FiniteF64::try_from(f).expect("finite")
}

fn seconds(s: u32) -> SecondOfDay {
    SecondOfDay::new(s).expect("seconds of day")
}

fn glucose(v: f64, unit: GlucoseUnit) -> Glucose {
    Glucose::new(finite(v), unit).expect("glucose")
}

fn text1024(s: &str) -> BoundedText<1024> {
    BoundedText::new(s.to_owned()).expect("timezone")
}

fn empty_store(name: &str, units: GlucoseUnit) -> ProfileStore {
    ProfileStore {
        name: text256(name),
        units,
        dia: None,
        carbs_hr: None,
        delay: None,
        timezone: None,
        schedules: ProfileSchedules::default(),
    }
}

fn spec_store() -> ProfileStore {
    ProfileStore {
        name: text256("Synthetic"),
        units: GlucoseUnit::MmolL,
        dia: Some(finite(5.0)),
        carbs_hr: None,
        delay: None,
        timezone: Some(text1024("UTC")),
        schedules: ProfileSchedules {
            basal: vec![SchedulePoint {
                seconds: seconds(0),
                value: finite(0.8),
            }],
            carbratio: vec![SchedulePoint {
                seconds: seconds(0),
                value: finite(10.0),
            }],
            sens: vec![GlucosePoint {
                seconds: seconds(0),
                value: glucose(2.5, GlucoseUnit::MmolL),
            }],
            target_low: vec![GlucosePoint {
                seconds: seconds(0),
                value: glucose(5.0, GlucoseUnit::MmolL),
            }],
            target_high: vec![GlucosePoint {
                seconds: seconds(0),
                value: glucose(7.0, GlucoseUnit::MmolL),
            }],
        },
    }
}

fn with_stores(stores: Vec<ProfileStore>) -> ProfileValues {
    let mut values = vals();
    values.stores = stores;
    values
}

fn insert(id: CoreId, values: ProfileValues) -> ProfileWrite {
    ProfileWrite::Insert {
        id,
        values,
        validity: Validity::Valid,
    }
}

fn insert_deleted(id: CoreId, values: ProfileValues) -> ProfileWrite {
    ProfileWrite::Insert {
        id,
        values,
        validity: Validity::Deleted,
    }
}

async fn write_at(
    pool: &SqlitePool,
    now: i64,
    writes: &[ProfileWrite],
) -> Result<Vec<EpochMillis>, ProfileError> {
    write_on_feed(pool, now, writes, ChangeFeed::new()).await
}

async fn write_on_feed(
    pool: &SqlitePool,
    now: i64,
    writes: &[ProfileWrite],
    feed: ChangeFeed,
) -> Result<Vec<EpochMillis>, ProfileError> {
    let mut tx = WriteTx::begin_for_tests(pool, feed).await.expect("begin");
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
    sqlx::query_scalar("SELECT count(*) FROM profile")
        .fetch_one(pool)
        .await
        .expect("count")
}

async fn get_ids(pool: &SqlitePool, ids: &[CoreId]) -> Vec<Profile> {
    let mut conn = pool.acquire().await.expect("acquire");
    get_many(&mut conn, ids).await.expect("get_many")
}

async fn current_row(pool: &SqlitePool) -> Option<Profile> {
    let mut conn = pool.acquire().await.expect("acquire");
    current(&mut conn).await.expect("current")
}

async fn query_plan_sql(pool: &SqlitePool, sql: &str) -> String {
    query_plan_bound(pool, sql, None).await
}

async fn query_plan_bound(pool: &SqlitePool, sql: &str, json: Option<&str>) -> String {
    let mut query = sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")));
    if let Some(json) = json {
        query = query.bind(json.to_owned());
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

fn assert_current_plan(plan: &str) {
    assert!(
        plan.lines()
            .any(|line| line.starts_with("SCAN profile USING INDEX profile_visible_valid_from")),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
}

fn assert_get_many_plan(plan: &str) {
    assert!(
        plan.lines().any(|line| {
            line.starts_with("SEARCH t USING INDEX sqlite_autoindex_profile_1 (id=?)")
        }),
        "{plan}"
    );
    assert!(
        plan.lines()
            .all(|line| !line.starts_with("SCAN profile") && !line.starts_with("SCAN t")),
        "{plan}"
    );
}

#[tokio::test]
async fn a1_insert_round_trip() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    let values = vals();
    let stamps = write_at(&db.pool, T, &[insert(a, values.clone())])
        .await
        .expect("write");
    assert_eq!(stamps, vec![EpochMillis::new(T)]);
    let got = get_ids(&db.pool, &[a]).await;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].id, a);
    assert_eq!(got[0].modified_at, Some(EpochMillis::new(T)));
    assert_eq!(got[0].server_created_at, Some(EpochMillis::new(T)));
    assert_eq!(got[0].deleted_at, None);
    assert_eq!(got[0].values, values);
    db.close().await;
}

#[tokio::test]
async fn a2_deleted_insert() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    let values = vals();
    let stamps = write_at(&db.pool, T, &[insert_deleted(a, values.clone())])
        .await
        .expect("write");
    assert_eq!(stamps, vec![EpochMillis::new(T)]);
    let got = get_ids(&db.pool, &[a]).await;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].deleted_at, Some(EpochMillis::new(T)));
    assert_eq!(got[0].values, values);
    assert_eq!(current_row(&db.pool).await, None);
    db.close().await;
}

#[tokio::test]
async fn a3_same_batch_duplicate() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    let result = write_at(&db.pool, T, &[insert(a, vals()), insert(a, vals())]).await;
    assert!(
        matches!(result, Err(ProfileError::DuplicateId)),
        "{result:?}"
    );
    assert_eq!(count(&db.pool).await, 0);
    assert_eq!(last(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn a4_cross_call_duplicate() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    write_at(&db.pool, T, &[insert(a, vals())])
        .await
        .expect("insert");
    assert_eq!(last(&db.pool).await, T);
    let before = get_ids(&db.pool, &[a]).await;

    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let result = write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[insert(a, vals())],
    )
    .await;
    assert!(
        matches!(result, Err(ProfileError::DuplicateId)),
        "{result:?}"
    );
    tx.rollback().await.expect("rollback");

    assert_eq!(get_ids(&db.pool, &[a]).await, before);
    assert_eq!(last(&db.pool).await, T);
    db.close().await;
}

#[tokio::test]
async fn a5_current() {
    let db = test_db::open().await;
    assert_eq!(current_row(&db.pool).await, None);

    let ids = id_source();
    let p1 = ids.next_id();
    let p2 = ids.next_id();
    let mut v1 = vals();
    v1.valid_from = Some(instant(T));
    let mut v2 = vals();
    v2.valid_from = Some(instant(T + DAY_MS));
    write_at(&db.pool, T, &[insert(p1, v1), insert(p2, v2)])
        .await
        .expect("p1 p2");
    assert_eq!(current_row(&db.pool).await.expect("p2").id, p2);

    let p3 = ids.next_id();
    let mut v3 = vals();
    v3.valid_from = Some(instant(T + DAY_MS));
    write_at(&db.pool, T, &[insert(p3, v3)]).await.expect("p3");
    assert_eq!(current_row(&db.pool).await.expect("p3").id, p3);
    db.close().await;

    let db = test_db::open().await;
    let ids = id_source();
    let p_null = ids.next_id();
    let p1 = ids.next_id();
    let mut v_null = vals();
    v_null.valid_from = None;
    let mut v1 = vals();
    v1.valid_from = Some(instant(T));
    write_at(&db.pool, T, &[insert(p_null, v_null), insert(p1, v1)])
        .await
        .expect("null and p1");
    assert_eq!(current_row(&db.pool).await.expect("p1").id, p1);
    db.close().await;

    let db = test_db::open().await;
    let ids = id_source();
    let p_null = ids.next_id();
    let p_null2 = ids.next_id();
    let mut v_null = vals();
    v_null.valid_from = None;
    write_at(
        &db.pool,
        T,
        &[insert(p_null, v_null.clone()), insert(p_null2, v_null)],
    )
    .await
    .expect("two nulls");
    assert_eq!(current_row(&db.pool).await.expect("null2").id, p_null2);
    db.close().await;

    let db = test_db::open().await;
    let ids = id_source();
    let a = ids.next_id();
    let b = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[insert_deleted(a, vals()), insert_deleted(b, vals())],
    )
    .await
    .expect("all deleted");
    assert_eq!(current_row(&db.pool).await, None);
    db.close().await;

    // A deleted row newer than the visible one is skipped (v1-profile-008 at storage).
    let db = test_db::open().await;
    let ids = id_source();
    let p1 = ids.next_id();
    let p_del = ids.next_id();
    let mut v1 = vals();
    v1.valid_from = Some(instant(T));
    let mut v_del = vals();
    v_del.valid_from = Some(instant(T + 2 * DAY_MS));
    write_at(&db.pool, T, &[insert(p1, v1), insert_deleted(p_del, v_del)])
        .await
        .expect("visible and newer deleted");
    assert_eq!(current_row(&db.pool).await.expect("p1").id, p1);
    db.close().await;
}

#[tokio::test]
async fn a6_get_many() {
    let db = test_db::open().await;
    let ids = id_source();
    let a = ids.next_id();
    let b = ids.next_id();
    let c = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[
            insert(a, vals()),
            insert(b, vals()),
            insert_deleted(c, vals()),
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
    let empty = get_ids(&db.pool, &[]).await;
    assert!(empty.is_empty());
    db.close().await;
}

#[tokio::test]
async fn a7_empty_cap_clock() {
    let db = test_db::open().await;
    assert_eq!(
        write_at(&db.pool, T, &[]).await.expect("empty"),
        Vec::<EpochMillis>::new()
    );
    assert_eq!(last(&db.pool).await, 0);

    let ids = id_source();
    let over: Vec<ProfileWrite> = (0..=MAX_WRITE_PROFILES)
        .map(|_| insert(ids.next_id(), vals()))
        .collect();
    let result = write_at(&db.pool, T, &over).await;
    assert!(matches!(result, Err(ProfileError::TooMany)), "{result:?}");
    assert_eq!(last(&db.pool).await, 0);
    assert_eq!(count(&db.pool).await, 0);

    sqlx::query("UPDATE change_clock SET last = ?1")
        .bind(LIMIT - 1)
        .execute(&db.pool)
        .await
        .expect("set last");
    let exhausted = write_at(&db.pool, T, &[insert(ids.next_id(), vals())]).await;
    assert!(
        matches!(exhausted, Err(ProfileError::ClockExhausted)),
        "{exhausted:?}"
    );
    assert_eq!(count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn a8_chunk() {
    let db = test_db::open().await;
    let ids = id_source();
    let rows: Vec<CoreId> = (0..1_025).map(|_| ids.next_id()).collect();
    let writes: Vec<ProfileWrite> = rows.iter().map(|id| insert(*id, vals())).collect();
    let stamps = write_at(&db.pool, T, &writes).await.expect("write");
    assert_eq!(stamps.len(), 1_025);
    assert_eq!(
        stamps.iter().map(|s| s.get()).collect::<Vec<_>>(),
        (0..1_025).map(|i| T + i).collect::<Vec<_>>()
    );
    let stored = get_ids(&db.pool, &rows).await;
    assert_eq!(stored.len(), 1_025);
    for (i, row) in stored.iter().enumerate() {
        assert_eq!(row.id, rows[i]);
        assert_eq!(row.modified_at, Some(EpochMillis::new(T + i as i64)));
        assert_eq!(row.server_created_at, Some(EpochMillis::new(T + i as i64)));
        assert_eq!(row.values, vals());
    }
    db.close().await;
}

#[tokio::test]
async fn a9_checks() {
    let db = test_db::open().await;
    let strict: i64 =
        sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = 'profile'")
            .fetch_one(&db.pool)
            .await
            .expect("profile exists");
    assert_eq!(strict, 1);

    sqlx::query(
        "INSERT INTO profile (id, recorded_at, units) VALUES (randomblob(16), 0, 'mmol/L')",
    )
    .execute(&db.pool)
    .await
    .expect("valid row");

    for sql in [
        "INSERT INTO profile (id, recorded_at, units) VALUES (randomblob(16), 0, 'mg/dl')",
        "INSERT INTO profile (id, recorded_at, units) VALUES (randomblob(16), 0, NULL)",
        "INSERT INTO profile (id, recorded_at, units) VALUES (randomblob(16), 253402207201000, 'mmol/L')",
        "INSERT INTO profile (id, recorded_at, units) VALUES (randomblob(16), NULL, 'mmol/L')",
        "INSERT INTO profile (id, recorded_at, valid_from, units) VALUES (randomblob(16), 0, 253402207201000, 'mmol/L')",
        "INSERT INTO profile (id, recorded_at, default_store, units) VALUES (randomblob(16), 0, printf('%.257c', 'a'), 'mmol/L')",
        "INSERT INTO profile (id, recorded_at, units) VALUES (randomblob(15), 0, 'mmol/L')",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&db.pool)
            .await
            .expect_err(sql);
    }
    db.close().await;
}

#[tokio::test]
async fn a10_nul() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    let mut values = vals();
    values.default_store = Some(text256("Syn\0thetic"));
    write_at(&db.pool, T, &[insert(a, values.clone())])
        .await
        .expect("insert");
    let got = get_ids(&db.pool, &[a]).await;
    assert_eq!(
        got[0]
            .values
            .default_store
            .as_ref()
            .map(BoundedText::as_str)
            .map(str::as_bytes),
        Some(b"Syn\0thetic".as_slice())
    );
    assert_eq!(got[0].values, values);
    db.close().await;
}

async fn seed_explain_rows(pool: &SqlitePool, n: usize) -> Vec<CoreId> {
    let ids = id_source();
    let rows: Vec<CoreId> = (0..n).map(|_| ids.next_id()).collect();
    let writes: Vec<ProfileWrite> = rows
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let mut values = vals();
            if i % 7 == 0 {
                values.valid_from = None;
            } else {
                values.valid_from = Some(instant(T + i as i64));
            }
            if i % 11 == 0 {
                insert_deleted(*id, values)
            } else {
                insert(*id, values)
            }
        })
        .collect();
    write_at(pool, T, &writes).await.expect("seed");
    rows
}

async fn assert_explain_plans(pool: &SqlitePool, rows: &[CoreId]) {
    let current_plan = query_plan_sql(pool, current_sql()).await;
    assert_current_plan(&current_plan);

    let many = &rows[..1_024];
    let many_plan = query_plan_bound(
        pool,
        &plan_sql(&build_get_many_query(many)),
        Some(&ids_json(many)),
    )
    .await;
    assert_get_many_plan(&many_plan);

    let one = &rows[..1];
    let one_plan = query_plan_bound(
        pool,
        &plan_sql(&build_get_many_query(one)),
        Some(&ids_json(one)),
    )
    .await;
    assert_get_many_plan(&one_plan);
}

#[tokio::test]
async fn a11_explain() {
    let db = test_db::open().await;
    let rows = seed_explain_rows(&db.pool, 2_048).await;
    assert!(rows.len() >= 2_048);
    assert_explain_plans(&db.pool, &rows).await;
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_explain_plans(&db.pool, &rows).await;
    db.close().await;
}

#[tokio::test]
async fn a12_indexes() {
    let db = test_db::open().await;
    let indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('profile') ORDER BY name")
            .fetch_all(&db.pool)
            .await
            .expect("index list");
    assert_eq!(
        indexes,
        ["profile_visible_valid_from", "sqlite_autoindex_profile_1"]
    );
    db.close().await;
}

#[tokio::test]
async fn profile_write_shares_the_callers_warner() {
    let db = test_db::open().await;
    let ids = id_source();
    write_at(&db.pool, T + 600_000, &[insert(ids.next_id(), vals())])
        .await
        .expect("advance clock");

    let warner = DriftWarner::new();
    let now = EpochMillis::new(T);
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let stamps = write(&mut tx, now, &warner, &[insert(ids.next_id(), vals())])
        .await
        .expect("write");
    tx.commit().await.expect("commit");
    let last = *stamps.last().expect("stamp");
    assert!(DriftWarner::new().maybe_warn(last, now));
    assert!(!warner.maybe_warn(last, now));
    db.close().await;
}

async fn child_count(pool: &SqlitePool, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(pool)
        .await
        .expect("child count")
}

#[tokio::test]
async fn b1_full_round_trip() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    let values = with_stores(vec![spec_store()]);
    write_at(&db.pool, T, &[insert(a, values.clone())])
        .await
        .expect("write");
    let got = get_ids(&db.pool, &[a]).await;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].values, values);
    let store = got[0].values.stores.first().expect("store");
    let sens = store.schedules.sens.first().expect("sens");
    assert_eq!(sens.value.value().get().to_bits(), 2.5f64.to_bits());
    assert_eq!(sens.value.unit(), GlucoseUnit::MmolL);
    db.close().await;
}

#[tokio::test]
async fn b2_unconverted() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    let mut store = empty_store("Synthetic", GlucoseUnit::MmolL);
    store.schedules.basal = vec![SchedulePoint {
        seconds: seconds(0),
        value: finite(0.8),
    }];
    store.schedules.sens = vec![
        GlucosePoint {
            seconds: seconds(0),
            value: glucose(2.5, GlucoseUnit::MmolL),
        },
        GlucosePoint {
            seconds: seconds(1),
            value: glucose(5.555, GlucoseUnit::MmolL),
        },
    ];
    store.schedules.target_low = vec![GlucosePoint {
        seconds: seconds(0),
        value: glucose(5.0, GlucoseUnit::MmolL),
    }];
    store.schedules.target_high = vec![GlucosePoint {
        seconds: seconds(0),
        value: glucose(7.0, GlucoseUnit::MmolL),
    }];
    write_at(&db.pool, T, &[insert(a, with_stores(vec![store]))])
        .await
        .expect("write");

    let units: String = sqlx::query_scalar("SELECT units FROM profile_store")
        .fetch_one(&db.pool)
        .await
        .expect("store units");
    assert_eq!(units, "mmol/L");

    let rows: Vec<(String, i64, f64)> = sqlx::query_as(
        "SELECT kind, position, value FROM profile_schedule ORDER BY kind, position",
    )
    .fetch_all(&db.pool)
    .await
    .expect("schedule values");
    let bits = |kind: &str, position: i64| {
        rows.iter()
            .find(|(k, p, _)| k == kind && *p == position)
            .map(|(_, _, v)| v.to_bits())
            .expect(kind)
    };
    assert_eq!(bits("sens", 0), 2.5f64.to_bits());
    assert_eq!(bits("sens", 1), 5.555f64.to_bits());
    assert_eq!(bits("target_low", 0), 5.0f64.to_bits());
    assert_eq!(bits("target_high", 0), 7.0f64.to_bits());
    assert_eq!(bits("basal", 0), 0.8f64.to_bits());
    db.close().await;
}

#[tokio::test]
async fn b3_two_stores() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    let night = ProfileStore {
        name: text256("Night"),
        units: GlucoseUnit::MmolL,
        dia: Some(finite(4.0)),
        carbs_hr: Some(finite(20.0)),
        delay: Some(finite(15.0)),
        timezone: Some(text1024("UTC")),
        schedules: ProfileSchedules::default(),
    };
    let synthetic = ProfileStore {
        name: text256("Synthetic"),
        units: GlucoseUnit::MgDl,
        dia: Some(finite(5.0)),
        carbs_hr: Some(finite(10.0)),
        delay: Some(finite(0.0)),
        timezone: Some(text1024("Europe/Warsaw")),
        schedules: ProfileSchedules::default(),
    };
    let values = with_stores(vec![night, synthetic]);
    write_at(&db.pool, T, &[insert(a, values.clone())])
        .await
        .expect("write");
    let got = get_ids(&db.pool, &[a]).await;
    assert_eq!(got[0].values, values);
    assert_eq!(
        got[0]
            .values
            .stores
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        ["Night", "Synthetic"]
    );
    db.close().await;
}

#[tokio::test]
async fn b4_duplicate_store_name() {
    let db = test_db::open().await;
    let ids = id_source();
    let a = ids.next_id();
    let values = with_stores(vec![
        empty_store("Synthetic", GlucoseUnit::MmolL),
        empty_store("Synthetic", GlucoseUnit::MmolL),
    ]);
    let result = write_at(&db.pool, T, &[insert(a, values)]).await;
    assert!(
        matches!(result, Err(ProfileError::DuplicateStoreName)),
        "{result:?}"
    );
    assert_eq!(count(&db.pool).await, 0);
    assert_eq!(child_count(&db.pool, "profile_store").await, 0);
    assert_eq!(last(&db.pool).await, 0);

    let b = ids.next_id();
    let nul_distinct = with_stores(vec![
        empty_store("Syn\0a", GlucoseUnit::MmolL),
        empty_store("Syn\0b", GlucoseUnit::MmolL),
    ]);
    write_at(&db.pool, T, &[insert(b, nul_distinct.clone())])
        .await
        .expect("NUL names that differ after the NUL");
    let got = get_ids(&db.pool, &[b]).await;
    assert_eq!(got[0].values, nul_distinct);
    assert_eq!(
        got[0]
            .values
            .stores
            .iter()
            .map(|s| s.name.as_str().as_bytes())
            .collect::<Vec<_>>(),
        [b"Syn\0a".as_slice(), b"Syn\0b".as_slice()]
    );

    let c = ids.next_id();
    let nul_dup = with_stores(vec![
        empty_store("Syn\0a", GlucoseUnit::MmolL),
        empty_store("Syn\0a", GlucoseUnit::MmolL),
    ]);
    let nul_result = write_at(&db.pool, T, &[insert(c, nul_dup)]).await;
    assert!(
        matches!(nul_result, Err(ProfileError::DuplicateStoreName)),
        "{nul_result:?}"
    );
    assert_eq!(count(&db.pool).await, 1);
    assert_eq!(child_count(&db.pool, "profile_store").await, 2);
    assert_eq!(last(&db.pool).await, T);
    db.close().await;
}

#[tokio::test]
async fn b5_caps() {
    let db = test_db::open().await;
    let ids = id_source();
    let stores: Vec<ProfileStore> = (0..=MAX_STORES_PER_PROFILE)
        .map(|i| empty_store(&format!("S{i:02}"), GlucoseUnit::MmolL))
        .collect();
    let over_stores = write_at(&db.pool, T, &[insert(ids.next_id(), with_stores(stores))]).await;
    assert!(
        matches!(over_stores, Err(ProfileError::TooManyStores)),
        "{over_stores:?}"
    );
    assert_eq!(last(&db.pool).await, 0);
    assert_eq!(count(&db.pool).await, 0);

    let mut store = empty_store("Synthetic", GlucoseUnit::MmolL);
    store.schedules.basal = (0..=MAX_SCHEDULE_ITEMS)
        .map(|i| SchedulePoint {
            seconds: seconds(u32::try_from(i).expect("seconds")),
            value: finite(1.0),
        })
        .collect();
    let over_items = write_at(
        &db.pool,
        T,
        &[insert(ids.next_id(), with_stores(vec![store]))],
    )
    .await;
    assert!(
        matches!(over_items, Err(ProfileError::TooManyScheduleItems)),
        "{over_items:?}"
    );
    assert_eq!(last(&db.pool).await, 0);
    assert_eq!(count(&db.pool).await, 0);
    db.close().await;
}

fn max_schedules() -> ProfileSchedules {
    let basal: Vec<SchedulePoint> = (0..MAX_SCHEDULE_ITEMS)
        .map(|i| SchedulePoint {
            seconds: seconds(u32::try_from(i).expect("seconds")),
            value: finite(1.0),
        })
        .collect();
    let glucose_points: Vec<GlucosePoint> = (0..MAX_SCHEDULE_ITEMS)
        .map(|i| GlucosePoint {
            seconds: seconds(u32::try_from(i).expect("seconds")),
            value: glucose(1.0, GlucoseUnit::MmolL),
        })
        .collect();
    ProfileSchedules {
        basal: basal.clone(),
        carbratio: basal,
        sens: glucose_points.clone(),
        target_low: glucose_points.clone(),
        target_high: glucose_points,
    }
}

#[tokio::test]
async fn b6_chunks() {
    let db = test_db::open().await;
    let ids = id_source();
    let a = ids.next_id();
    let mut store = empty_store("Synthetic", GlucoseUnit::MmolL);
    store.schedules = max_schedules();
    let values = with_stores(vec![store]);
    write_at(&db.pool, T, &[insert(a, values.clone())])
        .await
        .expect("1440 schedule rows");
    assert_eq!(child_count(&db.pool, "profile_schedule").await, 1_440);
    let got = get_ids(&db.pool, &[a]).await;
    assert_eq!(got[0].values, values);
    db.close().await;

    let db = test_db::open().await;
    let ids = id_source();
    let profile_ids: Vec<CoreId> = (0..17).map(|_| ids.next_id()).collect();
    let stores: Vec<ProfileStore> = (0..MAX_STORES_PER_PROFILE)
        .map(|i| empty_store(&format!("S{i:02}"), GlucoseUnit::MmolL))
        .collect();
    let writes: Vec<ProfileWrite> = profile_ids
        .iter()
        .map(|id| insert(*id, with_stores(stores.clone())))
        .collect();
    write_at(&db.pool, T, &writes).await.expect("1088 stores");
    assert_eq!(child_count(&db.pool, "profile_store").await, 1_088);
    let stored = get_ids(&db.pool, &profile_ids).await;
    assert_eq!(stored.len(), 17);
    for row in &stored {
        assert_eq!(row.values.stores.len(), MAX_STORES_PER_PROFILE);
        for (i, store) in row.values.stores.iter().enumerate() {
            assert_eq!(store.name.as_str(), format!("S{i:02}"));
        }
    }
    db.close().await;
}

#[tokio::test]
async fn b7_checks() {
    let db = test_db::open().await;
    let id = vec![1u8; 16];
    sqlx::query("INSERT INTO profile (id, recorded_at, units) VALUES (?1, 0, 'mmol/L')")
        .bind(id.clone())
        .execute(&db.pool)
        .await
        .expect("parent");
    sqlx::query(
        "INSERT INTO profile_store (profile_id, position, name, units) VALUES (?1, 0, 'Synthetic', 'mmol/L')",
    )
    .bind(id.clone())
    .execute(&db.pool)
    .await
    .expect("store");

    sqlx::query(
        "INSERT INTO profile_schedule (profile_id, store_position, kind, position, seconds, value) \
         VALUES (?1, 0, 'basal', 0, 0, 1e308)",
    )
    .bind(id.clone())
    .execute(&db.pool)
    .await
    .expect("basal 1e308 accepted");

    for sql in [
        "INSERT INTO profile_schedule (profile_id, store_position, kind, position, seconds, value) \
         VALUES (?1, 0, 'other', 0, 0, 1.0)",
        "INSERT INTO profile_schedule (profile_id, store_position, kind, position, seconds, value) \
         VALUES (?1, 0, 'basal', 1, 86400, 1.0)",
        "INSERT INTO profile_schedule (profile_id, store_position, kind, position, seconds, value) \
         VALUES (?1, 0, 'basal', 2, -1, 1.0)",
        "INSERT INTO profile_schedule (profile_id, store_position, kind, position, seconds, value) \
         VALUES (?1, 0, 'sens', 0, 0, 1e308)",
        "INSERT INTO profile_store (profile_id, position, name, units) VALUES (?1, 1, 'Night', NULL)",
        "INSERT INTO profile_schedule (profile_id, store_position, kind, position, seconds, value) \
         VALUES (?1, 9, 'basal', 0, 0, 1.0)",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
            .bind(id.clone())
            .execute(&db.pool)
            .await
            .expect_err(sql);
    }
    db.close().await;
}

#[tokio::test]
async fn b8_cascade() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    write_at(&db.pool, T, &[insert(a, with_stores(vec![spec_store()]))])
        .await
        .expect("write");
    assert_eq!(child_count(&db.pool, "profile_store").await, 1);
    assert_eq!(child_count(&db.pool, "profile_schedule").await, 5);
    sqlx::query("DELETE FROM profile WHERE id = ?1")
        .bind(a.as_bytes().to_vec())
        .execute(&db.pool)
        .await
        .expect("delete parent");
    assert_eq!(child_count(&db.pool, "profile_store").await, 0);
    assert_eq!(child_count(&db.pool, "profile_schedule").await, 0);
    db.close().await;
}

fn assert_child_load_plan(plan: &str, table: &str) {
    let needle = format!("SEARCH {table} USING PRIMARY KEY (profile_id=?)");
    assert!(plan.lines().any(|line| line.starts_with(&needle)), "{plan}");
    assert!(
        plan.lines()
            .all(|line| !line.starts_with(&format!("SCAN {table}"))),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
}

async fn seed_child_explain_rows(pool: &SqlitePool, n: usize) -> Vec<CoreId> {
    let ids = id_source();
    let rows: Vec<CoreId> = (0..n).map(|_| ids.next_id()).collect();
    let writes: Vec<ProfileWrite> = rows
        .iter()
        .map(|id| insert(*id, with_stores(vec![spec_store()])))
        .collect();
    write_at(pool, T, &writes).await.expect("seed children");
    rows
}

async fn assert_child_explain_plans(pool: &SqlitePool, rows: &[CoreId]) {
    let many = &rows[..1_024];
    let many_stores = query_plan_bound(
        pool,
        &plan_sql(&build_load_stores_query(many)),
        Some(&ids_json(many)),
    )
    .await;
    assert_child_load_plan(&many_stores, "profile_store");
    let many_schedules = query_plan_bound(
        pool,
        &plan_sql(&build_load_schedules_query(many)),
        Some(&ids_json(many)),
    )
    .await;
    assert_child_load_plan(&many_schedules, "profile_schedule");

    let one = &rows[..1];
    let one_stores = query_plan_bound(
        pool,
        &plan_sql(&build_load_stores_query(one)),
        Some(&ids_json(one)),
    )
    .await;
    assert_child_load_plan(&one_stores, "profile_store");
    let one_schedules = query_plan_bound(
        pool,
        &plan_sql(&build_load_schedules_query(one)),
        Some(&ids_json(one)),
    )
    .await;
    assert_child_load_plan(&one_schedules, "profile_schedule");

    // INSERT has no lookup index to assert. Plan the production builder SQL for a full chunk and a partial
    // chunk (review-rust.md Storage). SQLite may return no detail rows for a short INSERT.
    let store = spec_store();
    let store_full: Vec<_> = rows
        .iter()
        .take(store_rows_per_chunk())
        .map(|id| (id, 0i64, &store))
        .collect();
    let _ = query_plan_sql(pool, &plan_sql(&build_store_insert_query(&store_full))).await;
    let store_partial: Vec<_> = rows.iter().take(1).map(|id| (id, 0i64, &store)).collect();
    let _ = query_plan_sql(pool, &plan_sql(&build_store_insert_query(&store_partial))).await;

    let schedule_full: Vec<_> = (0..schedule_rows_per_chunk())
        .map(|i| {
            (
                &rows[0],
                0i64,
                "basal",
                i64::try_from(i).expect("position"),
                0i64,
                1.0,
            )
        })
        .collect();
    let _ = query_plan_sql(
        pool,
        &plan_sql(&build_schedule_insert_query(&schedule_full)),
    )
    .await;
    let schedule_partial = [(&rows[0], 0i64, "basal", 0i64, 0i64, 1.0)];
    let _ = query_plan_sql(
        pool,
        &plan_sql(&build_schedule_insert_query(&schedule_partial)),
    )
    .await;
}

#[tokio::test]
async fn b9_explain_indexes() {
    let db = test_db::open().await;
    let rows = seed_child_explain_rows(&db.pool, 2_048).await;
    assert!(rows.len() >= 2_048);
    assert_child_explain_plans(&db.pool, &rows).await;
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_child_explain_plans(&db.pool, &rows).await;

    let store_indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('profile_store') ORDER BY name")
            .fetch_all(&db.pool)
            .await
            .expect("store indexes");
    assert_eq!(
        store_indexes,
        [
            "sqlite_autoindex_profile_store_1",
            "sqlite_autoindex_profile_store_2"
        ]
    );
    let schedule_indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('profile_schedule') ORDER BY name")
            .fetch_all(&db.pool)
            .await
            .expect("schedule indexes");
    assert_eq!(schedule_indexes, ["sqlite_autoindex_profile_schedule_1"]);

    for table in ["profile_store", "profile_schedule"] {
        let sql: String = sqlx::query_scalar("SELECT sql FROM sqlite_master WHERE name = ?1")
            .bind(table)
            .fetch_one(&db.pool)
            .await
            .expect("sqlite_master");
        assert!(sql.contains("WITHOUT ROWID"), "{table}: {sql}");
    }
    db.close().await;
}

#[tokio::test]
async fn b10_snapshot_api() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    let values = with_stores(vec![spec_store()]);
    write_at(&db.pool, T, &[insert(a, values.clone())])
        .await
        .expect("write");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let pooled = get_many(&mut conn, &[a]).await.expect("pooled get_many");
    assert_eq!(pooled[0].values, values);
    let pooled_current = current(&mut conn).await.expect("pooled current");
    assert_eq!(pooled_current.expect("current").values, values);
    drop(conn);

    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let in_tx = get_many(&mut tx, &[a]).await.expect("savepoint get_many");
    assert_eq!(in_tx[0].values, values);
    let in_tx_current = current(&mut tx).await.expect("savepoint current");
    assert_eq!(in_tx_current.expect("current").values, values);
    tx.commit().await.expect("commit");
    db.close().await;
}

#[tokio::test]
async fn b11_store_unit_mismatch() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    let mut store = empty_store("Synthetic", GlucoseUnit::MmolL);
    store.schedules.sens = vec![GlucosePoint {
        seconds: seconds(0),
        value: glucose(50.0, GlucoseUnit::MgDl),
    }];
    let result = write_at(&db.pool, T, &[insert(a, with_stores(vec![store]))]).await;
    assert!(
        matches!(result, Err(ProfileError::StoreUnitMismatch)),
        "{result:?}"
    );
    assert_eq!(count(&db.pool).await, 0);
    assert_eq!(child_count(&db.pool, "profile_store").await, 0);
    assert_eq!(child_count(&db.pool, "profile_schedule").await, 0);
    assert_eq!(last(&db.pool).await, 0);
    db.close().await;
}

async fn newest(pool: &SqlitePool) -> Vec<CoreId> {
    let mut conn = pool.acquire().await.expect("acquire");
    newest_ids(&mut conn).await.expect("newest_ids")
}

#[tokio::test]
async fn newest_ids_empty_table_is_empty() {
    let db = test_db::open().await;
    assert!(newest(&db.pool).await.is_empty());
    db.close().await;
}

#[tokio::test]
async fn newest_ids_returns_the_newest_valid_from_tie_set() {
    let db = test_db::open().await;
    let ids = id_source();
    let older = ids.next_id();
    let a = ids.next_id();
    let b = ids.next_id();
    let mut older_vals = vals();
    older_vals.valid_from = Some(instant(T));
    let mut tie = vals();
    tie.valid_from = Some(instant(T + DAY_MS));
    write_at(
        &db.pool,
        T,
        &[
            insert(older, older_vals),
            insert(a, tie.clone()),
            insert(b, tie),
        ],
    )
    .await
    .expect("write");
    let mut got = newest(&db.pool).await;
    got.sort();
    let mut expect = vec![a, b];
    expect.sort();
    assert_eq!(got, expect);
    db.close().await;
}

#[tokio::test]
async fn newest_ids_skips_deleted_and_keeps_the_null_group() {
    let db = test_db::open().await;
    let ids = id_source();
    let deleted_newest = ids.next_id();
    let visible_null = ids.next_id();
    let mut newest_vals = vals();
    newest_vals.valid_from = Some(instant(T + DAY_MS));
    let mut null_vals = vals();
    null_vals.valid_from = None;
    write_at(
        &db.pool,
        T,
        &[
            insert_deleted(deleted_newest, newest_vals),
            insert(visible_null, null_vals),
        ],
    )
    .await
    .expect("write");
    assert_eq!(newest(&db.pool).await, vec![visible_null]);
    db.close().await;
}

#[tokio::test]
async fn newest_ids_explain_uses_visible_valid_from_index() {
    let db = test_db::open().await;
    seed_explain_rows(&db.pool, 2_048).await;
    let plan = query_plan_sql(&db.pool, newest_ids_sql()).await;
    assert!(
        plan.lines().any(|line| {
            line.contains("SEARCH profile USING")
                && line.contains("profile_visible_valid_from")
                && line.contains("(valid_from=?)")
        }),
        "{plan}"
    );
    assert!(
        plan.lines().any(|line| {
            line.contains("SCAN profile USING") && line.contains("profile_visible_valid_from")
        }),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    let plan = query_plan_sql(&db.pool, newest_ids_sql()).await;
    assert!(
        plan.lines().any(|line| {
            line.contains("SEARCH profile USING")
                && line.contains("profile_visible_valid_from")
                && line.contains("(valid_from=?)")
        }),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
    db.close().await;
}

#[tokio::test]
async fn stored_default_store_over_char_cap_is_column_decode() {
    let db = test_db::open().await;
    let id = id_source().next_id();
    // `length()` stops at the first NUL, so this passes the CHECK; BoundedText still rejects it on read.
    // `load_children` is never reached because the parent decode fails first.
    let default_store = format!("\0{}", "a".repeat(257));
    sqlx::query(
        "INSERT INTO profile (id, recorded_at, default_store, units) VALUES (?1, 0, ?2, 'mmol/L')",
    )
    .bind(id.as_bytes().to_vec())
    .bind(&default_store)
    .execute(&db.pool)
    .await
    .expect("insert over-long default_store past CHECK via NUL");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let get_err = get_many(&mut conn, &[id])
        .await
        .expect_err("get_many rejects stored default_store");
    match get_err {
        ProfileError::Db(sqlx::Error::ColumnDecode { index, .. }) => {
            assert_eq!(index, "\"default_store\"");
        }
        other => panic!("expected ProfileError::Db(ColumnDecode), got {other:?}"),
    }

    let current_err = current(&mut conn)
        .await
        .expect_err("current rejects stored default_store");
    match current_err {
        ProfileError::Db(sqlx::Error::ColumnDecode { index, .. }) => {
            assert_eq!(index, "\"default_store\"");
        }
        other => panic!("expected ProfileError::Db(ColumnDecode), got {other:?}"),
    }
    drop(conn);
    db.close().await;
}

// ---- Replace (#153 PR 3) ----

fn replace(id: CoreId, values: ProfileValues) -> ProfileWrite {
    ProfileWrite::Replace {
        id,
        values,
        validity: Validity::Valid,
    }
}

fn replace_deleted(id: CoreId, values: ProfileValues) -> ProfileWrite {
    ProfileWrite::Replace {
        id,
        values,
        validity: Validity::Deleted,
    }
}

fn named_store(name: &str) -> ProfileStore {
    let mut store = spec_store();
    store.name = text256(name);
    store
}

#[tokio::test]
async fn write_replace_keeps_server_created_at() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    write_at(&db.pool, T, &[insert(a, vals())])
        .await
        .expect("insert");
    let mut next = vals();
    next.default_store = Some(text256("Other"));
    next.valid_from = Some(instant(T + DAY_MS));
    let stamps = write_at(&db.pool, T + DAY_MS, &[replace(a, next.clone())])
        .await
        .expect("replace");
    assert_eq!(stamps, [EpochMillis::new(T + DAY_MS)]);
    let got = get_ids(&db.pool, &[a]).await;
    assert_eq!(got[0].modified_at, Some(EpochMillis::new(T + DAY_MS)));
    assert_eq!(got[0].server_created_at, Some(EpochMillis::new(T)));
    assert_eq!(got[0].values, next);
    assert_eq!(count(&db.pool).await, 1);
    db.close().await;
}

#[tokio::test]
async fn write_replace_rewrites_stores_and_schedules() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    write_at(
        &db.pool,
        T,
        &[insert(
            a,
            with_stores(vec![named_store("A"), named_store("B")]),
        )],
    )
    .await
    .expect("insert");
    assert_eq!(child_count(&db.pool, "profile_schedule").await, 10);
    let mut only = empty_store("C", GlucoseUnit::MgDl);
    only.schedules.basal = vec![SchedulePoint {
        seconds: seconds(3_600),
        value: finite(1.2),
    }];
    let next = with_stores(vec![only]);
    write_at(&db.pool, T + 1, &[replace(a, next.clone())])
        .await
        .expect("replace");
    let got = get_ids(&db.pool, &[a]).await;
    assert_eq!(got[0].values, next);
    assert_eq!(child_count(&db.pool, "profile_store").await, 1);
    assert_eq!(child_count(&db.pool, "profile_schedule").await, 1);
    db.close().await;
}

#[tokio::test]
async fn write_replace_sets_deleted_at_from_validity() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    write_at(&db.pool, T, &[insert(a, vals())])
        .await
        .expect("insert");
    write_at(&db.pool, T + 10, &[replace_deleted(a, vals())])
        .await
        .expect("delete by replace");
    let deleted = get_ids(&db.pool, &[a]).await;
    assert_eq!(deleted[0].deleted_at, Some(EpochMillis::new(T + 10)));
    write_at(&db.pool, T + 20, &[replace_deleted(a, vals())])
        .await
        .expect("still deleted");
    let kept = get_ids(&db.pool, &[a]).await;
    assert_eq!(kept[0].deleted_at, Some(EpochMillis::new(T + 10)));
    assert_eq!(kept[0].modified_at, Some(EpochMillis::new(T + 20)));
    write_at(&db.pool, T + 30, &[replace(a, vals())])
        .await
        .expect("revive");
    let revived = get_ids(&db.pool, &[a]).await;
    assert_eq!(revived[0].deleted_at, None);
    db.close().await;
}

#[tokio::test]
async fn write_replace_missing_id_is_missing_and_rolls_back() {
    let db = test_db::open().await;
    let ids = id_source();
    let (a, gone) = (ids.next_id(), ids.next_id());
    write_at(&db.pool, T, &[insert(a, with_stores(vec![spec_store()]))])
        .await
        .expect("insert");
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let result = write_on_feed(
        &db.pool,
        T + 1,
        &[replace(a, vals()), replace(gone, vals())],
        feed,
    )
    .await;
    assert!(matches!(result, Err(ProfileError::Missing)), "{result:?}");
    let got = get_ids(&db.pool, &[a]).await;
    assert_eq!(got[0].modified_at, Some(EpochMillis::new(T)));
    assert_eq!(got[0].values, with_stores(vec![spec_store()]));
    assert_eq!(count(&db.pool).await, 1);
    assert_eq!(last(&db.pool).await, T);
    assert!(rx.try_recv().is_err(), "no event on rollback");
    db.close().await;
}

#[tokio::test]
async fn write_replace_records_one_update_event() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    write_at(&db.pool, T, &[insert(a, vals())])
        .await
        .expect("insert");
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    write_on_feed(&db.pool, T + 5, &[replace(a, vals())], feed)
        .await
        .expect("replace");
    let batch = rx.try_recv().expect("batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("event");
    assert_eq!(event.collection, Collection::Profile);
    assert_eq!(event.op, Op::Update);
    assert_eq!(event.id, a);
    assert_eq!(event.srv_modified, Some(EpochMillis::new(T + 5)));
    db.close().await;
}

async fn assert_replace_refused(pool: &SqlitePool, id: CoreId, values: ProfileValues) {
    let before = last(pool).await;
    let result = write_at(pool, T + DAY_MS, &[replace(id, values)]).await;
    assert!(
        matches!(
            result,
            Err(ProfileError::TooManyStores
                | ProfileError::DuplicateStoreName
                | ProfileError::StoreUnitMismatch)
        ),
        "{result:?}"
    );
    assert_eq!(last(pool).await, before, "clock not ticked");
    let got = get_ids(pool, &[id]).await;
    assert_eq!(got[0].values, with_stores(vec![spec_store()]));
}

#[tokio::test]
async fn write_replace_checks_children_before_the_tick() {
    let db = test_db::open().await;
    let a = id_source().next_id();
    write_at(&db.pool, T, &[insert(a, with_stores(vec![spec_store()]))])
        .await
        .expect("insert");

    let too_many: Vec<ProfileStore> = (0..=MAX_STORES_PER_PROFILE)
        .map(|i| empty_store(&format!("S{i}"), GlucoseUnit::MmolL))
        .collect();
    assert_replace_refused(&db.pool, a, with_stores(too_many)).await;

    let twice = vec![
        empty_store("Same", GlucoseUnit::MmolL),
        empty_store("Same", GlucoseUnit::MmolL),
    ];
    assert_replace_refused(&db.pool, a, with_stores(twice)).await;

    let mut mismatch = empty_store("Synthetic", GlucoseUnit::MmolL);
    mismatch.schedules.target_low = vec![GlucosePoint {
        seconds: seconds(0),
        value: glucose(90.0, GlucoseUnit::MgDl),
    }];
    assert_replace_refused(&db.pool, a, with_stores(vec![mismatch])).await;
    db.close().await;
}

#[tokio::test]
async fn write_insert_and_replace_share_one_tick() {
    let db = test_db::open().await;
    let ids = id_source();
    let (a, b) = (ids.next_id(), ids.next_id());
    write_at(&db.pool, T, &[insert(a, vals())])
        .await
        .expect("insert");
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let stamps = write_on_feed(
        &db.pool,
        T + 100,
        &[insert(b, vals()), replace(a, vals())],
        feed,
    )
    .await
    .expect("mixed");
    assert_eq!(
        stamps,
        [EpochMillis::new(T + 100), EpochMillis::new(T + 101)]
    );
    let stored: Vec<(CoreId, Option<EpochMillis>, Option<EpochMillis>)> =
        get_ids(&db.pool, &[b, a])
            .await
            .iter()
            .map(|row| (row.id, row.modified_at, row.server_created_at))
            .collect();
    assert_eq!(
        stored,
        [
            (
                b,
                Some(EpochMillis::new(T + 100)),
                Some(EpochMillis::new(T + 100))
            ),
            (
                a,
                Some(EpochMillis::new(T + 101)),
                Some(EpochMillis::new(T))
            ),
        ]
    );
    let batch = rx.try_recv().expect("batch");
    let ops: Vec<(Op, CoreId)> = batch.iter().map(|event| (event.op, event.id)).collect();
    assert_eq!(ops, [(Op::Create, b), (Op::Update, a)]);
    db.close().await;
}

#[tokio::test]
async fn write_replace_deletes_stores_of_the_whole_batch() {
    let db = test_db::open().await;
    let ids = id_source();
    let (a, b, c) = (ids.next_id(), ids.next_id(), ids.next_id());
    let old = with_stores(vec![named_store("Old")]);
    write_at(
        &db.pool,
        T,
        &[
            insert(a, old.clone()),
            insert(b, old.clone()),
            insert(c, old.clone()),
        ],
    )
    .await
    .expect("insert");
    let new = with_stores(vec![named_store("New")]);
    write_at(
        &db.pool,
        T + 1,
        &[replace(a, new.clone()), replace(b, new.clone())],
    )
    .await
    .expect("replace two");
    let got = get_ids(&db.pool, &[a, b, c]).await;
    assert_eq!(got[0].values, new);
    assert_eq!(got[1].values, new);
    assert_eq!(got[2].values, old);
    assert_eq!(child_count(&db.pool, "profile_store").await, 3);
    assert_eq!(child_count(&db.pool, "profile_schedule").await, 15);
    db.close().await;
}

async fn assert_replace_plans(pool: &SqlitePool, rows: &[CoreId]) {
    let values = vals();
    for n in [replace_rows_per_chunk(), 1] {
        let chunk: Vec<_> = rows
            .iter()
            .take(n)
            .map(|id| (id, &values, Validity::Valid, T))
            .collect();
        let plan = query_plan_sql(pool, &plan_sql(&build_replace_query(&chunk))).await;
        assert!(
            plan.lines().any(|line| {
                line.starts_with("SEARCH profile USING INDEX sqlite_autoindex_profile_1 (id=?)")
            }),
            "{plan}"
        );
        assert!(
            plan.lines().all(|line| !line.starts_with("SCAN profile")),
            "{plan}"
        );
    }
}

async fn assert_delete_stores_plans(pool: &SqlitePool, rows: &[CoreId]) {
    for ids in [&rows[..1_024], &rows[..1]] {
        let plan = query_plan_bound(
            pool,
            &plan_sql(&build_delete_stores_query(ids)),
            Some(&ids_json(ids)),
        )
        .await;
        assert_child_load_plan(&plan, "profile_store");
    }
}

/// `repo::replace` production text, full and 1-row chunk, populated tables, with and without `ANALYZE`: the
/// UPDATE searches the profile primary key, no `SCAN profile`.
#[tokio::test]
async fn replace_plan_searches_profile_pk() {
    let db = test_db::open().await;
    let rows = seed_child_explain_rows(&db.pool, 2_048).await;
    assert!(rows.len() >= replace_rows_per_chunk());
    assert_replace_plans(&db.pool, &rows).await;
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_replace_plans(&db.pool, &rows).await;
    db.close().await;
}

/// `repo::delete_stores` production text for 1 024 ids and 1 id, populated tables, with and without `ANALYZE`:
/// `SEARCH profile_store USING PRIMARY KEY (profile_id=?)`, no `SCAN profile_store`.
#[tokio::test]
async fn delete_stores_plan_searches_the_store_pk() {
    let db = test_db::open().await;
    let rows = seed_child_explain_rows(&db.pool, 2_048).await;
    assert_delete_stores_plans(&db.pool, &rows).await;
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_delete_stores_plans(&db.pool, &rows).await;
    db.close().await;
}

// ---- delete ----

async fn delete_on_feed(pool: &SqlitePool, ids: &[CoreId], feed: ChangeFeed) -> u64 {
    let mut tx = WriteTx::begin_for_tests(pool, feed).await.expect("begin");
    let n = delete(&mut tx, ids).await.expect("delete");
    tx.commit().await.expect("commit");
    n
}

#[tokio::test]
async fn delete_cascades_children_and_ns_rows() {
    let db = test_db::open().await;
    let ids = id_source();
    let (a, b) = (ids.next_id(), ids.next_id());
    write_at(
        &db.pool,
        T,
        &[
            insert(a, with_stores(vec![spec_store()])),
            insert(b, with_stores(vec![spec_store()])),
        ],
    )
    .await
    .expect("write");
    for (id, ns_id) in [
        (a, "65a00000000000000000000a"),
        (b, "65a00000000000000000000b"),
    ] {
        sqlx::query("INSERT INTO ns_profile (profile_id, ns_id, id_kind) VALUES (?1, ?2, 0)")
            .bind(id.as_bytes().to_vec())
            .bind(ns_id)
            .execute(&db.pool)
            .await
            .expect("ns row");
    }
    assert_eq!(delete_on_feed(&db.pool, &[a], ChangeFeed::new()).await, 1);
    assert_eq!(count(&db.pool).await, 1);
    assert_eq!(get_ids(&db.pool, &[a, b]).await.len(), 1);
    assert_eq!(child_count(&db.pool, "profile_store").await, 1);
    assert_eq!(child_count(&db.pool, "profile_schedule").await, 5);
    assert_eq!(child_count(&db.pool, "ns_profile").await, 1);
    db.close().await;
}

#[tokio::test]
async fn delete_records_hard_delete_events_with_the_last_modified_at() {
    let db = test_db::open().await;
    let ids = id_source();
    let (a, b) = (ids.next_id(), ids.next_id());
    write_at(&db.pool, T, &[insert(a, vals())])
        .await
        .expect("a");
    write_at(&db.pool, T + 7, &[insert_deleted(b, vals())])
        .await
        .expect("b");
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    assert_eq!(delete_on_feed(&db.pool, &[a, b], feed).await, 2);
    let batch = rx.try_recv().expect("batch");
    let mut events: Vec<_> = batch
        .iter()
        .map(|e| (e.collection, e.op, e.id, e.srv_modified))
        .collect();
    events.sort_by_key(|(_, _, id, _)| *id);
    assert_eq!(
        events,
        [
            (
                Collection::Profile,
                Op::Delete,
                a,
                Some(EpochMillis::new(T))
            ),
            (
                Collection::Profile,
                Op::Delete,
                b,
                Some(EpochMillis::new(T + 7))
            ),
        ]
    );
    assert_eq!(count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn delete_unknown_ids_is_zero_without_events() {
    let db = test_db::open().await;
    let ids = id_source();
    let (a, unknown) = (ids.next_id(), ids.next_id());
    write_at(&db.pool, T, &[insert(a, vals())])
        .await
        .expect("a");
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    assert_eq!(delete_on_feed(&db.pool, &[unknown], feed.clone()).await, 0);
    assert_eq!(delete_on_feed(&db.pool, &[], feed).await, 0);
    assert!(rx.try_recv().is_err(), "no event");
    assert_eq!(count(&db.pool).await, 1);
    db.close().await;
}

async fn assert_delete_plans(pool: &SqlitePool, rows: &[CoreId]) {
    for ids in [&rows[..1_024], &rows[..1]] {
        let plan = query_plan_bound(
            pool,
            &plan_sql(&build_delete_query(ids)),
            Some(&ids_json(ids)),
        )
        .await;
        assert!(
            plan.lines().any(|line| {
                line.starts_with("SEARCH profile USING ")
                    && line.ends_with("INDEX sqlite_autoindex_profile_1 (id=?)")
            }),
            "{plan}"
        );
        assert!(
            plan.lines()
                .all(|line| !line.starts_with("SCAN profile")
                    && !line.starts_with("SCAN ns_profile")),
            "{plan}"
        );
    }
}

/// `repo::delete` production text for 1 024 ids and 1 id, populated tables, with and without `ANALYZE`: the
/// DELETE searches the profile primary key (covering), and the cascades search their keys: no `SCAN profile*` or
/// `SCAN ns_profile*`.
#[tokio::test]
async fn delete_plan_searches_profile_pk() {
    let db = test_db::open().await;
    let rows = seed_child_explain_rows(&db.pool, 2_048).await;
    assert_delete_plans(&db.pool, &rows).await;
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_delete_plans(&db.pool, &rows).await;
    db.close().await;
}
