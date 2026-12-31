//! Treatments store tests. Store tests run on the shared migrated test database; each planner rule also has a
//! pure `plan_v1` twin.

use std::collections::HashSet;
use std::sync::Arc;

use bson::oid::ObjectId;
use serde_json::json;
use sqlx::{Row, SqlitePool};
use t1scout_core::change_feed::{ChangeFeed, Collection, Op};
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::db::{WRITE_BINDS_PER_STATEMENT, WriteTx};
use t1scout_core::glucose::{Glucose, GlucoseUnit};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::number::FiniteF64;
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};
use t1scout_core::treatments::{self as core, MAX_WRITE_TREATMENTS, TreatmentWrite};

use super::doc::{Dedup, Rule, V1TreatmentDoc};
use super::plan::{
    IdentHit, KeyNs, ObjectHit, WritePlan, distinct_rule1_identifiers, plan_v1,
    reset_rule3_lookups, rule3_lookups,
};
use super::query_seed::{
    EVERY_NS_ID, EVERY_NS_IDENTIFIER, every_ns_column_row, seed_every_ns_column,
};
use super::sql::{
    DELETE_LOOKUP_SQL, GET_BY_IDENTIFIER_SQL, GET_BY_MATCH_SQL, GET_BY_UUID_SQL,
    IDENT_BINDS_PER_KEY, NS_BINDS_PER_ROW, V1_DELETE_MATCH_SQL, V1_DELETE_UUID_SQL,
    build_fetch_keys_query, build_identifier_lookup_query, build_insert_query,
    build_object_lookup_query, build_replace_query, fetch_keys, ident_keys_per_chunk,
    insert_rows_per_chunk, lookup_identifiers, lookup_object_ids, modified_by_query, replace_rows,
    replace_rows_per_chunk, update_modified_by,
};
use super::*;
use crate::doc::{NsId, Sent, V3Delete};
use crate::ids::{NsIdSource, SentId, V1Id, is_uuid, ns_id_lookup_key};
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};
use t1scout_core::treatments::{KeyHit, TreatmentKey};

const T: i64 = 1_768_464_000_000;
const U: &str = "A1B2C3D4-0000-4000-8000-000000000001";
const U2: &str = "A1B2C3D4-0000-4000-8000-000000000002";
const O: &str = "65a4f0000000000000000001";
const G: &str = "69689e800000000000000001";
const V: &str = "legacy-ident-V";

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

fn doc(created: i64) -> V1TreatmentDoc {
    V1TreatmentDoc {
        dedup: Dedup::Standard,
        id: None,
        identifier: Sent::Absent,
        created_at: at(created),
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
        extra: extra(json!({})),
    }
}

fn ident_doc(created: i64, ident: &str) -> V1TreatmentDoc {
    V1TreatmentDoc {
        identifier: Sent::Value(txt(ident)),
        ..doc(created)
    }
}

fn companion(created: i64) -> V1TreatmentDoc {
    V1TreatmentDoc {
        dedup: Dedup::PreBolusCompanion,
        utc_offset: None,
        ..doc(created)
    }
}

struct Fx {
    db: TestDb,
    store: TreatmentsStore,
    clock: Clock,
    feed: ChangeFeed,
}

async fn fx() -> Fx {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T + 1000));
    let feed = ChangeFeed::new();
    let store = TreatmentsStore::new(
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
        docs: Vec<V1TreatmentDoc>,
    ) -> Result<Vec<WrittenTreatment>, NsTreatmentsError> {
        self.clock.set(EpochMillis::new(now));
        self.store
            .write_v1(t1scout_core::audit::test_audit_context(), docs)
            .await
    }

    async fn ok(&self, now: i64, docs: Vec<V1TreatmentDoc>) -> Vec<WrittenTreatment> {
        self.write(now, docs).await.expect("write")
    }

    async fn scalar(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(self.pool())
            .await
            .expect("scalar")
    }

    async fn rows(&self) -> i64 {
        let core = self.scalar("SELECT count(*) FROM treatments").await;
        assert_eq!(
            core,
            self.scalar("SELECT count(*) FROM ns_treatments").await
        );
        core
    }

    async fn last(&self) -> i64 {
        self.scalar("SELECT last FROM change_clock").await
    }

    async fn raw(
        &self,
        id: [u8; 16],
        ns_id: &str,
        kind: i64,
        identifier: Option<&str>,
        occurred_at: i64,
    ) {
        sqlx::query("INSERT INTO treatments (id, occurred_at) VALUES (?1, ?2)")
            .bind(id.to_vec())
            .bind(occurred_at)
            .execute(self.pool())
            .await
            .expect("core row");
        sqlx::query(
            "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, identifier) VALUES (?1, ?2, ?3, ?4)",
        )
        .bind(id.to_vec())
        .bind(ns_id)
        .bind(kind)
        .bind(identifier)
        .execute(self.pool())
        .await
        .expect("ns row");
    }

    async fn raw_fallback(&self, row: RawFallback<'_>) {
        sqlx::query(
            "INSERT INTO treatments (id, occurred_at, event_type, carbs, insulin, deleted_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .bind(row.id.to_vec())
        .bind(row.occurred_at)
        .bind(row.event_type)
        .bind(row.carbs)
        .bind(row.insulin)
        .bind(row.deleted_at)
        .execute(self.pool())
        .await
        .expect("core row");
        sqlx::query(
            "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, identifier, sync_identifier, \
             client_id, nsclient_id, client_ids_numeric) VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7)",
        )
        .bind(row.id.to_vec())
        .bind(row.ns_id)
        .bind(row.identifier)
        .bind(row.sync_identifier)
        .bind(row.client_id)
        .bind(row.nsclient_id)
        .bind(row.numeric)
        .execute(self.pool())
        .await
        .expect("ns row");
    }
}

fn plan(docs: &[V1TreatmentDoc], ident: Vec<IdentHit>, objects: Vec<ObjectHit>) -> WritePlan {
    plan_keys(docs, ident, objects, vec![], vec![])
}

fn plan_keys(
    docs: &[V1TreatmentDoc],
    ident: Vec<IdentHit>,
    objects: Vec<ObjectHit>,
    keys: Vec<KeyHit>,
    ns: Vec<KeyNs>,
) -> WritePlan {
    plan_v1(
        docs,
        ident,
        objects,
        keys,
        ns,
        &IdSource::sequence(T as u64, 1),
        &NsIdSource::sequence(1_768_464_000, 1),
    )
    .expect("plan")
}

fn key_hit(key: usize, id: CoreId, carbs: Option<f64>, insulin: Option<f64>) -> KeyHit {
    KeyHit {
        key,
        id,
        carbs: carbs.map(num),
        insulin: insulin.map(num),
    }
}

fn key_ns(id: CoreId, ns_id: &str, identifier: Option<&str>) -> KeyNs {
    KeyNs {
        treatment_id: id,
        ns_id: NsId::stored(ns_id.to_owned(), 0).expect("object id"),
        identifier: identifier.map(str::to_owned),
        sync_identifier: None,
        client_id: None,
        client_uuid: None,
        nsclient_id: None,
        client_ids_numeric: 0,
    }
}

fn ident_hit(
    index: usize,
    id: CoreId,
    ns_id: &str,
    kind: i64,
    identifier: Option<&str>,
) -> IdentHit {
    IdentHit {
        ident_index: index,
        treatment_id: id,
        ns_id: NsId::stored(ns_id.to_owned(), kind).expect("stored ns id"),
        identifier: identifier.map(str::to_owned),
    }
}

fn object_hit(id: CoreId, ns_id: &str, kind: i64, identifier: Option<&str>) -> ObjectHit {
    ObjectHit {
        treatment_id: id,
        ns_id: NsId::stored(ns_id.to_owned(), kind).expect("stored ns id"),
        identifier: identifier.map(str::to_owned),
    }
}

fn write_kind(plan: &WritePlan) -> Vec<&'static str> {
    plan.core
        .iter()
        .map(|w| match w {
            TreatmentWrite::Insert { .. } => "insert",
            TreatmentWrite::Replace { .. } => "replace",
        })
        .collect()
}

// ---- U1 / G3 ----

#[test]
fn v1_treatments_029_id_forms() {
    let mut ident = Sent::Absent;
    assert_eq!(V1Id::from_sent(SentId::Absent, &mut ident), Ok(None));
    assert_eq!(ident, Sent::Absent);

    let mut ident = Sent::Absent;
    assert_eq!(
        V1Id::from_sent(SentId::Text(U.to_owned()), &mut ident),
        Ok(None)
    );
    assert_eq!(ident, Sent::Value(txt(U)));

    let mut ident = Sent::Value(txt("x"));
    assert_eq!(
        V1Id::from_sent(SentId::Text(U.to_owned()), &mut ident),
        Ok(None)
    );
    assert_eq!(ident, Sent::Value(txt("x")));

    let mut ident = Sent::Absent;
    assert_eq!(
        V1Id::from_sent(
            SentId::Text("65A4F0000000000000000001".to_owned()),
            &mut ident
        ),
        Ok(Some(oid(O)))
    );
    assert_eq!(ident, Sent::Absent);

    let mut ident = Sent::Absent;
    assert_eq!(
        V1Id::from_sent(SentId::Oid(O.to_owned()), &mut ident),
        Ok(Some(oid(O)))
    );

    let mut ident = Sent::Absent;
    assert_eq!(
        V1Id::from_sent(SentId::Text(String::new()), &mut ident),
        Ok(None)
    );

    let mut ident = Sent::Absent;
    assert_eq!(
        V1Id::from_sent(SentId::Text("abc".to_owned()), &mut ident),
        Ok(None)
    );
    assert_eq!(ident, Sent::Value(txt("abc")));

    let mut ident = Sent::Absent;
    assert_eq!(V1Id::from_sent(SentId::Null, &mut ident), Ok(None));
    assert_eq!(V1Id::from_sent(SentId::Other, &mut ident), Ok(None));

    let mut ident = Sent::Absent;
    assert_eq!(
        V1Id::from_sent(
            SentId::Oid("zzzzzzzzzzzzzzzzzzzzzzzz".to_owned()),
            &mut ident
        ),
        Ok(None)
    );
    assert_eq!(ident, Sent::Absent);

    let mut ident = Sent::Absent;
    assert_eq!(
        V1Id::from_sent(
            SentId::Oid("65A4F0000000000000000001".to_owned()),
            &mut ident
        ),
        Ok(Some(oid(O)))
    );

    let mut ident = Sent::Value(txt(""));
    assert_eq!(
        V1Id::from_sent(SentId::Text(U.to_owned()), &mut ident),
        Ok(None)
    );
    assert_eq!(ident, Sent::Value(txt(U)));

    let mut ident = Sent::Null;
    assert_eq!(
        V1Id::from_sent(SentId::Text(U.to_owned()), &mut ident),
        Ok(None)
    );
    assert_eq!(ident, Sent::Value(txt(U)));

    let mut ident = Sent::Absent;
    assert!(V1Id::from_sent(SentId::Text("a".repeat(1025)), &mut ident).is_err());

    let mut ident = Sent::Value(txt("x"));
    assert_eq!(
        V1Id::from_sent(SentId::Text("a".repeat(1025)), &mut ident),
        Ok(None)
    );
    assert_eq!(ident, Sent::Value(txt("x")));
}

#[test]
fn is_uuid_matches_query_regex() {
    assert!(is_uuid(U));
    assert!(is_uuid(&U.to_ascii_lowercase()));
    assert!(is_uuid("00000000-0000-0000-0000-000000000000"));
    assert!(!is_uuid("A1B2C3D40000-4000-8000-000000000001"));
    assert!(!is_uuid(&format!("{{{U}}}")));
    assert!(!is_uuid(&format!("{U}\n")));
    assert!(!is_uuid(&U[..35]));
    assert!(!is_uuid(&format!("{U}0")));
    assert!(!is_uuid("A1B2C3D4-0000-4000-8000-00000000000g"));
    assert!(!is_uuid("A1B2C3D-40000-4000-8000-000000000001"));
    assert!(!is_uuid("A1B2C3D4000040008000000000000001ABCD"));
    assert!(!is_uuid("A1B2C3D4000040008000000000000001"));
    assert!(!is_uuid("{A1B2C3D4-0000-4000-8000-000000000001}"));
    assert!(!is_uuid("urn:uuid:A1B2C3D4-0000-4000-8000-000000000001"));
}

// ---- rules 1/2 store + planner ----

#[tokio::test]
async fn v1_treatments_027_1_identifier_replaces() {
    let fx = fx().await;
    let first = fx
        .ok(
            T + 1000,
            vec![V1TreatmentDoc {
                identifier: Sent::Value(txt(U)),
                event_type: Sent::Value(txt("Temporary Override")),
                duration: Some(num(60.0)),
                notes: Some(txt("x")),
                ..doc(T)
            }],
        )
        .await;
    assert!(first[0].created);
    assert_eq!(first[0].doc.created_at, at(T));
    let second = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                identifier: Sent::Value(txt(U)),
                event_type: Sent::Value(txt("Temporary Override")),
                duration: Some(num(30.0)),
                ..doc(T + 60_000)
            }],
        )
        .await;
    assert_eq!(fx.rows().await, 1);
    assert_eq!(second[0].ns_id, G);
    assert!(!second[0].created);
    assert_eq!(second[0].modified_at.get(), T + 2000);
    assert_eq!(
        second[0].server_created_at,
        Some(EpochMillis::new(T + 1000))
    );
    let row = fx.store.get_by_ns_id(G).await.expect("get");
    assert_eq!(row[0].core.values.occurred_at, at(T + 60_000));
    assert_eq!(row[0].core.values.duration_min, Some(num(30.0)));
    assert_eq!(row[0].core.values.notes, None);
    assert_eq!(
        row[0].core.server_created_at,
        Some(EpochMillis::new(T + 1000))
    );
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_1_identifier_replaces() {
    let first = plan(&[ident_doc(T, U)], vec![], vec![]);
    assert_eq!(write_kind(&first), ["insert"]);
    let id = match first.core[0] {
        TreatmentWrite::Insert { id, .. } => id,
        TreatmentWrite::Replace { .. } => panic!("insert"),
    };
    let second = plan(
        &[ident_doc(T + 60_000, U)],
        vec![ident_hit(0, id, G, 0, Some(U))],
        vec![],
    );
    assert_eq!(write_kind(&second), ["replace"]);
    assert!(!second.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_027_1_identifier_drops_id() {
    let fx = fx().await;
    let written = fx
        .ok(
            T + 1000,
            vec![V1TreatmentDoc {
                id: Some(oid(O)),
                identifier: Sent::Value(txt(U)),
                ..doc(T)
            }],
        )
        .await;
    assert_eq!(written[0].ns_id, G);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM ns_treatments WHERE ns_id_match = ?1")
        .bind(O)
        .fetch_one(fx.pool())
        .await
        .expect("count");
    assert_eq!(n, 0);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_1_identifier_drops_id() {
    let p = plan(
        &[V1TreatmentDoc {
            id: Some(oid(O)),
            identifier: Sent::Value(txt(U)),
            ..doc(T)
        }],
        vec![],
        vec![],
    );
    assert_eq!(p.slots[0].ns_id, G);
    assert_eq!(p.slots[0].rule, Rule::Identifier);
}

#[tokio::test]
async fn v1_treatments_027_1_identifier_matches_legacy_string_id() {
    let fx = fx().await;
    fx.raw([1; 16], U, 1, None, T).await;
    let written = fx
        .ok(
            T + 1000,
            vec![V1TreatmentDoc {
                identifier: Sent::Value(txt(U)),
                ..doc(T + 5)
            }],
        )
        .await;
    assert_eq!(fx.rows().await, 1);
    assert!(!written[0].created);
    assert_eq!(written[0].ns_id, U);
    assert_eq!(written[0].identifier.as_deref(), Some(U));
    let row = fx.store.get_by_ns_id(U).await.expect("get");
    assert_eq!(row[0].core.values.occurred_at, at(T + 5));
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_1_identifier_matches_legacy_string_id() {
    let id = CoreId::from_bytes([1; 16]);
    let p = plan(
        &[ident_doc(T + 5, U)],
        vec![ident_hit(0, id, U, 1, None)],
        vec![],
    );
    assert_eq!(write_kind(&p), ["replace"]);
    assert_eq!(p.slots[0].ns_id, U);
}

#[tokio::test]
async fn v1_treatments_027_1_row_matching_both_branches_is_one_candidate() {
    let fx = fx().await;
    fx.raw([1; 16], U, 1, Some(U), T).await;
    let written = fx
        .ok(
            T + 1000,
            vec![V1TreatmentDoc {
                identifier: Sent::Value(txt(U)),
                notes: Some(txt("b")),
                ..doc(T)
            }],
        )
        .await;
    assert_eq!(written.len(), 1);
    assert!(!written[0].created);
    assert_eq!(written[0].ns_id, U);
    assert_eq!(fx.rows().await, 1);
    let notes: Option<String> = sqlx::query_scalar("SELECT notes FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("notes");
    assert_eq!(notes.as_deref(), Some("b"));
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_1_row_matching_both_branches_is_one_candidate() {
    let id = CoreId::from_bytes([1; 16]);
    let p = plan(
        &[V1TreatmentDoc {
            identifier: Sent::Value(txt(U)),
            notes: Some(txt("b")),
            ..doc(T)
        }],
        vec![
            ident_hit(0, id, U, 1, Some(U)),
            ident_hit(0, id, U, 1, Some(U)),
        ],
        vec![],
    );
    assert_eq!(write_kind(&p), ["replace"]);
    assert_eq!(p.slots.len(), 1);
}

#[tokio::test]
async fn v1_treatments_027_1_unknown_identifier_inserts() {
    let fx = fx().await;
    let written = fx.ok(T + 1000, vec![ident_doc(T, U)]).await;
    assert_eq!(fx.rows().await, 1);
    assert!(written[0].created);
    assert_eq!(written[0].identifier.as_deref(), Some(U));
    assert_eq!(written[0].ns_id, G);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_1_unknown_identifier_inserts() {
    let p = plan(&[ident_doc(T, U)], vec![], vec![]);
    assert_eq!(write_kind(&p), ["insert"]);
    assert!(p.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_027_1_oldest_of_duplicate_identifiers() {
    let fx = fx().await;
    fx.raw([1; 16], "aaaaaaaaaaaaaaaaaaaaaaaa", 0, Some(U), T)
        .await;
    fx.raw([2; 16], "bbbbbbbbbbbbbbbbbbbbbbbb", 0, Some(U), T)
        .await;
    fx.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            identifier: Sent::Value(txt(U)),
            notes: Some(txt("n")),
            ..doc(T)
        }],
    )
    .await;
    let notes: Vec<(Vec<u8>, Option<String>)> =
        sqlx::query_as("SELECT id, notes FROM treatments ORDER BY id")
            .fetch_all(fx.pool())
            .await
            .expect("notes");
    assert_eq!(notes[0].0, [1; 16]);
    assert_eq!(notes[0].1.as_deref(), Some("n"));
    assert_eq!(notes[1].1, None);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_1_oldest_of_duplicate_identifiers() {
    let old = CoreId::from_bytes([1; 16]);
    let new = CoreId::from_bytes([2; 16]);
    let p = plan(
        &[ident_doc(T, U)],
        vec![
            ident_hit(0, new, "bbbbbbbbbbbbbbbbbbbbbbbb", 0, Some(U)),
            ident_hit(0, old, "aaaaaaaaaaaaaaaaaaaaaaaa", 0, Some(U)),
        ],
        vec![],
    );
    match &p.core[0] {
        TreatmentWrite::Replace { id, .. } => assert_eq!(*id, old),
        TreatmentWrite::Insert { .. } => panic!("replace"),
    }
}

#[tokio::test]
async fn v1_treatments_027_1_empty_identifier_falls_through() {
    let fx = fx().await;
    fx.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            id: Some(oid(O)),
            identifier: Sent::Value(txt("")),
            ..doc(T)
        }],
    )
    .await;
    let second = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                id: Some(oid(O)),
                identifier: Sent::Value(txt("")),
                notes: Some(txt("n")),
                ..doc(T)
            }],
        )
        .await;
    assert_eq!(second[0].rule, Rule::ObjectId);
    assert!(!second[0].created);
    let third = fx
        .ok(
            T + 3000,
            vec![V1TreatmentDoc {
                identifier: Sent::Value(txt("")),
                ..doc(T)
            }],
        )
        .await;
    assert_eq!(third[0].rule, Rule::Amounts);
    assert!(!third[0].created);
    assert_eq!(fx.rows().await, 1);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_1_empty_identifier_falls_through() {
    let docs = [V1TreatmentDoc {
        identifier: Sent::Value(txt("")),
        ..doc(T)
    }];
    assert!(distinct_rule1_identifiers(&docs).is_empty());
    assert!(!distinct_rule1_identifiers(&docs).contains(&""));
    let stored = CoreId::from_bytes([1; 16]);
    let second = plan_keys(
        &[V1TreatmentDoc {
            id: Some(oid(O)),
            identifier: Sent::Value(txt("")),
            notes: Some(txt("n")),
            ..doc(T)
        }],
        vec![],
        vec![object_hit(stored, O, 0, Some(""))],
        vec![],
        vec![],
    );
    assert_eq!(second.slots[0].rule, Rule::ObjectId);
    assert!(!second.slots[0].created);
    let third = plan_keys(
        &[V1TreatmentDoc {
            identifier: Sent::Value(txt("")),
            ..doc(T)
        }],
        vec![],
        vec![],
        vec![key_hit(0, stored, None, None)],
        vec![KeyNs {
            identifier: Some(String::new()),
            ..key_ns(stored, O, Some(""))
        }],
    );
    assert_eq!(third.slots[0].rule, Rule::Amounts);
    assert!(!third.slots[0].created);
}

#[tokio::test]
async fn lookup_identifiers_empty_runs_no_statement() {
    let db = test_db::open().await;
    sqlx::query("DROP TABLE ns_treatments")
        .execute(&db.pool)
        .await
        .expect("drop");
    {
        let mut conn = db.pool.acquire().await.expect("acquire");
        let hits = lookup_identifiers(&mut conn, &[])
            .await
            .expect("empty lookup");
        assert!(hits.is_empty());
        let err = lookup_identifiers(&mut conn, &["x"])
            .await
            .expect_err("statement against missing table");
        assert!(err.to_string().contains("ns_treatments"), "{err}");
    }
    db.close().await;
}

#[tokio::test]
async fn lookup_rows_read_every_column() {
    let fx = fx().await;
    let object_id = CoreId::from_bytes([1; 16]);
    let legacy_id = CoreId::from_bytes([2; 16]);
    let keys_id = CoreId::from_bytes([3; 16]);
    const OBJECT_NS: &str = "65a4f00000000000000000c1";
    const LEGACY_NS: &str = "legacy-ns-row";
    const KEYS_NS: &str = "65a4f00000000000000000c3";
    const OBJECT_IDENT: &str = "ident-object";
    const KEYS_IDENT: &str = "ident-keys";
    const LEGACY_IDENT: &str = "ident-legacy";
    const LEGACY_SYNC: &str = "sync-legacy";

    sqlx::query("INSERT INTO treatments (id, occurred_at) VALUES (?1, ?2), (?3, ?4), (?5, ?6)")
        .bind(object_id.as_bytes().to_vec())
        .bind(T)
        .bind(legacy_id.as_bytes().to_vec())
        .bind(T + 1)
        .bind(keys_id.as_bytes().to_vec())
        .bind(T + 2)
        .execute(fx.pool())
        .await
        .expect("core rows");
    sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, identifier, sync_identifier) \
         VALUES (?1, ?2, 0, ?3, NULL), (?4, ?5, 1, ?6, ?7)",
    )
    .bind(object_id.as_bytes().to_vec())
    .bind(OBJECT_NS)
    .bind(OBJECT_IDENT)
    .bind(legacy_id.as_bytes().to_vec())
    .bind(LEGACY_NS)
    .bind(LEGACY_IDENT)
    .bind(LEGACY_SYNC)
    .execute(fx.pool())
    .await
    .expect("ident rows");
    sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, identifier, sync_identifier, \
         client_id, client_uuid, nsclient_id, client_ids_numeric) \
         VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, ?8)",
    )
    .bind(keys_id.as_bytes().to_vec())
    .bind(KEYS_NS)
    .bind(KEYS_IDENT)
    .bind("sync-keys")
    .bind("client-keys")
    .bind("uuid-keys")
    .bind("nsclient-keys")
    .bind(15_i64)
    .execute(fx.pool())
    .await
    .expect("keys row");

    let mut conn = fx.pool().acquire().await.expect("acquire");
    let ident_hits = lookup_identifiers(&mut conn, &[OBJECT_IDENT, LEGACY_NS])
        .await
        .expect("ident lookup");
    let ident_hit_kind0 = IdentHit {
        ident_index: 0,
        treatment_id: object_id,
        ns_id: NsId::stored(OBJECT_NS.to_owned(), 0).expect("object ns id"),
        identifier: Some(OBJECT_IDENT.to_owned()),
    };
    let ident_hit_kind1 = IdentHit {
        ident_index: 1,
        treatment_id: legacy_id,
        ns_id: NsId::stored(LEGACY_NS.to_owned(), 1).expect("legacy ns id"),
        identifier: Some(LEGACY_IDENT.to_owned()),
    };
    assert_eq!(ident_hits.len(), 2);
    assert!(ident_hits.contains(&ident_hit_kind0), "{ident_hits:?}");
    assert!(ident_hits.contains(&ident_hit_kind1), "{ident_hits:?}");

    let object_hits = lookup_object_ids(&mut conn, &[OBJECT_NS.to_owned(), LEGACY_NS.to_owned()])
        .await
        .expect("object lookup");
    let object_kind0 = ObjectHit {
        treatment_id: object_id,
        ns_id: NsId::stored(OBJECT_NS.to_owned(), 0).expect("object ns id"),
        identifier: Some(OBJECT_IDENT.to_owned()),
    };
    let object_kind1 = ObjectHit {
        treatment_id: legacy_id,
        ns_id: NsId::stored(LEGACY_NS.to_owned(), 1).expect("legacy ns id"),
        identifier: Some(LEGACY_IDENT.to_owned()),
    };
    assert_eq!(object_hits.len(), 2);
    assert!(object_hits.contains(&object_kind0), "{object_hits:?}");
    assert!(object_hits.contains(&object_kind1), "{object_hits:?}");

    let key_rows = fetch_keys(&mut conn, &[keys_id]).await.expect("fetch keys");
    assert_eq!(
        key_rows,
        vec![KeyNs {
            treatment_id: keys_id,
            ns_id: NsId::stored(KEYS_NS.to_owned(), 0).expect("keys ns id"),
            identifier: Some(KEYS_IDENT.to_owned()),
            sync_identifier: Some("sync-keys".to_owned()),
            client_id: Some("client-keys".to_owned()),
            client_uuid: Some("uuid-keys".to_owned()),
            nsclient_id: Some("nsclient-keys".to_owned()),
            client_ids_numeric: 15,
        }]
    );
    drop(conn);
    fx.db.close().await;
}

