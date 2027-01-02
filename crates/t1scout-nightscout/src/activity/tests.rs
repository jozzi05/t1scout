//! Activity store tests. Store tests run on the shared migrated test database; planner tests call `plan_v1`
//! with no I/O. Read-back uses the test helper `get_by_ns_id`.

use std::sync::Arc;
use std::time::Instant;

use bson::oid::ObjectId;
use serde_json::json;
use sqlx::{Row, SqlitePool};
use t1scout_core::activity::{self as core, ActivityError, MAX_WRITE_ACTIVITY};
use t1scout_core::audit::test_audit_context;
use t1scout_core::change_feed::{ChangeFeed, Collection, Op};
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::number::FiniteF64;
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis};
use tokio::sync::broadcast::error::TryRecvError;

use super::doc::{NsActivity, V1ActivityDoc, WrittenActivity};
use super::plan::{IdHit, plan_v1};
use super::sql::{
    LOOKUP_ACTIVITY_ID_SQL, NS_ROWS_PER_CHUNK, build_lookup_ids_query, build_replace_query,
    replace_rows,
};
use super::*;
use crate::doc::NsId;
use crate::ids::{NsIdSource, ns_id_lookup_key};
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};

const T: i64 = 1_768_464_000_000;
const UUID: &str = "00000000-0000-4000-8000-00000000a001";

fn at(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant in range")
}

fn txt<const MAX: usize>(s: &str) -> BoundedText<MAX> {
    BoundedText::new(s.to_owned()).expect("short text")
}

fn num(x: f64) -> FiniteF64 {
    FiniteF64::try_from(x).expect("finite")
}

fn oid(hex: &str) -> ObjectId {
    ObjectId::parse_str(hex).expect("24 hex")
}

fn extra(value: serde_json::Value) -> Extra {
    let serde_json::Value::Object(map) = value else {
        panic!("not an object")
    };
    Extra::check(map, "", &mut ExtraBudget::new(&EXTRA_LIMITS)).expect("within caps")
}

fn extra_json(text: &Option<String>) -> serde_json::Value {
    serde_json::from_str(text.as_deref().expect("extra")).expect("json")
}

fn doc(created: i64) -> V1ActivityDoc {
    V1ActivityDoc {
        id: None,
        created_at: at(created),
        kind: None,
        bpm: None,
        steps: None,
        accuracy: None,
        heartrate: None,
        author: None,
        is_valid: None,
        extra: extra(json!({})),
    }
}

fn hr_doc(created: i64) -> V1ActivityDoc {
    V1ActivityDoc {
        kind: Some(txt("hr-bpm")),
        bpm: Some(num(70.0)),
        accuracy: Some(num(1.0)),
        extra: extra(json!({"timeStamp": created})),
        ..doc(created)
    }
}

struct Fx {
    db: TestDb,
    store: ActivityStore,
    clock: Clock,
    feed: ChangeFeed,
}

async fn fx() -> Fx {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T + 1000));
    let feed = ChangeFeed::new();
    let store = ActivityStore::new(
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
        now: i64,
        docs: Vec<V1ActivityDoc>,
    ) -> Result<Vec<WrittenActivity>, NsActivityError> {
        self.clock.set(EpochMillis::new(now));
        self.store.write_v1(test_audit_context(), docs).await
    }

    async fn ok(&self, now: i64, docs: Vec<V1ActivityDoc>) -> Vec<WrittenActivity> {
        self.write(now, docs).await.expect("write")
    }

    async fn scalar(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(self.pool())
            .await
            .expect("scalar")
    }

    async fn rows(&self) -> i64 {
        let core = self.scalar("SELECT count(*) FROM activity").await;
        assert_eq!(core, self.scalar("SELECT count(*) FROM ns_activity").await);
        core
    }

    async fn last(&self) -> i64 {
        self.scalar("SELECT last FROM change_clock").await
    }

    async fn raw(&self, id: [u8; 16], ns_id: &str, kind: i64) {
        sqlx::query("INSERT INTO activity (id, occurred_at) VALUES (?1, ?2)")
            .bind(id.to_vec())
            .bind(T)
            .execute(self.pool())
            .await
            .expect("core row");
        sqlx::query("INSERT INTO ns_activity (activity_id, ns_id, id_kind) VALUES (?1, ?2, ?3)")
            .bind(id.to_vec())
            .bind(ns_id)
            .bind(kind)
            .execute(self.pool())
            .await
            .expect("ns row");
    }
}

