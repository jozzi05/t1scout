//! Device-status Nightscout store and v1 conversion tests. Generated values only.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};
use sqlx::{Row, SqlitePool};
use t1scout_core::change_feed::{ChangeFeed, Collection, Op};
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::db;
use t1scout_core::devicestatus::DeviceStatusColumn;
use t1scout_core::devicestatus::{self as core, MAX_WRITE_DEVICESTATUS};
use t1scout_core::id::IdSource;
use t1scout_core::query::{
    CmpOp, DEFAULT_STATEMENT_BUDGET, Field, Filter, PageQuery, Value as QueryValue, Visibility,
};
use t1scout_core::test_db::{self, TestDb, apply_sql_file, capture_logs, migration_files};
use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

use super::query::{DevicestatusField, NsDevicestatusColumn, V1_DEFAULT_SORT};
use super::sql::{GET_SQL, build_lookup_query, insert_rows_per_chunk};
use super::*;
use crate::ids::NsIdSource;
use crate::pipeline::caps::CapError;
use crate::pipeline::error::PipelineError;

const T: i64 = 1_768_464_000_000;
const ID_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaa";
const ID_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbb";
const UUID: &str = "550e8400-e29b-41d4-a716-446655440000";

fn now() -> DocInstant {
    DocInstant::new(T + 1000).expect("now in range")
}

fn prepare(body: &str) -> Vec<V1DevicestatusDoc> {
    prepare_v1_devicestatus_post_sync(body.as_bytes(), now()).expect("prepare")
}

fn prepare_err(body: &str) -> PrepareV1DevicestatusError {
    prepare_v1_devicestatus_post_sync(body.as_bytes(), now()).expect_err("prepare error")
}

struct Fx {
    db: TestDb,
    store: DevicestatusStore,
    clock: Clock,
    feed: ChangeFeed,
}

async fn fx() -> Fx {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T + 1000));
    let feed = ChangeFeed::new();
    let store = DevicestatusStore::new(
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

    async fn write(
        &self,
        docs: Vec<V1DevicestatusDoc>,
    ) -> Result<Vec<WrittenDevicestatus>, NsDevicestatusError> {
        self.clock.set(EpochMillis::new(T + 1000));
        self.store
            .write_v1(t1scout_core::audit::test_audit_context(), docs)
            .await
    }

    async fn ok(&self, docs: Vec<V1DevicestatusDoc>) -> Vec<WrittenDevicestatus> {
        self.write(docs).await.expect("write")
    }

    async fn post(&self, body: &str) -> Vec<WrittenDevicestatus> {
        self.ok(prepare(body)).await
    }

    async fn scalar(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(self.pool())
            .await
            .expect("scalar")
    }

    async fn rows(&self) -> i64 {
        let core = self.scalar("SELECT count(*) FROM devicestatus").await;
        assert_eq!(
            core,
            self.scalar("SELECT count(*) FROM ns_devicestatus").await
        );
        core
    }

    async fn last(&self) -> i64 {
        self.scalar("SELECT last FROM change_clock").await
    }

    async fn original(&self, ns_id: &str) -> Value {
        let row = self
            .store
            .get_by_ns_id(ns_id)
            .await
            .expect("get")
            .expect("row");
        serde_json::from_str(&row.ns.original).expect("original json")
    }
}

fn original_json(doc: &V1DevicestatusDoc) -> Value {
    serde_json::from_str(doc.original.as_text()).expect("original")
}

#[tokio::test]
async fn v1_devicestatus_024_no_id_always_inserts() {
    let fx = fx().await;
    fx.post(&format!(
        r#"[{{"created_at":{T},"device":"synthetic-uploader"}},{{"created_at":{T},"device":"synthetic-uploader"}}]"#
    ))
    .await;
    assert_eq!(fx.rows().await, 2);
    fx.db.close().await;
}

#[tokio::test]
async fn v1_devicestatus_025_resent_id_skipped_across_calls() {
    let fx = fx().await;
    let first = fx
        .post(&format!(
            r#"{{"_id":"{ID_A}","created_at":{T},"uploader":{{"battery":80}}}}"#
        ))
        .await;
    let second = fx
        .post(&format!(
            r#"{{"_id":"{ID_A}","created_at":{T},"uploader":{{"battery":10}}}}"#
        ))
        .await;
    assert_eq!(fx.rows().await, 1);
    assert!(!second[0].created);
    assert_eq!(second[0].ns_id, first[0].ns_id);
    assert!(first[0].modified_at.is_some());
    assert!(first[0].server_created_at.is_some());
    assert_eq!(first[0].doc.created_at, second[0].doc.created_at);
    let stored = fx
        .store
        .get_by_ns_id(ID_A)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(
        stored.core.values.uploader.as_ref().and_then(|u| u.battery),
        Some(80)
    );
    assert_eq!(
        original_json_value(&stored.ns.original)["uploader"]["battery"],
        json!(80)
    );
    fx.db.close().await;
}

fn original_json_value(text: &str) -> Value {
    serde_json::from_str(text).expect("original")
}

#[tokio::test]
async fn v1_devicestatus_025_same_id_twice_in_one_batch() {
    let fx = fx().await;
    let written = fx
        .post(&format!(
            r#"[{{"_id":"{ID_A}","created_at":{T},"device":"first"}},{{"_id":"{ID_A}","created_at":{T},"device":"second"}},{{"_id":"{ID_B}","created_at":{T},"device":"other"}}]"#
        ))
        .await;
    assert_eq!(written.len(), 3);
    assert!(written[0].created);
    assert!(!written[1].created);
    assert!(written[2].created);
    assert_eq!(fx.rows().await, 2);
    let a = fx.store.get_by_ns_id(ID_A).await.expect("get").expect("a");
    assert_eq!(
        a.core.values.device.as_ref().map(|d| d.as_str()),
        Some("first")
    );
    fx.db.close().await;
}

#[tokio::test]
async fn v1_devicestatus_025_hex_case_is_one_id() {
    let fx = fx().await;
    fx.post(&format!(
        r#"{{"_id":"{ID_A}","created_at":{T},"device":"lower"}}"#
    ))
    .await;
    let again = fx
        .post(&format!(
            r#"{{"_id":"AAAAAAAAAAAAAAAAAAAAAAAA","created_at":{T},"device":"upper"}}"#
        ))
        .await;
    assert!(!again[0].created);
    assert_eq!(fx.rows().await, 1);
    fx.db.close().await;
}

#[tokio::test]
async fn resent_id_of_soft_deleted_row_is_skipped() {
    let fx = fx().await;
    let written = fx
        .post(&format!(
            r#"{{"_id":"{ID_A}","created_at":{T},"device":"kept"}}"#
        ))
        .await;
    fx.store
        .soft_delete(t1scout_core::audit::test_audit_context(), &[written[0].row])
        .await
        .expect("soft delete");
    let again = fx
        .post(&format!(
            r#"{{"_id":"{ID_A}","created_at":{T},"device":"resent"}}"#
        ))
        .await;
    assert!(!again[0].created);
    assert_eq!(fx.rows().await, 1);
    let stored = fx
        .store
        .get_by_ns_id(ID_A)
        .await
        .expect("get")
        .expect("row");
    assert!(stored.core.deleted_at.is_some());
    assert_eq!(
        stored.core.values.device.as_ref().map(|d| d.as_str()),
        Some("kept")
    );
    fx.db.close().await;
}

