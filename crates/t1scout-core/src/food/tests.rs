use std::path::Path;
use std::time::Instant;

use sqlx::SqlitePool;
use tempfile::TempDir;

use super::repo::{
    FIND_OCCURRED_AT_SQL, build_delete_query, build_get_many_query, build_replace_query,
    build_soft_delete_query, insert_rows_per_chunk, replace_rows_per_chunk,
    soft_delete_rows_per_chunk,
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
    CmpOp, DEFAULT_STATEMENT_BUDGET, Dir, Field, FieldMap, Filter, NoExt, Query, QueryError,
    SortKey, Table, Value, Visibility, delete_where,
};
use crate::row::ids_json;
use crate::test_db::{self, apply_sql_file, migration_files};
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

fn vals(at: i64) -> FoodValues {
    FoodValues {
        occurred_at: instant(at),
        utc_offset: None,
        kind: None,
        name: None,
        category: None,
        subcategory: None,
        portion: None,
        unit: None,
        carbs: None,
        fat: None,
        protein: None,
        energy: None,
        gi: None,
        hidden: None,
        hide_after_use: None,
        position: None,
    }
}

fn insert(id: CoreId, values: FoodValues) -> FoodWrite {
    FoodWrite::Insert {
        id,
        values,
        validity: Validity::Valid,
    }
}

fn replace(id: CoreId, values: FoodValues) -> FoodWrite {
    FoodWrite::Replace {
        id,
        values,
        validity: Validity::Valid,
    }
}

async fn write_at(
    pool: &SqlitePool,
    now: i64,
    writes: &[FoodWrite],
) -> Result<Vec<FoodWritten>, FoodError> {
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
    sqlx::query_scalar("SELECT count(*) FROM food")
        .fetch_one(pool)
        .await
        .expect("count")
}

async fn get_ids(pool: &SqlitePool, ids: &[CoreId]) -> Vec<Food> {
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
    let mut values = vals(T);
    values.name = Some(text1024("synthetic-apple"));
    values.carbs = finite(15.0);
    values.kind = Some(text1024("food"));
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

/// 2. Replace the same id: one row, new values, `kind` omitted → NULL, `server_created_at` kept, `modified_at` new
/// stamp.
#[tokio::test]
async fn replace_same_id_keeps_server_created_at() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut original = vals(T);
    original.name = Some(text1024("synthetic-apple"));
    original.carbs = finite(15.0);
    original.kind = Some(text1024("food"));
    write_at(&db.pool, T, &[insert(id, original)])
        .await
        .expect("insert");
    let mut replacement = vals(T);
    replacement.name = Some(text1024("synthetic-rice"));
    replacement.carbs = finite(40.0);
    write_at(&db.pool, T + 10, &[replace(id, replacement.clone())])
        .await
        .expect("replace");
    assert_eq!(count(&db.pool).await, 1);
    let row = get_ids(&db.pool, &[id]).await;
    assert_eq!(row[0].values, replacement);
    assert_eq!(row[0].values.kind, None);
    assert_eq!(row[0].server_created_at, Some(EpochMillis::new(T)));
    assert_eq!(row[0].modified_at, Some(EpochMillis::new(T + 10)));
    let kind_type: String = sqlx::query_scalar("SELECT typeof(kind) FROM food WHERE id = ?1")
        .bind(id.as_bytes().to_vec())
        .fetch_one(&db.pool)
        .await
        .expect("typeof kind");
    assert_eq!(kind_type, "null");
    db.close().await;
}

/// 3. Three inserts: stamps `T`, `T+1`, `T+2` in slice order. A mixed insert+replace slice maps `FoodWritten`
/// in slice order.
#[tokio::test]
async fn batch_stamps_and_mixed_written_follow_slice_order() {
    let db = test_db::open().await;
    let ids = ids();
    let rows: Vec<CoreId> = (0..3).map(|_| ids.next_id()).collect();
    let writes: Vec<FoodWrite> = rows.iter().map(|id| insert(*id, vals(T))).collect();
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
        &[insert(fresh, vals(T)), replace(rows[0], vals(T))],
    )
    .await
    .expect("mixed write");
    assert_eq!(
        mixed,
        vec![
            FoodWritten {
                stamp: EpochMillis::new(T + 10),
                server_created_at: Some(EpochMillis::new(T + 10)),
            },
            FoodWritten {
                stamp: EpochMillis::new(T + 11),
                server_created_at: Some(EpochMillis::new(T)),
            },
        ]
    );
    db.close().await;
}

/// 4. `write([])` → `[]`, no SQL, clock unchanged. `10_001` writes → `TooMany` before the tick, clock unchanged.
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
        Vec::<FoodWritten>::new()
    );
    tx.commit().await.expect("commit");
    assert_eq!(last(&db.pool).await, 0);

    let ids = ids();
    let over: Vec<FoodWrite> = (0..=MAX_WRITE_FOOD)
        .map(|_| insert(ids.next_id(), vals(T)))
        .collect();
    let result = write_at(&db.pool, T, &over).await;
    assert!(matches!(result, Err(FoodError::TooMany)), "{result:?}");
    assert_eq!(last(&db.pool).await, 0);
    assert_eq!(count(&db.pool).await, 0);
    db.close().await;
}

/// 5. Mixed batch `[insert(new), replace(kept, changed), replace(unknown)]` → `Missing`. After caller rollback,
/// `new` is absent, `kept` still has its old values and `modified_at`, and the clock is back at its previous value.
#[tokio::test]
async fn replace_unknown_id_is_missing() {
    let db = test_db::open().await;
    let ids = ids();
    let kept = ids.next_id();
    let mut kept_values = vals(T);
    kept_values.name = Some(text1024("synthetic-apple"));
    kept_values.carbs = finite(15.0);
    write_at(&db.pool, T, &[insert(kept, kept_values.clone())])
        .await
        .expect("insert");
    let new = ids.next_id();
    let unknown = ids.next_id();
    let mut changed = kept_values.clone();
    changed.name = Some(text1024("synthetic-rice"));
    changed.carbs = finite(40.0);
    let result = write_at(
        &db.pool,
        T + 10,
        &[
            insert(new, vals(T)),
            replace(kept, changed),
            replace(unknown, vals(T)),
        ],
    )
    .await;
    assert!(matches!(result, Err(FoodError::Missing)), "{result:?}");
    assert!(get_ids(&db.pool, &[new]).await.is_empty());
    let stored = get_ids(&db.pool, &[kept]).await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].values, kept_values);
    assert_eq!(stored[0].modified_at, Some(EpochMillis::new(T)));
    assert_eq!(count(&db.pool).await, 1);
    assert_eq!(last(&db.pool).await, T);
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

