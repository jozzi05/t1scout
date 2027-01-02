//! Nightscout activity query mapping: allow-list, extension contract, and field semantics against rows written by
//! `write_v1` (no converter yet: documents are built directly). Case ids name the compatibility cases each test pins.

use std::collections::HashSet;
use std::sync::Arc;

use bson::oid::ObjectId;
use serde_json::json;
use t1scout_core::activity::{ActivityColumn, ActivityTable};
use t1scout_core::audit::test_audit_context;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::IdSource;
use t1scout_core::number::FiniteF64;
use t1scout_core::query::test_support::{
    assert_extension_contract, assert_field_map_names_unique, assert_select_columns_unique,
};
use t1scout_core::query::{
    DEFAULT_STATEMENT_BUDGET, Field, FieldMap, PageQuery, QueryExtension, Table, Visibility,
};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis};

use super::ActivityStore;
use super::doc::V1ActivityDoc;
use super::query::{
    ACTIVITY, ACTIVITY_FIELDS, NsActivityColumn, NsActivityExt, NsActivityHit, V1_DEFAULT_SORT,
};
use crate::ids::NsIdSource;
use crate::pipeline::extra::{EXTRA_LIMITS, Extra, ExtraBudget};
use crate::v1_query::{Method, ParseError, V1Params, build_find};

const T: i64 = 1_768_464_000_000;
const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;
const HEX: &str = "65a1b2c3d4e5f60718293a4b";
const UUID: &str = "00000000-0000-4000-8000-00000000a001";

/// Nightscout API names of `ns_activity` columns.
const NS_FIELDS: FieldMap<NsActivityColumn> =
    FieldMap::new(&[("_id", NsActivityColumn::NsIdMatch)]);

fn now() -> EpochMillis {
    EpochMillis::new(T + DAY_MS)
}

fn store(db: &TestDb) -> ActivityStore {
    ActivityStore::new(
        db.pool.clone(),
        Clock::fixed(now()),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    )
}

fn num(x: f64) -> Option<FiniteF64> {
    Some(FiniteF64::try_from(x).expect("finite"))
}

fn txt(s: &str) -> Option<BoundedText<1024>> {
    Some(BoundedText::new(s.to_owned()).expect("short text"))
}

fn extra(value: serde_json::Value) -> Extra {
    let serde_json::Value::Object(map) = value else {
        panic!("not an object")
    };
    Extra::check(map, "", &mut ExtraBudget::new(&EXTRA_LIMITS)).expect("within caps")
}

