use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use sqlx::Row;
use tokio::sync::broadcast::error::TryRecvError;

use super::*;
use crate::activity::{self, ActivityValues, ActivityWrite};
use crate::app_settings::{self, AppKey, AppSettingsValues, AppSettingsWrite};
use crate::change_feed::{ChangeEvent, ChangeFeed, Collection, Op};
use crate::clock::DriftWarner;
use crate::db::{CommitError, ImportAudit, WriteTx};
use crate::devicestatus::{self, DeviceStatusValues, DeviceStatusWrite};
use crate::entries::{self, Direction, EntryKind, EntryValues, EntryWrite};
use crate::food::{self, FoodValues, FoodWrite};
use crate::id::IdSource;
use crate::import::ImportSource;
use crate::profile::{self, ProfileValues, ProfileWrite};
use crate::row::Validity;
use crate::test_db;
use crate::text::BoundedText;
use crate::time::{DocInstant, EpochMillis};
use crate::treatments::{self, TreatmentValues, TreatmentWrite};

const T: i64 = 1_768_464_000_000;

fn ids() -> IdSource {
    IdSource::sequence(T as u64, 1)
}

fn instant(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant")
}

fn event(collection: Collection, op: Op, n: u8) -> ChangeEvent {
    ChangeEvent {
        collection,
        op,
        id: crate::id::CoreId::from_bytes([n; 16]),
        srv_modified: Some(EpochMillis::new(i64::from(n))),
    }
}

async fn audit_count(pool: &sqlx::SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM audit_log")
        .fetch_one(pool)
        .await
        .expect("audit count")
}

async fn insert_raw(pool: &sqlx::SqlitePool) {
    sqlx::query(
        "INSERT INTO audit_log (at, actor_kind, action, count) VALUES (?1, 'system', 'write', 1)",
    )
    .bind(T)
    .execute(pool)
    .await
    .expect("seed audit row");
}

#[tokio::test]
async fn audit_update_is_rejected() {
    let db = test_db::open().await;
    insert_raw(&db.pool).await;
    let err = sqlx::query("UPDATE audit_log SET count = 2")
        .execute(&db.pool)
        .await
        .expect_err("update");
    assert!(err.to_string().contains("insert-only"), "{err}");
    let count: i64 = sqlx::query_scalar("SELECT count FROM audit_log")
        .fetch_one(&db.pool)
        .await
        .expect("count");
    assert_eq!(count, 1);
    db.close().await;
}

#[tokio::test]
async fn audit_delete_is_rejected() {
    let db = test_db::open().await;
    insert_raw(&db.pool).await;
    let err = sqlx::query("DELETE FROM audit_log")
        .execute(&db.pool)
        .await
        .expect_err("delete");
    assert!(err.to_string().contains("insert-only"), "{err}");
    assert_eq!(audit_count(&db.pool).await, 1);
    db.close().await;
}

#[tokio::test]
async fn audit_log_insert_only_triggers_exist() {
    let db = test_db::open().await;
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'trigger' AND tbl_name = 'audit_log' ORDER BY name",
    )
    .fetch_all(&db.pool)
    .await
    .expect("triggers");
    assert_eq!(names, ["audit_log_no_delete", "audit_log_no_update"]);
    db.close().await;
}

#[tokio::test]
async fn audit_log_columns_are_exactly() {
    let db = test_db::open().await;
    let cols: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info('audit_log')")
        .fetch_all(&db.pool)
        .await
        .expect("columns");
    assert_eq!(
        cols,
        [
            "id",
            "at",
            "actor_kind",
            "actor_id",
            "client_ip",
            "action",
            "subject",
            "document_ids",
            "count",
            "target",
            "first_at",
            "last_at"
        ]
    );
    db.close().await;
}