/// 6b. Insert of an id that already exists (committed by an earlier call) → `Db`; caller rolls back; the original
/// row is unchanged and the clock is back at its pre-call value.
#[tokio::test]
async fn insert_existing_id_is_db_error_and_rolls_back() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut original = vals(T);
    original.name = Some(text1024("synthetic-apple"));
    original.carbs = finite(15.0);
    write_at(&db.pool, T, &[insert(id, original.clone())])
        .await
        .expect("first insert");
    let clock = last(&db.pool).await;
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let second = write(
        &mut tx,
        EpochMillis::new(T + 10),
        &DriftWarner::new(),
        &[insert(id, vals(T + 1))],
    )
    .await;
    assert!(matches!(second, Err(FoodError::Db(_))), "{second:?}");
    tx.rollback().await.expect("rollback");
    let stored = get_ids(&db.pool, &[id]).await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].values, original);
    assert_eq!(stored[0].modified_at, Some(EpochMillis::new(T)));
    assert_eq!(last(&db.pool).await, clock);
    db.close().await;
}

/// 7. Insert `Deleted` → `deleted_at = stamp`; `get_many` returns it. Replace `Valid` clears `deleted_at`.
/// Replace `Deleted` keeps the first `deleted_at` (`coalesce`).
#[tokio::test]
async fn insert_and_replace_validity() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(
        &db.pool,
        T,
        &[FoodWrite::Insert {
            id,
            values: vals(T),
            validity: Validity::Deleted,
        }],
    )
    .await
    .expect("insert deleted");
    assert_eq!(
        get_ids(&db.pool, &[id]).await[0].deleted_at,
        Some(EpochMillis::new(T))
    );

    write_at(&db.pool, T + 10, &[replace(id, vals(T))])
        .await
        .expect("replace valid");
    assert_eq!(get_ids(&db.pool, &[id]).await[0].deleted_at, None);

    write_at(
        &db.pool,
        T + 20,
        &[FoodWrite::Replace {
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
        &[FoodWrite::Replace {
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

/// 8. After insert, `soft_delete` sets `modified_at = deleted_at = stamp`. Second call moves `modified_at`, keeps
/// first `deleted_at`. Unknown id → `Missing`. `soft_delete([])` → `[]`, no SQL, no tick. `10_001` ids → `TooMany`
/// before tick; clock unchanged.
#[tokio::test]
async fn soft_delete_sets_stamps_and_keeps_first_deletion() {
    let db = test_db::open().await;
    let ids = ids();
    let id = ids.next_id();
    write_at(&db.pool, T, &[insert(id, vals(T))])
        .await
        .expect("insert");

    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let stamps = soft_delete(
        &mut tx,
        EpochMillis::new(T + 100),
        &DriftWarner::new(),
        &[id],
    )
    .await
    .expect("soft_delete");
    tx.commit().await.expect("commit");
    assert_eq!(stamps, vec![EpochMillis::new(T + 100)]);
    let stored = get_ids(&db.pool, &[id]).await;
    assert_eq!(stored[0].modified_at, Some(EpochMillis::new(T + 100)));
    assert_eq!(stored[0].deleted_at, Some(EpochMillis::new(T + 100)));

    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let again = soft_delete(
        &mut tx,
        EpochMillis::new(T + 200),
        &DriftWarner::new(),
        &[id],
    )
    .await
    .expect("soft_delete again");
    tx.commit().await.expect("commit");
    assert_eq!(again, vec![EpochMillis::new(T + 200)]);
    let stored = get_ids(&db.pool, &[id]).await;
    assert_eq!(stored[0].modified_at, Some(EpochMillis::new(T + 200)));
    assert_eq!(stored[0].deleted_at, Some(EpochMillis::new(T + 100)));

    let unknown = ids.next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let missing = soft_delete(
        &mut tx,
        EpochMillis::new(T + 300),
        &DriftWarner::new(),
        &[unknown],
    )
    .await;
    tx.rollback().await.expect("rollback");
    assert!(matches!(missing, Err(FoodError::Missing)), "{missing:?}");

    let clock = last(&db.pool).await;
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let empty = soft_delete(&mut tx, EpochMillis::new(T), &DriftWarner::new(), &[])
        .await
        .expect("empty");
    tx.commit().await.expect("commit");
    assert_eq!(empty, Vec::<EpochMillis>::new());
    assert_eq!(last(&db.pool).await, clock);

    let over: Vec<CoreId> = (0..=MAX_WRITE_FOOD).map(|_| ids.next_id()).collect();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let too_many = soft_delete(&mut tx, EpochMillis::new(T), &DriftWarner::new(), &over).await;
    tx.rollback().await.expect("rollback");
    assert!(matches!(too_many, Err(FoodError::TooMany)), "{too_many:?}");
    assert_eq!(last(&db.pool).await, clock);
    db.close().await;
}

/// 8b. Clock advanced past now: insert and soft-delete with a smaller `now`; stored `server_created_at` /
/// `modified_at` / `deleted_at` equal the returned stamp.
#[tokio::test]
async fn insert_and_soft_delete_after_backwards_clock_store_returned_stamp() {
    let db = test_db::open().await;
    let ids = ids();
    write_at(&db.pool, T, &[insert(ids.next_id(), vals(T))])
        .await
        .expect("advance clock");
    let id = ids.next_id();
    let now = T - 3_600_000;
    let written = write_at(&db.pool, now, &[insert(id, vals(T))])
        .await
        .expect("insert after backwards clock");
    let stamp = written[0].stamp;
    assert!(stamp.get() > now);
    assert_eq!(written[0].server_created_at, Some(stamp));
    let stored = get_ids(&db.pool, &[id]).await;
    assert_eq!(stored[0].server_created_at, Some(stamp));
    assert_eq!(stored[0].modified_at, Some(stamp));
    assert_eq!(stored[0].deleted_at, None);

    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let deleted = soft_delete(&mut tx, EpochMillis::new(now), &DriftWarner::new(), &[id])
        .await
        .expect("soft_delete after backwards clock");
    tx.commit().await.expect("commit");
    let delete_stamp = deleted[0];
    assert!(delete_stamp.get() > now);
    let stored = get_ids(&db.pool, &[id]).await;
    assert_eq!(stored[0].modified_at, Some(delete_stamp));
    assert_eq!(stored[0].deleted_at, Some(delete_stamp));
    assert_eq!(stored[0].server_created_at, Some(stamp));
    db.close().await;
}

/// 9. `delete([A, unknown])` removes A, returns 1, no tick. `delete([])` → 0 without SQL.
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

/// 10. `get_many`: ids `[C, A, C, unknown, B]` → `[C, A, B]`; C may be soft-deleted. `get_many([])` → `[]`.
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
            FoodWrite::Insert {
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
    let mut conn = db.pool.acquire().await.expect("acquire");
    assert_eq!(
        get_many(&mut conn, &[]).await.expect("empty"),
        Vec::<Food>::new()
    );
    drop(conn);
    db.close().await;
}

/// 11. `insert_rows_per_chunk()==409`, `replace_rows_per_chunk()==431`; 410 inserts and 432 replaces round-trip.
#[tokio::test]
async fn write_chunks_are_409_and_431() {
    assert_eq!(insert_rows_per_chunk(), 409);
    assert_eq!(replace_rows_per_chunk(), 431);

    let db = test_db::open().await;
    let ids = ids();
    let insert_n = insert_rows_per_chunk() + 1;
    let rows: Vec<CoreId> = (0..insert_n).map(|_| ids.next_id()).collect();
    let inserts: Vec<FoodWrite> = rows
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let mut values = vals(T + i as i64);
            values.carbs = finite(i as f64);
            insert(*id, values)
        })
        .collect();
    write_at(&db.pool, T, &inserts).await.expect("410 inserts");
    let stored = get_ids(&db.pool, &rows).await;
    assert_eq!(stored.len(), insert_n);
    assert_eq!(stored[0].values.carbs, finite(0.0));
    assert_eq!(
        stored[insert_n - 1].values.carbs,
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
    let replaces: Vec<FoodWrite> = replace_ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let mut values = vals(T + 10_000 + i as i64);
            values.portion = finite(i as f64);
            replace(*id, values)
        })
        .collect();
    write_at(&db.pool, T, &replaces)
        .await
        .expect("432 replaces");
    let replaced = get_ids(&db.pool, &replace_ids).await;
    assert_eq!(replaced.len(), replace_n);
    assert_eq!(replaced[0].values.portion, finite(0.0));
    assert_eq!(
        replaced[replace_n - 1].values.portion,
        finite((replace_n - 1) as f64)
    );
    db.close().await;
}

/// 12. Every column round-trips at limits: text at cap (1 024 chars, including a multibyte character at the cap),
/// both KD-8 ends of `occurred_at`, `utc_offset_min` −1440 and 1440, REAL ±`f64::MAX` and 0, flags true/false/None,
/// `position` `i64::MIN`, `i64::MAX`, 0, 99999.
#[tokio::test]
async fn every_column_round_trips_at_limits() {
    let db = test_db::open().await;
    let ids = ids();
    let min_id = ids.next_id();
    let max_id = ids.next_id();
    let zero_id = ids.next_id();
    let none_id = ids.next_id();
    let cap = format!("{}ą", "n".repeat(1023));
    assert_eq!(cap.chars().count(), 1024);
    let min_values = FoodValues {
        occurred_at: instant(DocInstant::MIN),
        utc_offset: Some(UtcOffsetMinutes::new(-1440).expect("offset")),
        kind: Some(text1024(&cap)),
        name: Some(text1024(&cap)),
        category: Some(text1024(&cap)),
        subcategory: Some(text1024(&cap)),
        portion: finite(f64::MAX),
        unit: Some(text1024(&cap)),
        carbs: finite(-f64::MAX),
        fat: finite(f64::MAX),
        protein: finite(-f64::MAX),
        energy: finite(f64::MAX),
        gi: finite(-f64::MAX),
        hidden: Some(true),
        hide_after_use: Some(false),
        position: Some(i64::MIN),
    };
    let max_values = FoodValues {
        occurred_at: instant(DocInstant::MAX),
        utc_offset: Some(UtcOffsetMinutes::new(1440).expect("offset")),
        kind: Some(text1024(&cap)),
        name: Some(text1024(&cap)),
        category: Some(text1024(&cap)),
        subcategory: Some(text1024(&cap)),
        portion: finite(-f64::MAX),
        unit: Some(text1024(&cap)),
        carbs: finite(f64::MAX),
        fat: finite(-f64::MAX),
        protein: finite(f64::MAX),
        energy: finite(-f64::MAX),
        gi: finite(f64::MAX),
        hidden: Some(false),
        hide_after_use: Some(true),
        position: Some(i64::MAX),
    };
    let mut zero_values = vals(T);
    zero_values.portion = finite(0.0);
    zero_values.carbs = finite(0.0);
    zero_values.fat = finite(0.0);
    zero_values.protein = finite(0.0);
    zero_values.energy = finite(0.0);
    zero_values.gi = finite(0.0);
    zero_values.position = Some(0);
    let mut none_values = vals(T);
    none_values.hidden = None;
    none_values.hide_after_use = None;
    none_values.position = Some(99_999);
    write_at(
        &db.pool,
        T,
        &[
            insert(min_id, min_values.clone()),
            insert(max_id, max_values.clone()),
            insert(zero_id, zero_values.clone()),
            insert(none_id, none_values.clone()),
        ],
    )
    .await
    .expect("insert limits");
    let got = get_ids(&db.pool, &[min_id, max_id, zero_id, none_id]).await;
    assert_eq!(got[0].values, min_values);
    assert_eq!(got[1].values, max_values);
    assert_eq!(got[2].values, zero_values);
    assert_eq!(got[3].values, none_values);
    db.close().await;
}

/// 13. STRICT + CHECK + Rust guards. Raw SQL rejects short `id`, NULL / out-of-KD-8 `occurred_at`, over-cap text,
/// Inf REAL, `hidden=2`, `modified_at` past the HTTP-date limit, `utc_offset_min=1441`. Accepts `kind=''` and NULL
/// optionals. Rust types reject first.
#[tokio::test]
async fn strict_checks_and_rust_types_reject_bad_values() {
    assert!(DocInstant::new(DocInstant::MIN - 1).is_err());
    assert!(DocInstant::new(DocInstant::MAX + 1).is_err());
    let over_with_nul = format!("{}\0", "n".repeat(1024));
    assert!(over_with_nul.chars().count() > 1024);
    assert!(BoundedText::<1024>::new(over_with_nul).is_err());
    assert!(FiniteF64::try_from(f64::NAN).is_err());
    assert!(FiniteF64::try_from(f64::INFINITY).is_err());
    assert!(FiniteF64::try_from(f64::NEG_INFINITY).is_err());
    assert!(UtcOffsetMinutes::new(1441).is_err());

    let db = test_db::open().await;
    let strict: i64 =
        sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = 'food'")
            .fetch_one(&db.pool)
            .await
            .expect("food exists");
    assert_eq!(strict, 1);

    sqlx::query("INSERT INTO food (id, occurred_at, kind) VALUES (randomblob(16), 0, '')")
        .execute(&db.pool)
        .await
        .expect("empty kind");
    sqlx::query("INSERT INTO food (id, occurred_at) VALUES (randomblob(16), 0)")
        .execute(&db.pool)
        .await
        .expect("null optionals");

    for sql in [
        "INSERT INTO food (id, occurred_at) VALUES (randomblob(8), 0)",
        "INSERT INTO food (id, occurred_at) VALUES (randomblob(16), NULL)",
        "INSERT INTO food (id, occurred_at) VALUES (randomblob(16), 253402207201000)",
        "INSERT INTO food (id, occurred_at) VALUES (randomblob(16), -377705023201001)",
        "INSERT INTO food (id, occurred_at, name) VALUES (randomblob(16), 0, printf('%.1025c', 'a'))",
        "INSERT INTO food (id, occurred_at, carbs) VALUES (randomblob(16), 0, 9e999)",
        "INSERT INTO food (id, occurred_at, hidden) VALUES (randomblob(16), 0, 2)",
        "INSERT INTO food (id, occurred_at, modified_at) VALUES (randomblob(16), 0, 253402300800000)",
        "INSERT INTO food (id, occurred_at, utc_offset_min) VALUES (randomblob(16), 0, 1441)",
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

/// Storage requires `occurred_at`: a write stores the instant the caller supplied, and SQL rejects a missing
/// instant. Import fills that column from `created_at`, or from `date` when `created_at` is absent, and skips a
/// document that has neither (KD-78). This module stores the filled instant.
#[tokio::test]
async fn occurred_at_is_required_and_stores_the_caller_instant() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let at = T + 42;
    write_at(&db.pool, T, &[insert(id, vals(at))])
        .await
        .expect("insert");
    let stored = get_ids(&db.pool, &[id]).await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].values.occurred_at, instant(at));

    let err = sqlx::query("INSERT INTO food (id, occurred_at) VALUES (randomblob(16), NULL)")
        .execute(&db.pool)
        .await
        .expect_err("missing occurred_at");
    assert!(
        err.to_string().contains("NOT NULL constraint failed"),
        "{err}"
    );
    db.close().await;
}

/// 14. Index list after migrate: PK autoindex and `food_occurred_at`.
#[tokio::test]
async fn migration_creates_pk_and_occurred_at_indexes() {
    let db = test_db::open().await;
    let indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('food') ORDER BY name")
            .fetch_all(&db.pool)
            .await
            .expect("index list");
    assert_eq!(indexes, ["food_occurred_at", "sqlite_autoindex_food_1"]);
    db.close().await;
}

async fn seed_rows(pool: &SqlitePool, n: usize) -> Vec<CoreId> {
    let ids = ids();
    let rows: Vec<CoreId> = (0..n).map(|_| ids.next_id()).collect();
    let writes: Vec<FoodWrite> = rows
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
        replace_plan.contains("sqlite_autoindex_food_1 (id=?)"),
        "{replace_plan}"
    );
    assert_pk_search(&replace_plan, "food", "id");

    let soft_n = chunk.min(soft_delete_rows_per_chunk()).min(rows.len());
    let soft_chunk: Vec<_> = rows.iter().take(soft_n).map(|id| (*id, T)).collect();
    let soft_plan = query_plan_sql(pool, &plan_sql(&build_soft_delete_query(&soft_chunk))).await;
    assert!(
        soft_plan.contains("sqlite_autoindex_food_1 (id=?)"),
        "{soft_plan}"
    );
    assert_pk_search(&soft_plan, "food", "id");

    let get_n = chunk.min(1_000).min(rows.len());
    let get_ids = &rows[..get_n];
    let get_plan = query_plan_bound(
        pool,
        &plan_sql(&build_get_many_query(get_ids)),
        Some(&ids_json(get_ids)),
    )
    .await;
    assert!(
        get_plan.contains("sqlite_autoindex_food_1 (id=?)"),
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
        delete_plan.contains("sqlite_autoindex_food_1 (id=?)"),
        "{delete_plan}"
    );
    assert_pk_search(&delete_plan, "food", "id");
}