/// Test helper: `lookup_match` then `activity::get_many` in one read snapshot. Soft-deleted rows included.
async fn get_by_ns_id(store: &ActivityStore, id: &str) -> Option<NsActivity> {
    if id.is_empty() {
        return None;
    }
    let mut tx = store.pool.begin().await.expect("begin");
    let found = sql::lookup_match(&mut tx, &ns_id_lookup_key(id))
        .await
        .expect("lookup");
    let Some(found) = found else {
        tx.commit().await.expect("commit");
        return None;
    };
    let cores = core::get_many(&mut tx, &[found.activity_id])
        .await
        .expect("get_many");
    tx.commit().await.expect("commit");
    let core = cores
        .into_iter()
        .find(|row| row.id == found.activity_id)
        .expect("core row for ns_activity");
    Some(NsActivity { core, ns: found.ns })
}

fn plan(docs: &[V1ActivityDoc], hits: Vec<IdHit>) -> super::plan::WritePlan {
    plan_v1(
        docs,
        hits,
        &IdSource::sequence(T as u64, 1),
        &NsIdSource::sequence(1_768_464_000, 1),
    )
}

// ---- store write / delete ----

/// Spec stored-document row; v1-activity-020 and 041 (assign).
#[tokio::test]
async fn v1_activity_020_insert_assigns_ns_row() {
    let fx = fx().await;
    let written = fx.ok(T + 1000, vec![hr_doc(T)]).await;
    assert_eq!(written.len(), 1);
    let ns_id = &written[0].ns_id;
    assert_eq!(ns_id.len(), 24);
    assert!(
        ns_id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    let row = get_by_ns_id(&fx.store, ns_id).await.expect("stored");
    assert_eq!(row.ns.ns_id, *ns_id);
    assert_eq!(row.ns.id_kind, 0);
    assert_eq!(
        row.core.values.kind.as_ref().map(BoundedText::as_str),
        Some("hr-bpm")
    );
    assert_eq!(row.core.values.bpm, Some(num(70.0)));
    assert_eq!(row.core.values.accuracy, Some(num(1.0)));
    assert_eq!(row.core.values.occurred_at, at(T));
    assert_eq!(extra_json(&row.ns.extra)["timeStamp"], json!(T));
    fx.db.close().await;
}

/// v1-activity-021. Two docs with no `_id` get distinct assigned ids.
#[tokio::test]
async fn v1_activity_021_steps_and_class_in_extra() {
    let fx = fx().await;
    let written = fx
        .ok(
            T + 1000,
            vec![
                V1ActivityDoc {
                    kind: Some(txt("steps-total")),
                    steps: Some(num(1234.0)),
                    ..doc(T)
                },
                V1ActivityDoc {
                    kind: Some(txt("motion-class")),
                    extra: extra(json!({"class": "walking"})),
                    ..doc(T + 1)
                },
            ],
        )
        .await;
    let steps = get_by_ns_id(&fx.store, &written[0].ns_id)
        .await
        .expect("steps");
    assert_eq!(steps.core.values.steps, Some(num(1234.0)));
    let motion = get_by_ns_id(&fx.store, &written[1].ns_id)
        .await
        .expect("motion");
    assert_eq!(extra_json(&motion.ns.extra)["class"], json!("walking"));
    assert_ne!(written[0].ns_id, written[1].ns_id);
    assert_eq!(fx.rows().await, 2);
    fx.db.close().await;
}

/// v1-activity-022. Unknown keys round-trip in `extra` (v1-activity-029).
#[tokio::test]
async fn v1_activity_022_dataset_identifier_and_heartrate() {
    let fx = fx().await;
    let written = fx
        .ok(
            T + 1000,
            vec![V1ActivityDoc {
                kind: Some(txt("heartrate")),
                heartrate: Some(num(72.0)),
                author: Some(txt("synthetic-tester")),
                extra: extra(json!({"identifier": "dataset-hr", "unknownField": "kept"})),
                ..doc(T)
            }],
        )
        .await;
    let row = get_by_ns_id(&fx.store, &written[0].ns_id)
        .await
        .expect("stored");
    assert_eq!(row.core.values.heartrate, Some(num(72.0)));
    assert_eq!(
        row.core.values.author.as_ref().map(BoundedText::as_str),
        Some("synthetic-tester")
    );
    assert_eq!(extra_json(&row.ns.extra)["identifier"], json!("dataset-hr"));
    assert_eq!(extra_json(&row.ns.extra)["unknownField"], json!("kept"));
    fx.db.close().await;
}

/// v1-activity-025. PUT is `write_v1` with one doc, so this also covers the v1-activity-040 replace effect.
#[tokio::test]
async fn v1_activity_025_replace_by_id_drops_unsent() {
    let fx = fx().await;
    let id = oid("65a4f00000000000000000a1");
    fx.ok(
        T + 1000,
        vec![V1ActivityDoc {
            id: Some(id),
            bpm: Some(num(70.0)),
            author: Some(txt("synthetic-tester")),
            is_valid: Some(false),
            extra: extra(json!({"extraKey": "keep-me"})),
            ..doc(T)
        }],
    )
    .await;
    let first = get_by_ns_id(&fx.store, &id.to_hex())
        .await
        .expect("inserted");
    fx.ok(
        T + 2000,
        vec![V1ActivityDoc {
            id: Some(id),
            bpm: Some(num(71.0)),
            ..doc(T)
        }],
    )
    .await;
    let row = get_by_ns_id(&fx.store, &id.to_hex())
        .await
        .expect("replaced");
    assert_eq!(row.core.id, first.core.id);
    assert_eq!(row.core.server_created_at, first.core.server_created_at);
    assert_eq!(row.core.modified_at, Some(EpochMillis::new(T + 2000)));
    assert_eq!(row.core.values.bpm, Some(num(71.0)));
    assert_eq!(row.ns.extra, None);
    assert_eq!(row.core.values.author, None);
    assert_eq!(row.core.deleted_at, None);
    fx.db.close().await;
}

/// v1-activity-025 storage and v1-activity-026 slots.
#[tokio::test]
async fn v1_activity_026_in_batch_duplicate_last_wins() {
    let fx = fx().await;
    let id = oid("65a4f00000000000000000a2");
    let written = fx
        .ok(
            T + 1000,
            vec![
                V1ActivityDoc {
                    id: Some(id),
                    bpm: Some(num(70.0)),
                    extra: extra(json!({"extraKey": "first"})),
                    ..doc(T)
                },
                V1ActivityDoc {
                    id: Some(id),
                    bpm: Some(num(71.0)),
                    ..doc(T)
                },
            ],
        )
        .await;
    assert_eq!(written.len(), 2);
    assert_eq!(written[0].ns_id, written[1].ns_id);
    assert_eq!(fx.rows().await, 1);
    let row = get_by_ns_id(&fx.store, &id.to_hex()).await.expect("stored");
    assert_eq!(row.core.values.bpm, Some(num(71.0)));
    assert_eq!(row.ns.extra, None);
    fx.db.close().await;
}

/// v1-activity-050. The third write is `isValid: false` (v1-activity-005): `deleted_at` is set and delete still removes the row.
#[tokio::test]
async fn v1_activity_050_delete_known_id() {
    let fx = fx().await;
    let first = fx.ok(T + 1000, vec![hr_doc(T)]).await;
    let n = fx
        .store
        .delete_v1_by_id(test_audit_context(), &first[0].ns_id)
        .await
        .expect("delete");
    assert_eq!(n, 1);
    assert!(get_by_ns_id(&fx.store, &first[0].ns_id).await.is_none());
    assert_eq!(fx.scalar("SELECT count(*) FROM ns_activity").await, 0);

    let second = fx.ok(T + 2000, vec![hr_doc(T)]).await;
    let upper = second[0].ns_id.to_ascii_uppercase();
    let n = fx
        .store
        .delete_v1_by_id(test_audit_context(), &upper)
        .await
        .expect("upper");
    assert_eq!(n, 1);

    let third = fx
        .ok(
            T + 3000,
            vec![V1ActivityDoc {
                is_valid: Some(false),
                ..hr_doc(T)
            }],
        )
        .await;
    let row = get_by_ns_id(&fx.store, &third[0].ns_id)
        .await
        .expect("stored");
    assert!(row.core.deleted_at.is_some());
    let n = fx
        .store
        .delete_v1_by_id(test_audit_context(), &third[0].ns_id)
        .await
        .expect("deleted flag");
    assert_eq!(n, 1);
    fx.db.close().await;
}

/// v1-activity-051. A UUID `_id` is not a stored match (v1-activity-009-uuid / 052).
#[tokio::test]
async fn v1_activity_051_delete_unknown_id_returns_zero() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![hr_doc(T)]).await;
    let before = fx.last().await;
    assert_eq!(
        fx.store
            .delete_v1_by_id(test_audit_context(), "65a4f00000000000000000ff")
            .await
            .expect("unknown"),
        0
    );
    assert_eq!(
        fx.store
            .delete_v1_by_id(test_audit_context(), "")
            .await
            .expect("empty"),
        0
    );
    assert_eq!(
        fx.store
            .delete_v1_by_id(test_audit_context(), UUID)
            .await
            .expect("uuid"),
        0
    );
    assert_eq!(fx.rows().await, 1);
    assert_eq!(fx.last().await, before);
    fx.db.close().await;
}

