//! Nightscout food query tests (#130 / 130d). One behaviour per test. Synthetic ids and payloads only.
//! Write tests pass `&DriftWarner::new()`.

use serde_json::json;
use sqlx::SqlitePool;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::DriftWarner;
use t1scout_core::food::{FoodColumn, FoodTable, FoodValues, Validity};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::query::test_support::{
    assert_extension_contract, assert_field_map_names_unique, assert_select_columns_unique,
    explain_search,
};
use t1scout_core::query::{
    DEFAULT_STATEMENT_BUDGET, Field, FieldMap, Filter, InvalidQuery, Query, QueryExtension, Table,
    Visibility, search,
};
use t1scout_core::test_db;
use t1scout_core::time::{DocInstant, EpochMillis};

use super::doc::NsFoodRow;
use super::query::{FOOD_FIELDS, FOOD_V3_DEFAULT_SORT, FoodField, NsFoodColumn, NsFoodExt};
use super::*;
use crate::doc::NsId;
use crate::ids::{ns_id_lookup_key, parse_object_id};
use crate::pipeline::extra::Extra;

const T: i64 = 1_768_464_000_000;
const HEX: &str = "65a4f00000000000000000aa";
const PLAN_ROWS: i64 = 2_000;

/// Nightscout API names of `ns_food` columns. Exact, case-sensitive.
const NS_FIELDS: FieldMap<NsFoodColumn> = FieldMap::new(&[
    ("_id", NsFoodColumn::NsIdMatch),
    ("identifier", NsFoodColumn::Identifier),
    ("date", NsFoodColumn::DateAt),
    ("app", NsFoodColumn::App),
    ("subject", NsFoodColumn::Subject),
    ("modifiedBy", NsFoodColumn::ModifiedBy),
    ("isReadOnly", NsFoodColumn::IsReadOnly),
    ("readOnly", NsFoodColumn::ReadOnly),
    ("readonly", NsFoodColumn::Readonly),
]);

fn ids() -> IdSource {
    IdSource::sequence(T as u64, 1)
}

fn instant(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant in range")
}

