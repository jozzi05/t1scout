//! v3 treatments POST dedup lookup tests (#127 / 127.6). Synthetic ids only.

use std::sync::Arc;

use serde_json::{Value, json};
use sqlx::{Row, SqlitePool};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::glucose::GlucoseUnit;
use t1scout_core::id::{CoreId, IdSource, ids_json};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

use super::sql::{FALLBACK_NS_SQL, IDENTIFYING_LOOKUP_SQL, identifying_lookup};
use super::v1::prepare_v1_treatments_post_sync;
use super::*;
use crate::ids::NsIdSource;
use crate::pipeline::field::V1WriteCtx;

const T: i64 = 1_768_464_000_000;
const HEX: &str = "65a4f00000000000000000aa";
const HEX_UPPER: &str = "65A4F00000000000000000AA";
const PLAN_ROWS: i64 = 2_000;
const MEAL: &str = "Meal Bolus";

fn at(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant in range")
}

fn tid(n: u8) -> [u8; 16] {
    let mut bytes = [0_u8; 16];
    bytes[15] = n;
    bytes
}

fn core_of(bytes: [u8; 16]) -> CoreId {
    CoreId::from_bytes(bytes)
}

struct Fx {
    db: TestDb,
    store: TreatmentsStore,
}

async fn open_fx() -> Fx {
    let db = test_db::open().await;
    let store = TreatmentsStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(T + 1000)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    Fx { db, store }
}

impl Fx {
    fn pool(&self) -> &SqlitePool {
        &self.db.pool
    }

    async fn ident(&self, identifier: &str) -> Option<NsTreatment> {
        self.store
            .get_by_identifier(identifier)
            .await
            .expect("get_by_identifier")
    }

    async fn soft_mark(&self, id: [u8; 16], at: i64) {
        sqlx::query("UPDATE treatments SET deleted_at = ?1 WHERE id = ?2")
            .bind(at)
            .bind(id.to_vec())
            .execute(self.pool())
            .await
            .expect("soft delete");
    }
}

async fn seed(
    pool: &SqlitePool,
    id: [u8; 16],
    ns_id: &str,
    kind: i64,
    identifier: Option<&str>,
    occurred_at: i64,
    event_type: Option<&str>,
) {
    sqlx::query("INSERT INTO treatments (id, occurred_at, event_type) VALUES (?1, ?2, ?3)")
        .bind(id.to_vec())
        .bind(occurred_at)
        .bind(event_type)
        .execute(pool)
        .await
        .expect("core row");
    sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, identifier) VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(id.to_vec())
    .bind(ns_id)
    .bind(kind)
    .bind(identifier)
    .execute(pool)
    .await
    .expect("ns row");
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

fn assert_identifying_plan(plan: &str) {
    assert!(plan.contains("ns_treatments_identifier"), "{plan}");
    assert!(plan.contains("ns_treatments_ns_id"), "{plan}");
    assert!(
        plan.lines()
            .all(|line| !line.starts_with("SCAN ns_treatments")),
        "{plan}"
    );
}

fn assert_fallback_plan(plan: &str) {
    assert!(
        plan.lines().any(|line| {
            line.starts_with(
                "SEARCH ns_treatments USING INDEX sqlite_autoindex_ns_treatments_1 (treatment_id=?)",
            ) || line.starts_with(
                "SEARCH ns_treatments USING COVERING INDEX sqlite_autoindex_ns_treatments_1 (treatment_id=?)",
            )
        }),
        "{plan}"
    );
    assert!(
        plan.lines()
            .all(|line| !line.starts_with("SCAN ns_treatments")),
        "{plan}"
    );
}

async fn seed_plan(pool: &SqlitePool, identifiers: PlanIdents) {
    sqlx::query(
        "INSERT INTO treatments (id, occurred_at)
         WITH RECURSIVE seq(i) AS (
           SELECT 1
           UNION ALL
           SELECT i + 1 FROM seq WHERE i < ?1
         )
         SELECT unhex(printf('%032x', i)), ?2 FROM seq",
    )
    .bind(PLAN_ROWS)
    .bind(T)
    .execute(pool)
    .await
    .expect("seed treatments");
    let ident_sql = match identifiers {
        PlanIdents::AllSet => "printf('k%d', i)",
        PlanIdents::HalfNull => "CASE WHEN i % 2 = 0 THEN printf('k%d', i) ELSE NULL END",
        PlanIdents::AllNull => "NULL",
    };
    let sql = format!(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, identifier)
         WITH RECURSIVE seq(i) AS (
           SELECT 1
           UNION ALL
           SELECT i + 1 FROM seq WHERE i < ?1
         )
         SELECT unhex(printf('%032x', i)), printf('id-%d', i), 1, {ident_sql} FROM seq"
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(PLAN_ROWS)
        .execute(pool)
        .await
        .expect("seed ns_treatments");
}

