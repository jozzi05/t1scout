//! Entries for the migration import (#203): conversion, lookup by `_id`, and the batched insert and replace.

use bson::oid::ObjectId;
use serde_json::{Map, Value, json};
use sqlx::{Connection, SqlitePool};
use t1scout_core::change_feed::{ChangeFeed, Collection, Op};
use t1scout_core::clock::DriftWarner;
use t1scout_core::db::{ImportAudit, WriteTx};
use t1scout_core::entries::{self as core, EntriesError, EntryKind};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::import::{ImportModified, ImportStamp, restamp};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::time::EpochMillis;

use super::NsEntriesError;
use super::doc::NsId;
use super::import::{
    ImportRow, Target, Uncastable, UncastableReason, WHOLE_DOCUMENT, convert, find_stored,
    uncastable, write_in,
};
use super::render::from_stored;
use super::sql::{self, NsReplace};
use crate::cast::CastError;
use crate::ids::ns_id_lookup_key;
use crate::pipeline::error::{FieldPath, PipelineError, Reason};

/// 2026-01-15T08:00:00.000Z.
const T: i64 = 1_768_464_000_000;
const HEX: &str = "65a4f0000000000000000001";
const HEX_UPPER: &str = "65A4F0000000000000000001";
const UUID: &str = "550e8400-e29b-41d4-a716-446655440000";

fn object(hex: &str) -> NsId {
    NsId::object(ObjectId::parse_str(hex).expect("24 hex"))
}

fn string(text: &str) -> NsId {
    NsId::text(text.to_owned()).expect("usable id")
}

fn map(value: Value) -> Map<String, Value> {
    let Value::Object(map) = value else {
        panic!("not an object")
    };
    map
}

fn row(id: NsId, doc: Value) -> ImportRow {
    convert(map(doc), id).expect("converts")
}

fn skip(doc: Value) -> Uncastable {
    convert(map(doc), object(HEX)).expect_err("must not convert")
}

fn cast(field: &'static str, err: CastError) -> Uncastable {
    Uncastable {
        field,
        reason: UncastableReason::Cast(err),
    }
}

/// Every modelled field set, unknown fields at two levels.
fn full_doc() -> Value {
    json!({
        "type": "sgv",
        "identifier": "synthetic-identifier",
        "date": T,
        "dateString": "2026-01-15T08:00:01.000Z",
        "sysTime": "2026-01-15T08:00:02.000Z",
        "utcOffset": 60,
        "sgv": 120,
        "mbg": 99.5,
        "direction": "Flat",
        "trend": 4,
        "trendRate": -0.25,
        "delta": 1.5,
        "noise": 1,
        "filtered": 150000,
        "unfiltered": 151000,
        "rssi": -60,
        "device": "synthetic-cgm",
        "slope": 800,
        "intercept": 30000,
        "scale": 1,
        "isCalibration": false,
        "id": "synthetic-client-id",
        "app": "synthetic-app",
        "subject": "synthetic-subject",
        "modifiedBy": "synthetic-editor",
        "isReadOnly": false,
        "readOnly": true,
        "readonly": false,
        "mills": 5,
        "nested": {"list": [1, {"deep": null}]}
    })
}

struct Fx {
    db: TestDb,
    ids: IdSource,
}

async fn fx() -> Fx {
    Fx {
        db: test_db::open().await,
        ids: IdSource::sequence(T as u64, 1),
    }
}

impl Fx {
    fn pool(&self) -> &SqlitePool {
        &self.db.pool
    }

    async fn begin(&self) -> WriteTx {
        WriteTx::begin_for_tests(self.pool(), ChangeFeed::new())
            .await
            .expect("begin")
    }

    async fn write_on(
        &self,
        tx: &mut WriteTx,
        now: i64,
        rows: Vec<(Target, ImportRow)>,
    ) -> Result<Vec<(CoreId, EpochMillis)>, NsEntriesError> {
        write_in(
            tx,
            EpochMillis::new(now),
            &DriftWarner::new(),
            &self.ids,
            rows,
        )
        .await
    }

    async fn write(&self, now: i64, rows: Vec<(Target, ImportRow)>) -> Vec<(CoreId, i64)> {
        let mut tx = self.begin().await;
        let written = self.write_on(&mut tx, now, rows).await.expect("write");
        tx.commit().await.expect("commit");
        written
            .into_iter()
            .map(|(id, stamp)| (id, stamp.get()))
            .collect()
    }