/// 15. EXPLAIN production builders, 4 096 rows, full and 1-row chunk, with and without `ANALYZE`: replace UPDATE,
/// soft_delete UPDATE, get_many, delete → `SEARCH … (id=?)` on the PK, no line starting `SCAN food` / `SCAN f`.
/// The full chunk is 4 096 so the production soft-delete statement is planned at its real size.
#[tokio::test]
async fn explain_replace_soft_delete_get_many_and_delete_use_pk() {
    let db = test_db::open().await;
    let rows = seed_rows(&db.pool, 4_096).await;
    assert!(rows.len() >= 2_000);
    assert_plans(&db.pool, &rows, 4_096).await;
    assert_plans(&db.pool, &rows, 1).await;
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_plans(&db.pool, &rows, 4_096).await;
    assert_plans(&db.pool, &rows, 1).await;
    db.close().await;
}

fn migration_version(path: &Path) -> u64 {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.split('_').next())
        .and_then(|version| version.parse().ok())
        .expect("migration file starts with a version")
}

fn is_core_food_table_migration(path: &Path) -> bool {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .and_then(|stem| stem.split_once('_'))
        .is_some_and(|(_, rest)| rest == "food")
}

async fn table_count(pool: &SqlitePool, table: &str) -> i64 {
    let sql = format!("SELECT count(*) FROM {table}");
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .fetch_one(pool)
        .await
        .unwrap_or_else(|_| panic!("count {table}"))
}

