//! Entries store tests (#126 REQUIRED TESTS). Store tests run on the shared migrated test database; the planner's
//! rules also have a pure `plan_v1` twin named `plan_<test>`.

use std::collections::HashSet;
use std::sync::Arc;

use bson::oid::ObjectId;
use serde_json::{Map, Value, json};
use sqlx::{Connection, SqlitePool};
use t1scout_core::change_feed::{ChangeFeed, Collection, Op};
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::db::WRITE_BINDS_PER_STATEMENT;
use t1scout_core::db::WriteTx;
use t1scout_core::entries::{
    Change, Direction, EntriesError, EntryKind, EntryWrite, MAX_WRITE_ENTRIES, Validity,
};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::number::FiniteF64;
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis};

use super::doc::{NsId, NsIdError, Sent};
use super::extra::{EXTRA_GROUP_BYTES, extra_groups};
use super::plan::{
    ExtraMerge, Incoming, NsPatch, NsWrite, RowExtra, StoredRow, WritePlan, plan_v1,
};
use super::*;
use crate::doc::V3Delete;
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};
use crate::pipeline::parse::parse_body;

const T: i64 = 1_768_464_000_000;
const D1_ID: &str = "e1000000120000000000ff01";
const X: &str = "65a4f0000000000000000001";
const X_UPPER: &str = "65A4F0000000000000000001";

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

fn extra(value: Value) -> Extra {
    let Value::Object(map) = value else {
        panic!("not an object")
    };
    Extra::check(map, "", &mut ExtraBudget::new(&EXTRA_LIMITS)).expect("within caps")
}

/// Everything absent except `sysTime` and `date` (v1 derives `sysTime` from them).
fn doc(sys: i64) -> V1EntryDoc {
    V1EntryDoc {
        id: None,
        identifier: Sent::Absent,
        type_text: Sent::Absent,
        sys_time: at(sys),
        date: Sent::Value(at(sys)),
        date_string: Sent::Absent,
        utc_offset: Sent::Absent,
        sgv: Sent::Absent,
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
        extra: extra(json!({})),
    }
}

/// A typed `sgv` entry at `sys`.
fn sgv(sys: i64, value: f64) -> V1EntryDoc {
    V1EntryDoc {
        type_text: Sent::Value(txt("sgv")),
        sgv: Sent::Value(num(value)),
        ..doc(sys)
    }
}

/// An untyped entry carrying client `_id` `id`.
fn untyped(id: &str, sys: i64) -> V1EntryDoc {
    V1EntryDoc {
        id: Some(oid(id)),
        ..doc(sys)
    }
}

/// An untyped `_id` merge with neither `date` nor `dateString`; v1 sets `sysTime` to `sys` (now).
fn untyped_without_dates(id: &str, sys: i64) -> V1EntryDoc {
    V1EntryDoc {
        date: Sent::Absent,
        date_string: Sent::Absent,
        ..untyped(id, sys)
    }
}

/// D1's stored document (v1-entries-052 setup).
fn d1() -> V1EntryDoc {
    V1EntryDoc {
        id: Some(oid(D1_ID)),
        date_string: Sent::Value(at(T)),
        utc_offset: Sent::Value(t1scout_core::time::UtcOffsetMinutes::new(0).expect("offset")),
        direction: Sent::Value(txt("Flat")),
        device: Sent::Value(txt("synthetic-cgm")),
        ..sgv(T, 100.0)
    }
}

struct Fx {
    db: TestDb,
    store: EntriesStore,
    clock: Clock,
    feed: ChangeFeed,
}

async fn fx() -> Fx {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T + 1000));
    let feed = ChangeFeed::new();
    let store = EntriesStore::new(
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
        docs: Vec<V1EntryDoc>,
    ) -> Result<Vec<WrittenEntry>, NsEntriesError> {
        self.clock.set(EpochMillis::new(now));
        self.store
            .write_v1(t1scout_core::audit::test_audit_context(), docs)
            .await
    }

    async fn ok(&self, now: i64, docs: Vec<V1EntryDoc>) -> Vec<WrittenEntry> {
        self.write(now, docs).await.expect("write")
    }

    async fn row(&self, ns_id: &str) -> NsEntry {
        self.store
            .get_by_ns_id(ns_id)
            .await
            .expect("get")
            .expect("stored")
    }

    async fn scalar(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(self.pool())
            .await
            .expect("scalar")
    }

    async fn rows(&self) -> i64 {
        let core = self.scalar("SELECT count(*) FROM entries").await;
        assert_eq!(core, self.scalar("SELECT count(*) FROM ns_entries").await);
        core
    }

    async fn last(&self) -> i64 {
        self.scalar("SELECT last FROM change_clock").await
    }

    async fn extra_bytes(&self) -> Vec<Option<Vec<u8>>> {
        sqlx::query_scalar("SELECT extra FROM ns_entries ORDER BY entry_id")
            .fetch_all(self.pool())
            .await
            .expect("extra")
    }

    /// A row as an import or a legacy writer left it: no stamps, ns columns from the arguments.
    async fn raw(
        &self,
        entry: [u8; 16],
        ns_id: &str,
        kind: i64,
        sys: Option<i64>,
        ty: Option<&str>,
    ) {
        sqlx::query("INSERT INTO entries (id, measured_at, kind) VALUES (?1, ?2, ?3)")
            .bind(entry.to_vec())
            .bind(T)
            .bind(ty.map(|t| EntryKind::from_type_text(t).as_str()))
            .execute(self.pool())
            .await
            .expect("core row");
        sqlx::query(
            "INSERT INTO ns_entries (entry_id, ns_id, id_kind, sys_time_at, type_text) VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .bind(entry.to_vec())
        .bind(ns_id)
        .bind(kind)
        .bind(sys)
        .bind(ty)
        .execute(self.pool())
        .await
        .expect("ns row");
    }
}

fn summary(written: &[WrittenEntry]) -> Vec<(String, bool, i64, Option<i64>)> {
    written
        .iter()
        .map(|w| {
            (
                w.ns_id.clone(),
                w.created,
                w.modified_at.get(),
                w.server_created_at.map(EpochMillis::get),
            )
        })
        .collect()
}

fn stamp(ms: i64) -> Option<EpochMillis> {
    Some(EpochMillis::new(ms))
}

// ---- pure planner helpers ----

fn hit(entry: u8, ns_id: &str, sys: Option<i64>, ty: Option<&str>) -> StoredRow {
    StoredRow {
        entry_id: CoreId::from_bytes([entry; 16]),
        ns_id: ns_id.to_owned(),
        sys_time_at: sys,
        type_text: ty.map(str::to_owned),
        extra_len: 0,
    }
}

fn plan(docs: &[V1EntryDoc], keys: Vec<StoredRow>) -> Result<WritePlan, NsEntriesError> {
    plan_ids(docs, keys, vec![])
}

/// [`plan`] with stored rows found by `_id`.
fn plan_ids(
    docs: &[V1EntryDoc],
    keys: Vec<StoredRow>,
    ids: Vec<StoredRow>,
) -> Result<WritePlan, NsEntriesError> {
    plan_v1(
        docs,
        keys,
        ids,
        &IdSource::sequence(T as u64, 1),
        &NsIdSource::sequence(1_768_464_000, 1),
    )
}

/// Per row: "insert" or "patch"; per document: (row, created).
fn shape(p: &WritePlan) -> (Vec<&'static str>, Vec<(usize, bool)>) {
    let rows = p
        .core
        .iter()
        .map(|w| match w {
            EntryWrite::Insert { .. } => "insert",
            EntryWrite::Patch { .. } => "patch",
            EntryWrite::Replace { .. } => "replace",
        })
        .collect();
    (rows, p.slots.iter().map(|s| (s.row, s.created)).collect())
}

// ---- dedup, per case ID ----

#[tokio::test]
async fn v1_entries_052_same_key_merges_and_keeps_id() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![d1()]).await;
    let second = V1EntryDoc {
        date_string: Sent::Value(at(T)),
        utc_offset: Sent::Value(t1scout_core::time::UtcOffsetMinutes::new(120).expect("offset")),
        device: Sent::Value(txt("synthetic-cgm")),
        ..sgv(T, 105.0)
    };
    let written = fx.ok(T + 2000, vec![second]).await;
    assert_eq!(
        summary(&written),
        [(D1_ID.to_owned(), false, T + 2000, None)]
    );
    assert_eq!(fx.rows().await, 1);
    let row = fx.row(D1_ID).await;
    assert_eq!(row.core.values.sgv_mgdl, Some(num(105.0)));
    assert_eq!(row.core.values.direction, Some(Direction::Flat));
    assert_eq!(row.core.values.utc_offset.map(|o| o.get()), Some(120));
    assert_eq!(row.core.modified_at, stamp(T + 2000));
    assert_eq!(row.core.server_created_at, stamp(T + 1000));
    assert_eq!(written[0].row, row.core.id);
    fx.db.close().await;
}

#[tokio::test]
async fn v1_entries_052_other_type_inserts() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![d1()]).await;
    let mbg = V1EntryDoc {
        type_text: Sent::Value(txt("mbg")),
        mbg: Sent::Value(num(90.0)),
        ..doc(T)
    };
    let written = fx.ok(T + 2000, vec![mbg]).await;
    // The first generated id: D1 carried its own `_id`.
    assert_eq!(
        summary(&written),
        [(
            "69689e800000000000000001".to_owned(),
            true,
            T + 2000,
            Some(T + 2000)
        )]
    );
    assert_eq!(fx.rows().await, 2);
    fx.db.close().await;
}

#[tokio::test]
async fn v1_entries_052_other_instant_inserts() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![d1()]).await;
    fx.ok(T + 2000, vec![sgv(T + 1, 100.0)]).await;
    assert_eq!(fx.rows().await, 2);
    fx.db.close().await;
}

#[tokio::test]
async fn v1_entries_052_untyped_always_inserts() {
    let fx = fx().await;
    let untyped = || V1EntryDoc {
        sgv: Sent::Value(num(100.0)),
        ..doc(T)
    };
    fx.ok(T + 1000, vec![untyped()]).await;
    fx.ok(T + 2000, vec![untyped()]).await;
    assert_eq!(fx.rows().await, 2);
    let typed = fx
        .scalar("SELECT count(*) FROM entries JOIN ns_entries ON entry_id = id WHERE kind IS NOT NULL OR type_text IS NOT NULL")
        .await;
    assert_eq!(typed, 0);
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_052_untyped_always_inserts() {
    let p = plan(&[doc(T), doc(T)], vec![]).expect("plan");
    assert_eq!(
        shape(&p),
        (vec!["insert", "insert"], vec![(0, true), (1, true)])
    );
}

#[tokio::test]
async fn v1_entries_052_empty_or_null_type_inserts() {
    let fx = fx().await;
    let empty = || V1EntryDoc {
        type_text: Sent::Value(txt("")),
        ..doc(T)
    };
    let null = || V1EntryDoc {
        type_text: Sent::Null,
        ..doc(T)
    };
    fx.ok(T + 1000, vec![empty()]).await;
    fx.ok(T + 2000, vec![empty()]).await;
    assert_eq!(fx.rows().await, 2);
    fx.ok(T + 3000, vec![null()]).await;
    fx.ok(T + 4000, vec![null()]).await;
    assert_eq!(fx.rows().await, 4);
    // `type: ""` is stored as sent (kind `other`), `type: null` as absent.
    assert_eq!(
        fx.scalar("SELECT count(*) FROM entries JOIN ns_entries ON entry_id = id WHERE kind = 'other' AND type_text = ''")
            .await,
        2
    );
    assert_eq!(
        fx.scalar("SELECT count(*) FROM entries JOIN ns_entries ON entry_id = id WHERE kind IS NULL AND type_text IS NULL")
            .await,
        2
    );
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_052_empty_or_null_type_inserts() {
    let empty = || V1EntryDoc {
        type_text: Sent::Value(txt("")),
        ..doc(T)
    };
    let null = || V1EntryDoc {
        type_text: Sent::Null,
        ..doc(T)
    };
    let p = plan(&[empty(), empty(), null(), null()], vec![]).expect("plan");
    assert_eq!(shape(&p).0, ["insert"; 4]);
}

#[tokio::test]
async fn v1_entries_052_null_clears_field() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![d1()]).await;
    let null = V1EntryDoc {
        direction: Sent::Null,
        ..sgv(T, 100.0)
    };
    fx.ok(T + 2000, vec![null]).await;
    let row = fx.row(D1_ID).await;
    assert_eq!(row.core.values.direction, None);
    assert_eq!(row.ns.direction_text, None);
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_052_null_clears_field() {
    let null = V1EntryDoc {
        direction: Sent::Null,
        ..sgv(T, 100.0)
    };
    let p = plan(&[null], vec![hit(1, D1_ID, Some(T), Some("sgv"))]).expect("plan");
    assert_eq!(shape(&p), (vec!["patch"], vec![(0, false)]));
    let [EntryWrite::Patch { patch, .. }] = p.core.as_slice() else {
        panic!("one core patch: {p:?}")
    };
    assert_eq!(patch.direction, Change::Set(None));
    let [NsWrite::Patch { patch, .. }] = p.ns.as_slice() else {
        panic!("one ns patch: {p:?}")
    };
    assert_eq!(patch.direction_text, Change::Set(None));
}

#[tokio::test]
async fn v1_entries_052_oldest_of_duplicates_is_target() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![sgv(T, 100.0)]).await;
    let (older, newer) = ([0x00; 16], [0xff; 16]);
    fx.raw(older, "a", 1, Some(T), Some("sgv")).await;
    fx.raw(newer, "b", 1, Some(T), Some("sgv")).await;
    let mut conn = fx.pool().acquire().await.expect("conn");
    let hits = sql::lookup_keys(&mut conn, &[(T, "sgv")])
        .await
        .expect("lookup");
    drop(conn);
    assert_eq!(hits.len(), 1, "one row per key");
    assert_eq!(hits[0].entry_id, CoreId::from_bytes(older));

    let written = fx.ok(T + 2000, vec![sgv(T, 120.0)]).await;
    assert_eq!(summary(&written), [("a".to_owned(), false, T + 2000, None)]);
    assert_eq!(fx.row("a").await.core.values.sgv_mgdl, Some(num(120.0)));
    assert_eq!(fx.row("b").await.core.values.sgv_mgdl, None);
    let first = fx.row("69689e800000000000000001").await;
    assert_eq!(first.core.values.sgv_mgdl, Some(num(100.0)));
    assert_eq!(first.core.modified_at, stamp(T + 1000));
    fx.db.close().await;
}

