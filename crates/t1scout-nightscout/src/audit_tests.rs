//! Store-level audit rows for collection writes. Synthetic ids only.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use sqlx::Row;
use t1scout_core::audit::{Actor, AuditContext, test_audit_context};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::entries::EntryColumn;
use t1scout_core::glucose::GlucoseUnit;
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::number::FiniteF64;
use t1scout_core::query::{CmpOp, Field, Filter, Value};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

use crate::activity::{ActivityStore, V1ActivityDoc};
use crate::devicestatus::{DevicestatusStore, prepare_v1_devicestatus_post_sync};
use crate::doc::{Sent, V3Delete};
use crate::entries::{EntriesStore, EntryField, V1EntryDoc};
use crate::ids::NsIdSource;
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};
use crate::pipeline::field::V1WriteCtx;
use crate::profile::{NsProfileStore, NsProfileWrite};
use crate::settings::SettingsStore;
use crate::treatments::doc::Dedup;
use crate::treatments::{TreatmentsStore, V1TreatmentDoc};

const T: i64 = 1_768_464_000_000;

fn extra_empty() -> Extra {
    Extra::check(
        serde_json::Map::new(),
        "",
        &mut ExtraBudget::new(&EXTRA_LIMITS),
    )
    .expect("empty extra")
}

fn instant(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant")
}

fn txt<const MAX: usize>(s: &str) -> BoundedText<MAX> {
    BoundedText::new(s.to_owned()).expect("short text")
}

async fn audit_count(pool: &sqlx::SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM audit_log")
        .fetch_one(pool)
        .await
        .expect("audit count")
}

async fn last_audit(pool: &sqlx::SqlitePool) -> (String, String, i64) {
    let row = sqlx::query("SELECT action, subject, count FROM audit_log ORDER BY id DESC LIMIT 1")
        .fetch_one(pool)
        .await
        .expect("audit row");
    (row.get("action"), row.get("subject"), row.get("count"))
}

fn entries_store(db: &TestDb) -> EntriesStore {
    EntriesStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(T + 1000)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    )
}

fn sgv_doc(sys: i64) -> V1EntryDoc {
    V1EntryDoc {
        id: None,
        identifier: Sent::Absent,
        type_text: Sent::Value(txt("sgv")),
        sys_time: instant(sys),
        date: Sent::Value(instant(sys)),
        date_string: Sent::Absent,
        utc_offset: Sent::Absent,
        sgv: Sent::Value(t1scout_core::number::FiniteF64::try_from(100.0).expect("sgv")),
        mbg: Sent::Absent,
        direction: Sent::Absent,
        trend: Sent::Absent,
        trend_rate: Sent::Absent,
        delta: Sent::Absent,
        noise: Sent::Absent,
        filtered: Sent::Absent,
        unfiltered: Sent::Absent,
        rssi: Sent::Absent,
        device: Sent::Absent,
        slope: Sent::Absent,
        intercept: Sent::Absent,
        scale: Sent::Absent,
        is_calibration: Sent::Absent,
        client_id: Sent::Absent,
        app: Sent::Absent,
        subject: Sent::Absent,
        modified_by: Sent::Absent,
        is_read_only: Sent::Absent,
        read_only: Sent::Absent,
        readonly: Sent::Absent,
        is_valid: Sent::Absent,
        extra: extra_empty(),
    }
}

fn date_term(op: CmpOp, ms: i64) -> Filter<EntryField> {
    Filter::Cmp {
        col: Field::Core(EntryColumn::MeasuredAt),
        op,
        value: Value::Instant(EpochMillis::new(ms)),
    }
}

fn treatment_doc(created: i64) -> V1TreatmentDoc {
    V1TreatmentDoc {
        dedup: Dedup::Standard,
        id: None,
        identifier: Sent::Absent,
        created_at: instant(created),
        utc_offset: Some(UtcOffsetMinutes::new(0).expect("offset")),
        event_type: Sent::Absent,
        carbs: None,
        insulin: None,
        percent: None,
        relative: None,
        duration: None,
        absolute: None,
        glucose: None,
        targets: None,
        pre_bolus: None,
        notes: None,
        fat: Sent::Absent,
        protein: Sent::Absent,
        rate: Sent::Absent,
        entered_by: Sent::Absent,
        glucose_type: Sent::Absent,
        units: Sent::Absent,
        profile: Sent::Absent,
        sync_identifier: Sent::Absent,
        client_id: Sent::Absent,
        uuid: Sent::Absent,
        nsclient_id: Sent::Absent,
        pump_id: Sent::Absent,
        pump_serial: Sent::Absent,
        pump_type: Sent::Absent,
        profile_plugin: Sent::Absent,
        date: Sent::Absent,
        is_announcement: Sent::Absent,
        app: Sent::Absent,
        subject: Sent::Absent,
        modified_by: Sent::Absent,
        is_read_only: Sent::Absent,
        read_only: Sent::Absent,
        readonly: Sent::Absent,
        is_valid: Sent::Absent,
        extra: extra_empty(),
    }
}

