use sqlx::SqlitePool;
use tempfile::TempDir;

use std::time::Instant;

use super::repo::{
    build_delete_query, build_get_many_query, build_replace_query, insert_rows_per_chunk,
    replace_rows_per_chunk,
};
use super::*;
use crate::change_feed::{ChangeFeed, Collection, Op};
use crate::clock::DriftWarner;
use crate::db::{self, WriteTx};
use crate::id::IdSource;
use crate::query::sql::explain_search;
use crate::query::test_support::{
    assert_field_map_names_unique, assert_select_columns_unique, assert_table_contract,
};
use crate::query::{
    CmpOp, DEFAULT_STATEMENT_BUDGET, Field, FieldMap, Filter, NoExt, Query, QueryError, SortKey,
    Table, Value, Visibility,
};
use crate::row::ids_json;
use crate::test_db;
use crate::time::EpochMillis;

const T: i64 = 1_768_464_000_000;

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

fn vals(at: i64) -> ActivityValues {
    ActivityValues {
        occurred_at: instant(at),
        kind: None,
        bpm: None,
        steps: None,
        accuracy: None,
        heartrate: None,
        author: None,
    }
}

fn hr_vals(at: i64, bpm: f64) -> ActivityValues {
    let mut values = vals(at);
    values.kind = Some(text1024("hr-bpm"));
    values.bpm = finite(bpm);
    values
}

fn insert(id: CoreId, values: ActivityValues) -> ActivityWrite {
    ActivityWrite::Insert {
        id,
        values,
        validity: Validity::Valid,
    }
}

fn replace(id: CoreId, values: ActivityValues) -> ActivityWrite {
    ActivityWrite::Replace {
        id,
        values,
        validity: Validity::Valid,
    }
}

async fn write_at(
    pool: &SqlitePool,
    now: i64,
    writes: &[ActivityWrite],
) -> Result<Vec<ActivityWritten>, ActivityError> {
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
    sqlx::query_scalar("SELECT count(*) FROM activity")
        .fetch_one(pool)
        .await
        .expect("count")
}

async fn get_ids(pool: &SqlitePool, ids: &[CoreId]) -> Vec<Activity> {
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

/// 1. Insert one: `get_many` values, `modified_at = server_created_at = T`, `deleted_at` NULL, clock last `T`.
#[tokio::test]
async fn insert_one_stores_values_and_stamps() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let values = hr_vals(T, 72.0);
    write_at(&db.pool, T, &[insert(id, values.clone())])
        .await
        .expect("insert");
    let got = get_ids(&db.pool, &[id]).await;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].id, id);
    assert_eq!(got[0].values, values);
    assert_eq!(got[0].modified_at, Some(EpochMillis::new(T)));
    assert_eq!(got[0].server_created_at, Some(EpochMillis::new(T)));
    assert_eq!(got[0].deleted_at, None);
    assert_eq!(last(&db.pool).await, T);
    db.close().await;
}

/// 2. Replace the same id with `bpm = 80`: one row, new values, `server_created_at` kept, `modified_at` new stamp;
/// a field absent on the replace is stored NULL.
#[tokio::test]
async fn replace_same_id_keeps_server_created_at() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut original = hr_vals(T, 72.0);
    original.author = Some(text1024("synthetic-tester"));
    write_at(&db.pool, T, &[insert(id, original)])
        .await
        .expect("insert");
    let replacement = hr_vals(T, 80.0);
    write_at(&db.pool, T + 10, &[replace(id, replacement.clone())])
        .await
        .expect("replace");
    assert_eq!(count(&db.pool).await, 1);
    let row = get_ids(&db.pool, &[id]).await;
    assert_eq!(row[0].values, replacement);
    assert_eq!(row[0].values.bpm, finite(80.0));
    assert_eq!(row[0].values.author, None);
    assert_eq!(row[0].server_created_at, Some(EpochMillis::new(T)));
    assert_eq!(row[0].modified_at, Some(EpochMillis::new(T + 10)));
    let author_type: String =
        sqlx::query_scalar("SELECT typeof(author) FROM activity WHERE id = ?1")
            .bind(id.as_bytes().to_vec())
            .fetch_one(&db.pool)
            .await
            .expect("typeof author");
    assert_eq!(author_type, "null");
    db.close().await;
}

/// 3. Replace with `Valid` clears `deleted_at`. Replace with `Deleted` keeps the old `deleted_at` (`coalesce`).
#[tokio::test]
async fn replace_validity_clears_or_keeps_deleted_at() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(
        &db.pool,
        T,
        &[ActivityWrite::Insert {
            id,
            values: vals(T),
            validity: Validity::Deleted,
        }],
    )
    .await
    .expect("insert deleted");
    write_at(&db.pool, T + 10, &[replace(id, vals(T))])
        .await
        .expect("replace valid");
    assert_eq!(get_ids(&db.pool, &[id]).await[0].deleted_at, None);

    write_at(
        &db.pool,
        T + 20,
        &[ActivityWrite::Replace {
            id,
            values: vals(T),
            validity: Validity::Deleted,
        }],
    )
    .await
    .expect("replace deleted");
    assert_eq!(
        get_ids(&db.pool, &[id]).await[0].deleted_at,
        Some(EpochMillis::new(T + 20))
    );
    write_at(
        &db.pool,
        T + 30,
        &[ActivityWrite::Replace {
            id,
            values: vals(T),
            validity: Validity::Deleted,
        }],
    )
    .await
    .expect("replace deleted again");
    assert_eq!(
        get_ids(&db.pool, &[id]).await[0].deleted_at,
        Some(EpochMillis::new(T + 20))
    );
    db.close().await;
}

