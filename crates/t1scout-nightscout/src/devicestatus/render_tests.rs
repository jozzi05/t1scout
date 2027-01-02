//! The v1 device-status renderer: the stored document of the reads. Generated values only.

use serde_json::{Value, json};
use t1scout_core::devicestatus::DeviceStatusHead;
use t1scout_core::id::IdSource;
use t1scout_core::test_db::capture_logs;
use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

use super::from_stored;
use crate::devicestatus::query::NsDevicestatusJoinRow;

/// 2026-01-15T08:00:00.000Z.
const T: i64 = 1_768_464_000_000;
const NS_ID: &str = "69689e800000000000000a01";

fn head() -> DeviceStatusHead {
    DeviceStatusHead {
        id: IdSource::sequence(T as u64, 1).next_id(),
        modified_at: Some(EpochMillis::new(T + 2_000)),
        server_created_at: Some(EpochMillis::new(T + 1_000)),
        deleted_at: None,
        recorded_at: DocInstant::new(T + 123).expect("instant"),
        utc_offset: Some(UtcOffsetMinutes::new(120).expect("offset")),
    }
}

fn ns(original: &str) -> NsDevicestatusJoinRow {
    NsDevicestatusJoinRow {
        ns_id: NS_ID.to_owned(),
        original: original.to_owned(),
    }
}

fn keys(doc: &Value) -> Vec<&str> {
    doc.as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect()
}

#[test]
fn stored_overlays_id_created_at_offset_and_stamps() {
    let original = ns(
        r#"{"device":"synthetic-uploader","created_at":"2026-01-15T10:00:00.123+02:00","uploader":{"battery":87}}"#,
    );
    assert_eq!(
        from_stored(&head(), Some(&original)),
        json!({
            "device": "synthetic-uploader",
            "created_at": "2026-01-15T08:00:00.123Z",
            "uploader": {"battery": 87},
            "_id": NS_ID,
            "utcOffset": 120,
            "srvModified": T + 2_000,
            "srvCreated": T + 1_000,
        })
    );
}

#[test]
fn stored_created_at_is_normalised_iso() {
    let mut core = head();
    core.recorded_at = DocInstant::new(T).expect("instant");
    let doc = from_stored(&core, Some(&ns(r#"{"created_at":"2026-01-15T08:00:00Z"}"#)));
    assert_eq!(doc["created_at"], "2026-01-15T08:00:00.000Z");
}

/// A future import may store no offset; every v1 write sets one.
#[test]
fn stored_omits_utc_offset_when_null() {
    let mut core = head();
    core.utc_offset = None;
    core.modified_at = None;
    core.server_created_at = None;
    let doc = from_stored(&core, Some(&ns("{}")));
    assert_eq!(
        doc,
        json!({"_id": NS_ID, "created_at": "2026-01-15T08:00:00.123Z"})
    );
}

#[test]
fn stored_soft_deleted_has_is_valid_false() {
    let mut core = head();
    core.deleted_at = Some(EpochMillis::new(T + 3_000));
    // The sent `isValid` stays in `original`; a soft-deleted row always answers `false`.
    let doc = from_stored(&core, Some(&ns(r#"{"isValid":true}"#)));
    assert_eq!(doc["isValid"], false);
    let live = from_stored(&head(), Some(&ns("{}")));
    assert!(live.get("isValid").is_none(), "{live}");
}

/// Nightguard N13 reads `pump.extended`; Loop and Trio clients read the prediction arrays. Both come from `original`.
#[test]
fn stored_keeps_predbgs_and_extended() {
    let original = json!({
        "pump": {"reservoir": 112.5, "extended": {"Version": "3.2", "ActiveProfile": "synthetic", "TempBasalRemaining": 10}},
        "openaps": {"suggested": {"predBGs": {"IOB": [120, 118, 116], "ZT": [120, 110]}}},
    });
    let doc = from_stored(&head(), Some(&ns(&original.to_string())));
    assert_eq!(doc["pump"], original["pump"]);
    assert_eq!(doc["openaps"], original["openaps"]);
}

#[test]
fn stored_keeps_key_order() {
    let original =
        ns(r#"{"uploader":{"battery":50},"created_at":"x","device":"synthetic","utcOffset":0}"#);
    let doc = from_stored(&head(), Some(&original));
    assert_eq!(
        keys(&doc),
        [
            "uploader",
            "created_at",
            "device",
            "utcOffset",
            "_id",
            "srvModified",
            "srvCreated"
        ]
    );
}

#[test]
fn stored_without_ns_row_has_no_id() {
    let doc = from_stored(&head(), None);
    assert_eq!(
        doc,
        json!({
            "created_at": "2026-01-15T08:00:00.123Z",
            "utcOffset": 120,
            "srvModified": T + 2_000,
            "srvCreated": T + 1_000,
        })
    );
}

#[test]
fn stored_unparsable_original_logs_and_renders_parent() {
    let (logs, guard) = capture_logs();
    let doc = from_stored(&head(), Some(&ns(r#"["synthetic-secret"]"#)));
    drop(guard);
    assert_eq!(
        doc,
        json!({
            "_id": NS_ID,
            "created_at": "2026-01-15T08:00:00.123Z",
            "utcOffset": 120,
            "srvModified": T + 2_000,
            "srvCreated": T + 1_000,
        })
    );
    let text = logs.text();
    assert_eq!(text.matches("ERROR").count(), 1, "{text}");
    assert!(text.contains("variant=\"Original\""), "{text}");
    assert!(!text.contains("synthetic-secret"), "{text}");
}

#[test]
fn stored_credentials_are_not_rendered_nested_ones_are() {
    // A row stored before KD-97 may hold top-level `token` / `secret`.
    let original = ns(
        r#"{"token":"tok-canary-537","device":"synthetic-uploader","secret":"sec-canary-537","pump":{"token":"p"}}"#,
    );
    let doc = from_stored(&head(), Some(&original));
    assert_eq!(
        keys(&doc),
        [
            "device",
            "pump",
            "_id",
            "created_at",
            "utcOffset",
            "srvModified",
            "srvCreated"
        ]
    );
    assert_eq!(doc["pump"], json!({"token": "p"}));
}