#[tokio::test]
async fn v1_treatments_027_1_posted_id_does_not_touch_its_row() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![ident_doc(T, U)]).await;
    fx.ok(
        T + 2000,
        vec![V1TreatmentDoc {
            id: Some(oid(O)),
            notes: Some(txt("s")),
            ..doc(T)
        }],
    )
    .await;
    fx.ok(
        T + 3000,
        vec![V1TreatmentDoc {
            id: Some(oid(O)),
            identifier: Sent::Value(txt(U)),
            notes: Some(txt("r")),
            ..doc(T)
        }],
    )
    .await;
    assert_eq!(fx.rows().await, 2);
    let s = fx.store.get_by_ns_id(O).await.expect("get");
    assert_eq!(
        s[0].core.values.notes.as_ref().map(BoundedText::as_str),
        Some("s")
    );
    let r = fx.store.get_by_ns_id(G).await.expect("get");
    assert_eq!(
        r[0].core.values.notes.as_ref().map(BoundedText::as_str),
        Some("r")
    );
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_1_posted_id_does_not_touch_its_row() {
    let r = CoreId::from_bytes([1; 16]);
    let s = CoreId::from_bytes([2; 16]);
    let p = plan(
        &[V1TreatmentDoc {
            id: Some(oid(O)),
            identifier: Sent::Value(txt(U)),
            notes: Some(txt("r")),
            ..doc(T)
        }],
        vec![ident_hit(0, r, G, 0, Some(U))],
        vec![object_hit(s, O, 0, None)],
    );
    match &p.core[0] {
        TreatmentWrite::Replace { id, .. } => assert_eq!(*id, r),
        TreatmentWrite::Insert { .. } => panic!("replace R"),
    }
}

#[tokio::test]
async fn v1_treatments_027_2_object_id_replaces() {
    let fx = fx().await;
    fx.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            id: Some(oid(O)),
            event_type: Sent::Value(txt("Meal Bolus")),
            carbs: Some(num(30.0)),
            insulin: Some(num(2.5)),
            notes: Some(txt("lunch")),
            ..doc(T)
        }],
    )
    .await;
    let written = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                id: Some(oid("65A4F0000000000000000001")),
                event_type: Sent::Value(txt("Meal Bolus")),
                carbs: Some(num(40.0)),
                ..doc(T + 60_000)
            }],
        )
        .await;
    assert_eq!(fx.rows().await, 1);
    assert_eq!(written[0].ns_id, O);
    assert!(!written[0].created);
    assert_eq!(
        written[0].server_created_at,
        Some(EpochMillis::new(T + 1000))
    );
    let row = fx.store.get_by_ns_id(O).await.expect("get");
    assert_eq!(row[0].core.values.carbs, Some(num(40.0)));
    assert_eq!(row[0].core.values.insulin, None);
    assert_eq!(row[0].core.values.notes, None);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_2_object_id_replaces() {
    let id = CoreId::from_bytes([1; 16]);
    let p = plan(
        &[V1TreatmentDoc {
            id: Some(oid("65A4F0000000000000000001")),
            carbs: Some(num(40.0)),
            ..doc(T)
        }],
        vec![],
        vec![object_hit(id, O, 0, None)],
    );
    assert_eq!(write_kind(&p), ["replace"]);
    assert_eq!(p.slots[0].ns_id, O);
}

#[tokio::test]
async fn v1_treatments_042_unknown_object_id_inserts() {
    let fx = fx().await;
    let written = fx
        .ok(
            T + 1000,
            vec![V1TreatmentDoc {
                id: Some(oid("65a4f0000000000000000002")),
                ..doc(T)
            }],
        )
        .await;
    assert!(written[0].created);
    assert_eq!(written[0].ns_id, "65a4f0000000000000000002");
    let kind: i64 = sqlx::query_scalar("SELECT id_kind FROM ns_treatments")
        .fetch_one(fx.pool())
        .await
        .expect("kind");
    assert_eq!(kind, 0);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_042_unknown_object_id_inserts() {
    let p = plan(
        &[V1TreatmentDoc {
            id: Some(oid("65a4f0000000000000000002")),
            ..doc(T)
        }],
        vec![],
        vec![],
    );
    assert_eq!(p.slots[0].rule, Rule::ObjectId);
    assert!(p.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_027_2_object_id_takes_over_string_form() {
    let fx = fx().await;
    fx.raw([1; 16], "65A4F0000000000000000003", 1, None, T)
        .await;
    let written = fx
        .ok(
            T + 1000,
            vec![V1TreatmentDoc {
                id: Some(oid("65a4f0000000000000000003")),
                ..doc(T)
            }],
        )
        .await;
    assert_eq!(fx.rows().await, 1);
    assert_eq!(written[0].row, CoreId::from_bytes([1; 16]));
    let row = sqlx::query("SELECT ns_id, id_kind FROM ns_treatments")
        .fetch_one(fx.pool())
        .await
        .expect("ns");
    let ns_id: String = row.get("ns_id");
    let kind: i64 = row.get("id_kind");
    assert_eq!(ns_id, "65a4f0000000000000000003");
    assert_eq!(kind, 0);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_2_object_id_takes_over_string_form() {
    let id = CoreId::from_bytes([1; 16]);
    let p = plan(
        &[V1TreatmentDoc {
            id: Some(oid("65a4f0000000000000000003")),
            ..doc(T)
        }],
        vec![],
        vec![object_hit(id, "65A4F0000000000000000003", 1, None)],
    );
    assert_eq!(p.slots[0].ns_id, "65a4f0000000000000000003");
}

#[tokio::test]
async fn v1_treatments_028_id_replace_carries_identifier() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![ident_doc(T, U)]).await;
    let first = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                id: Some(oid(G)),
                notes: Some(txt("n")),
                ..doc(T)
            }],
        )
        .await;
    assert_eq!(first[0].identifier.as_deref(), Some(U));
    let second = fx
        .ok(
            T + 3000,
            vec![V1TreatmentDoc {
                id: Some(oid(G)),
                identifier: Sent::Null,
                ..doc(T)
            }],
        )
        .await;
    assert_eq!(second[0].identifier.as_deref(), Some(U));
    let third = fx
        .ok(
            T + 4000,
            vec![V1TreatmentDoc {
                id: Some(oid(G)),
                identifier: Sent::Value(txt("")),
                ..doc(T)
            }],
        )
        .await;
    assert_eq!(third[0].identifier.as_deref(), Some(""));
    let stored: Option<String> = sqlx::query_scalar("SELECT identifier FROM ns_treatments")
        .fetch_one(fx.pool())
        .await
        .expect("identifier");
    assert_eq!(stored.as_deref(), Some(""));
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_028_id_replace_carries_identifier() {
    let id = CoreId::from_bytes([1; 16]);
    let carried = plan(
        &[V1TreatmentDoc {
            id: Some(oid(G)),
            identifier: Sent::Null,
            ..doc(T)
        }],
        vec![],
        vec![object_hit(id, G, 0, Some(U))],
    );
    assert_eq!(carried.slots[0].identifier.as_deref(), Some(U));
    let emptied = plan(
        &[V1TreatmentDoc {
            id: Some(oid(G)),
            identifier: Sent::Value(txt("")),
            ..doc(T)
        }],
        vec![],
        vec![object_hit(id, G, 0, Some(U))],
    );
    assert_eq!(emptied.slots[0].identifier.as_deref(), Some(""));
}

#[tokio::test]
async fn v1_treatments_029_loop_override_round_trip() {
    let fx = fx().await;
    let mut ident = Sent::Absent;
    let id = V1Id::from_sent(SentId::Text(U.to_owned()), &mut ident).expect("uuid");
    assert_eq!(id, None);
    fx.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            identifier: ident,
            event_type: Sent::Value(txt("Temporary Override")),
            duration: Some(num(60.0)),
            extra: extra(json!({"reason": "synthetic"})),
            ..doc(T)
        }],
    )
    .await;
    fx.ok(
        T + 2000,
        vec![V1TreatmentDoc {
            identifier: Sent::Value(txt(U)),
            event_type: Sent::Value(txt("Temporary Override")),
            duration: Some(num(30.0)),
            ..doc(T)
        }],
    )
    .await;
    assert_eq!(fx.rows().await, 1);
    let row = fx.store.get_by_ns_id(U).await.expect("get");
    assert_eq!(row.len(), 1);
    assert_eq!(row[0].ns.ns_id, G);
    assert_eq!(row[0].ns.id_kind, 0);
    assert_eq!(row[0].ns.identifier.as_deref(), Some(U));
    assert_eq!(row[0].core.values.duration_min, Some(num(30.0)));
    assert_eq!(row[0].ns.extra, None);
    assert_eq!(
        fx.store
            .get_by_ns_id("69689E800000000000000001")
            .await
            .expect("hex")
            .len(),
        1
    );
    assert!(
        fx.store
            .get_by_ns_id("a1b2c3d4-0000-4000-8000-000000000001")
            .await
            .expect("lower uuid")
            .is_empty()
    );
    fx.db.close().await;
}

#[tokio::test]
async fn v1_treatments_028_replace_drops_unsent_fields_and_extra() {
    let fx = fx().await;
    fx.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            id: Some(oid(O)),
            carbs: Some(num(30.0)),
            notes: Some(txt("x")),
            entered_by: Sent::Value(txt("synthetic-tester")),
            glucose: Some(Glucose::new(num(5.5), GlucoseUnit::MmolL).expect("glucose")),
            units: Sent::Value(txt("mmol")),
            extra: extra(json!({"insulinType": "Fiasp"})),
            ..doc(T)
        }],
    )
    .await;
    fx.ok(
        T + 2000,
        vec![V1TreatmentDoc {
            id: Some(oid(O)),
            carbs: Some(num(30.0)),
            ..doc(T)
        }],
    )
    .await;
    let row = fx.store.get_by_ns_id(O).await.expect("get");
    assert_eq!(row[0].core.values.notes, None);
    assert_eq!(row[0].core.values.author, None);
    assert_eq!(row[0].core.values.glucose, None);
    assert_eq!(row[0].ns.units_text, None);
    assert_eq!(row[0].ns.extra, None);
    assert_eq!(
        row[0].core.server_created_at,
        Some(EpochMillis::new(T + 1000))
    );
    assert_eq!(row[0].core.modified_at, Some(EpochMillis::new(T + 2000)));

    sqlx::query("UPDATE ns_treatments SET nsclient_id = '42', client_ids_numeric = 8")
        .execute(fx.pool())
        .await
        .expect("numeric id");
    fx.ok(
        T + 3000,
        vec![V1TreatmentDoc {
            id: Some(oid(O)),
            ..doc(T)
        }],
    )
    .await;
    let nsclient: Option<String> = sqlx::query_scalar("SELECT nsclient_id FROM ns_treatments")
        .fetch_one(fx.pool())
        .await
        .expect("nsclient");
    let mask: i64 = sqlx::query_scalar("SELECT client_ids_numeric FROM ns_treatments")
        .fetch_one(fx.pool())
        .await
        .expect("mask");
    assert_eq!(nsclient, None);
    assert_eq!(mask, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn v1_treatments_028_import_keeps_absent_srv_created() {
    let fx = fx().await;
    fx.raw([1; 16], O, 0, None, T).await;
    let written = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                id: Some(oid(O)),
                ..doc(T)
            }],
        )
        .await;
    assert_eq!(written[0].server_created_at, None);
    let row = fx.store.get_by_ns_id(O).await.expect("get");
    assert_eq!(row[0].core.modified_at, Some(EpochMillis::new(T + 2000)));
    assert_eq!(row[0].core.server_created_at, None);
    fx.db.close().await;
}