    /// The document v1 answers for the entry stored under `id`.
    async fn document(&self, id: &str) -> Value {
        let mut conn = self.pool().acquire().await.expect("acquire");
        let (entry_id, ns) = sql::get(&mut conn, &ns_id_lookup_key(id))
            .await
            .expect("get")
            .expect("stored");
        let entry = core::get(&mut conn, entry_id)
            .await
            .expect("core get")
            .expect("core row");
        from_stored(&entry, Some(&ns), None)
    }
}

/// `doc` as v1 answers it once stored under `id` with both server dates at `modified` / `created`.
fn answered(doc: Value, id: &str, modified: i64, created: i64) -> Value {
    let mut doc = map(doc);
    doc.insert("_id".to_owned(), json!(id));
    doc.insert("srvModified".to_owned(), json!(modified));
    doc.insert("srvCreated".to_owned(), json!(created));
    Value::Object(doc)
}

// ---- convert ----

#[tokio::test]
async fn every_field_of_the_source_document_is_served_back() {
    let fx = fx().await;
    fx.write(T, vec![(Target::Insert, row(object(HEX), full_doc()))])
        .await;
    assert_eq!(
        fx.document(HEX).await,
        answered(full_doc(), HEX, T, T),
        "modelled and unknown fields"
    );
    fx.db.close().await;
}

#[test]
fn string_spellings_are_cast() {
    let texts = json!({"date": T.to_string(), "sgv": "120", "noise": "1", "utcOffset": "-300"});
    let numbers = json!({"date": T, "sgv": 120, "noise": 1, "utcOffset": -300});
    assert_eq!(row(object(HEX), texts), row(object(HEX), numbers));
    assert_eq!(
        row(object(HEX), json!({"date": "2026-01-15T09:00:00+01:00"})),
        row(object(HEX), json!({"date": T})),
        "an ISO date, and no utcOffset taken from it"
    );
}

/// mig-doc-005, mig-id-005: nothing is added to a bare document, not even `identifier` from a UUID `_id`.
#[tokio::test]
async fn nothing_is_computed_for_absent_fields() {
    let fx = fx().await;
    fx.write(
        T,
        vec![(Target::Insert, row(string(UUID), json!({"date": T})))],
    )
    .await;
    assert_eq!(
        fx.document(UUID).await,
        answered(json!({"date": T}), UUID, T, T)
    );
    fx.db.close().await;
}

#[test]
fn null_fields_are_absent() {
    let nulls: Map<String, Value> = map(full_doc())
        .into_iter()
        .filter(|(key, _)| key != "mills" && key != "nested")
        .map(|(key, value)| {
            let value = if key == "date" { value } else { Value::Null };
            (key, value)
        })
        .collect();
    assert_eq!(
        row(object(HEX), Value::Object(nulls)),
        row(object(HEX), json!({"date": T}))
    );
}

#[tokio::test]
async fn unknown_type_and_direction_keep_their_text() {
    let fx = fx().await;
    let doc = json!({"date": T, "type": "Sensor", "direction": "sideways"});
    fx.write(T, vec![(Target::Insert, row(object(HEX), doc.clone()))])
        .await;
    assert_eq!(fx.document(HEX).await, answered(doc, HEX, T, T));
    let kind: EntryKind = sqlx::query_scalar("SELECT kind FROM entries")
        .fetch_one(fx.pool())
        .await
        .expect("kind");
    assert_eq!(kind, EntryKind::Other);
    fx.db.close().await;
}

/// mig-src-005: a second clean-up would change the document. mig-id-005: an empty `identifier` stays empty.
#[tokio::test]
async fn text_is_kept_verbatim() {
    let fx = fx().await;
    let doc = json!({"date": T, "device": "<b>a</b> & b", "note": "<i>x</i>", "identifier": ""});
    fx.write(T, vec![(Target::Insert, row(object(HEX), doc.clone()))])
        .await;
    assert_eq!(fx.document(HEX).await, answered(doc, HEX, T, T));
    fx.db.close().await;
}

/// The engine passes these separately; none may end up among the unknown fields.
#[test]
fn identity_and_server_fields_are_not_document_fields() {
    let doc = json!({
        "_id": {"$oid": HEX}, "srvModified": "x", "srvCreated": 1, "isValid": "no", "date": T
    });
    assert_eq!(row(object(HEX), doc), row(object(HEX), json!({"date": T})));
}