#[tokio::test]
async fn original_keeps_unknown_and_typed_fields() {
    let fx = fx().await;
    let written = fx
        .post(&format!(
            r#"{{"device":"synthetic-uploader","created_at":{T},"uploader":{{"battery":80}},"xdripjs":{{"x":1}},"openaps":{{"iob":{{"iob":0.4}},"suggested":{{"x":1}}}},"pump":{{"extended":{{"ActiveProfile":"default"}}}}}}"#
        ))
        .await;
    let stored = fx
        .store
        .get_by_ns_id(&written[0].ns_id)
        .await
        .expect("get")
        .expect("row");
    let original = original_json_value(&stored.ns.original);
    assert_eq!(original["uploader"]["battery"], json!(80));
    assert_eq!(original["xdripjs"]["x"], json!(1));
    assert_eq!(original["openaps"]["iob"]["iob"], json!(0.4));
    assert_eq!(original["openaps"]["suggested"]["x"], json!(1));
    assert_eq!(
        original["pump"]["extended"]["ActiveProfile"],
        json!("default")
    );
    assert_eq!(
        stored.core.values.uploader.as_ref().and_then(|u| u.battery),
        Some(80)
    );
    assert_eq!(
        stored
            .core
            .values
            .openaps
            .as_ref()
            .and_then(|o| o.iob)
            .map(|n| n.get()),
        Some(0.4)
    );
    fx.db.close().await;
}

#[tokio::test]
async fn non_object_subtree_creates_no_child_row() {
    let fx = fx().await;
    fx.post(&format!(
        r#"[{{"_id":"{ID_A}","created_at":{T},"uploader":null}},{{"_id":"{ID_B}","created_at":{T},"uploader":5}}]"#
    ))
    .await;
    assert_eq!(
        fx.scalar("SELECT count(*) FROM devicestatus_uploader")
            .await,
        0
    );
    let original_a = fx.original(ID_A).await;
    assert!(
        original_a
            .as_object()
            .expect("original object")
            .contains_key("uploader")
    );
    assert_eq!(original_a["uploader"], Value::Null);
    let original_b = fx.original(ID_B).await;
    assert!(
        original_b
            .as_object()
            .expect("original object")
            .contains_key("uploader")
    );
    assert_eq!(original_b["uploader"], json!(5));
    fx.db.close().await;
}

#[tokio::test]
async fn kd39_integer_leaves_store_or_null() {
    let fx = fx().await;
    fx.post(&format!(
        r#"{{"_id":"{ID_A}","created_at":{T},"uploaderBattery":80,"uploader":{{"battery":80.0}},"pump":{{"battery":{{"percent":"80"}}}}}}"#
    ))
    .await;
    let stored = fx
        .store
        .get_by_ns_id(ID_A)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(stored.ns.uploader_battery, Some(80));
    assert_eq!(
        stored.core.values.uploader.as_ref().and_then(|u| u.battery),
        Some(80)
    );
    assert_eq!(
        stored
            .core
            .values
            .pump
            .as_ref()
            .and_then(|p| p.battery_percent),
        Some(80)
    );

    let id_int = "ffffffffffffffffffffffff";
    fx.post(&format!(
        r#"{{"_id":"{id_int}","created_at":{T},"uploader":{{"battery":80}}}}"#
    ))
    .await;
    let as_int = fx
        .store
        .get_by_ns_id(id_int)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(
        as_int.core.values.uploader.as_ref().and_then(|u| u.battery),
        Some(80)
    );
    let id_str = "111111111111111111111111";
    fx.post(&format!(
        r#"{{"_id":"{id_str}","created_at":{T},"uploader":{{"battery":"80"}}}}"#
    ))
    .await;
    let as_str = fx
        .store
        .get_by_ns_id(id_str)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(
        as_str.core.values.uploader.as_ref().and_then(|u| u.battery),
        Some(80)
    );

    fx.post(&format!(
        r#"{{"_id":"{ID_B}","created_at":{T},"uploaderBattery":80.5,"uploader":{{"battery":"x"}},"pump":{{"battery":{{"percent":true}}}}}}"#
    ))
    .await;
    let bad = fx
        .store
        .get_by_ns_id(ID_B)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(bad.ns.uploader_battery, None);
    assert_eq!(
        bad.core.values.uploader.as_ref().and_then(|u| u.battery),
        None
    );
    assert_eq!(
        bad.core
            .values
            .pump
            .as_ref()
            .and_then(|p| p.battery_percent),
        None
    );
    let original = original_json_value(&bad.ns.original);
    assert_eq!(original["uploaderBattery"], json!(80.5));
    assert_eq!(original["uploader"]["battery"], json!("x"));
    assert_eq!(original["pump"]["battery"]["percent"], json!(true));

    let id_true = "222222222222222222222222";
    fx.post(&format!(
        r#"{{"_id":"{id_true}","created_at":{T},"uploader":{{"battery":true}}}}"#
    ))
    .await;
    let as_true = fx
        .store
        .get_by_ns_id(id_true)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(
        as_true
            .core
            .values
            .uploader
            .as_ref()
            .and_then(|u| u.battery),
        None
    );
    assert_eq!(
        original_json_value(&as_true.ns.original)["uploader"]["battery"],
        json!(true)
    );

    let id_batt_str = "333333333333333333333333";
    fx.post(&format!(
        r#"{{"_id":"{id_batt_str}","created_at":{T},"uploaderBattery":"80"}}"#
    ))
    .await;
    let as_batt_str = fx
        .store
        .get_by_ns_id(id_batt_str)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(as_batt_str.ns.uploader_battery, Some(80));

    let id_batt_x = "444444444444444444444444";
    fx.post(&format!(
        r#"{{"_id":"{id_batt_x}","created_at":{T},"uploaderBattery":"x"}}"#
    ))
    .await;
    let as_batt_x = fx
        .store
        .get_by_ns_id(id_batt_x)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(as_batt_x.ns.uploader_battery, None);
    assert_eq!(
        original_json_value(&as_batt_x.ns.original)["uploaderBattery"],
        json!("x")
    );

    let id_batt_true = "555555555555555555555555";
    fx.post(&format!(
        r#"{{"_id":"{id_batt_true}","created_at":{T},"uploaderBattery":true}}"#
    ))
    .await;
    let as_batt_true = fx
        .store
        .get_by_ns_id(id_batt_true)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(as_batt_true.ns.uploader_battery, None);
    assert_eq!(
        original_json_value(&as_batt_true.ns.original)["uploaderBattery"],
        json!(true)
    );
    fx.db.close().await;
}