#[tokio::test]
async fn replace_restores_soft_deleted() {
    let fx = fx().await;
    fx.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            id: Some(oid(O)),
            is_valid: Sent::Value(false),
            ..doc(T)
        }],
    )
    .await;
    fx.ok(
        T + 2000,
        vec![V1TreatmentDoc {
            id: Some(oid(O)),
            ..doc(T)
        }],
    )
    .await;
    let deleted: Option<i64> = sqlx::query_scalar("SELECT deleted_at FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("deleted");
    assert_eq!(deleted, None);
    fx.ok(
        T + 3000,
        vec![V1TreatmentDoc {
            id: Some(oid(O)),
            is_valid: Sent::Value(false),
            ..doc(T)
        }],
    )
    .await;
    let deleted: Option<i64> = sqlx::query_scalar("SELECT deleted_at FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("deleted");
    assert_eq!(deleted, Some(T + 3000));
    fx.ok(
        T + 4000,
        vec![V1TreatmentDoc {
            id: Some(oid(O)),
            is_valid: Sent::Value(false),
            ..doc(T)
        }],
    )
    .await;
    let deleted: Option<i64> = sqlx::query_scalar("SELECT deleted_at FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("deleted");
    assert_eq!(deleted, Some(T + 3000));
    fx.db.close().await;
}

// ---- in-batch ----

#[tokio::test]
async fn v1_treatments_027_in_batch_identifier_twice() {
    let fx = fx().await;
    let written = fx
        .ok(
            T + 1000,
            vec![
                V1TreatmentDoc {
                    identifier: Sent::Value(txt(U)),
                    notes: Some(txt("a")),
                    ..doc(T)
                },
                V1TreatmentDoc {
                    identifier: Sent::Value(txt(U)),
                    notes: Some(txt("b")),
                    ..doc(T)
                },
            ],
        )
        .await;
    assert_eq!(fx.rows().await, 1);
    assert!(written[0].created);
    assert!(!written[1].created);
    assert_eq!(written[0].ns_id, written[1].ns_id);
    assert_eq!(written[0].modified_at, written[1].modified_at);
    assert_eq!(written[0].modified_at.get(), T + 1000);
    assert_eq!(
        written[0].server_created_at,
        Some(EpochMillis::new(T + 1000))
    );
    assert_eq!(
        written[1].server_created_at,
        Some(EpochMillis::new(T + 1000))
    );
    assert_eq!(fx.last().await, T + 1000);
    let notes: Option<String> = sqlx::query_scalar("SELECT notes FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("notes");
    assert_eq!(notes.as_deref(), Some("b"));
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_in_batch_identifier_twice() {
    let p = plan(
        &[
            V1TreatmentDoc {
                identifier: Sent::Value(txt(U)),
                notes: Some(txt("a")),
                ..doc(T)
            },
            V1TreatmentDoc {
                identifier: Sent::Value(txt(U)),
                notes: Some(txt("b")),
                ..doc(T)
            },
        ],
        vec![],
        vec![],
    );
    assert_eq!(write_kind(&p), ["insert"]);
    assert!(p.slots[0].created);
    assert!(!p.slots[1].created);
}

#[tokio::test]
async fn v1_treatments_027_in_batch_object_id_twice() {
    let fx = fx().await;
    let written = fx
        .ok(
            T + 1000,
            vec![
                V1TreatmentDoc {
                    id: Some(oid(O)),
                    notes: Some(txt("a")),
                    ..doc(T)
                },
                V1TreatmentDoc {
                    id: Some(oid("65A4F0000000000000000001")),
                    notes: Some(txt("b")),
                    ..doc(T)
                },
            ],
        )
        .await;
    assert_eq!(fx.rows().await, 1);
    assert!(written[0].created);
    assert!(!written[1].created);
    assert_eq!(written[0].ns_id, O);
    let kind: i64 = sqlx::query_scalar("SELECT id_kind FROM ns_treatments")
        .fetch_one(fx.pool())
        .await
        .expect("kind");
    assert_eq!(kind, 0);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_in_batch_object_id_twice() {
    let p = plan(
        &[
            V1TreatmentDoc {
                id: Some(oid(O)),
                notes: Some(txt("a")),
                ..doc(T)
            },
            V1TreatmentDoc {
                id: Some(oid("65A4F0000000000000000001")),
                notes: Some(txt("b")),
                ..doc(T)
            },
        ],
        vec![],
        vec![],
    );
    assert_eq!(write_kind(&p), ["insert"]);
}

#[tokio::test]
async fn v1_treatments_027_in_batch_identifier_then_id_same_row() {
    let fx = fx().await;
    fx.raw([1; 16], O, 0, Some(U), T).await;
    let written = fx
        .ok(
            T + 2000,
            vec![
                V1TreatmentDoc {
                    identifier: Sent::Value(txt(U)),
                    notes: Some(txt("a")),
                    ..doc(T)
                },
                V1TreatmentDoc {
                    id: Some(oid(O)),
                    notes: Some(txt("b")),
                    ..doc(T)
                },
            ],
        )
        .await;
    assert_eq!(fx.rows().await, 1);
    assert_eq!(written[0].row, written[1].row);
    assert!(!written[0].created && !written[1].created);
    assert_eq!(written[0].modified_at, written[1].modified_at);
    let row = fx.store.get_by_ns_id(O).await.expect("get");
    assert_eq!(
        row[0].core.values.notes.as_ref().map(BoundedText::as_str),
        Some("b")
    );
    assert_eq!(row[0].ns.identifier.as_deref(), Some(U));
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_in_batch_identifier_then_id_same_row() {
    let id = CoreId::from_bytes([1; 16]);
    let p = plan(
        &[
            V1TreatmentDoc {
                identifier: Sent::Value(txt(U)),
                notes: Some(txt("a")),
                ..doc(T)
            },
            V1TreatmentDoc {
                id: Some(oid(O)),
                notes: Some(txt("b")),
                ..doc(T)
            },
        ],
        vec![ident_hit(0, id, O, 0, Some(U))],
        vec![object_hit(id, O, 0, Some(U))],
    );
    assert_eq!(write_kind(&p), ["replace"]);
    assert_eq!(p.slots[0].identifier.as_deref(), Some(U));
    assert_eq!(p.slots[1].identifier.as_deref(), Some(U));
}

#[tokio::test]
async fn v1_treatments_027_in_batch_follows_planned_identifier() {
    let fx = fx().await;
    fx.raw([1; 16], O, 0, Some(U), T).await;
    let written = fx
        .ok(
            T + 2000,
            vec![
                V1TreatmentDoc {
                    id: Some(oid(O)),
                    identifier: Sent::Value(txt("")),
                    ..doc(T)
                },
                V1TreatmentDoc {
                    identifier: Sent::Value(txt(U)),
                    notes: Some(txt("n")),
                    ..doc(T)
                },
            ],
        )
        .await;
    assert_eq!(fx.rows().await, 2);
    assert!(!written[0].created);
    assert!(written[1].created);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_in_batch_follows_planned_identifier() {
    let id = CoreId::from_bytes([1; 16]);
    let p = plan(
        &[
            V1TreatmentDoc {
                id: Some(oid(O)),
                identifier: Sent::Value(txt("")),
                ..doc(T)
            },
            V1TreatmentDoc {
                identifier: Sent::Value(txt(U)),
                notes: Some(txt("n")),
                ..doc(T)
            },
        ],
        vec![],
        vec![object_hit(id, O, 0, Some(U))],
    );
    assert_eq!(write_kind(&p), ["replace", "insert"]);
}

#[tokio::test]
async fn v1_treatments_028_in_batch_carry_uses_planned_state() {
    let fx = fx().await;
    fx.raw([1; 16], O, 0, Some(V), T).await;
    fx.ok(
        T + 2000,
        vec![
            V1TreatmentDoc {
                id: Some(oid(O)),
                identifier: Sent::Value(txt("")),
                ..doc(T)
            },
            V1TreatmentDoc {
                id: Some(oid(O)),
                ..doc(T)
            },
        ],
    )
    .await;
    assert_eq!(fx.rows().await, 1);
    let ident: Option<String> = sqlx::query_scalar("SELECT identifier FROM ns_treatments")
        .fetch_one(fx.pool())
        .await
        .expect("identifier");
    assert_eq!(ident.as_deref(), Some(""));
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_028_in_batch_carry_uses_planned_state() {
    let id = CoreId::from_bytes([1; 16]);
    let p = plan(
        &[
            V1TreatmentDoc {
                id: Some(oid(O)),
                identifier: Sent::Value(txt("")),
                ..doc(T)
            },
            V1TreatmentDoc {
                id: Some(oid(O)),
                ..doc(T)
            },
        ],
        vec![],
        vec![object_hit(id, O, 0, Some(V))],
    );
    assert_eq!(p.slots[1].identifier.as_deref(), Some(""));
}

#[tokio::test]
async fn v1_treatments_027_1_in_batch_oldest_candidate_wins() {
    let fx = fx().await;
    fx.raw([1; 16], "aaaaaaaaaaaaaaaaaaaaaaaa", 0, Some(U), T)
        .await;
    fx.raw([2; 16], O, 0, Some(U), T).await;
    let written = fx
        .ok(
            T + 1000,
            vec![
                V1TreatmentDoc {
                    id: Some(oid(O)),
                    notes: Some(txt("a")),
                    ..doc(T)
                },
                V1TreatmentDoc {
                    identifier: Sent::Value(txt(U)),
                    notes: Some(txt("b")),
                    ..doc(T)
                },
            ],
        )
        .await;
    assert_eq!(fx.rows().await, 2);
    assert_eq!(written[0].row, CoreId::from_bytes([2; 16]));
    assert_eq!(written[1].row, CoreId::from_bytes([1; 16]));
    assert!(!written[0].created && !written[1].created);
    assert_eq!(written[0].identifier.as_deref(), Some(U));
    assert_ne!(written[0].modified_at, written[1].modified_at);
    let notes_new: Option<String> =
        sqlx::query_scalar("SELECT notes FROM treatments WHERE id = ?1")
            .bind([2u8; 16].to_vec())
            .fetch_one(fx.pool())
            .await
            .expect("new");
    assert_eq!(notes_new.as_deref(), Some("a"));
    let ident_new: Option<String> =
        sqlx::query_scalar("SELECT identifier FROM ns_treatments WHERE treatment_id = ?1")
            .bind([2u8; 16].to_vec())
            .fetch_one(fx.pool())
            .await
            .expect("new ident");
    assert_eq!(ident_new.as_deref(), Some(U));
    let notes_old: Option<String> =
        sqlx::query_scalar("SELECT notes FROM treatments WHERE id = ?1")
            .bind([1u8; 16].to_vec())
            .fetch_one(fx.pool())
            .await
            .expect("old");
    assert_eq!(notes_old.as_deref(), Some("b"));
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_1_in_batch_oldest_candidate_wins() {
    let old = CoreId::from_bytes([1; 16]);
    let new = CoreId::from_bytes([2; 16]);
    let p = plan(
        &[
            V1TreatmentDoc {
                id: Some(oid(O)),
                notes: Some(txt("a")),
                ..doc(T)
            },
            V1TreatmentDoc {
                identifier: Sent::Value(txt(U)),
                notes: Some(txt("b")),
                ..doc(T)
            },
        ],
        vec![
            ident_hit(0, old, "aaaaaaaaaaaaaaaaaaaaaaaa", 0, Some(U)),
            ident_hit(0, new, O, 0, Some(U)),
        ],
        vec![object_hit(new, O, 0, Some(U))],
    );
    assert_eq!(p.slots[0].row, 0);
    assert_eq!(p.slots[1].row, 1);
    assert_eq!(p.slots[0].identifier.as_deref(), Some(U));
    match (&p.core[0], &p.core[1]) {
        (
            TreatmentWrite::Replace {
                id: a,
                values: first,
                ..
            },
            TreatmentWrite::Replace { id: b, .. },
        ) => {
            assert_eq!(*a, new);
            assert_eq!(*b, old);
            assert_eq!(first.notes.as_ref().map(BoundedText::as_str), Some("a"));
        }
        _ => panic!("two replaces"),
    }
    match &p.ns[0] {
        super::plan::NsWrite::Replace { columns, .. } => {
            assert_eq!(columns.identifier.as_deref(), Some(U));
        }
        _ => panic!("replace"),
    }
}

#[tokio::test]
async fn v1_treatments_027_1_identifier_nul_compares_exactly() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![ident_doc(T, "a\0")]).await;
    let second = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                identifier: Sent::Value(txt("a\0")),
                notes: Some(txt("n")),
                ..doc(T)
            }],
        )
        .await;
    assert!(!second[0].created);
    let third = fx.ok(T + 3000, vec![ident_doc(T, "a")]).await;
    assert!(third[0].created);
    assert_eq!(fx.rows().await, 2);
    fx.ok(
        T + 4000,
        vec![V1TreatmentDoc {
            id: Some(oid(O)),
            notes: Some(txt("x\0y")),
            ..doc(T)
        }],
    )
    .await;
    let row = fx.store.get_by_ns_id(O).await.expect("get");
    assert_eq!(
        row[0].core.values.notes.as_ref().map(BoundedText::as_str),
        Some("x\0y")
    );
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_1_identifier_nul_compares_exactly() {
    let id = CoreId::from_bytes([1; 16]);
    let hit = plan(
        &[ident_doc(T, "a\0")],
        vec![ident_hit(0, id, G, 0, Some("a\0"))],
        vec![],
    );
    assert_eq!(write_kind(&hit), ["replace"]);
    let miss = plan(&[ident_doc(T, "a")], vec![], vec![]);
    assert_eq!(write_kind(&miss), ["insert"]);
}

// ---- get / caps / bind / concurrency ----

#[tokio::test]
async fn v1_treatments_050_get_by_ns_id_forms() {
    let fx = fx().await;
    fx.raw([1; 16], U, 1, Some(U), T).await;
    fx.raw([2; 16], "cccccccccccccccccccccccc", 0, Some("abc"), T)
        .await;
    fx.raw([3; 16], O, 0, None, T).await;
    fx.raw([4; 16], "dddddddddddddddddddddddd", 0, Some(U2), T)
        .await;
    fx.soft_mark([4u8; 16], T).await;
    let r1 = fx.store.get_by_ns_id(U).await.expect("U");
    assert_eq!(r1.len(), 1);
    assert_eq!(r1[0].core.id, CoreId::from_bytes([1; 16]));
    assert!(fx.store.get_by_ns_id("abc").await.expect("abc").is_empty());
    let r3 = fx
        .store
        .get_by_ns_id("65A4F0000000000000000001")
        .await
        .expect("O");
    assert_eq!(r3[0].core.id, CoreId::from_bytes([3; 16]));
    let r4 = fx.store.get_by_ns_id(U2).await.expect("U2");
    assert_eq!(r4.len(), 1);
    assert_eq!(r4[0].core.id, CoreId::from_bytes([4; 16]));
    fx.db.close().await;
}

#[tokio::test]
async fn write_v1_empty_and_over_cap() {
    let fx = fx().await;
    let empty = fx.write(T + 1000, vec![]).await.expect("empty");
    assert!(empty.is_empty());
    assert_eq!(fx.rows().await, 0);
    assert_eq!(fx.last().await, 0);
    let docs: Vec<_> = (0..=MAX_WRITE_TREATMENTS)
        .map(|i| doc(T + i as i64))
        .collect();
    let err = fx.write(T + 1000, docs).await.expect_err("cap");
    assert!(matches!(
        err,
        NsTreatmentsError::Core(t1scout_core::treatments::TreatmentsError::TooMany)
    ));
    assert_eq!(fx.last().await, 0);
    fx.db.close().await;
}

#[test]
fn ns_chunks_stay_below_bind_limit() {
    assert_eq!(insert_rows_per_chunk() * NS_BINDS_PER_ROW, 341 * 24);
    assert_eq!(replace_rows_per_chunk() * NS_BINDS_PER_ROW, 341 * 24);
    assert_eq!(ident_keys_per_chunk() * IDENT_BINDS_PER_KEY, 4096 * 2);
    const { assert!(341 * 24 <= WRITE_BINDS_PER_STATEMENT) };
    assert_eq!(4096 * 2, WRITE_BINDS_PER_STATEMENT);
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_writes_of_one_identifier_make_one_row() {
    let fx = fx().await;
    let a = fx.store.clone();
    let b = fx.store.clone();
    let (ra, rb) = tokio::join!(
        a.write_v1(
            t1scout_core::audit::test_audit_context(),
            vec![V1TreatmentDoc {
                identifier: Sent::Value(txt(U)),
                notes: Some(txt("a")),
                ..doc(T)
            }]
        ),
        b.write_v1(
            t1scout_core::audit::test_audit_context(),
            vec![V1TreatmentDoc {
                identifier: Sent::Value(txt(U)),
                notes: Some(txt("b")),
                ..doc(T)
            }]
        ),
    );
    let ra = ra.expect("a");
    let rb = rb.expect("b");
    assert_eq!(fx.rows().await, 1);
    assert_eq!(ra[0].row, rb[0].row);
    assert_ne!(ra[0].modified_at, rb[0].modified_at);
    let winner = if ra[0].modified_at > rb[0].modified_at {
        "a"
    } else {
        "b"
    };
    let notes: Option<String> = sqlx::query_scalar("SELECT notes FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("notes");
    assert_eq!(notes.as_deref(), Some(winner));
    fx.db.close().await;
}

// ---- schema / SQL ----

#[tokio::test]
async fn lookup_key_matches_sql() {
    let fx = fx().await;
    let cases = [
        "65A4F0000000000000000001",
        "65a4f0000000000000000001",
        U,
        "zzzzzzzzzzzzzzzzzzzzzzzz",
        "65a4f000000000000000001",
        "65a4f00000000000000000\0",
    ];
    for (i, ns_id) in cases.iter().enumerate() {
        sqlx::query("DELETE FROM treatments")
            .execute(fx.pool())
            .await
            .expect("clear");
        let mut id = [0u8; 16];
        id[15] = u8::try_from(i + 1).expect("small");
        fx.raw(id, ns_id, 1, None, T).await;
        let stored: String =
            sqlx::query_scalar("SELECT ns_id_match FROM ns_treatments WHERE treatment_id = ?1")
                .bind(id.to_vec())
                .fetch_one(fx.pool())
                .await
                .expect("match");
        assert_eq!(stored, ns_id_lookup_key(ns_id).as_ref());
    }
    fx.db.close().await;
}

#[tokio::test]
async fn ns_treatments_checks() {
    let fx = fx().await;
    fx.raw([1; 16], O, 0, None, T).await;
    let strict: i64 =
        sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = 'ns_treatments'")
            .fetch_one(fx.pool())
            .await
            .expect("strict");
    assert_eq!(strict, 1);

    async fn rejects(pool: &SqlitePool, sql: &'static str) {
        let err = sqlx::query(sql).execute(pool).await.expect_err(sql);
        let msg = err.to_string();
        assert!(msg.contains("CHECK constraint failed"), "{sql}: {msg}");
    }

    sqlx::query("INSERT INTO treatments (id, occurred_at) VALUES (?1, ?2)")
        .bind([2u8; 16].to_vec())
        .bind(T)
        .execute(fx.pool())
        .await
        .expect("core");

    rejects(
        fx.pool(),
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, extra) VALUES (x'02020202020202020202020202020202', '65a4f0000000000000000002', 0, x'00')",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind) VALUES (x'02020202020202020202020202020202', '', 1)",
    )
    .await;
    let long = "a".repeat(1025);
    let err =
        sqlx::query("INSERT INTO ns_treatments (treatment_id, ns_id, id_kind) VALUES (?1, ?2, 1)")
            .bind([2u8; 16].to_vec())
            .bind(&long)
            .execute(fx.pool())
            .await
            .expect_err("long ns_id");
    assert!(err.to_string().contains("CHECK constraint failed"));

    rejects(
        fx.pool(),
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind) VALUES (x'02020202020202020202020202020202', 'abc', 2)",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind) VALUES (x'02020202020202020202020202020202', '65A4F0000000000000000002', 0)",
    )
    .await;

    let err = sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, sync_identifier) VALUES (?1, 'sid', 1, ?2)",
    )
    .bind([2u8; 16].to_vec())
    .bind(&long)
    .execute(fx.pool())
    .await
    .expect_err("sync");
    assert!(err.to_string().contains("CHECK constraint failed"));

    rejects(
        fx.pool(),
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, client_ids_numeric) VALUES (x'02020202020202020202020202020202', 'sid', 1, 16)",
    )
    .await;
    let err = sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, identifier) VALUES (?1, 'sid', 1, ?2)",
    )
    .bind([2u8; 16].to_vec())
    .bind(&long)
    .execute(fx.pool())
    .await
    .expect_err("ident");
    assert!(err.to_string().contains("CHECK constraint failed"));
    rejects(
        fx.pool(),
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, client_ids_numeric) VALUES (x'02020202020202020202020202020202', 'sid', 1, -1)",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, client_ids_numeric) VALUES (x'02020202020202020202020202020202', 'sid', 1, 8)",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, client_ids_numeric) VALUES (x'02020202020202020202020202020202', 'sid', 1, 1)",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, client_ids_numeric) VALUES (x'02020202020202020202020202020202', 'sid', 1, 2)",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, client_ids_numeric) VALUES (x'02020202020202020202020202020202', 'sid', 1, 4)",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, is_announcement) VALUES (x'02020202020202020202020202020202', 'sid', 1, 2)",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, date_at) VALUES (x'02020202020202020202020202020202', 'sid', 1, 253402207201000)",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, pre_bolus_min) VALUES (x'02020202020202020202020202020202', 'sid', 1, 9e999)",
    )
    .await;
    rejects(
        fx.pool(),
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, extra) VALUES (x'02020202020202020202020202020202', 'sid', 1, jsonb('[]'))",
    )
    .await;

    sqlx::query("INSERT INTO treatments (id, occurred_at) VALUES (?1, ?2)")
        .bind([3u8; 16].to_vec())
        .bind(T)
        .execute(fx.pool())
        .await
        .expect("core3");
    sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind) VALUES (?1, '65a4f0000000000000000009', 0)",
    )
    .bind([3u8; 16].to_vec())
    .execute(fx.pool())
    .await
    .expect("lower");
    sqlx::query("INSERT INTO treatments (id, occurred_at) VALUES (?1, ?2)")
        .bind([4u8; 16].to_vec())
        .bind(T)
        .execute(fx.pool())
        .await
        .expect("core4");
    let unique = sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind) VALUES (?1, '65A4F0000000000000000009', 1)",
    )
    .bind([4u8; 16].to_vec())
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
async fn ns_insert_failure_rolls_back_core_rows_and_tick() {
    let fx = fx().await;
    fx.raw([9; 16], "69689e800000000000000002", 0, None, T)
        .await;
    let err = fx
        .write(
            T + 1000,
            vec![ident_doc(T, "roll-a"), ident_doc(T + 1, "roll-b")],
        )
        .await
        .expect_err("collision");
    assert!(matches!(err, NsTreatmentsError::Db(_)), "{err:?}");
    assert_eq!(fx.rows().await, 1);
    assert_eq!(fx.last().await, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn deleting_core_row_cascades() {
    let fx = fx().await;
    let written = fx.ok(T + 1000, vec![doc(T)]).await;
    {
        let mut tx = WriteTx::begin_for_tests(fx.pool(), ChangeFeed::new())
            .await
            .expect("begin");
        core::delete(&mut tx, &[written[0].row])
            .await
            .expect("delete");
        tx.commit().await.expect("commit");
    }
    assert_eq!(fx.scalar("SELECT count(*) FROM ns_treatments").await, 0);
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
            .all(|line| !line.starts_with("SCAN ns_treatments") && !line.starts_with("SCAN n")),
        "{plan}"
    );
}

fn assert_search(plan: &str, table: &str) {
    let prefix = format!("SEARCH {table} USING ");
    assert!(plan.lines().any(|line| line.starts_with(&prefix)), "{plan}");
    assert_no_scan(plan);
}

#[tokio::test]
async fn explain_query_plans_use_indexes() {
    let fx = fx().await;
    let mut seeded = 0;
    while seeded < 2_000 {
        let n = (2_000 - seeded).min(500);
        let docs: Vec<_> = (0..n)
            .map(|i| {
                let k = seeded + i;
                V1TreatmentDoc {
                    identifier: Sent::Value(txt(&format!("seed-{k}"))),
                    ..doc(T + k as i64)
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
    let keys_full: Vec<(String, String)> = (0..ident_keys_per_chunk())
        .map(|i| {
            let ident = format!("seed-{i}");
            let lookup = ns_id_lookup_key(&ident).into_owned();
            (ident, lookup)
        })
        .collect();
    let ident_full = query_plan_sql(
        fx.pool(),
        &plan_sql(&build_identifier_lookup_query(&keys_full)),
    )
    .await;
    assert!(
        ident_full.contains("ns_treatments_identifier"),
        "{ident_full}"
    );
    assert!(ident_full.contains("ns_treatments_ns_id"), "{ident_full}");
    assert_search(&ident_full, "n");
    let keys_tail = vec![("seed-0".to_owned(), "seed-0".to_owned())];
    let ident_tail = query_plan_sql(
        fx.pool(),
        &plan_sql(&build_identifier_lookup_query(&keys_tail)),
    )
    .await;
    assert!(
        ident_tail.contains("ns_treatments_identifier"),
        "{ident_tail}"
    );
    assert!(ident_tail.contains("ns_treatments_ns_id"), "{ident_tail}");
    assert_search(&ident_tail, "n");

    let ids: Vec<String> = (0..1_000).map(|i| format!("{i:024x}")).collect();
    let object = query_plan_sql(fx.pool(), &plan_sql(&build_object_lookup_query(&ids))).await;
    assert!(object.contains("ns_treatments_ns_id"), "{object}");
    assert_search(&object, "n");

    let get_hex = query_plan_sql(fx.pool(), GET_BY_MATCH_SQL).await;
    assert!(get_hex.contains("ns_treatments_ns_id"), "{get_hex}");
    assert_search(&get_hex, "ns_treatments");
    let get_uuid = query_plan_sql(fx.pool(), GET_BY_UUID_SQL).await;
    assert!(get_uuid.contains("MULTI-INDEX OR"), "{get_uuid}");
    assert!(get_uuid.contains("ns_treatments_identifier"), "{get_uuid}");
    assert!(get_uuid.contains("ns_treatments_ns_id"), "{get_uuid}");
    assert_search(&get_uuid, "ns_treatments");
    // A non-UUID, non-hex `_id` uses the same `GET_BY_MATCH_SQL` statement as the hex form.

    let dummy_id = CoreId::from_bytes([1; 16]);
    let dummy_ns = crate::doc::NsId::object(oid(O));
    let dummy_cols = super::plan::NsColumns {
        identifier: None,
        subject: None,
        modified_by: None,
        app: None,
        is_read_only: None,
        read_only: None,
        readonly: None,
        sync_identifier: None,
        client_id: None,
        client_uuid: None,
        nsclient_id: None,
        pump_id: None,
        pump_serial: None,
        pump_type: None,
        profile_plugin: None,
        is_announcement: None,
        date_at: None,
        units_text: None,
        pre_bolus_min: None,
    };
    let replace_full: Vec<_> = (0..replace_rows_per_chunk())
        .map(|_| (&dummy_id, &dummy_ns, &dummy_cols, None))
        .collect();
    let replace_plan =
        query_plan_sql(fx.pool(), &plan_sql(&build_replace_query(&replace_full))).await;
    assert!(
        replace_plan.contains("sqlite_autoindex_ns_treatments_1"),
        "{replace_plan}"
    );
    assert_search(&replace_plan, "ns_treatments");
    let replace_tail: Vec<_> = vec![(&dummy_id, &dummy_ns, &dummy_cols, None)];
    let replace_tail_plan =
        query_plan_sql(fx.pool(), &plan_sql(&build_replace_query(&replace_tail))).await;
    assert!(
        replace_tail_plan.contains("sqlite_autoindex_ns_treatments_1"),
        "{replace_tail_plan}"
    );
    assert_search(&replace_tail_plan, "ns_treatments");

    let insert_full: Vec<_> = (0..insert_rows_per_chunk())
        .map(|_| (&dummy_id, &dummy_ns, &dummy_cols, None))
        .collect();
    let insert_plan = query_plan_sql(fx.pool(), &plan_sql(&build_insert_query(&insert_full))).await;
    assert_no_scan(&insert_plan);
}

#[tokio::test]
async fn ns_replace_of_missing_row_is_an_error() {
    let fx = fx().await;
    let mut tx = fx
        .pool()
        .begin_with("BEGIN IMMEDIATE")
        .await
        .expect("begin");
    let columns = super::plan::NsColumns {
        identifier: None,
        subject: None,
        modified_by: None,
        app: None,
        is_read_only: None,
        read_only: None,
        readonly: None,
        sync_identifier: None,
        client_id: None,
        client_uuid: None,
        nsclient_id: None,
        pump_id: None,
        pump_serial: None,
        pump_type: None,
        profile_plugin: None,
        is_announcement: None,
        date_at: None,
        units_text: None,
        pre_bolus_min: None,
    };
    let writes = [super::plan::NsWrite::Replace {
        treatment_id: CoreId::from_bytes([7; 16]),
        ns_id: crate::doc::NsId::object(oid(O)),
        columns,
        extra: super::plan::RowExtra::Doc(0),
    }];
    let err = replace_rows(&mut tx, &writes, &[])
        .await
        .expect_err("missing");
    assert!(matches!(err, NsTreatmentsError::MissingNsRow));
    tx.rollback().await.expect("rollback");
    assert_eq!(fx.rows().await, 0);
    assert_eq!(fx.last().await, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn ns_migration_creates_only_used_indexes() {
    let fx = fx().await;
    let names: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('ns_treatments')")
            .fetch_all(fx.pool())
            .await
            .expect("indexes");
    let mut names = names;
    names.sort();
    assert_eq!(
        names,
        [
            "ns_treatments_identifier",
            "ns_treatments_ns_id",
            "sqlite_autoindex_ns_treatments_1"
        ]
    );
    fx.db.close().await;
}

#[tokio::test]
#[ignore = "P2 timings: release build, 200 000-row temp DB"]
async fn p2_write_v1_timings() {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T + 1000));
    let store = TreatmentsStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    let mut seeded = 0;
    while seeded < 200_000 {
        let n = (200_000 - seeded).min(1_000);
        let docs: Vec<_> = (0..n)
            .map(|i| {
                let k = seeded + i;
                V1TreatmentDoc {
                    identifier: Sent::Value(txt(&format!("p2-{k}"))),
                    ..doc(T + k as i64)
                }
            })
            .collect();
        store
            .write_v1(t1scout_core::audit::test_audit_context(), docs)
            .await
            .expect("seed");
        seeded += n;
    }
    async fn time_batch(store: &TreatmentsStore, docs: Vec<V1TreatmentDoc>) -> u128 {
        let start = std::time::Instant::now();
        store
            .write_v1(t1scout_core::audit::test_audit_context(), docs)
            .await
            .expect("batch");
        start.elapsed().as_millis()
    }
    let ident = |prefix: &str, n: usize| {
        (0..n)
            .map(|i| ident_doc(T, &format!("{prefix}-{i}")))
            .collect::<Vec<_>>()
    };
    let ids = |prefix: &str, n: usize| {
        (0..n)
            .map(|i| V1TreatmentDoc {
                id: Some(oid(&format!("{prefix}{i:018x}"))),
                ..doc(T)
            })
            .collect::<Vec<_>>()
    };
    println!(
        "before ANALYZE identifier fresh {} ms",
        time_batch(&store, ident("fresh-ident", 5_000)).await
    );
    println!(
        "before ANALYZE identifier retry {} ms",
        time_batch(&store, ident("fresh-ident", 5_000)).await
    );
    println!(
        "before ANALYZE id fresh {} ms",
        time_batch(&store, ids("65a4f1", 5_000)).await
    );
    println!(
        "before ANALYZE id retry {} ms",
        time_batch(&store, ids("65a4f1", 5_000)).await
    );
    println!(
        "before ANALYZE identifier 10000 fresh {} ms",
        time_batch(&store, ident("fresh-ident-10k", 10_000)).await
    );
    println!(
        "before ANALYZE identifier 10000 retry {} ms",
        time_batch(&store, ident("fresh-ident-10k", 10_000)).await
    );
    println!(
        "before ANALYZE id 10000 fresh {} ms",
        time_batch(&store, ids("65a4f3", 10_000)).await
    );
    println!(
        "before ANALYZE id 10000 retry {} ms",
        time_batch(&store, ids("65a4f3", 10_000)).await
    );
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    println!(
        "after ANALYZE identifier fresh {} ms",
        time_batch(&store, ident("after-ident", 5_000)).await
    );
    println!(
        "after ANALYZE identifier retry {} ms",
        time_batch(&store, ident("after-ident", 5_000)).await
    );
    println!(
        "after ANALYZE id fresh {} ms",
        time_batch(&store, ids("65a4f2", 5_000)).await
    );
    println!(
        "after ANALYZE id retry {} ms",
        time_batch(&store, ids("65a4f2", 5_000)).await
    );
    println!(
        "after ANALYZE identifier 10000 fresh {} ms",
        time_batch(&store, ident("after-ident-10k", 10_000)).await
    );
    println!(
        "after ANALYZE identifier 10000 retry {} ms",
        time_batch(&store, ident("after-ident-10k", 10_000)).await
    );
    println!(
        "after ANALYZE id 10000 fresh {} ms",
        time_batch(&store, ids("65a4f4", 10_000)).await
    );
    println!(
        "after ANALYZE id 10000 retry {} ms",
        time_batch(&store, ids("65a4f4", 10_000)).await
    );
    db.close().await;
}

#[tokio::test]
async fn write_v1_uses_the_stores_drift_warner() {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T + 600_000));
    let warner = Arc::new(DriftWarner::new());
    let store = TreatmentsStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::clone(&warner),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    store
        .write_v1(t1scout_core::audit::test_audit_context(), vec![doc(T)])
        .await
        .expect("advance clock");
    clock.set(EpochMillis::new(T));
    let written = store
        .write_v1(
            t1scout_core::audit::test_audit_context(),
            vec![doc(T + 60_000)],
        )
        .await
        .expect("write");
    let last = written.last().expect("written").modified_at;
    let now = EpochMillis::new(T);
    assert!(DriftWarner::new().maybe_warn(last, now));
    assert!(!warner.maybe_warn(last, now));
    db.close().await;
}

struct RawFallback<'a> {
    id: [u8; 16],
    ns_id: &'a str,
    occurred_at: i64,
    event_type: Option<&'a str>,
    carbs: Option<f64>,
    insulin: Option<f64>,
    identifier: Option<&'a str>,
    sync_identifier: Option<&'a str>,
    client_id: Option<&'a str>,
    nsclient_id: Option<&'a str>,
    numeric: i64,
    deleted_at: Option<i64>,
}

fn typed(created: i64, event: &str) -> V1TreatmentDoc {
    V1TreatmentDoc {
        event_type: Sent::Value(txt(event)),
        ..doc(created)
    }
}

fn with_sync(mut doc: V1TreatmentDoc, sync: &str) -> V1TreatmentDoc {
    doc.sync_identifier = Sent::Value(txt(sync));
    doc
}

fn with_event(mut doc: V1TreatmentDoc, event: &str) -> V1TreatmentDoc {
    doc.event_type = Sent::Value(txt(event));
    doc
}

#[tokio::test]
async fn v1_treatments_027_1_empty_identifier_is_not_a_key() {
    let fx = fx().await;
    fx.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            identifier: Sent::Value(txt("")),
            notes: Some(txt("a")),
            ..typed(T, "Note")
        }],
    )
    .await;
    let second = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                identifier: Sent::Value(txt("")),
                notes: Some(txt("b")),
                ..typed(T, "Note")
            }],
        )
        .await;
    assert_eq!(second[0].rule, Rule::Amounts);
    assert!(!second[0].created);
    assert_eq!(fx.rows().await, 1);
    let notes: Option<String> = sqlx::query_scalar("SELECT notes FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("notes");
    assert_eq!(notes.as_deref(), Some("b"));
    let third = fx
        .ok(
            T + 3000,
            vec![V1TreatmentDoc {
                identifier: Sent::Value(txt("")),
                ..typed(T + 1, "Note")
            }],
        )
        .await;
    assert!(third[0].created);
    assert_eq!(fx.rows().await, 2);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_1_empty_identifier_is_not_a_key() {
    let first = plan(
        &[V1TreatmentDoc {
            identifier: Sent::Value(txt("")),
            notes: Some(txt("a")),
            ..typed(T, "Note")
        }],
        vec![],
        vec![],
    );
    assert_eq!(first.slots[0].rule, Rule::Amounts);
    let id = match first.core[0] {
        TreatmentWrite::Insert { id, .. } => id,
        TreatmentWrite::Replace { .. } => panic!("insert"),
    };
    let second = plan_keys(
        &[V1TreatmentDoc {
            identifier: Sent::Value(txt("")),
            notes: Some(txt("b")),
            ..typed(T, "Note")
        }],
        vec![],
        vec![],
        vec![key_hit(0, id, None, None)],
        vec![KeyNs {
            identifier: Some(String::new()),
            ..key_ns(id, G, None)
        }],
    );
    assert_eq!(second.slots[0].rule, Rule::Amounts);
    assert!(!second.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_031_pre_bolus_companion_matches_time_and_type() {
    let fx = fx().await;
    fx.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            identifier: Sent::Value(txt(U)),
            carbs: Some(num(20.0)),
            sync_identifier: Sent::Value(txt("s-9")),
            ..typed(T + 900_000, "Meal Bolus")
        }],
    )
    .await;
    let written = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                carbs: Some(num(30.0)),
                ..with_event(companion(T + 900_000), "Meal Bolus")
            }],
        )
        .await;
    assert_eq!(written[0].rule, Rule::PreBolus);
    assert!(!written[0].created);
    assert_eq!(fx.rows().await, 1);
    let row = fx.store.get_by_ns_id(G).await.expect("get");
    assert_eq!(row[0].core.values.carbs, Some(num(30.0)));
    assert_eq!(row[0].ns.sync_identifier, None);
    assert_eq!(row[0].ns.identifier.as_deref(), Some(U));
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_031_pre_bolus_companion_matches_time_and_type() {
    let id = CoreId::from_bytes([3; 16]);
    let p = plan_keys(
        &[V1TreatmentDoc {
            carbs: Some(num(30.0)),
            ..with_event(companion(T + 900_000), "Meal Bolus")
        }],
        vec![],
        vec![],
        vec![key_hit(0, id, Some(20.0), None)],
        vec![KeyNs {
            identifier: Some(U.to_owned()),
            sync_identifier: Some("s-9".to_owned()),
            ..key_ns(id, G, Some(U))
        }],
    );
    assert_eq!(p.slots[0].rule, Rule::PreBolus);
    assert!(!p.slots[0].created);
    assert_eq!(p.slots[0].identifier.as_deref(), Some(U));
}