/// Replace as Deleted at frozen `T`: the stamp is `T+1`, so stored `deleted_at` cannot come from `now`.
#[tokio::test]
async fn replace_as_deleted_stores_deleted_at_from_stamp() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, vals(T))])
        .await
        .expect("insert");
    write_at(
        &db.pool,
        T,
        &[ActivityWrite::Replace {
            id,
            values: vals(T),
            validity: Validity::Deleted,
        }],
    )
    .await
    .expect("replace deleted");
    let stored = get_ids(&db.pool, &[id]).await;
    assert_eq!(stored[0].deleted_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(stored[0].modified_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(stored[0].server_created_at, Some(EpochMillis::new(T)));
    db.close().await;
}

/// 4. Insert `Deleted`: `deleted_at = stamp`; `get_many` still returns the row.
#[tokio::test]
async fn insert_deleted_sets_deleted_at() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(
        &db.pool,
        T,
        &[ActivityWrite::Insert {
            id,
            values: vals(T),
            validity: Validity::Deleted,
        }],
    )
    .await
    .expect("insert deleted");
    let got = get_ids(&db.pool, &[id]).await;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].deleted_at, Some(EpochMillis::new(T)));
    db.close().await;
}

/// 5. Three inserts: stamps `T`, `T+1`, `T+2` in slice order. A mixed insert+replace slice maps `ActivityWritten`
/// in slice order.
#[tokio::test]
async fn batch_stamps_and_mixed_written_follow_slice_order() {
    let db = test_db::open().await;
    let ids = ids();
    let rows: Vec<CoreId> = (0..3).map(|_| ids.next_id()).collect();
    let writes: Vec<ActivityWrite> = rows.iter().map(|id| insert(*id, vals(T))).collect();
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
        assert_eq!(got[0].modified_at, Some(EpochMillis::new(T + i as i64)));
        // Create stamps: stored `server_created_at` equals the row stamp (v3-common-053).
        assert_eq!(
            got[0].server_created_at,
            Some(EpochMillis::new(T + i as i64))
        );
        assert_eq!(got[0].deleted_at, None);
    }

    let fresh = ids.next_id();
    let mixed = write_at(
        &db.pool,
        T + 10,
        &[insert(fresh, vals(T)), replace(rows[0], hr_vals(T, 80.0))],
    )
    .await
    .expect("mixed write");
    assert_eq!(
        mixed,
        vec![
            ActivityWritten {
                stamp: EpochMillis::new(T + 10),
                server_created_at: Some(EpochMillis::new(T + 10)),
            },
            ActivityWritten {
                stamp: EpochMillis::new(T + 11),
                server_created_at: Some(EpochMillis::new(T)),
            },
        ]
    );
    db.close().await;
}

/// 6. `write([])` → `[]`, no SQL, clock unchanged. `10_001` writes → `TooMany` before the tick, clock unchanged.
#[tokio::test]
async fn empty_write_and_cap_skip_the_clock() {
    let db = test_db::open().await;
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    assert_eq!(
        write(&mut tx, EpochMillis::new(T), &DriftWarner::new(), &[])
            .await
            .expect("empty"),
        Vec::<ActivityWritten>::new()
    );
    tx.commit().await.expect("commit");
    assert_eq!(last(&db.pool).await, 0);

    let ids = ids();
    let over: Vec<ActivityWrite> = (0..=MAX_WRITE_ACTIVITY)
        .map(|_| insert(ids.next_id(), vals(T)))
        .collect();
    let result = write_at(&db.pool, T, &over).await;
    assert!(matches!(result, Err(ActivityError::TooMany)), "{result:?}");
    assert_eq!(last(&db.pool).await, 0);
    assert_eq!(count(&db.pool).await, 0);
    db.close().await;
}

/// 7. Replace of an unknown id → `Missing` (release-mode row count); other rows unchanged.
#[tokio::test]
async fn replace_unknown_id_is_missing() {
    let db = test_db::open().await;
    let ids = ids();
    let kept = ids.next_id();
    write_at(&db.pool, T, &[insert(kept, hr_vals(T, 72.0))])
        .await
        .expect("insert");
    let unknown = ids.next_id();
    let result = write_at(&db.pool, T + 10, &[replace(unknown, vals(T))]).await;
    assert!(matches!(result, Err(ActivityError::Missing)), "{result:?}");
    let stored = get_ids(&db.pool, &[kept]).await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].values, hr_vals(T, 72.0));
    assert_eq!(stored[0].modified_at, Some(EpochMillis::new(T)));
    assert_eq!(count(&db.pool).await, 1);
    db.close().await;
}

/// 8. Insert the same id twice in separate calls → `Db` (PK). After rollback: no row, no clock advance.
#[tokio::test]
async fn duplicate_insert_is_db_error_and_rolls_back() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[insert(id, vals(T))],
    )
    .await
    .expect("first insert");
    let second = write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[insert(id, vals(T + 1))],
    )
    .await;
    assert!(matches!(second, Err(ActivityError::Db(_))), "{second:?}");
    tx.rollback().await.expect("rollback");
    assert_eq!(count(&db.pool).await, 0);
    assert_eq!(last(&db.pool).await, 0);
    db.close().await;
}