/// 16. Apply migrations numbered below the food table; insert one row in each of the six core collection tables
/// (`entries`, `treatments`, `devicestatus`, `profile`, `activity`, `app_settings`); apply the food table
/// migration; then apply the remaining migrations. Old rows intact; `food` empty and writable.
#[tokio::test]
async fn food_migration_keeps_existing_rows() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("test.sqlite");
    let pool = db::sqlite_pool_options()
        .connect_with(db::sqlite_connect_options(&path))
        .await
        .expect("open");
    let files = migration_files();
    let food_migration = files
        .iter()
        .find(|path| is_core_food_table_migration(path))
        .expect("food migration")
        .clone();
    let food_version = migration_version(&food_migration);
    for path in &files {
        if migration_version(path) < food_version {
            apply_sql_file(&pool, path).await;
        }
    }

    let data_tables = [
        "entries",
        "treatments",
        "devicestatus",
        "profile",
        "activity",
        "app_settings",
    ];
    sqlx::query("INSERT INTO entries (id, measured_at) VALUES (randomblob(16), 0)")
        .execute(&pool)
        .await
        .expect("seed entries");
    sqlx::query("INSERT INTO treatments (id, occurred_at) VALUES (randomblob(16), 0)")
        .execute(&pool)
        .await
        .expect("seed treatments");
    sqlx::query("INSERT INTO devicestatus (id, recorded_at) VALUES (randomblob(16), 0)")
        .execute(&pool)
        .await
        .expect("seed devicestatus");
    sqlx::query("INSERT INTO profile (id, recorded_at, units) VALUES (randomblob(16), 0, 'mg/dL')")
        .execute(&pool)
        .await
        .expect("seed profile");
    sqlx::query("INSERT INTO activity (id, occurred_at) VALUES (randomblob(16), 0)")
        .execute(&pool)
        .await
        .expect("seed activity");
    sqlx::query("INSERT INTO app_settings (id, app_key) VALUES (randomblob(16), 'synthetic')")
        .execute(&pool)
        .await
        .expect("seed app_settings");

    apply_sql_file(&pool, &food_migration).await;
    for path in &files {
        if migration_version(path) > food_version {
            apply_sql_file(&pool, path).await;
        }
    }

    for table in data_tables {
        assert_eq!(table_count(&pool, table).await, 1, "{table}");
    }
    assert_eq!(count(&pool).await, 0);
    let id = ids().next_id();
    write_at(&pool, T, &[insert(id, vals(T))])
        .await
        .expect("food writable");
    assert_eq!(count(&pool).await, 1);
    pool.close().await;
}

