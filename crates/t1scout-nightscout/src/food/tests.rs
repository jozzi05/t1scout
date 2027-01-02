//! Nightscout food storage tests (#130 / 130c). One behaviour per test. Synthetic ids and payloads only.
//! Write tests pass `&DriftWarner::new()`. `FoodDoc` is built with `Extra::check` before `BEGIN IMMEDIATE`.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sqlx::{Row, SqlitePool};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::DriftWarner;
use t1scout_core::db::WriteTx;
use t1scout_core::food::{self as core, FoodValues, Validity};
use t1scout_core::id::{CoreId, IdSource, ids_json};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis};

use super::doc::NsFoodRow;
use super::sql::{NsWrite, fallback_ns, identifying_lookup};
use super::*;
use crate::doc::NsId;
use crate::ids::{ns_id_lookup_key, parse_object_id};
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};

const T: i64 = 1_768_464_000_000;
const HEX: &str = "65a4f00000000000000000aa";
const HEX_UPPER: &str = "65A4F00000000000000000AA";
const HEX_MIXED: &str = "65A4F00000000000000000BB";
const HEX_MIXED_LOWER: &str = "65a4f00000000000000000bb";
const PLAN_ROWS: i64 = 2_000;

fn ids() -> IdSource {
    IdSource::sequence(T as u64, 1)
}

fn instant(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant in range")
}

fn text1024(s: &str) -> BoundedText<1024> {
    BoundedText::new(s.to_owned()).expect("short text")
}