fn treatments_store(db: &TestDb) -> TreatmentsStore {
    TreatmentsStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(T + 1000)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    )
}

fn activity_store(db: &TestDb) -> (ActivityStore, Clock) {
    let clock = Clock::fixed(EpochMillis::new(T + 1000));
    let store = ActivityStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    (store, clock)
}

fn hr_doc(created: i64) -> V1ActivityDoc {
    V1ActivityDoc {
        id: None,
        created_at: instant(created),
        kind: Some(txt("hr-bpm")),
        bpm: Some(FiniteF64::try_from(70.0).expect("bpm")),
        steps: None,
        accuracy: Some(FiniteF64::try_from(1.0).expect("accuracy")),
        heartrate: None,
        author: None,
        is_valid: None,
        extra: extra_empty(),
    }
}

async fn audit_rows(
    pool: &sqlx::SqlitePool,
) -> Vec<(String, String, i64, String, Option<String>, i64)> {
    sqlx::query(
        "SELECT action, subject, count, actor_kind, client_ip, at FROM audit_log ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .expect("audit rows")
    .into_iter()
    .map(|r| {
        (
            r.get("action"),
            r.get("subject"),
            r.get("count"),
            r.get("actor_kind"),
            r.get("client_ip"),
            r.get("at"),
        )
    })
    .collect()
}

#[tokio::test]
async fn entries_store_write_inserts_one_audit_row() {
    let db = test_db::open().await;
    let store = entries_store(&db);
    store
        .write_v1(test_audit_context(), vec![sgv_doc(T)])
        .await
        .expect("write");
    assert_eq!(audit_count(&db.pool).await, 1);
    let (action, subject, count) = last_audit(&db.pool).await;
    assert_eq!(action, "write");
    assert_eq!(subject, "entries");
    assert_eq!(count, 1);
    db.close().await;
}

#[tokio::test]
async fn entries_store_write_records_token_actor_ip_and_clock() {
    let db = test_db::open().await;
    let store = entries_store(&db);
    let token_id = CoreId::from_bytes([7; 16]);
    store
        .write_v1(
            AuditContext {
                actor: Actor::Token(token_id),
                client_ip: Some(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10))),
            },
            vec![sgv_doc(T)],
        )
        .await
        .expect("write");
    let row = sqlx::query("SELECT actor_kind, actor_id, client_ip, at FROM audit_log")
        .fetch_one(&db.pool)
        .await
        .expect("audit row");
    assert_eq!(row.get::<String, _>("actor_kind"), "token");
    assert_eq!(row.get::<Vec<u8>, _>("actor_id"), vec![7; 16]);
    assert_eq!(row.get::<String, _>("client_ip"), "192.0.2.10");
    assert_eq!(row.get::<i64, _>("at"), T + 1000);
    db.close().await;
}

#[tokio::test]
async fn nightscout_entries_write_v1_inserts_one_audit_row() {
    let db = test_db::open().await;
    let store = entries_store(&db);
    store
        .write_v1(
            test_audit_context(),
            vec![sgv_doc(T), sgv_doc(T + 60_000), sgv_doc(T + 120_000)],
        )
        .await
        .expect("write");
    assert_eq!(audit_count(&db.pool).await, 1);
    assert_eq!(last_audit(&db.pool).await.2, 3);
    db.close().await;
}

#[tokio::test]
async fn entries_mixed_insert_and_patch_post_is_one_write_row() {
    let db = test_db::open().await;
    let store = entries_store(&db);
    store
        .write_v1(test_audit_context(), vec![sgv_doc(T)])
        .await
        .expect("seed");
    store
        .write_v1(test_audit_context(), vec![sgv_doc(T), sgv_doc(T + 60_000)])
        .await
        .expect("mixed");
    assert_eq!(audit_count(&db.pool).await, 2);
    let (action, _, count) = last_audit(&db.pool).await;
    assert_eq!(action, "write");
    assert_eq!(count, 2);
    db.close().await;
}