/// 17. `FoodError` Display: all variants contain none of `15`, `synthetic-apple`, a hex id, `HOSTILE`.
#[test]
fn error_display_hides_values() {
    let hex_id = "019bc0ab240070008000000000000001";
    let db = FoodError::Db(sqlx::Error::Protocol(format!(
        "HOSTILE 15 synthetic-apple {hex_id}"
    )));
    for text in [
        FoodError::TooMany.to_string(),
        FoodError::Missing.to_string(),
        FoodError::ClockExhausted.to_string(),
        db.to_string(),
    ] {
        assert!(
            !text.contains("15")
                && !text.contains("synthetic-apple")
                && !text.contains(hex_id)
                && !text.contains("HOSTILE"),
            "{text}"
        );
    }
}

/// 18. No `extra` on core: `pragma_table_info('food')` has no `extra` column.
#[tokio::test]
async fn food_table_has_no_extra_column() {
    let db = test_db::open().await;
    let columns: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info('food')")
        .fetch_all(&db.pool)
        .await
        .expect("columns");
    assert!(!columns.iter().any(|name| name == "extra"), "{columns:?}");
    db.close().await;
}

/// 19. Release-mode timing: 10 000 inserts and 10 000 replaces, one `BEGIN IMMEDIATE` each.
/// Not a CI assertion. Run:
/// `cargo test --locked -p t1scout-core --release --lib food::tests::write_10000_inserts_and_replaces_timing -- --ignored --exact --nocapture`
#[tokio::test]
#[ignore]
async fn write_10000_inserts_and_replaces_timing() {
    let db = test_db::open().await;
    let ids = ids();
    let rows: Vec<CoreId> = (0..MAX_WRITE_FOOD).map(|_| ids.next_id()).collect();
    let inserts: Vec<FoodWrite> = rows.iter().map(|id| insert(*id, vals(T))).collect();

    let insert_started = Instant::now();
    write_at(&db.pool, T, &inserts)
        .await
        .expect("10 000 inserts");
    let insert_ms = insert_started.elapsed().as_secs_f64() * 1_000.0;

    let replaces: Vec<FoodWrite> = rows
        .iter()
        .map(|id| {
            let mut values = vals(T);
            values.name = Some(text1024("synthetic-apple"));
            values.carbs = finite(15.0);
            replace(*id, values)
        })
        .collect();
    let replace_started = Instant::now();
    write_at(&db.pool, T, &replaces)
        .await
        .expect("10 000 replaces");
    let replace_ms = replace_started.elapsed().as_secs_f64() * 1_000.0;

    eprintln!("10 000 inserts: {insert_ms:.1} ms; 10 000 replaces: {replace_ms:.1} ms");
    assert_eq!(count(&db.pool).await, MAX_WRITE_FOOD as i64);
    db.close().await;
}

type FoodField = Field<FoodColumn, crate::query::NoColumn>;