fn extra_of(value: Value) -> Extra {
    let Value::Object(map) = value else {
        panic!("extra object");
    };
    Extra::check(map, "", &mut ExtraBudget::new(&EXTRA_LIMITS)).expect("extra caps")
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

async fn open() -> TestDb {
    test_db::open().await
}

async fn last(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT last FROM change_clock")
        .fetch_one(pool)
        .await
        .expect("clock row")
}

async fn food_count(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM food")
        .fetch_one(pool)
        .await
        .expect("food count")
}

async fn ns_count(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM ns_food")
        .fetch_one(pool)
        .await
        .expect("ns_food count")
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

async fn query_plan(pool: &SqlitePool, sql: &str) -> String {
    query_plan_binds(pool, sql, &[]).await
}

async fn query_plan_binds(pool: &SqlitePool, sql: &str, binds: &[&str]) -> String {
    let mut query = sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")));
    for bind in binds {
        query = query.bind((*bind).to_owned());
    }
    let placeholders = sql.bytes().filter(|b| *b == b'?').count();
    for _ in binds.len()..placeholders {
        query = query.bind(Option::<i64>::None);
    }
    let rows = query.fetch_all(pool).await.expect("EXPLAIN");
    rows.iter()
        .map(|row| row.get::<String, _>("detail"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_ns_lookup_plan(plan: &str) {
    assert!(
        plan.lines().any(|line| {
            line.starts_with("SEARCH ns_food USING INDEX ns_food_identifier (identifier=?)")
        }),
        "{plan}"
    );
    assert!(
        plan.lines().any(|line| {
            line.starts_with("SEARCH ns_food USING INDEX ns_food_ns_id (ns_id_match=?)")
        }),
        "{plan}"
    );
    assert!(
        plan.lines().all(|line| !line.starts_with("SCAN ns_food")),
        "{plan}"
    );
}

fn assert_fallback_plan(plan: &str) {
    assert!(
        plan.lines().any(|line| {
            line.starts_with("SEARCH ns_food USING INDEX sqlite_autoindex_ns_food_1 (food_id=?)")
        }),
        "{plan}"
    );
    assert!(!plan.contains("ns_food_identifier"), "{plan}");
    assert!(
        plan.lines().all(|line| !line.starts_with("SCAN ns_food")),
        "{plan}"
    );
}

fn assert_replace_plan(plan: &str) {
    assert!(
        plan.lines().any(|line| {
            line.starts_with("SEARCH ns_food USING INDEX sqlite_autoindex_ns_food_1 (food_id=?)")
                || line.starts_with(
                    "SEARCH ns_food USING COVERING INDEX sqlite_autoindex_ns_food_1 (food_id=?)",
                )
        }),
        "{plan}"
    );
    assert!(
        plan.lines().all(|line| !line.starts_with("SCAN ns_food")),
        "{plan}"
    );
}

async fn seed_ns_plan(pool: &SqlitePool, identifiers: PlanIdents) {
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
    let ident_sql = match identifiers {
        PlanIdents::AllSet => "printf('k%d', i)",
        PlanIdents::HalfNull => "CASE WHEN i % 2 = 0 THEN printf('k%d', i) ELSE NULL END",
        PlanIdents::AllNull => "NULL",
    };
    let sql = format!(
        "INSERT INTO ns_food (food_id, ns_id, id_kind, identifier)
         WITH RECURSIVE seq(i) AS (
           SELECT 0 UNION ALL SELECT i + 1 FROM seq WHERE i + 1 < ?1
         )
         SELECT unhex(printf('%032x', i + 1)), printf('id-%d', i), 1, {ident_sql} FROM seq"
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(PLAN_ROWS)
        .execute(pool)
        .await
        .expect("seed ns_food");
}

#[derive(Clone, Copy)]
enum PlanIdents {
    AllSet,
    HalfNull,
    AllNull,
}

/// 26. `_id` store and lookup. ObjectId stored lowercase `id_kind=0`; mixed-case 24-hex string
/// `id_kind=1`; lookup of either form hits the same row. Non-24-hex string stored as sent. A lowercase
/// 24-hex string `_id` is stored with `id_kind=1`. Inserting an ObjectId of the same hex then collides.
#[tokio::test]
async fn ns_id_store_and_lookup_folds_24_hex() {
    let db = open().await;
    let ids = ids();
    let object = ids.next_id();
    insert_committed(&db.pool, object, object_id(HEX), &doc(T)).await;
    let stored: (String, i64) =
        sqlx::query_as("SELECT ns_id, id_kind FROM ns_food WHERE food_id = ?1")
            .bind(object.as_bytes().to_vec())
            .fetch_one(&db.pool)
            .await
            .expect("stored object id");
    assert_eq!(stored, (HEX.to_owned(), 0));

    let mixed = ids.next_id();
    insert_committed(&db.pool, mixed, string_id(HEX_MIXED), &doc(T)).await;
    let stored_mixed: (String, i64) =
        sqlx::query_as("SELECT ns_id, id_kind FROM ns_food WHERE food_id = ?1")
            .bind(mixed.as_bytes().to_vec())
            .fetch_one(&db.pool)
            .await
            .expect("stored mixed");
    assert_eq!(stored_mixed, (HEX_MIXED.to_owned(), 1));

    let mut conn = db.pool.acquire().await.expect("acquire");
    let lower = find_one(&mut conn, HEX).await.expect("find lower");
    let upper = find_one(&mut conn, HEX_UPPER).await.expect("find upper");
    assert_eq!(lower.as_ref().map(|r| r.core.id), Some(object));
    assert_eq!(upper.as_ref().map(|r| r.core.id), Some(object));
    let mixed_lower = find_one(&mut conn, HEX_MIXED_LOWER)
        .await
        .expect("find mixed lower");
    let mixed_upper = find_one(&mut conn, HEX_MIXED)
        .await
        .expect("find mixed upper");
    assert_eq!(mixed_lower.as_ref().map(|r| r.core.id), Some(mixed));
    assert_eq!(mixed_upper.as_ref().map(|r| r.core.id), Some(mixed));
    drop(conn);

    let other = ids.next_id();
    insert_committed(&db.pool, other, string_id("not-hex-id"), &doc(T)).await;
    let stored_other: String = sqlx::query_scalar("SELECT ns_id FROM ns_food WHERE food_id = ?1")
        .bind(other.as_bytes().to_vec())
        .fetch_one(&db.pool)
        .await
        .expect("stored other");
    assert_eq!(stored_other, "not-hex-id");

    let string_hex = ids.next_id();
    let hex_b = "aaaaaaaaaaaaaaaaaaaaaaaa";
    insert_committed(&db.pool, string_hex, string_id(hex_b), &doc(T)).await;
    let kind: i64 = sqlx::query_scalar("SELECT id_kind FROM ns_food WHERE food_id = ?1")
        .bind(string_hex.as_bytes().to_vec())
        .fetch_one(&db.pool)
        .await
        .expect("kind");
    assert_eq!(kind, 1);

    let collide = ids.next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let err = insert(
        &mut tx,
        EpochMillis::new(T + 10),
        &DriftWarner::new(),
        collide,
        object_id(hex_b),
        &doc(T),
    )
    .await
    .expect_err("collision");
    tx.rollback().await.expect("rollback");
    assert!(matches!(err, NsFoodError::DuplicateId), "{err:?}");
    db.close().await;
}

/// 28. v3-doc-004 (a). Posted identifier matches stored `identifier`; first in `{identifier:-1, _id:-1}`
/// order when duplicates exist. Winner uses `ns_id` for the larger-`_id` key.
#[tokio::test]
async fn dedup_a_picks_largest_ns_id_among_duplicate_identifiers() {
    let db = open().await;
    let ids = ids();
    let smaller = ids.next_id();
    let larger = ids.next_id();
    let mut first = doc(T);
    first.identifier = Some(text1024("same-ident"));
    insert_committed(
        &db.pool,
        smaller,
        string_id("aaaaaaaaaaaaaaaaaaaaaaa1"),
        &first,
    )
    .await;
    insert_committed(
        &db.pool,
        larger,
        string_id("aaaaaaaaaaaaaaaaaaaaaaa2"),
        &first,
    )
    .await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let hit = find_dedup_target(&mut conn, "same-ident", None)
        .await
        .expect("dedup")
        .expect("hit");
    assert_eq!(hit.food_id, larger);
    assert_eq!(hit.ns_id.as_str(), "aaaaaaaaaaaaaaaaaaaaaaa2");
    drop(conn);
    db.close().await;
}

/// 29. v3-doc-004 (b). Stored row with no `identifier`, `_id` equals posted identifier (24-hex either form).
#[tokio::test]
async fn dedup_b_matches_identifier_less_object_id() {
    let db = open().await;
    let id = ids().next_id();
    insert_committed(&db.pool, id, object_id(HEX), &doc(T)).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let lower = find_dedup_target(&mut conn, HEX, None)
        .await
        .expect("lower")
        .expect("hit");
    let upper = find_dedup_target(&mut conn, HEX_UPPER, None)
        .await
        .expect("upper")
        .expect("hit");
    assert_eq!(lower.food_id, id);
    assert_eq!(upper.food_id, id);
    drop(conn);
    db.close().await;
}

/// 29b. Addressing vs identifying. Stored identifier `"I"`, `_id` X: `find_one(X)` finds it.
/// `find_identifying(X)` and `find_dedup_target(X, None)` do not.
#[tokio::test]
async fn find_one_matches_id_when_identifier_differs() {
    let db = open().await;
    let id = ids().next_id();
    let mut stored = doc(T);
    stored.identifier = Some(text1024("I"));
    insert_committed(&db.pool, id, string_id("path-x"), &stored).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let one = find_one(&mut conn, "path-x").await.expect("find_one");
    assert_eq!(one.map(|r| r.core.id), Some(id));
    assert!(
        find_identifying(&mut conn, "path-x")
            .await
            .expect("identifying")
            .is_none()
    );
    assert!(
        find_dedup_target(&mut conn, "path-x", None)
            .await
            .expect("dedup")
            .is_none()
    );
    drop(conn);
    db.close().await;
}

/// 29c. `find_one` tie-break. A identifier `"X"` (`_id` a); B identifier `"Z"`, `_id` X → `find_one("X")`
/// returns B. Replace B by C identifier `"A"`, `_id` X → returns A. D identifier NULL, `_id` X vs A →
/// returns A (NULL last).
#[tokio::test]
async fn find_one_tie_break_prefers_larger_identifier() {
    let db = open().await;
    let ids = ids();
    let a = ids.next_id();
    let b = ids.next_id();
    let mut doc_a = doc(T);
    doc_a.identifier = Some(text1024("X"));
    insert_committed(&db.pool, a, string_id("id-a"), &doc_a).await;
    let mut doc_b = doc(T);
    doc_b.identifier = Some(text1024("Z"));
    insert_committed(&db.pool, b, string_id("X"), &doc_b).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let first = find_one(&mut conn, "X").await.expect("find").expect("row");
    assert_eq!(first.core.id, b);
    drop(conn);

    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    core::delete(&mut tx, &[b]).await.expect("delete b");
    tx.commit().await.expect("commit");
    let c = ids.next_id();
    let mut doc_c = doc(T);
    doc_c.identifier = Some(text1024("A"));
    insert_committed(&db.pool, c, string_id("X"), &doc_c).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let second = find_one(&mut conn, "X").await.expect("find").expect("row");
    assert_eq!(second.core.id, a);
    drop(conn);

    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    core::delete(&mut tx, &[c]).await.expect("delete c");
    tx.commit().await.expect("commit");
    let d = ids.next_id();
    insert_committed(&db.pool, d, string_id("X"), &doc(T)).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let third = find_one(&mut conn, "X").await.expect("find").expect("row");
    assert_eq!(third.core.id, a);
    drop(conn);
    db.close().await;
}

/// 29d. Empty identifier. identifier `""`, `_id` X: `find_one(X)` matches; `find_identifying(X)` and
/// dedup (b) with X do not.
#[tokio::test]
async fn empty_stored_identifier_is_find_one_only() {
    let db = open().await;
    let id = ids().next_id();
    let mut stored = doc(T);
    stored.identifier = Some(text1024(""));
    insert_committed(&db.pool, id, string_id("path-x"), &stored).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let one = find_one(&mut conn, "path-x").await.expect("find_one");
    assert_eq!(one.map(|r| r.core.id), Some(id));
    assert!(
        find_identifying(&mut conn, "path-x")
            .await
            .expect("identifying")
            .is_none()
    );
    assert!(
        find_dedup_target(&mut conn, "path-x", None)
            .await
            .expect("dedup")
            .is_none()
    );
    drop(conn);
    db.close().await;
}

/// Empty lookup identifier → `Ok(None)` with no SQL.
#[tokio::test]
async fn empty_lookup_identifier_is_none_without_sql() {
    let db = open().await;
    let id = ids().next_id();
    insert_committed(&db.pool, id, string_id("kept"), &doc(T)).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    assert!(find_one(&mut conn, "").await.expect("find_one").is_none());
    assert!(
        find_identifying(&mut conn, "")
            .await
            .expect("identifying")
            .is_none()
    );
    assert!(
        find_dedup_target(&mut conn, "", None)
            .await
            .expect("dedup")
            .is_none()
    );
    drop(conn);
    db.close().await;
}

/// 29e. Identifying (a) duplicates. Two rows with identifier X, ObjectId vs string `_id` → ObjectId wins.
/// Two ObjectIds → larger `ns_id` wins.
#[tokio::test]
async fn identifying_a_prefers_object_id_then_larger_ns_id() {
    let db = open().await;
    let ids = ids();
    let string_row = ids.next_id();
    let object_row = ids.next_id();
    let mut stored = doc(T);
    stored.identifier = Some(text1024("X"));
    insert_committed(
        &db.pool,
        string_row,
        string_id("ffffffffffffffffffffffff"),
        &stored,
    )
    .await;
    insert_committed(&db.pool, object_row, object_id(HEX), &stored).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let hit = find_identifying(&mut conn, "X")
        .await
        .expect("identifying")
        .expect("hit");
    assert_eq!(hit.food_id, object_row);
    drop(conn);

    let db2 = open().await;
    let ids2 = IdSource::sequence(T as u64, 1);
    let smaller = ids2.next_id();
    let larger = ids2.next_id();
    insert_committed(
        &db2.pool,
        smaller,
        object_id("65a4f0000000000000000001"),
        &stored,
    )
    .await;
    insert_committed(
        &db2.pool,
        larger,
        object_id("65a4f0000000000000000002"),
        &stored,
    )
    .await;
    let mut conn = db2.pool.acquire().await.expect("acquire");
    let hit = find_identifying(&mut conn, "X")
        .await
        .expect("identifying")
        .expect("hit");
    assert_eq!(hit.food_id, larger);
    drop(conn);
    db.close().await;
    db2.close().await;
}

/// 30. v3-doc-004 (c). Fallback on: two identifier-less rows, same `occurred_at=T`, posted `created_at=T`
/// → first in `{identifier:-1, _id:-1}` order. Fallback `None` → insert. Stored row **with** `identifier`
/// is not a fallback match. Different `occurred_at` → insert.
#[tokio::test]
async fn fallback_c_matches_identifier_less_same_instant() {
    let db = open().await;
    let ids = ids();
    let smaller = ids.next_id();
    let larger = ids.next_id();
    insert_committed(&db.pool, smaller, string_id("fallback-a"), &doc(T)).await;
    insert_committed(&db.pool, larger, string_id("fallback-b"), &doc(T)).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let hit = find_dedup_target(&mut conn, "posted-new", Some(instant(T)))
        .await
        .expect("fallback")
        .expect("hit");
    assert_eq!(hit.ns_id.as_str(), "fallback-b");
    assert!(
        find_dedup_target(&mut conn, "posted-new", None)
            .await
            .expect("no fallback")
            .is_none()
    );
    drop(conn);

    let with_ident = ids.next_id();
    let mut identified = doc(T + 5);
    identified.identifier = Some(text1024("has-ident"));
    insert_committed(
        &db.pool,
        with_ident,
        string_id("identified-row"),
        &identified,
    )
    .await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    assert!(
        find_dedup_target(&mut conn, "other-post", Some(instant(T + 5)))
            .await
            .expect("identified not fallback")
            .is_none()
    );
    drop(conn);

    let other_at = ids.next_id();
    insert_committed(&db.pool, other_at, string_id("other-at"), &doc(T + 9)).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    assert!(
        find_dedup_target(&mut conn, "still-new", Some(instant(T + 8)))
            .await
            .expect("different instant")
            .is_none()
    );
    drop(conn);
    db.close().await;
}

/// 30b. Fallback spelling (KD-79). Store a row whose `occurred_at` was parsed from a non-ms spelling of
/// instant T (`2026-01-15T08:00:00Z` without milliseconds). Posted `created_at` = T matches and replaces.
#[tokio::test]
async fn fallback_matches_instant_parsed_from_non_ms_spelling() {
    let parsed: jiff::Timestamp = "2026-01-15T08:00:00Z".parse().expect("parse spelling");
    assert_eq!(parsed.as_millisecond(), T);
    let db = open().await;
    let id = ids().next_id();
    insert_committed(
        &db.pool,
        id,
        string_id("spelling-row"),
        &doc(parsed.as_millisecond()),
    )
    .await;
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let hit = find_dedup_target(&mut tx, "posted-spelling", Some(instant(T)))
        .await
        .expect("dedup")
        .expect("hit");
    assert_eq!(hit.food_id, id);
    let mut replacement = doc(T);
    replacement.values.name = Some(text1024("synthetic-rice"));
    replace(
        &mut tx,
        EpochMillis::new(T + 10),
        &DriftWarner::new(),
        &hit,
        &replacement,
    )
    .await
    .expect("replace");
    tx.commit().await.expect("commit");
    let mut conn = db.pool.acquire().await.expect("acquire");
    let stored = core::get_many(&mut conn, &[id]).await.expect("get");
    assert_eq!(
        stored[0].values.name.as_ref().map(BoundedText::as_str),
        Some("synthetic-rice")
    );
    assert_eq!(ns_count(&db.pool).await, 1);
    drop(conn);
    db.close().await;
}

/// 30c. Cross-arm. A (c) candidate with a larger `_id` beats the (b) candidate.
#[tokio::test]
async fn fallback_c_with_larger_id_beats_b() {
    let db = open().await;
    let ids = ids();
    let b_row = ids.next_id();
    let c_row = ids.next_id();
    insert_committed(&db.pool, b_row, string_id("posted-x"), &doc(T)).await;
    insert_committed(&db.pool, c_row, string_id("posted-z"), &doc(T)).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let hit = find_dedup_target(&mut conn, "posted-x", Some(instant(T)))
        .await
        .expect("dedup")
        .expect("hit");
    assert_eq!(hit.food_id, c_row);
    drop(conn);
    db.close().await;
}

/// Dedup step 4. Identifier hit (a) beats an identifier-less fallback row with a larger `_id`.
#[tokio::test]
async fn identifier_hit_beats_fallback_with_larger_id() {
    let db = open().await;
    let ids = ids();
    let identified = ids.next_id();
    let fallback = ids.next_id();
    let mut stored = doc(T);
    stored.identifier = Some(text1024("P"));
    insert_committed(&db.pool, identified, string_id("a"), &stored).await;
    insert_committed(&db.pool, fallback, string_id("z"), &doc(T)).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let hit = find_dedup_target(&mut conn, "P", Some(instant(T)))
        .await
        .expect("dedup")
        .expect("hit");
    assert_eq!(hit.food_id, identified);
    assert_eq!(hit.ns_id.as_str(), "a");
    drop(conn);
    db.close().await;
}

async fn explain_identifying_fixture(identifiers: PlanIdents, label: &str) {
    let db = open().await;
    seed_ns_plan(&db.pool, identifiers).await;
    let find_one = query_plan_binds(&db.pool, FIND_ONE_SQL, &["k1", "k1"]).await;
    eprintln!("EXPLAIN FIND_ONE_SQL {label} without ANALYZE:\n{find_one}");
    assert_ns_lookup_plan(&find_one);
    let identifying = query_plan_binds(&db.pool, IDENTIFYING_LOOKUP_SQL, &["k1", "k1"]).await;
    eprintln!("EXPLAIN IDENTIFYING_LOOKUP_SQL {label} without ANALYZE:\n{identifying}");
    assert_ns_lookup_plan(&identifying);

    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    for i in 0..3 {
        let find_one = query_plan_binds(&db.pool, FIND_ONE_SQL, &["k1", "k1"]).await;
        eprintln!("EXPLAIN FIND_ONE_SQL {label} ANALYZE {i}:\n{find_one}");
        assert_ns_lookup_plan(&find_one);
        let identifying = query_plan_binds(&db.pool, IDENTIFYING_LOOKUP_SQL, &["k1", "k1"]).await;
        eprintln!("EXPLAIN IDENTIFYING_LOOKUP_SQL {label} ANALYZE {i}:\n{identifying}");
        assert_ns_lookup_plan(&identifying);
    }
    db.close().await;
}

/// 31b. Ns lookup EXPLAIN. ≥ 2 000 rows. `FIND_ONE_SQL` as written. `IDENTIFYING_LOOKUP_SQL` and dedup
/// (a)+(b) in production form on two fixtures: all identifiers set, and half NULL. Each fixture with and
/// without `ANALYZE`. Fallback `FALLBACK_NS_SQL` on 2 000 rows with all-NULL identifiers.
#[tokio::test]
async fn explain_ns_lookups_use_identifier_and_ns_id_indexes() {
    explain_identifying_fixture(PlanIdents::AllSet, "all identifiers set").await;
    explain_identifying_fixture(PlanIdents::HalfNull, "half NULL identifiers").await;

    let db = open().await;
    seed_ns_plan(&db.pool, PlanIdents::AllNull).await;
    let ids: Vec<CoreId> = (1..=PLAN_ROWS)
        .map(|i| {
            let mut bytes = [0_u8; 16];
            bytes[8..].copy_from_slice(&i.cast_unsigned().to_be_bytes());
            CoreId::from_bytes(bytes)
        })
        .collect();
    let json = ids_json(&ids);
    let plan = query_plan_binds(&db.pool, FALLBACK_NS_SQL, &[&json]).await;
    eprintln!("EXPLAIN FALLBACK_NS_SQL without ANALYZE:\n{plan}");
    assert_fallback_plan(&plan);

    let ns_id = string_id("replace-plan");
    let writes: Vec<NsWrite<'_>> = ids
        .iter()
        .map(|id| NsWrite {
            food_id: *id,
            ns_id: &ns_id,
            identifier: None,
            date_at: None,
            app: None,
            subject: None,
            modified_by: None,
            is_read_only: None,
            read_only: None,
            readonly: None,
            extra: None,
        })
        .collect();
    for chunk_len in [replace_rows_per_chunk().min(writes.len()), 1] {
        let chunk = writes.get(..chunk_len).expect("chunk");
        let sql = build_replace_query(chunk).sql().as_str().to_owned();
        let plan = query_plan(&db.pool, &sql).await;
        eprintln!("EXPLAIN ns_food replace chunk {chunk_len} without ANALYZE:\n{plan}");
        assert_replace_plan(&plan);
    }

    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    let analyzed = query_plan_binds(&db.pool, FALLBACK_NS_SQL, &[&json]).await;
    eprintln!("EXPLAIN FALLBACK_NS_SQL with ANALYZE:\n{analyzed}");
    assert_fallback_plan(&analyzed);
    for chunk_len in [replace_rows_per_chunk().min(writes.len()), 1] {
        let chunk = writes.get(..chunk_len).expect("chunk");
        let sql = build_replace_query(chunk).sql().as_str().to_owned();
        let plan = query_plan(&db.pool, &sql).await;
        eprintln!("EXPLAIN ns_food replace chunk {chunk_len} with ANALYZE:\n{plan}");
        assert_replace_plan(&plan);
    }
    db.close().await;
}

/// 35. `extra` round-trip. Dataset keys `unknownField` / `nested` / `tags` and a quickpick `foods` array
/// survive write/read as JSON values. `foods` is not a modelled column. Identifying lookup returns
/// `extra -> '$.device'` when present and does not require loading whole `extra`.
#[tokio::test]
async fn extra_round_trips_dataset_keys_and_foods() {
    let db = open().await;
    let id = ids().next_id();
    let extra = extra_of(json!({
        "unknownField": "synthetic",
        "nested": {"k": 1},
        "tags": ["a", "b"],
        "foods": [{"name": "synthetic-apple"}],
        "device": "synthetic-device"
    }));
    let mut stored = doc(T);
    stored.identifier = Some(text1024("extra-row"));
    stored.extra = extra;
    insert_committed(&db.pool, id, string_id("extra-id"), &stored).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let one = find_one(&mut conn, "extra-row")
        .await
        .expect("find_one")
        .expect("row");
    let extra = one.extra.expect("extra");
    assert_eq!(extra["unknownField"], json!("synthetic"));
    assert_eq!(extra["nested"], json!({"k": 1}));
    assert_eq!(extra["tags"], json!(["a", "b"]));
    assert_eq!(extra["foods"], json!([{"name": "synthetic-apple"}]));
    let identifying = find_identifying(&mut conn, "extra-row")
        .await
        .expect("identifying")
        .expect("row");
    assert_eq!(identifying.device, Some(json!("synthetic-device")));
    drop(conn);
    let columns: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info('ns_food')")
        .fetch_all(&db.pool)
        .await
        .expect("columns");
    assert!(!columns.iter().any(|name| name == "foods"), "{columns:?}");
    db.close().await;
}

/// 36. Replace restores. Re-post onto a soft-deleted row (`find_dedup_target` → `replace`) clears
/// `deleted_at` (v3-doc-022).
#[tokio::test]
async fn replace_restores_soft_deleted_row() {
    let db = open().await;
    let id = ids().next_id();
    let mut stored = doc(T);
    stored.identifier = Some(text1024("restore-me"));
    stored.validity = Validity::Deleted;
    insert_committed(&db.pool, id, string_id("restore-id"), &stored).await;
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let hit = find_dedup_target(&mut tx, "restore-me", None)
        .await
        .expect("dedup")
        .expect("hit");
    assert!(hit.core.deleted_at.is_some());
    replace(
        &mut tx,
        EpochMillis::new(T + 10),
        &DriftWarner::new(),
        &hit,
        &doc(T),
    )
    .await
    .expect("replace");
    tx.commit().await.expect("commit");
    let mut conn = db.pool.acquire().await.expect("acquire");
    let row = core::get_many(&mut conn, &[id]).await.expect("get");
    assert_eq!(row[0].deleted_at, None);
    drop(conn);
    db.close().await;
}

fn migrations_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations")
}

fn migration_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(migrations_dir())
        .expect("migrations dir")
        .map(|entry| entry.expect("dir entry").path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("sql"))
        .collect();
    files.sort();
    files
}

fn migration_version(path: &Path) -> u64 {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.split('_').next())
        .and_then(|version| version.parse().ok())
        .expect("migration file starts with a version")
}

fn migration_stem_rest(path: &Path) -> Option<&str> {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .and_then(|stem| stem.split_once('_'))
        .map(|(_, rest)| rest)
}

fn is_core_food_table_migration(path: &Path) -> bool {
    migration_stem_rest(path) == Some("food")
}

fn is_ns_food_slice_migration(path: &Path) -> bool {
    matches!(
        migration_stem_rest(path),
        Some("food_occurred_at" | "ns_food")
    )
}

async fn apply_sql_file(pool: &SqlitePool, path: &Path) {
    let sql = fs::read_to_string(path).expect("read migration");
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(pool)
        .await
        .expect("apply migration");
}

/// 37. Migration. Apply `00NN_food_occurred_at.sql` and `00NN_ns_food.sql` on a DB that already has
/// `food` rows; cascade: hard-delete of the core row removes `ns_food`. Index list: `food` has
/// `sqlite_autoindex_food_1` and `food_occurred_at`; `ns_food` has `ns_food_ns_id` and `ns_food_identifier`.
#[tokio::test]
async fn ns_food_migration_keeps_food_rows_and_cascades() {
    let path = std::env::temp_dir().join(format!(
        "t1scout-ns-food-{}-{}.sqlite",
        std::process::id(),
        T
    ));
    let _ = fs::remove_file(&path);
    let pool = t1scout_core::db::sqlite_pool_options()
        .connect_with(t1scout_core::db::sqlite_connect_options(&path))
        .await
        .expect("open");
    let files = migration_files();
    let food_migration = files
        .iter()
        .find(|path| is_core_food_table_migration(path))
        .expect("food migration");
    let food_version = migration_version(food_migration);
    for file in &files {
        if migration_version(file) <= food_version {
            apply_sql_file(&pool, file).await;
        }
    }
    let id = ids().next_id();
    sqlx::query("INSERT INTO food (id, occurred_at) VALUES (?1, ?2)")
        .bind(id.as_bytes().to_vec())
        .bind(T)
        .execute(&pool)
        .await
        .expect("seed food");
    for file in &files {
        if is_ns_food_slice_migration(file) {
            apply_sql_file(&pool, file).await;
        }
    }
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM food")
        .fetch_one(&pool)
        .await
        .expect("food count");
    assert_eq!(kept, 1);
    sqlx::query("INSERT INTO ns_food (food_id, ns_id, id_kind) VALUES (?1, 'cascade-id', 1)")
        .bind(id.as_bytes().to_vec())
        .execute(&pool)
        .await
        .expect("ns row");
    sqlx::query("DELETE FROM food WHERE id = ?1")
        .bind(id.as_bytes().to_vec())
        .execute(&pool)
        .await
        .expect("hard delete");
    let ns_left: i64 = sqlx::query_scalar("SELECT count(*) FROM ns_food")
        .fetch_one(&pool)
        .await
        .expect("ns count");
    assert_eq!(ns_left, 0);
    let food_indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('food') ORDER BY name")
            .fetch_all(&pool)
            .await
            .expect("food indexes");
    assert_eq!(
        food_indexes,
        ["food_occurred_at", "sqlite_autoindex_food_1"]
    );
    let ns_indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('ns_food') ORDER BY name")
            .fetch_all(&pool)
            .await
            .expect("ns indexes");
    assert_eq!(
        ns_indexes,
        [
            "ns_food_identifier",
            "ns_food_ns_id",
            "sqlite_autoindex_ns_food_1"
        ]
    );
    pool.close().await;
    let _ = fs::remove_file(&path);
}

/// 38. Rollback. Insert with a client `_id` that already exists (same `ns_id_match`). The ns INSERT fails
/// after tick + core INSERT. Caller rolls back: no new core row, clock unchanged, error `DuplicateId`.
#[tokio::test]
async fn colliding_ns_id_rolls_back_core_row_and_clock() {
    let db = open().await;
    let ids = ids();
    let first = ids.next_id();
    insert_committed(&db.pool, first, string_id("shared-id"), &doc(T)).await;
    let clock = last(&db.pool).await;
    let second = ids.next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let err = insert(
        &mut tx,
        EpochMillis::new(T + 10),
        &DriftWarner::new(),
        second,
        string_id("shared-id"),
        &doc(T),
    )
    .await
    .expect_err("duplicate");
    tx.rollback().await.expect("rollback");
    assert!(matches!(err, NsFoodError::DuplicateId), "{err:?}");
    assert_eq!(food_count(&db.pool).await, 1);
    assert_eq!(ns_count(&db.pool).await, 1);
    assert_eq!(last(&db.pool).await, clock);
    db.close().await;
}

/// 39. Same identifier, second POST composition. In one `BEGIN IMMEDIATE`: `find_dedup_target` then
/// `replace`. A second composition in a later transaction replaces; row count stays 1; `server_created_at`
/// kept; `ns_id` kept.
#[tokio::test]
async fn second_post_composition_replaces_same_identifier() {
    let db = open().await;
    let id = ids().next_id();
    let ns_id = string_id("kept-ns");
    let mut first = doc(T);
    first.identifier = Some(text1024("post-ident"));
    insert_committed(&db.pool, id, ns_id.clone(), &first).await;
    let created = {
        let mut conn = db.pool.acquire().await.expect("acquire");
        core::get_many(&mut conn, &[id]).await.expect("get")[0].server_created_at
    };

    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let hit = find_dedup_target(&mut tx, "post-ident", None)
        .await
        .expect("dedup")
        .expect("hit");
    let mut second = doc(T);
    second.identifier = Some(text1024("post-ident"));
    second.values.name = Some(text1024("synthetic-rice"));
    replace(
        &mut tx,
        EpochMillis::new(T + 10),
        &DriftWarner::new(),
        &hit,
        &second,
    )
    .await
    .expect("replace");
    tx.commit().await.expect("commit");

    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let hit = find_dedup_target(&mut tx, "post-ident", None)
        .await
        .expect("dedup")
        .expect("hit");
    let mut third = doc(T);
    third.identifier = Some(text1024("post-ident"));
    third.values.name = Some(text1024("synthetic-apple"));
    let written = replace(
        &mut tx,
        EpochMillis::new(T + 20),
        &DriftWarner::new(),
        &hit,
        &third,
    )
    .await
    .expect("replace again");
    tx.commit().await.expect("commit");
    assert_eq!(written.ns_id.as_str(), "kept-ns");
    assert_eq!(written.server_created_at, created);
    assert_eq!(food_count(&db.pool).await, 1);
    db.close().await;
}

/// 40. PUT upsert composition. Uses `find_identifying`. Path X, stored row identifier `"I"` with `_id` X
/// → not found → `insert` of a new row (identifier X). Existing identifier-less row with `_id` X →
/// `replace`, `ns_id` kept.
#[tokio::test]
async fn put_upsert_composition_inserts_or_replaces() {
    let db = open().await;
    let ids = ids();
    let stored = ids.next_id();
    let mut identified = doc(T);
    identified.identifier = Some(text1024("I"));
    insert_committed(&db.pool, stored, string_id("path-x"), &identified).await;
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    assert!(
        find_identifying(&mut tx, "path-x")
            .await
            .expect("identifying")
            .is_none()
    );
    let new_id = ids.next_id();
    let mut posted = doc(T);
    posted.identifier = Some(text1024("path-x"));
    insert(
        &mut tx,
        EpochMillis::new(T + 10),
        &DriftWarner::new(),
        new_id,
        string_id("new-ns"),
        &posted,
    )
    .await
    .expect("insert");
    tx.commit().await.expect("commit");
    assert_eq!(food_count(&db.pool).await, 2);

    let db2 = open().await;
    let only = ids.next_id();
    insert_committed(&db2.pool, only, string_id("path-x"), &doc(T)).await;
    let mut tx = WriteTx::begin_for_tests(&db2.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let hit = find_identifying(&mut tx, "path-x")
        .await
        .expect("identifying")
        .expect("hit");
    assert_eq!(hit.core.deleted_at, None);
    let written = replace(
        &mut tx,
        EpochMillis::new(T + 10),
        &DriftWarner::new(),
        &hit,
        &posted,
    )
    .await
    .expect("replace");
    tx.commit().await.expect("commit");
    assert_eq!(written.ns_id.as_str(), "path-x");
    assert_eq!(food_count(&db2.pool).await, 1);
    db.close().await;
    db2.close().await;
}

/// 40b. KD-61. Row stored with JSON-null identifier (NULL column) and `_id` X → `find_identifying(X)` finds it.
#[tokio::test]
async fn identifying_matches_null_identifier_by_id() {
    let db = open().await;
    let id = ids().next_id();
    insert_committed(&db.pool, id, string_id("path-x"), &doc(T)).await;
    let ident: Option<String> =
        sqlx::query_scalar("SELECT identifier FROM ns_food WHERE food_id = ?1")
            .bind(id.as_bytes().to_vec())
            .fetch_one(&db.pool)
            .await
            .expect("identifier");
    assert_eq!(ident, None);
    let mut conn = db.pool.acquire().await.expect("acquire");
    let hit = find_identifying(&mut conn, "path-x")
        .await
        .expect("identifying")
        .expect("hit");
    assert_eq!(hit.food_id, id);
    drop(conn);
    db.close().await;
}

/// 42. `NsFoodError` Display. All variants contain no value, name, hex id or `HOSTILE` marker.
#[test]
fn error_display_hides_values() {
    let hex_id = "019bc0ab240070008000000000000001";
    let db = NsFoodError::Db(sqlx::Error::Protocol(format!(
        "HOSTILE 15 synthetic-apple {hex_id}"
    )));
    let core = NsFoodError::Core(core::FoodError::Db(sqlx::Error::Protocol(format!(
        "HOSTILE 15 synthetic-apple {hex_id}"
    ))));
    for text in [
        NsFoodError::DuplicateId.to_string(),
        NsFoodError::MissingNsRow.to_string(),
        NsFoodError::Internal.to_string(),
        db.to_string(),
        core.to_string(),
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

/// 43. `ns_food` CHECKs. Raw SQL rejects empty `ns_id`, over-cap `ns_id` / `identifier` / `app`,
/// `subject` > 256, `id_kind=0` with non-24-hex `ns_id`, `extra` that is not a JSON object, `date_at`
/// outside KD-8.
#[tokio::test]
async fn ns_food_checks_reject_bad_values() {
    let db = open().await;
    let ids = ids();
    let id = ids.next_id();
    sqlx::query("INSERT INTO food (id, occurred_at) VALUES (?1, ?2)")
        .bind(id.as_bytes().to_vec())
        .bind(T)
        .execute(&db.pool)
        .await
        .expect("core row");
    sqlx::query("INSERT INTO ns_food (food_id, ns_id, id_kind) VALUES (?1, 'ok-id', 1)")
        .bind(id.as_bytes().to_vec())
        .execute(&db.pool)
        .await
        .expect("valid ns row");

    let cases = [
        "INSERT INTO ns_food (food_id, ns_id, id_kind) VALUES (randomblob(16), '', 1)",
        "INSERT INTO ns_food (food_id, ns_id, id_kind) VALUES (randomblob(16), printf('%.1025c', 'a'), 1)",
        "INSERT INTO ns_food (food_id, ns_id, id_kind, identifier) VALUES (randomblob(16), 'id-a', 1, printf('%.1025c', 'a'))",
        "INSERT INTO ns_food (food_id, ns_id, id_kind, app) VALUES (randomblob(16), 'id-b', 1, printf('%.1025c', 'a'))",
        "INSERT INTO ns_food (food_id, ns_id, id_kind, subject) VALUES (randomblob(16), 'id-c', 1, printf('%.257c', 'a'))",
        "INSERT INTO ns_food (food_id, ns_id, id_kind) VALUES (randomblob(16), 'not-hex', 0)",
        "INSERT INTO ns_food (food_id, ns_id, id_kind, extra) VALUES (randomblob(16), 'id-d', 1, jsonb('[]'))",
        "INSERT INTO ns_food (food_id, ns_id, id_kind, date_at) VALUES (randomblob(16), 'id-e', 1, 253402207201000)",
    ];
    for sql in cases {
        let core_id = ids.next_id();
        sqlx::query("INSERT INTO food (id, occurred_at) VALUES (?1, ?2)")
            .bind(core_id.as_bytes().to_vec())
            .bind(T)
            .execute(&db.pool)
            .await
            .expect("parent");
        let bound = sql.replace("randomblob(16)", "?1");
        let err = sqlx::query(sqlx::AssertSqlSafe(bound))
            .bind(core_id.as_bytes().to_vec())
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

/// Identifying lookup reads the seven extra JSON paths. Typed `app` / `subject` / `modified_by` stay
/// NULL; `identifier` is NULL so `fallback_ns` can load the same row.
#[tokio::test]
async fn identifying_lookup_reads_extra_path_values() {
    let db = open().await;
    let id = ids().next_id();
    sqlx::query("INSERT INTO food (id, occurred_at) VALUES (?1, ?2)")
        .bind(id.as_bytes().to_vec())
        .bind(T)
        .execute(&db.pool)
        .await
        .expect("core row");
    sqlx::query(
        "INSERT INTO ns_food (food_id, ns_id, id_kind, date_at, extra) \
         VALUES (?1, ?2, ?3, ?4, jsonb(?5))",
    )
    .bind(id.as_bytes().to_vec())
    .bind("seed-id")
    .bind(1_i64)
    .bind(T)
    .bind(
        json!({
            "date": T,
            "utcOffset": 120,
            "eventType": "x",
            "device": "synthetic-device",
            "app": 12,
            "subject": 7,
            "modifiedBy": true
        })
        .to_string(),
    )
    .execute(&db.pool)
    .await
    .expect("ns row");
    let mut conn = db.pool.acquire().await.expect("acquire");
    let row = identifying_lookup(&mut conn, "seed-id", "seed-id")
        .await
        .expect("lookup")
        .expect("row");
    assert_eq!(row.date, Some(json!(T)));
    assert_eq!(row.utc_offset, Some(json!(120)));
    assert_eq!(row.event_type, Some(json!("x")));
    assert_eq!(row.device, Some(json!("synthetic-device")));
    assert_eq!(row.extra_app, Some(json!(12)));
    assert_eq!(row.extra_subject, Some(json!(7)));
    assert_eq!(row.extra_modified_by, Some(json!(true)));
    assert_eq!(row.date_at, Some(instant(T)));
    assert_eq!(row.ns_id, string_id("seed-id"));
    let fallback = fallback_ns(&mut conn, &[id]).await.expect("fallback");
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0].food_id, row.food_id);
    assert_eq!(fallback[0].ns_id, row.ns_id);
    assert_eq!(fallback[0].identifier, row.identifier);
    assert_eq!(fallback[0].date_at, row.date_at);
    assert_eq!(fallback[0].app, row.app);
    assert_eq!(fallback[0].subject, row.subject);
    assert_eq!(fallback[0].modified_by, row.modified_by);
    assert_eq!(fallback[0].is_read_only, row.is_read_only);
    assert_eq!(fallback[0].read_only, row.read_only);
    assert_eq!(fallback[0].readonly, row.readonly);
    assert_eq!(fallback[0].date, row.date);
    assert_eq!(fallback[0].utc_offset, row.utc_offset);
    assert_eq!(fallback[0].event_type, row.event_type);
    assert_eq!(fallback[0].device, row.device);
    assert_eq!(fallback[0].extra_app, row.extra_app);
    assert_eq!(fallback[0].extra_subject, row.extra_subject);
    assert_eq!(fallback[0].extra_modified_by, row.extra_modified_by);
    drop(conn);
    db.close().await;
}

/// Get path reads every `ns_food` column through `NsFoodRow`.
#[tokio::test]
async fn find_one_reads_every_ns_column() {
    let db = open().await;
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
    let mut conn = db.pool.acquire().await.expect("acquire");
    let key = ns_id_lookup_key("every-col");
    let row = super::sql::find_one(&mut conn, "every-col", key.as_ref())
        .await
        .expect("find_one")
        .expect("row");
    assert_eq!(row.food_id, id);
    assert_eq!(
        row.ns,
        NsFoodRow {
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
        }
    );
    drop(conn);
    db.close().await;
}

/// KD-63: JSON `null` on extra `app` / `subject` / `modifiedBy` is read back as absent.
#[tokio::test]
async fn identifying_lookup_drops_json_null_on_extra_text_paths() {
    let db = open().await;
    let id = ids().next_id();
    sqlx::query("INSERT INTO food (id, occurred_at) VALUES (?1, ?2)")
        .bind(id.as_bytes().to_vec())
        .bind(T)
        .execute(&db.pool)
        .await
        .expect("core row");
    sqlx::query(
        "INSERT INTO ns_food (food_id, ns_id, id_kind, identifier, extra) \
         VALUES (?1, ?2, ?3, ?4, jsonb(?5))",
    )
    .bind(id.as_bytes().to_vec())
    .bind("seed-id")
    .bind(1_i64)
    .bind("seed-row")
    .bind(r#"{"app":null,"subject":null,"modifiedBy":null}"#)
    .execute(&db.pool)
    .await
    .expect("ns row");
    let mut conn = db.pool.acquire().await.expect("acquire");
    let row = identifying_lookup(&mut conn, "seed-row", "seed-row")
        .await
        .expect("lookup")
        .expect("row");
    assert_eq!(row.extra_app, None);
    assert_eq!(row.extra_subject, None);
    assert_eq!(row.extra_modified_by, None);
    drop(conn);
    db.close().await;
}

/// JSON `null` on extra `date` / `utcOffset` / `eventType` / `device` stays `Some(Null)`.
#[tokio::test]
async fn identifying_lookup_keeps_json_null_on_plain_extra_paths() {
    let db = open().await;
    let id = ids().next_id();
    sqlx::query("INSERT INTO food (id, occurred_at) VALUES (?1, ?2)")
        .bind(id.as_bytes().to_vec())
        .bind(T)
        .execute(&db.pool)
        .await
        .expect("core row");
    sqlx::query(
        "INSERT INTO ns_food (food_id, ns_id, id_kind, identifier, extra) \
         VALUES (?1, ?2, ?3, ?4, jsonb(?5))",
    )
    .bind(id.as_bytes().to_vec())
    .bind("seed-id")
    .bind(1_i64)
    .bind("seed-row")
    .bind(r#"{"date":null,"utcOffset":null,"eventType":null,"device":null}"#)
    .execute(&db.pool)
    .await
    .expect("ns row");
    let mut conn = db.pool.acquire().await.expect("acquire");
    let row = identifying_lookup(&mut conn, "seed-row", "seed-row")
        .await
        .expect("lookup")
        .expect("row");
    assert_eq!(row.date, Some(Value::Null));
    assert_eq!(row.utc_offset, Some(Value::Null));
    assert_eq!(row.event_type, Some(Value::Null));
    assert_eq!(row.device, Some(Value::Null));
    drop(conn);
    db.close().await;
}

/// KD-97: a food whose unknown fields held `token` / `secret` is stored and read back without them; other
/// unknown fields are kept.
#[tokio::test]
async fn credentials_sent_as_fields_are_not_stored() {
    let db = open().await;
    let id = ids().next_id();
    let sent = FoodDoc {
        extra: extra_of(
            json!({"token": "tok-canary-537", "foodGroup": "synthetic", "secret": "sec-canary-537"}),
        ),
        ..doc(T)
    };
    insert_committed(&db.pool, id, object_id(HEX), &sent).await;
    let stored: Option<String> = sqlx::query_scalar("SELECT json(extra) FROM ns_food")
        .fetch_one(&db.pool)
        .await
        .expect("extra");
    assert_eq!(stored.as_deref(), Some(r#"{"foodGroup":"synthetic"}"#));
    let mut conn = db.pool.acquire().await.expect("acquire");
    let read = find_one(&mut conn, HEX).await.expect("find").expect("row");
    assert_eq!(read.extra, Some(json!({"foodGroup": "synthetic"})));
}