#[derive(Clone, Copy)]
enum PlanIdents {
    AllSet,
    HalfNull,
    AllNull,
}

/// v3-doc-004 (a) beats (b) and (c): identifier hit wins even when an identifier-less `_id` match
/// and a fallback row have larger `ns_id`.
#[tokio::test]
async fn v3_doc_004_a_identifier_hit_beats_b_and_c() {
    let fx = open_fx().await;
    seed(fx.pool(), tid(1), "0", 1, Some("P"), T, Some(MEAL)).await;
    seed(fx.pool(), tid(2), "P", 1, None, T, Some(MEAL)).await;
    seed(fx.pool(), tid(3), "z", 1, None, T, Some(MEAL)).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let hit = find_dedup_target(&mut conn, "P", Some((at(T), MEAL)))
        .await
        .expect("dedup")
        .expect("hit");
    assert_eq!(hit.ns.treatment_id, core_of(tid(1)));
    assert_eq!(hit.ns.ns_id.as_str(), "0");
    drop(conn);
    fx.db.close().await;
}

/// v3-doc-004 (a). Duplicate identifiers: larger `ns_id` wins.
#[tokio::test]
async fn v3_doc_004_a_picks_largest_ns_id_among_duplicate_identifiers() {
    let fx = open_fx().await;
    seed(
        fx.pool(),
        tid(1),
        "aaaaaaaaaaaaaaaaaaaaaaa1",
        1,
        Some("same-ident"),
        T,
        Some(MEAL),
    )
    .await;
    seed(
        fx.pool(),
        tid(2),
        "aaaaaaaaaaaaaaaaaaaaaaa2",
        1,
        Some("same-ident"),
        T,
        Some(MEAL),
    )
    .await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let hit = find_dedup_target(&mut conn, "same-ident", None)
        .await
        .expect("dedup")
        .expect("hit");
    assert_eq!(hit.ns.treatment_id, core_of(tid(2)));
    assert_eq!(hit.ns.ns_id.as_str(), "aaaaaaaaaaaaaaaaaaaaaaa2");
    drop(conn);
    fx.db.close().await;
}

/// v3-doc-004 (b). Identifier-less row whose `_id` equals the posted identifier: 24-hex either
/// case; other strings exactly.
#[tokio::test]
async fn v3_doc_004_b_matches_identifier_less_row_by_id() {
    let fx = open_fx().await;
    seed(fx.pool(), tid(1), HEX, 0, None, T, Some(MEAL)).await;
    seed(fx.pool(), tid(2), "custom-id", 1, None, T, Some(MEAL)).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let lower = find_dedup_target(&mut conn, HEX, None)
        .await
        .expect("lower")
        .expect("hit");
    let upper = find_dedup_target(&mut conn, HEX_UPPER, None)
        .await
        .expect("upper")
        .expect("hit");
    assert_eq!(lower.ns.treatment_id, core_of(tid(1)));
    assert_eq!(upper.ns.treatment_id, core_of(tid(1)));
    let exact = find_dedup_target(&mut conn, "custom-id", None)
        .await
        .expect("exact")
        .expect("hit");
    assert_eq!(exact.ns.treatment_id, core_of(tid(2)));
    assert!(
        find_dedup_target(&mut conn, "CUSTOM-ID", None)
            .await
            .expect("case")
            .is_none()
    );
    drop(conn);
    fx.db.close().await;
}

/// v3-doc-004 (b). Stored identifier `"X"`, `_id` = posted: identifying lookup does not match.
/// `get_by_identifier` still finds the row.
#[tokio::test]
async fn v3_doc_004_b_skips_row_with_other_identifier() {
    let fx = open_fx().await;
    seed(fx.pool(), tid(1), "path-x", 1, Some("X"), T, Some(MEAL)).await;
    let one = fx.ident("path-x").await;
    assert_eq!(one.map(|r| r.core.id), Some(core_of(tid(1))));
    let mut conn = fx.pool().acquire().await.expect("acquire");
    assert!(
        find_dedup_target(&mut conn, "path-x", None)
            .await
            .expect("dedup")
            .is_none()
    );
    drop(conn);
    fx.db.close().await;
}

