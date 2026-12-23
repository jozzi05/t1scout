use sqlx::SqlitePool;

use super::repo::{build_get_many_query, current_sql};
use super::*;
use crate::glucose::GlucoseUnit;
use crate::id::IdSource;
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
    }
}

fn insert(id: CoreId, values: ProfileValues) -> ProfileInsert {
    ProfileInsert {
        id,
        values,
        validity: Validity::Valid,
    }
}

fn insert_deleted(id: CoreId, values: ProfileValues) -> ProfileInsert {
    ProfileInsert {
        id,
        values,
        validity: Validity::Deleted,
    }
}

async fn write_at(
    pool: &SqlitePool,
    now: i64,
    writes: &[ProfileInsert],
) -> Result<Vec<EpochMillis>, ProfileError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.expect("begin");
    let result = write(&mut tx, EpochMillis::new(now), writes).await;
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

    let mut tx = db.pool.begin_with("BEGIN IMMEDIATE").await.expect("begin");
    let result = write(&mut tx, EpochMillis::new(T), &[insert(a, vals())]).await;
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
    let over: Vec<ProfileInsert> = (0..=MAX_WRITE_PROFILES)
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
    let writes: Vec<ProfileInsert> = rows.iter().map(|id| insert(*id, vals())).collect();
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
    let writes: Vec<ProfileInsert> = rows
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