#[tokio::test]
async fn v1_entries_052_v3_entry_without_systime_never_matches() {
    let fx = fx().await;
    fx.raw([0x01; 16], "v3-written", 1, None, Some("sgv")).await;
    let written = fx.ok(T + 1000, vec![sgv(T, 100.0)]).await;
    assert!(written[0].created);
    assert_eq!(fx.rows().await, 2);
    fx.db.close().await;
}

#[tokio::test]
async fn v1_entries_052_in_batch_duplicates_share_a_row() {
    let fx = fx().await;
    let second = V1EntryDoc {
        noise: Sent::Value(1),
        ..sgv(T, 110.0)
    };
    let written = fx.ok(T + 1000, vec![sgv(T, 100.0), second]).await;
    let id = "69689e800000000000000001".to_owned();
    assert_eq!(
        summary(&written),
        [
            (id.clone(), true, T + 1000, Some(T + 1000)),
            (id.clone(), false, T + 1000, None)
        ]
    );
    assert_eq!(fx.rows().await, 1);
    let row = fx.row(&id).await;
    assert_eq!(row.core.values.sgv_mgdl, Some(num(110.0)));
    assert_eq!(row.core.values.noise, Some(1));
    assert_eq!(fx.last().await, T + 1000);
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_052_in_batch_duplicates_share_a_row() {
    let p = plan(&[sgv(T, 100.0), sgv(T, 110.0)], vec![]).expect("plan");
    assert_eq!(shape(&p), (vec!["insert"], vec![(0, true), (0, false)]));
}

#[tokio::test]
async fn v1_entries_053_repost_restores_soft_deleted() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![d1()]).await;
    sqlx::query("UPDATE entries SET deleted_at = ?1")
        .bind(T + 1500)
        .execute(fx.pool())
        .await
        .expect("soft delete");
    fx.ok(T + 2000, vec![d1()]).await;
    let row = fx.row(D1_ID).await;
    assert_eq!(row.core.deleted_at, None);
    assert_eq!(row.core.modified_at, stamp(T + 2000));
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_053_repost_restores_soft_deleted() {
    let p = plan(&[d1()], vec![hit(1, D1_ID, Some(T), Some("sgv"))]).expect("plan");
    assert_eq!(shape(&p), (vec!["patch"], vec![(0, false)]));
    assert!(matches!(
        p.core.as_slice(),
        [EntryWrite::Patch {
            validity: Validity::Valid,
            ..
        }]
    ));
}