/// 9. `insert_rows_per_chunk() == 744`, `replace_rows_per_chunk() == 819`; 745 inserts and 820 replaces round-trip.
#[tokio::test]
async fn write_chunks_are_744_and_819() {
    assert_eq!(insert_rows_per_chunk(), 744);
    assert_eq!(replace_rows_per_chunk(), 819);

    let db = test_db::open().await;
    let ids = ids();
    let insert_n = insert_rows_per_chunk() + 1;
    let rows: Vec<CoreId> = (0..insert_n).map(|_| ids.next_id()).collect();
    let inserts: Vec<ActivityWrite> = rows
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let mut values = vals(T + i as i64);
            values.bpm = finite(i as f64);
            insert(*id, values)
        })
        .collect();
    write_at(&db.pool, T, &inserts).await.expect("745 inserts");
    let stored = get_ids(&db.pool, &rows).await;
    assert_eq!(stored.len(), insert_n);
    assert_eq!(stored[0].values.bpm, finite(0.0));
    assert_eq!(
        stored[insert_n - 1].values.bpm,
        finite((insert_n - 1) as f64)
    );

    let replace_n = replace_rows_per_chunk() + 1;
    let extra: Vec<CoreId> = (insert_n..replace_n).map(|_| ids.next_id()).collect();
    write_at(
        &db.pool,
        T,
        &extra
            .iter()
            .map(|id| insert(*id, vals(T)))
            .collect::<Vec<_>>(),
    )
    .await
    .expect("seed remaining replace rows");
    let mut replace_ids = rows;
    replace_ids.extend(extra);
    let replaces: Vec<ActivityWrite> = replace_ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let mut values = vals(T + 10_000 + i as i64);
            values.steps = finite(i as f64);
            replace(*id, values)
        })
        .collect();
    write_at(&db.pool, T, &replaces)
        .await
        .expect("820 replaces");
    let replaced = get_ids(&db.pool, &replace_ids).await;
    assert_eq!(replaced.len(), replace_n);
    assert_eq!(replaced[0].values.steps, finite(0.0));
    assert_eq!(
        replaced[replace_n - 1].values.steps,
        finite((replace_n - 1) as f64)
    );
    db.close().await;
}

