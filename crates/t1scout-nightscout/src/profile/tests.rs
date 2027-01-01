//! Nightscout profile store tests (#129). One behaviour per test. Synthetic ids and payloads only.

use bson::oid::ObjectId;
use serde_json::json;
use sqlx::SqlitePool;
use std::sync::Arc;

use t1scout_core::change_feed::{ChangeFeed, Collection, Op};
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::db::WriteTx;
use t1scout_core::glucose::GlucoseUnit;
use t1scout_core::id::{CoreId, IdSource, ids_json};
use t1scout_core::profile::{
    self as core, MAX_WRITE_PROFILES, ProfileSchedules, ProfileStore, ProfileValues, ProfileWrite,
    SchedulePoint, SecondOfDay, Validity,
};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis};

use super::sql::{
    FIND_BY_MATCH_SQL, build_load_query, build_lookup_query, build_schedule_load_query,
    build_store_load_query, build_tie_rank_query, insert_rows_per_chunk, keys_json,
    schedule_rows_per_chunk, store_rows_per_chunk,
};
use super::*;
use crate::doc::NsId;
use crate::ids::NsIdSource;
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};

pub(super) const T: i64 = 1_768_464_000_000;
const DAY_MS: i64 = 86_400_000;
pub(super) const AAAA: &str = "aaaaaaaaaaaaaaaaaaaaaaaa";
pub(super) const BBBB: &str = "bbbbbbbbbbbbbbbbbbbbbbbb";
pub(super) const CCCC: &str = "cccccccccccccccccccccccc";
const AAAA_UPPER: &str = "AAAAAAAAAAAAAAAAAAAAAAAA";

pub(super) fn instant(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant in range")
}

fn txt<const MAX: usize>(s: &str) -> BoundedText<MAX> {
    BoundedText::new(s.to_owned()).expect("short text")
}

pub(super) fn oid(hex: &str) -> NsId {
    NsId::object(ObjectId::parse_str(hex).expect("24 hex"))
}

fn extra_empty() -> Extra {
    Extra::check(
        serde_json::Map::new(),
        "",
        &mut ExtraBudget::new(&EXTRA_LIMITS),
    )
    .expect("empty")
}

pub(super) fn extra_json(value: serde_json::Value) -> Extra {
    let serde_json::Value::Object(map) = value else {
        panic!("not an object")
    };
    Extra::check(map, "", &mut ExtraBudget::new(&EXTRA_LIMITS)).expect("within caps")
}

pub(super) fn values(valid_from: Option<i64>, units: GlucoseUnit) -> ProfileValues {
    ProfileValues {
        recorded_at: instant(T),
        valid_from: valid_from.map(instant),
        default_store: Some(txt("Synthetic")),
        units,
        stores: Vec::new(),
    }
}

pub(super) fn write_with(ns_id: Option<NsId>, valid_from: Option<i64>) -> NsProfileWrite {
    NsProfileWrite {
        recorded_at: instant(T),
        valid_from: valid_from.map(instant),
        default_store: Some(txt("Synthetic")),
        units: GlucoseUnit::MmolL,
        stores: Vec::new(),
        validity: Validity::Valid,
        ns_id,
        identifier: None,
        subject: None,
        modified_by: None,
        app: None,
        is_read_only: None,
        read_only: None,
        readonly: None,
        units_text: None,
        extra: extra_empty(),
    }
}

fn empty_store(name: &str) -> NsStorePart {
    NsStorePart::from_core(ProfileStore {
        name: txt(name),
        units: GlucoseUnit::MmolL,
        dia: None,
        carbs_hr: None,
        delay: None,
        timezone: None,
        schedules: ProfileSchedules::default(),
    })
}

fn basal_point(seconds: u32, value: f64) -> SchedulePoint {
    SchedulePoint {
        seconds: SecondOfDay::new(seconds).expect("seconds"),
        value: t1scout_core::number::FiniteF64::try_from(value).expect("finite"),
    }
}

pub(super) struct Fx {
    pub(super) db: TestDb,
    pub(super) store: NsProfileStore,
    clock: Clock,
    feed: ChangeFeed,
}

pub(super) async fn fx() -> Fx {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T));
    let feed = ChangeFeed::new();
    let store = NsProfileStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        feed.clone(),
    );
    Fx {
        db,
        store,
        clock,
        feed,
    }
}

impl Fx {
    pub(super) fn pool(&self) -> &SqlitePool {
        &self.db.pool
    }

    async fn write(
        &self,
        now: i64,
        writes: Vec<NsProfileWrite>,
    ) -> Result<Vec<NsProfileWritten>, NsProfileError> {
        self.clock.set(EpochMillis::new(now));
        self.store
            .write(t1scout_core::audit::test_audit_context(), writes)
            .await
    }

    pub(super) async fn ok(&self, now: i64, writes: Vec<NsProfileWrite>) -> Vec<NsProfileWritten> {
        self.write(now, writes).await.expect("write")
    }

    pub(super) async fn close(self) {
        self.db.close().await;
    }
}

async fn last(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT last FROM change_clock")
        .fetch_one(pool)
        .await
        .expect("clock")
}

pub(super) async fn count(pool: &SqlitePool, table: &'static str) -> i64 {
    let sql = match table {
        "profile" => "SELECT count(*) FROM profile",
        "ns_profile" => "SELECT count(*) FROM ns_profile",
        "ns_profile_store" => "SELECT count(*) FROM ns_profile_store",
        "ns_profile_schedule" => "SELECT count(*) FROM ns_profile_schedule",
        "profile_store" => "SELECT count(*) FROM profile_store",
        "profile_schedule" => "SELECT count(*) FROM profile_schedule",
        _ => panic!("table"),
    };
    sqlx::query_scalar(sql)
        .fetch_one(pool)
        .await
        .expect("count")
}

async fn ns_current(fx: &Fx) -> Option<NsProfile> {
    fx.store.current().await.expect("ns current")
}

async fn core_current(pool: &SqlitePool) -> Option<t1scout_core::profile::Profile> {
    let mut conn = pool.acquire().await.expect("acquire");
    core::current(&mut conn).await.expect("core current")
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

fn json_eq(got: Option<&str>, expected: serde_json::Value) {
    let text = got.expect("extra");
    let parsed: serde_json::Value = serde_json::from_str(text).expect("json");
    assert_eq!(parsed, expected);
}

#[tokio::test]
async fn c1_duplicate_id_across_calls() {
    let fx = fx().await;
    fx.ok(T, vec![write_with(Some(oid(AAAA)), Some(T))]).await;
    let err = fx
        .write(T + 1, vec![write_with(Some(oid(AAAA)), Some(T))])
        .await
        .expect_err("duplicate");
    assert!(matches!(err, NsProfileError::DuplicateId), "{err:?}");
    assert_eq!(count(fx.pool(), "profile").await, 1);
    assert_eq!(count(fx.pool(), "ns_profile").await, 1);
    assert_eq!(last(fx.pool()).await, T);
    let id: CoreId = sqlx::query_scalar("SELECT id FROM profile")
        .fetch_one(fx.pool())
        .await
        .expect("id");
    let stored = fx.store.get_many(&[id]).await.expect("get");
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].ns_id.as_str(), AAAA);
    assert_eq!(stored[0].core.modified_at, Some(EpochMillis::new(T)));
    fx.close().await;
}

#[tokio::test]
async fn c2_same_batch_duplicate_id() {
    let fx = fx().await;
    let err = fx
        .write(
            T,
            vec![
                write_with(Some(oid(AAAA)), Some(T)),
                write_with(Some(oid(AAAA)), Some(T)),
            ],
        )
        .await
        .expect_err("duplicate");
    assert!(matches!(err, NsProfileError::DuplicateId), "{err:?}");
    assert_eq!(count(fx.pool(), "profile").await, 0);
    assert_eq!(count(fx.pool(), "ns_profile").await, 0);
    assert_eq!(last(fx.pool()).await, 0);
    fx.close().await;
}

#[tokio::test]
async fn c3_soft_deleted_id_still_collides() {
    let fx = fx().await;
    let mut deleted = write_with(Some(oid(AAAA)), Some(T));
    deleted.validity = Validity::Deleted;
    fx.ok(T, vec![deleted]).await;
    let err = fx
        .write(T + 1, vec![write_with(Some(oid(AAAA)), Some(T))])
        .await
        .expect_err("duplicate");
    assert!(matches!(err, NsProfileError::DuplicateId), "{err:?}");
    assert_eq!(count(fx.pool(), "ns_profile").await, 1);
    fx.close().await;
}

#[tokio::test]
async fn c4_object_id_and_uppercase_hex_are_one_id() {
    let fx = fx().await;
    fx.ok(T, vec![write_with(Some(oid(AAAA)), Some(T))]).await;
    let err = fx
        .write(
            T + 1,
            vec![write_with(
                Some(NsId::text(AAAA_UPPER.to_owned()).expect("text")),
                Some(T),
            )],
        )
        .await
        .expect_err("duplicate");
    assert!(matches!(err, NsProfileError::DuplicateId), "{err:?}");
    fx.close().await;
}