fn doc(created: i64) -> V1ActivityDoc {
    V1ActivityDoc {
        id: None,
        created_at: DocInstant::new(created).expect("instant"),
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

fn hr(created: i64, bpm: f64) -> V1ActivityDoc {
    V1ActivityDoc {
        kind: txt("hr-bpm"),
        bpm: num(bpm),
        accuracy: num(1.0),
        extra: extra(json!({"timeStamp": created})),
        ..doc(created)
    }
}

fn steps(created: i64) -> V1ActivityDoc {
    V1ActivityDoc {
        kind: txt("steps-total"),
        steps: num(1234.0),
        extra: extra(json!({"class": "walking"})),
        ..doc(created)
    }
}

/// Writes `docs` and returns their stored `_id`s in request order.
async fn write(store: &ActivityStore, docs: Vec<V1ActivityDoc>) -> Vec<String> {
    store
        .write_v1(test_audit_context(), docs)
        .await
        .expect("write")
        .into_iter()
        .map(|w| w.ns_id)
        .collect()
}

/// The page query a v1 GET with `raw` runs: its `find` (4-day window included), the visibility `build_find`
/// chose, the default sort.
fn read_query(
    raw: &str,
    limit: u32,
) -> Result<PageQuery<super::query::NsActivityField>, ParseError> {
    let params = V1Params::decode(raw)?;
    let (filter, visibility) = build_find(params.find()?, &ACTIVITY, Method::Read, now())?;
    Ok(PageQuery {
        filter,
        visibility,
        sort: vec![V1_DEFAULT_SORT],
        limit,
        residual_leading_sort: false,
    })
}

async fn hits(store: &ActivityStore, raw: &str) -> Vec<NsActivityHit> {
    let q = read_query(raw, 1_000).expect("query");
    store
        .search_page(&q, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page")
        .rows
}

/// Stored `_id`s of the rows a v1 GET with `raw` matches, in answer order.
async fn matching(store: &ActivityStore, raw: &str) -> Vec<String> {
    hits(store, raw)
        .await
        .into_iter()
        .map(|hit| hit.ns.expect("ns row").ns_id)
        .collect()
}

#[tokio::test]
async fn extension_contract() {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    assert_extension_contract::<NsActivityExt>(&mut conn, &NS_FIELDS).await;
    drop(conn);
    assert_select_columns_unique::<NsActivityExt>("ext_");
    assert_field_map_names_unique(&ACTIVITY_FIELDS);
    db.close().await;
}

#[test]
fn field_names_are_the_allow_list() {
    let names: Vec<&str> = ACTIVITY_FIELDS.names().collect();
    assert_eq!(
        names,
        vec![
            "created_at",
            "type",
            "bpm",
            "steps",
            "accuracy",
            "heartrate",
            "enteredBy",
            "isValid",
            "_id"
        ]
    );
    for name in names {
        match ACTIVITY_FIELDS.get(name).expect("mapped") {
            Field::Core(col) => assert!(ActivityTable::columns().contains(&col), "{name}"),
            Field::Ext(col) => {
                assert!(NsActivityExt::columns().contains(&col), "{name}");
                assert_eq!(NS_FIELDS.get(name), Ok(col), "{name}");
            }
        }
    }
    assert_eq!(
        ACTIVITY_FIELDS.get("isValid"),
        Ok(Field::Core(ActivityColumn::IsLive))
    );
}

#[tokio::test]
async fn search_page_joins_the_ns_row() {
    let db = test_db::open().await;
    let store = store(&db);
    let ids = write(&store, vec![hr(T, 70.0)]).await;
    let found = hits(&store, "").await;
    assert_eq!(found.len(), 1);
    let ns = found[0].ns.as_ref().expect("ns row");
    assert_eq!(ns.ns_id, ids[0]);
    assert_eq!(ns.id_kind, 0);
    let extra: serde_json::Value =
        serde_json::from_str(ns.extra.as_deref().expect("extra")).expect("json");
    assert_eq!(extra, json!({"timeStamp": T}));
    assert_eq!(found[0].core.values.bpm, num(70.0));
    db.close().await;
}

/// 2 500 rows in runs of 10 equal `created_at`, read in pages of 1 000: every row once, in
/// `(created_at DESC, id DESC)` order, across both page boundaries.
#[tokio::test]
async fn search_page_does_not_drop_or_repeat() {
    let db = test_db::open().await;
    let store = store(&db);
    let docs = (0..2_500)
        .map(|i| hr(T + (i / 10) * MINUTE_MS, 70.0))
        .collect();
    write(&store, docs).await;
    let q = read_query("find[created_at][$gte]=1970-01-01", 1_000).expect("query");
    let mut all = Vec::new();
    let mut after = None;
    let mut pages = 0;
    loop {
        let page = store
            .search_page(&q, after.as_ref(), DEFAULT_STATEMENT_BUDGET)
            .await
            .expect("page");
        pages += 1;
        all.extend(page.rows);
        match page.next {
            Some(cursor) => after = Some(cursor),
            None => break,
        }
    }
    assert_eq!(pages, 3);
    assert_eq!(all.len(), 2_500);
    let keys: Vec<(i64, _)> = all
        .iter()
        .map(|hit| (hit.core.values.occurred_at.get().get(), hit.core.id))
        .collect();
    assert!(keys.windows(2).all(|pair| pair[0] > pair[1]), "order");
    let distinct: HashSet<_> = keys.iter().map(|(_, id)| *id).collect();
    assert_eq!(distinct.len(), 2_500);
    db.close().await;
}

/// v1-activity-008.
#[tokio::test]
async fn find_type_within_window_keeps_that_type() {
    let db = test_db::open().await;
    let store = store(&db);
    let ids = write(&store, vec![hr(T, 70.0), steps(T + MINUTE_MS)]).await;
    assert_eq!(
        matching(&store, "find[type]=hr-bpm").await,
        vec![ids[0].clone()]
    );
    assert_eq!(
        matching(&store, "find[type]=steps-total").await,
        vec![ids[1].clone()]
    );
    db.close().await;
}

/// v1-activity-009 and 009-upper: a 24-hex `_id` matches in either case, with no date window.
#[tokio::test]
async fn find_hex_id_matches_either_case() {
    let db = test_db::open().await;
    let store = store(&db);
    let old = T - 30 * DAY_MS;
    let ids = write(
        &store,
        vec![
            V1ActivityDoc {
                id: Some(ObjectId::parse_str(HEX).expect("hex")),
                ..hr(old, 70.0)
            },
            hr(T, 71.0),
        ],
    )
    .await;
    assert_eq!(ids[0], HEX);
    assert_eq!(
        matching(&store, &format!("find[_id]={HEX}")).await,
        vec![HEX]
    );
    assert_eq!(
        matching(&store, &format!("find[_id]={}", HEX.to_uppercase())).await,
        vec![HEX]
    );
    db.close().await;
}

/// v1-activity-009-uuid: no identifier rewrite, a UUID `_id` matches nothing even when `extra` holds it.
#[tokio::test]
async fn find_uuid_id_is_a_plain_match() {
    let db = test_db::open().await;
    let store = store(&db);
    write(
        &store,
        vec![V1ActivityDoc {
            extra: extra(json!({"identifier": UUID})),
            ..hr(T, 70.0)
        }],
    )
    .await;
    assert!(
        matching(&store, &format!("find[_id]={UUID}"))
            .await
            .is_empty()
    );
    db.close().await;
}

/// v1-activity-015, KD-94: `bpm` compares typed, so `find[bpm]=70` matches a stored 70.
#[tokio::test]
async fn find_bpm_compares_typed() {
    let db = test_db::open().await;
    let store = store(&db);
    let ids = write(&store, vec![hr(T, 70.0), hr(T + MINUTE_MS, 80.0)]).await;
    assert_eq!(matching(&store, "find[bpm]=70").await, vec![ids[0].clone()]);
    assert_eq!(
        matching(&store, "find[bpm][$gt]=75").await,
        vec![ids[1].clone()]
    );
    db.close().await;
}

/// v1-activity-006, D10: `isValid` maps to the live expression, so `false` lists the soft-deleted row.
#[tokio::test]
async fn find_is_valid_false_lists_the_deleted_row() {
    let db = test_db::open().await;
    let store = store(&db);
    let ids = write(
        &store,
        vec![
            hr(T, 70.0),
            V1ActivityDoc {
                is_valid: Some(false),
                ..hr(T + MINUTE_MS, 71.0)
            },
        ],
    )
    .await;
    assert_eq!(
        matching(&store, "find[isValid]=false").await,
        vec![ids[1].clone()]
    );
    assert_eq!(
        matching(&store, "find[isValid]=true").await,
        vec![ids[0].clone()]
    );
    db.close().await;
}

/// KD-94: keys kept in `extra` are not filterable.
#[test]
fn find_unmapped_field_is_400() {
    for name in ["timeStamp", "class", "identifier", "unknownField"] {
        assert_eq!(
            read_query(&format!("find[{name}]=x"), 1).err(),
            Some(ParseError::UnknownField),
            "{name}"
        );
    }
}

/// v1-activity-004 and 005: an empty `find` is the 4-day window over every row, soft-deleted ones included.
#[tokio::test]
async fn empty_find_is_the_four_day_window_over_all_rows() {
    let db = test_db::open().await;
    let store = store(&db);
    let ids = write(
        &store,
        vec![
            hr(now().get() - 5 * DAY_MS, 70.0),
            hr(T, 71.0),
            V1ActivityDoc {
                is_valid: Some(false),
                ..hr(T + MINUTE_MS, 72.0)
            },
        ],
    )
    .await;
    let q = read_query("", 1_000).expect("query");
    assert_eq!(q.visibility, Visibility::All);
    assert_eq!(
        matching(&store, "").await,
        vec![ids[2].clone(), ids[1].clone()]
    );
    db.close().await;
}