/// v3-common-051. Stored identifier `""` is present: neither (b) nor (c) matches it.
#[tokio::test]
async fn v3_common_051_empty_stored_identifier_is_present() {
    let fx = open_fx().await;
    seed(fx.pool(), tid(1), "path-x", 1, Some(""), T, Some(MEAL)).await;
    let one = fx.ident("path-x").await;
    assert_eq!(one.map(|r| r.core.id), Some(core_of(tid(1))));
    let mut conn = fx.pool().acquire().await.expect("acquire");
    assert!(
        find_dedup_target(&mut conn, "path-x", None)
            .await
            .expect("dedup b")
            .is_none()
    );
    assert!(
        find_dedup_target(&mut conn, "posted-new", Some((at(T), MEAL)))
            .await
            .expect("dedup c")
            .is_none()
    );
    drop(conn);
    fx.db.close().await;
}

/// v3-doc-004 (c). Identifier-less rows with the same instant and eventType; larger `ns_id` wins.
#[tokio::test]
async fn v3_doc_004_c_matches_identifier_less_same_instant_and_event_type() {
    let fx = open_fx().await;
    seed(fx.pool(), tid(1), "fallback-a", 1, None, T, Some(MEAL)).await;
    seed(fx.pool(), tid(2), "fallback-b", 1, None, T, Some(MEAL)).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let hit = find_dedup_target(&mut conn, "posted-new", Some((at(T), MEAL)))
        .await
        .expect("fallback")
        .expect("hit");
    assert_eq!(hit.ns.ns_id.as_str(), "fallback-b");
    drop(conn);
    fx.db.close().await;
}

/// v3-doc-004 (c) misses: stored identifier set; other eventType; case-only difference; stored
/// eventType NULL vs posted `Some(..)`; `fallback = None` runs no fallback lookup.
#[tokio::test]
async fn v3_doc_004_c_misses() {
    let fx = open_fx().await;
    seed(
        fx.pool(),
        tid(1),
        "identified-row",
        1,
        Some("has-ident"),
        T,
        Some(MEAL),
    )
    .await;
    seed(
        fx.pool(),
        tid(2),
        "other-type",
        1,
        None,
        T + 9,
        Some("Note"),
    )
    .await;
    seed(
        fx.pool(),
        tid(3),
        "case-row",
        1,
        None,
        T + 11,
        Some("meal bolus"),
    )
    .await;
    seed(fx.pool(), tid(4), "null-type", 1, None, T + 13, None).await;
    seed(
        fx.pool(),
        tid(5),
        "fallback-only",
        1,
        None,
        T + 15,
        Some(MEAL),
    )
    .await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    assert!(
        find_dedup_target(&mut conn, "other-post", Some((at(T), MEAL)))
            .await
            .expect("identified not fallback")
            .is_none()
    );
    assert!(
        find_dedup_target(&mut conn, "still-new", Some((at(T + 9), MEAL)))
            .await
            .expect("different eventType")
            .is_none()
    );
    assert!(
        find_dedup_target(&mut conn, "case-post", Some((at(T + 11), MEAL)))
            .await
            .expect("case-only")
            .is_none()
    );
    assert!(
        find_dedup_target(&mut conn, "null-post", Some((at(T + 13), MEAL)))
            .await
            .expect("stored NULL eventType")
            .is_none()
    );
    let control = find_dedup_target(&mut conn, "fallback-post", Some((at(T + 15), MEAL)))
        .await
        .expect("positive control")
        .expect("same instant and eventType hits");
    assert_eq!(control.ns.treatment_id, core_of(tid(5)));
    assert!(
        find_dedup_target(&mut conn, "posted-new", None)
            .await
            .expect("no fallback")
            .is_none()
    );
    drop(conn);
    fx.db.close().await;
}