#[tokio::test]
async fn c4b_id_kind_storage() {
    let fx = fx().await;
    fx.ok(
        T,
        vec![
            write_with(Some(oid(BBBB)), Some(T)),
            write_with(
                Some(NsId::text("profile-z".to_owned()).expect("text")),
                Some(T),
            ),
        ],
    )
    .await;
    let rows: Vec<(String, i64)> =
        sqlx::query_as("SELECT ns_id, id_kind FROM ns_profile ORDER BY ns_id")
            .fetch_all(fx.pool())
            .await
            .expect("rows");
    assert_eq!(
        rows,
        vec![(BBBB.to_owned(), 0), ("profile-z".to_owned(), 1)]
    );
    fx.close().await;
}

#[tokio::test]
async fn c5_same_valid_from_larger_object_id_wins() {
    let fx = fx().await;
    fx.ok(
        T,
        vec![
            write_with(Some(oid(BBBB)), Some(T)),
            write_with(Some(oid(CCCC)), Some(T)),
        ],
    )
    .await;
    let current = ns_current(&fx).await.expect("current");
    assert_eq!(current.ns_id.as_str(), CCCC);
    fx.close().await;
}

#[tokio::test]
async fn c5_object_id_beats_string_id() {
    let fx = fx().await;
    fx.ok(
        T,
        vec![
            write_with(
                Some(NsId::text("profile-z".to_owned()).expect("text")),
                Some(T),
            ),
            write_with(Some(oid(AAAA)), Some(T)),
        ],
    )
    .await;
    let current = ns_current(&fx).await.expect("current");
    assert_eq!(current.ns_id.as_str(), AAAA);
    fx.close().await;
}

#[tokio::test]
async fn c5_newer_valid_from_wins() {
    let fx = fx().await;
    fx.ok(
        T,
        vec![
            write_with(Some(oid(CCCC)), Some(T)),
            write_with(Some(oid(AAAA)), Some(T + DAY_MS)),
        ],
    )
    .await;
    let current = ns_current(&fx).await.expect("current");
    assert_eq!(current.ns_id.as_str(), AAAA);
    fx.close().await;
}

#[tokio::test]
async fn c5_all_null_valid_from_larger_object_id_wins() {
    let fx = fx().await;
    fx.ok(
        T,
        vec![
            write_with(Some(oid(BBBB)), None),
            write_with(Some(oid(CCCC)), None),
        ],
    )
    .await;
    let current = ns_current(&fx).await.expect("current");
    assert_eq!(current.ns_id.as_str(), CCCC);
    fx.close().await;
}

#[tokio::test]
async fn c5_null_valid_from_loses_to_timestamp() {
    let fx = fx().await;
    fx.ok(
        T,
        vec![
            write_with(Some(oid(CCCC)), None),
            write_with(Some(oid(AAAA)), Some(T)),
        ],
    )
    .await;
    let current = ns_current(&fx).await.expect("current");
    assert_eq!(current.ns_id.as_str(), AAAA);
    fx.close().await;
}

#[tokio::test]
async fn c6_soft_deleted_newest_skipped() {
    let fx = fx().await;
    let mut newer = write_with(Some(oid(CCCC)), Some(T + DAY_MS));
    newer.validity = Validity::Deleted;
    fx.ok(T, vec![write_with(Some(oid(AAAA)), Some(T)), newer])
        .await;
    let current = ns_current(&fx).await.expect("current");
    assert_eq!(current.ns_id.as_str(), AAAA);
    fx.close().await;
}

#[tokio::test]
async fn c6_all_deleted_is_none() {
    let fx = fx().await;
    let mut deleted = write_with(Some(oid(AAAA)), Some(T));
    deleted.validity = Validity::Deleted;
    fx.ok(T, vec![deleted]).await;
    assert!(ns_current(&fx).await.is_none());
    fx.close().await;
}

#[tokio::test]
async fn c6_empty_table_is_none() {
    let fx = fx().await;
    assert!(ns_current(&fx).await.is_none());
    fx.close().await;
}

#[tokio::test]
async fn c7_profile_extra_round_trip() {
    let fx = fx().await;
    let mut write = write_with(Some(oid(AAAA)), Some(T));
    write.identifier = Some(txt("Synthetic"));
    write.units_text = Some(txt("mmol"));
    write.extra = extra_json(json!({"loopSettings": {"dosingEnabled": true}, "customFlag": 1}));
    let written = fx.ok(T, vec![write]).await;
    let id = written[0].id;
    let got = fx.store.get_many(&[id]).await.expect("get");
    assert_eq!(got.len(), 1);
    json_eq(
        got[0].extra.as_deref(),
        json!({"loopSettings": {"dosingEnabled": true}, "customFlag": 1}),
    );
    assert_eq!(got[0].units_text.as_deref(), Some("mmol"));
    assert_eq!(got[0].identifier.as_deref(), Some("Synthetic"));
    assert_eq!(got[0].core.values.units, GlucoseUnit::MmolL);
    assert_eq!(got[0].core.values.valid_from, Some(instant(T)));
    fx.close().await;
}

#[tokio::test]
async fn c10_core_and_ns_current_disagree_on_tie() {
    let fx = fx().await;
    // cccc first (smaller core id), then bbbb (larger core id). Nightscout `_id` DESC picks cccc; core id DESC
    // picks bbbb.
    fx.ok(T, vec![write_with(Some(oid(CCCC)), Some(T))]).await;
    fx.ok(T + 1, vec![write_with(Some(oid(BBBB)), Some(T))])
        .await;
    let ns = ns_current(&fx).await.expect("ns current");
    let core = core_current(fx.pool()).await.expect("core current");
    assert_eq!(ns.ns_id.as_str(), CCCC);
    let core_ns = fx
        .store
        .get_many(&[core.id])
        .await
        .expect("get core current");
    assert_eq!(core_ns[0].ns_id.as_str(), BBBB);
    assert_ne!(ns.core.id, core.id);
    fx.close().await;
}

#[tokio::test]
async fn c11_units_text_round_trip() {
    let fx = fx().await;
    let mut absent = write_with(Some(oid(AAAA)), Some(T));
    absent.units = GlucoseUnit::MmolL;
    absent.units_text = None;
    let mut mmol = write_with(Some(oid(BBBB)), Some(T));
    mmol.units = GlucoseUnit::MmolL;
    mmol.units_text = Some(txt("mmol"));
    let mut mgdl = write_with(Some(oid(CCCC)), Some(T));
    mgdl.units = GlucoseUnit::MgDl;
    mgdl.units_text = Some(txt("mg/dL"));
    let written = fx.ok(T, vec![absent, mmol, mgdl]).await;
    let ids: Vec<CoreId> = written.iter().map(|row| row.id).collect();
    let got = fx.store.get_many(&ids).await.expect("get");
    assert_eq!(got[0].units_text, None);
    assert_eq!(got[0].core.values.units, GlucoseUnit::MmolL);
    assert_eq!(got[1].units_text.as_deref(), Some("mmol"));
    assert_eq!(got[1].core.values.units, GlucoseUnit::MmolL);
    assert_eq!(got[2].units_text.as_deref(), Some("mg/dL"));
    assert_eq!(got[2].core.values.units, GlucoseUnit::MgDl);
    fx.close().await;
}

async fn seed_explain(fx: &Fx) -> Vec<CoreId> {
    let writes: Vec<NsProfileWrite> = (0..2_048)
        .map(|i| {
            let mut write = write_with(None, Some(T + i64::from(i)));
            if i % 7 == 0 {
                write.valid_from = None;
            }
            if i % 11 == 0 {
                write.validity = Validity::Deleted;
            }
            if i >= 1_800 {
                write.valid_from = Some(instant(T + 10_000_000));
                write.validity = Validity::Valid;
            }
            write
        })
        .collect();
    fx.ok(T, writes)
        .await
        .into_iter()
        .map(|row| row.id)
        .collect()
}