/// v1-activity-028.
#[tokio::test]
async fn v1_activity_028_empty_write() {
    let fx = fx().await;
    let written = fx.write(T + 1000, vec![]).await.expect("empty");
    assert!(written.is_empty());
    assert_eq!(fx.rows().await, 0);
    assert_eq!(fx.last().await, 0);
    fx.db.close().await;
}

/// Spec / v1-query-101 cap; HTTP body is 132c.4 / #155.
#[tokio::test]
async fn write_v1_over_cap() {
    let fx = fx().await;
    let docs: Vec<_> = (0..=MAX_WRITE_ACTIVITY)
        .map(|i| hr_doc(T + i as i64))
        .collect();
    let err = fx.write(T + 1000, docs).await.expect_err("cap");
    assert!(matches!(err, NsActivityError::Core(ActivityError::TooMany)));
    assert_eq!(fx.rows().await, 0);
    assert_eq!(fx.last().await, 0);
    fx.db.close().await;
}

/// ADR 0006 §2 ids; v1-activity-009-upper; Nightscout `toStoredId`.
#[tokio::test]
async fn replace_rewrites_legacy_hex_id() {
    let fx = fx().await;
    fx.raw([1; 16], "65A4F00000000000000000B1", 1).await;
    fx.ok(
        T + 2000,
        vec![V1ActivityDoc {
            id: Some(oid("65A4F00000000000000000B1")),
            bpm: Some(num(71.0)),
            ..hr_doc(T)
        }],
    )
    .await;
    assert_eq!(fx.rows().await, 1);
    let row = get_by_ns_id(&fx.store, "65a4f00000000000000000b1")
        .await
        .expect("replaced");
    assert_eq!(row.core.id, CoreId::from_bytes([1; 16]));
    assert_eq!(row.ns.ns_id, "65a4f00000000000000000b1");
    assert_eq!(row.ns.id_kind, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn ns_insert_failure_rolls_back_core_rows_and_tick() {
    let fx = fx().await;
    let planted = NsIdSource::sequence(1_768_464_000, 1);
    let _first = planted.next_object_id();
    let second = planted.next_object_id();
    fx.raw([9; 16], &second.to_hex(), 0).await;
    let err = fx
        .write(T + 1000, vec![hr_doc(T), hr_doc(T + 1)])
        .await
        .expect_err("collision");
    assert!(matches!(err, NsActivityError::Db(_)), "{err:?}");
    assert_eq!(fx.rows().await, 1);
    assert_eq!(fx.last().await, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn v1_activity_create_publishes_one_create_event() {
    let fx = fx().await;
    let mut rx = fx.feed.subscribe();
    let written = fx.ok(T + 1000, vec![hr_doc(T)]).await;
    let stored = get_by_ns_id(&fx.store, &written[0].ns_id)
        .await
        .expect("stored");
    let batch = rx.try_recv().expect("create batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("create");
    assert_eq!(event.collection, Collection::Activity);
    assert_eq!(event.op, Op::Create);
    assert_eq!(event.id, stored.core.id);
    assert_eq!(event.srv_modified, stored.core.modified_at);
    fx.db.close().await;
}

#[tokio::test]
async fn v1_activity_replace_publishes_one_update_event() {
    let fx = fx().await;
    let id = oid("65a4f00000000000000000a1");
    let written = fx
        .ok(
            T + 1000,
            vec![V1ActivityDoc {
                id: Some(id),
                ..hr_doc(T)
            }],
        )
        .await;
    let created = get_by_ns_id(&fx.store, &written[0].ns_id)
        .await
        .expect("stored");
    let mut rx = fx.feed.subscribe();
    let replaced = fx
        .ok(
            T + 2000,
            vec![V1ActivityDoc {
                id: Some(id),
                bpm: Some(num(71.0)),
                ..hr_doc(T)
            }],
        )
        .await;
    let stored = get_by_ns_id(&fx.store, &replaced[0].ns_id)
        .await
        .expect("replaced");
    assert_eq!(stored.core.values.bpm, Some(num(71.0)));
    assert_eq!(fx.rows().await, 1);
    assert_eq!(written[0].ns_id, replaced[0].ns_id);
    let batch = rx.try_recv().expect("update batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("update");
    assert_eq!(event.collection, Collection::Activity);
    assert_eq!(event.op, Op::Update);
    assert_eq!(event.id, created.core.id);
    assert_eq!(event.srv_modified, stored.core.modified_at);
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    fx.db.close().await;
}

#[tokio::test]
async fn v1_activity_delete_publishes_one_delete_event() {
    let fx = fx().await;
    let written = fx.ok(T + 1000, vec![hr_doc(T)]).await;
    let stored = get_by_ns_id(&fx.store, &written[0].ns_id)
        .await
        .expect("stored");
    let mut rx = fx.feed.subscribe();
    assert_eq!(
        fx.store
            .delete_v1_by_id(test_audit_context(), &written[0].ns_id)
            .await
            .expect("delete"),
        1
    );
    let batch = rx.try_recv().expect("delete batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("delete");
    assert_eq!(event.collection, Collection::Activity);
    assert_eq!(event.op, Op::Delete);
    assert_eq!(event.id, stored.core.id);
    assert_eq!(event.srv_modified, stored.core.modified_at);
    fx.db.close().await;
}

#[tokio::test]
async fn rolled_back_activity_write_publishes_nothing() {
    let fx = fx().await;
    let planted = NsIdSource::sequence(1_768_464_000, 1);
    let _first = planted.next_object_id();
    let second = planted.next_object_id();
    fx.raw([9; 16], &second.to_hex(), 0).await;
    let mut rx = fx.feed.subscribe();
    let err = fx
        .write(T + 1000, vec![hr_doc(T), hr_doc(T + 1)])
        .await
        .expect_err("collision");
    assert!(matches!(err, NsActivityError::Db(_)), "{err:?}");
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    assert_eq!(fx.rows().await, 1);
    assert_eq!(fx.last().await, 0);
    fx.db.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_writes_of_one_id_make_one_row() {
    let fx = fx().await;
    let id = oid("65a4f00000000000000000c1");
    let a = fx.store.clone();
    let b = fx.store.clone();
    let (ra, rb) = tokio::join!(
        a.write_v1(
            test_audit_context(),
            vec![V1ActivityDoc {
                id: Some(id),
                bpm: Some(num(70.0)),
                ..hr_doc(T)
            }]
        ),
        b.write_v1(
            test_audit_context(),
            vec![V1ActivityDoc {
                id: Some(id),
                bpm: Some(num(71.0)),
                ..hr_doc(T)
            }]
        ),
    );
    ra.expect("a");
    rb.expect("b");
    assert_eq!(fx.rows().await, 1);
    let row = get_by_ns_id(&fx.store, &id.to_hex()).await.expect("stored");
    let bpm = row.core.values.bpm.expect("bpm").get();
    assert!(bpm == 70.0 || bpm == 71.0);
    assert_eq!(
        row.core.modified_at,
        Some(EpochMillis::new(fx.last().await))
    );
    assert!(
        row.core.server_created_at.expect("server_created_at")
            < row.core.modified_at.expect("modified_at")
    );
    fx.db.close().await;
}

#[tokio::test]
async fn write_v1_crosses_every_chunk_boundary() {
    let fx = fx().await;
    let ids: Vec<ObjectId> = (0..2_100)
        .map(|i| oid(&format!("65a4f1{i:018x}")))
        .collect();
    let inserts: Vec<_> = ids
        .iter()
        .map(|id| V1ActivityDoc {
            id: Some(*id),
            ..hr_doc(T)
        })
        .collect();
    fx.ok(T + 1000, inserts).await;
    assert_eq!(fx.rows().await, 2_100);
    let replaces: Vec<_> = ids
        .iter()
        .map(|id| V1ActivityDoc {
            id: Some(*id),
            bpm: Some(num(71.0)),
            ..hr_doc(T)
        })
        .collect();
    fx.ok(T + 2000, replaces).await;
    assert_eq!(fx.rows().await, 2_100);
    assert_eq!(
        fx.scalar("SELECT count(*) FROM activity WHERE bpm = 71")
            .await,
        2_100
    );
    fx.db.close().await;
}

#[tokio::test]
async fn write_v1_uses_the_stores_drift_warner() {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T + 600_000));
    let warner = Arc::new(DriftWarner::new());
    let store = ActivityStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::clone(&warner),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    store
        .write_v1(test_audit_context(), vec![hr_doc(T)])
        .await
        .expect("advance clock");
    clock.set(EpochMillis::new(T));
    store
        .write_v1(test_audit_context(), vec![hr_doc(T + 60_000)])
        .await
        .expect("write");
    let last = sqlx::query_scalar::<_, i64>("SELECT last FROM change_clock")
        .fetch_one(&db.pool)
        .await
        .expect("last");
    let last = EpochMillis::new(last);
    let now = EpochMillis::new(T);
    assert!(DriftWarner::new().maybe_warn(last, now));
    assert!(!warner.maybe_warn(last, now));
    db.close().await;
}

#[tokio::test]
async fn ns_replace_of_missing_row_is_an_error() {
    let fx = fx().await;
    let mut tx = fx
        .pool()
        .begin_with("BEGIN IMMEDIATE")
        .await
        .expect("begin");
    let core_writes = [core::ActivityWrite::Replace {
        id: CoreId::from_bytes([7; 16]),
        values: core::ActivityValues {
            occurred_at: at(T),
            kind: None,
            bpm: None,
            steps: None,
            accuracy: None,
            heartrate: None,
            author: None,
        },
        validity: core::Validity::Valid,
    }];
    let writes = [super::plan::NsWrite {
        activity_id: CoreId::from_bytes([7; 16]),
        ns_id: NsId::object(oid("65a4f00000000000000000d1")),
        extra_doc: 0,
    }];
    let err = replace_rows(&mut tx, &core_writes, &writes, &[])
        .await
        .expect_err("missing");
    assert!(matches!(err, NsActivityError::MissingNsRow));
    tx.rollback().await.expect("rollback");
    assert_eq!(fx.rows().await, 0);
    assert_eq!(fx.last().await, 0);
    fx.db.close().await;
}

// ---- planner ----

#[test]
fn plan_v1_duplicate_id_last_wins() {
    let id = oid("65a4f00000000000000000e1");
    let docs = [
        V1ActivityDoc {
            id: Some(id),
            bpm: Some(num(70.0)),
            ..doc(T)
        },
        V1ActivityDoc {
            id: Some(id),
            bpm: Some(num(71.0)),
            ..doc(T)
        },
    ];
    let planned = plan(&docs, vec![]);
    assert_eq!(planned.core.len(), 1);
    assert_eq!(planned.slots.len(), 2);
    assert_eq!(planned.slots[0], planned.slots[1]);
}

#[test]
fn plan_v1_absent_id_always_inserts() {
    let docs = [doc(T), doc(T + 1)];
    let planned = plan(&docs, vec![]);
    assert_eq!(planned.core.len(), 2);
    assert_eq!(planned.slots.len(), 2);
    assert!(matches!(
        planned.core[0],
        core::ActivityWrite::Insert { .. }
    ));
    assert!(matches!(
        planned.core[1],
        core::ActivityWrite::Insert { .. }
    ));
}

// ---- schema ----

#[tokio::test]
async fn lookup_key_matches_sql() {
    let fx = fx().await;
    let cases = [
        "65A4F00000000000000000F1",
        "65a4f00000000000000000f1",
        UUID,
        "65a4f00000000000000000\0f",
    ];
    for (i, ns_id) in cases.iter().enumerate() {
        sqlx::query("DELETE FROM activity")
            .execute(fx.pool())
            .await
            .expect("clear");
        let mut id = [0u8; 16];
        id[15] = u8::try_from(i + 1).expect("small");
        fx.raw(id, ns_id, 1).await;
        let stored: String =
            sqlx::query_scalar("SELECT ns_id_match FROM ns_activity WHERE activity_id = ?1")
                .bind(id.to_vec())
                .fetch_one(fx.pool())
                .await
                .expect("match");
        assert_eq!(stored, ns_id_lookup_key(ns_id).as_ref());
    }
    fx.db.close().await;
}

#[tokio::test]
async fn ns_activity_checks() {
    let fx = fx().await;
    fx.raw([1; 16], "65a4f00000000000000000f2", 0).await;
    let strict: i64 =
        sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = 'ns_activity'")
            .fetch_one(fx.pool())
            .await
            .expect("strict");
    assert_eq!(strict, 1);

    async fn rejects(pool: &SqlitePool, sql: &'static str) {
        let err = sqlx::query(sql).execute(pool).await.expect_err(sql);
        let msg = err.to_string();
        assert!(msg.contains("CHECK constraint failed"), "{sql}: {msg}");
    }

    sqlx::query("INSERT INTO activity (id, occurred_at) VALUES (?1, ?2)")
        .bind([2u8; 16].to_vec())
        .bind(T)
        .execute(fx.pool())
        .await
        .expect("core");

    rejects(
        fx.pool(),
        "INSERT INTO ns_activity (activity_id, ns_id, id_kind) VALUES (x'02020202020202020202020202020202', '', 1)",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_activity (activity_id, ns_id, id_kind) VALUES (x'02020202020202020202020202020202', 'abc', 2)",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_activity (activity_id, ns_id, id_kind) VALUES (x'02020202020202020202020202020202', 'not-24-hex-value!!!!!', 0)",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_activity (activity_id, ns_id, id_kind, extra) VALUES (x'02020202020202020202020202020202', 'sid', 1, jsonb('[]'))",
    )
    .await;
    fx.db.close().await;
}

#[tokio::test]
async fn unique_ns_id_match() {
    let fx = fx().await;
    fx.raw([1; 16], "65a4f00000000000000000f3", 0).await;
    sqlx::query("INSERT INTO activity (id, occurred_at) VALUES (?1, ?2)")
        .bind([2u8; 16].to_vec())
        .bind(T)
        .execute(fx.pool())
        .await
        .expect("core");
    let unique = sqlx::query(
        "INSERT INTO ns_activity (activity_id, ns_id, id_kind) VALUES (?1, '65A4F00000000000000000F3', 1)",
    )
    .bind([2u8; 16].to_vec())
    .execute(fx.pool())
    .await
    .expect_err("unique");
    assert!(
        unique.to_string().contains("UNIQUE") || unique.to_string().contains("unique"),
        "{unique}"
    );
    fx.db.close().await;
}

#[tokio::test]
async fn ns_migration_creates_only_used_indexes() {
    let fx = fx().await;
    let mut names: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('ns_activity')")
            .fetch_all(fx.pool())
            .await
            .expect("indexes");
    names.sort();
    assert_eq!(
        names,
        ["ns_activity_ns_id", "sqlite_autoindex_ns_activity_1"]
    );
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

fn plan_sql(builder: &sqlx::QueryBuilder<sqlx::Sqlite>) -> String {
    builder.sql().as_str().to_owned()
}

fn assert_no_scan(plan: &str) {
    assert!(
        plan.lines()
            .all(|line| !line.starts_with("SCAN ns_activity") && !line.starts_with("SCAN n")),
        "{plan}"
    );
}

fn assert_search(plan: &str, prefix: &str) {
    assert!(plan.lines().any(|line| line.starts_with(prefix)), "{plan}");
    assert_no_scan(plan);
}

#[tokio::test]
async fn explain_id_lookup_get_and_replace() {
    let fx = fx().await;
    let mut seeded = 0;
    while seeded < 2_000 {
        let n = (2_000 - seeded).min(500);
        let docs: Vec<_> = (0..n)
            .map(|i| {
                let k = seeded + i;
                V1ActivityDoc {
                    id: Some(oid(&format!("65a4f2{k:018x}"))),
                    ..hr_doc(T + k as i64)
                }
            })
            .collect();
        fx.ok(T + 1000, docs).await;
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
    let keys_full: Vec<String> = (0..NS_ROWS_PER_CHUNK)
        .map(|i| format!("65a4f2{i:018x}"))
        .collect();
    let lookup_full =
        query_plan_sql(fx.pool(), &plan_sql(&build_lookup_ids_query(&keys_full))).await;
    assert_search(&lookup_full, "SEARCH n USING INDEX ns_activity_ns_id");

    let keys_tail = vec!["65a4f2000000000000000000".to_owned()];
    let lookup_tail =
        query_plan_sql(fx.pool(), &plan_sql(&build_lookup_ids_query(&keys_tail))).await;
    assert_search(&lookup_tail, "SEARCH n USING INDEX ns_activity_ns_id");

    let get = query_plan_sql(fx.pool(), LOOKUP_ACTIVITY_ID_SQL).await;
    assert_search(&get, "SEARCH ns_activity USING INDEX ns_activity_ns_id");

    let dummy_id = CoreId::from_bytes([1; 16]);
    let dummy_ns = NsId::object(oid("65a4f00000000000000000a1"));
    let replace_full: Vec<_> = (0..NS_ROWS_PER_CHUNK)
        .map(|_| (&dummy_id, &dummy_ns, None))
        .collect();
    let replace_full_sql = plan_sql(&build_replace_query(&replace_full));
    assert!(
        replace_full_sql.contains("activity_id IN (SELECT column1 FROM v)"),
        "{replace_full_sql}"
    );
    let replace_plan = query_plan_sql(fx.pool(), &replace_full_sql).await;
    assert!(
        replace_plan.lines().any(|line| {
            line.starts_with("SEARCH ns_activity USING")
                && line.contains("sqlite_autoindex_ns_activity_1")
        }),
        "{replace_plan}"
    );
    assert_no_scan(&replace_plan);

    let replace_tail: Vec<_> = vec![(&dummy_id, &dummy_ns, None)];
    let replace_tail_sql = plan_sql(&build_replace_query(&replace_tail));
    assert!(
        replace_tail_sql.contains("activity_id IN (SELECT column1 FROM v)"),
        "{replace_tail_sql}"
    );
    let replace_tail_plan = query_plan_sql(fx.pool(), &replace_tail_sql).await;
    assert!(
        replace_tail_plan.lines().any(|line| {
            line.starts_with("SEARCH ns_activity USING")
                && line.contains("sqlite_autoindex_ns_activity_1")
        }),
        "{replace_tail_plan}"
    );
    assert_no_scan(&replace_tail_plan);
}

#[test]
fn error_display_hides_values() {
    let hex_id = "65a4f00000000000000000aa";
    let db = NsActivityError::Db(sqlx::Error::Protocol(format!("HOSTILE 72 hr-bpm {hex_id}")));
    for text in [
        NsActivityError::Core(ActivityError::TooMany).to_string(),
        NsActivityError::MissingNsRow.to_string(),
        NsActivityError::Internal.to_string(),
        db.to_string(),
    ] {
        assert!(
            !text.contains("72")
                && !text.contains("hr-bpm")
                && !text.contains(hex_id)
                && !text.contains("HOSTILE"),
            "{text}"
        );
    }
}

/// Release-mode timing: 10 000 inserts and 10 000 replaces, one `BEGIN IMMEDIATE` each.
/// Not a CI assertion. Run:
/// `cargo test --locked -p t1scout-nightscout --release --lib activity::tests::write_v1_10000_inserts_and_replaces_timing -- --ignored --exact --nocapture`
#[tokio::test]
#[ignore]
async fn write_v1_10000_inserts_and_replaces_timing() {
    let fx = fx().await;
    let inserts: Vec<_> = (0..MAX_WRITE_ACTIVITY).map(|_| hr_doc(T)).collect();
    let insert_started = Instant::now();
    let written = fx
        .store
        .write_v1(test_audit_context(), inserts)
        .await
        .expect("10 000 inserts");
    let insert_ms = insert_started.elapsed().as_secs_f64() * 1_000.0;
    assert_eq!(written.len(), MAX_WRITE_ACTIVITY);
    assert_eq!(fx.rows().await, MAX_WRITE_ACTIVITY as i64);

    let ids: Vec<ObjectId> = written.iter().map(|row| oid(&row.ns_id)).collect();
    let replaces: Vec<_> = ids
        .iter()
        .map(|id| V1ActivityDoc {
            id: Some(*id),
            bpm: Some(num(71.0)),
            ..hr_doc(T)
        })
        .collect();
    let replace_started = Instant::now();
    let replaced = fx
        .store
        .write_v1(test_audit_context(), replaces)
        .await
        .expect("10 000 replaces");
    let replace_ms = replace_started.elapsed().as_secs_f64() * 1_000.0;
    assert_eq!(replaced.len(), MAX_WRITE_ACTIVITY);
    assert_eq!(fx.rows().await, MAX_WRITE_ACTIVITY as i64);
    assert_eq!(
        fx.scalar("SELECT count(*) FROM activity WHERE bpm = 71")
            .await,
        MAX_WRITE_ACTIVITY as i64
    );

    eprintln!("10 000 inserts: {insert_ms:.1} ms; 10 000 replaces: {replace_ms:.1} ms");

    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    let again: Vec<_> = ids
        .iter()
        .map(|id| V1ActivityDoc {
            id: Some(*id),
            bpm: Some(num(72.0)),
            ..hr_doc(T)
        })
        .collect();
    let analyzed_started = Instant::now();
    fx.store
        .write_v1(test_audit_context(), again)
        .await
        .expect("analyzed replace");
    let analyzed_ms = analyzed_started.elapsed().as_secs_f64() * 1_000.0;
    eprintln!("after ANALYZE 10 000 replaces: {analyzed_ms:.1} ms");

    fx.db.close().await;
}

/// KD-97: an activity whose unknown fields held `token` / `secret` is stored without them, for every record of
/// the batch; other unknown fields are stored and rendered unchanged.
#[tokio::test]
async fn credentials_sent_as_fields_are_not_stored() {
    let fx = fx().await;
    let with = |created: i64| V1ActivityDoc {
        extra: extra(
            json!({"token": "tok-canary-537", "timeStamp": created, "secret": "sec-canary-537"}),
        ),
        ..doc(created)
    };
    let written = fx.ok(T + 1000, vec![with(T - 60_000), with(T)]).await;
    assert_eq!(written.len(), 2);
    for (written, created) in written.iter().zip([T - 60_000, T]) {
        let row = get_by_ns_id(&fx.store, &written.ns_id)
            .await
            .expect("stored");
        assert_eq!(extra_json(&row.ns.extra), json!({"timeStamp": created}));
        let doc = super::render::from_stored(&row.core, Some(&row.ns));
        assert!(!doc.to_string().contains("canary-537"), "{doc}");
        assert_eq!(doc["timeStamp"], json!(created));
    }
    fx.db.close().await;
}