#[tokio::test]
async fn write_tx_commit_with_events_writes_exactly_one_audit_row() {
    let db = test_db::open().await;
    let ctx = AuditContext {
        actor: Actor::Token(crate::id::CoreId::from_bytes([9; 16])),
        client_ip: Some(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10))),
    };
    let mut tx = WriteTx::begin(&db.pool, ChangeFeed::new(), ctx, EpochMillis::new(T))
        .await
        .expect("begin");
    tx.record(event(Collection::Entries, Op::Create, 1));
    tx.record(event(Collection::Entries, Op::Update, 2));
    tx.commit().await.expect("commit");
    assert_eq!(audit_count(&db.pool).await, 1);
    let row = sqlx::query(
        "SELECT at, actor_kind, actor_id, client_ip, action, subject, document_ids, count, target FROM audit_log",
    )
    .fetch_one(&db.pool)
    .await
    .expect("row");
    assert_eq!(row.get::<i64, _>("at"), T);
    assert_eq!(row.get::<String, _>("actor_kind"), "token");
    assert_eq!(row.get::<Vec<u8>, _>("actor_id"), vec![9; 16]);
    assert_eq!(row.get::<String, _>("client_ip"), "192.0.2.10");
    assert_eq!(row.get::<String, _>("action"), "write");
    assert_eq!(row.get::<String, _>("subject"), "entries");
    let mut ids = vec![1_u8; 16];
    ids.extend_from_slice(&[2_u8; 16]);
    assert_eq!(row.get::<Vec<u8>, _>("document_ids"), ids);
    assert_eq!(row.get::<i64, _>("count"), 2);
    assert!(row.get::<Option<String>, _>("target").is_none());
    db.close().await;
}