/// Never stored at 1970 or "now", and `dateString` does not stand in for `date`.
#[test]
fn entry_without_a_date_is_a_missing_field() {
    let missing = Uncastable {
        field: "date",
        reason: UncastableReason::Missing,
    };
    assert_eq!(
        skip(json!({"sgv": 120, "dateString": "2026-01-15T08:00:00Z"})),
        missing
    );
    for date in [json!(null), json!(0), json!(0.0), json!("")] {
        assert_eq!(skip(json!({"date": date, "sgv": 120})), missing, "{date}");
    }
}

#[test]
fn empty_and_zero_date_string_and_sys_time_are_absent() {
    for absent in [json!(""), json!(0)] {
        assert_eq!(
            row(
                object(HEX),
                json!({"date": T, "dateString": absent, "sysTime": absent})
            ),
            row(object(HEX), json!({"date": T})),
            "{absent}"
        );
    }
}

#[test]
fn a_cast_failure_names_its_field() {
    use CastError::{NotABoolean, NotADate, NotANumber, NotText};
    for (field, err) in [
        ("date", NotADate),
        ("dateString", NotADate),
        ("sysTime", NotADate),
        ("utcOffset", NotANumber),
        ("identifier", NotText),
        ("type", NotText),
        ("sgv", NotANumber),
        ("mbg", NotANumber),
        ("direction", NotText),
        ("trend", NotANumber),
        ("trendRate", NotANumber),
        ("delta", NotANumber),
        ("noise", NotANumber),
        ("filtered", NotANumber),
        ("unfiltered", NotANumber),
        ("rssi", NotANumber),
        ("device", NotText),
        ("slope", NotANumber),
        ("intercept", NotANumber),
        ("scale", NotANumber),
        ("isCalibration", NotABoolean),
        ("id", NotText),
        ("app", NotText),
        ("subject", NotText),
        ("modifiedBy", NotText),
        ("isReadOnly", NotABoolean),
        ("readOnly", NotABoolean),
        ("readonly", NotABoolean),
    ] {
        let mut doc = map(json!({"date": T}));
        doc.insert(field.to_owned(), json!({"secret": "synthetic-value"}));
        let got = skip(Value::Object(doc));
        assert_eq!(got, cast(field, err));
        assert!(!format!("{got:?}").contains("synthetic"), "{got:?}");
    }
}

/// Text from the source can be in a path, so an unlisted one is never copied.
#[test]
fn an_unlisted_error_path_names_the_whole_document() {
    for path in [
        FieldPath::Document,
        FieldPath::At("synthetic.path".to_owned()),
    ] {
        let err = PipelineError::Field {
            path,
            reason: Reason::Invalid,
        };
        assert_eq!(
            uncastable(err),
            Uncastable {
                field: WHOLE_DOCUMENT,
                reason: UncastableReason::Invalid,
            }
        );
    }
}

#[test]
fn utc_offset_out_of_range_or_fractional_is_uncastable() {
    for (offset, err) in [
        (json!(1441), CastError::OutOfRange),
        (json!(-1441), CastError::OutOfRange),
        (json!(1_000_000), CastError::OutOfRange),
        (json!(60.5), CastError::NotWhole),
    ] {
        assert_eq!(
            skip(json!({"date": T, "utcOffset": offset})),
            cast("utcOffset", err),
            "{offset}"
        );
    }
}

#[test]
fn unknown_fields_over_a_cap_skip_the_document() {
    let over = Uncastable {
        field: WHOLE_DOCUMENT,
        reason: UncastableReason::OverCap,
    };
    assert_eq!(
        skip(json!({"date": T, "blob": "x".repeat(128 * 1024)})),
        over
    );
    let keys: Map<String, Value> = (0..257).map(|i| (format!("k{i}"), json!(0))).collect();
    assert_eq!(skip(json!({"date": T, "many": keys})), over);
}

// ---- find_stored ----