#[tokio::test]
async fn v1_treatments_031_pre_bolus_companion_miss_inserts() {
    let fx = fx().await;
    let written = fx
        .ok(
            T + 1000,
            vec![with_event(companion(T + 900_000), "Meal Bolus")],
        )
        .await;
    assert_eq!(written[0].rule, Rule::PreBolus);
    assert!(written[0].created);
    assert_eq!(written[0].ns_id, G);
    assert_eq!(fx.rows().await, 1);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_031_pre_bolus_companion_miss_inserts() {
    let p = plan(
        &[with_event(companion(T + 900_000), "Meal Bolus")],
        vec![],
        vec![],
    );
    assert_eq!(p.slots[0].rule, Rule::PreBolus);
    assert!(p.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_031_companion_replaces_planned_row_in_batch() {
    let fx = fx().await;
    let written = fx
        .ok(
            T + 1000,
            vec![
                with_sync(typed(T + 900_000, "Meal Bolus"), "s-1"),
                V1TreatmentDoc {
                    carbs: Some(num(30.0)),
                    ..with_event(companion(T + 900_000), "Meal Bolus")
                },
            ],
        )
        .await;
    assert_eq!(fx.rows().await, 1);
    assert_eq!(
        written.iter().map(|w| w.created).collect::<Vec<_>>(),
        [true, false]
    );
    let carbs: Option<f64> = sqlx::query_scalar("SELECT carbs FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("carbs");
    assert_eq!(carbs, Some(30.0));
    let sync: Option<String> = sqlx::query_scalar("SELECT sync_identifier FROM ns_treatments")
        .fetch_one(fx.pool())
        .await
        .expect("sync");
    assert_eq!(sync, None);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_031_companion_replaces_planned_row_in_batch() {
    let p = plan(
        &[
            with_sync(typed(T + 900_000, "Meal Bolus"), "s-1"),
            V1TreatmentDoc {
                carbs: Some(num(30.0)),
                ..with_event(companion(T + 900_000), "Meal Bolus")
            },
        ],
        vec![],
        vec![],
    );
    assert_eq!(write_kind(&p), ["insert"]);
    assert!(p.slots[0].created);
    assert!(!p.slots[1].created);
}

#[tokio::test]
async fn v1_treatments_031_companion_overrides_client_identity() {
    let fx = fx().await;
    fx.raw_fallback(RawFallback {
        id: [4; 16],
        ns_id: O,
        occurred_at: T + 900_000,
        event_type: Some("Meal Bolus"),
        carbs: Some(20.0),
        insulin: None,
        identifier: Some(U),
        sync_identifier: Some("s-1"),
        client_id: None,
        nsclient_id: None,
        numeric: 0,
        deleted_at: None,
    })
    .await;
    let written = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                carbs: Some(num(30.0)),
                ..with_event(companion(T + 900_000), "Meal Bolus")
            }],
        )
        .await;
    assert_eq!(written[0].rule, Rule::PreBolus);
    assert!(!written[0].created);
    assert_eq!(written[0].row, CoreId::from_bytes([4; 16]));
    assert_eq!(written[0].identifier.as_deref(), Some(U));
    assert_eq!(fx.rows().await, 1);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_031_companion_overrides_client_identity() {
    let id = CoreId::from_bytes([4; 16]);
    let p = plan_keys(
        &[V1TreatmentDoc {
            carbs: Some(num(30.0)),
            ..with_event(companion(T + 900_000), "Meal Bolus")
        }],
        vec![],
        vec![],
        vec![key_hit(0, id, Some(20.0), None)],
        vec![KeyNs {
            identifier: Some(U.to_owned()),
            sync_identifier: Some("s-1".to_owned()),
            ..key_ns(id, O, Some(U))
        }],
    );
    assert_eq!(p.slots[0].rule, Rule::PreBolus);
    assert_eq!(p.slots[0].identifier.as_deref(), Some(U));
}

#[test]
fn plan_v1_treatments_031_resend_other_amounts_inserts_parent_replaces_companion() {
    let parent = CoreId::from_bytes([8; 16]);
    let stored_companion = CoreId::from_bytes([9; 16]);
    let p = plan_keys(
        &[
            V1TreatmentDoc {
                insulin: Some(num(1.5)),
                ..typed(T, "Meal Bolus")
            },
            V1TreatmentDoc {
                carbs: Some(num(40.0)),
                ..with_event(companion(T + 900_000), "Meal Bolus")
            },
        ],
        vec![],
        vec![],
        vec![
            key_hit(0, parent, None, Some(1.0)),
            key_hit(1, stored_companion, Some(30.0), None),
        ],
        vec![
            key_ns(parent, O, None),
            key_ns(stored_companion, "65a4f0000000000000000002", None),
        ],
    );
    assert_eq!(p.slots[0].rule, Rule::Amounts);
    assert!(p.slots[0].created);
    assert_eq!(p.slots[1].rule, Rule::PreBolus);
    assert!(!p.slots[1].created);
    match &p.core[p.slots[1].row] {
        TreatmentWrite::Replace { id, .. } => assert_eq!(*id, stored_companion),
        TreatmentWrite::Insert { .. } => panic!("replace"),
    }
    assert_eq!(write_kind(&p), ["insert", "replace"]);
}

#[tokio::test]
async fn v1_treatments_027_3_client_id_replaces() {
    let fx = fx().await;
    fx.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            insulin: Some(num(1.0)),
            ..with_sync(typed(T, "Correction Bolus"), "s-1")
        }],
    )
    .await;
    let written = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                insulin: Some(num(1.5)),
                ..with_sync(typed(T, "Correction Bolus"), "s-1")
            }],
        )
        .await;
    assert_eq!(written[0].rule, Rule::ClientIds);
    assert!(!written[0].created);
    assert_eq!(fx.rows().await, 1);
    let insulin: Option<f64> = sqlx::query_scalar("SELECT insulin FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("insulin");
    assert_eq!(insulin, Some(1.5));
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_3_client_id_replaces() {
    let first = plan(
        &[V1TreatmentDoc {
            insulin: Some(num(1.0)),
            ..with_sync(typed(T, "Correction Bolus"), "s-1")
        }],
        vec![],
        vec![],
    );
    let id = match first.core[0] {
        TreatmentWrite::Insert { id, .. } => id,
        TreatmentWrite::Replace { .. } => panic!("insert"),
    };
    let second = plan_keys(
        &[V1TreatmentDoc {
            insulin: Some(num(1.5)),
            ..with_sync(typed(T, "Correction Bolus"), "s-1")
        }],
        vec![],
        vec![],
        vec![key_hit(0, id, None, Some(1.0))],
        vec![KeyNs {
            sync_identifier: Some("s-1".to_owned()),
            ..key_ns(id, G, None)
        }],
    );
    assert_eq!(second.slots[0].rule, Rule::ClientIds);
    assert!(!second.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_027_3_other_client_id_inserts() {
    let fx = fx().await;
    fx.ok(
        T + 1000,
        vec![with_sync(typed(T, "Correction Bolus"), "s-1")],
    )
    .await;
    fx.ok(
        T + 2000,
        vec![with_sync(typed(T, "Correction Bolus"), "s-2")],
    )
    .await;
    assert_eq!(fx.rows().await, 2);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_3_other_client_id_inserts() {
    let id = CoreId::from_bytes([5; 16]);
    let p = plan_keys(
        &[with_sync(typed(T, "Correction Bolus"), "s-2")],
        vec![],
        vec![],
        vec![key_hit(0, id, None, None)],
        vec![KeyNs {
            sync_identifier: Some("s-1".to_owned()),
            ..key_ns(id, G, None)
        }],
    );
    assert!(p.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_027_3_every_sent_client_id_must_match() {
    {
        let fx = fx().await;
        fx.ok(T + 1000, vec![with_sync(typed(T, "Bolus"), "s-1")])
            .await;
        fx.ok(
            T + 2000,
            vec![V1TreatmentDoc {
                uuid: Sent::Value(txt("u-1")),
                ..with_sync(typed(T, "Bolus"), "s-1")
            }],
        )
        .await;
        assert_eq!(fx.rows().await, 2);
        fx.db.close().await;
    }

    let fx2 = fx().await;
    fx2.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            uuid: Sent::Value(txt("u-1")),
            ..with_sync(typed(T, "Bolus"), "s-1")
        }],
    )
    .await;
    let written = fx2
        .ok(T + 2000, vec![with_sync(typed(T, "Bolus"), "s-1")])
        .await;
    assert!(!written[0].created);
    assert_eq!(fx2.rows().await, 1);
    fx2.db.close().await;
}

#[test]
fn plan_v1_treatments_027_3_every_sent_client_id_must_match() {
    let id = CoreId::from_bytes([6; 16]);
    let miss = plan_keys(
        &[V1TreatmentDoc {
            uuid: Sent::Value(txt("u-1")),
            ..with_sync(typed(T, "Bolus"), "s-1")
        }],
        vec![],
        vec![],
        vec![key_hit(0, id, None, None)],
        vec![KeyNs {
            sync_identifier: Some("s-1".to_owned()),
            ..key_ns(id, G, None)
        }],
    );
    assert!(miss.slots[0].created);
    let hit = plan_keys(
        &[with_sync(typed(T, "Bolus"), "s-1")],
        vec![],
        vec![],
        vec![key_hit(0, id, None, None)],
        vec![KeyNs {
            sync_identifier: Some("s-1".to_owned()),
            client_uuid: Some("u-1".to_owned()),
            ..key_ns(id, G, None)
        }],
    );
    assert!(!hit.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_027_3_stored_identifier_does_not_exclude() {
    let fx = fx().await;
    fx.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            identifier: Sent::Value(txt(U)),
            ..with_sync(typed(T, "Bolus"), "s-1")
        }],
    )
    .await;
    let written = fx
        .ok(T + 2000, vec![with_sync(typed(T, "Bolus"), "s-1")])
        .await;
    assert!(!written[0].created);
    assert_eq!(written[0].identifier.as_deref(), Some(U));
    assert_eq!(fx.rows().await, 1);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_3_stored_identifier_does_not_exclude() {
    let id = CoreId::from_bytes([7; 16]);
    let p = plan_keys(
        &[with_sync(typed(T, "Bolus"), "s-1")],
        vec![],
        vec![],
        vec![key_hit(0, id, None, None)],
        vec![KeyNs {
            identifier: Some(U.to_owned()),
            sync_identifier: Some("s-1".to_owned()),
            ..key_ns(id, G, Some(U))
        }],
    );
    assert!(!p.slots[0].created);
    assert_eq!(p.slots[0].identifier.as_deref(), Some(U));
}

#[tokio::test]
async fn v1_treatments_027_3_key_is_exact() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![with_sync(typed(T, "Bolus"), "s-1")])
        .await;
    fx.ok(T + 2000, vec![with_sync(typed(T + 1, "Bolus"), "s-1")])
        .await;
    fx.ok(T + 3000, vec![with_sync(typed(T, "bolus"), "s-1")])
        .await;
    fx.ok(T + 4000, vec![with_sync(doc(T), "s-1")]).await;
    assert_eq!(fx.rows().await, 4);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_3_key_is_exact() {
    let p = plan_keys(
        &[
            with_sync(typed(T + 1, "Bolus"), "s-1"),
            with_sync(typed(T, "bolus"), "s-1"),
            with_sync(doc(T), "s-1"),
        ],
        vec![],
        vec![],
        vec![],
        vec![],
    );
    assert!(p.slots.iter().all(|s| s.created));
}

#[tokio::test]
async fn v1_treatments_027_3_numeric_client_id_is_type_sensitive() {
    let fx = fx().await;
    fx.raw_fallback(RawFallback {
        id: [9; 16],
        ns_id: O,
        occurred_at: T,
        event_type: Some("Bolus"),
        carbs: None,
        insulin: None,
        identifier: None,
        sync_identifier: None,
        client_id: None,
        nsclient_id: Some("42"),
        numeric: 8,
        deleted_at: None,
    })
    .await;
    let written = fx
        .ok(
            T + 1000,
            vec![V1TreatmentDoc {
                nsclient_id: Sent::Value(txt("42")),
                ..typed(T, "Bolus")
            }],
        )
        .await;
    assert!(written[0].created);
    assert_eq!(fx.rows().await, 2);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_3_numeric_client_id_is_type_sensitive() {
    let id = CoreId::from_bytes([9; 16]);
    let p = plan_keys(
        &[V1TreatmentDoc {
            nsclient_id: Sent::Value(txt("42")),
            ..typed(T, "Bolus")
        }],
        vec![],
        vec![],
        vec![key_hit(0, id, None, None)],
        vec![KeyNs {
            nsclient_id: Some("42".to_owned()),
            client_ids_numeric: 8,
            ..key_ns(id, O, None)
        }],
    );
    assert!(p.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_027_3_null_and_empty_client_id_are_absent() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![typed(T, "Note")]).await;
    let first = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                sync_identifier: Sent::Null,
                ..typed(T, "Note")
            }],
        )
        .await;
    assert_eq!(first[0].rule, Rule::Amounts);
    assert!(!first[0].created);
    let second = fx
        .ok(
            T + 3000,
            vec![V1TreatmentDoc {
                sync_identifier: Sent::Value(txt("")),
                ..typed(T, "Note")
            }],
        )
        .await;
    assert_eq!(second[0].rule, Rule::Amounts);
    assert!(!second[0].created);
    assert_eq!(fx.rows().await, 1);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_3_null_and_empty_client_id_are_absent() {
    let id = CoreId::from_bytes([10; 16]);
    let p = plan_keys(
        &[V1TreatmentDoc {
            sync_identifier: Sent::Null,
            ..typed(T, "Note")
        }],
        vec![],
        vec![],
        vec![key_hit(0, id, None, None)],
        vec![key_ns(id, G, None)],
    );
    assert_eq!(p.slots[0].rule, Rule::Amounts);
    assert!(!p.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_027_4_amounts_replace() {
    let fx = fx().await;
    fx.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            carbs: Some(num(30.0)),
            insulin: Some(num(2.5)),
            ..typed(T, "Meal Bolus")
        }],
    )
    .await;
    let written = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                carbs: Some(num(30.0)),
                insulin: Some(num(2.5)),
                notes: Some(txt("again")),
                ..typed(T, "Meal Bolus")
            }],
        )
        .await;
    assert_eq!(written[0].rule, Rule::Amounts);
    assert_eq!(fx.rows().await, 1);
    let notes: Option<String> = sqlx::query_scalar("SELECT notes FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("notes");
    assert_eq!(notes.as_deref(), Some("again"));
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_4_amounts_replace() {
    let id = CoreId::from_bytes([11; 16]);
    let p = plan_keys(
        &[V1TreatmentDoc {
            carbs: Some(num(30.0)),
            insulin: Some(num(2.5)),
            notes: Some(txt("again")),
            ..typed(T, "Meal Bolus")
        }],
        vec![],
        vec![],
        vec![key_hit(0, id, Some(30.0), Some(2.5))],
        vec![key_ns(id, G, None)],
    );
    assert_eq!(p.slots[0].rule, Rule::Amounts);
    assert!(!p.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_027_4_other_amount_inserts() {
    let fx = fx().await;
    fx.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            carbs: Some(num(30.0)),
            insulin: Some(num(2.5)),
            ..typed(T, "Meal Bolus")
        }],
    )
    .await;
    fx.ok(
        T + 2000,
        vec![V1TreatmentDoc {
            carbs: Some(num(31.0)),
            insulin: Some(num(2.5)),
            ..typed(T, "Meal Bolus")
        }],
    )
    .await;
    fx.ok(
        T + 3000,
        vec![V1TreatmentDoc {
            carbs: Some(num(30.0)),
            ..typed(T, "Meal Bolus")
        }],
    )
    .await;
    assert_eq!(fx.rows().await, 3);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_4_other_amount_inserts() {
    let id = CoreId::from_bytes([12; 16]);
    let p = plan_keys(
        &[V1TreatmentDoc {
            carbs: Some(num(31.0)),
            insulin: Some(num(2.5)),
            ..typed(T, "Meal Bolus")
        }],
        vec![],
        vec![],
        vec![key_hit(0, id, Some(30.0), Some(2.5))],
        vec![key_ns(id, G, None)],
    );
    assert!(p.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_007_null_amounts_match_null() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![typed(T, "Note")]).await;
    let second = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                notes: Some(txt("n")),
                ..typed(T, "Note")
            }],
        )
        .await;
    assert!(!second[0].created);
    fx.ok(
        T + 3000,
        vec![V1TreatmentDoc {
            carbs: Some(num(10.0)),
            ..typed(T, "Note")
        }],
    )
    .await;
    assert_eq!(fx.rows().await, 2);
    let carbs: Option<f64> = sqlx::query_scalar("SELECT carbs FROM treatments WHERE notes = 'n'")
        .fetch_one(fx.pool())
        .await
        .expect("carbs");
    assert_eq!(carbs, None);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_007_null_amounts_match_null() {
    let id = CoreId::from_bytes([13; 16]);
    let p = plan_keys(
        &[V1TreatmentDoc {
            notes: Some(txt("n")),
            ..typed(T, "Note")
        }],
        vec![],
        vec![],
        vec![key_hit(0, id, None, None)],
        vec![key_ns(id, G, None)],
    );
    assert!(!p.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_027_4_stored_client_id_or_identifier_excludes() {
    let fx = fx().await;
    fx.raw_fallback(RawFallback {
        id: [1; 16],
        ns_id: O,
        occurred_at: T,
        event_type: Some("Meal Bolus"),
        carbs: Some(30.0),
        insulin: None,
        identifier: None,
        sync_identifier: Some("s-1"),
        client_id: None,
        nsclient_id: None,
        numeric: 0,
        deleted_at: None,
    })
    .await;
    fx.raw_fallback(RawFallback {
        id: [2; 16],
        ns_id: "65a4f0000000000000000002",
        occurred_at: T,
        event_type: Some("Meal Bolus"),
        carbs: Some(30.0),
        insulin: None,
        identifier: Some(U),
        sync_identifier: None,
        client_id: None,
        nsclient_id: None,
        numeric: 0,
        deleted_at: None,
    })
    .await;
    fx.raw_fallback(RawFallback {
        id: [3; 16],
        ns_id: "65a4f0000000000000000003",
        occurred_at: T,
        event_type: Some("Meal Bolus"),
        carbs: Some(30.0),
        insulin: None,
        identifier: None,
        sync_identifier: Some(""),
        client_id: None,
        nsclient_id: None,
        numeric: 0,
        deleted_at: None,
    })
    .await;
    fx.raw_fallback(RawFallback {
        id: [4; 16],
        ns_id: "65a4f0000000000000000004",
        occurred_at: T,
        event_type: Some("Meal Bolus"),
        carbs: Some(30.0),
        insulin: None,
        identifier: None,
        sync_identifier: None,
        client_id: None,
        nsclient_id: Some("42"),
        numeric: 8,
        deleted_at: None,
    })
    .await;
    let written = fx
        .ok(
            T + 1000,
            vec![V1TreatmentDoc {
                carbs: Some(num(30.0)),
                ..typed(T, "Meal Bolus")
            }],
        )
        .await;
    assert!(!written[0].created);
    assert_eq!(written[0].row, CoreId::from_bytes([3; 16]));
    assert_eq!(fx.rows().await, 4);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_4_stored_client_id_or_identifier_excludes() {
    let empty = CoreId::from_bytes([3; 16]);
    let p = plan_keys(
        &[V1TreatmentDoc {
            carbs: Some(num(30.0)),
            ..typed(T, "Meal Bolus")
        }],
        vec![],
        vec![],
        vec![
            key_hit(0, CoreId::from_bytes([1; 16]), Some(30.0), None),
            key_hit(0, CoreId::from_bytes([2; 16]), Some(30.0), None),
            key_hit(0, empty, Some(30.0), None),
            key_hit(0, CoreId::from_bytes([4; 16]), Some(30.0), None),
        ],
        vec![
            KeyNs {
                sync_identifier: Some("s-1".to_owned()),
                ..key_ns(CoreId::from_bytes([1; 16]), O, None)
            },
            key_ns(
                CoreId::from_bytes([2; 16]),
                "65a4f0000000000000000002",
                Some(U),
            ),
            KeyNs {
                sync_identifier: Some(String::new()),
                ..key_ns(empty, "65a4f0000000000000000003", None)
            },
            KeyNs {
                nsclient_id: Some("42".to_owned()),
                client_ids_numeric: 8,
                ..key_ns(
                    CoreId::from_bytes([4; 16]),
                    "65a4f0000000000000000004",
                    None,
                )
            },
        ],
    );
    assert!(!p.slots[0].created);
    match &p.core[0] {
        TreatmentWrite::Replace { id, .. } => assert_eq!(*id, empty),
        TreatmentWrite::Insert { .. } => panic!("replace"),
    }
}

#[tokio::test]
async fn v1_treatments_027_4_absent_event_type_matches_absent() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![doc(T)]).await;
    let second = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                notes: Some(txt("x")),
                ..doc(T)
            }],
        )
        .await;
    assert!(!second[0].created);
    fx.ok(
        T + 3000,
        vec![V1TreatmentDoc {
            event_type: Sent::Value(txt("")),
            ..doc(T)
        }],
    )
    .await;
    assert_eq!(fx.rows().await, 2);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_4_absent_event_type_matches_absent() {
    let id = CoreId::from_bytes([14; 16]);
    let p = plan_keys(
        &[V1TreatmentDoc {
            notes: Some(txt("x")),
            ..doc(T)
        }],
        vec![],
        vec![],
        vec![key_hit(0, id, None, None)],
        vec![key_ns(id, G, None)],
    );
    assert!(!p.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_040_put_uses_the_amounts_rule() {
    let fx = fx().await;
    fx.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            carbs: Some(num(20.0)),
            ..typed(T, "Meal Bolus")
        }],
    )
    .await;
    fx.ok(
        T + 2000,
        vec![V1TreatmentDoc {
            carbs: Some(num(30.0)),
            ..typed(T, "Meal Bolus")
        }],
    )
    .await;
    assert_eq!(fx.rows().await, 2);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_040_put_uses_the_amounts_rule() {
    let id = CoreId::from_bytes([15; 16]);
    let p = plan_keys(
        &[V1TreatmentDoc {
            carbs: Some(num(30.0)),
            ..typed(T, "Meal Bolus")
        }],
        vec![],
        vec![],
        vec![key_hit(0, id, Some(20.0), None)],
        vec![key_ns(id, G, None)],
    );
    assert!(p.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_027_4_replace_restores_soft_deleted() {
    let fx = fx().await;
    fx.raw_fallback(RawFallback {
        id: [5; 16],
        ns_id: O,
        occurred_at: T,
        event_type: Some("Note"),
        carbs: None,
        insulin: None,
        identifier: None,
        sync_identifier: None,
        client_id: None,
        nsclient_id: None,
        numeric: 0,
        deleted_at: Some(T),
    })
    .await;
    fx.ok(T + 1000, vec![typed(T, "Note")]).await;
    let deleted: Option<i64> = sqlx::query_scalar("SELECT deleted_at FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("deleted");
    assert_eq!(deleted, None);
    assert_eq!(fx.rows().await, 1);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_4_replace_restores_soft_deleted() {
    let id = CoreId::from_bytes([5; 16]);
    let p = plan_keys(
        &[typed(T, "Note")],
        vec![],
        vec![],
        vec![key_hit(0, id, None, None)],
        vec![key_ns(id, O, None)],
    );
    assert!(!p.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_027_oldest_fallback_match_wins() {
    let fx = fx().await;
    fx.raw_fallback(RawFallback {
        id: [1; 16],
        ns_id: O,
        occurred_at: T,
        event_type: Some("Note"),
        carbs: None,
        insulin: None,
        identifier: None,
        sync_identifier: None,
        client_id: None,
        nsclient_id: None,
        numeric: 0,
        deleted_at: None,
    })
    .await;
    fx.raw_fallback(RawFallback {
        id: [2; 16],
        ns_id: "65a4f0000000000000000002",
        occurred_at: T,
        event_type: Some("Note"),
        carbs: None,
        insulin: None,
        identifier: None,
        sync_identifier: None,
        client_id: None,
        nsclient_id: None,
        numeric: 0,
        deleted_at: None,
    })
    .await;
    let written = fx.ok(T + 1000, vec![typed(T, "Note")]).await;
    assert_eq!(written[0].row, CoreId::from_bytes([1; 16]));
    let other: Option<String> =
        sqlx::query_scalar("SELECT ns_id FROM ns_treatments WHERE treatment_id = ?1")
            .bind([2u8; 16].to_vec())
            .fetch_one(fx.pool())
            .await
            .expect("other");
    assert_eq!(other.as_deref(), Some("65a4f0000000000000000002"));
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_oldest_fallback_match_wins() {
    let p = plan_keys(
        &[typed(T, "Note")],
        vec![],
        vec![],
        vec![
            key_hit(0, CoreId::from_bytes([1; 16]), None, None),
            key_hit(0, CoreId::from_bytes([2; 16]), None, None),
        ],
        vec![
            key_ns(CoreId::from_bytes([1; 16]), O, None),
            key_ns(
                CoreId::from_bytes([2; 16]),
                "65a4f0000000000000000002",
                None,
            ),
        ],
    );
    match &p.core[0] {
        TreatmentWrite::Replace { id, .. } => {
            assert_eq!(*id, CoreId::from_bytes([1; 16]));
        }
        TreatmentWrite::Insert { .. } => panic!("replace"),
    }
}

#[tokio::test]
async fn v1_treatments_027_4_stored_zero_is_not_absent() {
    let fx = fx().await;
    fx.raw_fallback(RawFallback {
        id: [6; 16],
        ns_id: O,
        occurred_at: T,
        event_type: Some("Meal Bolus"),
        carbs: Some(0.0),
        insulin: None,
        identifier: None,
        sync_identifier: None,
        client_id: None,
        nsclient_id: None,
        numeric: 0,
        deleted_at: None,
    })
    .await;
    let written = fx.ok(T + 1000, vec![typed(T, "Meal Bolus")]).await;
    assert!(written[0].created);
    assert_eq!(fx.rows().await, 2);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_4_stored_zero_is_not_absent() {
    let id = CoreId::from_bytes([6; 16]);
    let p = plan_keys(
        &[typed(T, "Meal Bolus")],
        vec![],
        vec![],
        vec![key_hit(0, id, Some(0.0), None)],
        vec![key_ns(id, O, None)],
    );
    assert!(p.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_027_created_at_matches_as_instant() {
    let fx = fx().await;
    fx.raw_fallback(RawFallback {
        id: [7; 16],
        ns_id: O,
        occurred_at: T,
        event_type: Some("Note"),
        carbs: None,
        insulin: None,
        identifier: None,
        sync_identifier: None,
        client_id: None,
        nsclient_id: None,
        numeric: 0,
        deleted_at: None,
    })
    .await;
    let written = fx.ok(T + 1000, vec![typed(T, "Note")]).await;
    assert!(!written[0].created);
    assert_eq!(written[0].row, CoreId::from_bytes([7; 16]));
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_created_at_matches_as_instant() {
    let id = CoreId::from_bytes([7; 16]);
    let p = plan_keys(
        &[typed(T, "Note")],
        vec![],
        vec![],
        vec![key_hit(0, id, None, None)],
        vec![key_ns(id, O, None)],
    );
    assert!(!p.slots[0].created);
}

#[tokio::test]
async fn nul_bytes_never_count_as_empty_and_compare_exactly() {
    {
        let fx = fx().await;
        fx.ok(
            T + 1000,
            vec![V1TreatmentDoc {
                client_id: Sent::Value(txt("\0")),
                ..typed(T, "Note")
            }],
        )
        .await;
        fx.ok(T + 2000, vec![typed(T, "Note")]).await;
        assert_eq!(fx.rows().await, 2);
        fx.db.close().await;
    }

    let fx = fx().await;
    fx.ok(T + 3000, vec![typed(T, "Note\0")]).await;
    fx.ok(T + 4000, vec![typed(T, "Note")]).await;
    assert_eq!(fx.rows().await, 2);
    fx.ok(T + 5000, vec![ident_doc(T, "a\0")]).await;
    let replaced = fx
        .ok(
            T + 6000,
            vec![V1TreatmentDoc {
                notes: Some(txt("n")),
                ..ident_doc(T, "a\0")
            }],
        )
        .await;
    assert!(!replaced[0].created);
    fx.ok(T + 7000, vec![ident_doc(T, "a")]).await;
    let notes = fx
        .ok(
            T + 8000,
            vec![V1TreatmentDoc {
                notes: Some(txt("x\0y")),
                identifier: Sent::Value(txt("nul-notes")),
                ..doc(T)
            }],
        )
        .await;
    let got = fx.store.get_by_ns_id(&notes[0].ns_id).await.expect("get");
    assert_eq!(
        got[0].core.values.notes.as_ref().map(BoundedText::as_str),
        Some("x\0y")
    );
    fx.db.close().await;
}

#[test]
fn plan_nul_bytes_never_count_as_empty_and_compare_exactly() {
    let id = CoreId::from_bytes([16; 16]);
    let p = plan_keys(
        &[typed(T, "Note")],
        vec![],
        vec![],
        vec![key_hit(0, id, None, None)],
        vec![KeyNs {
            client_id: Some("\0".to_owned()),
            ..key_ns(id, G, None)
        }],
    );
    assert!(p.slots[0].created);
}

#[tokio::test]
async fn v1_treatments_027_in_batch_follows_replaced_state() {
    let fx = fx().await;
    fx.ok(
        T + 1000,
        vec![V1TreatmentDoc {
            id: Some(oid(O)),
            sync_identifier: Sent::Value(txt("s-1")),
            ..typed(T, "Bolus")
        }],
    )
    .await;
    let written = fx
        .ok(
            T + 2000,
            vec![
                V1TreatmentDoc {
                    id: Some(oid(O)),
                    sync_identifier: Sent::Value(txt("s-1")),
                    ..typed(T + 5, "Bolus")
                },
                with_sync(typed(T, "Bolus"), "s-1"),
                with_sync(typed(T + 5, "Bolus"), "s-1"),
            ],
        )
        .await;
    assert_eq!(fx.rows().await, 2);
    assert!(!written[0].created);
    assert_eq!(written[0].ns_id, O);
    assert!(written[1].created);
    assert!(!written[2].created);
    assert_eq!(written[2].ns_id, O);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_in_batch_follows_replaced_state() {
    let id = CoreId::from_bytes([17; 16]);
    let p = plan_keys(
        &[
            V1TreatmentDoc {
                id: Some(oid(O)),
                sync_identifier: Sent::Value(txt("s-1")),
                ..typed(T + 5, "Bolus")
            },
            with_sync(typed(T, "Bolus"), "s-1"),
            with_sync(typed(T + 5, "Bolus"), "s-1"),
        ],
        vec![],
        vec![object_hit(id, O, 0, None)],
        vec![key_hit(0, id, None, None)],
        vec![KeyNs {
            sync_identifier: Some("s-1".to_owned()),
            ..key_ns(id, O, None)
        }],
    );
    assert!(!p.slots[0].created);
    assert!(p.slots[1].created);
    assert!(!p.slots[2].created);
    assert_eq!(write_kind(&p), ["replace", "insert"]);
}

#[tokio::test]
async fn v1_treatments_032_results_in_request_order() {
    let fx = fx().await;
    fx.ok(T + 1000, vec![typed(T + 1000, "Note")]).await;
    let written = fx
        .ok(
            T + 2000,
            vec![
                typed(T + 1, "Note"),
                typed(T + 1000, "Note"),
                typed(T + 2, "Note"),
            ],
        )
        .await;
    assert_eq!(written.len(), 3);
    assert!(written[0].created);
    assert!(!written[1].created);
    assert!(written[2].created);
    assert_eq!(written[0].modified_at.get(), T + 2000);
    assert_eq!(written[1].modified_at.get(), T + 2001);
    assert_eq!(written[2].modified_at.get(), T + 2002);
    assert_eq!(
        written[1].server_created_at,
        Some(EpochMillis::new(T + 1000))
    );
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_032_results_in_request_order() {
    let id = CoreId::from_bytes([18; 16]);
    let p = plan_keys(
        &[
            typed(T + 1, "Note"),
            typed(T + 1000, "Note"),
            typed(T + 2, "Note"),
        ],
        vec![],
        vec![],
        vec![key_hit(1, id, None, None)],
        vec![key_ns(id, G, None)],
    );
    assert!(p.slots[0].created);
    assert!(!p.slots[1].created);
    assert!(p.slots[2].created);
}

#[tokio::test]
async fn v1_treatments_027_in_batch_rule3_twice() {
    let fx = fx().await;
    let written = fx
        .ok(
            T + 1000,
            vec![
                V1TreatmentDoc {
                    insulin: Some(num(1.0)),
                    ..with_sync(typed(T, "Bolus"), "s-1")
                },
                V1TreatmentDoc {
                    insulin: Some(num(2.0)),
                    ..with_sync(typed(T, "Bolus"), "s-1")
                },
            ],
        )
        .await;
    assert_eq!(fx.rows().await, 1);
    assert_eq!(
        written.iter().map(|w| w.created).collect::<Vec<_>>(),
        [true, false]
    );
    assert_eq!(written[0].modified_at, written[1].modified_at);
    let insulin: Option<f64> = sqlx::query_scalar("SELECT insulin FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("insulin");
    assert_eq!(insulin, Some(2.0));
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_in_batch_rule3_twice() {
    let p = plan(
        &[
            V1TreatmentDoc {
                insulin: Some(num(1.0)),
                ..with_sync(typed(T, "Bolus"), "s-1")
            },
            V1TreatmentDoc {
                insulin: Some(num(2.0)),
                ..with_sync(typed(T, "Bolus"), "s-1")
            },
        ],
        vec![],
        vec![],
    );
    assert_eq!(write_kind(&p), ["insert"]);
    assert!(p.slots[0].created);
    assert!(!p.slots[1].created);
}

#[tokio::test]
async fn v1_treatments_027_in_batch_rule4_skips_planned_client_id_row() {
    let fx = fx().await;
    fx.ok(
        T + 1000,
        vec![with_sync(typed(T, "Note"), "s-1"), typed(T, "Note")],
    )
    .await;
    assert_eq!(fx.rows().await, 2);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_in_batch_rule4_skips_planned_client_id_row() {
    let p = plan(
        &[with_sync(typed(T, "Note"), "s-1"), typed(T, "Note")],
        vec![],
        vec![],
    );
    assert_eq!(write_kind(&p), ["insert", "insert"]);
}

#[tokio::test]
async fn v1_treatments_027_oldest_match_across_stored_and_planned() {
    let fx = fx().await;
    fx.raw_fallback(RawFallback {
        id: [0xff; 16],
        ns_id: O,
        occurred_at: T,
        event_type: Some("Note"),
        carbs: None,
        insulin: None,
        identifier: None,
        sync_identifier: Some("s-1"),
        client_id: None,
        nsclient_id: None,
        numeric: 0,
        deleted_at: None,
    })
    .await;
    let written = fx
        .ok(
            T + 1000,
            vec![
                V1TreatmentDoc {
                    uuid: Sent::Value(txt("u-1")),
                    ..with_sync(typed(T, "Note"), "s-1")
                },
                with_sync(typed(T, "Note"), "s-1"),
            ],
        )
        .await;
    assert!(written[0].created);
    assert!(!written[1].created);
    assert_eq!(written[1].row, written[0].row);
    assert_eq!(fx.rows().await, 2);
    fx.db.close().await;
}

#[test]
fn plan_v1_treatments_027_oldest_match_across_stored_and_planned() {
    let stored = CoreId::from_bytes([0xff; 16]);
    let p = plan_keys(
        &[
            V1TreatmentDoc {
                uuid: Sent::Value(txt("u-1")),
                ..with_sync(typed(T, "Note"), "s-1")
            },
            with_sync(typed(T, "Note"), "s-1"),
        ],
        vec![],
        vec![],
        vec![key_hit(0, stored, None, None)],
        vec![KeyNs {
            sync_identifier: Some("s-1".to_owned()),
            ..key_ns(stored, O, None)
        }],
    );
    assert!(p.slots[0].created);
    assert!(!p.slots[1].created);
    assert_eq!(p.slots[1].row, p.slots[0].row);
}

#[test]
fn companion_with_identifier_or_id_is_internal() {
    let with_ident = plan_v1(
        &[V1TreatmentDoc {
            identifier: Sent::Value(txt(U)),
            ..companion(T)
        }],
        vec![],
        vec![],
        vec![],
        vec![],
        &IdSource::sequence(T as u64, 1),
        &NsIdSource::sequence(1_768_464_000, 1),
    );
    assert!(matches!(with_ident, Err(NsTreatmentsError::Internal)));
    let with_id = plan_v1(
        &[V1TreatmentDoc {
            id: Some(oid(O)),
            ..companion(T)
        }],
        vec![],
        vec![],
        vec![],
        vec![],
        &IdSource::sequence(T as u64, 1),
        &NsIdSource::sequence(1_768_464_000, 1),
    );
    assert!(matches!(with_id, Err(NsTreatmentsError::Internal)));
}

#[test]
fn plan_v1_same_key_batch_is_not_quadratic() {
    let stored: Vec<_> = (0u64..10_000)
        .map(|i| {
            let mut bytes = [0u8; 16];
            bytes[8..].copy_from_slice(&(i + 1).to_be_bytes());
            CoreId::from_bytes(bytes)
        })
        .collect();
    let hits: Vec<_> = stored
        .iter()
        .map(|id| key_hit(0, *id, None, None))
        .collect();
    let ns: Vec<_> = stored
        .iter()
        .enumerate()
        .map(|(i, id)| KeyNs {
            sync_identifier: Some(format!("stored-{i}")),
            ..key_ns(*id, &format!("{i:024x}"), None)
        })
        .collect();
    let docs: Vec<_> = (0..10_000)
        .map(|i| with_sync(typed(T, "Bolus"), &format!("new-{i}")))
        .collect();
    let start = std::time::Instant::now();
    let p = plan_keys(&docs, vec![], vec![], hits, ns);
    assert_eq!(p.core.len(), 10_000);
    assert!(p.slots.iter().all(|s| s.created));
    assert!(
        start.elapsed().as_secs() < 5,
        "same-key planner took {:?}",
        start.elapsed()
    );
}

fn with_uuid(mut doc: V1TreatmentDoc, uuid: &str) -> V1TreatmentDoc {
    doc.uuid = Sent::Value(txt(uuid));
    doc
}

#[test]
fn plan_v1_shared_sync_distinct_uuid_is_linear() {
    let docs: Vec<_> = (0..10_000)
        .map(|i| with_uuid(with_sync(typed(T, "Bolus"), "shared"), &format!("u-{i}")))
        .collect();
    reset_rule3_lookups();
    let start = std::time::Instant::now();
    let p = plan_keys(&docs, vec![], vec![], vec![], vec![]);
    let lookups = rule3_lookups();
    assert_eq!(p.core.len(), 10_000);
    assert!(p.slots.iter().all(|s| s.created));
    assert_eq!(lookups, 20_000, "one planned and one stored lookup per doc");
    assert!(
        start.elapsed().as_secs() < 5,
        "shared-sync planner took {:?}",
        start.elapsed()
    );

    let stored: Vec<_> = (0u64..20_000)
        .map(|i| {
            let mut bytes = [0u8; 16];
            bytes[8..].copy_from_slice(&(i + 1).to_be_bytes());
            CoreId::from_bytes(bytes)
        })
        .collect();
    let hits: Vec<_> = stored
        .iter()
        .map(|id| key_hit(0, *id, None, None))
        .collect();
    let ns: Vec<_> = stored
        .iter()
        .enumerate()
        .map(|(i, id)| KeyNs {
            sync_identifier: Some("shared".to_owned()),
            client_uuid: Some(format!("stored-{i}")),
            ..key_ns(*id, &format!("{i:024x}"), None)
        })
        .collect();
    let retry: Vec<_> = (0..5_000)
        .map(|i| {
            with_uuid(
                with_sync(typed(T, "Bolus"), "shared"),
                &format!("stored-{i}"),
            )
        })
        .collect();
    reset_rule3_lookups();
    let start = std::time::Instant::now();
    let replaced = plan_keys(&retry, vec![], vec![], hits, ns);
    let lookups = rule3_lookups();
    assert_eq!(replaced.core.len(), 5_000);
    assert!(replaced.slots.iter().all(|s| !s.created));
    assert_eq!(lookups, 10_000, "one planned and one stored lookup per doc");
    assert!(
        start.elapsed().as_secs() < 5,
        "shared-sync stored planner took {:?}",
        start.elapsed()
    );
}

#[tokio::test]
async fn write_v1_crosses_every_chunk_boundary() {
    let fx = fx().await;
    let first: Vec<_> = (0..1_000)
        .map(|i| V1TreatmentDoc {
            insulin: Some(num(1.0)),
            ..with_sync(typed(T, "Bolus"), &format!("s-{i}"))
        })
        .collect();
    let written = fx.ok(T + 1000, first).await;
    assert_eq!(fx.rows().await, 1_000);
    assert!(written.iter().all(|w| w.created));
    let second: Vec<_> = (0..1_000)
        .map(|i| V1TreatmentDoc {
            insulin: Some(num(2.0)),
            ..with_sync(typed(T, "Bolus"), &format!("s-{i}"))
        })
        .collect();
    let retried = fx.ok(T + 10_000, second).await;
    assert_eq!(fx.rows().await, 1_000);
    assert!(retried.iter().all(|w| !w.created));
    for pair in retried.windows(2) {
        assert!(pair[0].modified_at < pair[1].modified_at);
    }
    let insulin: f64 = sqlx::query_scalar("SELECT insulin FROM treatments LIMIT 1")
        .fetch_one(fx.pool())
        .await
        .expect("insulin");
    assert_eq!(insulin, 2.0);

    let idents: Vec<_> = (0..4_097)
        .map(|i| ident_doc(T, &format!("chunk-{i}")))
        .collect();
    let inserted = fx.ok(T + 20_000, idents).await;
    assert_eq!(inserted.len(), 4_097);
    assert!(inserted.iter().all(|w| w.created));
    let again: Vec<_> = (0..4_097)
        .map(|i| ident_doc(T, &format!("chunk-{i}")))
        .collect();
    let replaced = fx.ok(T + 30_000, again).await;
    assert!(replaced.iter().all(|w| !w.created));
    fx.db.close().await;
}

#[tokio::test]
async fn find_keys_and_fetch_keys_skip_empty() {
    let db = test_db::open().await;
    sqlx::query("DROP TABLE ns_treatments")
        .execute(&db.pool)
        .await
        .expect("drop ns");
    sqlx::query("DROP TABLE treatments")
        .execute(&db.pool)
        .await
        .expect("drop core");
    {
        let mut conn = db.pool.acquire().await.expect("acquire");
        let keys = core::find_keys(&mut conn, &[]).await.expect("empty keys");
        assert!(keys.is_empty());
        let fetched = fetch_keys(&mut conn, &[]).await.expect("empty fetch");
        assert!(fetched.is_empty());
        let err = fetch_keys(&mut conn, &[CoreId::from_bytes([1; 16])])
            .await
            .expect_err("statement against missing table");
        assert!(err.to_string().contains("ns_treatments"), "{err}");
        let key = TreatmentKey {
            occurred_at: at(T),
            event_type: None,
        };
        let err = core::find_keys(&mut conn, &[key])
            .await
            .expect_err("statement against missing table");
        assert!(err.to_string().contains("treatments"), "{err}");
    }
    db.close().await;
}

#[tokio::test]
async fn explain_fetch_keys_uses_primary_key() {
    let fx = fx().await;
    let mut seeded = 0;
    while seeded < 2_000 {
        let n = (2_000 - seeded).min(500);
        let docs: Vec<_> = (0..n)
            .map(|i| ident_doc(T + (seeded + i) as i64, &format!("fk-{seeded}-{i}")))
            .collect();
        fx.ok(T + 1000, docs).await;
        seeded += n;
    }
    let ids: Vec<CoreId> = sqlx::query_scalar("SELECT id FROM treatments LIMIT 1000")
        .fetch_all(fx.pool())
        .await
        .expect("ids");
    async fn plan_fetch(fx: &Fx, ids: &[CoreId]) -> String {
        query_plan_sql(fx.pool(), &plan_sql(&build_fetch_keys_query(ids))).await
    }
    let full = plan_fetch(&fx, &ids).await;
    assert!(full.contains("sqlite_autoindex_ns_treatments_1"), "{full}");
    assert_search(&full, "n");
    let one = plan_fetch(&fx, &ids[..1]).await;
    assert!(one.contains("sqlite_autoindex_ns_treatments_1"), "{one}");
    assert_search(&one, "n");
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    let full = plan_fetch(&fx, &ids).await;
    assert!(full.contains("sqlite_autoindex_ns_treatments_1"), "{full}");
    assert_search(&full, "n");
    let one = plan_fetch(&fx, &ids[..1]).await;
    assert!(one.contains("sqlite_autoindex_ns_treatments_1"), "{one}");
    assert_search(&one, "n");
    fx.db.close().await;
}

#[tokio::test]
async fn fetch_keys_missing_ns_row_is_an_error() {
    let fx = fx().await;
    sqlx::query("INSERT INTO treatments (id, occurred_at, event_type) VALUES (?1, ?2, ?3)")
        .bind([8u8; 16].to_vec())
        .bind(T)
        .bind("Note")
        .execute(fx.pool())
        .await
        .expect("core only");
    let before = fx.last().await;
    let err = fx
        .write(T + 1000, vec![typed(T, "Note")])
        .await
        .expect_err("missing ns");
    assert!(matches!(err, NsTreatmentsError::MissingNsRow), "{err:?}");
    assert_eq!(fx.scalar("SELECT count(*) FROM treatments").await, 1);
    assert_eq!(fx.scalar("SELECT count(*) FROM ns_treatments").await, 0);
    assert_eq!(fx.last().await, before);
    fx.db.close().await;
}

#[tokio::test]
#[ignore = "P3 timings: release build, 200 000-row temp DB"]
async fn p3_write_v1_fallback_timings() {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T + 1000));
    let store = TreatmentsStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::new(DriftWarner::new()),
        IdSource::System,
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    let mut seeded = 0;
    while seeded < 200_000 {
        let n = (200_000 - seeded).min(1_000);
        let docs: Vec<_> = (0..n)
            .map(|i| {
                let k = seeded + i;
                V1TreatmentDoc {
                    identifier: Sent::Value(txt(&format!("p3-{k}"))),
                    ..doc(T + k as i64)
                }
            })
            .collect();
        store
            .write_v1(t1scout_core::audit::test_audit_context(), docs)
            .await
            .expect("seed");
        seeded += n;
    }
    async fn time_batch(store: &TreatmentsStore, docs: Vec<V1TreatmentDoc>) -> u128 {
        let start = std::time::Instant::now();
        store
            .write_v1(t1scout_core::audit::test_audit_context(), docs)
            .await
            .expect("batch");
        start.elapsed().as_millis()
    }
    let rule3 = |prefix: &str, n: usize, insulin: f64, at0: i64| {
        (0..n)
            .map(|i| V1TreatmentDoc {
                insulin: Some(num(insulin)),
                ..with_sync(typed(at0 + i as i64, "Bolus"), &format!("{prefix}-{i}"))
            })
            .collect::<Vec<_>>()
    };
    let same_key_rule3 = |prefix: &str, n: usize, at0: i64| {
        (0..n)
            .map(|i| with_sync(typed(at0, "Bolus"), &format!("{prefix}-{i}")))
            .collect::<Vec<_>>()
    };
    let shared_sync_rule3 = |n: usize, at0: i64, uuid_prefix: &str| {
        (0..n)
            .map(|i| {
                with_uuid(
                    with_sync(typed(at0, "Bolus"), "shared"),
                    &format!("{uuid_prefix}-{i}"),
                )
            })
            .collect::<Vec<_>>()
    };
    let same_key_rule4 = |n: usize, at0: i64| {
        (0..n)
            .map(|i| V1TreatmentDoc {
                carbs: Some(num(i as f64 + 1.0)),
                ..typed(at0, "Meal Bolus")
            })
            .collect::<Vec<_>>()
    };
    println!(
        "before ANALYZE rule3 1000 fresh {} ms",
        time_batch(&store, rule3("r3a", 1_000, 1.0, T)).await
    );
    println!(
        "before ANALYZE rule3 1000 retry {} ms",
        time_batch(&store, rule3("r3a", 1_000, 2.0, T)).await
    );
    println!(
        "before ANALYZE rule3 5000 fresh {} ms",
        time_batch(&store, rule3("r3b", 5_000, 1.0, T + 10_000)).await
    );
    println!(
        "before ANALYZE rule3 5000 retry {} ms",
        time_batch(&store, rule3("r3b", 5_000, 2.0, T + 10_000)).await
    );
    println!(
        "before ANALYZE adversarial 10000 rule3 one key {} ms",
        time_batch(&store, same_key_rule3("adv3", 10_000, T + 20_000)).await
    );
    println!(
        "before ANALYZE adversarial 10000 rule3 shared sync distinct uuid {} ms",
        time_batch(&store, shared_sync_rule3(10_000, T + 20_001, "u")).await
    );
    println!(
        "before ANALYZE adversarial 10000 rule4 one key {} ms",
        time_batch(&store, same_key_rule4(10_000, T + 20_050)).await
    );
    let stored_same: Vec<_> = (0..20_000)
        .map(|i| with_sync(typed(T + 20_080, "Note"), &format!("same-{i}")))
        .collect();
    store
        .write_v1(t1scout_core::audit::test_audit_context(), stored_same)
        .await
        .expect("same key seed");
    println!(
        "before ANALYZE adversarial 5000 retry vs 20000 stored {} ms",
        time_batch(
            &store,
            (0..5_000)
                .map(|i| with_sync(typed(T + 20_080, "Note"), &format!("same-{i}")))
                .collect()
        )
        .await
    );
    store
        .write_v1(
            t1scout_core::audit::test_audit_context(),
            shared_sync_rule3(20_000, T + 20_090, "stored"),
        )
        .await
        .expect("shared sync seed");
    println!(
        "before ANALYZE adversarial 5000 shared sync vs 20000 stored {} ms",
        time_batch(&store, shared_sync_rule3(5_000, T + 20_090, "stored")).await
    );
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    let after = T + 1_000_000;
    println!(
        "after ANALYZE rule3 1000 fresh {} ms",
        time_batch(&store, rule3("r3c", 1_000, 1.0, after)).await
    );
    println!(
        "after ANALYZE rule3 1000 retry {} ms",
        time_batch(&store, rule3("r3c", 1_000, 2.0, after)).await
    );
    println!(
        "after ANALYZE rule3 5000 fresh {} ms",
        time_batch(&store, rule3("r3d", 5_000, 1.0, after + 10_000)).await
    );
    println!(
        "after ANALYZE rule3 5000 retry {} ms",
        time_batch(&store, rule3("r3d", 5_000, 2.0, after + 10_000)).await
    );
    println!(
        "after ANALYZE adversarial 10000 rule3 one key {} ms",
        time_batch(&store, same_key_rule3("adv3b", 10_000, after + 20_000)).await
    );
    println!(
        "after ANALYZE adversarial 10000 rule3 shared sync distinct uuid {} ms",
        time_batch(&store, shared_sync_rule3(10_000, after + 20_001, "u")).await
    );
    println!(
        "after ANALYZE adversarial 10000 rule4 one key {} ms",
        time_batch(&store, same_key_rule4(10_000, after + 20_050)).await
    );
    let stored_same_after: Vec<_> = (0..20_000)
        .map(|i| with_sync(typed(after + 20_080, "Note"), &format!("sameb-{i}")))
        .collect();
    store
        .write_v1(t1scout_core::audit::test_audit_context(), stored_same_after)
        .await
        .expect("same key seed after");
    println!(
        "after ANALYZE adversarial 5000 retry vs 20000 stored {} ms",
        time_batch(
            &store,
            (0..5_000)
                .map(|i| with_sync(typed(after + 20_080, "Note"), &format!("sameb-{i}")))
                .collect()
        )
        .await
    );
    store
        .write_v1(
            t1scout_core::audit::test_audit_context(),
            shared_sync_rule3(20_000, after + 20_090, "storedb"),
        )
        .await
        .expect("shared sync seed after");
    println!(
        "after ANALYZE adversarial 5000 shared sync vs 20000 stored {} ms",
        time_batch(&store, shared_sync_rule3(5_000, after + 20_090, "storedb")).await
    );
    db.close().await;
}

// ---- 127.3 get_by_identifier / deletes ----

const FORM_X: &str = "65a4f00000000000000000aa";
const FORM_V: &str = "65a4f00000000000000000bb";
const FORM_Y: &str = "65a4f00000000000000000cc";
const FORM_X2: &str = "65a4f00000000000000000dd";
const FIVE_DAYS_MS: i64 = 5 * 24 * 60 * 60 * 1_000;

fn tid(n: u8) -> [u8; 16] {
    let mut bytes = [0_u8; 16];
    bytes[15] = n;
    bytes
}

fn core_of(bytes: [u8; 16]) -> CoreId {
    CoreId::from_bytes(bytes)
}

impl Fx {
    async fn ident(&self, identifier: &str) -> Option<NsTreatment> {
        self.store
            .get_by_identifier(identifier)
            .await
            .expect("get_by_identifier")
    }

    async fn by_ns(&self, id: &str) -> Vec<NsTreatment> {
        self.store.get_by_ns_id(id).await.expect("get_by_ns_id")
    }

    async fn one(&self, id: &str) -> NsTreatment {
        self.by_ns(id).await.into_iter().next().expect("row")
    }

    async fn soft(&self, identifier: &str, modified_by: Option<&BoundedText<256>>) -> V3Delete {
        self.clock.set(EpochMillis::new(T + 2000));
        self.store
            .soft_delete(
                t1scout_core::audit::test_audit_context(),
                identifier,
                modified_by,
            )
            .await
            .expect("soft_delete")
    }

    async fn soft_mark(&self, id: [u8; 16], at: i64) {
        sqlx::query("UPDATE treatments SET deleted_at = ?1 WHERE id = ?2")
            .bind(at)
            .bind(id.to_vec())
            .execute(self.pool())
            .await
            .expect("soft delete");
    }

    async fn keep_extra_app(&self, id: [u8; 16], extra: &str) {
        sqlx::query(
            "UPDATE ns_treatments SET extra = jsonb(?1), app = 'keep-app' WHERE treatment_id = ?2",
        )
        .bind(extra)
        .bind(id.to_vec())
        .execute(self.pool())
        .await
        .expect("keep extra");
    }
}

#[tokio::test]
async fn v3_common_051_get_by_identifier_prefers_identifier_row() {
    let fx = fx().await;
    fx.raw(tid(1), "65a4f0000000000000000001", 0, Some("same"), T)
        .await;
    fx.raw(tid(2), "same", 1, None, T).await;
    let got = fx.ident("same").await.expect("found");
    assert_eq!(got.ns.ns_id, "65a4f0000000000000000001");
    fx.db.close().await;
}

#[tokio::test]
async fn v3_common_051_get_by_identifier_mongo_identifier_order() {
    let fx = fx().await;
    fx.raw(tid(1), "other-a", 1, Some("aaa"), T).await;
    fx.raw(tid(2), "aaa", 1, Some("zzz"), T).await;
    let got = fx.ident("aaa").await.expect("found");
    assert_eq!(got.ns.ns_id, "aaa");
    assert_eq!(got.ns.identifier.as_deref(), Some("zzz"));
    fx.db.close().await;
}

#[tokio::test]
async fn v3_common_051_get_by_identifier_objectid_before_string() {
    let fx = fx().await;
    fx.raw(tid(1), "65a4f00000000000000000aa", 0, Some("dup"), T)
        .await;
    fx.raw(tid(2), "zzzz", 1, Some("dup"), T).await;
    let got = fx.ident("dup").await.expect("found");
    assert_eq!(got.ns.ns_id, "65a4f00000000000000000aa");
    fx.db.close().await;
}

#[tokio::test]
async fn v3_common_051_get_by_identifier_larger_id() {
    let fx = fx().await;
    fx.raw(tid(1), "65a4f0000000000000000001", 0, Some("dup"), T)
        .await;
    fx.raw(tid(2), "65a4f0000000000000000002", 0, Some("dup"), T)
        .await;
    let got = fx.ident("dup").await.expect("found");
    assert_eq!(got.ns.ns_id, "65a4f0000000000000000002");
    fx.db.close().await;
}

#[tokio::test]
async fn v3_common_051_get_by_identifier_hex_forms() {
    let fx = fx().await;
    fx.raw(tid(1), O, 0, None, T).await;
    assert_eq!(
        fx.ident("65A4F0000000000000000001")
            .await
            .expect("upper")
            .ns
            .ns_id,
        O
    );
    fx.raw(tid(2), "65a4f0000000000000000002", 1, None, T).await;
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
    fx.raw(tid(3), "other-hex", 1, Some("ABC"), T).await;
    assert!(fx.ident("abc").await.is_none());
    fx.db.close().await;
}

#[tokio::test]
async fn v3_common_051_get_by_identifier_non_hex_exact() {
    let fx = fx().await;
    fx.raw(tid(1), "custom-id", 1, None, T).await;
    assert_eq!(
        fx.ident("custom-id").await.expect("exact").ns.ns_id,
        "custom-id"
    );
    assert!(fx.ident("custom-id ").await.is_none());
    assert!(fx.ident("CUSTOM-ID").await.is_none());
    fx.db.close().await;
}

#[tokio::test]
async fn v3_common_051_get_by_identifier_not_found() {
    let fx = fx().await;
    fx.raw(tid(1), "empty-ident", 1, Some(""), T).await;
    let before_rows = fx.rows().await;
    let before_clock = fx.last().await;
    assert!(fx.ident("no-such").await.is_none());
    assert!(fx.ident("").await.is_none());
    assert!(fx.ident(&"x".repeat(1_025)).await.is_none());
    assert_eq!(fx.rows().await, before_rows);
    assert_eq!(fx.last().await, before_clock);
    fx.db.close().await;
}

#[tokio::test]
async fn v3_common_051_get_by_identifier_returns_soft_deleted() {
    let fx = fx().await;
    fx.raw(tid(1), "soft-id", 1, Some("soft-id"), T).await;
    fx.soft_mark(tid(1), T + 1500).await;
    let got = fx.ident("soft-id").await.expect("deleted still returned");
    assert_eq!(got.core.deleted_at, Some(EpochMillis::new(T + 1500)));
    fx.db.close().await;
}

#[tokio::test]
async fn v3_common_051_get_by_identifier_nul_exact() {
    let fx = fx().await;
    fx.raw(tid(1), "nul-row", 1, Some("a\0b"), T).await;
    fx.raw(tid(2), "plain-a", 1, Some("a"), T).await;
    let got = fx.ident("a\0b").await.expect("nul");
    assert_eq!(got.ns.ns_id, "nul-row");
    assert_eq!(fx.ident("a").await.expect("plain").ns.ns_id, "plain-a");
    fx.db.close().await;
}

#[tokio::test]
async fn v1_treatments_050_delete_v1_by_id_forms() {
    let fx = fx().await;
    fx.raw(tid(1), O, 0, None, T).await;
    fx.raw(tid(2), "cccccccccccccccccccccccc", 0, Some(U), T)
        .await;
    fx.raw(tid(3), "custom-id", 1, None, T).await;
    assert_eq!(
        fx.store
            .delete_v1_by_id(
                t1scout_core::audit::test_audit_context(),
                "65A4F0000000000000000001"
            )
            .await
            .expect("hex"),
        1
    );
    assert!(fx.by_ns(O).await.is_empty());
    assert_eq!(
        fx.store
            .delete_v1_by_id(t1scout_core::audit::test_audit_context(), U)
            .await
            .expect("uuid"),
        1
    );
    assert!(fx.by_ns(U).await.is_empty());
    assert_eq!(
        fx.store
            .delete_v1_by_id(t1scout_core::audit::test_audit_context(), "custom-id")
            .await
            .expect("exact"),
        1
    );
    assert!(fx.by_ns("custom-id").await.is_empty());
    fx.db.close().await;
}

#[tokio::test]
async fn v1_treatments_050_delete_skips_four_day_window() {
    let fx = fx().await;
    fx.raw(tid(1), O, 0, None, T - FIVE_DAYS_MS).await;
    assert_eq!(
        fx.store
            .delete_v1_by_id(t1scout_core::audit::test_audit_context(), O)
            .await
            .expect("old"),
        1
    );
    assert!(fx.by_ns(O).await.is_empty());
    fx.db.close().await;
}

#[tokio::test]
async fn v1_treatments_052_unknown_id_deleted_count_zero() {
    let fx = fx().await;
    fx.raw(tid(1), O, 0, None, T).await;
    let before_rows = fx.rows().await;
    let before_clock = fx.last().await;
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
            .delete_v1_by_id(t1scout_core::audit::test_audit_context(), "")
            .await
            .expect("empty"),
        0
    );
    assert_eq!(fx.rows().await, before_rows);
    assert_eq!(fx.last().await, before_clock);
    fx.db.close().await;
}

#[tokio::test]
async fn v1_treatments_052_uuid_deletes_every_match() {
    let fx = fx().await;
    fx.raw(tid(1), "other-uuid-row", 1, Some(U), T).await;
    fx.raw(tid(2), U, 1, None, T).await;
    assert_eq!(
        fx.store
            .delete_v1_by_id(t1scout_core::audit::test_audit_context(), U)
            .await
            .expect("uuid"),
        2
    );
    assert_eq!(fx.rows().await, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn v1_query_091_v1_delete_removes_soft_deleted() {
    let fx = fx().await;
    fx.raw(tid(1), O, 0, None, T).await;
    fx.soft_mark(tid(1), T + 1500).await;
    assert_eq!(
        fx.store
            .delete_v1_by_id(t1scout_core::audit::test_audit_context(), O)
            .await
            .expect("deleted"),
        1
    );
    assert!(fx.by_ns(O).await.is_empty());
    fx.db.close().await;
}

#[tokio::test]
async fn v1_query_070_hex_path_does_not_delete_identifier_row() {
    let fx = fx().await;
    fx.raw(tid(1), "other-id", 1, Some(O), T).await;
    assert_eq!(
        fx.store
            .delete_v1_by_id(t1scout_core::audit::test_audit_context(), O)
            .await
            .expect("hex"),
        0
    );
    assert_eq!(fx.one("other-id").await.ns.identifier.as_deref(), Some(O));
    fx.db.close().await;
}

#[tokio::test]
async fn v1_treatments_050_non_uuid_path_does_not_delete_identifier_row() {
    let fx = fx().await;
    fx.raw(tid(1), "other-id", 1, Some("custom-id"), T).await;
    assert_eq!(
        fx.store
            .delete_v1_by_id(t1scout_core::audit::test_audit_context(), "custom-id")
            .await
            .expect("path"),
        0
    );
    assert_eq!(
        fx.one("other-id").await.ns.identifier.as_deref(),
        Some("custom-id")
    );
    fx.db.close().await;
}

#[tokio::test]
async fn v1_query_071_uppercase_uuid_does_not_delete_lowercase_identifier() {
    let fx = fx().await;
    let lower = U.to_ascii_lowercase();
    fx.raw(tid(1), "lower-uuid-row", 1, Some(&lower), T).await;
    assert_eq!(
        fx.store
            .delete_v1_by_id(t1scout_core::audit::test_audit_context(), U)
            .await
            .expect("upper"),
        0
    );
    assert_eq!(
        fx.one("lower-uuid-row").await.ns.identifier.as_deref(),
        Some(lower.as_str())
    );
    fx.db.close().await;
}

#[tokio::test]
async fn v1_treatments_052_v1_delete_leaves_clock_and_other_modified_at() {
    let fx = fx().await;
    fx.raw(tid(1), O, 0, None, T).await;
    fx.raw(tid(2), "keep-id", 1, Some("keep"), T).await;
    sqlx::query("UPDATE treatments SET modified_at = ?1 WHERE id = ?2")
        .bind(T + 500)
        .bind(tid(2).to_vec())
        .execute(fx.pool())
        .await
        .expect("stamp");
    let before = fx.last().await;
    assert_eq!(
        fx.store
            .delete_v1_by_id(t1scout_core::audit::test_audit_context(), O)
            .await
            .expect("hit"),
        1
    );
    assert_eq!(fx.last().await, before);
    assert_eq!(
        fx.one("keep-id").await.core.modified_at,
        Some(EpochMillis::new(T + 500))
    );
    fx.db.close().await;
}

#[tokio::test]
async fn v3_doc_060_unknown_identifier_not_found() {
    let fx = fx().await;
    fx.raw(tid(1), O, 0, Some("live"), T).await;
    let before_rows = fx.rows().await;
    let before_clock = fx.last().await;
    assert_eq!(fx.soft("no-such", None).await, V3Delete::NotFound);
    assert_eq!(
        fx.store
            .soft_delete(t1scout_core::audit::test_audit_context(), "", None)
            .await
            .expect("empty"),
        V3Delete::NotFound
    );
    assert_eq!(
        fx.store
            .delete_permanently(t1scout_core::audit::test_audit_context(), "no-such")
            .await
            .expect("perm unknown"),
        V3Delete::NotFound
    );
    assert_eq!(
        fx.store
            .delete_permanently(t1scout_core::audit::test_audit_context(), "")
            .await
            .expect("perm empty"),
        V3Delete::NotFound
    );
    assert_eq!(fx.rows().await, before_rows);
    assert_eq!(fx.last().await, before_clock);
    assert!(fx.one(O).await.core.deleted_at.is_none());
    fx.db.close().await;
}

#[tokio::test]
async fn v3_doc_060_soft_deleted_is_found() {
    let fx = fx().await;
    fx.raw(tid(1), "soft-id", 1, Some("soft-id"), T).await;
    fx.soft_mark(tid(1), T + 1500).await;
    assert_eq!(
        fx.store
            .delete_permanently(t1scout_core::audit::test_audit_context(), "soft-id")
            .await
            .expect("found"),
        V3Delete::Deleted(1)
    );
    assert!(fx.ident("soft-id").await.is_none());
    fx.db.close().await;
}

#[tokio::test]
async fn v3_doc_061_soft_delete_every_form() {
    let fx = fx().await;
    fx.raw(tid(2), FORM_V, 0, Some(FORM_X), T).await;
    fx.raw(tid(1), FORM_X, 0, None, T).await;
    fx.raw(tid(3), FORM_Y, 0, Some("other"), T).await;
    sqlx::query("UPDATE treatments SET carbs = 12.5, insulin = 1.5 WHERE id = ?1")
        .bind(tid(2).to_vec())
        .execute(fx.pool())
        .await
        .expect("values V");
    fx.keep_extra_app(tid(2), r#"{"k":1}"#).await;
    fx.keep_extra_app(tid(1), r#"{"k":2}"#).await;
    let pat = txt::<256>("pat");
    assert_eq!(fx.soft(FORM_X, Some(&pat)).await, V3Delete::Deleted(2));
    let v = fx.one(FORM_V).await;
    let w = fx.one(FORM_X).await;
    let r = fx.one(FORM_Y).await;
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
    assert_eq!(v.core.values.carbs.map(|c| c.get()), Some(12.5));
    assert_eq!(v.core.values.insulin.map(|c| c.get()), Some(1.5));
    assert!(r.core.deleted_at.is_none());
    assert!(r.ns.modified_by.is_none());
    fx.db.close().await;
}

#[tokio::test]
async fn v3_doc_061_soft_delete_empty_identifier_form() {
    let fx = fx().await;
    fx.raw(tid(4), FORM_X2, 0, Some(""), T).await;
    let pat = txt::<256>("pat");
    assert_eq!(fx.soft(FORM_X2, Some(&pat)).await, V3Delete::Deleted(1));
    let w2 = fx.one(FORM_X2).await;
    assert_eq!(w2.core.deleted_at, Some(EpochMillis::new(T + 2000)));
    assert_eq!(w2.ns.modified_by.as_deref(), Some("pat"));
    fx.db.close().await;
}

#[tokio::test]
async fn v3_doc_061_identifier_mismatch_not_found() {
    let fx = fx().await;
    fx.raw(tid(1), FORM_X, 0, Some("other"), T).await;
    let before = fx.last().await;
    assert_eq!(fx.soft(FORM_X, None).await, V3Delete::NotFound);
    assert!(fx.one(FORM_X).await.core.deleted_at.is_none());
    assert_eq!(fx.last().await, before);
    fx.db.close().await;
}

#[tokio::test]
async fn v3_doc_061_already_deleted_moves_modified_at() {
    let fx = fx().await;
    fx.raw(tid(1), FORM_X, 0, Some(FORM_X), T).await;
    fx.clock.set(EpochMillis::new(T + 1000));
    assert_eq!(
        fx.store
            .soft_delete(t1scout_core::audit::test_audit_context(), FORM_X, None)
            .await
            .expect("first"),
        V3Delete::Deleted(1)
    );
    fx.clock.set(EpochMillis::new(T + 2000));
    assert_eq!(
        fx.store
            .soft_delete(t1scout_core::audit::test_audit_context(), FORM_X, None)
            .await
            .expect("again"),
        V3Delete::Deleted(1)
    );
    let row = fx.one(FORM_X).await;
    assert_eq!(row.core.modified_at, Some(EpochMillis::new(T + 2000)));
    assert_eq!(row.core.deleted_at, Some(EpochMillis::new(T + 1000)));
    fx.db.close().await;
}

#[tokio::test]
async fn v3_doc_061_modified_by_none_keeps_stored() {
    let fx = fx().await;
    fx.raw(tid(1), FORM_X, 0, Some(FORM_X), T).await;
    sqlx::query("UPDATE ns_treatments SET modified_by = 'old'")
        .execute(fx.pool())
        .await
        .expect("modified_by");
    assert_eq!(fx.soft(FORM_X, None).await, V3Delete::Deleted(1));
    assert_eq!(fx.one(FORM_X).await.ns.modified_by.as_deref(), Some("old"));
    fx.db.close().await;
}

#[tokio::test]
async fn v3_doc_062_permanent_every_form() {
    let fx = fx().await;
    fx.raw(tid(1), FORM_V, 0, Some(FORM_X), T).await;
    fx.raw(tid(2), FORM_X, 0, None, T).await;
    fx.raw(tid(3), FORM_Y, 0, Some("other"), T).await;
    let before = fx.last().await;
    assert_eq!(
        fx.store
            .delete_permanently(t1scout_core::audit::test_audit_context(), FORM_X)
            .await
            .expect("permanent"),
        V3Delete::Deleted(2)
    );
    assert!(fx.by_ns(FORM_V).await.is_empty());
    assert!(fx.by_ns(FORM_X).await.is_empty());
    assert_eq!(fx.by_ns(FORM_Y).await.len(), 1);
    assert_eq!(fx.last().await, before);
    assert_eq!(
        fx.store
            .delete_permanently(t1scout_core::audit::test_audit_context(), FORM_X)
            .await
            .expect("second"),
        V3Delete::NotFound
    );
    fx.db.close().await;
}

#[tokio::test]
async fn v3_doc_062_permanent_includes_soft_deleted() {
    let fx = fx().await;
    fx.raw(tid(1), FORM_X, 0, Some(FORM_X), T).await;
    sqlx::query("UPDATE treatments SET deleted_at = ?1")
        .bind(T + 1500)
        .execute(fx.pool())
        .await
        .expect("soft");
    assert_eq!(
        fx.store
            .delete_permanently(t1scout_core::audit::test_audit_context(), FORM_X)
            .await
            .expect("permanent"),
        V3Delete::Deleted(1)
    );
    assert!(fx.by_ns(FORM_X).await.is_empty());
    fx.db.close().await;
}

async fn assert_read_only_flag(column: &'static str) {
    let fx = fx().await;
    fx.raw(tid(1), FORM_X, 0, Some(FORM_X), T).await;
    let sql = format!("UPDATE ns_treatments SET {column} = 1");
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .execute(fx.pool())
        .await
        .expect("flag");
    let before = fx.last().await;
    assert_eq!(fx.soft(FORM_X, None).await, V3Delete::ReadOnly);
    assert!(fx.one(FORM_X).await.core.deleted_at.is_none());
    assert_eq!(fx.last().await, before);
    fx.db.close().await;
}

#[tokio::test]
async fn v3_doc_070_read_only_is_read_only() {
    assert_read_only_flag("is_read_only").await;
}

#[tokio::test]
async fn v3_doc_070_read_only_read_only() {
    assert_read_only_flag("read_only").await;
}

#[tokio::test]
async fn v3_doc_070_read_only_readonly() {
    assert_read_only_flag("readonly").await;
}

#[tokio::test]
async fn v3_doc_070_permanent_read_only_rejected() {
    let fx = fx().await;
    fx.raw(tid(1), FORM_X, 0, Some(FORM_X), T).await;
    sqlx::query("UPDATE ns_treatments SET is_read_only = 1")
        .execute(fx.pool())
        .await
        .expect("flag");
    let before = fx.last().await;
    assert_eq!(
        fx.store
            .delete_permanently(t1scout_core::audit::test_audit_context(), FORM_X)
            .await
            .expect("read only"),
        V3Delete::ReadOnly
    );
    assert_eq!(fx.by_ns(FORM_X).await.len(), 1);
    assert_eq!(fx.last().await, before);
    fx.db.close().await;
}

#[tokio::test]
async fn kd_61_lowercase_hex_deletes_uppercase_string_id() {
    let fx = fx().await;
    fx.raw(tid(1), "65A4F00000000000000000EE", 1, None, T).await;
    assert_eq!(
        fx.store
            .delete_permanently(
                t1scout_core::audit::test_audit_context(),
                "65a4f00000000000000000ee"
            )
            .await
            .expect("kd-61"),
        V3Delete::Deleted(1)
    );
    assert!(fx.by_ns("65A4F00000000000000000EE").await.is_empty());
    fx.db.close().await;
}

#[tokio::test]
async fn mig_id_007_two_rows_same_identifier_both_soft_deleted() {
    let fx = fx().await;
    fx.raw(tid(1), "65a4f00000000000000000a1", 0, Some("shared"), T)
        .await;
    fx.raw(tid(2), "65a4f00000000000000000a2", 0, Some("shared"), T)
        .await;
    assert_eq!(fx.soft("shared", None).await, V3Delete::Deleted(2));
    let a = fx.one("65a4f00000000000000000a1").await;
    let b = fx.one("65a4f00000000000000000a2").await;
    assert_eq!(a.core.deleted_at, Some(EpochMillis::new(T + 2000)));
    assert_eq!(b.core.deleted_at, Some(EpochMillis::new(T + 2001)));
    fx.db.close().await;
}

#[tokio::test]
async fn v3_doc_070_read_only_id_hit_with_other_identifier() {
    let fx = fx().await;
    fx.raw(tid(1), FORM_X, 0, Some("other"), T).await;
    sqlx::query("UPDATE ns_treatments SET is_read_only = 1")
        .execute(fx.pool())
        .await
        .expect("flag");
    let before = fx.last().await;
    assert_eq!(fx.soft(FORM_X, None).await, V3Delete::ReadOnly);
    assert!(fx.one(FORM_X).await.core.deleted_at.is_none());
    assert_eq!(fx.last().await, before);
    fx.db.close().await;
}

#[tokio::test]
async fn v3_doc_061_read_only_non_winner_sibling_is_deleted() {
    let fx = fx().await;
    fx.raw(tid(2), FORM_V, 0, Some(FORM_X), T).await;
    fx.raw(tid(1), FORM_X, 0, None, T).await;
    sqlx::query("UPDATE ns_treatments SET is_read_only = 1 WHERE treatment_id = ?1")
        .bind(tid(1).to_vec())
        .execute(fx.pool())
        .await
        .expect("sibling flag");
    assert_eq!(fx.soft(FORM_X, None).await, V3Delete::Deleted(2));
    assert!(fx.one(FORM_V).await.core.deleted_at.is_some());
    assert!(fx.one(FORM_X).await.core.deleted_at.is_some());
    fx.db.close().await;
}

#[tokio::test]
async fn v3_soft_delete_uses_the_stores_drift_warner() {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T + 600_000));
    let warner = Arc::new(DriftWarner::new());
    let store = TreatmentsStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::clone(&warner),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    store
        .write_v1(t1scout_core::audit::test_audit_context(), vec![doc(T)])
        .await
        .expect("advance clock");
    clock.set(EpochMillis::new(T));
    let written = store
        .write_v1(
            t1scout_core::audit::test_audit_context(),
            vec![doc(T + 60_000)],
        )
        .await
        .expect("write");
    let ns_id = written.last().expect("written").ns_id.clone();
    assert_eq!(
        store
            .soft_delete(t1scout_core::audit::test_audit_context(), &ns_id, None)
            .await
            .expect("delete"),
        V3Delete::Deleted(1)
    );
    let stored = store
        .get_by_ns_id(&ns_id)
        .await
        .expect("get")
        .into_iter()
        .next()
        .expect("stored");
    let modified_at = stored.core.modified_at.expect("modified_at");
    let now = EpochMillis::new(T);
    assert!(DriftWarner::new().maybe_warn(modified_at, now));
    assert!(!warner.maybe_warn(modified_at, now));
    db.close().await;
}

#[tokio::test]
async fn delete_leaves_other_rows_untouched() {
    let fx = fx().await;
    fx.raw(tid(1), O, 0, Some("gone"), T).await;
    fx.raw(tid(2), "keep-id", 1, Some("keep"), T).await;
    sqlx::query(
        "UPDATE treatments SET carbs = 9.0, insulin = 2.0, notes = 'keep-notes' WHERE id = ?1",
    )
    .bind(tid(2).to_vec())
    .execute(fx.pool())
    .await
    .expect("keep values");
    fx.keep_extra_app(tid(2), r#"{"keep":true}"#).await;
    sqlx::query(
        "INSERT INTO entries (id, measured_at, kind, sgv_mgdl) VALUES (?1, ?2, 'sgv', 100.0)",
    )
    .bind(tid(9).to_vec())
    .bind(T)
    .execute(fx.pool())
    .await
    .expect("entry");
    let keep_before = fx.one("keep-id").await;
    let entry_before: (Vec<u8>, i64, String, f64) =
        sqlx::query_as("SELECT id, measured_at, kind, sgv_mgdl FROM entries WHERE id = ?1")
            .bind(tid(9).to_vec())
            .fetch_one(fx.pool())
            .await
            .expect("entry before");
    let core_before = fx.scalar("SELECT count(*) FROM treatments").await;
    let ns_before = fx.scalar("SELECT count(*) FROM ns_treatments").await;
    assert_eq!(
        fx.store
            .delete_permanently(t1scout_core::audit::test_audit_context(), "gone")
            .await
            .expect("delete"),
        V3Delete::Deleted(1)
    );
    assert_eq!(fx.one("keep-id").await, keep_before);
    let entry_after: (Vec<u8>, i64, String, f64) =
        sqlx::query_as("SELECT id, measured_at, kind, sgv_mgdl FROM entries WHERE id = ?1")
            .bind(tid(9).to_vec())
            .fetch_one(fx.pool())
            .await
            .expect("entry after");
    assert_eq!(entry_after, entry_before);
    assert_eq!(
        fx.scalar("SELECT count(*) FROM treatments").await,
        core_before - 1
    );
    assert_eq!(
        fx.scalar("SELECT count(*) FROM ns_treatments").await,
        ns_before - 1
    );
    fx.db.close().await;
}

#[tokio::test]
async fn soft_delete_leaves_other_rows_untouched() {
    let fx = fx().await;
    fx.raw(tid(1), O, 0, Some("gone"), T).await;
    fx.raw(tid(2), "keep-id", 1, Some("keep"), T).await;
    sqlx::query("UPDATE treatments SET modified_at = ?1 WHERE id = ?2")
        .bind(T + 500)
        .bind(tid(2).to_vec())
        .execute(fx.pool())
        .await
        .expect("stamp");
    sqlx::query("UPDATE ns_treatments SET app = 'keep-app' WHERE treatment_id = ?1")
        .bind(tid(2).to_vec())
        .execute(fx.pool())
        .await
        .expect("app");
    let keep_before = fx.one("keep-id").await;
    assert_eq!(fx.soft("gone", None).await, V3Delete::Deleted(1));
    assert_eq!(fx.one("keep-id").await, keep_before);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_cap_too_many_rolls_back() {
    let fx = fx().await;
    let n = i64::try_from(MAX_WRITE_TREATMENTS + 1).expect("cap");
    sqlx::query(
        "INSERT INTO treatments (id, occurred_at)
         WITH RECURSIVE seq(i) AS (
           SELECT 0
           UNION ALL
           SELECT i + 1 FROM seq WHERE i + 1 < ?1
         )
         SELECT unhex(printf('%032x', i + 1)), ?2 FROM seq",
    )
    .bind(n)
    .bind(T)
    .execute(fx.pool())
    .await
    .expect("core rows");
    sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, identifier)
         SELECT id, lower(hex(id)), 1, ?1 FROM treatments",
    )
    .bind(U)
    .execute(fx.pool())
    .await
    .expect("ns rows");
    let before = fx.last().await;
    let err = fx
        .store
        .delete_v1_by_id(t1scout_core::audit::test_audit_context(), U)
        .await
        .expect_err("v1 cap");
    assert!(
        matches!(err, NsTreatmentsError::Core(core::TreatmentsError::TooMany)),
        "{err:?}"
    );
    assert_eq!(fx.rows().await, n);
    assert_eq!(fx.last().await, before);
    let err = fx
        .store
        .delete_permanently(t1scout_core::audit::test_audit_context(), U)
        .await
        .expect_err("permanent cap");
    assert!(
        matches!(err, NsTreatmentsError::Core(core::TreatmentsError::TooMany)),
        "{err:?}"
    );
    assert_eq!(fx.rows().await, n);
    assert_eq!(fx.last().await, before);
    let err = fx
        .store
        .soft_delete(t1scout_core::audit::test_audit_context(), U, None)
        .await
        .expect_err("soft cap");
    assert!(
        matches!(err, NsTreatmentsError::Core(core::TreatmentsError::TooMany)),
        "{err:?}"
    );
    assert_eq!(fx.rows().await, n);
    assert_eq!(fx.last().await, before);
    fx.db.close().await;
}

#[tokio::test]
async fn get_after_soft_delete_still_returns_row() {
    let fx = fx().await;
    fx.raw(tid(1), "soft-id", 1, Some("soft-id"), T).await;
    assert_eq!(fx.soft("soft-id", None).await, V3Delete::Deleted(1));
    let by_ident = fx.ident("soft-id").await.expect("ident");
    assert!(by_ident.core.deleted_at.is_some());
    let by_id = fx.one("soft-id").await;
    assert!(by_id.core.deleted_at.is_some());
    assert_eq!(
        fx.store
            .delete_permanently(t1scout_core::audit::test_audit_context(), "soft-id")
            .await
            .expect("perm"),
        V3Delete::Deleted(1)
    );
    assert!(fx.ident("soft-id").await.is_none());
    assert!(fx.by_ns("soft-id").await.is_empty());
    fx.db.close().await;
}

#[tokio::test]
async fn modified_by_update_count_mismatch_fails() {
    let fx = fx().await;
    fx.raw(tid(1), FORM_X, 0, Some(FORM_X), T).await;
    sqlx::query("UPDATE treatments SET modified_at = ?1 WHERE id = ?2")
        .bind(T + 500)
        .bind(tid(1).to_vec())
        .execute(fx.pool())
        .await
        .expect("stamp");
    let before_clock = fx.last().await;
    let mut tx = WriteTx::begin_for_tests(fx.pool(), ChangeFeed::new())
        .await
        .expect("begin");
    core::soft_delete(
        &mut tx,
        EpochMillis::new(T + 2000),
        &DriftWarner::new(),
        &[core_of(tid(1))],
    )
    .await
    .expect("soft");
    let unknown = core_of(tid(9));
    let affected = update_modified_by(&mut tx, "pat", &[unknown])
        .await
        .expect("update");
    let err = expect_all(affected, 1).expect_err("mismatch");
    drop(tx);
    assert!(
        matches!(err, NsTreatmentsError::Core(core::TreatmentsError::Missing)),
        "{err:?}"
    );
    let row = fx.one(FORM_X).await;
    assert!(row.core.deleted_at.is_none());
    assert_eq!(row.core.modified_at, Some(EpochMillis::new(T + 500)));
    assert_eq!(fx.last().await, before_clock);
    fx.db.close().await;
}

#[test]
fn expect_all_mismatch_is_missing() {
    assert_eq!(expect_all(2, 2).expect("match"), 2);
    let err = expect_all(1, 2).expect_err("mismatch");
    assert!(
        matches!(err, NsTreatmentsError::Core(core::TreatmentsError::Missing)),
        "{err:?}"
    );
}

async fn populate_identifier_mix(pool: &SqlitePool, n: i64) {
    sqlx::query(
        "INSERT INTO treatments (id, occurred_at)
         WITH RECURSIVE seq(i) AS (
           SELECT 1
           UNION ALL
           SELECT i + 1 FROM seq WHERE i < ?1
         )
         SELECT unhex(printf('%032x', i)), ?2 FROM seq",
    )
    .bind(n)
    .bind(T)
    .execute(pool)
    .await
    .expect("populate treatments");
    sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, identifier)
         SELECT id, lower(hex(id)), 1, CASE (rowid % 3)
           WHEN 0 THEN NULL
           WHEN 1 THEN ''
           ELSE 'ident-' || lower(hex(id))
         END FROM treatments",
    )
    .execute(pool)
    .await
    .expect("populate ns_treatments");
}

fn assert_identifier_or_plan(plan: &str) {
    assert!(plan.contains("ns_treatments_identifier"), "{plan}");
    assert!(plan.contains("ns_treatments_ns_id"), "{plan}");
    assert!(
        !plan
            .lines()
            .any(|line| line.starts_with("SCAN ns_treatments")),
        "{plan}"
    );
}

async fn plan_modified_by(pool: &SqlitePool, n: usize) -> String {
    let ids: Vec<CoreId> = (0..n)
        .map(|i| {
            let mut bytes = [0_u8; 16];
            bytes[8..].copy_from_slice(&(i as u64).to_be_bytes());
            CoreId::from_bytes(bytes)
        })
        .collect();
    let query = modified_by_query("pat", &ids);
    query_plan_sql(pool, &plan_sql(&query)).await
}

async fn assert_delete_plans(pool: &SqlitePool) {
    assert_identifier_or_plan(&query_plan_sql(pool, GET_BY_IDENTIFIER_SQL).await);
    assert_identifier_or_plan(&query_plan_sql(pool, DELETE_LOOKUP_SQL).await);
    assert_identifier_or_plan(&query_plan_sql(pool, V1_DELETE_UUID_SQL).await);
    let match_plan = query_plan_sql(pool, V1_DELETE_MATCH_SQL).await;
    assert!(
        match_plan.contains("SEARCH ns_treatments USING INDEX ns_treatments_ns_id"),
        "{match_plan}"
    );
    let one = plan_modified_by(pool, 1).await;
    assert!(one.contains("sqlite_autoindex_ns_treatments_1"), "{one}");
    assert_search(&one, "ns_treatments");
    let many = plan_modified_by(pool, 1_000).await;
    assert!(many.contains("sqlite_autoindex_ns_treatments_1"), "{many}");
    assert_search(&many, "ns_treatments");
}

#[tokio::test]
async fn explain_identifier_and_delete_lookups() {
    let fx = fx().await;
    populate_identifier_mix(fx.pool(), 2_000).await;
    assert!(fx.rows().await >= 2_000);
    assert_delete_plans(fx.pool()).await;
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
    assert_delete_plans(fx.pool()).await;
    fx.db.close().await;
}

#[tokio::test]
async fn v1_treatments_post_insert_and_replace() {
    let fx = fx().await;
    let mut rx = fx.feed.subscribe();
    let inserted = fx
        .ok(
            T + 1000,
            vec![V1TreatmentDoc {
                id: Some(oid(O)),
                ..doc(T)
            }],
        )
        .await;
    let created = rx.try_recv().expect("create batch");
    assert_eq!(created.len(), 1);
    let create = created.first().expect("create");
    assert_eq!(create.collection, Collection::Treatments);
    assert_eq!(create.op, Op::Create);
    assert_eq!(create.id, inserted.first().expect("written").row);
    assert_eq!(
        create.srv_modified,
        Some(inserted.first().expect("written").modified_at)
    );

    let replaced = fx
        .ok(
            T + 2000,
            vec![V1TreatmentDoc {
                id: Some(oid(O)),
                carbs: Some(num(30.0)),
                ..doc(T)
            }],
        )
        .await;
    let updated = rx.try_recv().expect("update batch");
    assert_eq!(updated.len(), 1);
    let update = updated.first().expect("update");
    assert_eq!(update.op, Op::Update);
    assert_eq!(update.id, replaced.first().expect("replaced").row);
    assert_eq!(
        update.srv_modified,
        Some(replaced.first().expect("replaced").modified_at)
    );
    fx.db.close().await;
}

#[tokio::test]
async fn v1_treatments_delete_by_id() {
    let fx = fx().await;
    let mut rx = fx.feed.subscribe();
    let written = fx
        .ok(
            T + 1000,
            vec![V1TreatmentDoc {
                id: Some(oid(O)),
                ..doc(T)
            }],
        )
        .await;
    let _created = rx.try_recv().expect("create");
    let row = written.first().expect("written");
    let stored = fx.one(O).await;
    assert_eq!(
        fx.store
            .delete_v1_by_id(t1scout_core::audit::test_audit_context(), O)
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
async fn v3_treatments_soft_delete_every_form_one_event_per_row() {
    let fx = fx().await;
    fx.raw(tid(2), FORM_V, 0, Some(FORM_X), T).await;
    fx.raw(tid(1), FORM_X, 0, None, T).await;
    let mut rx = fx.feed.subscribe();
    assert_eq!(fx.soft(FORM_X, None).await, V3Delete::Deleted(2));
    let batch = rx.try_recv().expect("batch");
    assert_eq!(batch.len(), 2);
    let ids: HashSet<_> = batch.iter().map(|event| event.id).collect();
    assert_eq!(ids, HashSet::from([core_of(tid(1)), core_of(tid(2))]));
    let v = fx.one(FORM_V).await;
    let w = fx.one(FORM_X).await;
    let v_event = batch
        .iter()
        .find(|event| event.id == core_of(tid(2)))
        .expect("FORM_V");
    let w_event = batch
        .iter()
        .find(|event| event.id == core_of(tid(1)))
        .expect("FORM_X");
    for event in [v_event, w_event] {
        assert_eq!(event.op, Op::Delete);
        assert_eq!(event.collection, Collection::Treatments);
    }
    assert_eq!(v_event.srv_modified, v.core.modified_at);
    assert_eq!(w_event.srv_modified, w.core.modified_at);
    fx.db.close().await;
}

#[tokio::test]
async fn v3_treatments_permanent_delete_one_event_per_row() {
    let fx = fx().await;
    fx.raw(tid(1), FORM_V, 0, Some(FORM_X), T).await;
    fx.raw(tid(2), FORM_X, 0, None, T).await;
    sqlx::query("UPDATE treatments SET modified_at = NULL WHERE id = ?1")
        .bind(tid(2).to_vec())
        .execute(fx.pool())
        .await
        .expect("null stamp");
    sqlx::query("UPDATE treatments SET modified_at = ?1 WHERE id = ?2")
        .bind(T)
        .bind(tid(1).to_vec())
        .execute(fx.pool())
        .await
        .expect("stamp V");
    let mut rx = fx.feed.subscribe();
    assert_eq!(
        fx.store
            .delete_permanently(t1scout_core::audit::test_audit_context(), FORM_X)
            .await
            .expect("permanent"),
        V3Delete::Deleted(2)
    );
    let batch = rx.try_recv().expect("batch");
    assert_eq!(batch.len(), 2);
    let ids: HashSet<_> = batch.iter().map(|event| event.id).collect();
    assert_eq!(ids, HashSet::from([core_of(tid(1)), core_of(tid(2))]));
    let v_event = batch
        .iter()
        .find(|event| event.id == core_of(tid(1)))
        .expect("FORM_V");
    let w_event = batch
        .iter()
        .find(|event| event.id == core_of(tid(2)))
        .expect("FORM_X");
    assert_eq!(v_event.srv_modified, Some(EpochMillis::new(T)));
    assert_eq!(w_event.srv_modified, None);
    for event in [v_event, w_event] {
        assert_eq!(event.op, Op::Delete);
    }
    fx.db.close().await;
}

/// Get path reads every `ns_treatments` column through `NsTreatmentRow`.
#[tokio::test]
async fn get_reads_every_ns_column() {
    let fx = fx().await;
    let id = seed_every_ns_column(fx.pool()).await;
    let expected = every_ns_column_row();
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let by_match = super::sql::get(&mut conn, EVERY_NS_ID, false)
        .await
        .expect("match");
    assert_eq!(by_match, vec![(id, expected.clone())]);
    let by_uuid = super::sql::get(&mut conn, EVERY_NS_IDENTIFIER, true)
        .await
        .expect("uuid");
    assert_eq!(by_uuid, vec![(id, expected.clone())]);
    let key = ns_id_lookup_key(EVERY_NS_IDENTIFIER);
    let by_ident = super::sql::get_by_identifier(&mut conn, EVERY_NS_IDENTIFIER, key.as_ref())
        .await
        .expect("identifier");
    assert_eq!(by_ident, Some((id, expected)));
    drop(conn);
    fx.db.close().await;
}