#[tokio::test]
async fn v1_entries_053_is_valid_false_keeps_deleted() {
    let fx = fx().await;
    let deleted = || V1EntryDoc {
        is_valid: Sent::Value(false),
        ..d1()
    };
    fx.ok(T + 1000, vec![d1(), sgv(T + 5, 100.0)]).await;
    sqlx::query("UPDATE entries SET deleted_at = ?1 WHERE id = (SELECT entry_id FROM ns_entries WHERE ns_id = ?2)")
        .bind(T + 1500)
        .bind(D1_ID)
        .execute(fx.pool())
        .await
        .expect("soft delete");
    let valid_now_deleted = V1EntryDoc {
        is_valid: Sent::Value(false),
        ..sgv(T + 5, 100.0)
    };
    fx.ok(T + 2000, vec![deleted(), valid_now_deleted]).await;
    assert_eq!(fx.row(D1_ID).await.core.deleted_at, stamp(T + 1500));
    let other = fx.row("69689e800000000000000001").await;
    assert_eq!(other.core.deleted_at, stamp(T + 2001));
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_053_is_valid_false_keeps_deleted() {
    let deleted = V1EntryDoc {
        is_valid: Sent::Value(false),
        ..d1()
    };
    let stored = plan(&[deleted], vec![hit(1, D1_ID, Some(T), Some("sgv"))]).expect("plan");
    assert!(matches!(
        stored.core.as_slice(),
        [EntryWrite::Patch {
            validity: Validity::Deleted,
            ..
        }]
    ));
    let inserted = plan(
        &[V1EntryDoc {
            is_valid: Sent::Value(false),
            ..sgv(T + 5, 100.0)
        }],
        vec![],
    )
    .expect("plan");
    assert!(matches!(
        inserted.core.as_slice(),
        [EntryWrite::Insert {
            validity: Validity::Deleted,
            ..
        }]
    ));
}

#[tokio::test]
async fn v1_entries_054_object_id_on_insert_only() {
    let fx = fx().await;
    let with_id = |id: &str| V1EntryDoc {
        id: Some(oid(id)),
        ..sgv(T, 100.0)
    };
    fx.ok(T + 1000, vec![with_id(X)]).await;
    fx.ok(T + 2000, vec![with_id("65a4f0000000000000000002")])
        .await;
    let row = fx.row(X).await;
    assert_eq!(row.ns.ns_id, X);
    assert!(row.ns.object_id);
    assert!(
        fx.store
            .get_by_ns_id("65a4f0000000000000000002")
            .await
            .expect("get")
            .is_none()
    );
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_054_object_id_on_insert_only() {
    let with_id = V1EntryDoc {
        id: Some(oid("65a4f0000000000000000002")),
        ..sgv(T, 100.0)
    };
    let stored = hit(1, X, Some(T), Some("sgv"));
    let p = plan(&[with_id], vec![stored]).expect("plan");
    assert_eq!(shape(&p), (vec!["patch"], vec![(0, false)]));
    assert_eq!(p.ns_ids, [X]);
}

#[tokio::test]
async fn v1_entries_054_generated_id_without_client_id() {
    let fx = fx().await;
    let written = fx.ok(T + 1000, vec![sgv(T, 100.0)]).await;
    assert_eq!(written[0].ns_id, "69689e800000000000000001");
    assert!(fx.row("69689e800000000000000001").await.ns.object_id);
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_054_generated_id_without_client_id() {
    let p = plan(&[sgv(T, 100.0)], vec![]).expect("plan");
    assert_eq!(shape(&p), (vec!["insert"], vec![(0, true)]));
    assert_eq!(p.ns_ids, ["69689e800000000000000001"]);
    let [NsWrite::Insert { ns_id, .. }] = p.ns.as_slice() else {
        panic!("one insert: {p:?}")
    };
    assert_eq!(ns_id.as_str(), "69689e800000000000000001");
    assert_eq!(ns_id.id_kind(), 0);
}

#[tokio::test]
async fn v1_entries_055_results_in_request_order() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![d1()]).await;
    let mbg = V1EntryDoc {
        type_text: Sent::Value(txt("mbg")),
        mbg: Sent::Value(num(90.0)),
        ..doc(T + 60_000)
    };
    let written = fx
        .ok(T + 2000, vec![sgv(T + 300_000, 110.0), sgv(T, 106.0), mbg])
        .await;
    assert_eq!(
        summary(&written),
        [
            (
                "69689e800000000000000001".to_owned(),
                true,
                T + 2000,
                Some(T + 2000)
            ),
            (D1_ID.to_owned(), false, T + 2001, None),
            (
                "69689e800000000000000002".to_owned(),
                true,
                T + 2002,
                Some(T + 2002)
            ),
        ]
    );
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_055_results_in_request_order() {
    let docs = [
        sgv(T + 300_000, 110.0),
        sgv(T, 106.0),
        sgv(T + 60_000, 90.0),
    ];
    let p = plan(&docs, vec![hit(1, D1_ID, Some(T), Some("sgv"))]).expect("plan");
    assert_eq!(
        shape(&p),
        (
            vec!["insert", "patch", "insert"],
            vec![(0, true), (1, false), (2, true)]
        )
    );
}

#[tokio::test]
async fn v1_entries_052_untyped_with_stored_id_merges() {
    let fx = fx().await;
    let typed = V1EntryDoc {
        id: Some(oid(X)),
        ..sgv(T, 100.0)
    };
    fx.ok(T + 1000, vec![typed]).await;
    sqlx::query("UPDATE entries SET deleted_at = ?1")
        .bind(T + 1500)
        .execute(fx.pool())
        .await
        .expect("soft delete");
    let merge = V1EntryDoc {
        sgv: Sent::Value(num(120.0)),
        ..untyped(X, T)
    };
    let written = fx.ok(T + 2000, vec![merge]).await;
    assert_eq!(summary(&written), [(X.to_owned(), false, T + 2000, None)]);
    assert_eq!(fx.rows().await, 1);
    let row = fx.row(X).await;
    assert_eq!(row.core.values.sgv_mgdl, Some(num(120.0)));
    assert_eq!(row.core.values.kind, Some(EntryKind::Sgv));
    assert_eq!(row.ns.type_text.as_deref(), Some("sgv"));
    assert_eq!(row.core.server_created_at, stamp(T + 1000));
    assert_eq!(row.core.deleted_at, None);
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_052_untyped_with_stored_id_merges() {
    let stored = hit(1, X, Some(T), Some("sgv"));
    let p = plan_ids(&[untyped(X, T)], vec![], vec![stored]).expect("plan");
    assert_eq!(shape(&p), (vec!["patch"], vec![(0, false)]));
}

#[tokio::test]
async fn v1_entries_052_untyped_same_id_twice_in_batch_merges() {
    let fx = fx().await;
    let first = V1EntryDoc {
        sgv: Sent::Value(num(100.0)),
        ..untyped(X, T)
    };
    let second = V1EntryDoc {
        noise: Sent::Value(1),
        ..untyped(X, T)
    };
    let written = fx.ok(T + 1000, vec![first, second]).await;
    assert_eq!(
        summary(&written),
        [
            (X.to_owned(), true, T + 1000, Some(T + 1000)),
            (X.to_owned(), false, T + 1000, None)
        ]
    );
    let row = fx.row(X).await;
    assert_eq!(row.core.values.sgv_mgdl, Some(num(100.0)));
    assert_eq!(row.core.values.noise, Some(1));
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_052_untyped_same_id_twice_in_batch_merges() {
    let p = plan(&[untyped(X, T), untyped(X, T)], vec![]).expect("plan");
    assert_eq!(shape(&p), (vec!["insert"], vec![(0, true), (0, false)]));
}

#[tokio::test]
async fn v1_entries_052_typed_new_key_with_stored_id_is_duplicate() {
    let fx = fx().await;
    let k1 = V1EntryDoc {
        id: Some(oid(X)),
        ..sgv(T, 100.0)
    };
    fx.ok(T + 1000, vec![k1]).await;
    let k2 = V1EntryDoc {
        id: Some(oid(X)),
        ..sgv(T + 5, 100.0)
    };
    let err = fx.write(T + 2000, vec![k2]).await.expect_err("duplicate");
    assert!(matches!(err, NsEntriesError::DuplicateId), "{err:?}");
    assert_eq!(fx.rows().await, 1);
    assert_eq!(fx.last().await, T + 1000);
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_052_typed_new_key_with_stored_id_is_duplicate() {
    let k2 = V1EntryDoc {
        id: Some(oid(X)),
        ..sgv(T + 5, 100.0)
    };
    let stored = hit(1, X, Some(T), Some("sgv"));
    assert!(matches!(
        plan_ids(&[k2], vec![], vec![stored]),
        Err(NsEntriesError::DuplicateId)
    ));
    // Inserted earlier in the same request.
    let first = V1EntryDoc {
        id: Some(oid(X)),
        ..sgv(T, 100.0)
    };
    let second = V1EntryDoc {
        id: Some(oid(X)),
        ..sgv(T + 5, 100.0)
    };
    assert!(matches!(
        plan(&[first, second], vec![]),
        Err(NsEntriesError::DuplicateId)
    ));
}

#[tokio::test]
async fn v1_entries_052_typed_new_key_with_stored_string_id_is_duplicate() {
    let fx = fx().await;
    fx.raw([0x01; 16], X_UPPER, 1, Some(T), Some("sgv")).await;
    let typed = V1EntryDoc {
        id: Some(oid(X)),
        ..sgv(T + 5, 100.0)
    };
    let err = fx
        .write(T + 2000, vec![typed])
        .await
        .expect_err("duplicate");
    assert!(matches!(err, NsEntriesError::DuplicateId), "{err:?}");
    assert_eq!(fx.rows().await, 1);
    assert_eq!(fx.last().await, 0);
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_052_typed_new_key_with_stored_string_id_is_duplicate() {
    let typed = V1EntryDoc {
        id: Some(oid(X)),
        ..sgv(T + 5, 100.0)
    };
    let stored = hit(1, X_UPPER, Some(T), Some("sgv"));
    assert!(matches!(
        plan_ids(&[typed], vec![], vec![stored]),
        Err(NsEntriesError::DuplicateId)
    ));
}

#[tokio::test]
async fn v1_entries_052_in_batch_duplicates_merge_into_stored_row() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![d1()]).await;
    let noise = V1EntryDoc {
        noise: Sent::Value(2),
        type_text: Sent::Value(txt("sgv")),
        ..doc(T)
    };
    let written = fx.ok(T + 2000, vec![sgv(T, 101.0), noise]).await;
    assert_eq!(
        summary(&written),
        [
            (D1_ID.to_owned(), false, T + 2000, None),
            (D1_ID.to_owned(), false, T + 2000, None)
        ]
    );
    let row = fx.row(D1_ID).await;
    assert_eq!(row.core.values.sgv_mgdl, Some(num(101.0)));
    assert_eq!(row.core.values.noise, Some(2));
    assert_eq!(fx.last().await, T + 2000);
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_052_in_batch_duplicates_merge_into_stored_row() {
    let stored = hit(1, D1_ID, Some(T), Some("sgv"));
    let p = plan(&[sgv(T, 101.0), sgv(T, 102.0)], vec![stored]).expect("plan");
    assert_eq!(shape(&p), (vec!["patch"], vec![(0, false), (0, false)]));
}

#[tokio::test]
async fn v1_entries_053_in_batch_insert_then_is_valid_false() {
    let fx = fx().await;
    let invalid = V1EntryDoc {
        is_valid: Sent::Value(false),
        type_text: Sent::Value(txt("sgv")),
        ..doc(T)
    };
    fx.ok(T + 1000, vec![sgv(T, 100.0), invalid]).await;
    let row = fx.row("69689e800000000000000001").await;
    assert_eq!(row.core.deleted_at, stamp(T + 1000));
    assert_eq!(row.core.modified_at, stamp(T + 1000));
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_053_in_batch_insert_then_is_valid_false() {
    let invalid = V1EntryDoc {
        is_valid: Sent::Value(false),
        ..sgv(T, 100.0)
    };
    let p = plan(&[sgv(T, 100.0), invalid], vec![]).expect("plan");
    assert!(matches!(
        p.core.as_slice(),
        [EntryWrite::Insert {
            validity: Validity::Deleted,
            ..
        }]
    ));
}

#[tokio::test]
async fn v1_entries_052_null_numeric_field_clears() {
    let fx = fx().await;
    let stored = V1EntryDoc {
        delta: Sent::Value(num(1.5)),
        ..d1()
    };
    fx.ok(T + 1000, vec![stored]).await;
    let null = V1EntryDoc {
        delta: Sent::Null,
        type_text: Sent::Value(txt("sgv")),
        ..doc(T)
    };
    fx.ok(T + 2000, vec![null]).await;
    let row = fx.row(D1_ID).await;
    assert_eq!(row.core.values.delta, None);
    assert_eq!(row.core.values.sgv_mgdl, Some(num(100.0)));
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_052_null_numeric_field_clears() {
    let null = V1EntryDoc {
        delta: Sent::Null,
        type_text: Sent::Value(txt("sgv")),
        ..doc(T)
    };
    let p = plan(&[null], vec![hit(1, D1_ID, Some(T), Some("sgv"))]).expect("plan");
    assert_eq!(shape(&p), (vec!["patch"], vec![(0, false)]));
    let [EntryWrite::Patch { patch, .. }] = p.core.as_slice() else {
        panic!("one core patch: {p:?}")
    };
    assert_eq!(patch.delta, Change::Set(None));
    assert_eq!(patch.sgv_mgdl, Change::Keep);
}

#[tokio::test]
async fn v1_entries_merge_with_null_date_keeps_measured_at() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![d1()]).await;
    let null_date = V1EntryDoc {
        date: Sent::Null,
        ..sgv(T, 101.0)
    };
    fx.ok(T + 2000, vec![null_date]).await;
    let row = fx.row(D1_ID).await;
    assert_eq!(row.core.values.measured_at, at(T));
    assert_eq!(row.core.values.sgv_mgdl, Some(num(101.0)));
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_merge_with_null_date_keeps_measured_at() {
    let null_date = V1EntryDoc {
        date: Sent::Null,
        ..sgv(T, 101.0)
    };
    let p = plan(&[null_date], vec![hit(1, D1_ID, Some(T), Some("sgv"))]).expect("plan");
    let [EntryWrite::Patch { patch, .. }] = p.core.as_slice() else {
        panic!("one patch: {p:?}")
    };
    assert_eq!(patch.measured_at, t1scout_core::entries::Change::Keep);
}

/// KD-21: `[untyped {_id X, sysTime T+5}, typed (T+5, sgv), typed (T, sgv)]` against stored A = (X, T, sgv).
fn rekey_docs() -> Vec<V1EntryDoc> {
    vec![untyped(X, T + 5), sgv(T + 5, 130.0), sgv(T, 140.0)]
}

#[test]
fn v1_entries_052_id_merge_rekeys_within_request() {
    let a = hit(1, X, Some(T), Some("sgv"));
    let p = plan_ids(&rekey_docs(), vec![a.clone()], vec![a]).expect("plan");
    assert_eq!(
        shape(&p),
        (
            vec!["patch", "insert"],
            vec![(0, false), (0, false), (1, true)]
        )
    );
}

#[tokio::test]
async fn v1_entries_052_id_merge_rekeys_within_request_stored() {
    let fx = fx().await;
    let a = V1EntryDoc {
        id: Some(oid(X)),
        ..sgv(T, 100.0)
    };
    fx.ok(T + 1000, vec![a]).await;
    let written = fx.ok(T + 2000, rekey_docs()).await;
    assert_eq!(
        summary(&written),
        [
            (X.to_owned(), false, T + 2000, None),
            (X.to_owned(), false, T + 2000, None),
            (
                "69689e800000000000000001".to_owned(),
                true,
                T + 2001,
                Some(T + 2001)
            ),
        ]
    );
    assert_eq!(fx.rows().await, 2);
    let a = fx.row(X).await;
    assert_eq!(a.ns.sys_time_at, Some(EpochMillis::new(T + 5)));
    assert_eq!(a.ns.type_text.as_deref(), Some("sgv"));
    assert_eq!(a.core.values.sgv_mgdl, Some(num(130.0)));
    assert_eq!(a.core.modified_at, stamp(T + 2000));
    let new = fx.row("69689e800000000000000001").await;
    assert_eq!(new.ns.sys_time_at, Some(EpochMillis::new(T)));
    assert_eq!(new.ns.type_text.as_deref(), Some("sgv"));
    assert_eq!(new.core.values.sgv_mgdl, Some(num(140.0)));
    fx.db.close().await;
}

/// KD-21: an untyped `_id` merge with neither date nor dateString re-keys the stored row to now; a later typed
/// document with the old `(sysTime, type)` key is inserted.
fn untyped_id_merge_without_dates_docs(now: i64) -> Vec<V1EntryDoc> {
    vec![untyped_without_dates(X, now), sgv(T, 140.0)]
}

#[tokio::test]
async fn v1_entries_052_untyped_id_merge_without_dates() {
    let fx = fx().await;
    let stored = V1EntryDoc {
        id: Some(oid(X)),
        ..sgv(T, 100.0)
    };
    fx.ok(T + 1000, vec![stored]).await;
    let now = T + 2000;
    let written = fx
        .write(now, untyped_id_merge_without_dates_docs(now))
        .await
        .expect("merge without dates");
    assert_eq!(
        summary(&written),
        [
            (X.to_owned(), false, now, None),
            (
                "69689e800000000000000001".to_owned(),
                true,
                now + 1,
                Some(now + 1)
            ),
        ]
    );
    assert_eq!(fx.rows().await, 2);
    let row = fx.row(X).await;
    assert_eq!(row.core.values.measured_at, at(T));
    assert_eq!(row.ns.sys_time_at, Some(EpochMillis::new(now)));
    assert_eq!(row.ns.type_text.as_deref(), Some("sgv"));
    let inserted = fx.row("69689e800000000000000001").await;
    assert_eq!(inserted.ns.sys_time_at, Some(EpochMillis::new(T)));
    assert_eq!(inserted.ns.type_text.as_deref(), Some("sgv"));
    assert_eq!(inserted.core.values.sgv_mgdl, Some(num(140.0)));
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_052_untyped_id_merge_without_dates() {
    let now = T + 2000;
    let stored = hit(1, X, Some(T), Some("sgv"));
    let p = plan_ids(
        &untyped_id_merge_without_dates_docs(now),
        vec![stored.clone()],
        vec![stored],
    )
    .expect("merge without dates");
    assert_eq!(
        shape(&p),
        (vec!["patch", "insert"], vec![(0, false), (1, true)])
    );
    let [EntryWrite::Patch { patch, .. }, EntryWrite::Insert { .. }] = p.core.as_slice() else {
        panic!("patch then insert: {p:?}")
    };
    assert_eq!(patch.measured_at, Change::Keep);
    let [NsWrite::Patch { patch, .. }, NsWrite::Insert { .. }] = p.ns.as_slice() else {
        panic!("ns patch then insert: {p:?}")
    };
    assert_eq!(patch.sys_time_at, Change::Set(Some(at(now))));
}

#[tokio::test]
async fn v1_entries_052_untyped_id_merge_type_null_and_empty() {
    let fx = fx().await;
    let a = V1EntryDoc {
        id: Some(oid(X)),
        ..sgv(T, 100.0)
    };
    fx.ok(T + 1000, vec![a]).await;
    let null = V1EntryDoc {
        type_text: Sent::Null,
        ..untyped(X, T)
    };
    fx.ok(T + 2000, vec![null]).await;
    let row = fx.row(X).await;
    assert_eq!((row.core.values.kind, row.ns.type_text), (None, None));
    let empty = V1EntryDoc {
        type_text: Sent::Value(txt("")),
        ..untyped(X, T)
    };
    fx.ok(T + 3000, vec![empty]).await;
    let row = fx.row(X).await;
    assert_eq!(
        (row.core.values.kind, row.ns.type_text.as_deref()),
        (Some(EntryKind::Other), Some(""))
    );
    assert_eq!(fx.rows().await, 1);
    fx.db.close().await;
}

#[tokio::test]
async fn v1_entries_merge_direction_pair() {
    let fx = fx().await;
    let dir = |d: Sent<BoundedText<1024>>| V1EntryDoc {
        direction: d,
        ..sgv(T, 100.0)
    };
    let read = || async {
        let row = fx.row("69689e800000000000000001").await;
        (row.core.values.direction, row.ns.direction_text)
    };
    fx.ok(T + 1000, vec![dir(Sent::Value(txt("up")))]).await;
    assert_eq!(
        read().await,
        (Some(Direction::Other), Some("up".to_owned()))
    );
    fx.ok(T + 2000, vec![dir(Sent::Value(txt("Flat")))]).await;
    assert_eq!(read().await, (Some(Direction::Flat), None));
    fx.ok(T + 3000, vec![dir(Sent::Value(txt("up")))]).await;
    assert_eq!(
        read().await,
        (Some(Direction::Other), Some("up".to_owned()))
    );
    fx.ok(T + 4000, vec![dir(Sent::Absent)]).await;
    assert_eq!(
        read().await,
        (Some(Direction::Other), Some("up".to_owned()))
    );
    fx.ok(T + 5000, vec![dir(Sent::Null)]).await;
    assert_eq!(read().await, (None, None));
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_merge_direction_pair() {
    use t1scout_core::entries::Change;
    let pair = |sent: Sent<BoundedText<1024>>| {
        let (mut d, mut t) = (Change::Keep, Change::Keep);
        plan::apply_direction(&sent, &mut d, &mut t);
        (d, t.map(|t| t.map(|t| t.as_str().to_owned())))
    };
    assert_eq!(
        pair(Sent::Value(txt("Flat"))),
        (Change::Set(Some(Direction::Flat)), Change::Set(None))
    );
    assert_eq!(
        pair(Sent::Value(txt("up"))),
        (
            Change::Set(Some(Direction::Other)),
            Change::Set(Some("up".to_owned()))
        )
    );
    assert_eq!(pair(Sent::Null), (Change::Set(None), Change::Set(None)));
    assert_eq!(pair(Sent::Absent), (Change::Keep, Change::Keep));
}

#[tokio::test]
async fn v1_entries_052_untyped_object_id_matches_stored_string_id() {
    let fx = fx().await;
    fx.raw([0x01; 16], X_UPPER, 1, Some(T), Some("sgv")).await;
    let merge = V1EntryDoc {
        sgv: Sent::Value(num(120.0)),
        ..untyped(X, T)
    };
    let written = fx.ok(T + 2000, vec![merge]).await;
    assert_eq!(
        summary(&written),
        [(X_UPPER.to_owned(), false, T + 2000, None)]
    );
    assert_eq!(fx.rows().await, 1);
    let row = fx.row(X).await;
    assert_eq!(row.core.values.sgv_mgdl, Some(num(120.0)));
    assert_eq!(row.ns.type_text.as_deref(), Some("sgv"));
    assert!(!row.ns.object_id);
    fx.db.close().await;
}

#[test]
fn plan_v1_entries_052_untyped_object_id_matches_stored_string_id() {
    let stored = hit(1, X_UPPER, Some(T), Some("sgv"));
    let p = plan_ids(&[untyped(X, T)], vec![], vec![stored]).expect("plan");
    assert_eq!(shape(&p), (vec!["patch"], vec![(0, false)]));
    assert_eq!(p.ns_ids, [X_UPPER]);
}

// ---- answer ----

fn r1_docs() -> Vec<V1EntryDoc> {
    vec![
        V1EntryDoc {
            direction: Sent::Null,
            extra: extra(json!({"z": 1})),
            ..sgv(T + 60_000, 100.0)
        },
        sgv(T, 101.0),
    ]
}

#[tokio::test]
async fn write_v1_returns_posted_docs_with_server_fields() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![d1()]).await;
    let written = fx.ok(T + 2000, r1_docs()).await;
    let posted: Vec<V1EntryDoc> = written
        .into_iter()
        .map(|w| {
            assert_eq!(w.server_created_at, w.created.then_some(w.modified_at));
            w.doc
        })
        .collect();
    assert_eq!(posted, r1_docs());
    assert_eq!(posted[0].direction, Sent::Null);
    assert_eq!(posted[0].extra.as_text(), Some(r#"{"z":1}"#));
    fx.db.close().await;
}

// ---- unknown fields ----

fn parsed_extra(body: &str) -> Extra {
    let Value::Object(map) = parse_body(body.as_bytes()).expect("parse") else {
        panic!("object")
    };
    Extra::check(map, "", &mut ExtraBudget::new(&EXTRA_LIMITS)).expect("caps")
}

const U1_BODY: &str =
    r#"{"xDrip":{"b":1,"a":[1.7976931348623157e308,9007199254740993,null,"<b>x"]},"z":"é"}"#;

#[tokio::test]
async fn unknown_fields_round_trip() {
    let fx = fx().await;
    let with = V1EntryDoc {
        extra: parsed_extra(U1_BODY),
        ..sgv(T, 100.0)
    };
    fx.ok(T + 1000, vec![with]).await;
    let text = fx
        .row("69689e800000000000000001")
        .await
        .ns
        .extra
        .expect("extra");
    let back: Value = serde_json::from_str(&text).expect("json");
    assert_eq!(back, parse_body(U1_BODY.as_bytes()).expect("parse"));
    let keys: Vec<&String> = back.as_object().expect("object").keys().collect();
    assert_eq!(keys, ["xDrip", "z"]);
    let nested: Vec<&String> = back["xDrip"].as_object().expect("object").keys().collect();
    assert_eq!(nested, ["b", "a"]);
    assert_eq!(back["xDrip"]["a"][0].as_f64(), Some(f64::MAX));
    assert_eq!(back["xDrip"]["a"][1].as_u64(), Some(9_007_199_254_740_993));
    fx.db.close().await;
}

#[tokio::test]
async fn in_batch_unknown_fields_fold_into_new_row() {
    let fx = fx().await;
    let first = V1EntryDoc {
        extra: extra(json!({"a": 1, "b": {"x": 1}})),
        ..sgv(T, 100.0)
    };
    let second = V1EntryDoc {
        extra: extra(json!({"b": {"y": 2}, "c": 3})),
        ..sgv(T, 101.0)
    };
    fx.ok(T + 1000, vec![first, second]).await;
    let text = fx
        .row("69689e800000000000000001")
        .await
        .ns
        .extra
        .expect("extra");
    assert_eq!(text, r#"{"a":1,"b":{"y":2},"c":3}"#);
    fx.db.close().await;
}

/// Stores `stored` under D1's key, then merges `incoming` into it.
async fn merge_extra(
    fx: &Fx,
    stored: Value,
    incoming: Value,
) -> Result<Vec<WrittenEntry>, NsEntriesError> {
    let first = V1EntryDoc {
        extra: extra(stored),
        ..d1()
    };
    fx.ok(T + 1000, vec![first]).await;
    let second = V1EntryDoc {
        extra: extra(incoming),
        ..sgv(T, 101.0)
    };
    fx.write(T + 2000, vec![second]).await
}

#[tokio::test]
async fn merge_sets_top_level_keys_shallowly() {
    let fx = fx().await;
    merge_extra(
        &fx,
        json!({"a":1,"b":{"x":1},"c":3}),
        json!({"b":{"y":2},"d":null}),
    )
    .await
    .expect("merge");
    let text = fx.row(D1_ID).await.ns.extra.expect("extra");
    assert_eq!(text, r#"{"a":1,"b":{"y":2},"c":3,"d":null}"#);
    fx.db.close().await;
}

#[tokio::test]
async fn merge_without_unknown_fields_keeps_stored_bytes() {
    let fx = fx().await;
    let first = V1EntryDoc {
        extra: parsed_extra(U1_BODY),
        ..d1()
    };
    fx.ok(T + 1000, vec![first]).await;
    let before = fx.extra_bytes().await;
    fx.ok(T + 2000, vec![sgv(T, 101.0)]).await;
    assert_eq!(fx.extra_bytes().await, before);
    fx.db.close().await;
}

async fn assert_unchanged_after_failed_merge(fx: &Fx, before: (NsEntry, i64)) {
    assert_eq!(fx.row(D1_ID).await, before.0);
    assert_eq!(fx.last().await, before.1);
}

#[tokio::test]
async fn merged_extra_over_level_cap_fails() {
    let fx = fx().await;
    let first = V1EntryDoc {
        extra: extra(json!({"a": "x".repeat(100 * 1024)})),
        ..d1()
    };
    fx.ok(T + 1000, vec![first]).await;
    let before = (fx.row(D1_ID).await, fx.last().await);
    let second = V1EntryDoc {
        extra: extra(json!({"b": "y".repeat(40 * 1024)})),
        ..sgv(T, 101.0)
    };
    let err = fx
        .write(T + 2000, vec![second])
        .await
        .expect_err("over the cap");
    assert!(
        matches!(&err, NsEntriesError::Extra { doc: 0, err: ExtraError::LevelTooLarge { level, max: 131_072 } } if level == "the document"),
        "{err:?}"
    );
    assert_unchanged_after_failed_merge(&fx, before).await;
    fx.db.close().await;
}

#[tokio::test]
async fn merged_extra_over_key_cap_fails() {
    let fx = fx().await;
    let stored: Map<String, Value> = (0..200).map(|i| (format!("s{i}"), json!(i))).collect();
    let incoming: Map<String, Value> = (0..57).map(|i| (format!("n{i}"), json!(i))).collect();
    let err = merge_extra(&fx, Value::Object(stored), Value::Object(incoming))
        .await
        .expect_err("over the key cap");
    assert!(
        matches!(&err, NsEntriesError::Extra { doc: 0, err: ExtraError::TooManyKeys { level, max: 256 } } if level == "the document"),
        "{err:?}"
    );
    fx.db.close().await;
}

#[tokio::test]
async fn merge_reads_stored_extra_only_when_incoming_has_extra() {
    let fx = fx().await;
    let big = "x".repeat(100 * 1024);
    let docs = |n: Option<i64>| -> Vec<V1EntryDoc> {
        (0..20_i64)
            .map(|i| V1EntryDoc {
                extra: match n {
                    None => extra(json!({"big": big})),
                    Some(k) if i < k => extra(json!({"n": 1})),
                    Some(_) => extra(json!({})),
                },
                ..sgv(T + i, 100.0)
            })
            .collect()
    };
    fx.ok(T + 1000, docs(None)).await;
    let before = fx.extra_bytes().await;
    fx.ok(T + 2000, docs(Some(0))).await;
    assert_eq!(fx.extra_bytes().await, before);
    fx.ok(T + 3000, docs(Some(5))).await;
    let gained = fx
        .scalar("SELECT count(*) FROM ns_entries WHERE extra ->> '$.n' = 1 AND length(extra ->> '$.big') = 102400")
        .await;
    assert_eq!(gained, 5);
    let after = fx.extra_bytes().await;
    let same = before.iter().zip(&after).filter(|(b, a)| b == a).count();
    assert_eq!(same, 15);
    fx.db.close().await;
}

fn merge(stored_len: usize, incoming_len: usize) -> ExtraMerge {
    ExtraMerge {
        entry_id: CoreId::from_bytes([0; 16]),
        stored_len,
        incoming: Incoming::Folded(String::new()),
        incoming_len,
        doc: 0,
    }
}

#[test]
fn extra_groups_respect_byte_bound() {
    const B: usize = EXTRA_GROUP_BYTES;
    // Deterministic pseudo-random weights, including single merges over the bound.
    let mut seed = 0x2545_f491_u64;
    let mut next = |max: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % max
    };
    let mut merges: Vec<ExtraMerge> = (0..2_000)
        .map(|_| merge(next(B / 64), next(128 * 1024)))
        .collect();
    merges.push(merge(B + 1, 0));
    merges.extend((0..100).map(|_| merge(next(B / 8), 0)));
    merges.push(merge(10, B));
    // Tiny stored, large incoming: the incoming bytes alone split the groups.
    merges.extend((0..1_000).map(|_| merge(1, 128 * 1024)));
    let groups = extra_groups(&merges, B);
    let mut covered = 0;
    for group in &groups {
        assert_eq!(group.start, covered, "groups are consecutive and in order");
        covered = group.end;
        let weight: usize = merges[group.clone()]
            .iter()
            .map(|m| m.stored_len + m.incoming_len)
            .sum();
        assert!(weight <= B || group.len() == 1, "{group:?} weighs {weight}");
    }
    assert_eq!(covered, merges.len(), "every merge in exactly one group");
    let tail = groups
        .iter()
        .filter(|g| g.start >= merges.len() - 1_000)
        .count();
    assert!(
        tail >= 7,
        "1 000 × 128 KiB incoming needs at least 7 groups of 16 MiB, got {tail}"
    );
}

// ---- srvModified / srvCreated ----

#[tokio::test]
async fn insert_sets_both_stamps() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![d1()]).await;
    let row = fx.row(D1_ID).await;
    assert_eq!(
        (row.core.modified_at, row.core.server_created_at),
        (stamp(T + 1000), stamp(T + 1000))
    );
    fx.db.close().await;
}

#[tokio::test]
async fn identical_merge_still_moves_modified_at() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![d1()]).await;
    let before = fx.row(D1_ID).await;
    fx.ok(T + 2000, vec![d1()]).await;
    let after = fx.row(D1_ID).await;
    assert_eq!(after.core.modified_at, stamp(T + 2000));
    assert_eq!(after.core.server_created_at, stamp(T + 1000));
    assert_eq!(
        (after.core.values, after.ns),
        (before.core.values, before.ns)
    );
    fx.db.close().await;
}

#[tokio::test]
async fn stamps_increase_under_backwards_wall_clock() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![d1()]).await;
    // Same sysTime and type as D1: v1-entries-052 merges; v1-entries-055 sends srvCreated only on insert.
    let written = fx.ok(T - 60_000, vec![sgv(T, 101.0)]).await;
    assert_eq!(written.len(), 1);
    assert!(!written[0].created);
    assert_eq!(written[0].modified_at, EpochMillis::new(T + 1001));
    assert_eq!(written[0].server_created_at, None);
    let row = fx.row(D1_ID).await;
    assert_eq!(row.core.modified_at, stamp(T + 1001));
    assert_eq!(row.core.server_created_at, stamp(T + 1000));
    assert_eq!(row.core.deleted_at, None);
    fx.db.close().await;
}

#[tokio::test]
async fn merge_into_import_keeps_absent_srv_created() {
    let fx = fx().await;
    fx.raw([0x01; 16], "imported", 1, Some(T), Some("sgv"))
        .await;
    fx.ok(T + 2000, vec![sgv(T, 101.0)]).await;
    let row = fx.row("imported").await;
    assert_eq!(
        (row.core.modified_at, row.core.server_created_at),
        (stamp(T + 2000), None)
    );
    fx.db.close().await;
}

// ---- volume and concurrency ----

#[tokio::test]
async fn write_v1_5000_fresh_then_retry() {
    let fx = fx().await;
    let batch = |base: f64| -> Vec<V1EntryDoc> {
        (0..5_000_i64)
            .map(|i| V1EntryDoc {
                noise: Sent::Value(1),
                device: Sent::Value(txt("synthetic-cgm")),
                ..sgv(T + i * 60_000, base + (i % 50) as f64)
            })
            .collect()
    };
    let started = std::time::Instant::now();
    let fresh = fx.ok(T + 1000, batch(100.0)).await;
    let fresh_time = started.elapsed();
    assert!(fresh.iter().all(|w| w.created));
    assert_eq!(fx.rows().await, 5_000);
    let started = std::time::Instant::now();
    let retry = fx.ok(T + 2000, batch(150.0)).await;
    let retry_time = started.elapsed();
    eprintln!("B1 write_v1 5 000 entries: fresh {fresh_time:?}, retry (all merges) {retry_time:?}");
    assert_eq!(fx.rows().await, 5_000);
    assert!(retry.iter().all(|w| !w.created));
    assert!(
        retry
            .windows(2)
            .all(|w| w[0].modified_at < w[1].modified_at)
    );
    let stored_sum: f64 = sqlx::query_scalar("SELECT sum(sgv_mgdl) FROM entries")
        .fetch_one(fx.pool())
        .await
        .expect("sum");
    let posted_sum: f64 = (0..5_000).map(|i| 150.0 + f64::from(i % 50)).sum();
    assert_eq!(stored_sum, posted_sum);
    fx.db.close().await;
}

/// Times the v1 write path under `synchronous = NORMAL` and `FULL` (ADR 0006, durability amendment): single
/// uploads, a one-year import in 5 000- and 100-entry requests with its slowest request (the writer-lock hold),
/// and an upload during a 5 000-entry request. Put `TMPDIR` on the disk under test: on tmpfs fsync does
/// nothing and both settings look the same.
///
/// `TMPDIR=~/bench-tmp cargo test --release -p t1scout-nightscout synchronous_normal_vs_full -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "benchmark: release build, TMPDIR on the disk under test"]
async fn synchronous_normal_vs_full() {
    use sqlx::sqlite::SqliteSynchronous;
    use std::time::{Duration, Instant};
    use t1scout_core::db;

    const STEP_MS: i64 = 300_000;
    const YEAR: i64 = 105_000;

    async fn open(mode: SqliteSynchronous) -> (tempfile::TempDir, EntriesStore, SqlitePool) {
        let dir = tempfile::TempDir::new().expect("temp dir");
        let options =
            db::sqlite_connect_options(&dir.path().join("bench.sqlite")).synchronous(mode);
        let pool = db::sqlite_pool_options()
            .connect_with(options)
            .await
            .expect("open");
        for path in test_db::migration_files() {
            test_db::apply_sql_file(&pool, &path).await;
        }
        let store = EntriesStore::new(
            pool.clone(),
            Clock::fixed(EpochMillis::new(T + 2 * YEAR * STEP_MS)),
            Arc::new(DriftWarner::new()),
            IdSource::sequence(T as u64, 1),
            NsIdSource::sequence(1_768_464_000, 1),
            ChangeFeed::new(),
        );
        (dir, store, pool)
    }
    async fn rows(pool: &SqlitePool) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM entries")
            .fetch_one(pool)
            .await
            .expect("count")
    }
    fn entries(range: std::ops::Range<i64>) -> Vec<V1EntryDoc> {
        range
            .map(|i| sgv(T + i * STEP_MS, 100.0 + (i % 50) as f64))
            .collect()
    }
    let ctx = t1scout_core::audit::test_audit_context;
    let tmp = std::env::temp_dir();
    let tmp = tmp.display();

    for round in 1..=2 {
        for (name, mode) in [
            ("NORMAL", SqliteSynchronous::Normal),
            ("FULL", SqliteSynchronous::Full),
        ] {
            let (dir, store, pool) = open(mode).await;
            let mut times = Vec::with_capacity(300);
            let started = Instant::now();
            for i in 0..300 {
                let docs = entries(i..i + 1);
                let t = Instant::now();
                store.write_v1(ctx(), docs).await.expect("upload");
                times.push(t.elapsed());
            }
            let per_minute = 300.0 * 60.0 / started.elapsed().as_secs_f64();
            times.sort();
            assert_eq!(rows(&pool).await, 300);
            println!(
                "{name} round {round} [{tmp}] single upload: median {:?}, p95 {:?}, {per_minute:.0} uploads/min",
                times[times.len() / 2],
                times[times.len() * 95 / 100],
            );
            pool.close().await;
            drop(dir);

            for per_request in [5_000_i64, 100] {
                let (dir, store, pool) = open(mode).await;
                let mut slowest = Duration::ZERO;
                let started = Instant::now();
                for first in (0..YEAR).step_by(usize::try_from(per_request).expect("positive")) {
                    let docs = entries(first..first + per_request);
                    let t = Instant::now();
                    store.write_v1(ctx(), docs).await.expect("import");
                    slowest = slowest.max(t.elapsed());
                }
                let total = started.elapsed();
                assert_eq!(rows(&pool).await, YEAR);
                println!(
                    "{name} round {round} [{tmp}] import {YEAR} in requests of {per_request}: {total:?}, {:.0} entries/s, slowest request {slowest:?}",
                    YEAR as f64 / total.as_secs_f64(),
                );

                if per_request == 5_000 {
                    let batch_store = store.clone();
                    let batch = entries(YEAR..YEAR + 5_000);
                    let batch_task = tokio::spawn(async move {
                        let t = Instant::now();
                        batch_store.write_v1(ctx(), batch).await.expect("batch");
                        t.elapsed()
                    });
                    // Let the batch take the writer lock first. The batch request still builds its response
                    // after COMMIT, so the upload can return before it: compare the two times, not the order.
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    let docs = entries(YEAR + 5_000..YEAR + 5_001);
                    let t = Instant::now();
                    store
                        .write_v1(ctx(), docs)
                        .await
                        .expect("upload during import");
                    let waited = t.elapsed();
                    let batch_took = batch_task.await.expect("batch task");
                    assert_eq!(rows(&pool).await, YEAR + 5_001);
                    println!(
                        "{name} round {round} [{tmp}] upload started 5 ms into a 5000-entry request: upload {waited:?}, the 5000-entry request {batch_took:?}",
                    );
                }
                pool.close().await;
                drop(dir);
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_writes_of_one_key_make_one_row() {
    let fx = fx().await;
    let (a, b) = tokio::join!(
        fx.store.write_v1(
            t1scout_core::audit::test_audit_context(),
            vec![sgv(T, 110.0)]
        ),
        fx.store.write_v1(
            t1scout_core::audit::test_audit_context(),
            vec![sgv(T, 120.0)]
        )
    );
    let (a, b) = (a.expect("a"), b.expect("b"));
    assert_eq!(fx.rows().await, 1);
    assert_ne!(a[0].modified_at, b[0].modified_at);
    let later = if a[0].modified_at > b[0].modified_at {
        110.0
    } else {
        120.0
    };
    let row = fx.row("69689e800000000000000001").await;
    assert_eq!(row.core.values.sgv_mgdl, Some(num(later)));
    fx.db.close().await;
}

/// The statement cache size once every earlier statement on `conn` has finished.
///
/// sqlx-sqlite 0.9 updates the count on its worker thread only after it has sent the results back, so a read right
/// after a query can miss that query's statement. The worker handles commands in order and a ping only replies, so
/// once the ping returns, every earlier update is done.
async fn settled_cache_size(conn: &mut sqlx::SqliteConnection) -> usize {
    conn.ping().await.expect("ping");
    conn.cached_statements_size()
}

/// A full batch chunk stays in the statement cache, a partial one doesn't; both write every row.
#[tokio::test]
async fn ns_full_and_partial_chunks_write_and_only_full_ones_stay_cached() {
    let fx = fx().await;
    let n = sql::patch_rows_per_chunk() + 1;
    assert!(n > sql::insert_rows_per_chunk() && n < 2 * sql::insert_rows_per_chunk());
    let docs: Vec<V1EntryDoc> = (0..n)
        .map(|i| sgv(T + i64::try_from(i).expect("small") * 60_000, 100.0))
        .collect();
    let p = plan(&docs, vec![]).expect("plan");
    let mut tx = WriteTx::begin_for_tests(fx.pool(), ChangeFeed::new())
        .await
        .expect("begin");
    t1scout_core::entries::write(&mut tx, EpochMillis::new(T), &DriftWarner::new(), &p.core)
        .await
        .expect("core rows");

    // One full insert chunk and one partial: one statement more in the cache.
    let cached = settled_cache_size(&mut tx).await;
    sql::insert_rows(&mut tx, &p.ns, &docs)
        .await
        .expect("insert");
    assert_eq!(settled_cache_size(&mut tx).await, cached + 1);
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM ns_entries WHERE type_text = 'sgv'")
        .fetch_one(&mut *tx)
        .await
        .expect("count");
    assert_eq!(stored, i64::try_from(n).expect("small"));

    // One full patch chunk and one partial: one statement more in the cache.
    let patches: Vec<NsWrite> = p
        .core
        .iter()
        .map(|w| NsWrite::Patch {
            entry_id: match w {
                EntryWrite::Insert { id, .. }
                | EntryWrite::Patch { id, .. }
                | EntryWrite::Replace { id, .. } => *id,
            },
            patch: NsPatch {
                app: t1scout_core::entries::Change::Set(Some(txt("synthetic-app"))),
                ..NsPatch::default()
            },
        })
        .collect();
    let cached = settled_cache_size(&mut tx).await;
    sql::patch_rows(&mut tx, &patches).await.expect("patch");
    assert_eq!(settled_cache_size(&mut tx).await, cached + 1);
    let patched: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM ns_entries WHERE app = 'synthetic-app' AND type_text = 'sgv'",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("count");
    assert_eq!(patched, i64::try_from(n).expect("small"));
    tx.rollback().await.expect("rollback");
    fx.db.close().await;
}

/// The `extra` update of merged rows: a full chunk stays cached, a partial one doesn't; both write every row.
#[tokio::test]
async fn extra_full_and_partial_chunks_write_and_only_full_ones_stay_cached() {
    let fx = fx().await;
    let n = sql::EXTRA_ROWS_PER_CHUNK + 1;
    let docs: Vec<V1EntryDoc> = (0..n)
        .map(|i| sgv(T + i64::try_from(i).expect("small") * 60_000, 100.0))
        .collect();
    let p = plan(&docs, vec![]).expect("plan");
    let mut tx = WriteTx::begin_for_tests(fx.pool(), ChangeFeed::new())
        .await
        .expect("begin");
    t1scout_core::entries::write(&mut tx, EpochMillis::new(T), &DriftWarner::new(), &p.core)
        .await
        .expect("core rows");
    sql::insert_rows(&mut tx, &p.ns, &docs)
        .await
        .expect("insert");
    let merged: Vec<(CoreId, String)> = p
        .core
        .iter()
        .map(|w| match w {
            EntryWrite::Insert { id, .. }
            | EntryWrite::Patch { id, .. }
            | EntryWrite::Replace { id, .. } => (*id, r#"{"n":1}"#.to_owned()),
        })
        .collect();

    // One full chunk and one partial: one statement more in the cache.
    let cached = settled_cache_size(&mut tx).await;
    sql::update_extra(&mut tx, &merged).await.expect("update");
    assert_eq!(settled_cache_size(&mut tx).await, cached + 1);
    let updated: i64 =
        sqlx::query_scalar("SELECT count(*) FROM ns_entries WHERE extra ->> '$.n' = 1")
            .fetch_one(&mut *tx)
            .await
            .expect("count");
    assert_eq!(updated, i64::try_from(n).expect("small"));
    tx.rollback().await.expect("rollback");
    fx.db.close().await;
}

// ---- ids, schema, plans, transactions ----

#[test]
fn ns_write_chunks_stay_below_bind_limit() {
    assert_eq!(
        (sql::insert_binds_per_row(), sql::insert_rows_per_chunk()),
        (16, 512)
    );
    assert_eq!(
        (sql::patch_binds_per_row(), sql::patch_rows_per_chunk()),
        (14, 585)
    );
    assert_eq!(sql::EXTRA_ROWS_PER_CHUNK, 4_096);
    assert!(
        sql::insert_binds_per_row() * sql::insert_rows_per_chunk() <= WRITE_BINDS_PER_STATEMENT
    );
    assert!(sql::patch_binds_per_row() * sql::patch_rows_per_chunk() <= WRITE_BINDS_PER_STATEMENT);
    const { assert!(sql::EXTRA_BINDS_PER_ROW * sql::EXTRA_ROWS_PER_CHUNK <= WRITE_BINDS_PER_STATEMENT) };
}

#[tokio::test]
async fn lookup_key_matches_sql() {
    let fx = fx().await;
    let uuid = "0f8fad5b-d9cb-493f-a7b1-1f6c1e5f0b5a";
    let with_nul = "65A4F0000000000000000001\u{0}XYZ";
    let inner_nul = "65A4F00000\u{0}AB00000000000";
    for (id, i) in [
        X_UPPER,
        X,
        &"z".repeat(24),
        uuid,
        &X[..23],
        with_nul,
        inner_nul,
    ]
    .into_iter()
    .zip(1_u8..)
    {
        fx.raw([i; 16], id, 1, None, None).await;
        let sql_key: String =
            sqlx::query_scalar("SELECT ns_id_match FROM ns_entries WHERE ns_id = ?1")
                .bind(id)
                .fetch_one(fx.pool())
                .await
                .expect("row");
        assert_eq!(crate::ids::ns_id_lookup_key(id), sql_key, "{id}");
        sqlx::query("DELETE FROM entries")
            .execute(fx.pool())
            .await
            .expect("clear");
    }
    fx.db.close().await;
}

#[tokio::test]
async fn get_by_ns_id_round_trips_id_with_nul() {
    let fx = fx().await;
    let id = "65A4F0000000000000000001\u{0}XYZ";
    assert!(NsId::text(id.to_owned()).is_ok());
    fx.raw([1; 16], id, 1, None, None).await;
    assert_eq!(fx.row(id).await.ns.ns_id, id);
    fx.db.close().await;
}

#[test]
fn doc_instant_bounds_match_jiff_timestamp() {
    assert_eq!(jiff::Timestamp::MIN.as_millisecond(), DocInstant::MIN);
    assert_eq!(jiff::Timestamp::MAX.as_millisecond(), DocInstant::MAX);
}

#[tokio::test]
async fn object_id_and_hex_string_collide() {
    let fx = fx().await;
    fx.raw([1; 16], X, 0, None, None).await;
    sqlx::query("INSERT INTO entries (id, measured_at) VALUES (?1, 0)")
        .bind([2_u8; 16].to_vec())
        .execute(fx.pool())
        .await
        .expect("core row");
    for (ns_id, kind) in [(X_UPPER, 1), (X_UPPER, 0)] {
        sqlx::query("INSERT INTO ns_entries (entry_id, ns_id, id_kind) VALUES (?1, ?2, ?3)")
            .bind([2_u8; 16].to_vec())
            .bind(ns_id)
            .bind(kind)
            .execute(fx.pool())
            .await
            .expect_err("unique lookup key, or lowercase-hex CHECK for id_kind 0");
    }
    sqlx::query("INSERT INTO ns_entries (entry_id, ns_id, id_kind) VALUES (?1, ?2, 0)")
        .bind([2_u8; 16].to_vec())
        .bind("65A4F0000000000000000009")
        .execute(fx.pool())
        .await
        .expect_err("id_kind 0 must be lowercase hex");
    fx.db.close().await;
}

#[tokio::test]
async fn ns_insert_failure_rolls_back_core_rows_and_tick() {
    let fx = fx().await;
    fx.raw([0x01; 16], "69689e800000000000000002", 0, None, None)
        .await;
    let err = fx
        .write(T + 1000, vec![sgv(T, 100.0), sgv(T + 5, 101.0)])
        .await
        .expect_err("generated id collides");
    assert!(matches!(err, NsEntriesError::Db(_)), "{err:?}");
    assert_eq!(fx.rows().await, 1);
    assert_eq!(fx.last().await, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn get_by_ns_id_either_case() {
    let fx = fx().await;
    let with_id = V1EntryDoc {
        id: Some(oid(X)),
        ..sgv(T, 100.0)
    };
    fx.ok(T + 1000, vec![with_id]).await;
    assert_eq!(fx.row(X_UPPER).await, fx.row(X).await);
    assert!(
        fx.store
            .get_by_ns_id("65a4f0000000000000000002")
            .await
            .expect("get")
            .is_none()
    );
    sqlx::query("UPDATE entries SET deleted_at = ?1")
        .bind(T + 1500)
        .execute(fx.pool())
        .await
        .expect("soft delete");
    assert_eq!(fx.row(X).await.core.deleted_at, stamp(T + 1500));
    fx.db.close().await;
}

async fn query_plan(pool: &SqlitePool, sql: impl AsRef<str>, binds: usize) -> String {
    let sql = sql.as_ref();
    let mut query = sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")));
    for _ in 0..binds {
        query = query.bind(Option::<i64>::None);
    }
    let rows = query.fetch_all(pool).await.expect("EXPLAIN QUERY PLAN");
    let details: Vec<String> = rows
        .iter()
        .map(|row| sqlx::Row::get(row, "detail"))
        .collect();
    details.join("\n")
}

fn dummy_id(i: usize) -> CoreId {
    let mut bytes = [0_u8; 16];
    bytes[8..].copy_from_slice(&u64::try_from(i).expect("small").to_be_bytes());
    CoreId::from_bytes(bytes)
}

fn assert_pk_search(plan: &str) {
    let search = plan.lines().any(|line| {
        line.starts_with("SEARCH ns_entries USING ")
            && line.ends_with("sqlite_autoindex_ns_entries_1 (entry_id=?)")
    });
    assert!(search, "{plan}");
    assert!(
        !plan.lines().any(|line| line.starts_with("SCAN ns_entries")),
        "{plan}"
    );
}

async fn populate_ns_entries(pool: &SqlitePool, n: i64) {
    sqlx::query(
        "INSERT INTO entries (id, measured_at, modified_at, server_created_at, kind, sgv_mgdl, device)
         WITH RECURSIVE seq(i) AS (
           SELECT 0
           UNION ALL
           SELECT i + 1 FROM seq WHERE i + 1 < ?1
         )
         SELECT unhex(printf('%032x', i)), ?2, ?2, ?2, 'sgv', 100.0, 'synthetic-cgm' FROM seq",
    )
    .bind(n)
    .bind(T)
    .execute(pool)
    .await
    .expect("populate entries");
    sqlx::query(
        "INSERT INTO ns_entries (entry_id, ns_id, id_kind, type_text, sys_time_at, app)
         SELECT id, lower(hex(id)), 1, 'sgv', measured_at, 'synthetic-app' FROM entries",
    )
    .execute(pool)
    .await
    .expect("populate ns_entries");
}

async fn plan_ns_patch_chunk(pool: &SqlitePool, rows: usize) -> String {
    let ids: Vec<CoreId> = (0..rows).map(dummy_id).collect();
    let patch = NsPatch {
        app: Change::Set(Some(txt("patched-app"))),
        ..NsPatch::default()
    };
    let chunk: Vec<_> = ids.iter().map(|id| (id, &patch)).collect();
    let query = sql::patch_query(&chunk);
    query_plan(pool, query.sql(), rows * sql::patch_binds_per_row()).await
}

async fn plan_extra_chunk(pool: &SqlitePool, rows: usize) -> String {
    let chunk: Vec<(CoreId, String)> = (0..rows)
        .map(|i| (dummy_id(i), r#"{"n":1}"#.to_owned()))
        .collect();
    let query = sql::extra_update_query(&chunk);
    query_plan(pool, query.sql(), rows * sql::EXTRA_BINDS_PER_ROW).await
}

#[tokio::test]
async fn explain_query_plans_use_indexes() {
    let fx = fx().await;
    let pool = fx.pool();
    let key = query_plan(pool, sql::KEY_LOOKUP_SQL, 1).await;
    assert!(
        key.contains("SEARCH n USING INDEX ns_entries_dedup (sys_time_at=? AND type_text=?)"),
        "{key}"
    );
    for sql in [sql::ID_LOOKUP_SQL, sql::GET_SQL] {
        let plan = query_plan(pool, sql, 1).await;
        assert!(
            plan.contains("USING INDEX ns_entries_ns_id (ns_id_match=?)"),
            "{plan}"
        );
    }
    let extra = query_plan(pool, sql::EXTRA_FETCH_SQL, 1).await;
    assert!(
        extra.contains("sqlite_autoindex_ns_entries_1 (entry_id=?)"),
        "{extra}"
    );
    fx.db.close().await;
}

#[tokio::test]
async fn patch_and_extra_update_plan_pk_search_with_and_without_stats() {
    let fx = fx().await;
    populate_ns_entries(fx.pool(), 2_000).await;
    let patch_full = sql::patch_rows_per_chunk();
    let extra_full = sql::EXTRA_ROWS_PER_CHUNK;

    assert_pk_search(&plan_ns_patch_chunk(fx.pool(), patch_full).await);
    assert_pk_search(&plan_extra_chunk(fx.pool(), extra_full).await);

    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    let stats: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sqlite_stat1 WHERE tbl = 'ns_entries'")
            .fetch_one(fx.pool())
            .await
            .expect("sqlite_stat1");
    assert!(
        stats > 0,
        "ANALYZE should write sqlite_stat1 for ns_entries"
    );

    assert_pk_search(&plan_ns_patch_chunk(fx.pool(), patch_full).await);
    assert_pk_search(&plan_extra_chunk(fx.pool(), extra_full).await);
    assert_pk_search(&plan_ns_patch_chunk(fx.pool(), patch_full / 2).await);
    assert_pk_search(&plan_extra_chunk(fx.pool(), 1_000).await);
    assert_pk_search(&plan_ns_patch_chunk(fx.pool(), 1).await);
    assert_pk_search(&plan_extra_chunk(fx.pool(), 1).await);
    fx.db.close().await;
}

#[tokio::test]
async fn patch_full_and_partial_chunks_on_analyzed_table() {
    let fx = fx().await;
    populate_ns_entries(fx.pool(), 2_000).await;
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");

    let ids: Vec<CoreId> = sqlx::query_scalar("SELECT entry_id FROM ns_entries ORDER BY entry_id")
        .fetch_all(fx.pool())
        .await
        .expect("ids");
    let full = sql::patch_rows_per_chunk();
    let partial = 10;
    let first = 1;
    let last = first + full + partial - 1;
    let middle = first + (full + partial) / 2;
    assert!(last + 1 < ids.len());

    let writes: Vec<NsWrite> = ids[first..=last]
        .iter()
        .enumerate()
        .map(|(i, id)| NsWrite::Patch {
            entry_id: *id,
            patch: NsPatch {
                app: Change::Set(Some(txt(&format!("app-{i}")))),
                ..NsPatch::default()
            },
        })
        .collect();
    let mut tx = fx
        .pool()
        .begin_with("BEGIN IMMEDIATE")
        .await
        .expect("begin");
    let affected = sql::patch_rows(&mut tx, &writes).await.expect("patch");
    tx.commit().await.expect("commit");
    assert_eq!(affected, u64::try_from(writes.len()).expect("small"));

    for (offset, idx) in [(0, first), (middle - first, middle), (last - first, last)] {
        let app: String = sqlx::query_scalar("SELECT app FROM ns_entries WHERE entry_id = ?1")
            .bind(ids[idx].as_bytes().to_vec())
            .fetch_one(fx.pool())
            .await
            .expect("patched");
        assert_eq!(app, format!("app-{offset}"));
    }
    for idx in [first - 1, last + 1] {
        let app: String = sqlx::query_scalar("SELECT app FROM ns_entries WHERE entry_id = ?1")
            .bind(ids[idx].as_bytes().to_vec())
            .fetch_one(fx.pool())
            .await
            .expect("neighbour");
        assert_eq!(app, "synthetic-app");
    }
    fx.db.close().await;
}

#[tokio::test]
async fn extra_partial_chunk_on_analyzed_table() {
    let fx = fx().await;
    populate_ns_entries(fx.pool(), 2_000).await;
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");

    let ids: Vec<CoreId> = sqlx::query_scalar("SELECT entry_id FROM ns_entries ORDER BY entry_id")
        .fetch_all(fx.pool())
        .await
        .expect("ids");
    let partial = 1_000;
    let first = 1;
    let last = first + partial - 1;
    let middle = first + partial / 2;
    assert!(last + 1 < ids.len());

    let merged: Vec<(CoreId, String)> = ids[first..=last]
        .iter()
        .enumerate()
        .map(|(i, id)| (*id, format!(r#"{{"n":{i}}}"#)))
        .collect();
    let mut tx = fx
        .pool()
        .begin_with("BEGIN IMMEDIATE")
        .await
        .expect("begin");
    let affected = sql::update_extra(&mut tx, &merged).await.expect("update");
    tx.commit().await.expect("commit");
    assert_eq!(affected, u64::try_from(merged.len()).expect("small"));

    for (offset, idx) in [(0, first), (middle - first, middle), (last - first, last)] {
        let extra: String =
            sqlx::query_scalar("SELECT json(extra) FROM ns_entries WHERE entry_id = ?1")
                .bind(ids[idx].as_bytes().to_vec())
                .fetch_one(fx.pool())
                .await
                .expect("updated");
        assert_eq!(extra, format!(r#"{{"n":{offset}}}"#));
    }
    for idx in [first - 1, last + 1] {
        let extra: Option<String> =
            sqlx::query_scalar("SELECT json(extra) FROM ns_entries WHERE entry_id = ?1")
                .bind(ids[idx].as_bytes().to_vec())
                .fetch_one(fx.pool())
                .await
                .expect("neighbour");
        assert_eq!(extra, None);
    }
    fx.db.close().await;
}

#[tokio::test]
async fn ns_patch_and_extra_of_missing_row_fail() {
    let fx = fx().await;
    populate_ns_entries(fx.pool(), 3).await;
    let present: CoreId =
        sqlx::query_scalar("SELECT entry_id FROM ns_entries ORDER BY entry_id LIMIT 1")
            .fetch_one(fx.pool())
            .await
            .expect("id");
    let missing = dummy_id(99);
    let patch = NsPatch {
        app: Change::Set(Some(txt("patched-app"))),
        ..NsPatch::default()
    };
    let writes = [
        NsWrite::Patch {
            entry_id: present,
            patch: patch.clone(),
        },
        NsWrite::Patch {
            entry_id: missing,
            patch,
        },
    ];

    let mut tx = fx
        .pool()
        .begin_with("BEGIN IMMEDIATE")
        .await
        .expect("begin");
    let err = sql::patch_rows(&mut tx, &writes)
        .await
        .expect_err("missing patch row");
    assert!(
        matches!(err, NsEntriesError::Core(EntriesError::Missing)),
        "{err:?}"
    );
    tx.rollback().await.expect("rollback");
    let app: String = sqlx::query_scalar("SELECT app FROM ns_entries WHERE entry_id = ?1")
        .bind(present.as_bytes().to_vec())
        .fetch_one(fx.pool())
        .await
        .expect("app");
    assert_eq!(app, "synthetic-app");

    let merged = [
        (present, r#"{"n":1}"#.to_owned()),
        (missing, r#"{"n":2}"#.to_owned()),
    ];
    let mut tx = fx
        .pool()
        .begin_with("BEGIN IMMEDIATE")
        .await
        .expect("begin");
    let err = sql::update_extra(&mut tx, &merged)
        .await
        .expect_err("missing extra row");
    assert!(
        matches!(err, NsEntriesError::Core(EntriesError::Missing)),
        "{err:?}"
    );
    tx.rollback().await.expect("rollback");
    let extra: Option<String> =
        sqlx::query_scalar("SELECT json(extra) FROM ns_entries WHERE entry_id = ?1")
            .bind(present.as_bytes().to_vec())
            .fetch_one(fx.pool())
            .await
            .expect("extra");
    assert_eq!(extra, None);
    fx.db.close().await;
}

#[tokio::test]
async fn deleting_core_row_cascades() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![d1()]).await;
    sqlx::query("DELETE FROM entries")
        .execute(fx.pool())
        .await
        .expect("delete");
    assert_eq!(fx.scalar("SELECT count(*) FROM ns_entries").await, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn missing_date_on_insert_fails() {
    let fx = fx().await;
    let dateless = || V1EntryDoc {
        date: Sent::Absent,
        ..sgv(T, 100.0)
    };
    let err = fx
        .write(T + 1000, vec![dateless()])
        .await
        .expect_err("no date");
    assert!(
        matches!(err, NsEntriesError::MissingDate { doc: 0 }),
        "{err:?}"
    );
    let from_date_string = V1EntryDoc {
        date_string: Sent::Value(at(T - 5)),
        ..dateless()
    };
    fx.ok(T + 1000, vec![from_date_string]).await;
    let row = fx.row("69689e800000000000000001").await;
    assert_eq!(row.core.values.measured_at, at(T - 5));
    // Merging into the stored key needs no date and keeps `measured_at`.
    fx.ok(T + 2000, vec![dateless()]).await;
    assert_eq!(
        fx.row("69689e800000000000000001")
            .await
            .core
            .values
            .measured_at,
        at(T - 5)
    );
    fx.db.close().await;
}

#[test]
fn plan_missing_date_on_insert_fails() {
    let dateless = V1EntryDoc {
        date: Sent::Null,
        ..sgv(T, 100.0)
    };
    assert!(matches!(
        plan(&[sgv(T + 5, 1.0), dateless], vec![]),
        Err(NsEntriesError::MissingDate { doc: 1 })
    ));
}

#[tokio::test]
async fn ns_entries_checks() {
    let fx = fx().await;
    let strict = fx
        .scalar("SELECT strict FROM pragma_table_list WHERE name = 'ns_entries'")
        .await;
    assert_eq!(strict, 1);
    fx.raw([1; 16], "base", 1, None, None).await;
    for (column, value) in [
        ("extra", "x'ff'"),
        ("extra", "x'13'"),
        ("extra", "x'7b'"),
        ("extra", "jsonb('[1]')"),
        ("extra", "jsonb('1')"),
        ("ns_id", "printf('%.1025c', 'x')"),
        ("ns_id", "''"),
        ("id_kind", "2"),
        ("type_text", "printf('%.1025c', 'x')"),
    ] {
        let sql = format!("UPDATE ns_entries SET {column} = {value}");
        let result = sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(fx.pool())
            .await;
        assert!(result.is_err(), "{column} = {value} must fail its CHECK");
    }
    // An ObjectId row needs exactly 24 lowercase hex octets: length() and GLOB stop at a NUL.
    sqlx::query("UPDATE ns_entries SET ns_id = '65a4f0000000000000000001', id_kind = 0")
        .execute(fx.pool())
        .await
        .expect("24 lowercase hex is an ObjectId");
    let result = sqlx::query(
        "UPDATE ns_entries SET ns_id = '65a4f0000000000000000001' || char(0) || 'zz', id_kind = 0",
    )
    .execute(fx.pool())
    .await;
    assert!(
        result.is_err(),
        "an ObjectId with a trailing NUL must fail its CHECK"
    );
    sqlx::query("UPDATE ns_entries SET ns_id = char(0) || 'abc', id_kind = 1")
        .execute(fx.pool())
        .await
        .expect("a leading NUL is a non-empty id");
    fx.db.close().await;
}

#[tokio::test]
async fn ns_id_text_matches_the_checks() {
    // T1, store half: the NsId rules mirror `ns_id <> '' AND length(ns_id) <= 1024`.
    assert_eq!(NsId::text(String::new()), Err(NsIdError::Empty));
    assert!(matches!(
        NsId::text("x".repeat(1025)),
        Err(NsIdError::TooLong(_))
    ));
    assert!(NsId::text("é".repeat(1024)).is_ok());
    let nul = NsId::text("\u{0}abc".to_owned()).expect("non-empty");
    let fx = fx().await;
    let id = CoreId::from_bytes([7; 16]);
    let mut tx = WriteTx::begin_for_tests(fx.pool(), ChangeFeed::new())
        .await
        .expect("begin");
    let values = plan(&[doc(T)], vec![]).expect("plan").core.remove(0);
    let EntryWrite::Insert { values, .. } = values else {
        panic!("insert")
    };
    t1scout_core::entries::write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[EntryWrite::Insert {
            id,
            values,
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("core row");
    let write = NsWrite::Insert {
        entry_id: id,
        ns_id: nul,
        patch: NsPatch::default(),
        extra: RowExtra::None,
    };
    sql::insert_rows(&mut tx, &[write], &[])
        .await
        .expect("stored");
    tx.commit().await.expect("commit");
    assert_eq!(fx.row("\u{0}abc").await.ns.ns_id, "\u{0}abc");
    fx.db.close().await;
}

#[tokio::test]
async fn migration_creates_only_used_indexes() {
    let fx = fx().await;
    let indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('ns_entries') ORDER BY name")
            .fetch_all(fx.pool())
            .await
            .expect("index list");
    assert_eq!(
        indexes,
        [
            "ns_entries_client_id",
            "ns_entries_date_string",
            "ns_entries_dedup",
            "ns_entries_identifier",
            "ns_entries_ns_id",
            "sqlite_autoindex_ns_entries_1"
        ]
    );
    let v3: i64 = fx
        .scalar(
            "SELECT count(*) FROM pragma_table_xinfo('ns_entries') WHERE name = 'v3_identifier'",
        )
        .await;
    assert_eq!(v3, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn ns_patch_keeps_unsent_columns() {
    let fx = fx().await;
    let full = V1EntryDoc {
        identifier: Sent::Value(txt("0f8fad5b-d9cb-493f-a7b1-1f6c1e5f0b5a")),
        app: Sent::Value(txt("synthetic-app")),
        client_id: Sent::Value(txt("client-1")),
        subject: Sent::Value(txt("uploader")),
        modified_by: Sent::Value(txt("uploader")),
        read_only: Sent::Value(true),
        direction: Sent::Value(txt("up")),
        date_string: Sent::Value(at(T)),
        extra: extra(json!({"q": 1})),
        ..d1()
    };
    fx.ok(T + 1000, vec![full]).await;
    let before = (fx.row(D1_ID).await.ns, fx.extra_bytes().await);
    fx.ok(T + 2000, vec![sgv(T, 101.0)]).await;
    let after = (fx.row(D1_ID).await.ns, fx.extra_bytes().await);
    assert_eq!(after, before);
    fx.db.close().await;
}

#[tokio::test]
async fn write_v1_uses_the_stores_drift_warner() {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T));
    let warner = Arc::new(DriftWarner::new());
    let store = EntriesStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::clone(&warner),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    clock.set(EpochMillis::new(T + 600_000));
    store
        .write_v1(
            t1scout_core::audit::test_audit_context(),
            vec![sgv(T, 100.0)],
        )
        .await
        .expect("advance clock");
    clock.set(EpochMillis::new(T));
    let written = store
        .write_v1(
            t1scout_core::audit::test_audit_context(),
            vec![sgv(T + 60_000, 101.0)],
        )
        .await
        .expect("write");
    let last = written.last().expect("written").modified_at;
    let now = EpochMillis::new(T);
    assert!(DriftWarner::new().maybe_warn(last, now));
    assert!(!warner.maybe_warn(last, now));
    db.close().await;
}

fn eid(n: u8) -> [u8; 16] {
    let mut bytes = [0_u8; 16];
    bytes[15] = n;
    bytes
}

fn core_of(bytes: [u8; 16]) -> CoreId {
    CoreId::from_bytes(bytes)
}

impl Fx {
    async fn put(&self, entry: [u8; 16], ns_id: &str, kind: i64, identifier: Option<&str>) {
        self.raw(entry, ns_id, kind, Some(T), Some("sgv")).await;
        sqlx::query("UPDATE ns_entries SET identifier = ?1 WHERE entry_id = ?2")
            .bind(identifier)
            .bind(entry.to_vec())
            .execute(self.pool())
            .await
            .expect("identifier");
    }

    async fn ident(&self, identifier: &str) -> Option<NsEntry> {
        self.store
            .get_by_identifier(identifier)
            .await
            .expect("get_by_identifier")
    }

    async fn soft_v3(&self, identifier: &str, modified_by: Option<&BoundedText<256>>) -> V3Delete {
        self.clock.set(EpochMillis::new(T + 2000));
        self.store
            .delete_v3(
                t1scout_core::audit::test_audit_context(),
                identifier,
                false,
                modified_by,
            )
            .await
            .expect("delete_v3")
    }
}

const FORM_X: &str = "65a4f00000000000000000aa";
const FORM_V: &str = "65a4f00000000000000000bb";
const FORM_Y: &str = "65a4f00000000000000000cc";
const FORM_X2: &str = "65a4f00000000000000000dd";

#[tokio::test]
async fn get_by_identifier_prefers_identifier_row() {
    let fx = fx().await;
    fx.put(eid(1), "65a4f0000000000000000001", 0, Some("same"))
        .await;
    fx.put(eid(2), "same", 1, None).await;
    let got = fx.ident("same").await.expect("found");
    assert_eq!(got.ns.ns_id, "65a4f0000000000000000001");
    fx.db.close().await;
}

#[tokio::test]
async fn get_by_identifier_mongo_identifier_order() {
    let fx = fx().await;
    fx.put(eid(1), "other-a", 1, Some("aaa")).await;
    fx.put(eid(2), "aaa", 1, Some("zzz")).await;
    let got = fx.ident("aaa").await.expect("found");
    assert_eq!(got.ns.ns_id, "aaa");
    assert_eq!(got.ns.identifier.as_deref(), Some("zzz"));
    fx.db.close().await;
}

#[tokio::test]
async fn get_by_identifier_objectid_before_string() {
    let fx = fx().await;
    fx.put(eid(1), "65a4f00000000000000000aa", 0, Some("dup"))
        .await;
    fx.put(eid(2), "zzzz", 1, Some("dup")).await;
    let got = fx.ident("dup").await.expect("found");
    assert_eq!(got.ns.ns_id, "65a4f00000000000000000aa");
    fx.db.close().await;
}

#[tokio::test]
async fn get_by_identifier_larger_id() {
    let fx = fx().await;
    fx.put(eid(1), "65a4f0000000000000000001", 0, Some("dup"))
        .await;
    fx.put(eid(2), "65a4f0000000000000000002", 0, Some("dup"))
        .await;
    let got = fx.ident("dup").await.expect("found");
    assert_eq!(got.ns.ns_id, "65a4f0000000000000000002");
    fx.db.close().await;
}

#[tokio::test]
async fn get_by_identifier_hex_forms() {
    let fx = fx().await;
    fx.put(eid(1), X, 0, None).await;
    assert_eq!(fx.ident(X_UPPER).await.expect("upper").ns.ns_id, X);
    fx.put(eid(2), "65a4f0000000000000000002", 1, None).await;
    assert_eq!(
        fx.ident("65A4F0000000000000000002")
            .await
            .expect("string upper")
            .ns
            .ns_id,
        "65a4f0000000000000000002"
    );
    assert_eq!(
        fx.ident("65a4f0000000000000000002")
            .await
            .expect("string lower")
            .ns
            .ns_id,
        "65a4f0000000000000000002"
    );
    fx.put(eid(3), "other-hex", 1, Some("ABC")).await;
    assert!(fx.ident("abc").await.is_none());
    fx.db.close().await;
}

#[tokio::test]
async fn get_by_identifier_non_hex_exact() {
    let fx = fx().await;
    fx.put(eid(1), "custom-id", 1, None).await;
    assert_eq!(
        fx.ident("custom-id").await.expect("exact").ns.ns_id,
        "custom-id"
    );
    assert!(fx.ident("custom-id ").await.is_none());
    assert!(fx.ident("CUSTOM-ID").await.is_none());
    fx.db.close().await;
}

#[tokio::test]
async fn get_by_identifier_not_found() {
    let fx = fx().await;
    fx.put(eid(1), "empty-ident", 1, Some("")).await;
    assert!(fx.ident("no-such").await.is_none());
    assert!(fx.ident("").await.is_none());
    fx.db.close().await;
}

#[tokio::test]
async fn get_by_identifier_returns_soft_deleted() {
    let fx = fx().await;
    fx.put(eid(1), "soft-id", 1, Some("soft-id")).await;
    sqlx::query("UPDATE entries SET deleted_at = ?1 WHERE id = ?2")
        .bind(T + 1500)
        .bind(eid(1).to_vec())
        .execute(fx.pool())
        .await
        .expect("soft delete");
    let got = fx.ident("soft-id").await.expect("deleted still returned");
    assert_eq!(got.core.deleted_at, Some(EpochMillis::new(T + 1500)));
    fx.store
        .delete_v3(
            t1scout_core::audit::test_audit_context(),
            "soft-id",
            true,
            None,
        )
        .await
        .expect("permanent");
    assert!(fx.ident("soft-id").await.is_none());
    fx.db.close().await;
}

#[tokio::test]
async fn v3_soft_delete_every_form() {
    let fx = fx().await;
    // Unique ns_id_match makes upstream's ObjectId-and-string copy pair impossible here (KD-21).
    // V = eid(2) with identifier X; W = eid(1) with identifier NULL. Lookup order [V, W]
    // differs from entry_id order [W, V], so stamps prove the sort before core::soft_delete.
    fx.put(eid(2), FORM_V, 0, Some(FORM_X)).await;
    fx.put(eid(1), FORM_X, 0, None).await;
    fx.put(eid(3), FORM_Y, 0, Some("other")).await;
    sqlx::query("UPDATE ns_entries SET extra = jsonb(?1), app = 'keep-app' WHERE entry_id = ?2")
        .bind(r#"{"k":1}"#)
        .bind(eid(2).to_vec())
        .execute(fx.pool())
        .await
        .expect("extra V");
    sqlx::query("UPDATE ns_entries SET extra = jsonb(?1), app = 'keep-app' WHERE entry_id = ?2")
        .bind(r#"{"k":2}"#)
        .bind(eid(1).to_vec())
        .execute(fx.pool())
        .await
        .expect("extra W");
    let pat = txt::<256>("pat");
    assert_eq!(fx.soft_v3(FORM_X, Some(&pat)).await, V3Delete::Deleted(2));
    let v = fx.row(FORM_V).await;
    let w = fx.row(FORM_X).await;
    let r = fx.row(FORM_Y).await;
    assert_eq!(w.core.modified_at, Some(EpochMillis::new(T + 2000)));
    assert_eq!(v.core.modified_at, Some(EpochMillis::new(T + 2001)));
    assert_eq!(w.core.deleted_at, Some(EpochMillis::new(T + 2000)));
    assert_eq!(v.core.deleted_at, Some(EpochMillis::new(T + 2001)));
    assert_eq!(v.ns.modified_by.as_deref(), Some("pat"));
    assert_eq!(w.ns.modified_by.as_deref(), Some("pat"));
    assert_eq!(v.ns.app.as_deref(), Some("keep-app"));
    assert_eq!(w.ns.app.as_deref(), Some("keep-app"));
    assert_eq!(v.ns.extra.as_deref(), Some(r#"{"k":1}"#));
    assert_eq!(w.ns.extra.as_deref(), Some(r#"{"k":2}"#));
    assert!(r.core.deleted_at.is_none());
    assert!(r.ns.modified_by.is_none());
    fx.db.close().await;
}

#[tokio::test]
async fn v3_soft_delete_empty_identifier_form() {
    let fx = fx().await;
    fx.put(eid(4), FORM_X2, 0, Some("")).await;
    let pat = txt::<256>("pat");
    assert_eq!(fx.soft_v3(FORM_X2, Some(&pat)).await, V3Delete::Deleted(1));
    let w2 = fx.row(FORM_X2).await;
    assert_eq!(w2.core.deleted_at, Some(EpochMillis::new(T + 2000)));
    assert_eq!(w2.ns.modified_by.as_deref(), Some("pat"));
    fx.db.close().await;
}

#[tokio::test]
async fn v3_soft_delete_identifier_mismatch_not_found() {
    let fx = fx().await;
    fx.put(eid(1), FORM_X, 0, Some("other")).await;
    let before = fx.last().await;
    assert_eq!(fx.soft_v3(FORM_X, None).await, V3Delete::NotFound);
    assert!(fx.row(FORM_X).await.core.deleted_at.is_none());
    assert_eq!(fx.last().await, before);
    fx.db.close().await;
}

async fn assert_read_only_flag(column: &'static str) {
    let fx = fx().await;
    fx.put(eid(1), FORM_X, 0, Some(FORM_X)).await;
    let sql = format!("UPDATE ns_entries SET {column} = 1");
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .execute(fx.pool())
        .await
        .expect("flag");
    let before = fx.last().await;
    assert_eq!(fx.soft_v3(FORM_X, None).await, V3Delete::ReadOnly);
    assert!(fx.row(FORM_X).await.core.deleted_at.is_none());
    assert_eq!(fx.last().await, before);
    fx.db.close().await;
}

#[tokio::test]
async fn v3_soft_delete_read_only_winner() {
    assert_read_only_flag("is_read_only").await;
}

#[tokio::test]
async fn v3_soft_delete_read_only_winner_read_only() {
    assert_read_only_flag("read_only").await;
}

#[tokio::test]
async fn v3_soft_delete_read_only_winner_readonly() {
    assert_read_only_flag("readonly").await;
}

#[tokio::test]
async fn v3_soft_delete_already_deleted_moves_modified_at() {
    let fx = fx().await;
    fx.put(eid(1), FORM_X, 0, Some(FORM_X)).await;
    fx.clock.set(EpochMillis::new(T + 1000));
    assert_eq!(
        fx.store
            .delete_v3(
                t1scout_core::audit::test_audit_context(),
                FORM_X,
                false,
                None
            )
            .await
            .expect("first"),
        V3Delete::Deleted(1)
    );
    fx.clock.set(EpochMillis::new(T + 2000));
    assert_eq!(
        fx.store
            .delete_v3(
                t1scout_core::audit::test_audit_context(),
                FORM_X,
                false,
                None
            )
            .await
            .expect("again"),
        V3Delete::Deleted(1)
    );
    let row = fx.row(FORM_X).await;
    assert_eq!(row.core.modified_at, Some(EpochMillis::new(T + 2000)));
    assert_eq!(row.core.deleted_at, Some(EpochMillis::new(T + 1000)));
    fx.db.close().await;
}

#[tokio::test]
async fn v3_soft_delete_modified_by_none_keeps_stored() {
    let fx = fx().await;
    fx.put(eid(1), FORM_X, 0, Some(FORM_X)).await;
    sqlx::query("UPDATE ns_entries SET modified_by = 'old'")
        .execute(fx.pool())
        .await
        .expect("modified_by");
    assert_eq!(fx.soft_v3(FORM_X, None).await, V3Delete::Deleted(1));
    assert_eq!(fx.row(FORM_X).await.ns.modified_by.as_deref(), Some("old"));
    fx.db.close().await;
}

#[tokio::test]
async fn v3_delete_permanent_every_form() {
    let fx = fx().await;
    fx.put(eid(1), FORM_V, 0, Some(FORM_X)).await;
    fx.put(eid(2), FORM_X, 0, None).await;
    fx.put(eid(3), FORM_Y, 0, Some("other")).await;
    let before = fx.last().await;
    assert_eq!(
        fx.store
            .delete_v3(
                t1scout_core::audit::test_audit_context(),
                FORM_X,
                true,
                None
            )
            .await
            .expect("permanent"),
        V3Delete::Deleted(2)
    );
    assert!(fx.store.get_by_ns_id(FORM_V).await.expect("V").is_none());
    assert!(fx.store.get_by_ns_id(FORM_X).await.expect("W").is_none());
    assert!(fx.store.get_by_ns_id(FORM_Y).await.expect("R").is_some());
    assert_eq!(fx.last().await, before);
    assert_eq!(
        fx.store
            .delete_v3(
                t1scout_core::audit::test_audit_context(),
                FORM_X,
                true,
                None
            )
            .await
            .expect("second"),
        V3Delete::NotFound
    );
    fx.db.close().await;
}

#[tokio::test]
async fn v3_delete_permanent_includes_soft_deleted() {
    let fx = fx().await;
    fx.put(eid(1), FORM_X, 0, Some(FORM_X)).await;
    sqlx::query("UPDATE entries SET deleted_at = ?1")
        .bind(T + 1500)
        .execute(fx.pool())
        .await
        .expect("soft");
    assert_eq!(
        fx.store
            .delete_v3(
                t1scout_core::audit::test_audit_context(),
                FORM_X,
                true,
                None
            )
            .await
            .expect("permanent"),
        V3Delete::Deleted(1)
    );
    assert!(fx.store.get_by_ns_id(FORM_X).await.expect("gone").is_none());
    fx.db.close().await;
}

#[tokio::test]
async fn v3_delete_empty_identifier() {
    let fx = fx().await;
    fx.put(eid(1), "empty-ident", 1, Some("")).await;
    assert_eq!(
        fx.store
            .delete_v3(t1scout_core::audit::test_audit_context(), "", false, None)
            .await
            .expect("empty"),
        V3Delete::NotFound
    );
    assert!(
        fx.store
            .get_by_ns_id("empty-ident")
            .await
            .expect("kept")
            .is_some()
    );
    fx.db.close().await;
}

#[tokio::test]
async fn v3_delete_cap() {
    let fx = fx().await;
    let n = i64::try_from(MAX_WRITE_ENTRIES + 1).expect("cap");
    sqlx::query(
        "INSERT INTO entries (id, measured_at, kind, sgv_mgdl)
         WITH RECURSIVE seq(i) AS (
           SELECT 0
           UNION ALL
           SELECT i + 1 FROM seq WHERE i + 1 < ?1
         )
         SELECT unhex(printf('%032x', i + 1)), ?2, 'sgv', 100.0 FROM seq",
    )
    .bind(n)
    .bind(T)
    .execute(fx.pool())
    .await
    .expect("core rows");
    sqlx::query(
        "INSERT INTO ns_entries (entry_id, ns_id, id_kind, identifier)
         SELECT id, lower(hex(id)), 1, 'cap-shared' FROM entries",
    )
    .execute(fx.pool())
    .await
    .expect("ns rows");
    let before = fx.last().await;
    let err = fx
        .store
        .delete_v3(
            t1scout_core::audit::test_audit_context(),
            "cap-shared",
            false,
            None,
        )
        .await
        .expect_err("cap");
    assert!(
        matches!(err, NsEntriesError::Core(EntriesError::TooMany)),
        "{err:?}"
    );
    assert_eq!(fx.rows().await, n);
    assert_eq!(fx.last().await, before);
    fx.db.close().await;
}

#[tokio::test]
async fn v1_delete_by_id_either_case_cascades() {
    let fx = fx().await;
    fx.put(eid(1), X, 0, None).await;
    fx.put(eid(2), "other-id", 1, Some(X)).await;
    fx.put(eid(3), "65a4f0000000000000000003", 0, None).await;
    fx.put(eid(4), "65a4f0000000000000000004", 0, None).await;
    sqlx::query("UPDATE ns_entries SET is_read_only = 1 WHERE entry_id = ?1")
        .bind(eid(3).to_vec())
        .execute(fx.pool())
        .await
        .expect("read only");
    sqlx::query("UPDATE entries SET deleted_at = ?1 WHERE id = ?2")
        .bind(T + 1500)
        .bind(eid(4).to_vec())
        .execute(fx.pool())
        .await
        .expect("soft delete");
    let before = fx.last().await;
    assert_eq!(
        fx.store
            .delete_v1_by_id(t1scout_core::audit::test_audit_context(), X_UPPER)
            .await
            .expect("upper"),
        1
    );
    assert!(fx.store.get_by_ns_id(X).await.expect("gone").is_none());
    assert!(
        fx.store
            .get_by_ns_id("other-id")
            .await
            .expect("identifier survivor")
            .is_some()
    );
    assert_eq!(
        fx.store
            .delete_v1_by_id(
                t1scout_core::audit::test_audit_context(),
                "65a4f00000000000000000ff"
            )
            .await
            .expect("unknown"),
        0
    );
    assert_eq!(
        fx.store
            .delete_v1_by_id(
                t1scout_core::audit::test_audit_context(),
                "65a4f0000000000000000003"
            )
            .await
            .expect("read-only deleted"),
        1
    );
    assert_eq!(
        fx.store
            .delete_v1_by_id(
                t1scout_core::audit::test_audit_context(),
                "65a4f0000000000000000004"
            )
            .await
            .expect("already soft-deleted"),
        1
    );
    assert!(
        fx.store
            .get_by_ns_id("65a4f0000000000000000004")
            .await
            .expect("soft-deleted gone")
            .is_none()
    );
    assert_eq!(
        fx.store
            .delete_v1_by_id(t1scout_core::audit::test_audit_context(), "")
            .await
            .expect("empty"),
        0
    );
    assert_eq!(fx.last().await, before);
    fx.db.close().await;
}

async fn query_plan_text(pool: &SqlitePool, sql: &str, a: &str, b: Option<&str>) -> String {
    let mut query = sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")));
    query = query.bind(a.to_owned());
    if let Some(b) = b {
        query = query.bind(b.to_owned());
    }
    let rows = query.fetch_all(pool).await.expect("EXPLAIN QUERY PLAN");
    let details: Vec<String> = rows
        .iter()
        .map(|row| sqlx::Row::get(row, "detail"))
        .collect();
    details.join("\n")
}

async fn populate_identifier_mix(pool: &SqlitePool, n: i64) {
    populate_ns_entries(pool, n).await;
    sqlx::query(
        "UPDATE ns_entries SET identifier = CASE (rowid % 3)
           WHEN 0 THEN NULL
           WHEN 1 THEN ''
           ELSE 'ident-' || ns_id
         END",
    )
    .execute(pool)
    .await
    .expect("mix identifiers");
}

fn assert_identifier_or_plan(plan: &str) {
    assert!(plan.contains("ns_entries_identifier"), "{plan}");
    assert!(plan.contains("ns_entries_ns_id"), "{plan}");
    assert!(
        !plan.lines().any(|line| line.starts_with("SCAN ns_entries")),
        "{plan}"
    );
}

async fn plan_modified_by(pool: &SqlitePool, n: usize) -> String {
    let ids: Vec<CoreId> = (0..n).map(dummy_id).collect();
    let query = sql::modified_by_query("pat", &ids);
    query_plan(pool, query.sql(), 2).await
}

async fn assert_identifier_plans(pool: &SqlitePool) {
    assert_identifier_or_plan(
        &query_plan_text(
            pool,
            sql::GET_BY_IDENTIFIER_SQL,
            "ident-lookup",
            Some("ident-lookup"),
        )
        .await,
    );
    assert_identifier_or_plan(
        &query_plan_text(
            pool,
            sql::DELETE_LOOKUP_SQL,
            "ident-lookup",
            Some("ident-lookup"),
        )
        .await,
    );
    assert_pk_search(&plan_modified_by(pool, 1).await);
    assert_pk_search(&plan_modified_by(pool, 1_000).await);
}

#[tokio::test]
async fn explain_identifier_lookup() {
    let fx = fx().await;
    populate_identifier_mix(fx.pool(), 2_000).await;
    assert_identifier_plans(fx.pool()).await;
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    assert_identifier_plans(fx.pool()).await;
    fx.db.close().await;
}

#[tokio::test]
async fn modified_by_update_count_mismatch_fails() {
    let fx = fx().await;
    fx.put(eid(1), FORM_X, 0, Some(FORM_X)).await;
    sqlx::query("UPDATE ns_entries SET modified_by = 'old'")
        .execute(fx.pool())
        .await
        .expect("modified_by");
    let mut tx = fx
        .pool()
        .begin_with("BEGIN IMMEDIATE")
        .await
        .expect("begin");
    let unknown = core_of(eid(9));
    let err = sql::update_modified_by(&mut tx, "pat", &[unknown])
        .await
        .expect_err("mismatch");
    tx.rollback().await.expect("rollback");
    assert!(
        matches!(err, NsEntriesError::Core(EntriesError::Missing)),
        "{err:?}"
    );
    let stored: String = sqlx::query_scalar("SELECT modified_by FROM ns_entries")
        .fetch_one(fx.pool())
        .await
        .expect("modified_by");
    assert_eq!(stored, "old");
    fx.db.close().await;
}

#[tokio::test]
async fn v3_soft_delete_uses_the_stores_drift_warner() {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T));
    let warner = Arc::new(DriftWarner::new());
    let store = EntriesStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::clone(&warner),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    clock.set(EpochMillis::new(T + 600_000));
    let written = store
        .write_v1(
            t1scout_core::audit::test_audit_context(),
            vec![sgv(T, 100.0)],
        )
        .await
        .expect("advance clock");
    let ns_id = written.last().expect("written").ns_id.clone();
    clock.set(EpochMillis::new(T));
    assert_eq!(
        store
            .delete_v3(
                t1scout_core::audit::test_audit_context(),
                &ns_id,
                false,
                None
            )
            .await
            .expect("delete"),
        V3Delete::Deleted(1)
    );
    let stored = store
        .get_by_ns_id(&ns_id)
        .await
        .expect("get")
        .expect("stored");
    let modified_at = stored.core.modified_at.expect("modified_at");
    let now = EpochMillis::new(T);
    assert!(DriftWarner::new().maybe_warn(modified_at, now));
    assert!(!warner.maybe_warn(modified_at, now));
    db.close().await;
}

#[tokio::test]
async fn empty_write_404_and_read_only_delete_send_nothing() {
    let fx = fx().await;
    let mut rx = fx.feed.subscribe();
    fx.store
        .write_v1(t1scout_core::audit::test_audit_context(), Vec::new())
        .await
        .expect("empty write");
    assert!(rx.try_recv().is_err());

    assert_eq!(
        fx.store
            .delete_v3(
                t1scout_core::audit::test_audit_context(),
                "missing-identifier",
                false,
                None
            )
            .await
            .expect("unknown"),
        V3Delete::NotFound
    );
    assert!(rx.try_recv().is_err());

    fx.put(eid(1), FORM_X, 0, Some(FORM_X)).await;
    sqlx::query("UPDATE ns_entries SET is_read_only = 1")
        .execute(fx.pool())
        .await
        .expect("flag");
    assert_eq!(
        fx.store
            .delete_v3(
                t1scout_core::audit::test_audit_context(),
                FORM_X,
                false,
                None
            )
            .await
            .expect("read only"),
        V3Delete::ReadOnly
    );
    assert!(rx.try_recv().is_err());
    fx.db.close().await;
}

#[tokio::test]
async fn v1_entries_post_insert_and_merge() {
    let fx = fx().await;
    let mut rx = fx.feed.subscribe();
    let inserted = fx.ok(T + 1000, vec![sgv(T, 100.0)]).await;
    let created = rx.try_recv().expect("create batch");
    assert_eq!(created.len(), 1);
    let create = created.first().expect("create");
    assert_eq!(create.collection, Collection::Entries);
    assert_eq!(create.op, Op::Create);
    assert_eq!(create.id, inserted.first().expect("written").row);
    assert_eq!(
        create.srv_modified,
        Some(inserted.first().expect("written").modified_at)
    );

    let merged = fx.ok(T + 2000, vec![sgv(T, 105.0)]).await;
    let updated = rx.try_recv().expect("update batch");
    assert_eq!(updated.len(), 1);
    let update = updated.first().expect("update");
    assert_eq!(update.op, Op::Update);
    assert_eq!(update.id, merged.first().expect("merged").row);
    assert_eq!(
        update.srv_modified,
        Some(merged.first().expect("merged").modified_at)
    );
    fx.db.close().await;
}

#[tokio::test]
async fn v1_entries_delete_by_id() {
    let fx = fx().await;
    let mut rx = fx.feed.subscribe();
    let written = fx.ok(T + 1000, vec![sgv(T, 100.0)]).await;
    let _created = rx.try_recv().expect("create");
    let row = written.first().expect("written");
    let stored = fx
        .store
        .get_by_ns_id(&row.ns_id)
        .await
        .expect("get")
        .expect("stored");
    assert_eq!(
        fx.store
            .delete_v1_by_id(t1scout_core::audit::test_audit_context(), &row.ns_id)
            .await
            .expect("delete"),
        1
    );
    let batch = rx.try_recv().expect("delete batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("delete");
    assert_eq!(event.op, Op::Delete);
    assert_eq!(event.id, row.row);
    assert_eq!(event.srv_modified, stored.core.modified_at);
    fx.db.close().await;
}

#[tokio::test]
async fn v3_entries_soft_delete_every_form_one_event_per_row() {
    let fx = fx().await;
    fx.put(eid(2), FORM_V, 0, Some(FORM_X)).await;
    fx.put(eid(1), FORM_X, 0, None).await;
    let mut rx = fx.feed.subscribe();
    fx.clock.set(EpochMillis::new(T + 2000));
    assert_eq!(
        fx.store
            .delete_v3(
                t1scout_core::audit::test_audit_context(),
                FORM_X,
                false,
                None
            )
            .await
            .expect("soft"),
        V3Delete::Deleted(2)
    );
    let batch = rx.try_recv().expect("batch");
    assert_eq!(batch.len(), 2);
    let ids: HashSet<_> = batch.iter().map(|event| event.id).collect();
    assert_eq!(ids, HashSet::from([core_of(eid(1)), core_of(eid(2))]));
    let v = fx.row(FORM_V).await;
    let w = fx.row(FORM_X).await;
    let v_event = batch
        .iter()
        .find(|event| event.id == core_of(eid(2)))
        .expect("FORM_V");
    let w_event = batch
        .iter()
        .find(|event| event.id == core_of(eid(1)))
        .expect("FORM_X");
    for event in [v_event, w_event] {
        assert_eq!(event.op, Op::Delete);
        assert_eq!(event.collection, Collection::Entries);
    }
    assert_eq!(v_event.srv_modified, v.core.modified_at);
    assert_eq!(w_event.srv_modified, w.core.modified_at);
    fx.db.close().await;
}

#[tokio::test]
async fn v3_entries_permanent_delete_one_event_per_row() {
    let fx = fx().await;
    fx.put(eid(1), FORM_V, 0, Some(FORM_X)).await;
    fx.put(eid(2), FORM_X, 0, None).await;
    sqlx::query("UPDATE entries SET modified_at = NULL WHERE id = ?1")
        .bind(eid(2).to_vec())
        .execute(fx.pool())
        .await
        .expect("null stamp");
    let before_v: Option<i64> = sqlx::query_scalar("SELECT modified_at FROM entries WHERE id = ?1")
        .bind(eid(1).to_vec())
        .fetch_one(fx.pool())
        .await
        .expect("stamp V");
    let mut rx = fx.feed.subscribe();
    assert_eq!(
        fx.store
            .delete_v3(
                t1scout_core::audit::test_audit_context(),
                FORM_X,
                true,
                None
            )
            .await
            .expect("permanent"),
        V3Delete::Deleted(2)
    );
    let batch = rx.try_recv().expect("batch");
    assert_eq!(batch.len(), 2);
    let ids: HashSet<_> = batch.iter().map(|event| event.id).collect();
    assert_eq!(ids, HashSet::from([core_of(eid(1)), core_of(eid(2))]));
    let v_event = batch
        .iter()
        .find(|event| event.id == core_of(eid(1)))
        .expect("FORM_V");
    let w_event = batch
        .iter()
        .find(|event| event.id == core_of(eid(2)))
        .expect("FORM_X");
    assert_eq!(
        v_event.srv_modified,
        before_v.map(t1scout_core::time::EpochMillis::new)
    );
    assert_eq!(w_event.srv_modified, None);
    for event in [v_event, w_event] {
        assert_eq!(event.op, Op::Delete);
    }
    fx.db.close().await;
}