/// v3-doc-004 (c) / KD-79 vs KD-26. Amounts and client ids on the stored row do not affect the
/// fallback match: (instant, eventType) alone is enough.
#[tokio::test]
async fn v3_doc_004_c_ignores_amounts_and_client_ids() {
    let fx = open_fx().await;
    sqlx::query(
        "INSERT INTO treatments (id, occurred_at, event_type, insulin, carbs) VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(tid(1).to_vec())
    .bind(T)
    .bind(MEAL)
    .bind(1.5)
    .bind(30.0)
    .execute(fx.pool())
    .await
    .expect("core row");
    sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, identifier, client_uuid, nsclient_id, sync_identifier) \
         VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6)",
    )
    .bind(tid(1).to_vec())
    .bind("amount-row")
    .bind(1_i64)
    .bind("uuid-stored")
    .bind("nsclient-stored")
    .bind("sync-stored")
    .execute(fx.pool())
    .await
    .expect("ns row");
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let hit = find_dedup_target(&mut conn, "posted-new", Some((at(T), MEAL)))
        .await
        .expect("dedup")
        .expect("hit");
    assert_eq!(hit.ns.treatment_id, core_of(tid(1)));
    drop(conn);
    fx.db.close().await;
}

/// v3-doc-005 / KD-79. v1 write with an offset spelling of instant T; posted fallback at T matches.
#[tokio::test]
async fn v3_doc_005_kd79_matches_v1_row_with_other_spelling() {
    let fx = open_fx().await;
    let docs = prepare_v1_treatments_post_sync(
        br#"{"created_at":"2026-01-15T10:00:00+02:00","eventType":"Meal Bolus"}"#,
        V1WriteCtx {
            now: at(T + 1000),
            site_units: Some(GlucoseUnit::MgDl),
        },
    )
    .expect("v1 parse");
    assert_eq!(docs[0].created_at, at(T));
    let written = fx
        .store
        .write_v1(t1scout_core::audit::test_audit_context(), docs)
        .await
        .expect("write_v1");
    assert_eq!(written.len(), 1);
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let hit = find_dedup_target(&mut conn, "posted-spelling", Some((at(T), MEAL)))
        .await
        .expect("dedup")
        .expect("hit");
    assert_eq!(hit.core.id, written[0].row);
    assert_eq!(hit.core.values.occurred_at, at(T));
    drop(conn);
    fx.db.close().await;
}

/// v3-doc-004 (b)+(c) winner in v3-common-051 order: ObjectId before string, then larger `ns_id`.
#[tokio::test]
async fn v3_doc_004_b_and_c_winner_in_051_order() {
    let fx = open_fx().await;
    seed(fx.pool(), tid(1), "posted-x", 1, None, T, Some(MEAL)).await;
    seed(fx.pool(), tid(2), HEX, 0, None, T, Some(MEAL)).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let hit = find_dedup_target(&mut conn, "posted-x", Some((at(T), MEAL)))
        .await
        .expect("b string vs c object")
        .expect("hit");
    assert_eq!(hit.ns.treatment_id, core_of(tid(2)));
    drop(conn);
    fx.db.close().await;

    let fx = open_fx().await;
    seed(fx.pool(), tid(1), HEX, 0, None, T, Some(MEAL)).await;
    seed(fx.pool(), tid(2), "zzzz", 1, None, T, Some(MEAL)).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let hit = find_dedup_target(&mut conn, HEX, Some((at(T), MEAL)))
        .await
        .expect("b object vs c string")
        .expect("hit");
    assert_eq!(hit.ns.treatment_id, core_of(tid(1)));
    drop(conn);
    fx.db.close().await;

    let fx = open_fx().await;
    seed(fx.pool(), tid(1), "posted-x", 1, None, T, Some(MEAL)).await;
    seed(fx.pool(), tid(2), "posted-z", 1, None, T, Some(MEAL)).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let hit = find_dedup_target(&mut conn, "posted-x", Some((at(T), MEAL)))
        .await
        .expect("larger ns_id")
        .expect("hit");
    assert_eq!(hit.ns.treatment_id, core_of(tid(2)));
    drop(conn);
    fx.db.close().await;
}

/// Soft-deleted rows are valid (a) and (c) targets.
#[tokio::test]
async fn v3_doc_004_soft_deleted_row_is_target() {
    let fx = open_fx().await;
    seed(
        fx.pool(),
        tid(1),
        "soft-a",
        1,
        Some("soft-ident"),
        T,
        Some(MEAL),
    )
    .await;
    fx.soft_mark(tid(1), T + 1500).await;
    seed(fx.pool(), tid(2), "soft-c", 1, None, T + 20, Some(MEAL)).await;
    fx.soft_mark(tid(2), T + 1600).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let a = find_dedup_target(&mut conn, "soft-ident", None)
        .await
        .expect("a")
        .expect("hit");
    assert_eq!(a.ns.treatment_id, core_of(tid(1)));
    assert_eq!(a.core.deleted_at, Some(EpochMillis::new(T + 1500)));
    let c = find_dedup_target(&mut conn, "posted-new", Some((at(T + 20), MEAL)))
        .await
        .expect("c")
        .expect("hit");
    assert_eq!(c.ns.treatment_id, core_of(tid(2)));
    assert_eq!(c.core.deleted_at, Some(EpochMillis::new(T + 1600)));
    drop(conn);
    fx.db.close().await;
}