#[tokio::test]
async fn store_early_return_paths_write_no_audit_row() {
    let db = test_db::open().await;
    let store = entries_store(&db);
    let mut seeded = sgv_doc(T);
    seeded.identifier = Sent::Value(txt("synth-entry"));
    store
        .write_v1(test_audit_context(), vec![seeded])
        .await
        .expect("seed");
    let before = audit_count(&db.pool).await;

    assert_eq!(
        store
            .delete_v3(test_audit_context(), "missing-identifier", false, None)
            .await
            .expect("not found"),
        V3Delete::NotFound
    );
    assert_eq!(
        store
            .delete_v1_by_id(test_audit_context(), "65a4f00000000000000000ff")
            .await
            .expect("unknown"),
        0
    );

    sqlx::query("UPDATE ns_entries SET is_read_only = 1 WHERE identifier = 'synth-entry'")
        .execute(&db.pool)
        .await
        .expect("flag");
    assert_eq!(
        store
            .delete_v3(test_audit_context(), "synth-entry", false, None)
            .await
            .expect("read only"),
        V3Delete::ReadOnly
    );
    let (activity, _) = activity_store(&db);
    assert_eq!(
        activity
            .delete_v1_by_id(test_audit_context(), "65a4f00000000000000000ff")
            .await
            .expect("unknown"),
        0
    );
    assert_eq!(audit_count(&db.pool).await, before);
    db.close().await;
}

#[tokio::test]
async fn treatments_store_write_inserts_one_audit_row() {
    let db = test_db::open().await;
    let store = treatments_store(&db);
    store
        .write_v1(test_audit_context(), vec![treatment_doc(T)])
        .await
        .expect("write");
    assert_eq!(audit_count(&db.pool).await, 1);
    assert_eq!(last_audit(&db.pool).await.1, "treatments");
    db.close().await;
}

#[tokio::test]
async fn treatments_v1_prebolus_companion_counts_core_rows() {
    let db = test_db::open().await;
    let store = treatments_store(&db);
    let parent = V1TreatmentDoc {
        event_type: Sent::Value(txt("Meal Bolus")),
        insulin: Some(t1scout_core::number::FiniteF64::try_from(1.0).expect("insulin")),
        pre_bolus: Some(t1scout_core::number::FiniteF64::try_from(15.0).expect("pre")),
        ..treatment_doc(T)
    };
    let companion = V1TreatmentDoc {
        dedup: Dedup::PreBolusCompanion,
        utc_offset: None,
        event_type: Sent::Value(txt("Meal Bolus")),
        carbs: Some(t1scout_core::number::FiniteF64::try_from(30.0).expect("carbs")),
        ..treatment_doc(T + 15 * 60_000)
    };
    store
        .write_v1(test_audit_context(), vec![parent, companion])
        .await
        .expect("write");
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM treatments")
        .fetch_one(&db.pool)
        .await
        .expect("rows");
    assert_eq!(rows, 2);
    assert_eq!(last_audit(&db.pool).await.2, 2);
    db.close().await;
}

#[tokio::test]
async fn delete_by_filter_one_row_per_chunk() {
    let db = test_db::open().await;
    let mut store = entries_store(&db);
    store.delete_chunk_rows = 2;
    store
        .write_v1(
            test_audit_context(),
            vec![sgv_doc(T), sgv_doc(T + 1), sgv_doc(T + 2)],
        )
        .await
        .expect("seed");
    let ids: Vec<Vec<u8>> = sqlx::query_scalar("SELECT id FROM entries ORDER BY id")
        .fetch_all(&db.pool)
        .await
        .expect("ids");
    store
        .delete_by_filter(test_audit_context(), &date_term(CmpOp::Gte, T))
        .await
        .expect("delete");
    let rows = sqlx::query(
        "SELECT action, count, document_ids FROM audit_log WHERE action = 'delete_by_filter' ORDER BY id",
    )
    .fetch_all(&db.pool)
    .await
    .expect("chunks");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].get::<String, _>("action"), "delete_by_filter");
    assert_eq!(rows[0].get::<i64, _>("count"), 2);
    assert_eq!(rows[1].get::<String, _>("action"), "delete_by_filter");
    assert_eq!(rows[1].get::<i64, _>("count"), 1);
    let mut got = rows[0]
        .get::<Vec<u8>, _>("document_ids")
        .chunks(16)
        .map(<[u8]>::to_vec)
        .collect::<Vec<_>>();
    got.extend(
        rows[1]
            .get::<Vec<u8>, _>("document_ids")
            .chunks(16)
            .map(<[u8]>::to_vec),
    );
    let mut expect = ids;
    got.sort();
    expect.sort();
    assert_eq!(got, expect);
    db.close().await;
}

