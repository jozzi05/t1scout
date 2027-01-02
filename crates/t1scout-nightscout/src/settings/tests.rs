//! Settings PUT and permanent-delete store tests (#131.2, #131.3). One behaviour per test. Synthetic ids
//! and payloads only.

use std::sync::Arc;

use serde_json::{Map, Value, json};
use sqlx::{Row, SqlitePool};
use t1scout_core::app_settings::{self as core};
use t1scout_core::change_feed::{ChangeFeed, Collection, Op};
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::db::WriteTx;
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::time::EpochMillis;
use tokio::sync::broadcast::error::TryRecvError;

use super::*;
use crate::ids::NsIdSource;
use crate::pipeline::extra::{Extra, ExtraBudget, SETTINGS_EXTRA_LIMITS};

const T: i64 = 1_768_464_000_000;
const AAPS_DATE: i64 = 946_684_800_001;
const HEX: &str = "65a4f00000000000000000aa";
const HEX_UPPER: &str = "65A4F00000000000000000AA";

struct Fx {
    db: TestDb,
    store: SettingsStore,
    clock: Clock,
    feed: ChangeFeed,
}

async fn fx() -> Fx {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T));
    let feed = ChangeFeed::new();
    let store = SettingsStore::new(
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
    fn pool(&self) -> &SqlitePool {
        &self.db.pool
    }

    async fn put(
        &self,
        identifier: &str,
        doc: Value,
    ) -> Result<SettingsPutResult, SettingsStoreError> {
        self.store
            .put(
                t1scout_core::audit::test_audit_context(),
                identifier.to_owned(),
                doc,
            )
            .await
    }

    async fn find_one(
        &self,
        identifier: &str,
    ) -> Result<Option<FoundSettings>, SettingsStoreError> {
        self.store.find_one(identifier).await
    }

    async fn delete_permanent(&self, identifier: &str) -> Result<u64, SettingsStoreError> {
        self.store
            .delete_permanent(
                t1scout_core::audit::test_audit_context(),
                identifier.to_owned(),
            )
            .await
    }

    async fn close(self) {
        self.db.close().await;
    }
}

fn body() -> Value {
    json!({"date": T, "utcOffset": 0, "app": "synthetic-app"})
}

fn aaps_body() -> Value {
    json!({
        "date": AAPS_DATE,
        "utcOffset": 0,
        "app": "AAPS",
        "schemaVersion": 2,
        "signed": "synthetic"
    })
}

async fn last(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT last FROM change_clock")
        .fetch_one(pool)
        .await
        .expect("clock")
}

async fn ns_count(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM ns_app_settings")
        .fetch_one(pool)
        .await
        .expect("count")
}

async fn app_count(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM app_settings")
        .fetch_one(pool)
        .await
        .expect("count")
}

struct NsRow {
    ns_id: String,
    id_kind: i64,
    identifier: Option<String>,
    app: Option<String>,
    subject: Option<String>,
    modified_by: Option<String>,
    extra: Option<String>,
    is_read_only: Option<i64>,
    read_only: Option<i64>,
    readonly: Option<i64>,
}

fn ns_row(row: sqlx::sqlite::SqliteRow) -> NsRow {
    NsRow {
        ns_id: row.get("ns_id"),
        id_kind: row.get("id_kind"),
        identifier: row.get("identifier"),
        app: row.get("app"),
        subject: row.get("subject"),
        modified_by: row.get("modified_by"),
        extra: row.get("extra"),
        is_read_only: row.get("is_read_only"),
        read_only: row.get("read_only"),
        readonly: row.get("readonly"),
    }
}

const NS_ROW_SQL: &str = "SELECT ns_id, id_kind, identifier, app, subject, modified_by, \
     json(extra) AS extra, is_read_only, read_only, readonly FROM ns_app_settings";

async fn ns_by_identifier(pool: &SqlitePool, identifier: &str) -> NsRow {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{NS_ROW_SQL} WHERE identifier = ?1"
    )))
    .bind(identifier)
    .fetch_one(pool)
    .await
    .expect("ns row");
    ns_row(row)
}

async fn ns_count_by_ns_id(pool: &SqlitePool, ns_id: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM ns_app_settings WHERE ns_id = ?1")
        .bind(ns_id)
        .fetch_one(pool)
        .await
        .expect("count")
}

async fn core_exists(pool: &SqlitePool, id: CoreId) -> bool {
    let mut conn = pool.acquire().await.expect("acquire");
    core::get(&mut conn, id).await.expect("get").is_some()
}

async fn set_is_read_only(pool: &SqlitePool, ns_id: &str) {
    sqlx::query("UPDATE ns_app_settings SET is_read_only = 1 WHERE ns_id = ?1")
        .bind(ns_id)
        .execute(pool)
        .await
        .expect("read-only flag");
}

async fn soft_delete_id(pool: &SqlitePool, id: CoreId) {
    let mut tx = WriteTx::begin_for_tests(pool, ChangeFeed::new())
        .await
        .expect("begin");
    core::soft_delete(&mut tx, EpochMillis::new(T + 1), &DriftWarner::new(), &[id])
        .await
        .expect("soft delete");
    tx.commit().await.expect("commit");
}

async fn ns_by_ns_id(pool: &SqlitePool, ns_id: &str) -> NsRow {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{NS_ROW_SQL} WHERE ns_id = ?1"
    )))
    .bind(ns_id)
    .fetch_one(pool)
    .await
    .expect("ns row");
    ns_row(row)
}

async fn core_stamp(
    pool: &SqlitePool,
    id: CoreId,
) -> (Option<i64>, Option<i64>, Option<i64>, String) {
    let mut conn = pool.acquire().await.expect("acquire");
    let row = core::get(&mut conn, id).await.expect("get").expect("row");
    (
        row.modified_at.map(EpochMillis::get),
        row.server_created_at.map(EpochMillis::get),
        row.deleted_at.map(EpochMillis::get),
        row.values.app_key.as_str().to_owned(),
    )
}

fn extra_json(text: &Option<String>) -> Value {
    match text {
        Some(text) => serde_json::from_str(text).expect("extra json"),
        None => json!({}),
    }
}

struct Seed<'a> {
    identifier: Option<&'a str>,
    ns_id: &'a str,
    id_kind: i64,
    app_key: &'a str,
    extra: Option<&'a str>,
    stamps: (Option<i64>, Option<i64>, Option<i64>),
}

async fn seed(pool: &SqlitePool, row: Seed<'_>) -> CoreId {
    let n = u64::try_from(ns_count(pool).await).expect("count fits");
    let id = IdSource::sequence(1, n + 100).next_id();
    sqlx::query(
        "INSERT INTO app_settings (id, modified_at, server_created_at, deleted_at, app_key) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(id.as_bytes().to_vec())
    .bind(row.stamps.0)
    .bind(row.stamps.1)
    .bind(row.stamps.2)
    .bind(row.app_key)
    .execute(pool)
    .await
    .expect("core seed");
    sqlx::query(
        "INSERT INTO ns_app_settings \
         (app_settings_id, ns_id, id_kind, identifier, app, extra) \
         VALUES (?1, ?2, ?3, ?4, 'synthetic-app', jsonb(?5))",
    )
    .bind(id.as_bytes().to_vec())
    .bind(row.ns_id)
    .bind(row.id_kind)
    .bind(row.identifier)
    .bind(row.extra)
    .execute(pool)
    .await
    .expect("ns seed");
    id
}

fn seed_row<'a>(
    identifier: Option<&'a str>,
    ns_id: &'a str,
    id_kind: i64,
    app_key: &'a str,
    extra: Option<&'a str>,
) -> Seed<'a> {
    Seed {
        identifier,
        ns_id,
        id_kind,
        app_key,
        extra,
        stamps: (Some(T), Some(T), None),
    }
}

fn sized_unknown(bytes: usize) -> Value {
    // After prepare, extra key order is insertion order of the remaining map: unknown keys stay where the
    // body had them, then `date` / `utcOffset` / `eventType` / `device` are appended. This body therefore
    // serialises as `{"k":…,"date":…,"utcOffset":…}`. The 1 MiB cap is on that compact text.
    let overhead = json!({"k": "", "date": T, "utcOffset": 0})
        .to_string()
        .len();
    json!({
        "date": T,
        "utcOffset": 0,
        "app": "synthetic-app",
        "k": "x".repeat(bytes.saturating_sub(overhead))
    })
}