/// Empty posted identifier → `Ok(None)` with no SQL: `ns_treatments` is dropped, so any statement
/// would error.
#[tokio::test]
async fn v3_doc_004_empty_identifier_runs_no_sql() {
    let fx = open_fx().await;
    seed(fx.pool(), tid(1), "kept", 1, None, T, Some(MEAL)).await;
    sqlx::query("DROP TABLE ns_treatments")
        .execute(fx.pool())
        .await
        .expect("drop ns_treatments");
    let mut conn = fx.pool().acquire().await.expect("acquire");
    assert!(
        find_dedup_target(&mut conn, "", None)
            .await
            .expect("empty identifier")
            .is_none()
    );
    assert!(find_dedup_target(&mut conn, "kept", None).await.is_err());
    drop(conn);
    fx.db.close().await;
}

/// Identifying lookup carries the immutable fields: `date_at`, core `occurred_at` /
/// `utc_offset_min` / `event_type`, `extra` `device`, and KD-63 `extra_subject` /
/// `extra_modified_by` when those columns are NULL. Whole `extra` is not loaded.
#[tokio::test]
async fn dedup_target_carries_immutable_fields() {
    let fx = open_fx().await;
    sqlx::query(
        "INSERT INTO treatments (id, occurred_at, utc_offset_min, event_type) VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(tid(1).to_vec())
    .bind(T)
    .bind(120_i64)
    .bind(MEAL)
    .execute(fx.pool())
    .await
    .expect("core row");
    sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, identifier, date_at, extra) \
         VALUES (?1, ?2, ?3, ?4, ?5, jsonb(?6))",
    )
    .bind(tid(1).to_vec())
    .bind("extra-id")
    .bind(1_i64)
    .bind("extra-row")
    .bind(T)
    .bind(
        json!({
            "device": "synthetic-device",
            "app": 12,
            "subject": 7,
            "modifiedBy": true,
            "date": 1_768_464_000_000_i64,
            "notes": "not-selected"
        })
        .to_string(),
    )
    .execute(fx.pool())
    .await
    .expect("ns row");
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let hit = find_dedup_target(&mut conn, "extra-row", None)
        .await
        .expect("dedup")
        .expect("hit");
    assert_eq!(hit.ns.date_at, Some(EpochMillis::new(T)));
    assert_eq!(hit.core.values.occurred_at, at(T));
    assert_eq!(
        hit.core.values.utc_offset,
        Some(UtcOffsetMinutes::new(120).expect("offset"))
    );
    assert_eq!(
        hit.core
            .values
            .event_type
            .as_ref()
            .map(t1scout_core::text::BoundedText::as_str),
        Some(MEAL)
    );
    assert_eq!(hit.ns.device, Some(json!("synthetic-device")));
    assert_eq!(hit.ns.app, None);
    assert_eq!(hit.ns.extra_app, Some(json!(12)));
    assert_eq!(hit.ns.subject, None);
    assert_eq!(hit.ns.extra_subject, Some(json!(7)));
    assert_eq!(hit.ns.modified_by, None);
    assert_eq!(hit.ns.extra_modified_by, Some(json!(true)));
    assert_eq!(hit.ns.date, Some(json!(1_768_464_000_000_i64)));
    drop(conn);
    fx.db.close().await;
}

async fn explain_identifying_fixture(identifiers: PlanIdents, label: &str) {
    let fx = open_fx().await;
    seed_plan(fx.pool(), identifiers).await;
    let identifying = query_plan_binds(fx.pool(), IDENTIFYING_LOOKUP_SQL, &["k1", "k1"]).await;
    eprintln!("EXPLAIN IDENTIFYING_LOOKUP_SQL {label} without ANALYZE:\n{identifying}");
    assert_identifying_plan(&identifying);

    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    for i in 0..3 {
        let identifying = query_plan_binds(fx.pool(), IDENTIFYING_LOOKUP_SQL, &["k1", "k1"]).await;
        eprintln!("EXPLAIN IDENTIFYING_LOOKUP_SQL {label} ANALYZE {i}:\n{identifying}");
        assert_identifying_plan(&identifying);
    }
    fx.db.close().await;
}