fn assert_lookup_plan(plan: &str) {
    assert!(
        plan.lines().any(|line| {
            line.contains("SEARCH n USING")
                && line.contains("ns_profile_ns_id")
                && line.contains("(ns_id_match=?)")
        }),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
}

fn assert_newest_ids_plan(plan: &str) {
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
}

fn assert_tie_rank_plan(plan: &str) {
    assert!(
        plan.lines().any(|line| {
            (line.contains("SEARCH n USING PRIMARY KEY")
                || line.contains("SEARCH n USING INDEX sqlite_autoindex_ns_profile_1")
                || line.contains("SEARCH n USING COVERING INDEX sqlite_autoindex_ns_profile_1"))
                && line.contains("(profile_id=?)")
        }),
        "{plan}"
    );
}

fn assert_load_plan(plan: &str) {
    assert!(
        plan.lines().any(|line| {
            (line.contains("SEARCH n USING PRIMARY KEY")
                || line.contains("SEARCH n USING INDEX sqlite_autoindex_ns_profile_1")
                || line.contains("SEARCH n USING COVERING INDEX sqlite_autoindex_ns_profile_1"))
                && line.contains("(profile_id=?)")
        }),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
}

async fn assert_c12_plans(fx: &Fx) {
    let keys: Vec<String> = sqlx::query_scalar("SELECT ns_id_match FROM ns_profile LIMIT 1024")
        .fetch_all(fx.pool())
        .await
        .expect("keys");
    assert!(keys.len() >= 1_024);
    let many = query_plan_bound(
        fx.pool(),
        &plan_sql(&build_lookup_query(&keys)),
        Some(&keys_json(&keys)),
    )
    .await;
    assert_lookup_plan(&many);
    let one_keys = vec![keys[0].clone()];
    let one = query_plan_bound(
        fx.pool(),
        &plan_sql(&build_lookup_query(&one_keys)),
        Some(&keys_json(&one_keys)),
    )
    .await;
    assert_lookup_plan(&one);

    let newest = query_plan_bound(fx.pool(), core::newest_ids_sql(), None).await;
    assert_newest_ids_plan(&newest);

    let mut conn = fx.pool().acquire().await.expect("acquire");
    let tie = core::newest_ids(&mut conn).await.expect("newest_ids");
    drop(conn);
    assert!(tie.len() > 1, "large tie group");
    let rank = query_plan_bound(
        fx.pool(),
        &plan_sql(&build_tie_rank_query(&tie)),
        Some(&ids_json(&tie)),
    )
    .await;
    assert_tie_rank_plan(&rank);
    let load = query_plan_bound(
        fx.pool(),
        &plan_sql(&build_load_query(&tie)),
        Some(&ids_json(&tie)),
    )
    .await;
    assert_load_plan(&load);
}

#[tokio::test]
async fn c12_explain() {
    let fx = fx().await;
    let ids = seed_explain(&fx).await;
    assert!(ids.len() >= 2_048);
    assert_c12_plans(&fx).await;
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    assert_c12_plans(&fx).await;
    fx.close().await;
}

#[tokio::test]
async fn c13_chunking() {
    let fx = fx().await;
    let writes: Vec<NsProfileWrite> = (0..1_025).map(|_| write_with(None, Some(T))).collect();
    let written = fx.ok(T, writes).await;
    assert_eq!(written.len(), 1_025);
    assert_eq!(
        written
            .iter()
            .map(|row| row.modified_at.get())
            .collect::<Vec<_>>(),
        (0..1_025).map(|i| T + i).collect::<Vec<_>>()
    );
    assert_eq!(count(fx.pool(), "ns_profile").await, 1_025);
    let ids: Vec<CoreId> = written.iter().map(|row| row.id).collect();
    let got = fx.store.get_many(&ids).await.expect("get");
    assert_eq!(got.len(), 1_025);
    for (row, stored) in written.iter().zip(&got) {
        assert_eq!(stored.core.id, row.id);
        assert_eq!(stored.ns_id, row.ns_id);
    }
    assert_eq!(insert_rows_per_chunk(), 682);
    fx.close().await;
}

#[tokio::test]
async fn c14_schema() {
    let fx = fx().await;
    let strict: i64 =
        sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = 'ns_profile'")
            .fetch_one(fx.pool())
            .await
            .expect("strict");
    assert_eq!(strict, 1);

    sqlx::query("INSERT INTO profile (id, recorded_at, units) VALUES (?1, 0, 'mmol/L')")
        .bind([1u8; 16].to_vec())
        .execute(fx.pool())
        .await
        .expect("parent");

    async fn rejects(pool: &SqlitePool, sql: &'static str) {
        sqlx::query(sql)
            .bind([1u8; 16].to_vec())
            .execute(pool)
            .await
            .expect_err(sql);
    }

    rejects(
        fx.pool(),
        "INSERT INTO ns_profile (profile_id, ns_id, id_kind) VALUES (?1, '', 1)",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_profile (profile_id, ns_id, id_kind) VALUES (?1, 'AAAAAAAAAAAAAAAAAAAAAAAA', 0)",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_profile (profile_id, ns_id, id_kind) VALUES (?1, 'aaaaaaaaaaaaaaaaaaaaaaaa', 2)",
    )
    .await;
    sqlx::query(
        "INSERT INTO ns_profile (profile_id, ns_id, id_kind, extra) VALUES (?1, 'aaaaaaaaaaaaaaaaaaaaaaaa', 0, jsonb('[1]'))",
    )
    .bind([1u8; 16].to_vec())
    .execute(fx.pool())
    .await
    .expect_err("non-object extra");
    let long = "x".repeat(1_025);
    sqlx::query(
        "INSERT INTO ns_profile (profile_id, ns_id, id_kind, identifier) VALUES (?1, 'aaaaaaaaaaaaaaaaaaaaaaaa', 0, ?2)",
    )
    .bind([1u8; 16].to_vec())
    .bind(long)
    .execute(fx.pool())
    .await
    .expect_err("identifier 1025");

    let indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('ns_profile') ORDER BY name")
            .fetch_all(fx.pool())
            .await
            .expect("indexes");
    assert_eq!(
        indexes,
        ["ns_profile_ns_id", "sqlite_autoindex_ns_profile_1"]
    );

    sqlx::query(
        "INSERT INTO ns_profile (profile_id, ns_id, id_kind) VALUES (?1, 'aaaaaaaaaaaaaaaaaaaaaaaa', 0)",
    )
    .bind([1u8; 16].to_vec())
    .execute(fx.pool())
    .await
    .expect("ns row");
    sqlx::query("DELETE FROM profile WHERE id = ?1")
        .bind([1u8; 16].to_vec())
        .execute(fx.pool())
        .await
        .expect("delete parent");
    assert_eq!(count(fx.pool(), "ns_profile").await, 0);
    fx.close().await;
}

#[tokio::test]
async fn c15_ns_id_match_parity() {
    let fx = fx().await;
    let cases = [
        "bbbbbbbbbbbbbbbbbbbbbbbb",
        "BBBBBBBBBBBBBBBBBBBBBBBB",
        "bbbbbbbbbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbbbbbbbbbbb",
        "profile-z",
        "bbbbbbbbbbbbbbbbbbbbbbb\u{0}",
    ];
    for (i, ns_id) in cases.iter().enumerate() {
        let mut id = [0u8; 16];
        id[15] = u8::try_from(i + 1).expect("index");
        sqlx::query("INSERT INTO profile (id, recorded_at, units) VALUES (?1, 0, 'mmol/L')")
            .bind(id.to_vec())
            .execute(fx.pool())
            .await
            .expect("parent");
        sqlx::query("INSERT INTO ns_profile (profile_id, ns_id, id_kind) VALUES (?1, ?2, 1)")
            .bind(id.to_vec())
            .bind(*ns_id)
            .execute(fx.pool())
            .await
            .expect("ns row");
        let sql_key: String =
            sqlx::query_scalar("SELECT ns_id_match FROM ns_profile WHERE profile_id = ?1")
                .bind(id.to_vec())
                .fetch_one(fx.pool())
                .await
                .expect("match");
        assert_eq!(
            crate::ids::ns_id_lookup_key(ns_id).as_ref(),
            sql_key,
            "{ns_id}"
        );
        sqlx::query("DELETE FROM profile")
            .execute(fx.pool())
            .await
            .expect("clear");
    }
    fx.close().await;
}

#[tokio::test]
async fn c16_current_snapshot() {
    let fx = fx().await;
    let mut write = write_with(Some(oid(AAAA)), Some(T));
    let mut store = empty_store("Synthetic");
    store.basal = vec![(basal_point(0, 0.8), NsItemWrite::empty())];
    write.stores = vec![store];
    fx.ok(T, vec![write]).await;

    let pooled = ns_current(&fx).await.expect("pooled current");
    assert_eq!(pooled.ns_id.as_str(), AAAA);
    assert_eq!(pooled.core.values.stores.len(), 1);
    assert_eq!(pooled.core.values.stores[0].name.as_str(), "Synthetic");
    assert_eq!(pooled.core.values.stores[0].schedules.basal.len(), 1);

    let mut tx = fx
        .pool()
        .begin_with("BEGIN IMMEDIATE")
        .await
        .expect("begin");
    let in_tx = current_on(&mut tx).await.expect("savepoint current");
    let in_tx = in_tx.expect("row");
    assert_eq!(in_tx.ns_id.as_str(), AAAA);
    assert_eq!(in_tx.core.values.stores.len(), 1);
    assert_eq!(in_tx.core.values.stores[0].schedules.basal.len(), 1);
    tx.commit().await.expect("commit");
    fx.close().await;
}

#[tokio::test]
async fn c18_invariant_counts() {
    let fx = fx().await;
    let mut valid = write_with(Some(oid(AAAA)), Some(T));
    valid.extra = extra_json(json!({"customFlag": 1}));
    let mut deleted = write_with(None, Some(T));
    deleted.validity = Validity::Deleted;
    let written = fx.ok(T, vec![valid, deleted]).await;
    assert_eq!(count(fx.pool(), "profile").await, 2);
    assert_eq!(count(fx.pool(), "ns_profile").await, 2);
    for row in &written {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM ns_profile WHERE profile_id = ?1")
            .bind(row.id.as_bytes().to_vec())
            .fetch_one(fx.pool())
            .await
            .expect("count");
        assert_eq!(n, 1);
    }
    fx.close().await;
}

#[tokio::test]
async fn c19_missing_ns_row() {
    let fx = fx().await;
    fx.ok(T, vec![write_with(Some(oid(AAAA)), Some(T))]).await;
    let orphan = CoreId::from_bytes([9u8; 16]);
    let mut tx = WriteTx::begin_for_tests(fx.pool(), ChangeFeed::new())
        .await
        .expect("begin");
    core::write(
        &mut tx,
        EpochMillis::new(T + 1),
        &DriftWarner::new(),
        &[ProfileWrite::Insert {
            id: orphan,
            values: values(Some(T), GlucoseUnit::MmolL),
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("core-only row");
    tx.commit().await.expect("commit");

    let current_err = fx.store.current().await.expect_err("missing ns");
    assert!(
        matches!(current_err, NsProfileError::MissingNsRow),
        "{current_err:?}"
    );
    let get_err = fx.store.get_many(&[orphan]).await.expect_err("missing ns");
    assert!(
        matches!(get_err, NsProfileError::MissingNsRow),
        "{get_err:?}"
    );
    fx.close().await;
}

#[tokio::test]
async fn empty_write_is_a_no_op() {
    let fx = fx().await;
    let written = fx.write(T, vec![]).await.expect("empty");
    assert_eq!(written, Vec::<NsProfileWritten>::new());
    assert_eq!(count(fx.pool(), "profile").await, 0);
    assert_eq!(last(fx.pool()).await, 0);
    fx.close().await;
}

#[tokio::test]
async fn too_many_is_rejected_before_begin() {
    let fx = fx().await;
    let writes: Vec<NsProfileWrite> = (0..=MAX_WRITE_PROFILES)
        .map(|_| write_with(None, Some(T)))
        .collect();
    let err = fx.write(T, writes).await.expect_err("too many");
    assert!(matches!(err, NsProfileError::TooMany), "{err:?}");
    assert_eq!(count(fx.pool(), "profile").await, 0);
    assert_eq!(last(fx.pool()).await, 0);
    fx.close().await;
}

#[tokio::test]
async fn write_uses_the_stores_drift_warner() {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T + 600_000));
    let warner = Arc::new(DriftWarner::new());
    let store = NsProfileStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::clone(&warner),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    store
        .write(
            t1scout_core::audit::test_audit_context(),
            vec![write_with(None, Some(T))],
        )
        .await
        .expect("advance clock");
    clock.set(EpochMillis::new(T));
    let written = store
        .write(
            t1scout_core::audit::test_audit_context(),
            vec![write_with(None, Some(T))],
        )
        .await
        .expect("write");
    let modified_at = written.last().expect("written").modified_at;
    let now = EpochMillis::new(T);
    assert!(DriftWarner::new().maybe_warn(modified_at, now));
    assert!(!warner.maybe_warn(modified_at, now));
    db.close().await;
}

fn item_with_time(time_text: &str) -> NsItemWrite {
    NsItemWrite {
        time_text: Some(txt(time_text)),
        value_text: None,
        time_as_seconds_text: None,
        extra: extra_empty(),
    }
}

pub(super) fn store_with_basal(time_text: Option<&str>, extra: Extra) -> NsStorePart {
    let mut store = empty_store("Synthetic");
    store.ns.extra = extra;
    let item = match time_text {
        Some(text) => item_with_time(text),
        None => NsItemWrite::empty(),
    };
    store.basal = vec![(basal_point(0, 0.8), item)];
    store
}

#[tokio::test]
async fn d1_store_extra() {
    let fx = fx().await;
    let mut write = write_with(Some(oid(AAAA)), Some(T));
    let mut store = empty_store("Synthetic");
    store.ns.extra = extra_json(json!({"insulinType": "synthetic"}));
    write.stores = vec![store];
    let written = fx.ok(T, vec![write]).await;
    let got = fx.store.get_many(&[written[0].id]).await.expect("get");
    assert_eq!(got.len(), 1);
    json_eq(
        got[0].stores_ns[0].extra.as_deref(),
        json!({"insulinType": "synthetic"}),
    );
    assert_eq!(got[0].core.values.stores[0].name.as_str(), "Synthetic");
    assert_eq!(got[0].core.values.stores[0].units, GlucoseUnit::MmolL);
    assert!(got[0].core.values.stores[0].schedules.basal.is_empty());
    assert_eq!(count(fx.pool(), "ns_profile_store").await, 1);
    fx.close().await;
}

#[tokio::test]
async fn d2_schedule_extra_and_time() {
    let fx = fx().await;
    let mut write = write_with(Some(oid(AAAA)), Some(T));
    let mut store = empty_store("Synthetic");
    let mut item = item_with_time("0:00");
    item.extra = extra_json(json!({"note": "synthetic"}));
    store.basal = vec![(basal_point(0, 0.8), item)];
    write.stores = vec![store];
    let written = fx.ok(T, vec![write]).await;
    let got = fx.store.get_many(&[written[0].id]).await.expect("get");
    let loaded = got[0].stores_ns[0].basal[0].as_ref().expect("item");
    assert_eq!(loaded.time_text.as_deref(), Some("0:00"));
    json_eq(loaded.extra.as_deref(), json!({"note": "synthetic"}));
    assert_eq!(
        got[0].core.values.stores[0].schedules.basal[0]
            .seconds
            .get(),
        0
    );
    assert_eq!(
        got[0].core.values.stores[0].schedules.basal[0]
            .value
            .get()
            .to_bits(),
        0.8f64.to_bits()
    );
    fx.close().await;
}

#[tokio::test]
async fn d3_spelling_columns() {
    let fx = fx().await;
    let mut write = write_with(Some(oid(AAAA)), Some(T));
    let mut store = empty_store("Synthetic");
    store.carbs_hr = Some(t1scout_core::number::FiniteF64::try_from(0.0).expect("finite"));
    store.delay = Some(t1scout_core::number::FiniteF64::try_from(0.0).expect("finite"));
    store.ns.carbs_hr_text = Some(txt("0"));
    store.ns.delay_text = Some(txt("0"));
    write.stores = vec![store];
    let written = fx.ok(T, vec![write]).await;
    let got = fx.store.get_many(&[written[0].id]).await.expect("get");
    assert_eq!(got[0].stores_ns[0].carbs_hr_text.as_deref(), Some("0"));
    assert_eq!(got[0].stores_ns[0].delay_text.as_deref(), Some("0"));
    assert_eq!(
        got[0].core.values.stores[0]
            .carbs_hr
            .expect("carbs")
            .get()
            .to_bits(),
        0.0f64.to_bits()
    );
    assert_eq!(
        got[0].core.values.stores[0]
            .delay
            .expect("delay")
            .get()
            .to_bits(),
        0.0f64.to_bits()
    );
    fx.close().await;
}

#[tokio::test]
async fn d4_optional_companion() {
    let fx = fx().await;
    let mut write = write_with(Some(oid(AAAA)), Some(T));
    write.stores = vec![store_with_basal(None, extra_empty())];
    let written = fx.ok(T, vec![write]).await;
    assert_eq!(count(fx.pool(), "ns_profile_store").await, 0);
    assert_eq!(count(fx.pool(), "ns_profile_schedule").await, 0);
    let got = fx.store.get_many(&[written[0].id]).await.expect("get");
    assert_eq!(got[0].stores_ns.len(), 1);
    assert!(got[0].stores_ns[0].extra.is_none());
    assert!(got[0].stores_ns[0].units_text.is_none());
    assert_eq!(got[0].stores_ns[0].basal, vec![None]);
    fx.close().await;
}

#[tokio::test]
async fn d6_snapshot() {
    let fx = fx().await;
    let mut write = write_with(Some(oid(AAAA)), Some(T));
    let mut store = store_with_basal(
        Some("0:00"),
        extra_json(json!({"insulinType": "synthetic"})),
    );
    store.basal[0].1.extra = extra_json(json!({"note": "synthetic"}));
    write.stores = vec![store];
    fx.ok(T, vec![write]).await;

    let pooled = ns_current(&fx).await.expect("pooled current");
    assert_eq!(pooled.core.values.stores.len(), 1);
    json_eq(
        pooled.stores_ns[0].extra.as_deref(),
        json!({"insulinType": "synthetic"}),
    );
    assert_eq!(
        pooled.stores_ns[0].basal[0]
            .as_ref()
            .expect("item")
            .time_text
            .as_deref(),
        Some("0:00")
    );

    let mut tx = fx
        .pool()
        .begin_with("BEGIN IMMEDIATE")
        .await
        .expect("begin");
    let in_tx = current_on(&mut tx).await.expect("savepoint current");
    let in_tx = in_tx.expect("row");
    assert_eq!(in_tx.core.values.stores.len(), 1);
    json_eq(
        in_tx.stores_ns[0].extra.as_deref(),
        json!({"insulinType": "synthetic"}),
    );
    json_eq(
        in_tx.stores_ns[0].basal[0]
            .as_ref()
            .expect("item")
            .extra
            .as_deref(),
        json!({"note": "synthetic"}),
    );
    tx.commit().await.expect("commit");
    fx.close().await;
}

#[tokio::test]
async fn d7_cascade() {
    let fx = fx().await;
    let mut write = write_with(Some(oid(AAAA)), Some(T));
    write.stores = vec![store_with_basal(
        Some("0:00"),
        extra_json(json!({"insulinType": "synthetic"})),
    )];
    let written = fx.ok(T, vec![write]).await;
    assert_eq!(count(fx.pool(), "ns_profile_store").await, 1);
    assert_eq!(count(fx.pool(), "ns_profile_schedule").await, 1);
    sqlx::query("DELETE FROM profile WHERE id = ?1")
        .bind(written[0].id.as_bytes().to_vec())
        .execute(fx.pool())
        .await
        .expect("delete");
    assert_eq!(count(fx.pool(), "ns_profile").await, 0);
    assert_eq!(count(fx.pool(), "ns_profile_store").await, 0);
    assert_eq!(count(fx.pool(), "ns_profile_schedule").await, 0);
    fx.close().await;
}

#[tokio::test]
async fn d8_schema() {
    let fx = fx().await;
    for table in ["ns_profile_store", "ns_profile_schedule"] {
        let strict: i64 =
            sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = ?1")
                .bind(table)
                .fetch_one(fx.pool())
                .await
                .expect("strict");
        assert_eq!(strict, 1, "{table}");
    }

    let id = [1u8; 16];
    sqlx::query("INSERT INTO profile (id, recorded_at, units) VALUES (?1, 0, 'mmol/L')")
        .bind(id.to_vec())
        .execute(fx.pool())
        .await
        .expect("parent");
    sqlx::query(
        "INSERT INTO profile_store (profile_id, position, name, units) VALUES (?1, 0, 'Synthetic', 'mmol/L')",
    )
    .bind(id.to_vec())
    .execute(fx.pool())
    .await
    .expect("store");
    sqlx::query(
        "INSERT INTO profile_schedule (profile_id, store_position, kind, position, seconds, value) \
         VALUES (?1, 0, 'basal', 0, 0, 0.8)",
    )
    .bind(id.to_vec())
    .execute(fx.pool())
    .await
    .expect("schedule");

    sqlx::query(
        "INSERT INTO ns_profile_store (profile_id, position, extra) VALUES (?1, 0, jsonb('[1]'))",
    )
    .bind(id.to_vec())
    .execute(fx.pool())
    .await
    .expect_err("non-object extra");
    let long = "x".repeat(1_025);
    sqlx::query(
        "INSERT INTO ns_profile_store (profile_id, position, units_text) VALUES (?1, 0, ?2)",
    )
    .bind(id.to_vec())
    .bind(&long)
    .execute(fx.pool())
    .await
    .expect_err("units_text 1025");
    sqlx::query(
        "INSERT INTO ns_profile_schedule (profile_id, store_position, kind, position) \
         VALUES (?1, 0, 'other', 0)",
    )
    .bind(id.to_vec())
    .execute(fx.pool())
    .await
    .expect_err("kind other");
    sqlx::query("INSERT INTO ns_profile_store (profile_id, position) VALUES (?1, 1)")
        .bind(id.to_vec())
        .execute(fx.pool())
        .await
        .expect_err("store fk");
    sqlx::query(
        "INSERT INTO ns_profile_schedule (profile_id, store_position, kind, position) \
         VALUES (?1, 0, 'basal', 1)",
    )
    .bind(id.to_vec())
    .execute(fx.pool())
    .await
    .expect_err("schedule fk");

    let mut nul = "a".repeat(1_023);
    nul.push('\0');
    assert_eq!(nul.chars().count(), 1_024);
    sqlx::query(
        "INSERT INTO ns_profile_schedule (profile_id, store_position, kind, position, time_text) \
         VALUES (?1, 0, 'basal', 0, ?2)",
    )
    .bind(id.to_vec())
    .bind(&nul)
    .execute(fx.pool())
    .await
    .expect("nul time_text");
    let stored: String = sqlx::query_scalar(
        "SELECT time_text FROM ns_profile_schedule WHERE profile_id = ?1 AND position = 0",
    )
    .bind(id.to_vec())
    .fetch_one(fx.pool())
    .await
    .expect("time_text");
    assert_eq!(stored, nul);

    let store_indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('ns_profile_store') ORDER BY name")
            .fetch_all(fx.pool())
            .await
            .expect("store indexes");
    assert_eq!(store_indexes, ["sqlite_autoindex_ns_profile_store_1"]);
    let schedule_indexes: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM pragma_index_list('ns_profile_schedule') ORDER BY name",
    )
    .fetch_all(fx.pool())
    .await
    .expect("schedule indexes");
    assert_eq!(schedule_indexes, ["sqlite_autoindex_ns_profile_schedule_1"]);
    fx.close().await;
}

async fn seed_companion_explain(fx: &Fx) -> Vec<CoreId> {
    let writes: Vec<NsProfileWrite> = (0..2_048)
        .map(|_| {
            let mut write = write_with(None, Some(T));
            write.stores = vec![store_with_basal(
                Some("0:00"),
                extra_json(json!({"insulinType": "synthetic"})),
            )];
            write
        })
        .collect();
    fx.ok(T, writes)
        .await
        .into_iter()
        .map(|row| row.id)
        .collect()
}

fn assert_store_companion_plan(plan: &str) {
    assert!(
        plan.lines().any(|line| {
            line.contains("SEARCH s USING INDEX sqlite_autoindex_ns_profile_store_1")
                && line.contains("(profile_id=?)")
        }),
        "{plan}"
    );
    assert!(!plan.contains("SCAN ns_profile_store"), "{plan}");
}

fn assert_schedule_companion_plan(plan: &str) {
    assert!(
        plan.lines().any(|line| {
            line.contains("SEARCH s USING INDEX sqlite_autoindex_ns_profile_schedule_1")
                && line.contains("(profile_id=?)")
        }),
        "{plan}"
    );
    assert!(!plan.contains("SCAN ns_profile_schedule"), "{plan}");
}

async fn assert_d9_plans(fx: &Fx, ids: &[CoreId]) {
    assert!(ids.len() >= 1_024);
    let many_store = query_plan_bound(
        fx.pool(),
        &plan_sql(&build_store_load_query(ids)),
        Some(&ids_json(ids)),
    )
    .await;
    assert_store_companion_plan(&many_store);
    let many_schedule = query_plan_bound(
        fx.pool(),
        &plan_sql(&build_schedule_load_query(ids)),
        Some(&ids_json(ids)),
    )
    .await;
    assert_schedule_companion_plan(&many_schedule);
    let one = vec![ids[0]];
    let one_store = query_plan_bound(
        fx.pool(),
        &plan_sql(&build_store_load_query(&one)),
        Some(&ids_json(&one)),
    )
    .await;
    assert_store_companion_plan(&one_store);
    let one_schedule = query_plan_bound(
        fx.pool(),
        &plan_sql(&build_schedule_load_query(&one)),
        Some(&ids_json(&one)),
    )
    .await;
    assert_schedule_companion_plan(&one_schedule);
}

#[tokio::test]
async fn d9_explain() {
    let fx = fx().await;
    let ids = seed_companion_explain(&fx).await;
    assert!(ids.len() >= 2_048);
    let many: Vec<CoreId> = ids.iter().copied().take(1_024).collect();
    assert_d9_plans(&fx, &many).await;
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    assert_d9_plans(&fx, &many).await;
    fx.close().await;
}

fn glucose_point(value: f64) -> t1scout_core::profile::GlucosePoint {
    t1scout_core::profile::GlucosePoint {
        seconds: SecondOfDay::new(0).expect("seconds"),
        value: t1scout_core::glucose::Glucose::new(
            t1scout_core::number::FiniteF64::try_from(value).expect("finite"),
            GlucoseUnit::MmolL,
        )
        .expect("glucose"),
    }
}

fn glucose_item(value: f64, time_text: &str) -> (t1scout_core::profile::GlucosePoint, NsItemWrite) {
    (glucose_point(value), item_with_time(time_text))
}

fn assert_kind_markers(kind: &str, slots: &[Option<NsItemLoaded>]) {
    assert_eq!(slots.len(), 288);
    for (i, slot) in slots.iter().enumerate() {
        let expected = format!("{kind}-{i}");
        assert_eq!(
            slot.as_ref().expect("item").time_text.as_deref(),
            Some(expected.as_str()),
            "{kind}[{i}]"
        );
    }
}

#[tokio::test]
async fn d10_chunk() {
    let fx = fx().await;
    assert_eq!(schedule_rows_per_chunk(), 1_024);
    assert_eq!(store_rows_per_chunk(), 1_170);

    let mut write = write_with(Some(oid(AAAA)), Some(T));
    let mut store = empty_store("Synthetic");
    store.basal = (0..288)
        .map(|i| (basal_point(0, 0.8), item_with_time(&format!("basal-{i}"))))
        .collect();
    store.carbratio = (0..288)
        .map(|i| {
            (
                basal_point(0, 10.0),
                item_with_time(&format!("carbratio-{i}")),
            )
        })
        .collect();
    store.sens = (0..288)
        .map(|i| glucose_item(2.5, &format!("sens-{i}")))
        .collect();
    store.target_low = (0..288)
        .map(|i| glucose_item(5.0, &format!("target_low-{i}")))
        .collect();
    store.target_high = (0..288)
        .map(|i| glucose_item(7.0, &format!("target_high-{i}")))
        .collect();
    write.stores = vec![store];
    let written = fx.ok(T, vec![write]).await;
    assert_eq!(count(fx.pool(), "ns_profile_schedule").await, 1_440);
    let got = fx.store.get_many(&[written[0].id]).await.expect("get");
    let ns = &got[0].stores_ns[0];
    assert_kind_markers("basal", &ns.basal);
    assert_kind_markers("carbratio", &ns.carbratio);
    assert_kind_markers("sens", &ns.sens);
    assert_kind_markers("target_low", &ns.target_low);
    assert_kind_markers("target_high", &ns.target_high);

    let writes: Vec<NsProfileWrite> = (0..19)
        .map(|p| {
            let mut write = write_with(None, Some(T + i64::from(p)));
            write.stores = (0..64)
                .map(|s| {
                    let mut store = empty_store(&format!("S{s}"));
                    store.ns.units_text = Some(txt(&format!("p{p}-s{s}")));
                    store
                })
                .collect();
            write
        })
        .collect();
    let stored = fx.ok(T + 1, writes).await;
    assert_eq!(count(fx.pool(), "ns_profile_store").await, 1_216);
    let ids: Vec<CoreId> = stored.iter().map(|row| row.id).collect();
    let loaded = fx.store.get_many(&ids).await.expect("get stores");
    assert_eq!(loaded.len(), 19);
    for (p, profile) in loaded.iter().enumerate() {
        assert_eq!(profile.stores_ns.len(), 64);
        for (s, companion) in profile.stores_ns.iter().enumerate() {
            let expected = format!("p{p}-s{s}");
            assert_eq!(
                companion.units_text.as_deref(),
                Some(expected.as_str()),
                "profile {p} store {s}"
            );
        }
    }
    fx.close().await;
}

fn store_with_empty_items(name: &str, n: usize) -> NsStorePart {
    let mut store = empty_store(name);
    store.basal = (0..n)
        .map(|_| (basal_point(0, 0.8), NsItemWrite::empty()))
        .collect();
    store.carbratio = (0..n)
        .map(|_| (basal_point(0, 10.0), NsItemWrite::empty()))
        .collect();
    store.sens = (0..n)
        .map(|_| (glucose_point(2.5), NsItemWrite::empty()))
        .collect();
    store.target_low = (0..n)
        .map(|_| (glucose_point(5.0), NsItemWrite::empty()))
        .collect();
    store.target_high = (0..n)
        .map(|_| (glucose_point(7.0), NsItemWrite::empty()))
        .collect();
    store
}

fn assert_slots_none_except(slots: &[Option<NsItemLoaded>], filled: Option<usize>) {
    for (i, slot) in slots.iter().enumerate() {
        if Some(i) == filled {
            assert!(slot.is_some(), "expected companion at {i}");
        } else {
            assert!(slot.is_none(), "unexpected companion at {i}");
        }
    }
}

#[tokio::test]
async fn d10_sparse_companions() {
    let fx = fx().await;
    let mut write = write_with(Some(oid(AAAA)), Some(T));
    let mut store0 = store_with_empty_items("S0", 4);
    store0.target_high[0].1 = item_with_time("store0-target_high-0");
    let mut store1 = store_with_empty_items("S1", 4);
    store1.carbratio[3].1 = item_with_time("store1-carbratio-3");
    write.stores = vec![store0, store1];
    let written = fx.ok(T, vec![write]).await;
    let got = fx.store.get_many(&[written[0].id]).await.expect("get");
    assert_eq!(got[0].stores_ns.len(), 2);

    let store0 = &got[0].stores_ns[0];
    assert!(store0.units_text.is_none());
    assert!(store0.extra.is_none());
    assert_eq!(
        store0.target_high[0]
            .as_ref()
            .expect("target_high[0]")
            .time_text
            .as_deref(),
        Some("store0-target_high-0")
    );
    assert_slots_none_except(&store0.basal, None);
    assert_slots_none_except(&store0.carbratio, None);
    assert_slots_none_except(&store0.sens, None);
    assert_slots_none_except(&store0.target_low, None);
    assert_slots_none_except(&store0.target_high, Some(0));

    let store1 = &got[0].stores_ns[1];
    assert!(store1.units_text.is_none());
    assert!(store1.extra.is_none());
    assert_eq!(
        store1.carbratio[3]
            .as_ref()
            .expect("carbratio[3]")
            .time_text
            .as_deref(),
        Some("store1-carbratio-3")
    );
    assert_slots_none_except(&store1.basal, None);
    assert_slots_none_except(&store1.carbratio, Some(3));
    assert_slots_none_except(&store1.sens, None);
    assert_slots_none_except(&store1.target_low, None);
    assert_slots_none_except(&store1.target_high, None);
    fx.close().await;
}

#[tokio::test]
async fn d11_duplicate_after_companion_write() {
    let fx = fx().await;
    let mut first = write_with(Some(oid(AAAA)), Some(T));
    first.stores = vec![store_with_basal(
        Some("0:00"),
        extra_json(json!({"insulinType": "synthetic"})),
    )];
    fx.ok(T, vec![first]).await;
    let mut second = write_with(Some(oid(AAAA)), Some(T));
    second.stores = vec![store_with_basal(
        Some("0:00"),
        extra_json(json!({"insulinType": "other"})),
    )];
    let err = fx.write(T + 1, vec![second]).await.expect_err("duplicate");
    assert!(matches!(err, NsProfileError::DuplicateId), "{err:?}");
    assert_eq!(count(fx.pool(), "ns_profile_store").await, 1);
    assert_eq!(count(fx.pool(), "ns_profile_schedule").await, 1);
    assert_eq!(last(fx.pool()).await, T);
    let extra: String = sqlx::query_scalar("SELECT json(extra) FROM ns_profile_store")
        .fetch_one(fx.pool())
        .await
        .expect("extra");
    json_eq(Some(&extra), json!({"insulinType": "synthetic"}));
    fx.close().await;
}

#[tokio::test]
async fn d12_get_many_order() {
    let fx = fx().await;
    let mut writes = Vec::new();
    for (hex, extra) in [(AAAA, "a"), (BBBB, "b"), (CCCC, "c")] {
        let mut write = write_with(Some(oid(hex)), Some(T));
        let mut store = empty_store("Synthetic");
        store.ns.extra = extra_json(json!({"mark": extra}));
        write.stores = vec![store];
        writes.push(write);
    }
    let written = fx.ok(T, writes).await;
    let a = written[0].id;
    let b = written[1].id;
    let c = written[2].id;
    let unknown = CoreId::from_bytes([9u8; 16]);
    let got = fx
        .store
        .get_many(&[c, a, c, unknown, b])
        .await
        .expect("get");
    assert_eq!(got.len(), 3);
    assert_eq!(got[0].core.id, c);
    assert_eq!(got[1].core.id, a);
    assert_eq!(got[2].core.id, b);
    json_eq(got[0].stores_ns[0].extra.as_deref(), json!({"mark": "c"}));
    json_eq(got[1].stores_ns[0].extra.as_deref(), json!({"mark": "a"}));
    json_eq(got[2].stores_ns[0].extra.as_deref(), json!({"mark": "b"}));
    let empty = fx.store.get_many(&[]).await.expect("empty");
    assert!(empty.is_empty());
    fx.close().await;
}

#[tokio::test]
async fn d13_unknown_kind_decode() {
    let fx = fx().await;
    let mut write = write_with(Some(oid(AAAA)), Some(T));
    write.stores = vec![store_with_basal(Some("0:00"), extra_empty())];
    let written = fx.ok(T, vec![write]).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    sqlx::query("PRAGMA foreign_keys = OFF")
        .execute(&mut *conn)
        .await
        .expect("fk off");
    sqlx::query("PRAGMA ignore_check_constraints = ON")
        .execute(&mut *conn)
        .await
        .expect("ignore checks");
    sqlx::query("UPDATE ns_profile_schedule SET kind = 'other' WHERE profile_id = ?1")
        .bind(written[0].id.as_bytes().to_vec())
        .execute(&mut *conn)
        .await
        .expect("corrupt kind");
    sqlx::query("PRAGMA ignore_check_constraints = OFF")
        .execute(&mut *conn)
        .await
        .expect("restore checks");
    sqlx::query("PRAGMA foreign_keys = ON")
        .execute(&mut *conn)
        .await
        .expect("fk on");
    drop(conn);
    let err = fx
        .store
        .get_many(&[written[0].id])
        .await
        .expect_err("unknown kind");
    assert!(
        matches!(
            err,
            NsProfileError::Db(sqlx::Error::ColumnDecode { ref index, .. }) if index == "kind"
        ),
        "{err:?}"
    );
    fx.close().await;
}

#[tokio::test]
async fn orphan_companion() {
    let fx = fx().await;
    let mut write = write_with(Some(oid(AAAA)), Some(T));
    write.stores = vec![store_with_basal(None, extra_empty())];
    let written = fx.ok(T, vec![write]).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    sqlx::query("PRAGMA foreign_keys = OFF")
        .execute(&mut *conn)
        .await
        .expect("fk off");
    sqlx::query(
        "INSERT INTO ns_profile_schedule (profile_id, store_position, kind, position, time_text) \
         VALUES (?1, 0, 'basal', 5, 'orphan')",
    )
    .bind(written[0].id.as_bytes().to_vec())
    .execute(&mut *conn)
    .await
    .expect("orphan companion");
    sqlx::query("PRAGMA foreign_keys = ON")
        .execute(&mut *conn)
        .await
        .expect("fk on");
    drop(conn);
    let err = fx
        .store
        .get_many(&[written[0].id])
        .await
        .expect_err("orphan");
    assert!(matches!(err, NsProfileError::OrphanCompanion), "{err:?}");
    fx.close().await;
}

#[tokio::test]
async fn profile_insert_emits_create() {
    let fx = fx().await;
    let mut rx = fx.feed.subscribe();
    let written = fx.ok(T, vec![write_with(Some(oid(AAAA)), Some(T))]).await;
    let batch = rx.try_recv().expect("create batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("create");
    let row = written.first().expect("written");
    assert_eq!(event.collection, Collection::Profile);
    assert_eq!(event.op, Op::Create);
    assert_eq!(event.id, row.id);
    assert_eq!(event.srv_modified, Some(row.modified_at));
    fx.close().await;
}

// ---- v1 POST (#153): write and reload in one transaction ----

impl Fx {
    async fn write_v1(
        &self,
        now: i64,
        writes: Vec<NsProfileWrite>,
    ) -> Result<Vec<NsProfile>, NsProfileError> {
        self.clock.set(EpochMillis::new(now));
        self.store
            .write_v1(t1scout_core::audit::test_audit_context(), writes)
            .await
    }
}

pub(super) async fn profile_audit_rows(pool: &SqlitePool) -> Vec<(String, i64)> {
    sqlx::query_as("SELECT action, count FROM audit_log WHERE subject = 'profile' ORDER BY id")
        .fetch_all(pool)
        .await
        .expect("audit rows")
}

#[tokio::test]
async fn write_v1_returns_the_stored_rows_in_write_order() {
    let fx = fx().await;
    let stored = fx
        .write_v1(
            T,
            vec![
                write_with(Some(oid(BBBB)), Some(T)),
                write_with(Some(oid(AAAA)), Some(T + DAY_MS)),
            ],
        )
        .await
        .expect("write_v1");
    let ids: Vec<CoreId> = stored.iter().map(|profile| profile.core.id).collect();
    assert_eq!(
        stored.iter().map(|p| p.ns_id.as_str()).collect::<Vec<_>>(),
        [BBBB, AAAA]
    );
    assert_eq!(stored, fx.store.get_many(&ids).await.expect("get_many"));
    let first = stored.first().expect("first").core.modified_at;
    assert_eq!(first, Some(EpochMillis::new(T)));
    assert_eq!(stored[0].core.server_created_at, first);
    fx.close().await;
}

#[tokio::test]
async fn write_v1_empty_runs_no_sql() {
    let fx = fx().await;
    let stored = fx.write_v1(T, vec![]).await.expect("empty");
    assert!(stored.is_empty());
    assert_eq!(last(fx.pool()).await, 0);
    assert!(profile_audit_rows(fx.pool()).await.is_empty());
    fx.close().await;
}

/// A deferred foreign key fails only at COMMIT, after the reload: the caller gets the error, never the reloaded rows,
/// and nothing is stored or audited.
#[tokio::test]
async fn write_v1_reload_runs_inside_the_write_transaction() {
    let fx = fx().await;
    sqlx::raw_sql(
        "CREATE TABLE fail_at_commit (id BLOB REFERENCES profile(id) DEFERRABLE INITIALLY DEFERRED);
         CREATE TRIGGER fail_at_commit_t AFTER INSERT ON profile BEGIN
           INSERT INTO fail_at_commit VALUES (x'00');
         END;",
    )
    .execute(fx.pool())
    .await
    .expect("fault");
    let err = fx
        .write_v1(T, vec![write_with(Some(oid(AAAA)), Some(T))])
        .await
        .expect_err("commit fails");
    assert!(matches!(err, NsProfileError::Db(_)), "{err:?}");
    assert_eq!(count(fx.pool(), "profile").await, 0);
    assert_eq!(count(fx.pool(), "ns_profile").await, 0);
    assert!(profile_audit_rows(fx.pool()).await.is_empty());
    fx.close().await;
}

#[tokio::test]
async fn write_v1_stored_id_writes_nothing() {
    let fx = fx().await;
    fx.ok(T, vec![write_with(Some(oid(AAAA)), Some(T))]).await;
    let err = fx
        .write_v1(
            T + 1,
            vec![
                write_with(Some(oid(BBBB)), Some(T)),
                write_with(
                    Some(NsId::text(AAAA_UPPER.to_owned()).expect("id")),
                    Some(T),
                ),
            ],
        )
        .await
        .expect_err("duplicate");
    assert!(matches!(err, NsProfileError::DuplicateId), "{err:?}");
    assert_eq!(count(fx.pool(), "profile").await, 1);
    assert_eq!(profile_audit_rows(fx.pool()).await.len(), 1);
    fx.close().await;
}

#[tokio::test]
async fn post_10000_profiles_runs_constant_bookkeeping_statements() {
    let fx = fx().await;
    let writes: Vec<NsProfileWrite> = (0..MAX_WRITE_PROFILES)
        .map(|_| write_with(None, Some(T)))
        .collect();
    let stored = fx.write_v1(T, writes).await.expect("10 000");
    assert_eq!(stored.len(), MAX_WRITE_PROFILES);
    let stamps: Vec<i64> = stored
        .iter()
        .map(|p| p.core.modified_at.expect("stamp").get())
        .collect();
    let first = stamps[0];
    assert!(
        stamps.iter().zip(first..).all(|(got, want)| *got == want),
        "one tick: consecutive stamps"
    );
    assert_eq!(last(fx.pool()).await, first + 9_999);
    assert_eq!(
        profile_audit_rows(fx.pool()).await,
        [("write".to_owned(), 10_000)]
    );
    fx.close().await;
}

// ---- v1 PUT (#153): replace by `_id` or insert ----

impl Fx {
    async fn replace_v1(
        &self,
        now: i64,
        write: NsProfileWrite,
    ) -> Result<NsProfile, NsProfileError> {
        self.clock.set(EpochMillis::new(now));
        self.store
            .replace_v1(t1scout_core::audit::test_audit_context(), write)
            .await
    }
}

fn with_identifier(mut write: NsProfileWrite, identifier: &str) -> NsProfileWrite {
    write.identifier = Some(txt(identifier));
    write
}

async fn stored_id_kind(pool: &SqlitePool) -> Vec<(String, i64)> {
    sqlx::query_as("SELECT ns_id, id_kind FROM ns_profile ORDER BY ns_id")
        .fetch_all(pool)
        .await
        .expect("ns ids")
}

#[tokio::test]
async fn replace_v1_existing_id_keeps_srv_created_and_identifier() {
    let fx = fx().await;
    let posted = fx
        .ok(
            T,
            vec![with_identifier(
                write_with(Some(oid(AAAA)), Some(T)),
                "synthetic-id",
            )],
        )
        .await;
    let stored = fx
        .replace_v1(T + DAY_MS, write_with(Some(oid(AAAA)), Some(T + DAY_MS)))
        .await
        .expect("replace");
    assert_eq!(stored.core.id, posted[0].id);
    assert_eq!(stored.ns_id.as_str(), AAAA);
    assert_eq!(stored.core.server_created_at, Some(EpochMillis::new(T)));
    assert_eq!(stored.core.modified_at, Some(EpochMillis::new(T + DAY_MS)));
    assert_eq!(stored.core.values.valid_from, Some(instant(T + DAY_MS)));
    assert_eq!(stored.identifier.as_deref(), Some("synthetic-id"));
    assert_eq!(count(fx.pool(), "profile").await, 1);
    assert_eq!(count(fx.pool(), "ns_profile").await, 1);
    fx.close().await;
}

#[tokio::test]
async fn replace_v1_body_identifier_wins() {
    let fx = fx().await;
    fx.ok(
        T,
        vec![with_identifier(
            write_with(Some(oid(AAAA)), Some(T)),
            "old-id",
        )],
    )
    .await;
    let stored = fx
        .replace_v1(
            T + 1,
            with_identifier(write_with(Some(oid(AAAA)), Some(T)), "new-id"),
        )
        .await
        .expect("replace");
    assert_eq!(stored.identifier.as_deref(), Some("new-id"));
    fx.close().await;
}

#[tokio::test]
async fn replace_v1_unknown_id_inserts_with_that_id() {
    let fx = fx().await;
    fx.ok(T, vec![write_with(Some(oid(AAAA)), Some(T))]).await;
    let stored = fx
        .replace_v1(T + 1, write_with(Some(oid(BBBB)), Some(T)))
        .await
        .expect("upsert");
    assert_eq!(stored.ns_id.as_str(), BBBB);
    assert_eq!(stored.core.server_created_at, stored.core.modified_at);
    assert_eq!(count(fx.pool(), "profile").await, 2);
    assert_eq!(count(fx.pool(), "ns_profile").await, 2);
    fx.close().await;
}

#[tokio::test]
async fn replace_v1_without_id_inserts_a_new_object_id() {
    let fx = fx().await;
    let first = fx
        .replace_v1(T, write_with(None, Some(T)))
        .await
        .expect("first");
    let second = fx
        .replace_v1(T + 1, write_with(None, Some(T)))
        .await
        .expect("second");
    assert_ne!(first.ns_id, second.ns_id);
    assert_ne!(first.core.id, second.core.id);
    assert_eq!(
        stored_id_kind(fx.pool())
            .await
            .iter()
            .map(|(ns_id, kind)| (ns_id.len(), *kind))
            .collect::<Vec<_>>(),
        [(24, 0), (24, 0)]
    );
    fx.close().await;
}

#[tokio::test]
async fn replace_v1_string_stored_hex_id_becomes_the_object_id_form() {
    let fx = fx().await;
    let posted = fx
        .ok(
            T,
            vec![write_with(
                Some(NsId::text(AAAA_UPPER.to_owned()).expect("id")),
                Some(T),
            )],
        )
        .await;
    assert_eq!(
        stored_id_kind(fx.pool()).await,
        [(AAAA_UPPER.to_owned(), 1)]
    );
    let stored = fx
        .replace_v1(T + 1, write_with(Some(oid(AAAA)), Some(T)))
        .await
        .expect("replace");
    assert_eq!(stored.core.id, posted[0].id);
    assert_eq!(stored_id_kind(fx.pool()).await, [(AAAA.to_owned(), 0)]);
    fx.close().await;
}

#[tokio::test]
async fn replace_v1_drops_old_companions() {
    let fx = fx().await;
    let mut old = write_with(Some(oid(AAAA)), Some(T));
    old.stores = vec![store_with_basal(
        Some("0:00"),
        extra_json(json!({"insulinType": "synthetic"})),
    )];
    fx.ok(T, vec![old]).await;
    assert_eq!(count(fx.pool(), "ns_profile_store").await, 1);
    assert_eq!(count(fx.pool(), "ns_profile_schedule").await, 1);
    let mut new = write_with(Some(oid(AAAA)), Some(T));
    new.stores = vec![store_with_basal(None, extra_empty())];
    let stored = fx.replace_v1(T + 1, new).await.expect("replace");
    assert_eq!(stored.stores_ns[0].extra, None);
    assert_eq!(stored.stores_ns[0].basal, [None]);
    assert_eq!(count(fx.pool(), "ns_profile_store").await, 0);
    assert_eq!(count(fx.pool(), "ns_profile_schedule").await, 0);
    assert_eq!(count(fx.pool(), "profile_schedule").await, 1);
    fx.close().await;
}

#[tokio::test]
async fn replace_v1_rolls_back_on_ns_update_failure() {
    let fx = fx().await;
    let mut old = write_with(Some(oid(AAAA)), Some(T));
    old.stores = vec![store_with_basal(Some("0:00"), extra_empty())];
    let posted = fx.ok(T, vec![old]).await;
    let before = fx.store.get_many(&[posted[0].id]).await.expect("before");
    sqlx::raw_sql(
        "CREATE TRIGGER fail_ns_update BEFORE UPDATE ON ns_profile BEGIN
           SELECT RAISE(ABORT, 'synthetic failure');
         END;",
    )
    .execute(fx.pool())
    .await
    .expect("fault");
    let mut rx = fx.feed.subscribe();
    let err = fx
        .replace_v1(T + 1, write_with(Some(oid(AAAA)), Some(T + DAY_MS)))
        .await
        .expect_err("ns update fails");
    assert!(matches!(err, NsProfileError::Db(_)), "{err:?}");
    assert_eq!(
        fx.store.get_many(&[posted[0].id]).await.expect("after"),
        before
    );
    assert_eq!(last(fx.pool()).await, T);
    assert_eq!(profile_audit_rows(fx.pool()).await.len(), 1);
    assert!(rx.try_recv().is_err(), "nothing published on rollback");
    fx.close().await;
}

#[tokio::test]
async fn replace_v1_soft_deleted_target_follows_body_validity() {
    let fx = fx().await;
    let mut deleted = write_with(Some(oid(AAAA)), Some(T));
    deleted.validity = Validity::Deleted;
    fx.ok(T, vec![deleted]).await;
    let revived = fx
        .replace_v1(T + 1, write_with(Some(oid(AAAA)), Some(T)))
        .await
        .expect("revive");
    assert_eq!(revived.core.deleted_at, None);
    assert_eq!(count(fx.pool(), "profile").await, 1);
    let mut again = write_with(Some(oid(AAAA)), Some(T));
    again.validity = Validity::Deleted;
    let soft = fx.replace_v1(T + 2, again).await.expect("soft delete");
    assert_eq!(soft.core.deleted_at, Some(EpochMillis::new(T + 2)));
    fx.close().await;
}

#[tokio::test]
async fn replace_v1_records_one_update_event_with_the_new_stamp() {
    let fx = fx().await;
    let posted = fx.ok(T, vec![write_with(Some(oid(AAAA)), Some(T))]).await;
    let mut rx = fx.feed.subscribe();
    let stored = fx
        .replace_v1(T + 7, write_with(Some(oid(AAAA)), Some(T)))
        .await
        .expect("replace");
    let batch = rx.try_recv().expect("update batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("event");
    assert_eq!(event.collection, Collection::Profile);
    assert_eq!(event.op, Op::Update);
    assert_eq!(event.id, posted[0].id);
    assert_eq!(event.srv_modified, stored.core.modified_at);
    assert_eq!(stored.core.modified_at, Some(EpochMillis::new(T + 7)));
    assert_eq!(
        profile_audit_rows(fx.pool()).await,
        [("write".to_owned(), 1), ("write".to_owned(), 1)]
    );
    fx.close().await;
}

fn assert_find_by_match_plan(plan: &str) {
    assert!(
        plan.lines().any(|line| {
            line.starts_with("SEARCH ns_profile USING")
                && line.contains("ns_profile_ns_id (ns_id_match=?)")
        }),
        "{plan}"
    );
    assert!(
        plan.lines()
            .all(|line| !line.starts_with("SCAN ns_profile")),
        "{plan}"
    );
}

/// `find_by_match` production text on 2 048 profiles, with and without `ANALYZE`: one unique-index search.
#[tokio::test]
async fn find_by_match_plan_searches_ns_profile_ns_id() {
    let fx = fx().await;
    seed_explain(&fx).await;
    let plan = query_plan_bound(fx.pool(), FIND_BY_MATCH_SQL, Some(AAAA)).await;
    assert_find_by_match_plan(&plan);
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    let plan = query_plan_bound(fx.pool(), FIND_BY_MATCH_SQL, Some(AAAA)).await;
    assert_find_by_match_plan(&plan);
    fx.close().await;
}