const FOOD_CORE_FIELD_NAMES: &[(&str, FoodColumn)] = &[
    ("occurred_at", FoodColumn::OccurredAt),
    ("utc_offset_min", FoodColumn::UtcOffsetMin),
    ("kind", FoodColumn::Kind),
    ("name", FoodColumn::Name),
    ("category", FoodColumn::Category),
    ("subcategory", FoodColumn::Subcategory),
    ("portion", FoodColumn::Portion),
    ("unit", FoodColumn::Unit),
    ("carbs", FoodColumn::Carbs),
    ("fat", FoodColumn::Fat),
    ("protein", FoodColumn::Protein),
    ("energy", FoodColumn::Energy),
    ("gi", FoodColumn::Gi),
    ("hidden", FoodColumn::Hidden),
    ("hide_after_use", FoodColumn::HideAfterUse),
    ("position", FoodColumn::Position),
    ("modified_at", FoodColumn::ModifiedAt),
];

const FOOD_CORE_FIELDS: FieldMap<FoodColumn> = FieldMap::new(FOOD_CORE_FIELD_NAMES);

const PLAN_ROWS: usize = 2_000;

fn instant_value(ms: i64) -> Value {
    Value::Instant(EpochMillis::new(ms))
}

fn real_value(f: f64) -> Value {
    Value::Real(FiniteF64::try_from(f).expect("finite"))
}

fn cmp(col: FoodColumn, op: CmpOp, value: Value) -> Filter<FoodField> {
    Filter::Cmp {
        col: Field::Core(col),
        op,
        value,
    }
}

fn core_query(
    filter: Filter<FoodField>,
    visibility: Visibility,
    sort: Vec<SortKey<FoodField>>,
    limit: u32,
) -> Query<FoodField> {
    Query {
        filter,
        visibility,
        sort,
        limit,
        skip: 0,
    }
}

fn default_sort() -> Vec<SortKey<FoodField>> {
    FOOD_CORE_DEFAULT_SORT.to_vec()
}

async fn search_food(pool: &SqlitePool, q: &Query<FoodField>) -> Vec<Food> {
    let mut conn = pool.acquire().await.expect("acquire");
    crate::query::search::<NoExt<FoodTable>>(&mut conn, q, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("search")
        .into_iter()
        .map(|(row, _)| row)
        .collect()
}

async fn plan_food(pool: &SqlitePool, q: &Query<FoodField>) -> String {
    let mut conn = pool.acquire().await.expect("acquire");
    explain_search::<NoExt<FoodTable>>(&mut conn, q).await
}

fn ids_of(rows: &[Food]) -> Vec<CoreId> {
    rows.iter().map(|row| row.id).collect()
}

/// 20. Table contract with the test-local native map; select names unique; every `FoodColumn` is
/// in `columns()` and in the map.
#[tokio::test]
async fn food_table_contract() {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    assert_table_contract::<FoodTable>(&mut conn, &FOOD_CORE_FIELDS).await;
    drop(conn);
    assert_select_columns_unique::<NoExt<FoodTable>>("ext_");
    assert_field_map_names_unique(&FOOD_CORE_FIELDS);
    for col in FoodTable::columns() {
        assert!(
            FOOD_CORE_FIELD_NAMES
                .iter()
                .any(|(_, mapped)| mapped == col),
            "{col:?} missing from the native map"
        );
    }
    assert_eq!(FoodTable::columns().len(), FOOD_CORE_FIELD_NAMES.len());
    db.close().await;
}

/// 21. Live vs All. Seed 3 live + 1 deleted. `Live`, empty filter, empty sort
/// (`FOOD_CORE_DEFAULT_SORT`), `limit=1000` → 3 live rows, engine `ORDER BY id ASC`. Deleted row
/// absent. Core `id` order, not occurred-at order. `All` returns the soft-deleted row.
#[tokio::test]
async fn search_live_hides_deleted_and_orders_by_id() {
    let db = test_db::open().await;
    let ids = ids();
    let later_at = ids.next_id();
    let earliest_at = ids.next_id();
    let mid_at = ids.next_id();
    let deleted = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[
            insert(later_at, vals(T + 2)),
            insert(earliest_at, vals(T)),
            insert(mid_at, vals(T + 1)),
            FoodWrite::Insert {
                id: deleted,
                values: vals(T + 3),
                validity: Validity::Deleted,
            },
        ],
    )
    .await
    .expect("insert");
    let live = search_food(
        &db.pool,
        &core_query(Filter::And(vec![]), Visibility::Live, default_sort(), 1_000),
    )
    .await;
    assert_eq!(ids_of(&live), vec![later_at, earliest_at, mid_at]);
    assert!(live.iter().all(|row| row.deleted_at.is_none()));
    let all = search_food(
        &db.pool,
        &core_query(Filter::And(vec![]), Visibility::All, default_sort(), 1_000),
    )
    .await;
    assert_eq!(ids_of(&all), vec![later_at, earliest_at, mid_at, deleted]);
    db.close().await;
}