#[tokio::test]
async fn find_stored_matches_either_hex_case_and_other_text() {
    let fx = fx().await;
    let other = "65a4f0000000000000000002";
    let upper = other.to_ascii_uppercase();
    let written = fx
        .write(
            T,
            vec![
                (Target::Insert, row(object(HEX), json!({"date": T}))),
                (Target::Insert, row(string(&upper), json!({"date": T}))),
                (Target::Insert, row(string(UUID), json!({"date": T}))),
            ],
        )
        .await;
    let keys = [
        ns_id_lookup_key(HEX_UPPER),
        ns_id_lookup_key(&upper),
        ns_id_lookup_key(UUID),
        ns_id_lookup_key("unknown"),
    ];
    let keys: Vec<&str> = keys.iter().map(|key| key.as_ref()).collect();
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let mut found = find_stored(&mut conn, &keys).await.expect("find");
    found.sort_by_key(|stored| stored.entry_id);
    let found: Vec<_> = found
        .into_iter()
        .map(|stored| (stored.id_key, stored.entry_id, stored.ns_id))
        .collect();
    assert_eq!(
        found,
        [
            (HEX.to_owned(), written[0].0, object(HEX)),
            (other.to_owned(), written[1].0, string(&upper)),
            (UUID.to_owned(), written[2].0, string(UUID)),
        ]
    );
    assert_eq!(find_stored(&mut conn, &[]).await.expect("no keys"), []);
    drop(conn);
    fx.db.close().await;
}

// ---- write_in ----

/// mig-id-014: the stored document is the new one whole; fields the source removed are gone.
#[tokio::test]
async fn replace_removes_fields_the_source_removed() {
    let fx = fx().await;
    let [(id, _)] = fx
        .write(T, vec![(Target::Insert, row(object(HEX), full_doc()))])
        .await[..]
    else {
        panic!("one row")
    };
    let bare = json!({"date": T + 60_000});
    let replaced = fx
        .write(
            T + 10,
            vec![(Target::Replace(id), row(object(HEX), bare.clone()))],
        )
        .await;
    assert_eq!(replaced, [(id, T + 10)]);
    assert_eq!(fx.document(HEX).await, answered(bare, HEX, T + 10, T));

    fx.write(
        T + 20,
        vec![(Target::Replace(id), row(object(HEX), full_doc()))],
    )
    .await;
    assert_eq!(fx.document(HEX).await, answered(full_doc(), HEX, T + 20, T));
    fx.db.close().await;
}

#[tokio::test]
async fn replace_rewrites_the_id_and_its_kind() {
    let fx = fx().await;
    let doc = json!({"date": T});
    let [(id, _)] = fx
        .write(
            T,
            vec![(Target::Insert, row(string(HEX_UPPER), doc.clone()))],
        )
        .await[..]
    else {
        panic!("one row")
    };
    for (now, ns_id) in [(T + 10, object(HEX)), (T + 20, string(HEX_UPPER))] {
        fx.write(
            now,
            vec![(Target::Replace(id), row(ns_id.clone(), doc.clone()))],
        )
        .await;
        let mut conn = fx.pool().acquire().await.expect("acquire");
        let found = find_stored(&mut conn, &[HEX]).await.expect("find");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].entry_id, id);
        assert_eq!(found[0].ns_id, ns_id);
    }
    fx.db.close().await;
}

/// The statement cache size once every earlier statement on `conn` has finished (the ping waits for them).
async fn settled_cache_size(conn: &mut sqlx::SqliteConnection) -> usize {
    conn.ping().await.expect("ping");
    conn.cached_statements_size()
}

fn numbered_id(i: usize) -> String {
    format!("{i:024x}")
}

/// Inserts and replaces interleaved, each more than one statement: ids, stamps and values stay with their document.
#[tokio::test]
async fn mixed_batch_over_several_statements_keeps_input_order() {
    let fx = fx().await;
    let n = sql::replace_rows_per_chunk() + 3;
    assert!(n > sql::insert_rows_per_chunk());
    let numbered = |i: usize, sgv: usize| {
        row(
            object(&numbered_id(i)),
            json!({"date": T, "sgv": sgv, "n": sgv}),
        )
    };
    let stored = fx
        .write(
            T,
            (0..n).map(|i| (Target::Insert, numbered(i, 1))).collect(),
        )
        .await;
    let now = T + 100_000;
    // Document i: even ones replace stored row i / 2, odd ones are new.
    let rows = (0..2 * n)
        .map(|i| {
            let target = if i % 2 == 0 {
                Target::Replace(stored[i / 2].0)
            } else {
                Target::Insert
            };
            let id = if i % 2 == 0 { i / 2 } else { n + i };
            (target, numbered(id, i + 2))
        })
        .collect();
    let written = fx.write(now, rows).await;

    assert_eq!(written.len(), 2 * n);
    let found: Vec<(CoreId, i64, f64, i64, String)> = sqlx::query_as(
        "SELECT e.id, e.modified_at, e.sgv_mgdl, n.extra ->> '$.n', n.ns_id
         FROM entries e JOIN ns_entries n ON n.entry_id = e.id ORDER BY e.modified_at",
    )
    .fetch_all(fx.pool())
    .await
    .expect("rows");
    assert_eq!(found.len(), 2 * n);
    for (i, ((id, stamp), found)) in written.iter().zip(found).enumerate() {
        let sgv = i + 2;
        let ns_id = numbered_id(if i % 2 == 0 { i / 2 } else { n + i });
        assert_eq!(*stamp, now + i64::try_from(i).expect("small"));
        assert_eq!(
            found,
            (
                *id,
                *stamp,
                sgv as f64,
                i64::try_from(sgv).expect("small"),
                ns_id
            )
        );
    }
    fx.db.close().await;
}