fn keys_object(n: usize) -> Map<String, Value> {
    (0..n).map(|i| (format!("k{i}"), json!(0))).collect()
}

#[tokio::test]
async fn put_path_identifier_overwrites_body_and_keeps_markup_in_extra() {
    let fx = fx().await;
    let mut doc = body();
    doc["identifier"] = json!("other");
    doc["note"] = json!("<b>x</b>");
    let result = fx.put("aaps", doc).await.expect("put");
    let SettingsPutResult::Created { id, .. } = result else {
        panic!("created");
    };
    let ns = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(ns.identifier.as_deref(), Some("aaps"));
    assert_eq!(core_stamp(fx.pool(), id).await.3, "aaps");
    assert_eq!(extra_json(&ns.extra)["note"], json!("<b>x</b>"));
    fx.close().await;
}

#[tokio::test]
async fn put_lookup_matches_identifier_and_not_empty_or_fallback_fields() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("insert");
    let mut updated = body();
    updated["schemaVersion"] = json!(2);
    let result = fx.put("aaps", updated).await.expect("replace");
    assert!(matches!(result, SettingsPutResult::Replaced { .. }));
    assert_eq!(
        extra_json(&ns_by_identifier(fx.pool(), "aaps").await.extra)["schemaVersion"],
        json!(2)
    );

    seed(
        fx.pool(),
        seed_row(
            None,
            "other-id",
            1,
            "other-id",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    fx.put("fresh", body()).await.expect("insert other");
    assert_eq!(ns_count(fx.pool()).await, 3);

    seed(
        fx.pool(),
        seed_row(
            Some(""),
            "empty-id",
            1,
            "empty-id",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    let created = fx.put("empty-id", body()).await.expect("no empty fallback");
    assert!(matches!(created, SettingsPutResult::Created { .. }));
    assert_eq!(
        ns_by_ns_id(fx.pool(), "empty-id")
            .await
            .identifier
            .as_deref(),
        Some("")
    );

    seed(
        fx.pool(),
        seed_row(
            Some("dated"),
            "dated-id",
            1,
            "dated",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    let fallback = fx
        .put("no-fallback", body())
        .await
        .expect("no date+app fallback");
    assert!(matches!(fallback, SettingsPutResult::Created { .. }));
    fx.close().await;
}

#[tokio::test]
async fn put_inserts_into_empty_table_with_equal_stamps_and_unknown_keys() {
    let fx = fx().await;
    let mut doc = body();
    doc["schemaVersion"] = json!(2);
    let result = fx.put("aaps", doc).await.expect("put");
    let SettingsPutResult::Created { id, modified_at } = result else {
        panic!("created");
    };
    assert_eq!(modified_at.get(), T);
    assert_eq!(ns_count(fx.pool()).await, 1);
    let stamps = core_stamp(fx.pool(), id).await;
    assert_eq!(stamps.0, Some(T));
    assert_eq!(stamps.1, Some(T));
    assert_eq!(
        extra_json(&ns_by_identifier(fx.pool(), "aaps").await.extra)["schemaVersion"],
        json!(2)
    );
    fx.close().await;
}

#[tokio::test]
async fn put_without_body_id_generates_object_id() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("put");
    let ns = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(ns.id_kind, 0);
    assert_eq!(ns.ns_id.len(), 24);
    assert!(
        ns.ns_id
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    );
    fx.close().await;
}

#[tokio::test]
async fn put_null_body_id_generates_object_id() {
    let fx = fx().await;
    let mut doc = body();
    doc["_id"] = Value::Null;
    fx.put("aaps", doc).await.expect("put");
    let ns = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(ns.id_kind, 0);
    assert_eq!(ns.ns_id.len(), 24);
    assert!(
        ns.ns_id
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    );
    fx.close().await;
}

#[tokio::test]
async fn put_24_hex_string_id_stays_string() {
    let fx = fx().await;
    let mut doc = body();
    doc["_id"] = json!(HEX);
    fx.put("aaps", doc).await.expect("put");
    let ns = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(ns.id_kind, 1);
    assert_eq!(ns.ns_id, HEX);
    fx.close().await;
}

#[tokio::test]
async fn put_replace_keeps_stored_ns_id_and_ignores_body_id() {
    let fx = fx().await;
    let mut first = body();
    first["_id"] = json!("stored-id");
    fx.put("aaps", first).await.expect("insert");
    let mut second = body();
    second["_id"] = json!("different-id");
    let result = fx.put("aaps", second).await.expect("replace");
    assert!(matches!(result, SettingsPutResult::Replaced { .. }));
    assert_eq!(ns_by_identifier(fx.pool(), "aaps").await.ns_id, "stored-id");
    fx.close().await;
}

#[tokio::test]
async fn put_matches_null_identifier_via_id_fallback() {
    let fx = fx().await;
    seed(
        fx.pool(),
        seed_row(
            None,
            "aaps",
            1,
            "aaps",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    let result = fx.put("aaps", body()).await.expect("replace");
    assert!(matches!(result, SettingsPutResult::Replaced { .. }));
    assert_eq!(ns_count(fx.pool()).await, 1);
    fx.close().await;
}

#[tokio::test]
async fn put_id_fallback_writes_path_identifier() {
    let fx = fx().await;
    seed(
        fx.pool(),
        seed_row(
            None,
            "aaps",
            1,
            "aaps",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    fx.put("aaps", body()).await.expect("replace");
    let ns = ns_by_ns_id(fx.pool(), "aaps").await;
    assert_eq!(ns.identifier.as_deref(), Some("aaps"));
    assert_eq!(ns.ns_id, "aaps");
    fx.close().await;
}

#[tokio::test]
async fn put_insert_colliding_ns_id_is_duplicate() {
    let fx = fx().await;
    let mut first = body();
    first["_id"] = json!("shared-id");
    fx.put("one", first).await.expect("insert");
    let mut second = body();
    second["_id"] = json!("shared-id");
    let err = fx.put("two", second).await.expect_err("duplicate");
    assert!(matches!(err, SettingsStoreError::DuplicateId), "{err:?}");
    assert_eq!(ns_count(fx.pool()).await, 1);
    assert_eq!(app_count(fx.pool()).await, 1);
    assert_eq!(last(fx.pool()).await, T);
    fx.close().await;
}

#[tokio::test]
async fn put_soft_deleted_is_gone_and_row_stays_deleted() {
    let fx = fx().await;
    let mut doc = body();
    doc["keep"] = json!(1);
    let SettingsPutResult::Created { id, .. } = fx.put("aaps", doc).await.expect("insert") else {
        panic!("created");
    };
    let extra_before = ns_by_identifier(fx.pool(), "aaps").await.extra;
    let mut tx = WriteTx::begin_for_tests(fx.pool(), ChangeFeed::new())
        .await
        .expect("begin");
    core::soft_delete(&mut tx, EpochMillis::new(T + 1), &DriftWarner::new(), &[id])
        .await
        .expect("soft delete");
    tx.commit().await.expect("commit");
    let err = fx.put("aaps", body()).await.expect_err("gone");
    assert!(matches!(err, SettingsStoreError::Gone), "{err:?}");
    assert!(core_stamp(fx.pool(), id).await.2.is_some());
    assert_eq!(
        ns_by_identifier(fx.pool(), "aaps").await.extra,
        extra_before
    );
    fx.close().await;
}

#[tokio::test]
async fn store_get_returns_modified_at_and_keeps_imported_null() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("insert");
    let got = fx
        .store
        .get_put_target("aaps")
        .await
        .expect("get")
        .expect("row");
    assert_eq!(got.modified_at.map(EpochMillis::get), Some(T));

    seed(
        fx.pool(),
        Seed {
            identifier: Some("imported"),
            ns_id: "imported-id",
            id_kind: 1,
            app_key: "imported",
            extra: Some(&format!(r#"{{"date":{T}}}"#)),
            stamps: (None, None, None),
        },
    )
    .await;
    let imported = fx
        .store
        .get_put_target("imported")
        .await
        .expect("get")
        .expect("row");
    assert_eq!(imported.modified_at, None);
    fx.close().await;
}

#[tokio::test]
async fn put_replace_drops_unsent_extra_keys_and_keeps_id_and_created() {
    let fx = fx().await;
    let mut first = body();
    first["keep"] = json!("old");
    first["_id"] = json!("keep-id");
    let SettingsPutResult::Created { id, .. } = fx.put("aaps", first).await.expect("insert") else {
        panic!("created");
    };
    fx.clock.set(EpochMillis::new(T + 10));
    fx.put("aaps", body()).await.expect("replace");
    let extra = extra_json(&ns_by_identifier(fx.pool(), "aaps").await.extra);
    assert!(extra.get("keep").is_none());
    assert_eq!(ns_by_identifier(fx.pool(), "aaps").await.ns_id, "keep-id");
    assert_eq!(core_stamp(fx.pool(), id).await.1, Some(T));
    fx.close().await;
}

#[tokio::test]
async fn put_stored_is_read_only_is_rejected_and_clock_unchanged() {
    let fx = fx().await;
    let mut doc = body();
    doc["isReadOnly"] = json!(true);
    fx.put("aaps", doc).await.expect("insert");
    let before = ns_by_identifier(fx.pool(), "aaps").await;
    let clock = last(fx.pool()).await;
    let err = fx.put("aaps", body()).await.expect_err("read only");
    assert!(matches!(err, SettingsStoreError::ReadOnly), "{err:?}");
    let after = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(after.extra, before.extra);
    assert_eq!(after.is_read_only, Some(1));
    assert_eq!(last(fx.pool()).await, clock);
    fx.close().await;
}

#[tokio::test]
async fn put_stored_read_only_flag_is_rejected() {
    let fx = fx().await;
    let mut doc = body();
    doc["readOnly"] = json!(true);
    fx.put("aaps", doc).await.expect("insert");
    let before = ns_by_identifier(fx.pool(), "aaps").await.extra;
    let err = fx.put("aaps", body()).await.expect_err("read only");
    assert!(matches!(err, SettingsStoreError::ReadOnly), "{err:?}");
    assert_eq!(ns_by_identifier(fx.pool(), "aaps").await.extra, before);
    fx.close().await;
}

#[tokio::test]
async fn put_stored_readonly_flag_is_rejected() {
    let fx = fx().await;
    let mut doc = body();
    doc["readonly"] = json!(true);
    fx.put("aaps", doc).await.expect("insert");
    let before = ns_by_identifier(fx.pool(), "aaps").await.extra;
    let err = fx.put("aaps", body()).await.expect_err("read only");
    assert!(matches!(err, SettingsStoreError::ReadOnly), "{err:?}");
    assert_eq!(ns_by_identifier(fx.pool(), "aaps").await.extra, before);
    fx.close().await;
}

#[tokio::test]
async fn put_date_and_app_change_fails_on_date_first_and_omitting_app_replaces() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("insert");
    let before = ns_by_identifier(fx.pool(), "aaps").await;
    let mut changed = body();
    changed["date"] = json!(T + 1);
    changed["app"] = json!("other-app");
    let err = fx.put("aaps", changed).await.expect_err("immutable");
    assert!(
        matches!(err, SettingsStoreError::Immutable { field: "date" }),
        "{err:?}"
    );
    assert_eq!(
        ns_by_identifier(fx.pool(), "aaps").await.extra,
        before.extra
    );
    assert_eq!(ns_by_identifier(fx.pool(), "aaps").await.app, before.app);

    let omitted = json!({"date": T, "utcOffset": 0, "schemaVersion": 3});
    let result = fx.put("aaps", omitted).await.expect("omit app");
    assert!(matches!(result, SettingsPutResult::Replaced { .. }));
    fx.close().await;
}

#[tokio::test]
async fn put_sends_app_when_stored_app_is_missing() {
    let fx = fx().await;
    seed(
        fx.pool(),
        seed_row(
            Some("aaps"),
            "seed-app",
            1,
            "aaps",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    sqlx::query("UPDATE ns_app_settings SET app = NULL WHERE identifier = 'aaps'")
        .execute(fx.pool())
        .await
        .expect("clear app");
    let result = fx.put("aaps", body()).await.expect("replace");
    assert!(matches!(result, SettingsPutResult::Replaced { .. }));
    fx.close().await;
}

#[tokio::test]
async fn aaps_shaped_put_twice_replaces_and_keeps_created() {
    let fx = fx().await;
    let first = fx.put("aaps", aaps_body()).await.expect("insert");
    let SettingsPutResult::Created { id, .. } = first else {
        panic!("created");
    };
    fx.clock.set(EpochMillis::new(T + 5));
    let second = fx.put("aaps", aaps_body()).await.expect("replace");
    assert!(matches!(second, SettingsPutResult::Replaced { .. }));
    let stamps = core_stamp(fx.pool(), id).await;
    assert_eq!(stamps.1, Some(T));
    assert_eq!(stamps.0, Some(T + 5));
    let ns = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(ns.app.as_deref(), Some("AAPS"));
    let extra = extra_json(&ns.extra);
    assert_eq!(extra["date"], json!(AAPS_DATE));
    assert_eq!(extra["utcOffset"], json!(0));
    fx.close().await;
}

#[tokio::test]
async fn put_utc_offset_integer_zero_equals_float_zero() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("insert");
    let mut second = body();
    second["utcOffset"] = json!(0.0);
    let result = fx.put("aaps", second).await.expect("float zero");
    assert!(matches!(result, SettingsPutResult::Replaced { .. }));
    fx.close().await;
}

#[tokio::test]
async fn put_date_as_object_is_immutable() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("insert");
    let before = ns_by_identifier(fx.pool(), "aaps").await.extra;
    let mut second = body();
    second["date"] = json!({"n": 1});
    let err = fx.put("aaps", second).await.expect_err("immutable");
    assert!(
        matches!(err, SettingsStoreError::Immutable { field: "date" }),
        "{err:?}"
    );
    assert_eq!(ns_by_identifier(fx.pool(), "aaps").await.extra, before);
    fx.close().await;
}

#[tokio::test]
async fn put_different_srv_created_is_immutable() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("insert");
    let before = ns_by_identifier(fx.pool(), "aaps").await.extra;
    let mut second = body();
    second["srvCreated"] = json!(T + 99);
    let err = fx.put("aaps", second).await.expect_err("immutable");
    assert!(
        matches!(
            err,
            SettingsStoreError::Immutable {
                field: "srvCreated"
            }
        ),
        "{err:?}"
    );
    assert_eq!(ns_by_identifier(fx.pool(), "aaps").await.extra, before);
    fx.close().await;
}

#[tokio::test]
async fn put_same_srv_created_replaces() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("insert");
    let mut second = body();
    second["srvCreated"] = json!(T);
    let result = fx.put("aaps", second).await.expect("replace");
    assert!(matches!(result, SettingsPutResult::Replaced { .. }));
    fx.close().await;
}

#[tokio::test]
async fn put_lowercase_path_against_uppercase_string_id_is_immutable_identifier() {
    let fx = fx().await;
    seed(
        fx.pool(),
        seed_row(
            None,
            HEX_UPPER,
            1,
            HEX_UPPER,
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    let before = ns_by_ns_id(fx.pool(), HEX_UPPER).await;
    let err = fx
        .put(&HEX.to_ascii_lowercase(), body())
        .await
        .expect_err("immutable");
    assert!(
        matches!(
            err,
            SettingsStoreError::Immutable {
                field: "identifier"
            }
        ),
        "{err:?}"
    );
    let after = ns_by_ns_id(fx.pool(), HEX_UPPER).await;
    assert_eq!(after.identifier, before.identifier);
    assert_eq!(after.extra, before.extra);
    fx.close().await;
}

#[tokio::test]
async fn put_missing_stored_utc_offset_is_immutable() {
    let fx = fx().await;
    seed(
        fx.pool(),
        seed_row(
            Some("aaps"),
            "no-offset",
            1,
            "aaps",
            Some(&format!(r#"{{"date":{T}}}"#)),
        ),
    )
    .await;
    let err = fx.put("aaps", body()).await.expect_err("immutable");
    assert!(
        matches!(err, SettingsStoreError::Immutable { field: "utcOffset" }),
        "{err:?}"
    );
    fx.close().await;
}

#[tokio::test]
async fn put_unknown_nested_fields_round_trip() {
    let fx = fx().await;
    let mut doc = body();
    doc["nested"] = json!({"a": [1, {"b": true}], "c": null});
    fx.put("aaps", doc).await.expect("insert");
    let extra = extra_json(&ns_by_identifier(fx.pool(), "aaps").await.extra);
    assert_eq!(extra["nested"], json!({"a": [1, {"b": true}], "c": null}));
    fx.close().await;
}

#[tokio::test]
async fn put_settings_extra_one_mib_cap() {
    let fx = fx().await;
    fx.put("aaps", sized_unknown(1_048_576))
        .await
        .expect("exactly 1 MiB");
    assert_eq!(ns_count(fx.pool()).await, 1);
    let err = fx
        .put("other", sized_unknown(1_048_577))
        .await
        .expect_err("over cap");
    assert!(matches!(err, SettingsStoreError::Extra { .. }), "{err:?}");
    assert_eq!(ns_count(fx.pool()).await, 1);
    fx.close().await;
}

#[tokio::test]
async fn put_settings_extra_key_caps() {
    let fx = fx().await;
    // extra holds date, utcOffset and the unknown keys.
    let mut ok = body();
    for (k, v) in keys_object(4_094) {
        ok[k] = v;
    }
    fx.put("aaps", ok).await.expect("4096 keys");
    let mut over = body();
    for (k, v) in keys_object(4_095) {
        over[k] = v;
    }
    let err = fx.put("over", over).await.expect_err("4097");
    assert!(matches!(err, SettingsStoreError::Extra { .. }), "{err:?}");
    let mut nested = body();
    nested["wrap"] = Value::Object(keys_object(4_097));
    let err = fx.put("nested", nested).await.expect_err("nested 4097");
    assert!(matches!(err, SettingsStoreError::Extra { .. }), "{err:?}");
    assert_eq!(ns_count(fx.pool()).await, 1);
    fx.close().await;
}

fn extra_without_app(doc: &Value) -> Map<String, Value> {
    match doc.clone() {
        Value::Object(mut map) => {
            map.shift_remove("app");
            map.shift_remove("identifier");
            map
        }
        _ => panic!("object"),
    }
}

/// Cold-config `signed` text: dozens of `syncedPrefs` keys and tens of KiB synthetic preference strings.
fn cold_signed() -> String {
    let mut prefs = Map::new();
    prefs.insert("QuickWizard".to_owned(), json!("x".repeat(24 * 1024)));
    prefs.insert(
        "local_profile_data".to_owned(),
        json!("y".repeat(32 * 1024)),
    );
    prefs.insert("AUTOMATION_EVENTS".to_owned(), json!("z".repeat(28 * 1024)));
    prefs.insert("temp_target_presets".to_owned(), json!("[]"));
    prefs.insert("scene_definitions".to_owned(), json!("[]"));
    prefs.insert("insulin_configuration".to_owned(), json!("{}"));
    for i in 0..24 {
        prefs.insert(format!("pref_{i}"), json!(format!("v{i}")));
    }
    json!({
        "signedAt": 1,
        "runningConfig": {
            "syncedPrefs": prefs,
            "pump": "synthetic",
            "version": "0.0.0-synthetic",
            "authorizedClients": []
        }
    })
    .to_string()
}

#[tokio::test]
async fn aaps_cold_config_fixture_passes_settings_extra_limits() {
    let fx = fx().await;
    let cold = json!({
        "date": AAPS_DATE,
        "utcOffset": 0,
        "app": "AAPS",
        "schemaVersion": 2,
        "signed": cold_signed(),
        "signature": "c3ludGhldGlj"
    });
    Extra::check(
        extra_without_app(&cold),
        "",
        &mut ExtraBudget::new(&SETTINGS_EXTRA_LIMITS),
    )
    .expect("caps");
    fx.put("aaps", cold).await.expect("put fixture");
    assert_eq!(ns_count(fx.pool()).await, 1);
    fx.close().await;
}

#[tokio::test]
async fn aaps_hot_state_fixture_passes_settings_extra_limits() {
    let fx = fx().await;
    let hot = json!({
        "date": AAPS_DATE,
        "utcOffset": 0,
        "app": "AAPS",
        "schemaVersion": 2,
        "signed": "{\"runningConfig\":{\"eatReminder\":false}}"
    });
    Extra::check(
        extra_without_app(&hot),
        "",
        &mut ExtraBudget::new(&SETTINGS_EXTRA_LIMITS),
    )
    .expect("caps");
    fx.put("aaps-state", hot).await.expect("put fixture");
    assert_eq!(ns_count(fx.pool()).await, 1);
    fx.close().await;
}

#[tokio::test]
async fn aaps_pairing_offer_fixture_passes_settings_extra_limits() {
    let fx = fx().await;
    let offer = json!({
        "date": AAPS_DATE,
        "utcOffset": 0,
        "app": "AAPS",
        "schemaVersion": 1,
        "offer": {
            "schemaVersion": 1,
            "clientId": "synthetic-client",
            "expiresAt": T,
            "kdfSaltB64": "AAAAAAAAAAAAAAAAAAAAAA==",
            "ivB64": "AAAAAAAAAAAAAAAA",
            "wrappedB64": "c3ludGhldGlj"
        }
    });
    Extra::check(
        extra_without_app(&offer),
        "",
        &mut ExtraBudget::new(&SETTINGS_EXTRA_LIMITS),
    )
    .expect("caps");
    fx.put("aaps_clientcontrol_offer_synthetic", offer)
        .await
        .expect("put fixture");
    assert_eq!(ns_count(fx.pool()).await, 1);
    fx.close().await;
}

async fn query_plan(pool: &SqlitePool, sql: &str, identifier: &str, key: &str) -> String {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")))
        .bind(identifier)
        .bind(key)
        .fetch_all(pool)
        .await
        .expect("EXPLAIN");
    rows.iter()
        .map(|row| row.get::<String, _>("detail"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_ns_lookup_plan(plan: &str) {
    assert!(
        plan.lines().any(|line| line.starts_with(
            "SEARCH ns_app_settings USING INDEX ns_app_settings_identifier (identifier=?)"
        )),
        "{plan}"
    );
    assert!(
        plan.lines().any(|line| line.starts_with(
            "SEARCH ns_app_settings USING INDEX ns_app_settings_ns_id (ns_id_match=?)"
        )),
        "{plan}"
    );
    assert!(
        !plan
            .lines()
            .any(|line| line.starts_with("SCAN ns_app_settings")),
        "{plan}"
    );
    assert!(
        !plan.lines().any(|line| line.contains("SCAN app_settings")),
        "{plan}"
    );
    assert!(!plan.to_ascii_lowercase().contains("join"), "{plan}");
}

async fn populate_ns(pool: &SqlitePool, n: i64) {
    sqlx::query(
        "INSERT INTO app_settings (id, modified_at, server_created_at, app_key)
         WITH RECURSIVE seq(i) AS (
           SELECT 0 UNION ALL SELECT i + 1 FROM seq WHERE i + 1 < ?1
         )
         SELECT unhex(printf('%032x', i)), ?2, ?2, printf('k%d', i) FROM seq",
    )
    .bind(n)
    .bind(T)
    .execute(pool)
    .await
    .expect("core populate");
    sqlx::query(
        "INSERT INTO ns_app_settings (app_settings_id, ns_id, id_kind, identifier)
         SELECT id, printf('id-%d', rowid), 1,
                CASE WHEN rowid % 2 = 0 THEN printf('k%d', rowid) ELSE NULL END
         FROM app_settings",
    )
    .execute(pool)
    .await
    .expect("ns populate");
}

#[tokio::test]
async fn explain_put_lookup_uses_identifier_and_ns_id_indexes() {
    let fx = fx().await;
    populate_ns(fx.pool(), 2_000).await;
    let plan = query_plan(fx.pool(), PUT_LOOKUP_SQL, "aaps", "aaps").await;
    assert_ns_lookup_plan(&plan);
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    let stats: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sqlite_stat1 WHERE tbl = 'ns_app_settings'")
            .fetch_one(fx.pool())
            .await
            .expect("stat");
    assert!(stats > 0);
    let plan = query_plan(fx.pool(), PUT_LOOKUP_SQL, "aaps", "aaps").await;
    assert_ns_lookup_plan(&plan);
    fx.close().await;
}

#[tokio::test]
async fn put_uppercase_path_against_object_id_is_immutable_identifier() {
    let fx = fx().await;
    seed(
        fx.pool(),
        seed_row(
            None,
            HEX,
            0,
            HEX,
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    let clock = last(fx.pool()).await;
    let err = fx.put(HEX_UPPER, body()).await.expect_err("immutable");
    assert!(
        matches!(
            err,
            SettingsStoreError::Immutable {
                field: "identifier"
            }
        ),
        "{err:?}"
    );
    assert_eq!(ns_by_ns_id(fx.pool(), HEX).await.identifier, None);
    assert_eq!(last(fx.pool()).await, clock);
    fx.close().await;
}

#[tokio::test]
async fn put_is_valid_false_on_valid_row_is_immutable() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("insert");
    let before = ns_by_identifier(fx.pool(), "aaps").await.extra;
    let mut second = body();
    second["isValid"] = json!(false);
    let err = fx.put("aaps", second).await.expect_err("immutable");
    assert!(
        matches!(err, SettingsStoreError::Immutable { field: "isValid" }),
        "{err:?}"
    );
    assert_eq!(ns_by_identifier(fx.pool(), "aaps").await.extra, before);
    fx.close().await;
}

#[tokio::test]
async fn put_is_valid_true_on_valid_row_replaces() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("insert");
    let mut second = body();
    second["isValid"] = json!(true);
    let result = fx.put("aaps", second).await.expect("replace");
    assert!(matches!(result, SettingsPutResult::Replaced { .. }));
    fx.close().await;
}

#[tokio::test]
async fn put_subject_against_null_column_is_immutable() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("insert");
    let before = ns_by_identifier(fx.pool(), "aaps").await.extra;
    let mut second = body();
    second["subject"] = json!("synthetic-subject");
    let err = fx.put("aaps", second).await.expect_err("immutable");
    assert!(
        matches!(err, SettingsStoreError::Immutable { field: "subject" }),
        "{err:?}"
    );
    assert_eq!(ns_by_identifier(fx.pool(), "aaps").await.extra, before);
    fx.close().await;
}

#[tokio::test]
async fn put_does_not_match_other_identifier_with_same_id() {
    let fx = fx().await;
    seed(
        fx.pool(),
        seed_row(
            Some("other"),
            "aaps",
            1,
            "other",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    let result = fx.put("aaps", body()).await.expect("insert");
    assert!(matches!(result, SettingsPutResult::Created { .. }));
    assert_eq!(ns_count(fx.pool()).await, 2);
    assert_eq!(
        ns_by_identifier(fx.pool(), "other")
            .await
            .identifier
            .as_deref(),
        Some("other")
    );
    let created = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(created.id_kind, 0);
    fx.close().await;
}

#[tokio::test]
async fn put_duplicate_identifier_replaces_object_id_row() {
    let fx = fx().await;
    seed(
        fx.pool(),
        seed_row(
            Some("aaps"),
            HEX,
            0,
            "aaps",
            Some(&format!(r#"{{"date":{T},"utcOffset":0,"keep":"oid"}}"#)),
        ),
    )
    .await;
    seed(
        fx.pool(),
        seed_row(
            Some("aaps"),
            "string-id",
            1,
            "aaps",
            Some(&format!(r#"{{"date":{T},"utcOffset":0,"keep":"str"}}"#)),
        ),
    )
    .await;
    fx.put("aaps", body()).await.expect("replace object id");
    let oid = ns_by_ns_id(fx.pool(), HEX).await;
    let string = ns_by_ns_id(fx.pool(), "string-id").await;
    assert!(extra_json(&oid.extra).get("keep").is_none());
    assert_eq!(extra_json(&string.extra)["keep"], json!("str"));
    fx.close().await;
}

#[tokio::test]
async fn put_soft_deleted_and_read_only_is_gone() {
    let fx = fx().await;
    let mut doc = body();
    doc["isReadOnly"] = json!(true);
    let SettingsPutResult::Created { id, .. } = fx.put("aaps", doc).await.expect("insert") else {
        panic!("created");
    };
    let mut tx = WriteTx::begin_for_tests(fx.pool(), ChangeFeed::new())
        .await
        .expect("begin");
    core::soft_delete(&mut tx, EpochMillis::new(T + 1), &DriftWarner::new(), &[id])
        .await
        .expect("soft delete");
    tx.commit().await.expect("commit");
    let err = fx.put("aaps", body()).await.expect_err("gone");
    assert!(matches!(err, SettingsStoreError::Gone), "{err:?}");
    assert!(core_stamp(fx.pool(), id).await.2.is_some());
    fx.close().await;
}

#[tokio::test]
async fn ns_app_settings_table_is_strict_with_identifier_and_ns_id_indexes() {
    let db = test_db::open().await;
    let strict: i64 =
        sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = 'ns_app_settings'")
            .fetch_one(&db.pool)
            .await
            .expect("table");
    assert_eq!(strict, 1);
    let indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('ns_app_settings') ORDER BY name")
            .fetch_all(&db.pool)
            .await
            .expect("indexes");
    assert!(indexes.iter().any(|n| n == "ns_app_settings_identifier"));
    assert!(indexes.iter().any(|n| n == "ns_app_settings_ns_id"));
    db.close().await;
}

async fn assert_rejected_without_write(
    fx: &Fx,
    identifier: &str,
    doc: Value,
    pred: impl FnOnce(&SettingsStoreError) -> bool,
) {
    let clock = last(fx.pool()).await;
    let err = fx.put(identifier, doc).await.expect_err("rejected");
    assert!(pred(&err), "{err:?}");
    assert_eq!(ns_count(fx.pool()).await, 0);
    assert_eq!(app_count(fx.pool()).await, 0);
    assert_eq!(last(fx.pool()).await, clock);
}

#[tokio::test]
async fn put_empty_identifier_is_rejected_without_write() {
    let fx = fx().await;
    assert_rejected_without_write(&fx, "", body(), |err| {
        matches!(err, SettingsStoreError::EmptyIdentifier)
    })
    .await;
    fx.close().await;
}

#[tokio::test]
async fn put_non_object_body_is_rejected_without_write() {
    let fx = fx().await;
    assert_rejected_without_write(&fx, "aaps", json!(["not", "an", "object"]), |err| {
        matches!(err, SettingsStoreError::NotObject)
    })
    .await;
    fx.close().await;
}

#[tokio::test]
async fn put_app_over_1024_is_rejected_without_write() {
    let fx = fx().await;
    let mut doc = body();
    doc["app"] = json!("a".repeat(1_025));
    assert_rejected_without_write(&fx, "aaps", doc, |err| {
        matches!(err, SettingsStoreError::TooLong)
    })
    .await;
    fx.close().await;
}

#[tokio::test]
async fn put_subject_over_256_is_rejected_without_write() {
    let fx = fx().await;
    let mut doc = body();
    doc["subject"] = json!("s".repeat(257));
    assert_rejected_without_write(&fx, "aaps", doc, |err| {
        matches!(err, SettingsStoreError::TooLong)
    })
    .await;
    fx.close().await;
}

#[tokio::test]
async fn put_modified_by_over_256_is_rejected_without_write() {
    let fx = fx().await;
    let mut doc = body();
    doc["modifiedBy"] = json!("m".repeat(257));
    assert_rejected_without_write(&fx, "aaps", doc, |err| {
        matches!(err, SettingsStoreError::TooLong)
    })
    .await;
    fx.close().await;
}

#[tokio::test]
async fn put_path_identifier_over_1024_is_rejected_without_write() {
    let fx = fx().await;
    assert_rejected_without_write(&fx, &"i".repeat(1_025), body(), |err| {
        matches!(err, SettingsStoreError::TooLong)
    })
    .await;
    fx.close().await;
}

#[tokio::test]
async fn put_non_string_app_stays_in_extra_and_column_is_null() {
    let fx = fx().await;
    let mut doc = body();
    doc["app"] = json!(1);
    fx.put("aaps", doc).await.expect("insert");
    let ns = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(ns.app, None);
    assert_eq!(extra_json(&ns.extra)["app"], json!(1));
    fx.close().await;
}

#[tokio::test]
async fn put_non_string_subject_stays_in_extra_and_column_is_null() {
    let fx = fx().await;
    let mut doc = body();
    doc["subject"] = json!(true);
    fx.put("aaps", doc).await.expect("insert");
    let ns = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(ns.subject, None);
    assert_eq!(extra_json(&ns.extra)["subject"], json!(true));
    fx.close().await;
}

#[tokio::test]
async fn put_non_string_modified_by_stays_in_extra_and_column_is_null() {
    let fx = fx().await;
    let mut doc = body();
    doc["modifiedBy"] = json!({"n": 1});
    fx.put("aaps", doc).await.expect("insert");
    let ns = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(ns.modified_by, None);
    assert_eq!(extra_json(&ns.extra)["modifiedBy"], json!({"n": 1}));
    fx.close().await;
}

#[tokio::test]
async fn put_non_bool_is_read_only_stays_in_extra_and_column_is_null() {
    let fx = fx().await;
    let mut doc = body();
    doc["isReadOnly"] = json!("true");
    fx.put("aaps", doc).await.expect("insert");
    let ns = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(ns.is_read_only, None);
    assert_eq!(extra_json(&ns.extra)["isReadOnly"], json!("true"));
    fx.close().await;
}

#[tokio::test]
async fn put_non_bool_read_only_stays_in_extra_and_column_is_null() {
    let fx = fx().await;
    let mut doc = body();
    doc["readOnly"] = json!(1);
    fx.put("aaps", doc).await.expect("insert");
    let ns = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(ns.read_only, None);
    assert_eq!(extra_json(&ns.extra)["readOnly"], json!(1));
    fx.close().await;
}

#[tokio::test]
async fn put_non_bool_readonly_stays_in_extra_and_column_is_null() {
    let fx = fx().await;
    let mut doc = body();
    doc["readonly"] = json!("yes");
    fx.put("aaps", doc).await.expect("insert");
    let ns = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(ns.readonly, None);
    assert_eq!(extra_json(&ns.extra)["readonly"], json!("yes"));
    fx.close().await;
}

#[tokio::test]
async fn put_non_string_body_id_is_invalid_without_write() {
    let fx = fx().await;
    let mut doc = body();
    doc["_id"] = json!(1);
    assert_rejected_without_write(&fx, "aaps", doc, |err| {
        matches!(err, SettingsStoreError::InvalidId)
    })
    .await;
    fx.close().await;
}

#[tokio::test]
async fn put_empty_body_id_is_invalid_without_write() {
    let fx = fx().await;
    let mut doc = body();
    doc["_id"] = json!("");
    assert_rejected_without_write(&fx, "aaps", doc, |err| {
        matches!(err, SettingsStoreError::InvalidId)
    })
    .await;
    fx.close().await;
}

#[tokio::test]
async fn put_body_id_over_1024_is_invalid_without_write() {
    let fx = fx().await;
    let mut doc = body();
    doc["_id"] = json!("i".repeat(1_025));
    assert_rejected_without_write(&fx, "aaps", doc, |err| {
        matches!(err, SettingsStoreError::InvalidId)
    })
    .await;
    fx.close().await;
}

#[tokio::test]
async fn put_same_non_string_subject_resent_replaces() {
    let fx = fx().await;
    let mut first = body();
    first["subject"] = json!(true);
    fx.put("aaps", first).await.expect("insert");
    let mut second = body();
    second["subject"] = json!(true);
    second["schemaVersion"] = json!(2);
    let result = fx.put("aaps", second).await.expect("replace");
    assert!(matches!(result, SettingsPutResult::Replaced { .. }));
    let ns = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(ns.subject, None);
    assert_eq!(extra_json(&ns.extra)["subject"], json!(true));
    fx.close().await;
}

#[tokio::test]
async fn put_string_app_against_stored_non_string_app_is_immutable() {
    let fx = fx().await;
    let mut first = body();
    first["app"] = json!(1);
    fx.put("aaps", first).await.expect("insert");
    let before = ns_by_identifier(fx.pool(), "aaps").await.extra;
    let clock = last(fx.pool()).await;
    let mut second = body();
    second["app"] = json!("x");
    let err = fx.put("aaps", second).await.expect_err("immutable");
    assert!(
        matches!(err, SettingsStoreError::Immutable { field: "app" }),
        "{err:?}"
    );
    assert_eq!(ns_by_identifier(fx.pool(), "aaps").await.extra, before);
    assert_eq!(last(fx.pool()).await, clock);
    fx.close().await;
}

#[tokio::test]
async fn put_uses_the_stores_drift_warner() {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T + 600_000));
    let warner = Arc::new(DriftWarner::new());
    let store = SettingsStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::clone(&warner),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    store
        .put(
            t1scout_core::audit::test_audit_context(),
            "aaps".to_owned(),
            body(),
        )
        .await
        .expect("advance clock");
    clock.set(EpochMillis::new(T));
    let SettingsPutResult::Created { modified_at, .. } = store
        .put(
            t1scout_core::audit::test_audit_context(),
            "loop".to_owned(),
            body(),
        )
        .await
        .expect("write")
    else {
        panic!("created");
    };
    let now = EpochMillis::new(T);
    assert!(DriftWarner::new().maybe_warn(modified_at, now));
    assert!(!warner.maybe_warn(modified_at, now));
    db.close().await;
}

#[tokio::test]
async fn delete_permanent_removes_identifier_row_and_soft_deleted_sibling() {
    let fx = fx().await;
    let SettingsPutResult::Created { id: live, .. } = fx.put("aaps", body()).await.expect("insert")
    else {
        panic!("created");
    };
    let deleted = seed(
        fx.pool(),
        Seed {
            identifier: Some("aaps"),
            ns_id: "soft-aaps",
            id_kind: 1,
            app_key: "aaps",
            extra: Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
            stamps: (Some(T), Some(T), Some(T)),
        },
    )
    .await;
    let count = fx.delete_permanent("aaps").await.expect("delete");
    assert_eq!(count, 2);
    assert!(!core_exists(fx.pool(), live).await);
    assert!(!core_exists(fx.pool(), deleted).await);
    assert_eq!(ns_count(fx.pool()).await, 0);
    assert_eq!(app_count(fx.pool()).await, 0);
    fx.close().await;
}

#[tokio::test]
async fn delete_permanent_finds_identifier_less_row_by_ns_id() {
    let fx = fx().await;
    let id = seed(
        fx.pool(),
        seed_row(
            None,
            "aaps",
            1,
            "aaps",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    let found = fx.find_one("aaps").await.expect("find").expect("row");
    assert_eq!(found.app_settings_id, id);
    let count = fx.delete_permanent("aaps").await.expect("delete");
    assert_eq!(count, 1);
    assert!(!core_exists(fx.pool(), id).await);
    assert_eq!(ns_count_by_ns_id(fx.pool(), "aaps").await, 0);
    fx.close().await;
}

#[tokio::test]
async fn delete_permanent_every_form_removes_empty_identifier_sibling() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("insert");
    seed(
        fx.pool(),
        seed_row(
            Some(""),
            "aaps",
            1,
            "aaps",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    let count = fx.delete_permanent("aaps").await.expect("delete");
    assert_eq!(count, 2);
    assert_eq!(ns_count(fx.pool()).await, 0);
    assert_eq!(app_count(fx.pool()).await, 0);
    fx.close().await;
}

#[tokio::test]
async fn delete_permanent_read_only_leaves_every_form_siblings() {
    let fx = fx().await;
    let mut doc = body();
    doc["isReadOnly"] = json!(true);
    fx.put("aaps", doc).await.expect("insert");
    seed(
        fx.pool(),
        seed_row(
            Some(""),
            "aaps",
            1,
            "aaps",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    let err = fx.delete_permanent("aaps").await.expect_err("read only");
    assert!(matches!(err, SettingsStoreError::ReadOnly), "{err:?}");
    assert_eq!(ns_count(fx.pool()).await, 2);
    assert_eq!(app_count(fx.pool()).await, 2);
    fx.close().await;
}

#[tokio::test]
async fn delete_permanent_unknown_identifier_is_not_found() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("insert");
    let clock = last(fx.pool()).await;
    let err = fx.delete_permanent("missing").await.expect_err("not found");
    assert!(matches!(err, SettingsStoreError::NotFound), "{err:?}");
    assert_eq!(ns_count(fx.pool()).await, 1);
    assert_eq!(app_count(fx.pool()).await, 1);
    assert_eq!(last(fx.pool()).await, clock);
    fx.close().await;
}

#[tokio::test]
async fn delete_permanent_empty_identifier_row_is_found_by_ns_id_and_removed() {
    let fx = fx().await;
    let id = seed(
        fx.pool(),
        seed_row(
            Some(""),
            "aaps",
            1,
            "aaps",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    let found = fx.find_one("aaps").await.expect("find").expect("row");
    assert_eq!(found.app_settings_id, id);
    let count = fx.delete_permanent("aaps").await.expect("delete");
    assert_eq!(count, 1);
    assert!(!core_exists(fx.pool(), id).await);
    assert_eq!(ns_count(fx.pool()).await, 0);
    fx.close().await;
}

#[tokio::test]
async fn explain_every_form_select_uses_identifier_and_ns_id_indexes() {
    let fx = fx().await;
    populate_ns(fx.pool(), 2_000).await;
    let plan = query_plan(fx.pool(), EVERY_FORM_SQL, "aaps", "aaps").await;
    assert_ns_lookup_plan(&plan);
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    let stats: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sqlite_stat1 WHERE tbl = 'ns_app_settings'")
            .fetch_one(fx.pool())
            .await
            .expect("stat");
    assert!(stats > 0);
    let plan = query_plan(fx.pool(), EVERY_FORM_SQL, "aaps", "aaps").await;
    assert_ns_lookup_plan(&plan);
    fx.close().await;
}

#[tokio::test]
async fn delete_permanent_other_identifier_same_ns_id_is_not_found() {
    let fx = fx().await;
    let id = seed(
        fx.pool(),
        seed_row(
            Some("other"),
            "aaps",
            1,
            "other",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    let found = fx.find_one("aaps").await.expect("find").expect("row");
    assert_eq!(found.app_settings_id, id);
    let err = fx.delete_permanent("aaps").await.expect_err("not found");
    assert!(matches!(err, SettingsStoreError::NotFound), "{err:?}");
    assert!(core_exists(fx.pool(), id).await);
    assert_eq!(ns_count_by_ns_id(fx.pool(), "aaps").await, 1);
    fx.close().await;
}

#[tokio::test]
async fn delete_permanent_other_identifier_same_ns_id_read_only_is_rejected() {
    let fx = fx().await;
    let id = seed(
        fx.pool(),
        seed_row(
            Some("other"),
            "aaps",
            1,
            "other",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    set_is_read_only(fx.pool(), "aaps").await;
    let err = fx.delete_permanent("aaps").await.expect_err("read only");
    assert!(matches!(err, SettingsStoreError::ReadOnly), "{err:?}");
    assert!(core_exists(fx.pool(), id).await);
    assert_eq!(ns_count_by_ns_id(fx.pool(), "aaps").await, 1);
    fx.close().await;
}

#[tokio::test]
async fn delete_permanent_lookup_picks_larger_identifier_read_only() {
    let fx = fx().await;
    seed(
        fx.pool(),
        seed_row(
            Some("aaps"),
            "live-aaps",
            1,
            "aaps",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    seed(
        fx.pool(),
        seed_row(
            Some("zzz"),
            "aaps",
            1,
            "zzz",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    set_is_read_only(fx.pool(), "aaps").await;
    let err = fx.delete_permanent("aaps").await.expect_err("read only");
    assert!(matches!(err, SettingsStoreError::ReadOnly), "{err:?}");
    assert_eq!(ns_count(fx.pool()).await, 2);
    assert_eq!(
        ns_by_identifier(fx.pool(), "aaps")
            .await
            .identifier
            .as_deref(),
        Some("aaps")
    );
    fx.close().await;
}

#[tokio::test]
async fn explain_find_one_uses_identifier_and_ns_id_indexes() {
    let fx = fx().await;
    populate_ns(fx.pool(), 2_000).await;
    let plan = query_plan(fx.pool(), FIND_ONE_SQL, "aaps", "aaps").await;
    assert_ns_lookup_plan(&plan);
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    let stats: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sqlite_stat1 WHERE tbl = 'ns_app_settings'")
            .fetch_one(fx.pool())
            .await
            .expect("stat");
    assert!(stats > 0);
    let plan = query_plan(fx.pool(), FIND_ONE_SQL, "aaps", "aaps").await;
    assert_ns_lookup_plan(&plan);
    fx.close().await;
}

#[tokio::test]
async fn delete_permanent_empty_path_is_rejected_without_write() {
    let fx = fx().await;
    seed(
        fx.pool(),
        seed_row(
            Some(""),
            "empty-id",
            1,
            "empty-id",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    let clock = last(fx.pool()).await;
    let err = fx.delete_permanent("").await.expect_err("empty");
    assert!(
        matches!(err, SettingsStoreError::EmptyIdentifier),
        "{err:?}"
    );
    assert_eq!(ns_count(fx.pool()).await, 1);
    assert_eq!(app_count(fx.pool()).await, 1);
    assert_eq!(ns_count_by_ns_id(fx.pool(), "empty-id").await, 1);
    assert_eq!(last(fx.pool()).await, clock);
    fx.close().await;
}

#[tokio::test]
async fn delete_permanent_soft_deleted_and_read_only_is_rejected() {
    let fx = fx().await;
    let mut doc = body();
    doc["isReadOnly"] = json!(true);
    let SettingsPutResult::Created { id, .. } = fx.put("aaps", doc).await.expect("insert") else {
        panic!("created");
    };
    soft_delete_id(fx.pool(), id).await;
    let err = fx.delete_permanent("aaps").await.expect_err("read only");
    assert!(matches!(err, SettingsStoreError::ReadOnly), "{err:?}");
    assert!(core_exists(fx.pool(), id).await);
    assert_eq!(ns_count(fx.pool()).await, 1);
    fx.close().await;
}

#[tokio::test]
async fn delete_permanent_success_leaves_clock_unchanged() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("insert");
    let clock = last(fx.pool()).await;
    fx.delete_permanent("aaps").await.expect("delete");
    assert_eq!(last(fx.pool()).await, clock);
    assert_eq!(ns_count(fx.pool()).await, 0);
    fx.close().await;
}

#[tokio::test]
async fn delete_permanent_uppercase_path_matches_object_id() {
    let fx = fx().await;
    let id = seed(
        fx.pool(),
        seed_row(
            None,
            HEX,
            0,
            HEX,
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    let count = fx.delete_permanent(HEX_UPPER).await.expect("delete");
    assert_eq!(count, 1);
    assert!(!core_exists(fx.pool(), id).await);
    assert_eq!(ns_count_by_ns_id(fx.pool(), HEX).await, 0);
    fx.close().await;
}

/// KD-61 / v3-common-051: a lowercase hex path finds and permanently deletes an identifier-less
/// uppercase 24-hex string `_id`. Nightscout `idForms` answers 404 for that path.
#[tokio::test]
async fn delete_permanent_lowercase_path_matches_uppercase_string_id() {
    let fx = fx().await;
    let id = seed(
        fx.pool(),
        seed_row(
            None,
            HEX_UPPER,
            1,
            HEX_UPPER,
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    let count = fx.delete_permanent(HEX).await.expect("delete");
    assert_eq!(count, 1);
    assert!(!core_exists(fx.pool(), id).await);
    assert_eq!(ns_count_by_ns_id(fx.pool(), HEX_UPPER).await, 0);
    fx.close().await;
}

#[tokio::test]
async fn delete_permanent_every_form_removes_soft_deleted_identifier_less_sibling() {
    let fx = fx().await;
    let SettingsPutResult::Created { id: live, .. } = fx.put("aaps", body()).await.expect("insert")
    else {
        panic!("created");
    };
    let sibling = seed(
        fx.pool(),
        seed_row(
            None,
            "aaps",
            1,
            "aaps",
            Some(&format!(r#"{{"date":{T},"utcOffset":0}}"#)),
        ),
    )
    .await;
    soft_delete_id(fx.pool(), sibling).await;
    let count = fx.delete_permanent("aaps").await.expect("delete");
    assert_eq!(count, 2);
    assert!(!core_exists(fx.pool(), live).await);
    assert!(!core_exists(fx.pool(), sibling).await);
    assert_eq!(ns_count(fx.pool()).await, 0);
    assert_eq!(app_count(fx.pool()).await, 0);
    fx.close().await;
}

#[tokio::test]
async fn settings_put_leaves_markup() {
    let fx = fx().await;
    let mut doc = body();
    doc["note"] = json!("<b>x</b>");
    fx.put("aaps", doc).await.expect("put");
    let ns = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(extra_json(&ns.extra)["note"], json!("<b>x</b>"));
    fx.close().await;
}

#[tokio::test]
async fn settings_put_insert_emits_create() {
    let fx = fx().await;
    let mut rx = fx.feed.subscribe();
    let result = fx.put("aaps", body()).await.expect("insert");
    let SettingsPutResult::Created { id, modified_at } = result else {
        panic!("created");
    };
    let batch = rx.try_recv().expect("create batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("create");
    assert_eq!(event.collection, Collection::AppSettings);
    assert_eq!(event.op, Op::Create);
    assert_eq!(event.id, id);
    assert_eq!(event.srv_modified, Some(modified_at));
    fx.close().await;
}

#[tokio::test]
async fn settings_put_replace_emits_update() {
    let fx = fx().await;
    fx.put("aaps", body()).await.expect("insert");
    let mut rx = fx.feed.subscribe();
    let mut updated = body();
    updated["schemaVersion"] = json!(2);
    let result = fx.put("aaps", updated).await.expect("replace");
    let SettingsPutResult::Replaced { id, modified_at } = result else {
        panic!("replaced");
    };
    let batch = rx.try_recv().expect("update batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("update");
    assert_eq!(event.collection, Collection::AppSettings);
    assert_eq!(event.op, Op::Update);
    assert_eq!(event.id, id);
    assert_eq!(event.srv_modified, Some(modified_at));
    fx.close().await;
}

#[tokio::test]
async fn settings_permanent_delete_emits_delete() {
    let fx = fx().await;
    let result = fx.put("aaps", body()).await.expect("insert");
    let SettingsPutResult::Created { id, modified_at } = result else {
        panic!("created");
    };
    let mut rx = fx.feed.subscribe();
    assert_eq!(fx.delete_permanent("aaps").await.expect("delete"), 1);
    let batch = rx.try_recv().expect("delete batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("delete");
    assert_eq!(event.collection, Collection::AppSettings);
    assert_eq!(event.op, Op::Delete);
    assert_eq!(event.id, id);
    assert_eq!(event.srv_modified, Some(modified_at));
    fx.close().await;
}

#[tokio::test]
async fn settings_put_error_rolls_back_and_sends_nothing() {
    let fx = fx().await;
    let mut first = body();
    first["_id"] = json!("shared-id");
    fx.put("one", first).await.expect("insert");
    let mut rx = fx.feed.subscribe();
    let mut second = body();
    second["_id"] = json!("shared-id");
    let err = fx.put("two", second).await.expect_err("duplicate");
    assert!(matches!(err, SettingsStoreError::DuplicateId), "{err:?}");
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    assert!(
        fx.store
            .get_put_target("two")
            .await
            .expect("lookup")
            .is_none()
    );
    assert_eq!(ns_count(fx.pool()).await, 1);
    assert_eq!(app_count(fx.pool()).await, 1);
    assert_eq!(last(fx.pool()).await, T);
    fx.close().await;
}

/// Literal SELECT of every [`PUT_LOOKUP_SQL`] column, so `NsAppSettings` can decode ids the table CHECKs reject.
const STORED_NS_ID_SELECT: &str = "SELECT \
     x'01010101010101010101010101010101' AS app_settings_id, \
     ?1 AS ns_id, ?2 AS id_kind, \
     NULL AS identifier, NULL AS app, NULL AS subject, NULL AS modified_by, \
     NULL AS is_read_only, NULL AS read_only, NULL AS readonly, \
     NULL AS date, NULL AS utc_offset, NULL AS event_type, NULL AS device, \
     NULL AS extra_app, NULL AS extra_subject, NULL AS extra_modified_by";

#[tokio::test]
async fn stored_ns_id_kind_0_hex_decodes() {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let row = sqlx::query_as::<_, NsAppSettings>(STORED_NS_ID_SELECT)
        .bind(HEX)
        .bind(0_i64)
        .fetch_one(&mut *conn)
        .await
        .expect("kind 0 hex");
    assert_eq!(row.ns_id.id_kind(), 0);
    assert_eq!(row.ns_id.as_str(), HEX);
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn stored_ns_id_kind_1_text_decodes() {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let row = sqlx::query_as::<_, NsAppSettings>(STORED_NS_ID_SELECT)
        .bind("stored-text-id")
        .bind(1_i64)
        .fetch_one(&mut *conn)
        .await
        .expect("kind 1 text");
    assert_eq!(row.ns_id.id_kind(), 1);
    assert_eq!(row.ns_id.as_str(), "stored-text-id");
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn stored_ns_id_kind_0_non_hex_is_column_decode() {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let err = sqlx::query_as::<_, NsAppSettings>(STORED_NS_ID_SELECT)
        .bind("not-24-hex")
        .bind(0_i64)
        .fetch_one(&mut *conn)
        .await
        .expect_err("kind 0 non-hex");
    match err {
        sqlx::Error::ColumnDecode { index, .. } => {
            assert_eq!(index, "ns_id");
        }
        other => panic!("expected ColumnDecode, got {other:?}"),
    }
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn stored_ns_id_kind_2_is_column_decode() {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let err = sqlx::query_as::<_, NsAppSettings>(STORED_NS_ID_SELECT)
        .bind(HEX)
        .bind(2_i64)
        .fetch_one(&mut *conn)
        .await
        .expect_err("kind 2");
    match err {
        sqlx::Error::ColumnDecode { index, .. } => {
            assert_eq!(index, "ns_id");
        }
        other => panic!("expected ColumnDecode, got {other:?}"),
    }
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn put_lookup_reads_json_path_fields() {
    let fx = fx().await;
    let doc = json!({
        "date": T,
        "utcOffset": 0,
        "eventType": "synthetic-event",
        "device": "synthetic-device",
        "app": null,
        "subject": 5
    });
    fx.put("aaps", doc).await.expect("insert");
    let ns_row = ns_by_identifier(fx.pool(), "aaps").await;
    assert_eq!(ns_row.app, None);
    assert_eq!(ns_row.subject, None);
    let got = fx
        .store
        .get_put_target("aaps")
        .await
        .expect("lookup")
        .expect("row");
    assert_eq!(got.ns.date, Some(json!(T)));
    assert_eq!(got.ns.utc_offset, Some(json!(0)));
    assert_eq!(got.ns.event_type, Some(json!("synthetic-event")));
    assert_eq!(got.ns.device, Some(json!("synthetic-device")));
    assert_eq!(got.ns.extra_subject, Some(json!(5)));
    fx.close().await;
}

#[tokio::test]
async fn put_lookup_keeps_json_null_on_immutable_path() {
    let fx = fx().await;
    seed(
        fx.pool(),
        seed_row(Some("aaps"), "seed-id", 1, "aaps", Some(r#"{"date":null}"#)),
    )
    .await;
    let got = fx
        .store
        .get_put_target("aaps")
        .await
        .expect("lookup")
        .expect("row");
    assert_eq!(got.ns.date, Some(Value::Null));
    fx.close().await;
}

#[tokio::test]
async fn put_lookup_drops_json_null_on_extra_text_paths() {
    let fx = fx().await;
    seed(
        fx.pool(),
        seed_row(
            Some("aaps"),
            "seed-id",
            1,
            "aaps",
            Some(r#"{"app":null,"subject":null,"modifiedBy":null}"#),
        ),
    )
    .await;
    let got = fx
        .store
        .get_put_target("aaps")
        .await
        .expect("lookup")
        .expect("row");
    assert_eq!(got.ns.extra_app, None);
    assert_eq!(got.ns.extra_subject, None);
    assert_eq!(got.ns.extra_modified_by, None);
    fx.close().await;
}

/// KD-97: a settings document with top-level `token` / `secret` is stored without them; other unknown keys stay.
#[tokio::test]
async fn put_drops_credentials_sent_as_fields() {
    let fx = fx().await;
    let mut doc = aaps_body();
    doc["token"] = json!("tok-canary-537");
    doc["secret"] = json!("sec-canary-537");
    fx.put("aaps", doc).await.expect("put");
    let ns = ns_by_identifier(fx.pool(), "aaps").await;
    let extra = extra_json(&ns.extra);
    assert!(!extra.to_string().contains("canary-537"), "{extra}");
    assert_eq!(extra["schemaVersion"], json!(2));
    assert_eq!(extra["signed"], json!("synthetic"));
    fx.close().await;
}