/// 22. Filters on native columns: `kind Eq "quickpick"`; `carbs Gte 15`; `hidden Eq true`;
/// `occurred_at` range.
#[tokio::test]
async fn search_filters_native_columns() {
    let db = test_db::open().await;
    let ids = ids();
    let quickpick = ids.next_id();
    let food_kind = ids.next_id();
    let carbs_low = ids.next_id();
    let carbs_eq = ids.next_id();
    let hidden_true = ids.next_id();
    let hidden_false = ids.next_id();
    let in_range = ids.next_id();
    let before_range = ids.next_id();
    let after_range = ids.next_id();

    let mut quickpick_vals = vals(T);
    quickpick_vals.kind = Some(text1024("quickpick"));
    let mut food_vals = vals(T);
    food_vals.kind = Some(text1024("food"));
    let mut low_vals = vals(T);
    low_vals.carbs = finite(10.0);
    let mut eq_vals = vals(T);
    eq_vals.carbs = finite(15.0);
    let mut hidden_vals = vals(T);
    hidden_vals.hidden = Some(true);
    let mut visible_vals = vals(T);
    visible_vals.hidden = Some(false);

    write_at(
        &db.pool,
        T,
        &[
            insert(quickpick, quickpick_vals),
            insert(food_kind, food_vals),
            insert(carbs_low, low_vals),
            insert(carbs_eq, eq_vals),
            insert(hidden_true, hidden_vals),
            insert(hidden_false, visible_vals),
            insert(in_range, vals(T + 10)),
            insert(before_range, vals(T)),
            insert(after_range, vals(T + 20)),
        ],
    )
    .await
    .expect("insert");

    let kind_rows = search_food(
        &db.pool,
        &core_query(
            cmp(FoodColumn::Kind, CmpOp::Eq, Value::Text("quickpick".into())),
            Visibility::Live,
            default_sort(),
            1_000,
        ),
    )
    .await;
    assert_eq!(ids_of(&kind_rows), vec![quickpick]);

    let carbs_rows = search_food(
        &db.pool,
        &core_query(
            cmp(FoodColumn::Carbs, CmpOp::Gte, real_value(15.0)),
            Visibility::Live,
            default_sort(),
            1_000,
        ),
    )
    .await;
    assert_eq!(ids_of(&carbs_rows), vec![carbs_eq]);

    let hidden_rows = search_food(
        &db.pool,
        &core_query(
            cmp(FoodColumn::Hidden, CmpOp::Eq, Value::Bool(true)),
            Visibility::Live,
            default_sort(),
            1_000,
        ),
    )
    .await;
    assert_eq!(ids_of(&hidden_rows), vec![hidden_true]);

    let range_rows = search_food(
        &db.pool,
        &core_query(
            Filter::And(vec![
                cmp(FoodColumn::OccurredAt, CmpOp::Gte, instant_value(T + 5)),
                cmp(FoodColumn::OccurredAt, CmpOp::Lte, instant_value(T + 15)),
            ]),
            Visibility::Live,
            default_sort(),
            1_000,
        ),
    )
    .await;
    assert_eq!(ids_of(&range_rows), vec![in_range]);
    db.close().await;
}

/// 24. Sort `occurred_at DESC` then engine `id DESC`; equal `occurred_at` broken by id.
#[tokio::test]
async fn search_sort_occurred_at_desc_breaks_ties_by_id() {
    let db = test_db::open().await;
    let ids = ids();
    let older = ids.next_id();
    let tie_early = ids.next_id();
    let tie_late = ids.next_id();
    let newer = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[
            insert(older, vals(T)),
            insert(tie_early, vals(T + 10)),
            insert(tie_late, vals(T + 10)),
            insert(newer, vals(T + 20)),
        ],
    )
    .await
    .expect("insert");
    let got = search_food(
        &db.pool,
        &core_query(
            Filter::And(vec![]),
            Visibility::Live,
            vec![SortKey {
                col: Field::Core(FoodColumn::OccurredAt),
                dir: Dir::Desc,
            }],
            1_000,
        ),
    )
    .await;
    assert_eq!(ids_of(&got), vec![newer, tie_late, tie_early, older]);
    db.close().await;
}

async fn seed_plan_table(pool: &SqlitePool) {
    sqlx::query(
        "INSERT INTO food (id, modified_at, server_created_at, deleted_at, occurred_at, kind, carbs)
         SELECT unhex(printf('%032x', x + 1)), ?1, ?1,
                CASE WHEN x % 50 = 0 THEN ?1 ELSE NULL END,
                ?1 + x,
                CASE WHEN x % 10 = 0 THEN 'quickpick' ELSE 'food' END,
                15.0
         FROM (
           WITH RECURSIVE seq(x) AS (
             SELECT 0
             UNION ALL
             SELECT x + 1 FROM seq WHERE x + 1 < ?2
           )
           SELECT x FROM seq
         )",
    )
    .bind(T)
    .bind(i64::try_from(PLAN_ROWS).expect("plan rows"))
    .execute(pool)
    .await
    .expect("seed plan table");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM food")
        .fetch_one(pool)
        .await
        .expect("plan row count");
    assert_eq!(n, i64::try_from(PLAN_ROWS).expect("plan rows"));
    const {
        assert!(PLAN_ROWS >= 2_000);
    }
}

fn unfiltered_live_query() -> Query<FoodField> {
    core_query(Filter::And(vec![]), Visibility::Live, default_sort(), 1_000)
}

fn assert_pk_order(plan: &str) {
    assert!(
        plan.contains("sqlite_autoindex_food_1"),
        "expected PK order via sqlite_autoindex_food_1:\n{plan}"
    );
    assert!(
        !plan.contains("TEMP B-TREE"),
        "expected no temp B-tree sort:\n{plan}"
    );
}

/// 25. EXPLAIN the unfiltered `limit=1000` read on ≥ 2 000 rows, with and without `ANALYZE`:
/// PK order; record any temp B-tree. Index list: PK autoindex and `food_occurred_at`.
#[tokio::test]
async fn explain_unfiltered_limit_1000_uses_pk_order() {
    let db = test_db::open().await;
    seed_plan_table(&db.pool).await;
    let indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('food') ORDER BY name")
            .fetch_all(&db.pool)
            .await
            .expect("index list");
    assert_eq!(indexes, ["food_occurred_at", "sqlite_autoindex_food_1"]);

    let q = unfiltered_live_query();
    let plan = plan_food(&db.pool, &q).await;
    eprintln!("EXPLAIN unfiltered Live limit=1000 without ANALYZE:\n{plan}");
    assert_pk_order(&plan);

    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    let analyzed = plan_food(&db.pool, &q).await;
    eprintln!("EXPLAIN unfiltered Live limit=1000 with ANALYZE:\n{analyzed}");
    assert_pk_order(&analyzed);

    let indexes_after: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('food') ORDER BY name")
            .fetch_all(&db.pool)
            .await
            .expect("index list after ANALYZE");
    assert_eq!(
        indexes_after,
        ["food_occurred_at", "sqlite_autoindex_food_1"]
    );
    db.close().await;
}

async fn find_at(pool: &SqlitePool, at: i64) -> Vec<CoreId> {
    let mut conn = pool.acquire().await.expect("acquire");
    find_occurred_at(&mut conn, instant(at))
        .await
        .expect("find_occurred_at")
}