#[tokio::test]
async fn delete_by_filter_empty_match_no_row() {
    let db = test_db::open().await;
    let store = entries_store(&db);
    store
        .delete_by_filter(test_audit_context(), &date_term(CmpOp::Eq, T))
        .await
        .expect("empty");
    assert_eq!(audit_count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn delete_by_filter_failed_chunk_no_row_for_that_chunk() {
    let db = test_db::open().await;
    let mut store = entries_store(&db);
    store.delete_chunk_rows = 2;
    store
        .write_v1(
            test_audit_context(),
            vec![sgv_doc(T), sgv_doc(T + 1), sgv_doc(T + 2)],
        )
        .await
        .expect("seed");
    sqlx::query(
        "UPDATE entries SET measured_at = ?1 WHERE id = (SELECT id FROM entries ORDER BY id DESC LIMIT 1)",
    )
    .bind(T + 99)
    .execute(&db.pool)
    .await
    .expect("mark");
    sqlx::query(
        "CREATE TRIGGER fail_second_chunk BEFORE DELETE ON entries
         WHEN old.measured_at = 1768464000099 BEGIN SELECT RAISE(ABORT, 't'); END",
    )
    .execute(&db.pool)
    .await
    .expect("trigger");
    store
        .delete_by_filter(test_audit_context(), &date_term(CmpOp::Gte, T))
        .await
        .expect_err("chunk 2");
    let filter_rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'delete_by_filter'")
            .fetch_one(&db.pool)
            .await
            .expect("count");
    assert_eq!(filter_rows, 1);
    db.close().await;
}

#[tokio::test]
async fn hard_delete_is_action_delete() {
    let db = test_db::open().await;
    let store = entries_store(&db);
    let written = store
        .write_v1(test_audit_context(), vec![sgv_doc(T)])
        .await
        .expect("write");
    store
        .delete_v1_by_id(test_audit_context(), &written[0].ns_id)
        .await
        .expect("delete");
    assert_eq!(last_audit(&db.pool).await.0, "delete");
    db.close().await;
}

#[tokio::test]
async fn devicestatus_store_write_inserts_one_audit_row() {
    let db = test_db::open().await;
    let store = DevicestatusStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(T + 1000)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    let docs = prepare_v1_devicestatus_post_sync(
        br#"{"device":"synthetic-uploader"}"#,
        V1WriteCtx {
            now: instant(T + 1000),
            site_units: GlucoseUnit::MgDl,
        },
    )
    .expect("prepare");
    store
        .write_v1(test_audit_context(), docs)
        .await
        .expect("write");
    assert_eq!(audit_count(&db.pool).await, 1);
    assert_eq!(last_audit(&db.pool).await.1, "devicestatus");
    db.close().await;
}

#[tokio::test]
async fn profile_store_write_inserts_one_audit_row() {
    let db = test_db::open().await;
    let store = NsProfileStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(T)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    store
        .write(
            test_audit_context(),
            vec![NsProfileWrite {
                recorded_at: instant(T),
                valid_from: Some(instant(T)),
                default_store: Some(txt("Synthetic")),
                units: GlucoseUnit::MmolL,
                stores: Vec::new(),
                validity: t1scout_core::profile::Validity::Valid,
                ns_id: None,
                identifier: None,
                subject: None,
                modified_by: None,
                app: None,
                is_read_only: None,
                read_only: None,
                readonly: None,
                units_text: None,
                extra: extra_empty(),
            }],
        )
        .await
        .expect("write");
    assert_eq!(audit_count(&db.pool).await, 1);
    assert_eq!(last_audit(&db.pool).await.1, "profile");
    db.close().await;
}

#[tokio::test]
async fn app_settings_store_write_inserts_one_audit_row() {
    let db = test_db::open().await;
    let store = SettingsStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(T)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    store
        .put(
            test_audit_context(),
            "synthetic-app".to_owned(),
            serde_json::json!({"date": T, "utcOffset": 0, "app": "synthetic-app"}),
        )
        .await
        .expect("put");
    assert_eq!(audit_count(&db.pool).await, 1);
    assert_eq!(last_audit(&db.pool).await.1, "app_settings");
    db.close().await;
}

#[tokio::test]
async fn activity_store_write_inserts_one_audit_row() {
    let db = test_db::open().await;
    let (store, clock) = activity_store(&db);
    let ctx = AuditContext {
        actor: Actor::ApiSecret,
        client_ip: Some(IpAddr::from([192, 0, 2, 7])),
    };
    clock.set(EpochMillis::new(T + 1000));
    let written = store
        .write_v1(ctx, vec![hr_doc(T), hr_doc(T + 60_000)])
        .await
        .expect("write");
    clock.set(EpochMillis::new(T + 2000));
    let deleted = store
        .delete_v1_by_id(ctx, &written[0].ns_id)
        .await
        .expect("delete");
    assert_eq!(deleted, 1);
    let ip = Some("192.0.2.7".to_owned());
    assert_eq!(
        audit_rows(&db.pool).await,
        vec![
            (
                "write".into(),
                "activity".into(),
                2,
                "api_secret".into(),
                ip.clone(),
                T + 1000
            ),
            (
                "delete".into(),
                "activity".into(),
                1,
                "api_secret".into(),
                ip,
                T + 2000
            ),
        ]
    );
    db.close().await;
}