/// 10. `get_many`: duplicate ids removed, first-seen order, unknown ids skipped, soft-deleted rows included.
#[tokio::test]
async fn get_many_dedups_first_seen_and_includes_deleted() {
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
            ActivityWrite::Insert {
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

/// 11. Every modelled column at max-length text (`kind` and `author` at 1 024) and both KD-8 range ends of
/// `occurred_at` survives insert + `get_many`. REAL extremes included.
#[tokio::test]
async fn every_column_round_trips_at_limits() {
    let db = test_db::open().await;
    let ids = ids();
    let min_id = ids.next_id();
    let max_id = ids.next_id();
    let kind = "k".repeat(1024);
    let author = "a".repeat(1024);
    let min_values = ActivityValues {
        occurred_at: instant(DocInstant::MIN),
        kind: Some(text1024(&kind)),
        bpm: finite(f64::MAX),
        steps: finite(-f64::MAX),
        accuracy: finite(f64::MAX),
        heartrate: finite(-f64::MAX),
        author: Some(text1024(&author)),
    };
    let max_values = ActivityValues {
        occurred_at: instant(DocInstant::MAX),
        kind: Some(text1024(&kind)),
        bpm: finite(-f64::MAX),
        steps: finite(f64::MAX),
        accuracy: finite(-f64::MAX),
        heartrate: finite(f64::MAX),
        author: Some(text1024(&author)),
    };
    write_at(
        &db.pool,
        T,
        &[
            insert(min_id, min_values.clone()),
            insert(max_id, max_values.clone()),
        ],
    )
    .await
    .expect("insert limits");
    let got = get_ids(&db.pool, &[min_id, max_id]).await;
    assert_eq!(got[0].values, min_values);
    assert_eq!(got[1].values, max_values);
    db.close().await;
}

/// 12. `pragma_table_list.strict = 1`. CHECKs reject bad `occurred_at`, overlong `kind`/`author`, non-finite REAL.
/// Rust types (`DocInstant`, `BoundedText<1024>`, `FiniteF64`) reject the same values before write.
#[tokio::test]
async fn strict_checks_and_rust_types_reject_bad_values() {
    assert!(DocInstant::new(DocInstant::MIN - 1).is_err());
    assert!(DocInstant::new(DocInstant::MAX + 1).is_err());
    assert!(BoundedText::<1024>::new("k".repeat(1025)).is_err());
    assert!(BoundedText::<1024>::new("a".repeat(1025)).is_err());
    assert!(FiniteF64::try_from(f64::NAN).is_err());
    assert!(FiniteF64::try_from(f64::INFINITY).is_err());
    assert!(FiniteF64::try_from(f64::NEG_INFINITY).is_err());

    let db = test_db::open().await;
    let strict: i64 =
        sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = 'activity'")
            .fetch_one(&db.pool)
            .await
            .expect("activity exists");
    assert_eq!(strict, 1);

    for sql in [
        "INSERT INTO activity (id, occurred_at) VALUES (randomblob(16), 253402207201000)",
        "INSERT INTO activity (id, occurred_at) VALUES (randomblob(16), -377705023201001)",
        "INSERT INTO activity (id, occurred_at, kind) VALUES (randomblob(16), 0, printf('%.1025c', 'a'))",
        "INSERT INTO activity (id, occurred_at, author) VALUES (randomblob(16), 0, printf('%.1025c', 'a'))",
        "INSERT INTO activity (id, occurred_at, bpm) VALUES (randomblob(16), 0, 9e999)",
        "INSERT INTO activity (id, occurred_at, steps) VALUES (randomblob(16), 0, 9e999)",
        "INSERT INTO activity (id, occurred_at, accuracy) VALUES (randomblob(16), 0, 9e999)",
        "INSERT INTO activity (id, occurred_at, heartrate) VALUES (randomblob(16), 0, 9e999)",
    ] {
        let err = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&db.pool)
            .await
            .expect_err(sql);
        assert!(
            err.to_string().contains("CHECK constraint failed")
                || err.to_string().contains("NOT NULL constraint failed"),
            "{sql}: {err}"
        );
    }
    db.close().await;
}

/// 7. After full migrate: `sqlite_autoindex_activity_1` and `activity_occurred_at_id`.
#[tokio::test]
async fn migration_creates_pk_and_occurred_at_index() {
    let db = test_db::open().await;
    let indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('activity') ORDER BY name")
            .fetch_all(&db.pool)
            .await
            .expect("index list");
    assert_eq!(
        indexes,
        ["activity_occurred_at_id", "sqlite_autoindex_activity_1"]
    );
    db.close().await;
}

async fn seed_rows(pool: &SqlitePool, n: usize) -> Vec<CoreId> {
    let ids = ids();
    let rows: Vec<CoreId> = (0..n).map(|_| ids.next_id()).collect();
    let writes: Vec<ActivityWrite> = rows
        .iter()
        .enumerate()
        .map(|(i, id)| insert(*id, vals(T + i as i64)))
        .collect();
    write_at(pool, T, &writes).await.expect("seed");
    rows
}

async fn assert_plans(pool: &SqlitePool, rows: &[CoreId], chunk: usize) {
    let values = vals(T);
    let replace_n = chunk.min(replace_rows_per_chunk()).min(rows.len());
    let replace_chunk: Vec<_> = rows
        .iter()
        .take(replace_n)
        .map(|id| (id, &values, Validity::Valid, T))
        .collect();
    let replace_plan = query_plan_sql(pool, &plan_sql(&build_replace_query(&replace_chunk))).await;
    assert!(
        replace_plan.contains("sqlite_autoindex_activity_1 (id=?)"),
        "{replace_plan}"
    );
    assert_pk_search(&replace_plan, "activity", "id");

    let get_n = chunk.min(1_000).min(rows.len());
    let get_ids = &rows[..get_n];
    let get_plan = query_plan_bound(
        pool,
        &plan_sql(&build_get_many_query(get_ids)),
        Some(&ids_json(get_ids)),
    )
    .await;
    assert!(
        get_plan.contains("sqlite_autoindex_activity_1 (id=?)"),
        "{get_plan}"
    );
    assert_pk_search(&get_plan, "t", "id");
}

/// 14. EXPLAIN replace UPDATE (full chunk and 1-row chunk, with and without `ANALYZE`, ≥ 2 000 rows) and
/// `get_many`: PK autoindex, no `SCAN activity`, production builders.
#[tokio::test]
async fn explain_replace_and_get_many_use_pk() {
    let db = test_db::open().await;
    let rows = seed_rows(&db.pool, 2_000).await;
    assert!(rows.len() >= 2_000);
    assert_plans(&db.pool, &rows, replace_rows_per_chunk()).await;
    assert_plans(&db.pool, &rows, 1).await;
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_plans(&db.pool, &rows, replace_rows_per_chunk()).await;
    assert_plans(&db.pool, &rows, 1).await;
    db.close().await;
}

/// Insert two rows; `delete` of one known id and one unknown returns 1; empty slice returns 0; remaining row
/// still readable; clock unchanged. Backs v1-activity-050 / 051 storage.
#[tokio::test]
async fn delete_removes_and_counts() {
    let db = test_db::open().await;
    let ids = ids();
    let a = ids.next_id();
    let b = ids.next_id();
    let stored_invalid = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[
            insert(a, hr_vals(T, 70.0)),
            insert(b, hr_vals(T, 70.0)),
            ActivityWrite::Insert {
                id: stored_invalid,
                values: hr_vals(T, 70.0),
                validity: Validity::Deleted,
            },
        ],
    )
    .await
    .expect("insert");
    let clock = last(&db.pool).await;
    let unknown = ids.next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    assert_eq!(delete(&mut tx, &[a, unknown]).await.expect("delete"), 1);
    // A row stored with `isValid: false` is deleted too (Nightscout `deleteMany` by `_id`).
    assert_eq!(
        delete(&mut tx, &[stored_invalid])
            .await
            .expect("delete invalid"),
        1
    );
    assert_eq!(delete(&mut tx, &[]).await.expect("empty"), 0);
    tx.commit().await.expect("commit");
    assert_eq!(count(&db.pool).await, 1);
    assert_eq!(get_ids(&db.pool, &[b]).await.len(), 1);
    assert_eq!(last(&db.pool).await, clock);
    db.close().await;
}

async fn assert_delete_plans(pool: &SqlitePool, rows: &[CoreId]) {
    let full_plan = query_plan_bound(
        pool,
        &plan_sql(&build_delete_query(rows)),
        Some(&ids_json(rows)),
    )
    .await;
    assert!(
        full_plan.contains("sqlite_autoindex_activity_1 (id=?)"),
        "{full_plan}"
    );
    assert_pk_search(&full_plan, "activity", "id");

    let short = &rows[..1];
    let short_plan = query_plan_bound(
        pool,
        &plan_sql(&build_delete_query(short)),
        Some(&ids_json(short)),
    )
    .await;
    assert!(
        short_plan.contains("sqlite_autoindex_activity_1 (id=?)"),
        "{short_plan}"
    );
    assert_pk_search(&short_plan, "activity", "id");
}

/// Plan of `build_delete_query` on a populated table (≥ 2 000 rows), with and without `ANALYZE`, on a full id
/// list and a short list: PK autoindex; no `SCAN activity`. Assert prefixes.
#[tokio::test]
async fn delete_explain_uses_primary_key() {
    let db = test_db::open().await;
    let rows = seed_rows(&db.pool, 2_000).await;
    assert!(rows.len() >= 2_000);
    assert_delete_plans(&db.pool, &rows).await;
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_delete_plans(&db.pool, &rows).await;
    db.close().await;
}

