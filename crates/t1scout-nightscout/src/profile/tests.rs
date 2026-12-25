//! Nightscout profile store tests (#129). One behaviour per test. Synthetic ids and payloads only.

use bson::oid::ObjectId;
use serde_json::json;
use sqlx::SqlitePool;
use t1scout_core::clock::Clock;
use t1scout_core::glucose::GlucoseUnit;
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::profile::{
    self as core, MAX_WRITE_PROFILES, ProfileInsert, ProfileStore, ProfileValues, Validity,
};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis};

use super::sql::{
    build_load_query, build_lookup_query, build_tie_rank_query, insert_rows_per_chunk, keys_json,
};
use super::*;
use crate::doc::NsId;
use crate::ids::NsIdSource;
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};
use crate::sql::ids_json;

const T: i64 = 1_768_464_000_000;
const DAY_MS: i64 = 86_400_000;
const AAAA: &str = "aaaaaaaaaaaaaaaaaaaaaaaa";
const BBBB: &str = "bbbbbbbbbbbbbbbbbbbbbbbb";
const CCCC: &str = "cccccccccccccccccccccccc";
const AAAA_UPPER: &str = "AAAAAAAAAAAAAAAAAAAAAAAA";

fn instant(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant in range")
}

fn txt<const MAX: usize>(s: &str) -> BoundedText<MAX> {
    BoundedText::new(s.to_owned()).expect("short text")
}

fn oid(hex: &str) -> NsId {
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

fn extra_json(value: serde_json::Value) -> Extra {
    let serde_json::Value::Object(map) = value else {
        panic!("not an object")
    };
    Extra::check(map, "", &mut ExtraBudget::new(&EXTRA_LIMITS)).expect("within caps")
}

fn values(valid_from: Option<i64>, units: GlucoseUnit) -> ProfileValues {
    ProfileValues {
        recorded_at: instant(T),
        valid_from: valid_from.map(instant),
        default_store: Some(txt("Synthetic")),
        units,
        stores: Vec::new(),
    }
}

fn write_with(ns_id: Option<NsId>, valid_from: Option<i64>) -> NsProfileWrite {
    NsProfileWrite {
        values: values(valid_from, GlucoseUnit::MmolL),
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

struct Fx {
    db: TestDb,
    store: NsProfileStore,
    clock: Clock,
}

async fn fx() -> Fx {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T));
    let store = NsProfileStore::new(
        db.pool.clone(),
        clock.clone(),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
    );
    Fx { db, store, clock }
}

impl Fx {
    fn pool(&self) -> &SqlitePool {
        &self.db.pool
    }

    async fn write(
        &self,
        now: i64,
        writes: Vec<NsProfileWrite>,
    ) -> Result<Vec<NsProfileWritten>, NsProfileError> {
        self.clock.set(EpochMillis::new(now));
        self.store.write(writes).await
    }

    async fn ok(&self, now: i64, writes: Vec<NsProfileWrite>) -> Vec<NsProfileWritten> {
        self.write(now, writes).await.expect("write")
    }

    async fn close(self) {
        self.db.close().await;
    }
}

async fn last(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT last FROM change_clock")
        .fetch_one(pool)
        .await
        .expect("clock")
}

async fn count(pool: &SqlitePool, table: &'static str) -> i64 {
    let sql = match table {
        "profile" => "SELECT count(*) FROM profile",
        "ns_profile" => "SELECT count(*) FROM ns_profile",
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
    let written_id: Vec<u8> = sqlx::query_scalar("SELECT id FROM profile")
        .fetch_one(fx.pool())
        .await
        .expect("id");
    let id = CoreId::from_bytes(<[u8; 16]>::try_from(written_id).expect("16 bytes"));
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
    absent.values.units = GlucoseUnit::MmolL;
    absent.units_text = None;
    let mut mmol = write_with(Some(oid(BBBB)), Some(T));
    mmol.values.units = GlucoseUnit::MmolL;
    mmol.units_text = Some(txt("mmol"));
    let mut mgdl = write_with(Some(oid(CCCC)), Some(T));
    mgdl.values.units = GlucoseUnit::MgDl;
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
                write.values.valid_from = None;
            }
            if i % 11 == 0 {
                write.validity = Validity::Deleted;
            }
            if i >= 1_800 {
                write.values.valid_from = Some(instant(T + 10_000_000));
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
    write.values.stores = vec![ProfileStore {
        name: txt("Synthetic"),
        units: GlucoseUnit::MmolL,
        dia: None,
        carbs_hr: None,
        delay: None,
        timezone: None,
        schedules: t1scout_core::profile::ProfileSchedules {
            basal: vec![t1scout_core::profile::SchedulePoint {
                seconds: t1scout_core::profile::SecondOfDay::new(0).expect("seconds"),
                value: t1scout_core::number::FiniteF64::try_from(0.8).expect("finite"),
            }],
            ..t1scout_core::profile::ProfileSchedules::default()
        },
    }];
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
    let mut tx = fx
        .pool()
        .begin_with("BEGIN IMMEDIATE")
        .await
        .expect("begin");
    core::write(
        &mut tx,
        EpochMillis::new(T + 1),
        &[ProfileInsert {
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