#[tokio::test]
async fn kd39_real_instant_and_text_leaves() {
    let fx = fx().await;
    fx.post(&format!(
        r#"{{"_id":"{ID_A}","created_at":{T},"pump":{{"reservoir":112.5,"clock":{T}}},"openaps":{{"iob":{{"iob":0.4}}}},"loop":{{"iob":{{"iob":0.5}},"cob":{{"cob":12}},"enacted":{{"timestamp":{T}}},"failureReason":"loop failed"}}}}"#
    ))
    .await;
    let stored = fx
        .store
        .get_by_ns_id(ID_A)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(
        stored
            .core
            .values
            .pump
            .as_ref()
            .and_then(|p| p.reservoir)
            .map(|n| n.get()),
        Some(112.5)
    );
    assert_eq!(
        stored
            .core
            .values
            .openaps
            .as_ref()
            .and_then(|o| o.iob)
            .map(|n| n.get()),
        Some(0.4)
    );
    assert_eq!(
        stored
            .core
            .values
            .pump
            .as_ref()
            .and_then(|p| p.clock)
            .map(|t| t.get().get()),
        Some(T)
    );
    assert_eq!(
        stored
            .core
            .values
            .loop_status
            .as_ref()
            .and_then(|l| l.iob)
            .map(|n| n.get()),
        Some(0.5)
    );
    assert_eq!(
        stored
            .core
            .values
            .loop_status
            .as_ref()
            .and_then(|l| l.cob)
            .map(|n| n.get()),
        Some(12.0)
    );
    assert_eq!(
        stored.core.values.loop_status.as_ref().map(|l| l.enacted),
        Some(true)
    );
    assert_eq!(
        stored
            .core
            .values
            .loop_status
            .as_ref()
            .and_then(|l| l.enacted_at)
            .map(|t| t.get().get()),
        Some(T)
    );
    assert_eq!(
        stored
            .core
            .values
            .loop_status
            .as_ref()
            .and_then(|l| l.failure_reason.as_ref())
            .map(|t| t.as_str()),
        Some("loop failed")
    );

    let long = "x".repeat(16_385);
    fx.post(&format!(
        r#"{{"_id":"{ID_B}","created_at":{T},"pump":{{"reservoir":true,"clock":"nope"}},"openaps":{{"iob":[{{"iob":0.4}}]}},"loop":{{"iob":{{"iob":true}},"cob":{{"cob":[]}},"enacted":5,"failureReason":{}}}}}"#,
        serde_json::to_string(&long).expect("json")
    ))
    .await;
    let bad = fx
        .store
        .get_by_ns_id(ID_B)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(
        bad.core.values.pump.as_ref().and_then(|p| p.reservoir),
        None
    );
    assert_eq!(bad.core.values.pump.as_ref().and_then(|p| p.clock), None);
    assert_eq!(
        bad.core
            .values
            .openaps
            .as_ref()
            .and_then(|o| o.iob)
            .map(|n| n.get()),
        Some(0.4)
    );
    assert_eq!(
        bad.core.values.loop_status.as_ref().and_then(|l| l.iob),
        None
    );
    assert_eq!(
        bad.core.values.loop_status.as_ref().map(|l| l.enacted),
        Some(false)
    );
    assert_eq!(
        bad.core
            .values
            .loop_status
            .as_ref()
            .and_then(|l| l.failure_reason.as_ref()),
        None
    );
    assert_eq!(
        original_json_value(&bad.ns.original)["loop"]["failureReason"]
            .as_str()
            .map(str::len),
        Some(16_385)
    );

    let at_cap = "y".repeat(16_384);
    let id_c = "cccccccccccccccccccccccc";
    fx.post(&format!(
        r#"{{"_id":"{id_c}","created_at":{T},"loop":{{"enacted":{{}},"failureReason":{}}}}}"#,
        serde_json::to_string(&at_cap).expect("json")
    ))
    .await;
    let cap = fx
        .store
        .get_by_ns_id(id_c)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(
        cap.core
            .values
            .loop_status
            .as_ref()
            .and_then(|l| l.failure_reason.as_ref())
            .map(|t| t.as_str().len()),
        Some(16_384)
    );
    assert_eq!(
        cap.core.values.loop_status.as_ref().map(|l| l.enacted),
        Some(true)
    );

    let id_d = "dddddddddddddddddddddddd";
    fx.post(&format!(
        r#"{{"_id":"{id_d}","created_at":{T},"openaps":{{"iob":[]}}}}"#
    ))
    .await;
    let empty = fx
        .store
        .get_by_ns_id(id_d)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(empty.core.values.openaps.as_ref().and_then(|o| o.iob), None);

    let id_e = "eeeeeeeeeeeeeeeeeeeeeeee";
    fx.post(&format!(
        r#"{{"_id":"{id_e}","created_at":{T},"openaps":{{"iob":[5]}}}}"#
    ))
    .await;
    let first = fx
        .store
        .get_by_ns_id(id_e)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(first.core.values.openaps.as_ref().and_then(|o| o.iob), None);

    let id_f = "abababababababababababab";
    fx.post(&format!(
        r#"{{"_id":"{id_f}","created_at":{T},"loop":{{"cob":{{"cob":[]}}}}}}"#
    ))
    .await;
    let cob_array = fx
        .store
        .get_by_ns_id(id_f)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(
        cob_array
            .core
            .values
            .loop_status
            .as_ref()
            .and_then(|l| l.cob),
        None
    );
    assert_eq!(
        original_json_value(&cob_array.ns.original)["loop"]["cob"]["cob"],
        json!([])
    );

    let id_g = "cdcdcdcdcdcdcdcdcdcdcdcd";
    fx.post(&format!(
        r#"{{"_id":"{id_g}","created_at":{T},"loop":{{"failureReason":12}}}}"#
    ))
    .await;
    let reason_num = fx
        .store
        .get_by_ns_id(id_g)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(
        reason_num
            .core
            .values
            .loop_status
            .as_ref()
            .and_then(|l| l.failure_reason.as_ref()),
        None
    );
    assert_eq!(
        original_json_value(&reason_num.ns.original)["loop"]["failureReason"],
        json!(12)
    );

    let id_h = "efefefefefefefefefefefef";
    fx.post(&format!(
        r#"{{"_id":"{id_h}","created_at":{T},"pump":{{"reservoir":"112.5","clock":"{T}"}}}}"#
    ))
    .await;
    let pump_str = fx
        .store
        .get_by_ns_id(id_h)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(
        pump_str
            .core
            .values
            .pump
            .as_ref()
            .and_then(|p| p.reservoir)
            .map(|n| n.get()),
        Some(112.5)
    );
    assert_eq!(
        pump_str
            .core
            .values
            .pump
            .as_ref()
            .and_then(|p| p.clock)
            .map(|t| t.get().get()),
        Some(T)
    );
    fx.db.close().await;
}