/// `find_occurred_at` returns matching ids in core-id order, including a soft-deleted row.
#[tokio::test]
async fn find_occurred_at_orders_by_id_and_includes_deleted() {
    let db = test_db::open().await;
    let ids = ids();
    let first = ids.next_id();
    let other_at = ids.next_id();
    let deleted = ids.next_id();
    let later = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[
            insert(first, vals(T)),
            insert(other_at, vals(T + 1)),
            FoodWrite::Insert {
                id: deleted,
                values: vals(T),
                validity: Validity::Deleted,
            },
            insert(later, vals(T)),
        ],
    )
    .await
    .expect("insert");
    assert_eq!(find_at(&db.pool, T).await, vec![first, deleted, later]);
    assert_eq!(find_at(&db.pool, T + 1).await, vec![other_at]);
    assert!(find_at(&db.pool, T + 2).await.is_empty());
    db.close().await;
}

fn assert_occurred_at_plan(plan: &str) {
    assert!(
        plan.lines().any(|line| {
            line.starts_with("SEARCH food USING COVERING INDEX food_occurred_at (occurred_at=?)")
        }),
        "{plan}"
    );
    assert!(
        plan.lines().all(|line| !line.starts_with("SCAN food")),
        "{plan}"
    );
}

/// 31a. Core fallback EXPLAIN. ≥ 2 000 rows, production `find_occurred_at` SQL, with and without `ANALYZE`:
/// `SEARCH food USING COVERING INDEX food_occurred_at (occurred_at=?)`; no `SCAN food`.
#[tokio::test]
async fn explain_find_occurred_at_uses_covering_index() {
    let db = test_db::open().await;
    seed_plan_table(&db.pool).await;
    let plan = query_plan_sql(&db.pool, FIND_OCCURRED_AT_SQL).await;
    eprintln!("EXPLAIN find_occurred_at without ANALYZE:\n{plan}");
    assert_occurred_at_plan(&plan);

    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    let analyzed = query_plan_sql(&db.pool, FIND_OCCURRED_AT_SQL).await;
    eprintln!("EXPLAIN find_occurred_at with ANALYZE:\n{analyzed}");
    assert_occurred_at_plan(&analyzed);
    db.close().await;
}

/// `delete_where` on food deletes only the matching row and publishes a `Food` delete event with that row's
/// `modified_at` once the transaction commits.
#[tokio::test]
async fn delete_where_publishes_food_delete_event() {
    let db = test_db::open().await;
    let source = ids();
    let (keep, gone) = (source.next_id(), source.next_id());
    let mut kept = vals(T);
    kept.name = Some(text1024("synthetic-keep"));
    let mut deleted = vals(T);
    deleted.name = Some(text1024("synthetic-gone"));
    write_at(&db.pool, T, &[insert(keep, kept), insert(gone, deleted)])
        .await
        .expect("insert");
    let stamp = get_ids(&db.pool, &[gone]).await[0].modified_at;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    let removed = delete_where::<NoExt<FoodTable>>(
        &mut tx,
        &cmp(
            FoodColumn::Name,
            CmpOp::Eq,
            Value::Text("synthetic-gone".into()),
        ),
        100,
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect("delete");
    tx.commit().await.expect("commit");
    assert_eq!(removed, vec![gone]);
    let batch = rx.try_recv().expect("batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("event");
    assert_eq!(event.collection, Collection::Food);
    assert_eq!(event.op, Op::Delete);
    assert_eq!(event.id, gone);
    assert_eq!(event.srv_modified, stamp);
    assert_eq!(get_ids(&db.pool, &[keep, gone]).await.len(), 1);
    db.close().await;
}

#[tokio::test]
async fn food_write_emits_create_and_update() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    let inserted = write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[insert(id, vals(T))],
    )
    .await
    .expect("insert");
    tx.commit().await.expect("commit");
    let created = rx.try_recv().expect("create batch");
    assert_eq!(created.len(), 1);
    let create = created.first().expect("create");
    assert_eq!(create.collection, Collection::Food);
    assert_eq!(create.op, Op::Create);
    assert_eq!(create.id, id);
    assert_eq!(create.srv_modified, inserted.first().map(|row| row.stamp));

    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    let replaced = write(
        &mut tx,
        EpochMillis::new(T + 1),
        &DriftWarner::new(),
        &[replace(id, vals(T))],
    )
    .await
    .expect("replace");
    tx.commit().await.expect("commit");
    let updated = rx.try_recv().expect("update batch");
    assert_eq!(updated.len(), 1);
    let update = updated.first().expect("update");
    assert_eq!(update.op, Op::Update);
    assert_eq!(update.id, id);
    assert_eq!(update.srv_modified, replaced.first().map(|row| row.stamp));
    db.close().await;
}

#[tokio::test]
async fn food_soft_delete_emits_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, vals(T))])
        .await
        .expect("insert");
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    let stamps = soft_delete(&mut tx, EpochMillis::new(T + 1), &DriftWarner::new(), &[id])
        .await
        .expect("soft_delete");
    tx.commit().await.expect("commit");
    let batch = rx.try_recv().expect("batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("event");
    assert_eq!(event.collection, Collection::Food);
    assert_eq!(event.op, Op::Delete);
    assert_eq!(event.id, id);
    assert_eq!(event.srv_modified, stamps.first().copied());
    db.close().await;
}

#[tokio::test]
async fn food_hard_delete_returning_carries_last_stored_stamp() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let source = ids();
    let a = source.next_id();
    let b = source.next_id();
    write_at(&db.pool, T, &[insert(a, vals(T)), insert(b, vals(T))])
        .await
        .expect("insert");
    let stored_a = get_ids(&db.pool, &[a]).await;
    sqlx::query("UPDATE food SET modified_at = NULL WHERE id = ?1")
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
    assert_eq!(a_event.collection, Collection::Food);
    assert_eq!(a_event.srv_modified, stored_a[0].modified_at);
    assert_eq!(b_event.srv_modified, None);
    db.close().await;
}

#[tokio::test]
async fn stored_kind_over_char_cap_is_column_decode() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let kind = format!("\0{}", "a".repeat(1100));
    sqlx::query("INSERT INTO food (id, occurred_at, kind) VALUES (?1, 0, ?2)")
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
        FoodError::Db(sqlx::Error::ColumnDecode { index, .. }) => {
            assert_eq!(index, "\"kind\"");
        }
        other => panic!("expected FoodError::Db(ColumnDecode), got {other:?}"),
    }

    let search_err = crate::query::search::<NoExt<FoodTable>>(
        &mut conn,
        &core_query(Filter::And(vec![]), Visibility::All, default_sort(), 1_000),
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