#[tokio::test]
async fn write_tx_commit_without_events_writes_no_audit_row() {
    let db = test_db::open().await;
    let tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    tx.commit().await.expect("commit");
    assert_eq!(audit_count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn write_tx_rollback_and_drop_leave_no_audit_row() {
    let db = test_db::open().await;
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    tx.record(event(Collection::Entries, Op::Create, 1));
    tx.rollback().await.expect("rollback");
    assert_eq!(audit_count(&db.pool).await, 0);

    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    tx.record(event(Collection::Entries, Op::Create, 2));
    drop(tx);
    assert_eq!(audit_count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn dropped_commit_future_still_commits_data_and_audit_row() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    tx.record(event(Collection::Entries, Op::Create, 2));
    sqlx::query("INSERT INTO entries (id, measured_at) VALUES (?1, 0)")
        .bind([2_u8; 16].as_slice())
        .execute(&mut *tx)
        .await
        .expect("insert");
    let _timed = tokio::time::timeout(Duration::ZERO, tx.commit()).await;
    let batch = tokio::time::timeout(Duration::from_secs(5), rx.recv())
        .await
        .expect("recv wait")
        .expect("batch");
    assert_eq!(&*batch, &[event(Collection::Entries, Op::Create, 2)]);
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM entries WHERE id = ?1")
        .bind([2_u8; 16].as_slice())
        .fetch_one(&db.pool)
        .await
        .expect("count");
    assert_eq!(stored, 1);
    assert_eq!(audit_count(&db.pool).await, 1);
    db.close().await;
}

#[tokio::test]
async fn audit_insert_failure_rolls_back_the_data() {
    let db = test_db::open().await;
    sqlx::query(
        "CREATE TRIGGER audit_log_fail_insert BEFORE INSERT ON audit_log
         BEGIN SELECT RAISE(ABORT, 'forced audit insert failure'); END",
    )
    .execute(&db.pool)
    .await
    .expect("trigger");
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    tx.record(event(Collection::Entries, Op::Create, 3));
    sqlx::query("INSERT INTO entries (id, measured_at) VALUES (?1, 0)")
        .bind([3_u8; 16].as_slice())
        .execute(&mut *tx)
        .await
        .expect("insert");
    let err = tx.commit().await.expect_err("audit insert");
    assert!(matches!(err, CommitError::Audit(AuditError::Db(_))));
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM entries WHERE id = ?1")
        .bind([3_u8; 16].as_slice())
        .fetch_one(&db.pool)
        .await
        .expect("count");
    assert_eq!(stored, 0);
    assert_eq!(audit_count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn write_tx_mixed_collections_fails_commit() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    tx.record(event(Collection::Entries, Op::Create, 1));
    tx.record(event(Collection::Treatments, Op::Create, 2));
    sqlx::query("INSERT INTO entries (id, measured_at) VALUES (?1, 0)")
        .bind([1_u8; 16].as_slice())
        .execute(&mut *tx)
        .await
        .expect("insert");
    let err = tx.commit().await.expect_err("mixed");
    assert!(matches!(err, CommitError::Audit(AuditError::Invalid)));
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM entries")
        .fetch_one(&db.pool)
        .await
        .expect("count");
    assert_eq!(stored, 0);
    assert_eq!(audit_count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn write_tx_create_and_delete_mixed_fails_commit() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    tx.record(event(Collection::Entries, Op::Create, 1));
    tx.record(event(Collection::Entries, Op::Delete, 2));
    sqlx::query("INSERT INTO entries (id, measured_at) VALUES (?1, 0)")
        .bind([1_u8; 16].as_slice())
        .execute(&mut *tx)
        .await
        .expect("insert");
    let err = tx.commit().await.expect_err("mixed ops");
    assert!(matches!(err, CommitError::Audit(AuditError::Invalid)));
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM entries")
        .fetch_one(&db.pool)
        .await
        .expect("count");
    assert_eq!(stored, 0);
    db.close().await;
}

#[test]
fn audit_rust_rejects_what_check_rejects() {
    let at = TEST_AUDIT_AT;
    let ok = AuditEntry {
        action: AuditAction::Write,
        subject: Some(AuditSubject::Entries),
        document_ids: vec![crate::id::CoreId::from_bytes([1; 16])],
        count: 1,
        target: None,
    };
    validate(at, &ok).expect("valid");

    let mut count0 = ok.clone();
    count0.count = 0;
    assert!(matches!(validate(at, &count0), Err(AuditError::Invalid)));

    let mut mismatch = ok.clone();
    mismatch.count = 2;
    assert!(matches!(validate(at, &mismatch), Err(AuditError::Invalid)));

    assert!(matches!(
        validate(EpochMillis::new(-1), &ok),
        Err(AuditError::Invalid)
    ));
}

#[test]
fn core_id_simple_hex_is_lowercase_32() {
    let id = crate::id::CoreId::from_bytes([
        0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54, 0x32,
        0x10,
    ]);
    let hex = id.as_uuid().simple().to_string();
    assert_eq!(hex, "0123456789abcdeffedcba9876543210");
    assert_eq!(hex.len(), 32);
    assert_eq!(AuditTarget::Role(id).as_text(), hex);
    assert_eq!(crate::row::ids_json(&[id]), format!("[\"{hex}\"]"));
}

#[test]
fn audit_target_rejects_empty_switch_id() {
    let at = TEST_AUDIT_AT;
    let empty = AuditEntry {
        action: AuditAction::LegacyFlag,
        subject: Some(AuditSubject::LegacyFlags),
        document_ids: Vec::new(),
        count: 1,
        target: Some(AuditTarget::LegacySwitch("")),
    };
    assert!(matches!(validate(at, &empty), Err(AuditError::Invalid)));
    const TOO_LONG: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let long = AuditEntry {
        target: Some(AuditTarget::LegacySwitch(TOO_LONG)),
        ..empty.clone()
    };
    assert!(matches!(validate(at, &long), Err(AuditError::Invalid)));
    assert_eq!(
        AuditTarget::LegacySwitch("v1.entries.read").as_text(),
        "v1.entries.read"
    );
    let role = crate::id::CoreId::from_bytes([0xab; 16]);
    assert_eq!(AuditTarget::Role(role).as_text(), "ab".repeat(16));
    assert!(!AuditTarget::Role(role).as_text().is_empty());
}

async fn last_action(pool: &sqlx::SqlitePool) -> (String, i64, Vec<u8>) {
    let row =
        sqlx::query("SELECT action, count, document_ids FROM audit_log ORDER BY id DESC LIMIT 1")
            .fetch_one(pool)
            .await
            .expect("audit");
    (
        row.get("action"),
        row.get("count"),
        row.get::<Option<Vec<u8>>, _>("document_ids")
            .unwrap_or_default(),
    )
}

#[tokio::test]
async fn hard_delete_entries_gives_action_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    entries::write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[EntryWrite::Insert {
            id,
            values: EntryValues {
                measured_at: instant(T),
                utc_offset: None,
                kind: Some(EntryKind::Sgv),
                sgv_mgdl: Some(crate::number::FiniteF64::try_from(100.0).expect("finite")),
                mbg_mgdl: None,
                direction: Some(Direction::Flat),
                trend: None,
                trend_rate: None,
                delta: None,
                noise: None,
                raw_filtered: None,
                raw_unfiltered: None,
                rssi: None,
                device: None,
                cal_slope: None,
                cal_intercept: None,
                cal_scale: None,
                is_calibration: None,
            },
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    entries::delete(&mut tx, &[id]).await.expect("delete");
    tx.commit().await.expect("commit");
    let (action, count, blob) = last_action(&db.pool).await;
    assert_eq!(action, "delete");
    assert_eq!(count, 1);
    assert_eq!(blob, id.as_bytes());
    db.close().await;
}

#[tokio::test]
async fn hard_delete_treatments_gives_action_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    treatments::write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[TreatmentWrite::Insert {
            id,
            values: TreatmentValues {
                occurred_at: instant(T),
                utc_offset: None,
                event_type: None,
                insulin: None,
                carbs: None,
                fat: None,
                protein: None,
                duration_min: None,
                rate: None,
                percent: None,
                absolute: None,
                relative: None,
                notes: None,
                author: None,
                glucose: None,
                glucose_source: None,
                targets: None,
                profile_name: None,
            },
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    treatments::delete(&mut tx, &[id]).await.expect("delete");
    tx.commit().await.expect("commit");
    assert_eq!(last_action(&db.pool).await.0, "delete");
    db.close().await;
}

#[tokio::test]
async fn hard_delete_devicestatus_gives_action_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    devicestatus::write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[DeviceStatusWrite::Insert {
            id,
            values: DeviceStatusValues {
                recorded_at: instant(T),
                utc_offset: None,
                device: None,
                uploader: None,
                pump: None,
                loop_status: None,
                openaps: None,
            },
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    devicestatus::delete(&mut tx, &[id]).await.expect("delete");
    tx.commit().await.expect("commit");
    assert_eq!(last_action(&db.pool).await.0, "delete");
    db.close().await;
}

#[tokio::test]
async fn hard_delete_app_settings_gives_action_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    app_settings::write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[AppSettingsWrite::Insert {
            id,
            values: AppSettingsValues {
                app_key: AppKey::new("synthetic-app".to_owned()).expect("key"),
            },
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    app_settings::delete(&mut tx, &[id]).await.expect("delete");
    tx.commit().await.expect("commit");
    assert_eq!(last_action(&db.pool).await.0, "delete");
    db.close().await;
}

#[tokio::test]
async fn hard_delete_food_gives_action_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    food::write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[FoodWrite::Insert {
            id,
            values: FoodValues {
                occurred_at: instant(T),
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
            },
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    food::delete(&mut tx, &[id]).await.expect("delete");
    tx.commit().await.expect("commit");
    assert_eq!(last_action(&db.pool).await.0, "delete");
    db.close().await;
}

#[tokio::test]
async fn hard_delete_activity_gives_action_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    activity::write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[ActivityWrite::Insert {
            id,
            values: ActivityValues {
                occurred_at: instant(T),
                kind: None,
                bpm: None,
                steps: None,
                accuracy: None,
                heartrate: None,
                author: None,
            },
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    activity::delete(&mut tx, &[id]).await.expect("delete");
    tx.commit().await.expect("commit");
    assert_eq!(last_action(&db.pool).await.0, "delete");
    db.close().await;
}

#[tokio::test]
async fn activity_write_inserts_one_audit_row() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    activity::write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[ActivityWrite::Insert {
            id,
            values: ActivityValues {
                occurred_at: instant(T),
                kind: None,
                bpm: None,
                steps: None,
                accuracy: None,
                heartrate: None,
                author: None,
            },
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    assert_eq!(audit_count(&db.pool).await, 1);
    let subject: String = sqlx::query_scalar("SELECT subject FROM audit_log")
        .fetch_one(&db.pool)
        .await
        .expect("subject");
    assert_eq!(subject, "activity");
    db.close().await;
}

#[tokio::test]
async fn food_write_in_caller_tx_inserts_one_audit_row() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    food::write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[FoodWrite::Insert {
            id,
            values: FoodValues {
                occurred_at: instant(T),
                utc_offset: None,
                kind: None,
                name: Some(BoundedText::new("synthetic-food".to_owned()).expect("name")),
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
            },
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    assert_eq!(audit_count(&db.pool).await, 1);
    db.close().await;
}

#[tokio::test]
async fn profile_write_inserts_one_audit_row() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    profile::write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[ProfileWrite::Insert {
            id,
            values: ProfileValues {
                recorded_at: instant(T),
                valid_from: Some(instant(T)),
                default_store: None,
                units: crate::glucose::GlucoseUnit::MmolL,
                stores: Vec::new(),
            },
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    assert_eq!(audit_count(&db.pool).await, 1);
    db.close().await;
}

#[tokio::test]
async fn soft_delete_is_action_soft_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    entries::write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[EntryWrite::Insert {
            id,
            values: EntryValues {
                measured_at: instant(T),
                utc_offset: None,
                kind: Some(EntryKind::Sgv),
                sgv_mgdl: Some(crate::number::FiniteF64::try_from(100.0).expect("finite")),
                mbg_mgdl: None,
                direction: Some(Direction::Flat),
                trend: None,
                trend_rate: None,
                delta: None,
                noise: None,
                raw_filtered: None,
                raw_unfiltered: None,
                rssi: None,
                device: None,
                cal_slope: None,
                cal_intercept: None,
                cal_scale: None,
                is_calibration: None,
            },
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    entries::soft_delete(&mut tx, EpochMillis::new(T + 1), &DriftWarner::new(), &[id])
        .await
        .expect("soft");
    tx.commit().await.expect("commit");
    assert_eq!(last_action(&db.pool).await.0, "soft_delete");
    db.close().await;
}

const IMPORT_RUN: ImportAudit = ImportAudit::Record {
    run: 7,
    source: ImportSource::MongoDb,
};

/// Inserts one entries row in `tx` and records its Create event, as a collection write does.
async fn import_row(tx: &mut WriteTx, n: u8) {
    tx.record(event(Collection::Entries, Op::Create, n));
    sqlx::query("INSERT INTO entries (id, measured_at) VALUES (?1, 0)")
        .bind([n; 16].as_slice())
        .execute(&mut **tx)
        .await
        .expect("insert");
}

async fn entries_count(pool: &sqlx::SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM entries")
        .fetch_one(pool)
        .await
        .expect("count")
}

#[tokio::test]
async fn import_audit_record_writes_one_import_row_and_no_write_row() {
    let db = test_db::open().await;
    let ctx = AuditContext {
        actor: Actor::Token(crate::id::CoreId::from_bytes([9; 16])),
        client_ip: Some(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10))),
    };
    let mut tx = WriteTx::begin(&db.pool, ChangeFeed::new(), ctx, EpochMillis::new(T))
        .await
        .expect("begin");
    import_row(&mut tx, 1).await;
    import_row(&mut tx, 2).await;
    tx.set_import_audit(IMPORT_RUN);
    tx.commit().await.expect("commit");
    assert_eq!(audit_count(&db.pool).await, 1);
    let row = sqlx::query(
        "SELECT at, actor_kind, actor_id, client_ip, action, subject, document_ids, count, target FROM audit_log",
    )
    .fetch_one(&db.pool)
    .await
    .expect("row");
    assert_eq!(row.get::<i64, _>("at"), T);
    assert_eq!(row.get::<String, _>("actor_kind"), "token");
    assert_eq!(row.get::<Vec<u8>, _>("actor_id"), vec![9; 16]);
    assert_eq!(row.get::<String, _>("client_ip"), "192.0.2.10");
    assert_eq!(row.get::<String, _>("action"), "import");
    assert!(row.get::<Option<String>, _>("subject").is_none());
    assert!(row.get::<Option<Vec<u8>>, _>("document_ids").is_none());
    assert_eq!(row.get::<i64, _>("count"), 1);
    assert_eq!(row.get::<String, _>("target"), "run 7 mongodb");
    db.close().await;
}

#[tokio::test]
async fn import_audit_recorded_writes_no_audit_row_and_sends_events() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    import_row(&mut tx, 3).await;
    tx.set_import_audit(ImportAudit::Recorded);
    tx.commit().await.expect("commit");
    assert_eq!(audit_count(&db.pool).await, 0);
    assert_eq!(entries_count(&db.pool).await, 1);
    let batch = rx.try_recv().expect("batch");
    assert_eq!(&*batch, &[event(Collection::Entries, Op::Create, 3)]);
    db.close().await;
}

#[tokio::test]
async fn import_audit_record_without_events_writes_the_row() {
    let db = test_db::open().await;
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    tx.set_import_audit(ImportAudit::Record {
        run: 12,
        source: ImportSource::Api,
    });
    tx.commit().await.expect("commit");
    let (action, count, ids) = last_action(&db.pool).await;
    assert_eq!((action.as_str(), count, ids.len()), ("import", 1, 0));
    db.close().await;
}

#[tokio::test]
async fn import_audit_with_explicit_entry_fails_commit() {
    let db = test_db::open().await;
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    // No change events: only the import rule can refuse the explicit entry.
    tx.set_import_audit(IMPORT_RUN);
    tx.set_legacy_flag_audit("v1.entries.read");
    let err = tx.commit().await.expect_err("conflicting audit");
    assert!(
        matches!(err, CommitError::Audit(AuditError::Invalid)),
        "{err:?}"
    );
    assert_eq!(audit_count(&db.pool).await, 0);
    assert_eq!(entries_count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn import_audit_with_hard_delete_fails_commit() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    entries::write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[EntryWrite::Insert {
            id,
            values: EntryValues {
                measured_at: instant(T),
                utc_offset: None,
                kind: Some(EntryKind::Sgv),
                sgv_mgdl: None,
                mbg_mgdl: None,
                direction: Some(Direction::Flat),
                trend: None,
                trend_rate: None,
                delta: None,
                noise: None,
                raw_filtered: None,
                raw_unfiltered: None,
                rssi: None,
                device: None,
                cal_slope: None,
                cal_intercept: None,
                cal_scale: None,
                is_calibration: None,
            },
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    let before = audit_count(&db.pool).await;

    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    entries::delete(&mut tx, &[id]).await.expect("delete");
    tx.set_import_audit(ImportAudit::Recorded);
    let err = tx.commit().await.expect_err("import with a hard delete");
    assert!(
        matches!(err, CommitError::Audit(AuditError::Invalid)),
        "{err:?}"
    );
    assert_eq!(audit_count(&db.pool).await, before);
    assert_eq!(entries_count(&db.pool).await, 1);
    db.close().await;
}

#[tokio::test]
async fn import_target_text_passes_the_target_check() {
    let entry = AuditEntry {
        action: AuditAction::Import,
        subject: None,
        document_ids: Vec::new(),
        count: 1,
        target: Some(AuditTarget::ImportRun {
            run: i64::MAX,
            source: ImportSource::MongoExport,
        }),
    };
    validate(TEST_AUDIT_AT, &entry).expect("valid");
    assert_eq!(
        entry.target.as_ref().map(AuditTarget::as_text).as_deref(),
        Some("run 9223372036854775807 mongoexport")
    );
    for (source, text) in [
        (ImportSource::Api, "run 1 api"),
        (ImportSource::V1Json, "run 1 v1_json"),
        (ImportSource::MongoExport, "run 1 mongoexport"),
        (ImportSource::MongoDb, "run 1 mongodb"),
    ] {
        assert_eq!(AuditTarget::ImportRun { run: 1, source }.as_text(), text);
    }
    // The table CHECK accepts the action and the longest target.
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    insert(&mut conn, test_audit_context(), TEST_AUDIT_AT, &[entry])
        .await
        .expect("the CHECKs accept an import entry");
    drop(conn);
    assert_eq!(last_action(&db.pool).await.0, "import");
    db.close().await;
}

#[tokio::test]
async fn dropped_commit_future_still_commits_an_import_batch() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    import_row(&mut tx, 5).await;
    tx.set_import_audit(IMPORT_RUN);
    let _timed = tokio::time::timeout(Duration::ZERO, tx.commit()).await;
    let batch = tokio::time::timeout(Duration::from_secs(5), rx.recv())
        .await
        .expect("recv wait")
        .expect("batch");
    assert_eq!(&*batch, &[event(Collection::Entries, Op::Create, 5)]);
    assert_eq!(entries_count(&db.pool).await, 1);
    assert_eq!(last_action(&db.pool).await.0, "import");
    db.close().await;
}

#[tokio::test]
async fn second_set_import_audit_fails_commit() {
    let db = test_db::open().await;
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    import_row(&mut tx, 6).await;
    tx.set_import_audit(ImportAudit::Recorded);
    tx.set_import_audit(IMPORT_RUN);
    let err = tx.commit().await.expect_err("two import audits");
    assert!(
        matches!(err, CommitError::Audit(AuditError::Invalid)),
        "{err:?}"
    );
    assert_eq!(audit_count(&db.pool).await, 0);
    assert_eq!(entries_count(&db.pool).await, 0);
    db.close().await;
}

#[test]
fn actor_from_stored_round_trips_every_variant() {
    let token = IdSource::sequence(T as u64, 7).next_id();
    for actor in [
        Actor::System,
        Actor::Token(token),
        Actor::ApiSecret,
        Actor::Anonymous,
    ] {
        let id = actor.actor_id().map(|id| id.as_bytes().to_vec());
        assert_eq!(
            Actor::from_stored(actor.as_str(), id.as_deref()),
            Some(actor)
        );
    }
}

#[test]
fn actor_from_stored_refuses_pairs_no_variant_writes() {
    let id = [7_u8; 16];
    assert_eq!(Actor::from_stored("user", Some(&id)), None);
    assert_eq!(Actor::from_stored("token", None), None);
    assert_eq!(Actor::from_stored("token", Some(&id[..15])), None);
    assert_eq!(Actor::from_stored("system", Some(&id)), None);
    assert_eq!(Actor::from_stored("api_secret", Some(&id)), None);
    assert_eq!(Actor::from_stored("anonymous", Some(&id)), None);
    assert_eq!(Actor::from_stored("", None), None);
}

#[test]
fn reset_secret_is_not_an_override_for_change_events() {
    let write = [event(Collection::Entries, Op::Create, 1)];
    let delete = [event(Collection::Entries, Op::Delete, 2)];
    for pending in [&write[..], &delete[..]] {
        assert!(matches!(
            entry_from_events(pending, Some(AuditAction::ResetSecret)),
            Err(AuditError::Invalid)
        ));
    }
    assert_eq!(AuditAction::ResetSecret.as_str(), "reset_secret");
}