#[tokio::test]
async fn one_bad_document_in_batch() {
    let fx = fx().await;
    fx.post(&format!(
        r#"[{{"_id":"{ID_A}","created_at":{T},"uploader":{{"battery":80}}}},{{"_id":"{ID_B}","created_at":{T},"uploader":{{"battery":80.5}}}}]"#
    ))
    .await;
    assert_eq!(fx.rows().await, 2);
    let second = fx
        .store
        .get_by_ns_id(ID_B)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(
        second.core.values.uploader.as_ref().and_then(|u| u.battery),
        None
    );
    assert_eq!(
        original_json_value(&second.ns.original)["uploader"]["battery"],
        json!(80.5)
    );

    let err = prepare_v1_devicestatus_post_sync(
        format!(r#"[{{"_id":"{ID_A}","created_at":{T}}},{{"_id":"{UUID}","created_at":{T}}}]"#)
            .as_bytes(),
        now(),
    )
    .expect_err("uuid");
    assert!(matches!(
        err,
        PrepareV1DevicestatusError::InvalidId { doc: Some(1) }
    ));
    fx.db.close().await;
}

#[test]
fn kd39_debug_log_names_path_not_value() {
    let (capture, _guard) = capture_logs();
    let marker = "kd39-marker-text-not-for-logs";
    let _ = prepare(&format!(
        r#"{{"created_at":{T},"uploader":{{"battery":80.5}},"loop":{{"failureReason":"{marker}"}}}}"#
    ));
    let long = "z".repeat(16_385);
    let _ = prepare(&format!(
        r#"{{"created_at":{T},"loop":{{"failureReason":{}}}}}"#,
        serde_json::to_string(&long).expect("json")
    ));
    let text = capture.text();
    assert!(text.contains("uploader.battery"), "{text}");
    assert!(text.contains("loop.failureReason"), "{text}");
    assert!(!text.contains("80.5"), "{text}");
    assert!(!text.contains(marker), "{text}");
    assert!(!text.contains(&long), "{text}");

    let (capture, _guard) = capture_logs();
    let _ = prepare(&format!(
        r#"{{"created_at":{T},"uploader":{{"battery":null}}}}"#
    ));
    let text = capture.text();
    assert!(!text.contains("uploader.battery"), "{text}");
}

#[tokio::test]
async fn null_typed_field_is_absent() {
    let fx = fx().await;
    fx.post(&format!(
        r#"{{"_id":"{ID_A}","created_at":{T},"uploader":{{"battery":null}}}}"#
    ))
    .await;
    let stored = fx
        .store
        .get_by_ns_id(ID_A)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(
        stored.core.values.uploader.as_ref().and_then(|u| u.battery),
        None
    );
    let original = original_json_value(&stored.ns.original);
    assert!(
        original["uploader"]
            .as_object()
            .expect("uploader object")
            .contains_key("battery")
    );
    assert_eq!(original["uploader"]["battery"], Value::Null);
    fx.db.close().await;
}

#[test]
fn created_at_missing_becomes_now() {
    let docs = prepare(r#"{"device":"synthetic-uploader"}"#);
    assert_eq!(docs[0].created_at, now());
    assert!(original_json(&docs[0]).get("created_at").is_none());
}

#[test]
fn post_uuid_id_is_invalid_id() {
    let err = prepare_err(&format!(r#"{{"_id":"{UUID}","created_at":{T}}}"#));
    assert!(matches!(
        err,
        PrepareV1DevicestatusError::InvalidId { doc: None }
    ));
}

#[test]
fn original_cap_is_exact() {
    let overhead = r#"{"k":""}"#.len();
    let ok = format!(
        r#"{{"k":"{}"}}"#,
        "x".repeat(super::original::ORIGINAL_MAX_BYTES - overhead)
    );
    let docs = prepare(&ok);
    assert_eq!(
        docs[0].original.as_text().len(),
        super::original::ORIGINAL_MAX_BYTES
    );
    let over = format!(
        r#"{{"k":"{}"}}"#,
        "x".repeat(super::original::ORIGINAL_MAX_BYTES - overhead + 1)
    );
    assert!(matches!(
        prepare_err(&over),
        PrepareV1DevicestatusError::Original { .. }
    ));
    let keys: String = (0..257)
        .map(|i| format!(r#""k{i}":0"#))
        .collect::<Vec<_>>()
        .join(",");
    assert!(matches!(
        prepare_err(&format!("{{{keys}}}")),
        PrepareV1DevicestatusError::Original { .. }
    ));
}

#[tokio::test]
async fn empty_document_stores_empty_original() {
    let fx = fx().await;
    let written = fx.post("{}").await;
    let stored = fx
        .store
        .get_by_ns_id(&written[0].ns_id)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(stored.ns.original, "{}");
    fx.db.close().await;
}

#[test]
fn original_keeps_plain_text_and_truncates_predbgs() {
    let mut iob = vec!["1".to_owned(); 289];
    iob[0] = "100".to_owned();
    let body = format!(
        r#"{{"created_at":{T},"note":"<3 & ok","openaps":{{"suggested":{{"predBGs":{{"IOB":[{iob}],"COB":[1],"UAM":[1],"ZT":[1]}}}},"enacted":{{"predBGs":{{"IOB":[{iob}],"COB":[1],"UAM":[1],"ZT":[1]}}}}}}}}"#,
        iob = iob.join(",")
    );
    let docs = prepare(&body);
    let original = original_json(&docs[0]);
    assert_eq!(original["note"], json!("<3 & ok"));
    assert_eq!(
        original["openaps"]["suggested"]["predBGs"]["IOB"]
            .as_array()
            .map(Vec::len),
        Some(288)
    );
    assert_eq!(
        original["openaps"]["suggested"]["predBGs"]["IOB"][0],
        json!(100)
    );
    assert_eq!(
        original["openaps"]["enacted"]["predBGs"]["IOB"]
            .as_array()
            .map(Vec::len),
        Some(288)
    );
}

#[tokio::test]
async fn original_jsonb_round_trip_including_kd11_numbers() {
    let fx = fx().await;
    fx.post(&format!(
        r#"{{"_id":"{ID_A}","created_at":{T},"big":9007199254740993,"huge":100000000000000000000,"tiny":0.000001}}"#
    ))
    .await;
    let stored = fx
        .store
        .get_by_ns_id(ID_A)
        .await
        .expect("get")
        .expect("row");
    assert!(stored.ns.original.contains("9007199254740993"));
    let parsed = original_json_value(&stored.ns.original);
    assert_eq!(parsed["big"], json!(9007199254740993_u64));
    fx.db.close().await;
}

#[tokio::test]
async fn ns_insert_failure_rolls_back_core_and_tick() {
    let fx = fx().await;
    let mut rx = fx.feed.subscribe();
    let ids = NsIdSource::sequence(1_768_464_000, 1);
    let _first = ids.next_object_id();
    let second = ids.next_object_id().to_hex();
    sqlx::query("INSERT INTO devicestatus (id, recorded_at) VALUES (?1, ?2)")
        .bind([9u8; 16].to_vec())
        .bind(T)
        .execute(fx.pool())
        .await
        .expect("core");
    sqlx::query(
        "INSERT INTO ns_devicestatus (devicestatus_id, ns_id, id_kind, original) VALUES (?1, ?2, 0, jsonb('{}'))",
    )
    .bind([9u8; 16].to_vec())
    .bind(&second)
    .execute(fx.pool())
    .await
    .expect("ns");
    let err = fx
        .write(prepare(&format!(
            r#"[{{"created_at":{T},"device":"a","uploader":{{"battery":80}}}},{{"created_at":{T},"device":"b"}}]"#
        )))
        .await
        .expect_err("collision");
    assert!(matches!(err, NsDevicestatusError::Db(_)), "{err:?}");
    assert!(rx.try_recv().is_err());
    assert_eq!(
        fx.scalar("SELECT count(*) FROM devicestatus").await,
        1,
        "0 new core rows"
    );
    assert_eq!(fx.scalar("SELECT count(*) FROM ns_devicestatus").await, 1);
    assert_eq!(
        fx.scalar("SELECT count(*) FROM devicestatus_uploader")
            .await,
        0
    );
    assert_eq!(fx.last().await, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn unique_ns_id_match_violation_is_an_error() {
    let fx = fx().await;
    let generated = NsIdSource::sequence(1_768_464_000, 1)
        .next_object_id()
        .to_hex();
    sqlx::query("INSERT INTO devicestatus (id, recorded_at) VALUES (?1, ?2)")
        .bind([7u8; 16].to_vec())
        .bind(T)
        .execute(fx.pool())
        .await
        .expect("core");
    sqlx::query(
        "INSERT INTO ns_devicestatus (devicestatus_id, ns_id, id_kind, original) VALUES (?1, ?2, 0, jsonb('{}'))",
    )
    .bind([7u8; 16].to_vec())
    .bind(&generated)
    .execute(fx.pool())
    .await
    .expect("ns");
    let err = fx
        .write(prepare(&format!(r#"{{"created_at":{T},"device":"new"}}"#)))
        .await
        .expect_err("generated id collides");
    assert!(matches!(err, NsDevicestatusError::Db(_)), "{err:?}");
    assert_eq!(fx.rows().await, 1);
    assert_eq!(fx.last().await, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn get_by_ns_id_finds_either_hex_case_and_includes_deleted() {
    let fx = fx().await;
    let written = fx
        .post(&format!(r#"{{"_id":"{ID_A}","created_at":{T}}}"#))
        .await;
    fx.store
        .soft_delete(t1scout_core::audit::test_audit_context(), &[written[0].row])
        .await
        .expect("soft delete");
    let lower = fx
        .store
        .get_by_ns_id(ID_A)
        .await
        .expect("get")
        .expect("row");
    let upper = fx
        .store
        .get_by_ns_id("AAAAAAAAAAAAAAAAAAAAAAAA")
        .await
        .expect("get")
        .expect("row");
    assert_eq!(lower.core.id, upper.core.id);
    assert!(lower.core.deleted_at.is_some());
    fx.db.close().await;
}

#[tokio::test]
async fn delete_by_filter_cascades_children_and_ns_row() {
    let fx = fx().await;
    fx.post(&format!(
        r#"[{{"_id":"{ID_A}","created_at":{T},"uploader":{{"battery":80}},"pump":{{}},"loop":{{}},"openaps":{{}}}},
            {{"_id":"{ID_B}","created_at":{T},"uploader":{{"battery":70}},"pump":{{}},"loop":{{}},"openaps":{{}}}}]"#
    ))
    .await;
    let n = fx
        .store
        .delete_by_filter(t1scout_core::audit::test_audit_context(), &id_filter(ID_A))
        .await
        .expect("delete");
    assert_eq!(n, 1);
    assert_eq!(fx.rows().await, 1);
    for sql in [
        "SELECT count(*) FROM devicestatus_uploader",
        "SELECT count(*) FROM devicestatus_pump",
        "SELECT count(*) FROM devicestatus_loop",
        "SELECT count(*) FROM devicestatus_openaps",
    ] {
        assert_eq!(fx.scalar(sql).await, 1, "{sql}");
    }
    assert!(fx.store.get_by_ns_id(ID_A).await.expect("get").is_none());
    assert!(fx.store.get_by_ns_id(ID_B).await.expect("get").is_some());
    fx.db.close().await;
}

#[tokio::test]
async fn empty_write_v1_runs_no_sql() {
    let fx = fx().await;
    let written = fx.ok(Vec::new()).await;
    assert!(written.is_empty());
    assert_eq!(fx.rows().await, 0);
    assert_eq!(fx.last().await, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn write_v1_cap_is_checked_before_begin() {
    let fx = fx().await;
    let mut many = Vec::new();
    for _ in 0..=MAX_WRITE_DEVICESTATUS {
        many.push(prepare("{}").pop().expect("one"));
    }
    let err = fx.write(many).await.expect_err("too many");
    assert!(matches!(
        err,
        NsDevicestatusError::Core(core::DeviceStatusError::TooMany)
    ));
    assert_eq!(fx.rows().await, 0);
    assert_eq!(fx.last().await, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn small_aaps_shaped_batch_stores_parseable_original() {
    let fx = fx().await;
    let body = aaps_doc(T, 48, None);
    fx.post(&format!("[{body},{body}]")).await;
    assert_eq!(fx.rows().await, 2);
    let ids: Vec<String> = sqlx::query_scalar("SELECT ns_id FROM ns_devicestatus")
        .fetch_all(fx.pool())
        .await
        .expect("ids");
    for id in ids {
        let original = fx.original(&id).await;
        assert!(original["openaps"]["suggested"]["predBGs"].is_object());
    }
    fx.db.close().await;
}

async fn query_plan_sql(pool: &SqlitePool, sql: &str) -> String {
    let placeholders = sql.bytes().filter(|b| *b == b'?').count();
    let mut query = sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")));
    for _ in 0..placeholders {
        query = query.bind(Option::<String>::None);
    }
    let rows = query.fetch_all(pool).await.expect("EXPLAIN");
    rows.iter()
        .map(|row| row.get::<String, _>("detail"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_lookup_plan(plan: &str) {
    assert!(
        plan.lines()
            .any(|line| line
                .starts_with("SEARCH n USING INDEX ns_devicestatus_ns_id (ns_id_match=?)")),
        "{plan}"
    );
    assert!(
        plan.lines()
            .all(|line| !line.starts_with("SCAN ns_devicestatus") && !line.starts_with("SCAN n")),
        "{plan}"
    );
}

#[tokio::test]
async fn explain_id_lookup_uses_ns_id_match() {
    let fx = fx().await;
    let mut seeded = 0;
    while seeded < 2_000 {
        let n = (2_000 - seeded).min(500);
        let docs: Vec<String> = (0..n)
            .map(|i| aaps_doc(T + (seeded + i) as i64, 4, None))
            .collect();
        fx.post(&format!("[{}]", docs.join(","))).await;
        seeded += n;
    }
    assert!(fx.rows().await >= 2_000);
    assert_explain(&fx).await;
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    assert_explain(&fx).await;
    fx.db.close().await;
}

async fn assert_explain(fx: &Fx) {
    let one = query_plan_sql(
        fx.pool(),
        build_lookup_query(&["seed".to_owned()]).sql().as_str(),
    )
    .await;
    assert_lookup_plan(&one);
    let full_keys: Vec<String> = (0..insert_rows_per_chunk())
        .map(|i| format!("{i:024x}"))
        .collect();
    let full = query_plan_sql(fx.pool(), build_lookup_query(&full_keys).sql().as_str()).await;
    assert_lookup_plan(&full);
    let get = query_plan_sql(fx.pool(), GET_SQL).await;
    assert_lookup_plan(&get);
}

fn migration_version(path: &Path) -> u64 {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.split('_').next())
        .and_then(|version| version.parse().ok())
        .expect("migration version")
}

#[tokio::test]
async fn migration_ns_devicestatus_on_populated_core() {
    let dir = tempfile::TempDir::new().expect("temp dir");
    let path = dir.path().join("test.sqlite");
    let pool = db::sqlite_pool_options()
        .connect_with(db::sqlite_connect_options(&path))
        .await
        .expect("open");
    let files = migration_files();
    let current = files
        .iter()
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains("ns_devicestatus"))
        })
        .expect("ns migration");
    let current_version = migration_version(current);
    for path in &files {
        if migration_version(path) < current_version {
            apply_sql_file(&pool, path).await;
        }
    }
    let parent = vec![3u8; 16];
    sqlx::query("INSERT INTO devicestatus (id, recorded_at, device) VALUES (?1, ?2, 'synthetic')")
        .bind(parent.clone())
        .bind(T)
        .execute(&pool)
        .await
        .expect("seed parent");
    sqlx::query("INSERT INTO devicestatus_uploader (parent_id, battery) VALUES (?1, 80)")
        .bind(parent.clone())
        .execute(&pool)
        .await
        .expect("seed child");
    apply_sql_file(&pool, current).await;
    let surviving: Vec<u8> = sqlx::query_scalar("SELECT id FROM devicestatus")
        .fetch_one(&pool)
        .await
        .expect("parent survives");
    assert_eq!(surviving, parent);
    let child: i64 = sqlx::query_scalar("SELECT battery FROM devicestatus_uploader")
        .fetch_one(&pool)
        .await
        .expect("child survives");
    assert_eq!(child, 80);
    let ns_rows: i64 = sqlx::query_scalar("SELECT count(*) FROM ns_devicestatus")
        .fetch_one(&pool)
        .await
        .expect("ns empty");
    assert_eq!(ns_rows, 0);
    let strict: i64 =
        sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = 'ns_devicestatus'")
            .fetch_one(&pool)
            .await
            .expect("strict");
    assert_eq!(strict, 1);
    pool.close().await;
}

#[tokio::test]
async fn write_v1_across_ns_chunk_boundary() {
    let fx = fx().await;
    fx.post(&format!(
        r#"[{{"_id":"{ID_A}","created_at":{T},"device":"seed-a"}},{{"_id":"{ID_B}","created_at":{T},"device":"seed-b"}}]"#
    ))
    .await;
    let chunk = insert_rows_per_chunk();
    let inserts = chunk + 1;
    let resent = 2usize;
    let n = inserts + resent;
    let mut docs = Vec::with_capacity(n);
    for i in 0..n {
        let id = if i == 0 {
            ID_A.to_owned()
        } else if i == chunk {
            ID_B.to_owned()
        } else {
            format!("{:024x}", i + 16)
        };
        let note = if i + 1 == n {
            "last-across-chunk"
        } else {
            "chunk"
        };
        docs.push(format!(
            r#"{{"_id":"{id}","created_at":{},"device":"chunk-{i}","note":"{note}"}}"#,
            T + i as i64
        ));
    }
    let written = fx.post(&format!("[{}]", docs.join(","))).await;
    assert_eq!(written.len(), n);
    assert!(!written[0].created);
    assert!(!written[chunk].created);
    let created: Vec<_> = written.iter().filter(|row| row.created).collect();
    assert_eq!(created.len(), inserts);
    let stamps: Vec<i64> = created
        .iter()
        .map(|row| row.modified_at.expect("stamp").get())
        .collect();
    assert_eq!(stamps.len(), inserts);
    for pair in stamps.windows(2) {
        assert!(pair[0] < pair[1], "{stamps:?}");
    }
    let unique: HashSet<_> = stamps.iter().copied().collect();
    assert_eq!(unique.len(), stamps.len());
    assert_eq!(
        fx.scalar("SELECT count(*) FROM devicestatus").await,
        i64::try_from(2 + inserts).expect("count")
    );
    assert_eq!(
        fx.scalar("SELECT count(*) FROM ns_devicestatus").await,
        i64::try_from(2 + inserts).expect("count")
    );
    let last_id = format!("{:024x}", n - 1 + 16);
    assert_eq!(
        fx.original(&last_id).await["note"],
        json!("last-across-chunk")
    );
    fx.db.close().await;
}

fn aaps_doc(created: i64, points: usize, id: Option<&str>) -> String {
    let series: String = (0..points)
        .map(|i| (100 + (i % 20)).to_string())
        .collect::<Vec<_>>()
        .join(",");
    let pred = format!(r#"{{"IOB":[{series}],"COB":[{series}],"UAM":[{series}],"ZT":[{series}]}}"#);
    let id_field = id.map(|id| format!(r#""_id":"{id}","#)).unwrap_or_default();
    format!(
        r#"{{{id_field}"device":"synthetic-aaps","created_at":{created},"uploader":{{"battery":80}},"pump":{{"reservoir":112.5,"battery":{{"percent":50}},"clock":{created}}},"openaps":{{"iob":{{"iob":0.4}},"suggested":{{"predBGs":{pred}}},"enacted":{{"predBGs":{pred}}}}}}}"#
    )
}

fn wal_bytes(pool_path: &Path) -> u64 {
    let wal = PathBuf::from(format!("{}-wal", pool_path.display()));
    fs::metadata(wal).map(|m| m.len()).unwrap_or(0)
}

/// Prepare AAPS-shaped docs in bodies that stay under `MAX_BODY_VALUES` (1 048 576 JSON values).
/// A single 5 000 × 48-point or 1 500 × 288-point body exceeds that cap.
fn prepare_aaps_docs(start: i64, n: usize, points: usize, chunk: usize) -> Vec<V1DevicestatusDoc> {
    let mut out = Vec::with_capacity(n);
    let mut done = 0usize;
    while done < n {
        let take = (n - done).min(chunk);
        let docs: Vec<String> = (0..take)
            .map(|i| aaps_doc(start + (done + i) as i64, points, None))
            .collect();
        let body = format!("[{}]", docs.join(","));
        out.extend(
            prepare_v1_devicestatus_post_sync(body.as_bytes(), now()).expect("prepare chunk"),
        );
        done += take;
    }
    out
}

fn aaps_body_bytes(n: usize, points: usize) -> usize {
    let docs: Vec<String> = (0..n)
        .map(|i| aaps_doc(T + i as i64, points, None))
        .collect();
    format!("[{}]", docs.join(",")).len()
}

#[tokio::test]
#[ignore = "benchmark; run with --release -- --ignored"]
async fn write_v1_benchmark_on_100k_rows() {
    let dir = tempfile::TempDir::new().expect("temp dir");
    let path = dir.path().join("bench.sqlite");
    let pool = db::sqlite_pool_options()
        .connect_with(db::sqlite_connect_options(&path))
        .await
        .expect("open");
    for path in migration_files() {
        apply_sql_file(&pool, &path).await;
    }
    let clock = Clock::fixed(EpochMillis::new(T + 1000));
    let store = DevicestatusStore::new(
        pool.clone(),
        clock.clone(),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );

    let seed_start = Instant::now();
    let mut seeded = 0usize;
    while seeded < 100_000 {
        let n = (100_000 - seeded).min(2_000);
        let docs: Vec<String> = (0..n)
            .map(|i| aaps_doc(T + (seeded + i) as i64, 48, None))
            .collect();
        let body = format!("[{}]", docs.join(","));
        let prepared = prepare_v1_devicestatus_post_sync(body.as_bytes(), now()).expect("seed");
        store
            .write_v1(t1scout_core::audit::test_audit_context(), prepared)
            .await
            .expect("seed write");
        seeded += n;
    }
    println!(
        "seed 100000 x 48-point: {} ms",
        seed_start.elapsed().as_millis()
    );

    let wal_before = wal_bytes(&path);
    let prepared = prepare_aaps_docs(T + 200_000, 5_000, 48, 2_000);
    println!(
        "5000 x 48-point body bytes (not parsed as one body; over MAX_BODY_VALUES): {}",
        aaps_body_bytes(5_000, 48)
    );
    let write_start = Instant::now();
    store
        .write_v1(t1scout_core::audit::test_audit_context(), prepared)
        .await
        .expect("write 5000");
    let wal_after = wal_bytes(&path);
    println!(
        "write_v1 5000 x 48-point: {} ms, WAL {} -> {} (delta {}), statements ≈ BEGIN + 0 lookup + 1 tick + core chunks + ns chunks + COMMIT",
        write_start.elapsed().as_millis(),
        wal_before,
        wal_after,
        wal_after.saturating_sub(wal_before)
    );

    let wal_before = wal_bytes(&path);
    let prepared = prepare_aaps_docs(T + 300_000, 1_500, 288, 400);
    println!(
        "1500 x 288-point body bytes (near the 16 MiB cap; not parsed as one body; over MAX_BODY_VALUES): {}",
        aaps_body_bytes(1_500, 288)
    );
    let write_start = Instant::now();
    store
        .write_v1(t1scout_core::audit::test_audit_context(), prepared)
        .await
        .expect("write 1500");
    let wal_after = wal_bytes(&path);
    println!(
        "write_v1 1500 x 288-point: {} ms, WAL {} -> {} (delta {})",
        write_start.elapsed().as_millis(),
        wal_before,
        wal_after,
        wal_after.saturating_sub(wal_before)
    );

    pool.close().await;
}

#[tokio::test]
async fn v1_devicestatus_post_emits_create() {
    let fx = fx().await;
    let mut rx = fx.feed.subscribe();
    let written = fx
        .post(&format!(r#"{{"_id":"{ID_A}","created_at":{T}}}"#))
        .await;
    let batch = rx.try_recv().expect("create batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("create");
    let row = written.first().expect("written");
    assert_eq!(event.collection, Collection::DeviceStatus);
    assert_eq!(event.op, Op::Create);
    assert_eq!(event.id, row.row);
    assert_eq!(event.srv_modified, row.modified_at);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_by_filter_emits_one_delete_event_per_row() {
    let fx = fx().await;
    let mut rx = fx.feed.subscribe();
    let written = fx
        .post(&format!(
            r#"[{{"_id":"{ID_A}","created_at":{T}}},{{"_id":"{ID_B}","created_at":{T}}}]"#
        ))
        .await;
    let _created = rx.try_recv().expect("create");
    let mut stored = Vec::new();
    for id in [ID_A, ID_B] {
        let row = fx.store.get_by_ns_id(id).await.expect("get").expect("row");
        stored.push((row.core.id, row.core.modified_at));
    }
    let filter = Filter::Cmp {
        col: Field::Core(DeviceStatusColumn::RecordedAt),
        op: CmpOp::Gte,
        value: QueryValue::Instant(EpochMillis::new(T)),
    };
    assert_eq!(
        fx.store
            .delete_by_filter(t1scout_core::audit::test_audit_context(), &filter)
            .await
            .expect("delete"),
        2
    );
    let batch = rx.try_recv().expect("delete batch");
    assert!(rx.try_recv().is_err(), "one chunk, one batch");
    let mut events: Vec<_> = batch
        .iter()
        .map(|event| {
            assert_eq!(event.collection, Collection::DeviceStatus);
            assert_eq!(event.op, Op::Delete);
            (event.id, event.srv_modified)
        })
        .collect();
    events.sort_by_key(|(id, _)| *id);
    stored.sort_by_key(|(id, _)| *id);
    assert_eq!(events, stored);
    assert!(
        written
            .iter()
            .all(|w| stored.iter().any(|(id, _)| *id == w.row))
    );
    fx.db.close().await;
}

#[tokio::test]
async fn v1_devicestatus_resent_id_emits_no_create() {
    let fx = fx().await;
    let mut rx = fx.feed.subscribe();
    fx.post(&format!(r#"[{{"_id":"{ID_A}","created_at":{T}}}]"#))
        .await;
    let _created = rx.try_recv().expect("create");
    let written = fx
        .post(&format!(
            r#"[{{"_id":"{ID_A}","created_at":{T}}},{{"_id":"{ID_B}","created_at":{T}}}]"#
        ))
        .await;
    let batch = rx.try_recv().expect("create batch");
    assert!(rx.try_recv().is_err());
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("create");
    let row_b = written.get(1).expect("written b");
    assert_eq!(event.collection, Collection::DeviceStatus);
    assert_eq!(event.op, Op::Create);
    assert_eq!(event.id, row_b.row);
    assert_eq!(event.srv_modified, row_b.modified_at);
    fx.post(&format!(r#"[{{"_id":"{ID_A}","created_at":{T}}}]"#))
        .await;
    assert!(rx.try_recv().is_err());
    fx.db.close().await;
}

// ---- query surface, sanitising, utcOffset, isValid and server stamps (#145) ----

fn id_filter(id: &str) -> Filter<DevicestatusField> {
    Filter::Cmp {
        col: Field::Ext(NsDevicestatusColumn::NsIdMatch),
        op: CmpOp::Eq,
        value: QueryValue::Text(id.to_owned()),
    }
}

fn since_t() -> Filter<DevicestatusField> {
    Filter::Cmp {
        col: Field::Core(DeviceStatusColumn::RecordedAt),
        op: CmpOp::Gte,
        value: QueryValue::Instant(EpochMillis::new(T)),
    }
}

fn page_query(visibility: Visibility, limit: u32) -> PageQuery<DevicestatusField> {
    PageQuery {
        filter: since_t(),
        visibility,
        sort: vec![V1_DEFAULT_SORT],
        limit,
        residual_leading_sort: false,
    }
}

fn offset(doc: &V1DevicestatusDoc) -> Option<i16> {
    doc.utc_offset.map(UtcOffsetMinutes::get)
}

async fn audit_delete_rows(fx: &Fx) -> i64 {
    fx.scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'delete_by_filter' AND subject = 'devicestatus'",
    )
    .await
}

#[test]
fn post_sanitises_markup_in_original() {
    let docs = prepare(&format!(
        r#"{{"created_at":{T},"loop":{{"failureReason":"<script>x</script>ok"}},"reason":"temp 0.8 < 1.2U/hr"}}"#
    ));
    let original = original_json(&docs[0]);
    assert_eq!(original["loop"]["failureReason"], json!("ok"));
    assert_eq!(original["reason"], json!("temp 0.8 < 1.2U/hr"));
    let typed = docs[0]
        .values
        .loop_status
        .as_ref()
        .and_then(|l| l.failure_reason.as_ref())
        .map(|t| t.as_str().to_owned());
    assert_eq!(typed.as_deref(), Some("ok"));
}

#[test]
fn post_markup_budget_is_per_request() {
    let markup = format!("<b>{}</b>", "x".repeat(40 * 1024));
    let one = format!(r#"{{"created_at":{T},"note":"{markup}"}}"#);
    assert_eq!(prepare(&one).len(), 1);
    let err = prepare_err(&format!("[{one},{one}]"));
    assert!(
        matches!(
            err,
            PrepareV1DevicestatusError::Pipeline(PipelineError::Cap {
                doc: Some(1),
                cap: CapError::MarkupTooLong
            })
        ),
        "{err:?}"
    );
}

#[test]
fn post_non_hex_id_is_invalid_id() {
    for id in [r#""abc""#, "5", r#""zzzzzzzzzzzzzzzzzzzzzzzz""#] {
        let err = prepare_err(&format!(r#"{{"_id":{id},"created_at":{T}}}"#));
        assert!(
            matches!(err, PrepareV1DevicestatusError::InvalidId { doc: None }),
            "{id}: {err:?}"
        );
        assert_eq!(err.to_string(), "Invalid _id format");
    }
}

#[test]
fn created_at_missing_has_utc_offset_0() {
    let docs = prepare(r#"{"device":"synthetic-uploader"}"#);
    assert_eq!(offset(&docs[0]), Some(0));
    assert_eq!(docs[0].values.utc_offset, docs[0].utc_offset);
}

#[test]
fn created_at_with_plus_02_has_utc_offset_120() {
    let docs = prepare(r#"{"created_at":"2026-01-15T10:00:00+02:00"}"#);
    assert_eq!(offset(&docs[0]), Some(120));
    assert_eq!(docs[0].created_at.get().get(), 1_768_464_000_000);
}

#[test]
fn created_at_without_zone_has_utc_offset_0() {
    for created_at in [r#""2026-01-15T08:00:00""#, &T.to_string()] {
        let docs = prepare(&format!(r#"{{"created_at":{created_at}}}"#));
        assert_eq!(offset(&docs[0]), Some(0), "{created_at}");
    }
}

#[test]
fn sent_utc_offset_is_ignored_for_created_at_zone() {
    let docs = prepare(r#"{"created_at":"2026-01-15T08:00:00Z","utcOffset":120}"#);
    assert_eq!(offset(&docs[0]), Some(0));
    assert!(original_json(&docs[0]).get("utcOffset").is_none());
    let docs = prepare(r#"{"created_at":"2026-01-15T10:00:00+02:00","utcOffset":-300}"#);
    assert_eq!(offset(&docs[0]), Some(120));
}

#[test]
fn bad_sent_utc_offset_is_not_a_400() {
    for sent in [r#""x""#, "99999"] {
        let docs = prepare(&format!(
            r#"{{"created_at":"2026-01-15T10:00:00+02:00","utcOffset":{sent}}}"#
        ));
        assert_eq!(offset(&docs[0]), Some(120), "{sent}");
        assert!(original_json(&docs[0]).get("utcOffset").is_none(), "{sent}");
    }
}

#[tokio::test]
async fn post_is_valid_false_is_stored_soft_deleted() {
    let docs = prepare(&format!(
        r#"{{"_id":"{ID_A}","created_at":{T},"isValid":false}}"#
    ));
    assert_eq!(docs[0].validity, core::Validity::Deleted);
    assert_eq!(original_json(&docs[0])["isValid"], json!(false));
    assert_eq!(
        prepare(&format!(r#"{{"created_at":{T},"isValid":true}}"#))[0].validity,
        core::Validity::Valid
    );
    assert!(matches!(
        prepare_err(&format!(r#"{{"created_at":{T},"isValid":"no"}}"#)),
        PrepareV1DevicestatusError::Pipeline(_)
    ));
    let fx = fx().await;
    fx.ok(docs).await;
    let stored = fx
        .store
        .get_by_ns_id(ID_A)
        .await
        .expect("get")
        .expect("row");
    assert!(stored.core.deleted_at.is_some());
    fx.db.close().await;
}

#[test]
fn post_sent_srv_stamps_are_dropped() {
    let docs = prepare(&format!(
        r#"{{"created_at":{T},"srvModified":1,"srvCreated":2,"device":"synthetic-uploader"}}"#
    ));
    let original = original_json(&docs[0]);
    assert!(original.get("srvModified").is_none());
    assert!(original.get("srvCreated").is_none());
    assert_eq!(original["device"], json!("synthetic-uploader"));
}

#[tokio::test]
async fn search_page_returns_core_head_and_ns_row() {
    let fx = fx().await;
    let written = fx
        .post(&format!(
            r#"{{"_id":"{ID_A}","created_at":"2026-01-15T10:00:00+02:00","device":"synthetic-uploader"}}"#
        ))
        .await;
    let page = fx
        .store
        .search_page(
            &page_query(Visibility::Live, 10),
            None,
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("page");
    assert!(page.next.is_none());
    let [hit] = page.rows.as_slice() else {
        panic!("one hit: {:?}", page.rows);
    };
    let row = written.first().expect("written");
    assert_eq!(hit.core.id, row.row);
    assert_eq!(hit.core.recorded_at.get().get(), T);
    assert_eq!(hit.core.utc_offset.map(UtcOffsetMinutes::get), Some(120));
    assert_eq!(hit.core.modified_at, row.modified_at);
    assert_eq!(hit.core.server_created_at, row.server_created_at);
    assert_eq!(hit.core.deleted_at, None);
    let ns = hit.ns.as_ref().expect("ns row");
    assert_eq!(ns.ns_id, ID_A);
    assert_eq!(original_json_value(&ns.original), original_json(&row.doc));
    fx.db.close().await;
}

#[tokio::test]
async fn search_page_keyset_ties_on_recorded_at_no_drop_or_repeat() {
    let fx = fx().await;
    let body: Vec<String> = (0..5).map(|_| format!(r#"{{"created_at":{T}}}"#)).collect();
    let written = fx.post(&format!("[{}]", body.join(","))).await;
    let q = page_query(Visibility::Live, 2);
    let mut seen = Vec::new();
    let mut after = None;
    let mut pages = 0;
    loop {
        let page = fx
            .store
            .search_page(&q, after.as_ref(), DEFAULT_STATEMENT_BUDGET)
            .await
            .expect("page");
        pages += 1;
        seen.extend(page.rows.iter().map(|hit| hit.core.id));
        match page.next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    assert_eq!(pages, 3);
    let mut expected: Vec<_> = written.iter().map(|w| w.row).collect();
    expected.sort_unstable();
    expected.reverse();
    assert_eq!(seen, expected, "newest id first, each row once");
    fx.db.close().await;
}

#[tokio::test]
async fn search_page_hides_soft_deleted_by_default() {
    let fx = fx().await;
    fx.post(&format!(
        r#"[{{"_id":"{ID_A}","created_at":{T}}},{{"_id":"{ID_B}","created_at":{T},"isValid":false}}]"#
    ))
    .await;
    let live = fx
        .store
        .search_page(
            &page_query(Visibility::Live, 10),
            None,
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("live");
    let ids: Vec<_> = live
        .rows
        .iter()
        .filter_map(|hit| hit.ns.as_ref().map(|ns| ns.ns_id.clone()))
        .collect();
    assert_eq!(ids, vec![ID_A.to_owned()]);
    let all = fx
        .store
        .search_page(
            &page_query(Visibility::All, 10),
            None,
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("all");
    assert_eq!(all.rows.len(), 2);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_by_filter_one_audit_row_per_chunk() {
    let mut fx = fx().await;
    fx.store.delete_chunk_rows = 2;
    let body: Vec<String> = (0..5).map(|_| format!(r#"{{"created_at":{T}}}"#)).collect();
    fx.post(&format!("[{}]", body.join(","))).await;
    let n = fx
        .store
        .delete_by_filter(t1scout_core::audit::test_audit_context(), &since_t())
        .await
        .expect("delete");
    assert_eq!(n, 5);
    assert_eq!(fx.rows().await, 0);
    assert_eq!(audit_delete_rows(&fx).await, 3);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_by_filter_includes_soft_deleted() {
    let fx = fx().await;
    fx.post(&format!(
        r#"[{{"_id":"{ID_A}","created_at":{T}}},{{"_id":"{ID_B}","created_at":{T},"isValid":false}}]"#
    ))
    .await;
    let n = fx
        .store
        .delete_by_filter(t1scout_core::audit::test_audit_context(), &since_t())
        .await
        .expect("delete");
    assert_eq!(n, 2);
    assert_eq!(fx.rows().await, 0);
    assert_eq!(audit_delete_rows(&fx).await, 1);
    fx.db.close().await;
}