fn replacement(entry_id: CoreId, i: usize) -> NsReplace {
    let ns_id = object(&numbered_id(i));
    NsReplace {
        entry_id,
        ns_id,
        patch: super::plan::NsPatch::default(),
        extra: crate::pipeline::extra::Extra::none(),
    }
}

/// A full replace statement stays in the statement cache, a partial one doesn't.
#[tokio::test]
async fn only_full_replace_statements_stay_cached() {
    let fx = fx().await;
    let n = sql::replace_rows_per_chunk() + 1;
    let rows = (0..n)
        .map(|i| {
            (
                Target::Insert,
                row(object(&numbered_id(i)), json!({"date": T})),
            )
        })
        .collect();
    let replaces: Vec<NsReplace> = fx
        .write(T, rows)
        .await
        .into_iter()
        .enumerate()
        .map(|(i, (id, _))| replacement(id, i))
        .collect();
    let mut tx = fx.begin().await;
    let cached = settled_cache_size(&mut tx).await;
    sql::replace_rows(&mut tx, &replaces)
        .await
        .expect("replace");
    assert_eq!(settled_cache_size(&mut tx).await, cached + 1);
    tx.rollback().await.expect("rollback");
    fx.db.close().await;
}

#[tokio::test]
async fn replace_of_a_missing_row_changes_nothing() {
    let fx = fx().await;
    let [(id, _)] = fx
        .write(T, vec![(Target::Insert, row(object(HEX), full_doc()))])
        .await[..]
    else {
        panic!("one row")
    };
    let missing = fx.ids.next_id();
    let mut tx = fx.begin().await;
    let err = fx
        .write_on(
            &mut tx,
            T + 10,
            vec![
                (Target::Replace(id), row(object(HEX), json!({"date": T}))),
                (
                    Target::Replace(missing),
                    row(string(UUID), json!({"date": T})),
                ),
            ],
        )
        .await
        .expect_err("missing row");
    assert!(
        matches!(err, NsEntriesError::Core(EntriesError::Missing)),
        "{err:?}"
    );
    tx.rollback().await.expect("rollback");
    assert_eq!(fx.document(HEX).await, answered(full_doc(), HEX, T, T));

    // The ns statement checks its own count too.
    let mut tx = fx.begin().await;
    let err = sql::replace_rows(&mut tx, &[replacement(id, 1), replacement(missing, 2)])
        .await
        .expect_err("missing ns row");
    assert!(
        matches!(err, NsEntriesError::Core(EntriesError::Missing)),
        "{err:?}"
    );
    tx.rollback().await.expect("rollback");
    assert_eq!(fx.document(HEX).await, answered(full_doc(), HEX, T, T));
    fx.db.close().await;
}

#[tokio::test]
async fn empty_batch_writes_nothing() {
    let fx = fx().await;
    assert_eq!(fx.write(T, vec![]).await, []);
    fx.db.close().await;
}