async fn apply_sql(pool: &SqlitePool, sql: &str) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(pool)
        .await
        .expect("migration sql");
}

/// 15. Apply migrations through app settings, insert one treatment and one entry, apply `0011_activity.sql`: both
/// old rows still present, `activity` empty and writable.
#[tokio::test]
async fn activity_migration_keeps_existing_rows() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("test.sqlite");
    let pool = db::sqlite_pool_options()
        .connect_with(db::sqlite_connect_options(&path))
        .await
        .expect("open");
    for sql in [
        include_str!("../../../../migrations/0001_init.sql"),
        include_str!("../../../../migrations/0002_change_clock.sql"),
        include_str!("../../../../migrations/0003_ns_legacy_flags.sql"),
        include_str!("../../../../migrations/0004_entries.sql"),
        include_str!("../../../../migrations/0005_ns_entries.sql"),
        include_str!("../../../../migrations/0006_treatments.sql"),
        include_str!("../../../../migrations/0007_devicestatus.sql"),
        include_str!("../../../../migrations/0008_ns_treatments.sql"),
        include_str!("../../../../migrations/0009_profile.sql"),
        include_str!("../../../../migrations/0010_app_settings.sql"),
    ] {
        apply_sql(&pool, sql).await;
    }

    let ids = ids();
    let entry_id = ids.next_id();
    let treatment_id = ids.next_id();
    sqlx::query("INSERT INTO entries (id, measured_at) VALUES (?1, ?2)")
        .bind(entry_id.as_bytes().as_slice())
        .bind(T)
        .execute(&pool)
        .await
        .expect("insert entry");
    sqlx::query("INSERT INTO treatments (id, occurred_at) VALUES (?1, ?2)")
        .bind(treatment_id.as_bytes().as_slice())
        .bind(T)
        .execute(&pool)
        .await
        .expect("insert treatment");

    apply_sql(
        &pool,
        include_str!("../../../../migrations/0011_activity.sql"),
    )
    .await;
    apply_sql(
        &pool,
        include_str!("../../../../migrations/0030_audit_log.sql"),
    )
    .await;

    let entries_left: i64 = sqlx::query_scalar("SELECT count(*) FROM entries")
        .fetch_one(&pool)
        .await
        .expect("entries");
    let treatments_left: i64 = sqlx::query_scalar("SELECT count(*) FROM treatments")
        .fetch_one(&pool)
        .await
        .expect("treatments");
    assert_eq!(entries_left, 1);
    assert_eq!(treatments_left, 1);
    let entry_found: i64 = sqlx::query_scalar("SELECT count(*) FROM entries WHERE id = ?1")
        .bind(entry_id.as_bytes().to_vec())
        .fetch_one(&pool)
        .await
        .expect("entry id");
    let treatment_found: i64 = sqlx::query_scalar("SELECT count(*) FROM treatments WHERE id = ?1")
        .bind(treatment_id.as_bytes().to_vec())
        .fetch_one(&pool)
        .await
        .expect("treatment id");
    assert_eq!(entry_found, 1);
    assert_eq!(treatment_found, 1);
    assert_eq!(count(&pool).await, 0);

    let activity_id = ids.next_id();
    write_at(&pool, T, &[insert(activity_id, hr_vals(T, 72.0))])
        .await
        .expect("activity writable");
    assert_eq!(count(&pool).await, 1);
    pool.close().await;
}

/// 16. `TooMany` / `Missing` / `ClockExhausted` / `Db` `Display` strings contain none of `72`, `hr-bpm`, a hex id,
///     or `HOSTILE`.
#[test]
fn error_display_hides_values() {
    let hex_id = "019bc0ab240070008000000000000001";
    let db = ActivityError::Db(sqlx::Error::Protocol(format!("HOSTILE 72 hr-bpm {hex_id}")));
    for text in [
        ActivityError::TooMany.to_string(),
        ActivityError::Missing.to_string(),
        ActivityError::ClockExhausted.to_string(),
        db.to_string(),
    ] {
        assert!(
            !text.contains("72")
                && !text.contains("hr-bpm")
                && !text.contains(hex_id)
                && !text.contains("HOSTILE"),
            "{text}"
        );
    }
}

/// 17. Release-mode timing: 10 000 inserts and 10 000 replaces, one `BEGIN IMMEDIATE` each.
/// Not a CI assertion. Run:
/// `cargo test --locked -p t1scout-core --release --lib activity::tests::write_10000_inserts_and_replaces_timing -- --ignored --exact --nocapture`
#[tokio::test]
#[ignore]
async fn write_10000_inserts_and_replaces_timing() {
    let db = test_db::open().await;
    let ids = ids();
    let rows: Vec<CoreId> = (0..MAX_WRITE_ACTIVITY).map(|_| ids.next_id()).collect();
    let inserts: Vec<ActivityWrite> = rows.iter().map(|id| insert(*id, vals(T))).collect();

    let insert_started = Instant::now();
    write_at(&db.pool, T, &inserts)
        .await
        .expect("10 000 inserts");
    let insert_ms = insert_started.elapsed().as_secs_f64() * 1_000.0;

    let replaces: Vec<ActivityWrite> = rows
        .iter()
        .map(|id| replace(*id, hr_vals(T, 72.0)))
        .collect();
    let replace_started = Instant::now();
    write_at(&db.pool, T, &replaces)
        .await
        .expect("10 000 replaces");
    let replace_ms = replace_started.elapsed().as_secs_f64() * 1_000.0;

    eprintln!("10 000 inserts: {insert_ms:.1} ms; 10 000 replaces: {replace_ms:.1} ms");
    assert_eq!(count(&db.pool).await, MAX_WRITE_ACTIVITY as i64);
    db.close().await;
}