/// EXPLAIN of the production identifying and fallback constants. ≥ 2 000 rows. Identifying lookup
/// on all-set and half-NULL fixtures, each without and with ANALYZE. Fallback on all-NULL
/// identifiers. SEARCH via `ns_treatments_identifier` / `ns_treatments_ns_id` /
/// `sqlite_autoindex_ns_treatments_1`; no SCAN ns_treatments.
#[tokio::test]
async fn explain_identifying_and_fallback_lookups() {
    explain_identifying_fixture(PlanIdents::AllSet, "all identifiers set").await;
    explain_identifying_fixture(PlanIdents::HalfNull, "half NULL identifiers").await;

    let fx = open_fx().await;
    seed_plan(fx.pool(), PlanIdents::AllNull).await;
    let ids: Vec<CoreId> = (1..=PLAN_ROWS)
        .map(|i| {
            let mut bytes = [0_u8; 16];
            bytes[8..].copy_from_slice(&i.cast_unsigned().to_be_bytes());
            CoreId::from_bytes(bytes)
        })
        .collect();
    let json = ids_json(&ids);
    let plan = query_plan_binds(fx.pool(), FALLBACK_NS_SQL, &[&json]).await;
    eprintln!("EXPLAIN FALLBACK_NS_SQL without ANALYZE:\n{plan}");
    assert_fallback_plan(&plan);

    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    let analyzed = query_plan_binds(fx.pool(), FALLBACK_NS_SQL, &[&json]).await;
    eprintln!("EXPLAIN FALLBACK_NS_SQL with ANALYZE:\n{analyzed}");
    assert_fallback_plan(&analyzed);
    fx.db.close().await;
}

/// KD-63: JSON `null` on extra `app` / `subject` / `modifiedBy` is read back as absent.
#[tokio::test]
async fn identifying_lookup_drops_json_null_on_extra_text_paths() {
    let fx = open_fx().await;
    sqlx::query("INSERT INTO treatments (id, occurred_at) VALUES (?1, ?2)")
        .bind(tid(1).to_vec())
        .bind(T)
        .execute(fx.pool())
        .await
        .expect("core row");
    sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, identifier, extra) \
         VALUES (?1, ?2, ?3, ?4, jsonb(?5))",
    )
    .bind(tid(1).to_vec())
    .bind("seed-id")
    .bind(1_i64)
    .bind("seed-row")
    .bind(r#"{"app":null,"subject":null,"modifiedBy":null}"#)
    .execute(fx.pool())
    .await
    .expect("ns row");
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let row = identifying_lookup(&mut conn, "seed-row", "seed-row")
        .await
        .expect("lookup")
        .expect("row");
    assert_eq!(row.extra_app, None);
    assert_eq!(row.extra_subject, None);
    assert_eq!(row.extra_modified_by, None);
    drop(conn);
    fx.db.close().await;
}

/// JSON `null` on extra `date` / `utcOffset` / `eventType` / `device` stays `Some(Null)`.
#[tokio::test]
async fn identifying_lookup_keeps_json_null_on_plain_extra_paths() {
    let fx = open_fx().await;
    sqlx::query("INSERT INTO treatments (id, occurred_at) VALUES (?1, ?2)")
        .bind(tid(1).to_vec())
        .bind(T)
        .execute(fx.pool())
        .await
        .expect("core row");
    sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, identifier, extra) \
         VALUES (?1, ?2, ?3, ?4, jsonb(?5))",
    )
    .bind(tid(1).to_vec())
    .bind("seed-id")
    .bind(1_i64)
    .bind("seed-row")
    .bind(r#"{"date":null,"utcOffset":null,"eventType":null,"device":null}"#)
    .execute(fx.pool())
    .await
    .expect("ns row");
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let row = identifying_lookup(&mut conn, "seed-row", "seed-row")
        .await
        .expect("lookup")
        .expect("row");
    assert_eq!(row.date, Some(Value::Null));
    assert_eq!(row.utc_offset, Some(Value::Null));
    assert_eq!(row.event_type, Some(Value::Null));
    assert_eq!(row.device, Some(Value::Null));
    drop(conn);
    fx.db.close().await;
}