fn text1024(s: &str) -> t1scout_core::text::BoundedText<1024> {
    t1scout_core::text::BoundedText::new(s.to_owned()).expect("short text")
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

fn doc(at: i64) -> FoodDoc {
    FoodDoc {
        values: vals(at),
        validity: Validity::Valid,
        identifier: None,
        date_at: None,
        app: None,
        subject: None,
        modified_by: None,
        is_read_only: None,
        read_only: None,
        readonly: None,
        extra: Extra::none(),
    }
}

fn object_id(hex: &str) -> NsId {
    NsId::object(parse_object_id(hex).expect("object id"))
}

fn string_id(text: &str) -> NsId {
    NsId::text(text.to_owned()).expect("string id")
}

async fn insert_committed(
    pool: &SqlitePool,
    core_id: CoreId,
    ns_id: NsId,
    doc: &FoodDoc,
) -> FoodWrittenNs {
    let mut tx = WriteTx::begin_for_tests(pool, ChangeFeed::new())
        .await
        .expect("begin");
    let written = insert(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        core_id,
        ns_id,
        doc,
    )
    .await
    .expect("insert");
    tx.commit().await.expect("commit");
    written
}

fn live_default_query() -> Query<FoodField> {
    Query {
        filter: Filter::And(vec![]),
        visibility: Visibility::Live,
        sort: FOOD_V3_DEFAULT_SORT.to_vec(),
        limit: 1_000,
        skip: 0,
    }
}

async fn search_food(pool: &SqlitePool, q: &Query<FoodField>) -> Vec<(CoreId, Option<String>)> {
    let mut conn = pool.acquire().await.expect("acquire");
    search::<NsFoodExt>(&mut conn, q, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("search")
        .into_iter()
        .map(|(core, join)| (core.id, join.0.and_then(|ns| ns.identifier)))
        .collect()
}

async fn plan_search(pool: &SqlitePool, q: &Query<FoodField>) -> String {
    let mut conn = pool.acquire().await.expect("acquire");
    explain_search::<NsFoodExt>(&mut conn, q).await
}

async fn food_indexes(pool: &SqlitePool) -> Vec<String> {
    sqlx::query_scalar("SELECT name FROM pragma_index_list('food') ORDER BY name")
        .fetch_all(pool)
        .await
        .expect("food indexes")
}

async fn ns_indexes(pool: &SqlitePool) -> Vec<String> {
    sqlx::query_scalar("SELECT name FROM pragma_index_list('ns_food') ORDER BY name")
        .fetch_all(pool)
        .await
        .expect("ns indexes")
}

/// Extension contract, prefixed select including `json(n.extra) AS ext_extra`.
#[tokio::test]
async fn ns_food_extension_contract() {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    assert_extension_contract::<NsFoodExt>(&mut conn, &NS_FIELDS).await;
    drop(conn);
    assert_select_columns_unique::<NsFoodExt>("ext_");
    assert!(
        NsFoodExt::select().contains("json(n.extra) AS ext_extra"),
        "{}",
        NsFoodExt::select()
    );
    db.close().await;
}

/// Nightscout allow-list names are unique; every target is a listed column.
#[test]
fn food_fields_names_unique() {
    assert_field_map_names_unique(&FOOD_FIELDS);
    assert_field_map_names_unique(&NS_FIELDS);
    for name in FOOD_FIELDS.names() {
        match FOOD_FIELDS.get(name).expect("mapped") {
            Field::Ext(col) => assert_eq!(NS_FIELDS.get(name), Ok(col), "{name}"),
            Field::Core(_) => assert!(NS_FIELDS.get(name).is_err(), "{name}"),
        }
    }
    for name in NS_FIELDS.names() {
        assert!(matches!(FOOD_FIELDS.get(name), Ok(Field::Ext(_))), "{name}");
    }
    for name in FOOD_FIELDS.names() {
        let field = FOOD_FIELDS.get(name).expect("mapped");
        match field {
            Field::Core(col) => assert!(FoodTable::columns().contains(&col), "{name}"),
            Field::Ext(col) => assert!(NsFoodExt::columns().contains(&col), "{name}"),
        }
    }
}

/// 32. v3 default order. Rows differing in `identifier` / `occurred_at` / `date_at` / `_id` sort as
///     `identifier`, `created_at`, `date`, then `(id_kind DESC, ns_id)` ascending. NULLs first on
///     `identifier`, `created_at`, `date`. Soft-deleted row absent under Live. Most rows are inserted
///     in reverse of the expected order so core `id` runs against the asserted order. Each sort key
///     has its own tie.
#[tokio::test]
async fn v3_default_order_nulls_first_then_id_kind() {
    let db = test_db::open().await;
    let ids = ids();

    // Reverse of expected for identifier / created_at / date / id_kind. The ns_id pair is
    // inserted "a-id" then "b-id": dropping ns_id leaves id_kind DESC, and the engine appends
    // core id in that last key's direction, so "b-id" (later, larger id) would sort first.
    let object = ids.next_id();
    let mut object_doc = doc(T);
    object_doc.identifier = Some(text1024("B"));
    object_doc.date_at = Some(instant(T));
    insert_committed(&db.pool, object, object_id(HEX), &object_doc).await;

    let string_a = ids.next_id();
    let mut string_a_doc = doc(T);
    string_a_doc.identifier = Some(text1024("B"));
    string_a_doc.date_at = Some(instant(T));
    insert_committed(&db.pool, string_a, string_id("a-id"), &string_a_doc).await;

    let string_b = ids.next_id();
    let mut string_b_doc = doc(T);
    string_b_doc.identifier = Some(text1024("B"));
    string_b_doc.date_at = Some(instant(T));
    insert_committed(&db.pool, string_b, string_id("b-id"), &string_b_doc).await;

    let date_late = ids.next_id();
    let mut date_late_doc = doc(T + 1);
    date_late_doc.identifier = Some(text1024("A"));
    date_late_doc.date_at = Some(instant(T + 1));
    insert_committed(&db.pool, date_late, string_id("a-late"), &date_late_doc).await;

    let date_early = ids.next_id();
    let mut date_early_doc = doc(T + 1);
    date_early_doc.identifier = Some(text1024("A"));
    date_early_doc.date_at = Some(instant(T));
    insert_committed(&db.pool, date_early, string_id("z-early"), &date_early_doc).await;

    let date_null = ids.next_id();
    let mut date_null_doc = doc(T + 1);
    date_null_doc.identifier = Some(text1024("A"));
    insert_committed(
        &db.pool,
        date_null,
        string_id("z-null-date"),
        &date_null_doc,
    )
    .await;

    let created_early = ids.next_id();
    let mut created_early_doc = doc(T);
    created_early_doc.identifier = Some(text1024("A"));
    created_early_doc.date_at = Some(instant(T + 1));
    insert_committed(
        &db.pool,
        created_early,
        string_id("created-early"),
        &created_early_doc,
    )
    .await;

    let null_ident = ids.next_id();
    let mut null_doc = doc(T + 2);
    null_doc.date_at = Some(instant(T + 2));
    insert_committed(&db.pool, null_ident, string_id("null-ident"), &null_doc).await;

    let deleted = ids.next_id();
    let mut deleted_doc = doc(T);
    deleted_doc.identifier = Some(text1024("A"));
    deleted_doc.date_at = Some(instant(T));
    deleted_doc.validity = Validity::Deleted;
    insert_committed(&db.pool, deleted, string_id("deleted-a"), &deleted_doc).await;

    let live = search_food(&db.pool, &live_default_query()).await;
    let live_ids: Vec<CoreId> = live.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        live_ids,
        vec![
            null_ident,
            created_early,
            date_null,
            date_early,
            date_late,
            string_a,
            string_b,
            object,
        ]
    );
    assert!(live.iter().all(|(id, _)| *id != deleted));
    db.close().await;
}

/// 33. FieldMap. `type` maps to `kind`; `created_at` to `occurred_at`; `hideafteruse` to
///     `hide_after_use`; `date` to `date_at`.
#[test]
fn field_map_nightscout_names() {
    assert_eq!(FOOD_FIELDS.get("type"), Ok(Field::Core(FoodColumn::Kind)));
    assert_eq!(
        FOOD_FIELDS.get("created_at"),
        Ok(Field::Core(FoodColumn::OccurredAt))
    );
    assert_eq!(
        FOOD_FIELDS.get("hideafteruse"),
        Ok(Field::Core(FoodColumn::HideAfterUse))
    );
    assert_eq!(
        FOOD_FIELDS.get("date"),
        Ok(Field::Ext(NsFoodColumn::DateAt))
    );
    assert_eq!(
        FOOD_FIELDS.get("utcOffset"),
        Ok(Field::Core(FoodColumn::UtcOffsetMin))
    );
}

/// 34. UnknownField. Filter on `unknownField`, `foods`, `device`, or `extra` → `UnknownField`
///     before SQL.
#[test]
fn unknown_field_is_rejected_before_sql() {
    for name in ["unknownField", "foods", "device", "extra"] {
        assert_eq!(
            FOOD_FIELDS.get(name),
            Err(InvalidQuery::UnknownField),
            "{name}"
        );
    }
}

async fn seed_default_order_plan(pool: &SqlitePool) {
    sqlx::query(
        "INSERT INTO food (id, modified_at, server_created_at, occurred_at)
         WITH RECURSIVE seq(i) AS (
           SELECT 0 UNION ALL SELECT i + 1 FROM seq WHERE i + 1 < ?1
         )
         SELECT unhex(printf('%032x', i + 1)), ?2, ?2, ?2 + i FROM seq",
    )
    .bind(PLAN_ROWS)
    .bind(T)
    .execute(pool)
    .await
    .expect("seed food");
    sqlx::query(
        "INSERT INTO ns_food (food_id, ns_id, id_kind, identifier, date_at)
         WITH RECURSIVE seq(i) AS (
           SELECT 0 UNION ALL SELECT i + 1 FROM seq WHERE i + 1 < ?1
         )
         SELECT unhex(printf('%032x', i + 1)), printf('id-%d', i), 1, printf('k%d', i), ?2 + i
         FROM seq",
    )
    .bind(PLAN_ROWS)
    .bind(T)
    .execute(pool)
    .await
    .expect("seed ns_food");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM food")
        .fetch_one(pool)
        .await
        .expect("plan row count");
    assert_eq!(n, PLAN_ROWS);
    const {
        assert!(PLAN_ROWS >= 2_000);
    }
}

fn assert_full_scan_and_temp_btree(plan: &str) {
    assert!(
        plan.lines().any(|line| line.starts_with("SCAN f")),
        "expected SCAN f:\n{plan}"
    );
    assert!(
        plan.lines().any(
            |line| line.contains("SEARCH n USING INDEX sqlite_autoindex_ns_food_1 (food_id=?)")
        ),
        "expected SEARCH n USING INDEX sqlite_autoindex_ns_food_1 (food_id=?):\n{plan}"
    );
    assert!(
        plan.lines()
            .any(|line| line == "USE TEMP B-TREE FOR ORDER BY"),
        "expected USE TEMP B-TREE FOR ORDER BY:\n{plan}"
    );
}

/// 44. Default-order EXPLAIN. ≥ 2 000 rows, production search SQL, with and without `ANALYZE`:
///     record the full scan + temp B-tree. Index list unchanged from 130c.
#[tokio::test]
async fn explain_v3_default_order_full_scan_temp_btree() {
    let db = test_db::open().await;
    seed_default_order_plan(&db.pool).await;
    assert_eq!(
        food_indexes(&db.pool).await,
        ["food_occurred_at", "sqlite_autoindex_food_1"]
    );
    assert_eq!(
        ns_indexes(&db.pool).await,
        [
            "ns_food_identifier",
            "ns_food_ns_id",
            "sqlite_autoindex_ns_food_1"
        ]
    );

    let q = live_default_query();
    let plan = plan_search(&db.pool, &q).await;
    eprintln!("EXPLAIN v3 default order limit=1000 without ANALYZE:\n{plan}");
    assert_full_scan_and_temp_btree(&plan);

    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    let analyzed = plan_search(&db.pool, &q).await;
    eprintln!("EXPLAIN v3 default order limit=1000 with ANALYZE:\n{analyzed}");
    assert_full_scan_and_temp_btree(&analyzed);

    assert_eq!(
        food_indexes(&db.pool).await,
        ["food_occurred_at", "sqlite_autoindex_food_1"]
    );
    assert_eq!(
        ns_indexes(&db.pool).await,
        [
            "ns_food_identifier",
            "ns_food_ns_id",
            "sqlite_autoindex_ns_food_1"
        ]
    );
    db.close().await;
}

/// Query-engine join reads every `ns_food` column through the same `NsFoodRow` as `find_one`.
#[tokio::test]
async fn search_join_reads_every_ns_column() {
    let db = test_db::open().await;
    let id = ids().next_id();
    sqlx::query("INSERT INTO food (id, occurred_at) VALUES (?1, ?2)")
        .bind(id.as_bytes().to_vec())
        .bind(T)
        .execute(&db.pool)
        .await
        .expect("core row");
    sqlx::query(
        "INSERT INTO ns_food (food_id, ns_id, id_kind, identifier, date_at, app, subject, modified_by, \
         is_read_only, read_only, readonly, extra) \
         VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, 1, 0, NULL, jsonb(?8))",
    )
    .bind(id.as_bytes().to_vec())
    .bind(HEX)
    .bind("every-col")
    .bind(T)
    .bind("synthetic-app")
    .bind("synthetic-subject")
    .bind("synthetic-modified")
    .bind(r#"{"unknownField":"synthetic"}"#)
    .execute(&db.pool)
    .await
    .expect("ns row");
    let expected = NsFoodRow {
        ns_id: object_id(HEX),
        identifier: Some("every-col".to_owned()),
        date_at: Some(instant(T)),
        app: Some("synthetic-app".to_owned()),
        subject: Some("synthetic-subject".to_owned()),
        modified_by: Some("synthetic-modified".to_owned()),
        is_read_only: Some(true),
        read_only: Some(false),
        readonly: None,
        extra: Some(json!({"unknownField": "synthetic"})),
    };
    let mut conn = db.pool.acquire().await.expect("acquire");
    let rows = search::<NsFoodExt>(&mut conn, &live_default_query(), DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("search");
    let join = rows
        .iter()
        .find(|(core, _)| core.id == id)
        .map(|(_, join)| join)
        .expect("join row");
    assert_eq!(join.0.as_ref(), Some(&expected));
    let key = ns_id_lookup_key("every-col");
    let found = super::sql::find_one(&mut conn, "every-col", key.as_ref())
        .await
        .expect("find_one")
        .expect("row");
    assert_eq!(found.ns, expected);
    drop(conn);
    db.close().await;
}

/// A core food row with no `ns_food` companion decodes as `join.0 == None`.
#[tokio::test]
async fn search_join_without_ns_food_is_none() {
    let db = test_db::open().await;
    let id = ids().next_id();
    sqlx::query("INSERT INTO food (id, occurred_at) VALUES (?1, ?2)")
        .bind(id.as_bytes().to_vec())
        .bind(T)
        .execute(&db.pool)
        .await
        .expect("core row");
    let mut conn = db.pool.acquire().await.expect("acquire");
    let rows = search::<NsFoodExt>(&mut conn, &live_default_query(), DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("search");
    let join = rows
        .iter()
        .find(|(core, _)| core.id == id)
        .map(|(_, join)| join)
        .expect("join row");
    assert_eq!(join.0, None);
    drop(conn);
    db.close().await;
}