#[tokio::test]
async fn activity_write_shares_the_callers_warner() {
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

type ActivityField = Field<ActivityColumn, crate::query::NoColumn>;

const ACTIVITY_FIELD_NAMES: &[(&str, ActivityColumn)] = &[
    ("occurred_at", ActivityColumn::OccurredAt),
    ("kind", ActivityColumn::Kind),
    ("bpm", ActivityColumn::Bpm),
    ("steps", ActivityColumn::Steps),
    ("accuracy", ActivityColumn::Accuracy),
    ("heartrate", ActivityColumn::Heartrate),
    ("author", ActivityColumn::Author),
    ("deleted_at", ActivityColumn::DeletedAt),
    ("is_live", ActivityColumn::IsLive),
];

const ACTIVITY_FIELDS: FieldMap<ActivityColumn> = FieldMap::new(ACTIVITY_FIELD_NAMES);

const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;
const PLAN_ROWS: usize = 20_000;

fn default_sort() -> Vec<SortKey<ActivityField>> {
    vec![SortKey {
        col: Field::Core(DEFAULT_SORT.col),
        dir: DEFAULT_SORT.dir,
    }]
}

fn occurred_at_range(from: i64, to: i64) -> Filter<ActivityField> {
    Filter::And(vec![
        Filter::Cmp {
            col: Field::Core(ActivityColumn::OccurredAt),
            op: CmpOp::Gte,
            value: Value::Instant(EpochMillis::new(from)),
        },
        Filter::Cmp {
            col: Field::Core(ActivityColumn::OccurredAt),
            op: CmpOp::Lte,
            value: Value::Instant(EpochMillis::new(to)),
        },
    ])
}

fn search_query(filter: Filter<ActivityField>, visibility: Visibility) -> Query<ActivityField> {
    Query {
        filter,
        visibility,
        sort: default_sort(),
        limit: 10,
        skip: 0,
    }
}

async fn search_rows(pool: &SqlitePool, q: &Query<ActivityField>) -> Vec<Activity> {
    let mut conn = pool.acquire().await.expect("acquire");
    crate::query::search::<NoExt<ActivityTable>>(&mut conn, q, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("search")
        .into_iter()
        .map(|(row, _)| row)
        .collect()
}

async fn count_rows(
    pool: &SqlitePool,
    filter: &Filter<ActivityField>,
    visibility: Visibility,
) -> u64 {
    let mut conn = pool.acquire().await.expect("acquire");
    crate::query::count::<NoExt<ActivityTable>>(
        &mut conn,
        filter,
        visibility,
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect("count")
}

async fn plan_search(pool: &SqlitePool, q: &Query<ActivityField>) -> String {
    let mut conn = pool.acquire().await.expect("acquire");
    explain_search::<NoExt<ActivityTable>>(&mut conn, q).await
}

fn assert_occurred_at_search(plan: &str) {
    assert!(
        plan.contains("SEARCH a USING INDEX activity_occurred_at_id (occurred_at>"),
        "{plan}"
    );
    assert!(
        plan.lines().all(|line| {
            let trimmed = line.trim();
            !trimmed.starts_with("SCAN a") || trimmed.contains("USING INDEX")
        }),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE"), "{plan}");
}

async fn seed_plan_table(pool: &SqlitePool) {
    sqlx::query(
        "INSERT INTO activity (id, modified_at, server_created_at, deleted_at, occurred_at, kind, bpm)
         SELECT unhex(printf('%032x', x + 1)), ?1, ?1,
                CASE WHEN x % 50 = 0 THEN ?1 ELSE NULL END,
                ?1 + x * ?2,
                CASE WHEN x % 10 = 0 THEN 'steps-total' ELSE 'hr-bpm' END,
                72.0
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
    .bind(MINUTE_MS)
    .bind(i64::try_from(PLAN_ROWS).expect("plan rows"))
    .execute(pool)
    .await
    .expect("seed plan table");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM activity")
        .fetch_one(pool)
        .await
        .expect("plan row count");
    assert_eq!(n, i64::try_from(PLAN_ROWS).expect("plan rows"));
    const {
        assert!(PLAN_ROWS >= 10 * 1_440);
    }
}

fn reporter_range_query(visibility: Visibility) -> Query<ActivityField> {
    search_query(occurred_at_range(T, T + DAY_MS - 1), visibility)
}

/// 1. Range + default order with ties: rows `T`, `T+60s`, `T+120s` (two ids), `T+180s`. Bounds
/// `[T+60s, T+120s]` give later-id `T+120s`, earlier-id `T+120s`, `T+60s`. `T` and `T+180s` are absent.
#[tokio::test]
async fn search_range_default_order_breaks_ties_by_id() {
    let db = test_db::open().await;
    let ids = ids();
    let at_t = ids.next_id();
    let at_60 = ids.next_id();
    let at_120_early = ids.next_id();
    let at_120_late = ids.next_id();
    let at_180 = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[
            insert(at_t, vals(T)),
            insert(at_60, vals(T + MINUTE_MS)),
            insert(at_120_early, vals(T + 2 * MINUTE_MS)),
            insert(at_120_late, vals(T + 2 * MINUTE_MS)),
            insert(at_180, vals(T + 3 * MINUTE_MS)),
        ],
    )
    .await
    .expect("insert");
    let got = search_rows(
        &db.pool,
        &search_query(
            occurred_at_range(T + MINUTE_MS, T + 2 * MINUTE_MS),
            Visibility::All,
        ),
    )
    .await;
    assert_eq!(
        got.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![at_120_late, at_120_early, at_60]
    );
    db.close().await;
}

/// 2. `limit=1` gives the newest in range. `skip=1`, `limit=1` gives the next.
#[tokio::test]
async fn search_limit_and_skip() {
    let db = test_db::open().await;
    let ids = ids();
    let at_t = ids.next_id();
    let at_60 = ids.next_id();
    let at_120 = ids.next_id();
    let at_180 = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[
            insert(at_t, vals(T)),
            insert(at_60, vals(T + MINUTE_MS)),
            insert(at_120, vals(T + 2 * MINUTE_MS)),
            insert(at_180, vals(T + 3 * MINUTE_MS)),
        ],
    )
    .await
    .expect("insert");
    let range = occurred_at_range(T, T + 3 * MINUTE_MS);
    let mut newest = search_query(range.clone(), Visibility::All);
    newest.limit = 1;
    let got = search_rows(&db.pool, &newest).await;
    assert_eq!(
        got.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![at_180]
    );

    let mut next = search_query(range, Visibility::All);
    next.limit = 1;
    next.skip = 1;
    let got = search_rows(&db.pool, &next).await;
    assert_eq!(
        got.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![at_120]
    );
    db.close().await;
}

/// 3. Kind filter + range returns only the matching kind. Values round-trip.
#[tokio::test]
async fn search_kind_filter_round_trips_values() {
    let db = test_db::open().await;
    let ids = ids();
    let hr_a = ids.next_id();
    let steps = ids.next_id();
    let hr_b = ids.next_id();
    let mut steps_vals = vals(T + MINUTE_MS);
    steps_vals.kind = Some(text1024("steps-total"));
    steps_vals.bpm = finite(81.0);
    steps_vals.steps = finite(1200.0);
    steps_vals.accuracy = finite(0.9);
    steps_vals.heartrate = finite(80.0);
    steps_vals.author = Some(text1024("synthetic-tester"));
    write_at(
        &db.pool,
        T,
        &[
            insert(hr_a, hr_vals(T, 72.0)),
            insert(steps, steps_vals.clone()),
            insert(hr_b, hr_vals(T + 2 * MINUTE_MS, 74.0)),
        ],
    )
    .await
    .expect("insert");
    let filter = Filter::And(vec![
        occurred_at_range(T, T + 2 * MINUTE_MS),
        Filter::Cmp {
            col: Field::Core(ActivityColumn::Kind),
            op: CmpOp::Eq,
            value: Value::Text("steps-total".into()),
        },
    ]);
    let got = search_rows(&db.pool, &search_query(filter, Visibility::All)).await;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].id, steps);
    assert_eq!(got[0].values, steps_vals);
    db.close().await;
}

/// 4. `Live` omits the soft-deleted row, `All` returns both, `get_many` returns it. `query::count`
/// `Live` = 1, `All` = 2.
#[tokio::test]
async fn search_live_hides_deleted_all_and_count() {
    let db = test_db::open().await;
    let ids = ids();
    let live = ids.next_id();
    let deleted = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[
            insert(live, vals(T)),
            ActivityWrite::Insert {
                id: deleted,
                values: vals(T + MINUTE_MS),
                validity: Validity::Deleted,
            },
        ],
    )
    .await
    .expect("insert");
    let filter = occurred_at_range(T, T + MINUTE_MS);
    let live_rows = search_rows(&db.pool, &search_query(filter.clone(), Visibility::Live)).await;
    assert_eq!(
        live_rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![live]
    );
    let all_rows = search_rows(&db.pool, &search_query(filter.clone(), Visibility::All)).await;
    assert_eq!(
        all_rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![deleted, live]
    );
    let stored = get_ids(&db.pool, &[deleted]).await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].id, deleted);
    assert!(stored[0].deleted_at.is_some());
    assert_eq!(count_rows(&db.pool, &filter, Visibility::Live).await, 1);
    assert_eq!(count_rows(&db.pool, &filter, Visibility::All).await, 2);
    db.close().await;
}

