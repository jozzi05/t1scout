//! Treatments store tests. Store tests run on the shared migrated test database; each planner rule also has a
//! pure `plan_v1` twin.

use bson::oid::ObjectId;
use serde_json::json;
use sqlx::{Row, SqlitePool};
use t1scout_core::clock::Clock;
use t1scout_core::db::WRITE_BINDS_PER_STATEMENT;
use t1scout_core::glucose::{Glucose, GlucoseUnit};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::number::FiniteF64;
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis, UtcOffsetMinutes};
use t1scout_core::treatments::{self as core, MAX_WRITE_TREATMENTS, TreatmentWrite};

use super::doc::{Rule, V1TreatmentDoc};
use super::plan::{IdentHit, ObjectHit, WritePlan, distinct_rule1_identifiers, plan_v1};
use super::sql::{
    GET_BY_MATCH_SQL, GET_BY_UUID_SQL, IDENT_BINDS_PER_KEY, NS_BINDS_PER_ROW,
    build_identifier_lookup_query, build_insert_query, build_object_lookup_query,
    build_replace_query, ident_keys_per_chunk, insert_rows_per_chunk, lookup_identifiers,
    replace_rows, replace_rows_per_chunk,
};
use super::*;
use crate::doc::Sent;
use crate::ids::{NsIdSource, SentId, V1Id, is_uuid, ns_id_lookup_key};
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};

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

struct Fx {
    db: TestDb,
    store: TreatmentsStore,
    clock: Clock,
}

async fn fx() -> Fx {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T + 1000));
    let store = TreatmentsStore::new(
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
        docs: Vec<V1TreatmentDoc>,
    ) -> Result<Vec<WrittenTreatment>, NsTreatmentsError> {
        self.clock.set(EpochMillis::new(now));
        self.store.write_v1(docs).await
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
}

fn plan(docs: &[V1TreatmentDoc], ident: Vec<IdentHit>, objects: Vec<ObjectHit>) -> WritePlan {
    plan_v1(
        docs,
        ident,
        objects,
        &IdSource::sequence(T as u64, 1),
        &NsIdSource::sequence(1_768_464_000, 1),
    )
    .expect("plan")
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
        ns_id: ns_id.to_owned(),
        id_kind: kind,
        identifier: identifier.map(str::to_owned),
    }
}

fn object_hit(id: CoreId, ns_id: &str, kind: i64, identifier: Option<&str>) -> ObjectHit {
    ObjectHit {
        treatment_id: id,
        ns_id: ns_id.to_owned(),
        id_kind: kind,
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
    assert_eq!(third[0].rule, Rule::Insert);
    assert_eq!(fx.rows().await, 2);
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
    sqlx::query("UPDATE treatments SET deleted_at = ?1 WHERE id = ?2")
        .bind(T)
        .bind([4u8; 16].to_vec())
        .execute(fx.pool())
        .await
        .expect("soft delete");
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
        a.write_v1(vec![V1TreatmentDoc {
            identifier: Sent::Value(txt(U)),
            notes: Some(txt("a")),
            ..doc(T)
        }]),
        b.write_v1(vec![V1TreatmentDoc {
            identifier: Sent::Value(txt(U)),
            notes: Some(txt("b")),
            ..doc(T)
        }]),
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
        .write(T + 1000, vec![doc(T), doc(T + 1)])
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
        let mut conn = fx.pool().acquire().await.expect("acquire");
        core::delete(&mut conn, &[written[0].row])
            .await
            .expect("delete");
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
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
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
        store.write_v1(docs).await.expect("seed");
        seeded += n;
    }
    async fn time_batch(store: &TreatmentsStore, docs: Vec<V1TreatmentDoc>) -> u128 {
        let start = std::time::Instant::now();
        store.write_v1(docs).await.expect("batch");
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