/// The two steps of an import write in one transaction: the source dates and the soft delete are what readers see.
#[tokio::test]
async fn write_then_restamp_gives_source_dates_and_soft_delete() {
    let fx = fx().await;
    let hex = |i| numbered_id(i);
    let doc = || json!({"date": T, "sgv": 120});
    let stored = fx
        .write(
            T,
            (0..2)
                .map(|i| (Target::Insert, row(object(&hex(i)), doc())))
                .collect(),
        )
        .await;

    let feed = ChangeFeed::new();
    let mut events = feed.subscribe();
    let mut tx = WriteTx::begin_for_tests(fx.pool(), feed.clone())
        .await
        .expect("begin");
    let targets = [
        Target::Replace(stored[0].0),
        Target::Replace(stored[1].0),
        Target::Insert,
        Target::Insert,
    ];
    let rows = targets
        .into_iter()
        .enumerate()
        .map(|(i, target)| (target, row(object(&hex(i)), doc())))
        .collect();
    let written = fx.write_on(&mut tx, T + 10, rows).await.expect("write");
    let (modified, created) = (T - 5_000, T - 9_000);
    // Documents 1 and 3 are `isValid: false` at the source.
    let stamps: Vec<ImportStamp> = written
        .iter()
        .enumerate()
        .map(|(i, (id, _))| ImportStamp {
            id: *id,
            modified_at: ImportModified::Set(Some(EpochMillis::new(modified))),
            server_created_at: Some(EpochMillis::new(created)),
            deleted_at: (i % 2 == 1).then_some(EpochMillis::new(modified)),
        })
        .collect();
    restamp(
        &mut tx,
        EpochMillis::new(T + 10),
        &DriftWarner::new(),
        Collection::Entries,
        &stamps,
    )
    .await
    .expect("restamp");
    // As the engine does: a soft delete is part of the run's one audit entry, not of a derived `write` row.
    tx.set_import_audit(ImportAudit::Recorded);
    tx.commit().await.expect("commit");

    let mut deleted = map(doc());
    deleted.insert("isValid".to_owned(), json!(false));
    let deleted = Value::Object(deleted);
    for (i, expected) in [doc(), deleted.clone(), doc(), deleted]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            fx.document(&hex(i)).await,
            answered(expected, &hex(i), modified, created),
            "document {i}"
        );
    }
    let ops: Vec<Op> = events
        .try_recv()
        .expect("one batch")
        .iter()
        .map(|event| event.op)
        .collect();
    assert_eq!(ops, [Op::Update, Op::Delete, Op::Create, Op::Delete]);
    fx.db.close().await;
}

// ---- query plans ----

async fn plan(pool: &SqlitePool, sql: &str, binds: usize) -> String {
    let mut query = sqlx::query_as::<_, (i64, i64, i64, String)>(sqlx::AssertSqlSafe(format!(
        "EXPLAIN QUERY PLAN {sql}"
    )));
    for _ in 0..binds {
        query = query.bind(Option::<i64>::None);
    }
    let rows = query.fetch_all(pool).await.expect("EXPLAIN QUERY PLAN");
    rows.into_iter()
        .map(|(_, _, _, detail)| detail)
        .collect::<Vec<_>>()
        .join("\n")
}

async fn assert_plans(pool: &SqlitePool) {
    let full = sql::replace_rows_per_chunk();
    for n in [full, full / 2, 1] {
        let chunk: Vec<NsReplace> = (0..n)
            .map(|i| replacement(CoreId::from_bytes([1; 16]), i))
            .collect();
        let plan = plan(
            pool,
            sql::replace_query(&chunk).sql().as_ref(),
            n * sql::replace_binds_per_row(),
        )
        .await;
        assert!(
            plan.contains("sqlite_autoindex_ns_entries_1 (entry_id=?)"),
            "{n} rows: {plan}"
        );
        assert!(!plan.contains("SCAN ns_entries"), "{n} rows: {plan}");
    }
    let find = plan(pool, sql::FIND_STORED_SQL, 1).await;
    assert!(
        find.contains("SEARCH n USING INDEX ns_entries_ns_id (ns_id_match=?)"),
        "{find}"
    );
}

#[tokio::test]
async fn replace_and_lookup_use_indexes_with_and_without_stats() {
    let fx = fx().await;
    let rows = (0..2_000)
        .map(|i| {
            (
                Target::Insert,
                row(object(&numbered_id(i)), json!({"date": T})),
            )
        })
        .collect();
    fx.write(T, rows).await;
    assert_plans(fx.pool()).await;
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    assert_plans(fx.pool()).await;
    fx.db.close().await;
}

#[test]
fn replace_statement_stays_below_the_bind_limit() {
    let binds = sql::replace_rows_per_chunk() * sql::replace_binds_per_row();
    assert!(binds <= t1scout_core::db::WRITE_BINDS_PER_STATEMENT);
}