/// 4b. `IsLive = true` counts the live rows and `= false` the soft-deleted ones (the plan table marks every
/// 50th row deleted: 400 of 20 000).
#[tokio::test]
async fn is_live_matches_deleted_at() {
    let db = test_db::open().await;
    seed_plan_table(&db.pool).await;
    let is_live = |live: bool| Filter::Cmp {
        col: Field::Core(ActivityColumn::IsLive),
        op: CmpOp::Eq,
        value: Value::Bool(live),
    };
    assert_eq!(
        count_rows(&db.pool, &is_live(true), Visibility::All).await,
        19_600
    );
    assert_eq!(
        count_rows(&db.pool, &is_live(false), Visibility::All).await,
        400
    );
    db.close().await;
}

/// 5. Table contract with the test-local native map; select names unique; every `ActivityColumn` is
/// in `columns()` and in the map.
#[tokio::test]
async fn activity_table_contract() {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    assert_table_contract::<ActivityTable>(&mut conn, &ACTIVITY_FIELDS).await;
    drop(conn);
    assert_select_columns_unique::<NoExt<ActivityTable>>("ext_");
    assert_field_map_names_unique(&ACTIVITY_FIELDS);
    for col in ActivityTable::columns() {
        assert!(
            ACTIVITY_FIELD_NAMES.iter().any(|(_, mapped)| mapped == col),
            "{col:?} missing from the native map"
        );
    }
    assert_eq!(ActivityTable::columns().len(), ACTIVITY_FIELD_NAMES.len());
    db.close().await;
}

/// 6. EXPLAIN via `explain_search` on ≥10× the range (20 000 rows, 1-day range), with and without
/// `ANALYZE`, for `Live` and `All`.
#[tokio::test]
async fn explain_reporter_range_uses_occurred_at_index() {
    let db = test_db::open().await;
    seed_plan_table(&db.pool).await;
    assert_occurred_at_search(
        &plan_search(&db.pool, &reporter_range_query(Visibility::Live)).await,
    );
    assert_occurred_at_search(&plan_search(&db.pool, &reporter_range_query(Visibility::All)).await);
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_occurred_at_search(
        &plan_search(&db.pool, &reporter_range_query(Visibility::Live)).await,
    );
    assert_occurred_at_search(&plan_search(&db.pool, &reporter_range_query(Visibility::All)).await);
    db.close().await;
}

/// 8. Range + kind EXPLAIN: same prefix as test 6 (`kind` applied on the range).
#[tokio::test]
async fn explain_kind_and_range_uses_occurred_at_index() {
    let db = test_db::open().await;
    seed_plan_table(&db.pool).await;
    let query = search_query(
        Filter::And(vec![
            occurred_at_range(T, T + DAY_MS - 1),
            Filter::Cmp {
                col: Field::Core(ActivityColumn::Kind),
                op: CmpOp::Eq,
                value: Value::Text("steps-total".into()),
            },
        ]),
        Visibility::Live,
    );
    assert_occurred_at_search(&plan_search(&db.pool, &query).await);
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_occurred_at_search(&plan_search(&db.pool, &query).await);
    db.close().await;
}

/// 9. `FromRow` equals `get_many` for one row with every modelled column set.
#[tokio::test]
async fn search_from_row_matches_get_many() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let values = ActivityValues {
        occurred_at: instant(T),
        kind: Some(text1024("hr-bpm")),
        bpm: finite(72.0),
        steps: finite(100.0),
        accuracy: finite(0.95),
        heartrate: finite(71.0),
        author: Some(text1024("synthetic-tester")),
    };
    write_at(&db.pool, T, &[insert(id, values)])
        .await
        .expect("insert");
    let stored = get_ids(&db.pool, &[id]).await;
    let found = search_rows(
        &db.pool,
        &search_query(occurred_at_range(T, T), Visibility::All),
    )
    .await;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0], stored[0]);
    db.close().await;
}

#[cfg(debug_assertions)]
#[tokio::test]
#[should_panic(expected = "must be unique")]
async fn duplicate_ids_panic_in_debug_write() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let _ = write_at(&db.pool, T, &[insert(id, vals(T)), insert(id, vals(T + 1))]).await;
}

#[tokio::test]
async fn activity_insert_emits_create() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    let written = write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[insert(id, hr_vals(T, 70.0))],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    let batch = rx.try_recv().expect("batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("event");
    assert_eq!(event.collection, Collection::Activity);
    assert_eq!(event.op, Op::Create);
    assert_eq!(event.id, id);
    assert_eq!(event.srv_modified, written.first().map(|row| row.stamp));
    db.close().await;
}

#[tokio::test]
async fn activity_replace_emits_update() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, hr_vals(T, 70.0))])
        .await
        .expect("insert");
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    let written = write(
        &mut tx,
        EpochMillis::new(T + 1),
        &DriftWarner::new(),
        &[replace(id, hr_vals(T, 80.0))],
    )
    .await
    .expect("replace");
    tx.commit().await.expect("commit");
    let batch = rx.try_recv().expect("batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("event");
    assert_eq!(event.collection, Collection::Activity);
    assert_eq!(event.op, Op::Update);
    assert_eq!(event.id, id);
    assert_eq!(event.srv_modified, written.first().map(|row| row.stamp));
    db.close().await;
}

#[tokio::test]
async fn activity_hard_delete_returning_carries_last_stored_stamp() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let source = ids();
    let a = source.next_id();
    let b = source.next_id();
    write_at(
        &db.pool,
        T,
        &[insert(a, hr_vals(T, 70.0)), insert(b, hr_vals(T, 71.0))],
    )
    .await
    .expect("insert");
    let stored_a = get_ids(&db.pool, &[a]).await;
    sqlx::query("UPDATE activity SET modified_at = NULL WHERE id = ?1")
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
    assert_eq!(a_event.collection, Collection::Activity);
    assert_eq!(a_event.srv_modified, stored_a[0].modified_at);
    assert_eq!(b_event.srv_modified, None);
    db.close().await;
}

#[tokio::test]
async fn stored_kind_over_char_cap_is_column_decode() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let kind = format!("\0{}", "a".repeat(1100));
    sqlx::query("INSERT INTO activity (id, occurred_at, kind) VALUES (?1, 0, ?2)")
        .bind(id.as_bytes().to_vec())
        .bind(&kind)
        .execute(&db.pool)
        .await
        .expect("insert over-long kind past CHECK via NUL");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let get_err = get_many(&mut conn, &[id])
        .await
        .expect_err("get_many rejects stored kind");
    match get_err {
        ActivityError::Db(sqlx::Error::ColumnDecode { index, .. }) => {
            assert_eq!(index, "\"kind\"");
        }
        other => panic!("expected ActivityError::Db(ColumnDecode), got {other:?}"),
    }

    let search_err = crate::query::search::<NoExt<ActivityTable>>(
        &mut conn,
        &search_query(Filter::And(vec![]), Visibility::All),
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect_err("search rejects stored kind");
    match search_err {
        QueryError::Db(sqlx::Error::ColumnDecode { index, .. }) => {
            assert_eq!(index, "\"kind\"");
        }
        other => panic!("expected QueryError::Db(ColumnDecode), got {other:?}"),
    }
    drop(conn);
    db.close().await;
}
