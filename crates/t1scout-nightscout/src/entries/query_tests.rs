//! Nightscout entries query tests: allow-list, kind hint, store search/count/delete/history, EXPLAIN.

use std::collections::HashSet;
use std::sync::Arc;

use sqlx::SqlitePool;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::entries::query_fixture::{FOUR_DAY_MS, SERIES_END, T as FIXTURE_T};
use t1scout_core::entries::{EntryColumn, EntryKind, EntryTable};
use t1scout_core::id::IdSource;
use t1scout_core::query::test_support::{
    assert_extension_contract, assert_field_map_names_unique, assert_select_columns_unique,
    explain_count, explain_delete_where, explain_search, explain_search_page,
};
use t1scout_core::query::{
    CmpOp, DEFAULT_STATEMENT_BUDGET, Field, FieldMap, Filter, HISTORY_PAGE_CAP, InvalidQuery,
    MAX_BINDS, MAX_DELETE_ROWS, MAX_FILTER_LEAVES, MAX_LIMIT, MAX_LIST_ITEMS, PageQuery, Query,
    QueryError, QueryExtension, SortKey, Table, Value, Visibility, history_tail_query, search,
    search_page,
};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::time::EpochMillis;

use super::query::{ENTRY_FIELDS, NsEntriesColumn, V1_DEFAULT_SORT, with_kind_hint};
use super::query_seed::seed_ns;
use super::*;
use crate::ids::{NsIdSource, ns_id_lookup_key};

/// Nightscout API names of `ns_entries` columns. Exact, case-sensitive.
const NS_FIELDS: FieldMap<NsEntriesColumn> = FieldMap::new(&[
    ("dateString", NsEntriesColumn::DateStringAt),
    ("sysTime", NsEntriesColumn::SysTimeAt),
    ("type", NsEntriesColumn::TypeText),
    ("identifier", NsEntriesColumn::Identifier),
    ("_id", NsEntriesColumn::NsIdMatch),
    ("id", NsEntriesColumn::ClientId),
    ("app", NsEntriesColumn::App),
    ("subject", NsEntriesColumn::Subject),
    ("modifiedBy", NsEntriesColumn::ModifiedBy),
    ("isReadOnly", NsEntriesColumn::IsReadOnly),
    ("readOnly", NsEntriesColumn::ReadOnly),
    ("readonly", NsEntriesColumn::Readonly),
]);

const DAY_MS: i64 = 24 * 60 * 60 * 1_000;

fn instant(ms: i64) -> Value {
    Value::Instant(EpochMillis::new(ms))
}

fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

fn filter_with_binds(target: usize) -> Filter<EntryField> {
    let mut leaves = Vec::new();
    let mut binds = 0usize;
    while binds + MAX_LIST_ITEMS <= target && leaves.len() < MAX_FILTER_LEAVES {
        let mut values = Vec::new();
        while values.len() < MAX_LIST_ITEMS {
            values.push(text("synthetic-cgm"));
        }
        leaves.push(Filter::In {
            col: Field::Core(EntryColumn::Device),
            values,
            negated: false,
        });
        binds += MAX_LIST_ITEMS;
    }
    while binds < target && leaves.len() < MAX_FILTER_LEAVES {
        leaves.push(date_term(CmpOp::Gte, FIXTURE_T));
        binds += 1;
    }
    Filter::And(leaves)
}

fn date_term(op: CmpOp, ms: i64) -> Filter<EntryField> {
    Filter::Cmp {
        col: Field::Core(EntryColumn::MeasuredAt),
        op,
        value: instant(ms),
    }
}

fn type_eq(value: &str) -> Filter<EntryField> {
    Filter::Cmp {
        col: Field::Ext(NsEntriesColumn::TypeText),
        op: CmpOp::Eq,
        value: text(value),
    }
}

fn v1_sort() -> Vec<SortKey<EntryField>> {
    vec![V1_DEFAULT_SORT]
}

fn live_query(filter: Filter<EntryField>, limit: u32) -> Query<EntryField> {
    Query {
        filter,
        visibility: Visibility::Live,
        sort: v1_sort(),
        limit,
        skip: 0,
    }
}

struct Fx {
    db: TestDb,
    store: EntriesStore,
}

async fn open() -> Fx {
    let db = test_db::open().await;
    let store = EntriesStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(FIXTURE_T + 1000)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(FIXTURE_T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
    );
    Fx { db, store }
}

async fn seeded() -> Fx {
    let fx = open().await;
    seed_ns(fx.pool()).await;
    fx
}

impl Fx {
    fn pool(&self) -> &SqlitePool {
        &self.db.pool
    }
}

async fn analyze(pool: &SqlitePool) {
    sqlx::query("ANALYZE").execute(pool).await.expect("ANALYZE");
}

async fn plan_search(pool: &SqlitePool, q: &Query<EntryField>) -> String {
    let q = hinted_search_query(q);
    let mut conn = pool.acquire().await.expect("acquire");
    explain_search::<NsEntriesExt>(&mut conn, &q).await
}

fn ids_of(rows: &[NsEntryHit]) -> Vec<t1scout_core::id::CoreId> {
    rows.iter().map(|row| row.core.id).collect()
}

fn has_kind_term(filter: &Filter<EntryField>) -> bool {
    match filter {
        Filter::Cmp {
            col: Field::Core(EntryColumn::Kind),
            ..
        }
        | Filter::In {
            col: Field::Core(EntryColumn::Kind),
            ..
        } => true,
        Filter::And(children) | Filter::Or(children) => children.iter().any(has_kind_term),
        Filter::Not(inner) => has_kind_term(inner),
        _ => false,
    }
}

/// A3. Extension contract, prefixed select including `json(n.extra) AS ext_extra`.
#[tokio::test]
async fn ns_extension_contract() {
    let fx = open().await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    assert_extension_contract::<NsEntriesExt>(&mut conn, &NS_FIELDS).await;
    drop(conn);
    assert_select_columns_unique::<NsEntriesExt>("ext_");
    assert!(
        NsEntriesExt::select().contains("json(n.extra) AS ext_extra"),
        "{}",
        NsEntriesExt::select()
    );
    fx.db.close().await;
}

/// A4. Nightscout allow-list names are unique; every target is a listed column.
#[test]
fn entry_fields_names_unique() {
    assert_field_map_names_unique(&ENTRY_FIELDS);
    assert_field_map_names_unique(&NS_FIELDS);
    for name in ENTRY_FIELDS.names() {
        match ENTRY_FIELDS.get(name).expect("mapped") {
            Field::Ext(col) => assert_eq!(NS_FIELDS.get(name), Ok(col), "{name}"),
            Field::Core(_) => assert!(NS_FIELDS.get(name).is_err(), "{name}"),
        }
    }
    for name in NS_FIELDS.names() {
        assert!(
            matches!(ENTRY_FIELDS.get(name), Ok(Field::Ext(_))),
            "{name}"
        );
    }
    for name in ENTRY_FIELDS.names() {
        let field = ENTRY_FIELDS.get(name).expect("mapped");
        match field {
            Field::Core(col) => assert!(EntryTable::columns().contains(&col), "{name}"),
            Field::Ext(col) => assert!(NsEntriesExt::columns().contains(&col), "{name}"),
        }
    }
}

/// A5. Unknown Nightscout names are rejected with no SQL.
#[test]
fn unknown_field_is_rejected() {
    for name in [
        "direction",
        "glucose",
        "mills",
        "created_at",
        "isValid",
        "xDrip",
        "$where",
        "json_extract(extra,'$.a')",
    ] {
        assert_eq!(
            ENTRY_FIELDS.get(name),
            Err(InvalidQuery::UnknownField),
            "{name}"
        );
    }
}

/// A6. History requires `modified_at`; `>` vs `>=`.
#[tokio::test]
async fn history_query_requires_modified_at() {
    let fx = open().await;
    fx.store.write_v1(vec![]).await.expect("empty write");
    sqlx::query(
        "INSERT INTO entries (id, modified_at, measured_at, kind, sgv_mgdl) VALUES
           (unhex('00000000000000000000000000000001'), NULL, ?1, 'sgv', 100.0),
           (unhex('00000000000000000000000000000002'), ?1, ?1, 'sgv', 101.0),
           (unhex('00000000000000000000000000000003'), ?2, ?1, 'sgv', 102.0)",
    )
    .bind(FIXTURE_T)
    .bind(FIXTURE_T + 5)
    .execute(fx.pool())
    .await
    .expect("rows");
    sqlx::query(
        "INSERT INTO ns_entries (entry_id, ns_id, id_kind, type_text) VALUES
           (unhex('00000000000000000000000000000001'), 'aaaaaaaaaaaaaaaaaaaaaaaa', 1, 'sgv'),
           (unhex('00000000000000000000000000000002'), 'bbbbbbbbbbbbbbbbbbbbbbbb', 1, 'sgv'),
           (unhex('00000000000000000000000000000003'), 'cccccccccccccccccccccccc', 1, 'sgv')",
    )
    .execute(fx.pool())
    .await
    .expect("ns");
    let exclusive = fx
        .store
        .history(EpochMillis::new(FIXTURE_T), true, 10)
        .await
        .expect("history >");
    assert_eq!(exclusive.len(), 1);
    assert_eq!(
        exclusive[0].core.modified_at,
        Some(EpochMillis::new(FIXTURE_T + 5))
    );
    let inclusive = fx
        .store
        .history(EpochMillis::new(FIXTURE_T), false, 10)
        .await
        .expect("history >=");
    assert_eq!(inclusive.len(), 2);
    assert!(inclusive.iter().all(|row| row.core.modified_at.is_some()));
    fx.db.close().await;
}

/// A7. Kind hint only for string Eq/In on type plus a top-level date term.
#[test]
fn kind_hint_pure() {
    let date = date_term(CmpOp::Gte, FIXTURE_T);
    let hinted = with_kind_hint(&Filter::And(vec![type_eq("sgv"), date.clone()]));
    assert!(has_kind_term(&hinted));

    let sensor = with_kind_hint(&Filter::And(vec![type_eq("Sensor"), date.clone()]));
    match &sensor {
        Filter::And(children) => assert!(children.iter().any(|term| matches!(
            term,
            Filter::Cmp {
                col: Field::Core(EntryColumn::Kind),
                value: Value::Text(kind),
                ..
            } if kind == "other"
        ))),
        other => panic!("expected And, got {other:?}"),
    }

    let t1 = Filter::And(vec![
        type_eq("sgv"),
        Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::DateStringAt),
            op: CmpOp::Gte,
            value: instant(FIXTURE_T),
        },
    ]);
    assert!(!has_kind_term(&with_kind_hint(&t1)));

    let t8 = Filter::Or(vec![
        Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::ClientId),
            op: CmpOp::Eq,
            value: text("trio-client"),
        },
        Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::DateStringAt),
            op: CmpOp::Gte,
            value: instant(FIXTURE_T),
        },
    ]);
    assert!(!has_kind_term(&with_kind_hint(&t8)));

    let ne = Filter::And(vec![
        Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::TypeText),
            op: CmpOp::Ne,
            value: text("sgv"),
        },
        date.clone(),
    ]);
    assert!(!has_kind_term(&with_kind_hint(&ne)));

    let nin = Filter::And(vec![
        Filter::In {
            col: Field::Ext(NsEntriesColumn::TypeText),
            values: vec![text("sgv")],
            negated: true,
        },
        date.clone(),
    ]);
    assert!(!has_kind_term(&with_kind_hint(&nin)));

    let regex = Filter::And(vec![
        Filter::Regex {
            col: Field::Ext(NsEntriesColumn::TypeText),
            pattern: t1scout_core::query::Pattern::new(
                "sgv",
                false,
                &mut t1scout_core::query::RegexBudget::new(),
            )
            .expect("pattern"),
        },
        date.clone(),
    ]);
    assert!(!has_kind_term(&with_kind_hint(&regex)));

    let non_string = Filter::And(vec![
        Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::TypeText),
            op: CmpOp::Eq,
            value: Value::Int(1),
        },
        date.clone(),
    ]);
    assert!(!has_kind_term(&with_kind_hint(&non_string)));

    let inn = Filter::And(vec![
        Filter::In {
            col: Field::Ext(NsEntriesColumn::TypeText),
            values: vec![text("sgv"), text("SGV"), text("Sensor")],
            negated: false,
        },
        date.clone(),
    ]);
    match with_kind_hint(&inn) {
        Filter::And(children) => {
            let kinds = children.iter().find_map(|term| match term {
                Filter::In {
                    col: Field::Core(EntryColumn::Kind),
                    values,
                    negated: false,
                } => Some(values.clone()),
                _ => None,
            });
            assert_eq!(
                kinds,
                Some(vec![text("sgv"), text("other")]),
                "In of types dedups mapped kinds"
            );
        }
        other => panic!("expected And, got {other:?}"),
    }

    let mut leaves = vec![type_eq("sgv"), date.clone()];
    while leaves.len() < MAX_FILTER_LEAVES {
        leaves.push(date_term(
            CmpOp::Lt,
            SERIES_END + i64::try_from(leaves.len()).expect("small"),
        ));
    }
    let at_leaf_cap = Filter::And(leaves);
    assert_eq!(
        at_leaf_cap.validate().expect("leaf cap filter"),
        MAX_FILTER_LEAVES
    );
    assert!(!has_kind_term(&with_kind_hint(&at_leaf_cap)));
    hinted_search_query(&live_query(at_leaf_cap, 10))
        .validate()
        .expect("query at leaf cap still runs");

    let mut device_values = Vec::new();
    while device_values.len() < MAX_LIST_ITEMS {
        device_values.push(text("synthetic-cgm"));
    }
    let mut bind_leaves = vec![type_eq("sgv"), date];
    let mut binds = 2usize;
    while binds + MAX_LIST_ITEMS <= MAX_BINDS - 2 && bind_leaves.len() < MAX_FILTER_LEAVES {
        bind_leaves.push(Filter::In {
            col: Field::Core(EntryColumn::Device),
            values: device_values.clone(),
            negated: false,
        });
        binds += MAX_LIST_ITEMS;
    }
    while binds < MAX_BINDS - 2 && bind_leaves.len() < MAX_FILTER_LEAVES {
        bind_leaves.push(date_term(CmpOp::Gte, FIXTURE_T));
        binds += 1;
    }
    let at_bind = Filter::And(bind_leaves);
    assert_eq!(
        at_bind.validate().expect("bind cap filter") + 2,
        MAX_BINDS,
        "search bind cap"
    );
    assert!(
        !has_kind_term(&hinted_search_query(&live_query(at_bind.clone(), 10)).filter),
        "no hint at the search bind cap"
    );
    hinted_search_query(&live_query(at_bind, 10))
        .validate()
        .expect("query at bind cap still runs");
}

fn residual_page(filter: Filter<EntryField>) -> PageQuery<EntryField> {
    PageQuery {
        filter,
        visibility: Visibility::Live,
        sort: v1_sort(),
        limit: 10,
        residual_leading_sort: false,
    }
}

/// A `dateString` leaf under `Or` does not set residual leading sort.
#[test]
fn residual_leading_sort_or_datestring_is_false() {
    let filter = Filter::Or(vec![
        Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::DateStringAt),
            op: CmpOp::Gte,
            value: instant(FIXTURE_T),
        },
        Filter::Cmp {
            col: Field::Core(EntryColumn::SgvMgdl),
            op: CmpOp::Gt,
            value: Value::Int(100),
        },
    ]);
    assert!(!hinted_page_query(&residual_page(filter)).residual_leading_sort);
}

/// A top-level `dateString` term sets residual leading sort.
#[test]
fn residual_leading_sort_top_level_datestring_is_true() {
    let filter = Filter::And(vec![
        type_eq("sgv"),
        Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::DateStringAt),
            op: CmpOp::Gte,
            value: instant(FIXTURE_T),
        },
    ]);
    assert!(hinted_page_query(&residual_page(filter)).residual_leading_sort);
}

/// A8. v1 writes keep `kind` equal to `from_type_text(type_text)`, both NULL together.
#[tokio::test]
async fn kind_matches_type_text_invariant() {
    let fx = open().await;
    let typed = super::doc::V1EntryDoc {
        type_text: super::doc::Sent::Value(
            t1scout_core::text::BoundedText::new("sgv".into()).expect("type"),
        ),
        sgv: super::doc::Sent::Value(
            t1scout_core::number::FiniteF64::try_from(100.0).expect("sgv"),
        ),
        date: super::doc::Sent::Value(
            t1scout_core::time::DocInstant::new(FIXTURE_T).expect("date"),
        ),
        sys_time: t1scout_core::time::DocInstant::new(FIXTURE_T).expect("sys"),
        extra: crate::pipeline::extra::Extra::check(
            serde_json::Map::new(),
            "",
            &mut crate::pipeline::extra::ExtraBudget::new(&crate::pipeline::extra::EXTRA_LIMITS),
        )
        .expect("extra"),
        ..empty_doc()
    };
    fx.store.write_v1(vec![typed]).await.expect("typed");
    let untyped = empty_doc();
    fx.store.write_v1(vec![untyped]).await.expect("untyped");
    let mut null_merge = empty_doc();
    null_merge.type_text = super::doc::Sent::Null;
    null_merge.sys_time = t1scout_core::time::DocInstant::new(FIXTURE_T).expect("sys");
    fx.store
        .write_v1(vec![null_merge])
        .await
        .expect("null type");

    let mut rows: Vec<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT e.kind, n.type_text FROM entries e JOIN ns_entries n ON n.entry_id = e.id",
    )
    .fetch_all(fx.pool())
    .await
    .expect("pairs");
    rows.sort();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows,
        vec![
            (None, None),
            (None, None),
            (Some("sgv".to_owned()), Some("sgv".to_owned())),
        ]
    );
    for (kind, type_text) in &rows {
        match (kind.as_deref(), type_text.as_deref()) {
            (None, None) => {}
            (Some(kind), Some(text)) => {
                assert_eq!(kind, EntryKind::from_type_text(text).as_str());
            }
            other => panic!("kind/type_text disagree: {other:?}"),
        }
    }
    fx.db.close().await;
}

fn empty_doc() -> super::doc::V1EntryDoc {
    super::doc::V1EntryDoc {
        id: None,
        identifier: super::doc::Sent::Absent,
        type_text: super::doc::Sent::Absent,
        sys_time: t1scout_core::time::DocInstant::new(FIXTURE_T).expect("sys"),
        date: super::doc::Sent::Value(
            t1scout_core::time::DocInstant::new(FIXTURE_T).expect("date"),
        ),
        date_string: super::doc::Sent::Absent,
        utc_offset: super::doc::Sent::Absent,
        sgv: super::doc::Sent::Absent,
        mbg: super::doc::Sent::Absent,
        direction: super::doc::Sent::Absent,
        trend: super::doc::Sent::Absent,
        trend_rate: super::doc::Sent::Absent,
        delta: super::doc::Sent::Absent,
        noise: super::doc::Sent::Absent,
        filtered: super::doc::Sent::Absent,
        unfiltered: super::doc::Sent::Absent,
        rssi: super::doc::Sent::Absent,
        device: super::doc::Sent::Absent,
        slope: super::doc::Sent::Absent,
        intercept: super::doc::Sent::Absent,
        scale: super::doc::Sent::Absent,
        is_calibration: super::doc::Sent::Absent,
        client_id: super::doc::Sent::Absent,
        app: super::doc::Sent::Absent,
        subject: super::doc::Sent::Absent,
        modified_by: super::doc::Sent::Absent,
        is_read_only: super::doc::Sent::Absent,
        read_only: super::doc::Sent::Absent,
        readonly: super::doc::Sent::Absent,
        is_valid: super::doc::Sent::Absent,
        extra: crate::pipeline::extra::Extra::check(
            serde_json::Map::new(),
            "",
            &mut crate::pipeline::extra::ExtraBudget::new(&crate::pipeline::extra::EXTRA_LIMITS),
        )
        .expect("extra"),
    }
}

#[tokio::test]
async fn search_live_hides_soft_deleted() {
    let fx = seeded().await;
    let rows = fx
        .store
        .search(&live_query(Filter::And(vec![]), 1_000))
        .await
        .expect("search");
    assert!(rows.iter().all(|row| row.core.deleted_at.is_none()));
    fx.db.close().await;
}

#[tokio::test]
async fn search_all_includes_soft_deleted() {
    let fx = seeded().await;
    let mut q = live_query(Filter::And(vec![]), 1_000);
    q.visibility = Visibility::All;
    let rows = fx.store.search(&q).await.expect("search");
    assert!(rows.iter().any(|row| row.core.deleted_at.is_some()));
    fx.db.close().await;
}

#[tokio::test]
async fn search_filters_date_range() {
    let fx = seeded().await;
    let from = SERIES_END - FOUR_DAY_MS;
    let rows = fx
        .store
        .search(&live_query(
            Filter::And(vec![
                date_term(CmpOp::Gte, from),
                date_term(CmpOp::Lt, SERIES_END + 1),
            ]),
            1_000,
        ))
        .await
        .expect("search");
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|row| {
        let at = row.core.values.measured_at.get().get();
        at >= from && at < SERIES_END + 1
    }));
    fx.db.close().await;
}

#[tokio::test]
async fn search_filters_type_text_exact() {
    let fx = seeded().await;
    let sgv = fx
        .store
        .search(&live_query(type_eq("sgv"), 1_000))
        .await
        .expect("sgv");
    assert!(sgv.iter().all(|row| {
        row.ns
            .as_ref()
            .is_some_and(|ns| ns.type_text.as_deref() == Some("sgv"))
    }));
    assert!(sgv.iter().all(|row| {
        row.ns
            .as_ref()
            .is_none_or(|ns| ns.type_text.as_deref() != Some("Sensor"))
    }));
    let sensor = fx
        .store
        .search(&live_query(type_eq("Sensor"), 10))
        .await
        .expect("sensor");
    assert!(!sensor.is_empty());
    assert!(sensor.iter().all(|row| {
        row.ns
            .as_ref()
            .is_some_and(|ns| ns.type_text.as_deref() == Some("Sensor"))
    }));

    let filter = Filter::And(vec![
        type_eq("sgv"),
        date_term(CmpOp::Gte, SERIES_END - FOUR_DAY_MS),
        date_term(CmpOp::Lt, SERIES_END + 1),
    ]);
    let with_hint = fx
        .store
        .search(&live_query(filter.clone(), 1_000))
        .await
        .expect("hinted");
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let without = search::<NsEntriesExt>(
        &mut conn,
        &live_query(filter, 1_000),
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect("unhinted");
    drop(conn);
    assert_eq!(
        ids_of(&with_hint),
        without.iter().map(|(core, _)| core.id).collect::<Vec<_>>()
    );
    fx.db.close().await;
}

#[tokio::test]
async fn search_filters_date_string_as_instant() {
    let fx = seeded().await;
    let from = SERIES_END - DAY_MS;
    let rows = fx
        .store
        .search(&live_query(
            Filter::Cmp {
                col: Field::Ext(NsEntriesColumn::DateStringAt),
                op: CmpOp::Gte,
                value: instant(from),
            },
            1_000,
        ))
        .await
        .expect("search");
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|row| {
        row.ns
            .as_ref()
            .and_then(|ns| ns.date_string_at)
            .is_some_and(|at| at.get() >= from)
    }));
    fx.db.close().await;
}

#[tokio::test]
async fn search_filters_client_id() {
    let fx = seeded().await;
    let rows = fx
        .store
        .search(&live_query(
            Filter::Cmp {
                col: Field::Ext(NsEntriesColumn::ClientId),
                op: CmpOp::Eq,
                value: text("trio-client"),
            },
            100,
        ))
        .await
        .expect("search");
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|row| {
        row.ns
            .as_ref()
            .is_some_and(|ns| ns.client_id.as_deref() == Some("trio-client"))
    }));
    fx.db.close().await;
}

#[tokio::test]
async fn search_filters_ns_id_match() {
    let fx = seeded().await;
    sqlx::query(
        "INSERT INTO entries (id, modified_at, measured_at, kind, sgv_mgdl)
         VALUES (unhex('ffffffffffffffffffffffffffffff0b'), ?1, ?1, 'sgv', 100.0)",
    )
    .bind(FIXTURE_T)
    .execute(fx.pool())
    .await
    .expect("core");
    sqlx::query(
        "INSERT INTO ns_entries (entry_id, ns_id, id_kind, type_text)
         VALUES (unhex('ffffffffffffffffffffffffffffff0b'), '65a4f0000000000000000001', 0, 'sgv')",
    )
    .execute(fx.pool())
    .await
    .expect("ns");
    let rows = fx
        .store
        .search(&live_query(
            Filter::Cmp {
                col: Field::Ext(NsEntriesColumn::NsIdMatch),
                op: CmpOp::Eq,
                value: text(&ns_id_lookup_key("65A4F0000000000000000001")),
            },
            10,
        ))
        .await
        .expect("search");
    assert_eq!(rows.len(), 1);
    fx.db.close().await;
}

#[tokio::test]
async fn search_sort_date_desc_appends_id() {
    let fx = seeded().await;
    let rows = fx
        .store
        .search(&live_query(Filter::And(vec![]), 50))
        .await
        .expect("search");
    for pair in rows.windows(2) {
        let prev = &pair[0].core;
        let next = &pair[1].core;
        let prev_at = prev.values.measured_at.get().get();
        let next_at = next.values.measured_at.get().get();
        assert!(
            prev_at > next_at || (prev_at == next_at && prev.id > next.id),
            "date DESC, id DESC"
        );
    }
    fx.db.close().await;
}

#[tokio::test]
async fn search_page_does_not_drop_or_repeat() {
    let fx = seeded().await;
    let page_q = PageQuery {
        filter: type_eq("sgv"),
        visibility: Visibility::Live,
        sort: v1_sort(),
        limit: 100,
        residual_leading_sort: false,
    };
    let mut after = None;
    let mut paged = Vec::new();
    loop {
        let page = fx
            .store
            .search_page(&page_q, after.as_ref())
            .await
            .expect("page");
        paged.extend(
            page.rows
                .iter()
                .map(|row| (row.core.values.measured_at.get().get(), row.core.id)),
        );
        match page.next {
            Some(cursor) => after = Some(cursor),
            None => break,
        }
    }
    let live_sgv: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM entries e JOIN ns_entries n ON n.entry_id = e.id
         WHERE n.type_text = 'sgv' AND e.deleted_at IS NULL",
    )
    .fetch_one(fx.pool())
    .await
    .expect("count");
    assert_eq!(i64::try_from(paged.len()).expect("len"), live_sgv);
    for pair in paged.windows(2) {
        assert!(
            pair[0].0 > pair[1].0 || (pair[0].0 == pair[1].0 && pair[0].1 > pair[1].1),
            "page order"
        );
    }
    fx.db.close().await;
}

#[tokio::test]
async fn search_page_trio_t1_matches_search() {
    let fx = seeded().await;
    let filter = Filter::And(vec![
        type_eq("sgv"),
        Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::DateStringAt),
            op: CmpOp::Gte,
            value: instant(SERIES_END - DAY_MS),
        },
    ]);
    let page_q = PageQuery {
        filter: filter.clone(),
        visibility: Visibility::Live,
        sort: v1_sort(),
        limit: 7,
        residual_leading_sort: false,
    };
    let mut after = None;
    let mut paged = Vec::new();
    loop {
        let page = fx
            .store
            .search_page(&page_q, after.as_ref())
            .await
            .expect("page");
        paged.extend(page.rows.iter().map(|row| row.core.id));
        match page.next {
            Some(cursor) => after = Some(cursor),
            None => break,
        }
    }
    let searched = fx
        .store
        .search(&live_query(filter, 1_000))
        .await
        .expect("search");
    assert_eq!(paged, ids_of(&searched));
    fx.db.close().await;
}

#[tokio::test]
async fn count_matches_search_len() {
    let fx = seeded().await;
    let filter = Filter::And(vec![
        type_eq("sgv"),
        date_term(CmpOp::Gte, SERIES_END - DAY_MS),
    ]);
    let n = fx
        .store
        .count(&filter, Visibility::Live)
        .await
        .expect("count");
    let rows = fx
        .store
        .search(&live_query(filter, 1_000))
        .await
        .expect("search");
    assert_eq!(n, u64::try_from(rows.len()).expect("len"));
    fx.db.close().await;
}

#[tokio::test]
async fn history_orders_modified_at_asc_includes_deleted() {
    let fx = seeded().await;
    let rows = fx
        .store
        .history(EpochMillis::new(FIXTURE_T - 1), true, 1_000)
        .await
        .expect("history");
    assert!(rows.iter().any(|row| row.core.deleted_at.is_some()));
    for pair in rows.windows(2) {
        let prev = pair[0].core.modified_at.expect("stamp");
        let next = pair[1].core.modified_at.expect("stamp");
        assert!(prev < next || (prev == next && pair[0].core.id < pair[1].core.id));
    }
    fx.db.close().await;
}

#[tokio::test]
async fn history_exclusive_skips_cursor() {
    let fx = seeded().await;
    let first = fx
        .store
        .history(EpochMillis::new(FIXTURE_T - 1), true, 1)
        .await
        .expect("first");
    assert_eq!(first.len(), 8);
    assert!(
        first
            .iter()
            .all(|row| row.core.modified_at == Some(EpochMillis::new(FIXTURE_T)))
    );
    let stamp = first[0].core.modified_at.expect("stamp");
    let next = fx
        .store
        .history(stamp, true, 1_000)
        .await
        .expect("exclusive");
    assert!(
        next.iter()
            .all(|row| row.core.modified_at.expect("stamp") > stamp)
    );
    let mut union = ids_of(&first);
    let mut page = next;
    while !page.is_empty() {
        union.extend(ids_of(&page));
        let since = page
            .last()
            .and_then(|row| row.core.modified_at)
            .expect("stamp");
        page = fx
            .store
            .history(since, true, 1_000)
            .await
            .expect("history page");
    }
    let unique: HashSet<_> = union.iter().copied().collect();
    assert_eq!(unique.len(), union.len());
    let matching: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM entries WHERE modified_at IS NOT NULL AND modified_at > ?1",
    )
    .bind(FIXTURE_T - 1)
    .fetch_one(fx.pool())
    .await
    .expect("matching");
    assert_eq!(i64::try_from(union.len()).expect("len"), matching);
    fx.db.close().await;
}

#[tokio::test]
async fn history_inclusive_header_form() {
    let fx = seeded().await;
    let first = fx
        .store
        .history(EpochMillis::new(FIXTURE_T - 1), true, 1)
        .await
        .expect("first");
    let stamp = first[0].core.modified_at.expect("stamp");
    let next = fx.store.history(stamp, false, 10).await.expect("inclusive");
    assert!(next.iter().any(|row| row.core.modified_at == Some(stamp)));
    fx.db.close().await;
}

async fn insert_deletable(pool: &SqlitePool, n: i64, measured_at: i64) {
    sqlx::query(
        "INSERT INTO entries (id, modified_at, server_created_at, deleted_at, measured_at, kind, sgv_mgdl)
         WITH RECURSIVE seq(x) AS (
           SELECT 0 UNION ALL SELECT x + 1 FROM seq WHERE x + 1 < ?1
         )
         SELECT unhex(printf('%032x', 100000 + x)), ?2, ?2,
                CASE WHEN x % 2 = 0 THEN ?2 ELSE NULL END,
                ?3, 'sgv', 100.0
         FROM seq",
    )
    .bind(n)
    .bind(FIXTURE_T)
    .bind(measured_at)
    .execute(pool)
    .await
    .expect("core");
    sqlx::query(
        "INSERT INTO ns_entries (entry_id, ns_id, id_kind, type_text, sys_time_at)
         SELECT id, lower(hex(id)), 1, 'sgv', measured_at FROM entries
         WHERE measured_at = ?1 AND id >= unhex(printf('%032x', 100000))",
    )
    .bind(measured_at)
    .execute(pool)
    .await
    .expect("ns");
}

#[tokio::test]
async fn delete_by_filter_includes_soft_deleted() {
    let fx = open().await;
    insert_deletable(fx.pool(), 4, FIXTURE_T).await;
    let n = fx
        .store
        .delete_by_filter(&date_term(CmpOp::Eq, FIXTURE_T))
        .await
        .expect("delete");
    assert_eq!(n, 4);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM entries")
        .fetch_one(fx.pool())
        .await
        .expect("left");
    assert_eq!(left, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_by_filter_trio_or_id_or_date_string() {
    let fx = seeded().await;
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM entries")
        .fetch_one(fx.pool())
        .await
        .expect("before");
    let n = fx
        .store
        .delete_by_filter(&Filter::Or(vec![
            Filter::Cmp {
                col: Field::Ext(NsEntriesColumn::ClientId),
                op: CmpOp::Eq,
                value: text("trio-client"),
            },
            Filter::Cmp {
                col: Field::Ext(NsEntriesColumn::DateStringAt),
                op: CmpOp::Gte,
                value: instant(SERIES_END - DAY_MS),
            },
        ]))
        .await
        .expect("delete");
    assert!(n > 0);
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM entries")
        .fetch_one(fx.pool())
        .await
        .expect("after");
    assert_eq!(after, before - i64::try_from(n).expect("n"));
    let ns_left: i64 = sqlx::query_scalar("SELECT count(*) FROM ns_entries")
        .fetch_one(fx.pool())
        .await
        .expect("ns");
    assert_eq!(ns_left, after);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_by_filter_chunks_and_cascades() {
    let fx = open().await;
    insert_deletable(fx.pool(), 5, FIXTURE_T).await;
    let mut store = fx.store.clone();
    store.delete_chunk_rows = 2;
    let n = store
        .delete_by_filter(&date_term(CmpOp::Eq, FIXTURE_T))
        .await
        .expect("chunked");
    assert_eq!(n, 5);
    let ns: i64 = sqlx::query_scalar("SELECT count(*) FROM ns_entries")
        .fetch_one(fx.pool())
        .await
        .expect("ns");
    assert_eq!(ns, 0);

    insert_deletable(fx.pool(), 5_001, FIXTURE_T + 1).await;
    let n = fx
        .store
        .delete_by_filter(&date_term(CmpOp::Eq, FIXTURE_T + 1))
        .await
        .expect("5001");
    assert_eq!(n, 5_001);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM ns_entries")
        .fetch_one(fx.pool())
        .await
        .expect("ns gone");
    assert_eq!(left, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_by_filter_partial_progress() {
    let fx = open().await;
    insert_deletable(fx.pool(), 3, FIXTURE_T).await;
    sqlx::query(
        "UPDATE entries SET measured_at = ?1 WHERE id = (SELECT id FROM entries ORDER BY id DESC LIMIT 1)",
    )
    .bind(FIXTURE_T + 99)
    .execute(fx.pool())
    .await
    .expect("mark last row");
    // Triggers cannot take binds; the literal is FIXTURE_T + 99.
    sqlx::query(
        "CREATE TRIGGER fail_second_chunk BEFORE DELETE ON entries
         WHEN old.measured_at = 1768464000099 BEGIN SELECT RAISE(ABORT, 't'); END",
    )
    .execute(fx.pool())
    .await
    .expect("trigger");
    let mut store = fx.store.clone();
    store.delete_chunk_rows = 2;
    let err = store
        .delete_by_filter(&date_term(CmpOp::Gte, FIXTURE_T))
        .await
        .expect_err("chunk 2 fails");
    assert!(matches!(err, NsEntriesError::Query(QueryError::Db(_))));
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM entries")
        .fetch_one(fx.pool())
        .await
        .expect("left");
    assert_eq!(left, 1, "chunk 1 stays deleted");
    fx.db.close().await;
}

#[tokio::test]
async fn search_invalid_query_no_sql() {
    let fx = open().await;
    let err = fx
        .store
        .search(&live_query(Filter::And(vec![]), 0))
        .await
        .expect_err("limit 0");
    assert!(matches!(
        err,
        NsEntriesError::Query(QueryError::Invalid(InvalidQuery::Limit))
    ));
    fx.db.close().await;
}

#[tokio::test]
async fn delete_by_filter_invalid_filter_takes_no_write_lock() {
    let fx = open().await;
    let mut lock = fx.pool().acquire().await.expect("acquire");
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut *lock)
        .await
        .expect("lock");
    let err = fx
        .store
        .delete_by_filter(&Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::TypeText),
            op: CmpOp::Eq,
            value: Value::Int(1),
        })
        .await
        .expect_err("invalid");
    assert!(matches!(
        err,
        NsEntriesError::Query(QueryError::Invalid(InvalidQuery::ValueType))
    ));
    let err = fx
        .store
        .delete_by_filter(&filter_with_binds(MAX_BINDS))
        .await
        .expect_err("512 binds");
    assert!(matches!(
        err,
        NsEntriesError::Query(QueryError::Invalid(InvalidQuery::TooManyBinds))
    ));
    sqlx::query("ROLLBACK")
        .execute(&mut *lock)
        .await
        .expect("rollback");
    drop(lock);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_by_filter_empty_match_returns_zero() {
    let fx = open().await;
    let n = fx
        .store
        .delete_by_filter(&date_term(CmpOp::Eq, FIXTURE_T))
        .await
        .expect("empty");
    assert_eq!(n, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn search_core_row_without_ns_row() {
    let fx = open().await;
    sqlx::query(
        "INSERT INTO entries (id, modified_at, measured_at, kind, sgv_mgdl)
         VALUES (unhex('0000000000000000000000000000000a'), ?1, ?1, 'sgv', 100.0)",
    )
    .bind(FIXTURE_T)
    .execute(fx.pool())
    .await
    .expect("core only");
    let rows = fx
        .store
        .search(&live_query(Filter::And(vec![]), 10))
        .await
        .expect("search");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].ns.is_none());
    fx.db.close().await;
}

#[tokio::test]
async fn history_limit_out_of_range_is_invalid() {
    let fx = open().await;
    for limit in [0, MAX_LIMIT + 1] {
        let err = fx
            .store
            .history(EpochMillis::new(FIXTURE_T), true, limit)
            .await
            .expect_err("limit");
        assert!(matches!(
            err,
            NsEntriesError::Query(QueryError::Invalid(InvalidQuery::Limit))
        ));
    }
    fx.db.close().await;
}

fn assert_kind_plan(plan: &str) {
    assert!(
        plan.contains("SEARCH e USING INDEX entries_kind_measured_at (kind=? AND measured_at>"),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
}

fn sgv_window_query(from: i64, to: i64, limit: u32) -> Query<EntryField> {
    live_query(
        Filter::And(vec![
            type_eq("sgv"),
            date_term(CmpOp::Gte, from),
            date_term(CmpOp::Lt, to),
        ]),
        limit,
    )
}

#[tokio::test]
async fn explain_entries_sgv_four_day_window() {
    let fx = seeded().await;
    let q = sgv_window_query(SERIES_END - FOUR_DAY_MS, SERIES_END + 1, 10);
    assert_kind_plan(&plan_search(fx.pool(), &q).await);
    analyze(fx.pool()).await;
    assert_kind_plan(&plan_search(fx.pool(), &q).await);
    fx.db.close().await;
}

fn sgv_window_page() -> PageQuery<EntryField> {
    PageQuery {
        filter: Filter::And(vec![
            type_eq("sgv"),
            date_term(CmpOp::Gte, SERIES_END - FOUR_DAY_MS),
            date_term(CmpOp::Lt, SERIES_END + 1),
        ]),
        visibility: Visibility::Live,
        sort: v1_sort(),
        limit: 10,
        residual_leading_sort: false,
    }
}

#[tokio::test]
async fn explain_entries_sgv_four_day_window_page_2() {
    let fx = seeded().await;
    let q = sgv_window_page();
    let page = fx.store.search_page(&q, None).await.expect("page 1");
    let cursor = page.next.expect("page 2 exists");
    let hinted = hinted_page_query(&q);
    let mut conn = fx.pool().acquire().await.expect("acquire");
    assert_kind_plan(&explain_search_page::<NsEntriesExt>(&mut conn, &hinted, Some(&cursor)).await);
    drop(conn);
    analyze(fx.pool()).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    assert_kind_plan(&explain_search_page::<NsEntriesExt>(&mut conn, &hinted, Some(&cursor)).await);
    drop(conn);
    fx.db.close().await;
}

#[tokio::test]
async fn explain_count_type_and_date() {
    let fx = seeded().await;
    let filter = hinted_count_filter(&Filter::And(vec![
        type_eq("sgv"),
        date_term(CmpOp::Gte, SERIES_END - FOUR_DAY_MS),
        date_term(CmpOp::Lt, SERIES_END + 1),
    ]));
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let plan = explain_count::<NsEntriesExt>(&mut conn, &filter, Visibility::Live).await;
    drop(conn);
    assert!(
        plan.contains("SEARCH e USING INDEX entries_kind_measured_at (kind=? AND measured_at>"),
        "{plan}"
    );
    analyze(fx.pool()).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let plan = explain_count::<NsEntriesExt>(&mut conn, &filter, Visibility::Live).await;
    drop(conn);
    assert!(
        plan.contains("SEARCH e USING INDEX entries_kind_measured_at (kind=? AND measured_at>"),
        "{plan}"
    );
    fx.db.close().await;
}

#[tokio::test]
async fn explain_type_and_wide_date() {
    let fx = seeded().await;
    let q = sgv_window_query(FIXTURE_T, SERIES_END + 1, 10);
    assert_kind_plan(&plan_search(fx.pool(), &q).await);
    analyze(fx.pool()).await;
    assert_kind_plan(&plan_search(fx.pool(), &q).await);
    fx.db.close().await;
}

async fn insert_history_rows(
    pool: &SqlitePool,
    n: i64,
    stamp: Option<i64>,
    id_base: i64,
    deleted: bool,
) {
    sqlx::query(
        "INSERT INTO entries (id, modified_at, server_created_at, deleted_at, measured_at, kind, sgv_mgdl)
         WITH RECURSIVE seq(x) AS (
           SELECT 0 UNION ALL SELECT x + 1 FROM seq WHERE x + 1 < ?1
         )
         SELECT unhex(printf('%032x', ?2 + x)), ?3, COALESCE(?3, ?4),
                CASE WHEN ?5 THEN COALESCE(?3, ?4) ELSE NULL END,
                ?4 + x, 'sgv', 100.0
         FROM seq",
    )
    .bind(n)
    .bind(id_base)
    .bind(stamp)
    .bind(FIXTURE_T)
    .bind(deleted)
    .execute(pool)
    .await
    .expect("history rows");
}

fn stamps_of(rows: &[NsEntryHit]) -> Vec<EpochMillis> {
    rows.iter()
        .map(|row| row.core.modified_at.expect("stamp"))
        .collect()
}

#[tokio::test]
async fn history_extends_page_through_equal_modified_at_run() {
    let fx = seeded().await;
    let rows = fx
        .store
        .history(EpochMillis::new(FIXTURE_T - 1), true, 1)
        .await
        .expect("history");
    assert_eq!(rows.len(), 8);
    assert!(
        rows.iter()
            .all(|row| row.core.modified_at == Some(EpochMillis::new(FIXTURE_T)))
    );
    for pair in rows.windows(2) {
        assert!(pair[0].core.id < pair[1].core.id);
    }
    let next = fx
        .store
        .history(EpochMillis::new(FIXTURE_T), true, 1_000)
        .await
        .expect("next");
    let first_ids: HashSet<_> = ids_of(&rows).into_iter().collect();
    assert!(ids_of(&next).iter().all(|id| !first_ids.contains(id)));
    assert!(
        next.iter()
            .all(|row| row.core.modified_at.expect("stamp") > EpochMillis::new(FIXTURE_T))
    );
    fx.db.close().await;
}

#[tokio::test]
async fn history_run_spans_page_limit() {
    let fx = open().await;
    insert_history_rows(fx.pool(), 1_005, Some(FIXTURE_T), 200_000, false).await;
    insert_history_rows(fx.pool(), 1, Some(FIXTURE_T + 1), 202_000, false).await;
    // limit = 1: page 1 returns 1 row, tail page 1 returns 1 000 with `next` set, tail page 2
    // returns the remaining 4. That is the multi-page tail loop.
    let first = fx
        .store
        .history(EpochMillis::new(FIXTURE_T - 1), true, 1)
        .await
        .expect("first");
    assert_eq!(first.len(), 1_005);
    assert!(
        first
            .iter()
            .all(|row| row.core.modified_at == Some(EpochMillis::new(FIXTURE_T)))
    );
    let ids = ids_of(&first);
    let unique: HashSet<_> = ids.iter().copied().collect();
    assert_eq!(unique.len(), 1_005);
    for pair in first.windows(2) {
        assert!(pair[0].core.id < pair[1].core.id);
    }
    let next = fx
        .store
        .history(EpochMillis::new(FIXTURE_T), true, 1_000)
        .await
        .expect("next");
    assert_eq!(next.len(), 1);
    assert_eq!(
        next[0].core.modified_at,
        Some(EpochMillis::new(FIXTURE_T + 1))
    );
    fx.db.close().await;
}

#[tokio::test]
async fn history_full_page_at_end_of_data() {
    let fx = open().await;
    insert_history_rows(fx.pool(), 3, Some(FIXTURE_T), 200_000, false).await;
    insert_history_rows(fx.pool(), 1, Some(FIXTURE_T + 1), 200_010, false).await;
    insert_history_rows(fx.pool(), 1, Some(FIXTURE_T + 2), 200_011, false).await;
    let rows = fx
        .store
        .history(EpochMillis::new(FIXTURE_T - 1), true, 5)
        .await
        .expect("history");
    assert_eq!(rows.len(), 5);
    assert_eq!(
        stamps_of(&rows),
        vec![
            EpochMillis::new(FIXTURE_T),
            EpochMillis::new(FIXTURE_T),
            EpochMillis::new(FIXTURE_T),
            EpochMillis::new(FIXTURE_T + 1),
            EpochMillis::new(FIXTURE_T + 2),
        ]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn history_run_ends_exactly_at_limit() {
    let fx = open().await;
    insert_history_rows(fx.pool(), 3, Some(FIXTURE_T), 200_000, false).await;
    insert_history_rows(fx.pool(), 1, Some(FIXTURE_T + 1), 200_010, false).await;
    let rows = fx
        .store
        .history(EpochMillis::new(FIXTURE_T - 1), true, 3)
        .await
        .expect("history");
    assert_eq!(rows.len(), 3);
    assert!(
        rows.iter()
            .all(|row| row.core.modified_at == Some(EpochMillis::new(FIXTURE_T)))
    );
    fx.db.close().await;
}

#[tokio::test]
async fn history_run_inside_limit_is_unchanged() {
    let fx = open().await;
    for i in 0..12 {
        insert_history_rows(fx.pool(), 1, Some(FIXTURE_T + i), 200_000 + i, false).await;
    }
    let rows = fx
        .store
        .history(EpochMillis::new(FIXTURE_T - 1), true, 10)
        .await
        .expect("history");
    assert_eq!(
        stamps_of(&rows),
        vec![
            EpochMillis::new(FIXTURE_T),
            EpochMillis::new(FIXTURE_T + 1),
            EpochMillis::new(FIXTURE_T + 2),
            EpochMillis::new(FIXTURE_T + 3),
            EpochMillis::new(FIXTURE_T + 4),
            EpochMillis::new(FIXTURE_T + 5),
            EpochMillis::new(FIXTURE_T + 6),
            EpochMillis::new(FIXTURE_T + 7),
            EpochMillis::new(FIXTURE_T + 8),
            EpochMillis::new(FIXTURE_T + 9),
        ]
    );
    let last = rows[9].core.modified_at.expect("stamp");
    let next = fx.store.history(last, true, 10).await.expect("next");
    assert_eq!(next.len(), 2);
    assert_eq!(
        stamps_of(&next),
        vec![
            EpochMillis::new(FIXTURE_T + 10),
            EpochMillis::new(FIXTURE_T + 11),
        ]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn history_run_equal_to_cap_is_returned() {
    let fx = open().await;
    assert_eq!(fx.store.history_cap, HISTORY_PAGE_CAP);
    insert_history_rows(fx.pool(), 10, Some(FIXTURE_T), 200_000, false).await;
    let mut store = fx.store.clone();
    store.history_cap = 10;
    let rows = store
        .history(EpochMillis::new(FIXTURE_T - 1), true, 1)
        .await
        .expect("history");
    assert_eq!(rows.len(), 10);
    fx.db.close().await;
}

#[tokio::test]
async fn history_run_larger_than_cap_errors() {
    let fx = open().await;
    insert_history_rows(fx.pool(), 11, Some(FIXTURE_T), 200_000, false).await;
    let mut store = fx.store.clone();
    store.history_cap = 10;
    let err = store
        .history(EpochMillis::new(FIXTURE_T - 1), true, 1)
        .await
        .expect_err("cap");
    assert!(matches!(
        &err,
        NsEntriesError::Query(QueryError::HistoryRunTooLong { stamp })
            if *stamp == EpochMillis::new(FIXTURE_T)
    ));
    assert!(!matches!(
        &err,
        NsEntriesError::Query(QueryError::Invalid(_))
    ));
    fx.db.close().await;
}

#[tokio::test]
async fn history_run_over_cap_on_second_tail_page() {
    let fx = open().await;
    insert_history_rows(fx.pool(), 1_600, Some(FIXTURE_T), 200_000, false).await;
    let mut store = fx.store.clone();
    store.history_cap = 1_500;
    let err = store
        .history(EpochMillis::new(FIXTURE_T - 1), true, 1)
        .await
        .expect_err("cap");
    assert!(matches!(
        &err,
        NsEntriesError::Query(QueryError::HistoryRunTooLong { stamp })
            if *stamp == EpochMillis::new(FIXTURE_T)
    ));
    fx.db.close().await;
}

#[tokio::test]
async fn history_tail_includes_soft_deleted() {
    let fx = open().await;
    insert_history_rows(fx.pool(), 2, Some(FIXTURE_T), 200_000, false).await;
    insert_history_rows(fx.pool(), 2, Some(FIXTURE_T), 200_010, true).await;
    let rows = fx
        .store
        .history(EpochMillis::new(FIXTURE_T - 1), true, 1)
        .await
        .expect("history");
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows.iter()
            .filter(|row| row.core.deleted_at.is_some())
            .count(),
        2
    );
    fx.db.close().await;
}

#[tokio::test]
async fn history_tail_excludes_null_modified_at() {
    let fx = open().await;
    insert_history_rows(fx.pool(), 3, Some(FIXTURE_T), 200_000, false).await;
    insert_history_rows(fx.pool(), 2, None, 200_010, false).await;
    let rows = fx
        .store
        .history(EpochMillis::new(FIXTURE_T - 1), true, 1)
        .await
        .expect("history");
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row.core.modified_at.is_some()));
    fx.db.close().await;
}

#[tokio::test]
async fn history_header_form_extends_equal_run() {
    let fx = seeded().await;
    let rows = fx
        .store
        .history(EpochMillis::new(FIXTURE_T), false, 1)
        .await
        .expect("history");
    assert_eq!(rows.len(), 8);
    assert!(
        rows.iter()
            .all(|row| row.core.modified_at == Some(EpochMillis::new(FIXTURE_T)))
    );
    fx.db.close().await;
}

async fn plan_history_page(
    pool: &SqlitePool,
    q: &PageQuery<EntryField>,
    after: Option<&t1scout_core::query::Cursor>,
) -> String {
    let mut conn = pool.acquire().await.expect("acquire");
    explain_search_page::<NsEntriesExt>(&mut conn, q, after).await
}

fn assert_history_range_plan(plan: &str) {
    // SQLite EXPLAIN QUERY PLAN reports `modified_at>?` for both `>` and `>=`.
    assert!(
        plan.contains("SEARCH e USING INDEX entries_modified_at (modified_at>"),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
}

#[tokio::test]
async fn explain_history_uses_modified_at() {
    let fx = seeded().await;
    let exclusive = history_page_query(EpochMillis::new(FIXTURE_T + 10 * DAY_MS), true, 1_000)
        .expect("history");
    let inclusive = history_page_query(EpochMillis::new(FIXTURE_T + 10 * DAY_MS), false, 1_000)
        .expect("history");
    assert_history_range_plan(&plan_history_page(fx.pool(), &exclusive, None).await);
    assert_history_range_plan(&plan_history_page(fx.pool(), &inclusive, None).await);
    analyze(fx.pool()).await;
    assert_history_range_plan(&plan_history_page(fx.pool(), &exclusive, None).await);
    assert_history_range_plan(&plan_history_page(fx.pool(), &inclusive, None).await);
    fx.db.close().await;
}

#[tokio::test]
async fn explain_history_tail_uses_modified_at() {
    let fx = seeded().await;
    let first = history_page_query(EpochMillis::new(FIXTURE_T - 1), true, 1).expect("history");
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let page = search_page::<NsEntriesExt>(&mut conn, &first, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page 1");
    drop(conn);
    let cursor = page.next.expect("run continues");
    let tail = history_tail_query(
        &first,
        Field::Core(EntryColumn::ModifiedAt),
        EpochMillis::new(FIXTURE_T),
    );
    let plan = plan_history_page(fx.pool(), &tail, Some(&cursor)).await;
    assert!(
        plan.contains("SEARCH e USING INDEX entries_modified_at (modified_at=?"),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
    analyze(fx.pool()).await;
    let plan = plan_history_page(fx.pool(), &tail, Some(&cursor)).await;
    assert!(
        plan.contains("SEARCH e USING INDEX entries_modified_at (modified_at=?"),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
    fx.db.close().await;
}

fn trio_t1_page() -> PageQuery<EntryField> {
    PageQuery {
        filter: Filter::And(vec![
            type_eq("sgv"),
            Filter::Cmp {
                col: Field::Ext(NsEntriesColumn::DateStringAt),
                op: CmpOp::Gte,
                value: instant(SERIES_END - DAY_MS),
            },
        ]),
        visibility: Visibility::Live,
        sort: v1_sort(),
        limit: 100,
        residual_leading_sort: false,
    }
}

fn assert_trio_t1_page_1(plan: &str) {
    // Sorted input is bounded by the client dateString range SEARCH.
    assert!(
        plan.contains("SEARCH n USING INDEX ns_entries_date_string"),
        "{plan}"
    );
    assert!(plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
}

fn assert_trio_t1_page_2(plan: &str) {
    // Same access path as page 1: dateString range SEARCH, temp B-tree bounded by that range.
    assert!(
        plan.contains("SEARCH n USING INDEX ns_entries_date_string (date_string_at>"),
        "{plan}"
    );
    assert!(plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
    assert!(!plan.contains("entries_measured_at"), "{plan}");
}

#[tokio::test]
async fn explain_trio_t1_page_1() {
    let fx = seeded().await;
    let q = hinted_page_query(&trio_t1_page());
    let mut conn = fx.pool().acquire().await.expect("acquire");
    assert_trio_t1_page_1(&explain_search_page::<NsEntriesExt>(&mut conn, &q, None).await);
    drop(conn);
    analyze(fx.pool()).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    assert_trio_t1_page_1(&explain_search_page::<NsEntriesExt>(&mut conn, &q, None).await);
    drop(conn);
    fx.db.close().await;
}

#[tokio::test]
async fn explain_trio_t1_page_2() {
    let fx = seeded().await;
    let q = trio_t1_page();
    let page = fx.store.search_page(&q, None).await.expect("page 1");
    let cursor = page.next.expect("page 2 exists");
    let hinted = hinted_page_query(&q);
    let mut conn = fx.pool().acquire().await.expect("acquire");
    assert_trio_t1_page_2(
        &explain_search_page::<NsEntriesExt>(&mut conn, &hinted, Some(&cursor)).await,
    );
    drop(conn);
    analyze(fx.pool()).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    assert_trio_t1_page_2(
        &explain_search_page::<NsEntriesExt>(&mut conn, &hinted, Some(&cursor)).await,
    );
    drop(conn);
    fx.db.close().await;
}

#[tokio::test]
async fn explain_search_client_id_uses_partial() {
    let fx = seeded().await;
    let q = live_query(
        Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::ClientId),
            op: CmpOp::Eq,
            value: text("trio-client"),
        },
        10,
    );
    let plan = plan_search(fx.pool(), &q).await;
    assert!(
        plan.contains("SEARCH n USING INDEX ns_entries_client_id"),
        "{plan}"
    );
    analyze(fx.pool()).await;
    let plan = plan_search(fx.pool(), &q).await;
    assert!(
        plan.contains("SEARCH n USING INDEX ns_entries_client_id"),
        "{plan}"
    );
    fx.db.close().await;
}

#[tokio::test]
async fn explain_search_identifier_uses_partial() {
    let fx = seeded().await;
    let ident: String = sqlx::query_scalar(
        "SELECT identifier FROM ns_entries WHERE identifier IS NOT NULL LIMIT 1",
    )
    .fetch_one(fx.pool())
    .await
    .expect("identifier");
    let q = live_query(
        Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::Identifier),
            op: CmpOp::Eq,
            value: text(&ident),
        },
        10,
    );
    let plan = plan_search(fx.pool(), &q).await;
    assert!(
        plan.contains("SEARCH n USING INDEX ns_entries_identifier"),
        "{plan}"
    );
    analyze(fx.pool()).await;
    let plan = plan_search(fx.pool(), &q).await;
    assert!(
        plan.contains("SEARCH n USING INDEX ns_entries_identifier"),
        "{plan}"
    );
    fx.db.close().await;
}

#[tokio::test]
async fn explain_search_ns_id_uses_unique() {
    let fx = seeded().await;
    let ns_id: String = sqlx::query_scalar("SELECT ns_id FROM ns_entries LIMIT 1")
        .fetch_one(fx.pool())
        .await
        .expect("ns_id");
    let q = live_query(
        Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::NsIdMatch),
            op: CmpOp::Eq,
            value: text(&ns_id),
        },
        10,
    );
    let plan = plan_search(fx.pool(), &q).await;
    assert!(
        plan.contains("SEARCH n USING INDEX ns_entries_ns_id"),
        "{plan}"
    );
    analyze(fx.pool()).await;
    let plan = plan_search(fx.pool(), &q).await;
    assert!(
        plan.contains("SEARCH n USING INDEX ns_entries_ns_id"),
        "{plan}"
    );
    fx.db.close().await;
}

#[tokio::test]
async fn explain_delete_date_range_uses_measured_at() {
    let fx = seeded().await;
    let filter = hinted_delete_filter(
        &Filter::And(vec![
            date_term(CmpOp::Gte, SERIES_END - FOUR_DAY_MS),
            date_term(CmpOp::Lt, SERIES_END + 1),
        ]),
        MAX_DELETE_ROWS,
    );
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let full = explain_delete_where::<NsEntriesExt>(&mut conn, &filter, MAX_DELETE_ROWS).await;
    let partial = explain_delete_where::<NsEntriesExt>(&mut conn, &filter, 10).await;
    drop(conn);
    for plan in [&full, &partial] {
        assert!(
            plan.contains("SEARCH e USING COVERING INDEX entries_measured_at (measured_at>")
                || plan.contains("SEARCH e USING INDEX entries_measured_at (measured_at>"),
            "{plan}"
        );
    }
    analyze(fx.pool()).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let full = explain_delete_where::<NsEntriesExt>(&mut conn, &filter, MAX_DELETE_ROWS).await;
    let partial = explain_delete_where::<NsEntriesExt>(&mut conn, &filter, 10).await;
    drop(conn);
    for plan in [&full, &partial] {
        assert!(
            plan.contains("SEARCH e USING COVERING INDEX entries_measured_at (measured_at>")
                || plan.contains("SEARCH e USING INDEX entries_measured_at (measured_at>"),
            "{plan}"
        );
    }
    fx.db.close().await;
}

#[tokio::test]
async fn explain_trio_t8_delete() {
    let fx = seeded().await;
    let filter = hinted_delete_filter(
        &Filter::Or(vec![
            Filter::Cmp {
                col: Field::Ext(NsEntriesColumn::ClientId),
                op: CmpOp::Eq,
                value: text("trio-client"),
            },
            Filter::Cmp {
                col: Field::Ext(NsEntriesColumn::DateStringAt),
                op: CmpOp::Eq,
                value: instant(SERIES_END - DAY_MS),
            },
        ]),
        10,
    );
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let plan = explain_delete_where::<NsEntriesExt>(&mut conn, &filter, 10).await;
    drop(conn);
    assert!(plan.contains("MULTI-INDEX OR"), "{plan}");
    assert!(plan.contains("ns_entries_client_id"), "{plan}");
    assert!(plan.contains("ns_entries_date_string"), "{plan}");
    analyze(fx.pool()).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let plan = explain_delete_where::<NsEntriesExt>(&mut conn, &filter, 10).await;
    drop(conn);
    assert!(plan.contains("MULTI-INDEX OR"), "{plan}");
    assert!(plan.contains("ns_entries_client_id"), "{plan}");
    assert!(plan.contains("ns_entries_date_string"), "{plan}");
    fx.db.close().await;
}

#[tokio::test]
async fn explain_join_ns_uses_pk() {
    let fx = seeded().await;
    let q = live_query(Filter::And(vec![]), 10);
    let plan = plan_search(fx.pool(), &q).await;
    assert!(
        plan.contains("SEARCH n USING INDEX sqlite_autoindex_ns_entries_1 (entry_id=?"),
        "{plan}"
    );
    analyze(fx.pool()).await;
    let plan = plan_search(fx.pool(), &q).await;
    assert!(
        plan.contains("SEARCH n USING INDEX sqlite_autoindex_ns_entries_1 (entry_id=?"),
        "{plan}"
    );
    fx.db.close().await;
}

#[tokio::test]
async fn kind_hint_at_cap_still_runs() {
    let fx = seeded().await;
    let mut leaves = vec![
        type_eq("sgv"),
        date_term(CmpOp::Gte, SERIES_END - FOUR_DAY_MS),
    ];
    while leaves.len() < MAX_FILTER_LEAVES {
        leaves.push(date_term(CmpOp::Lt, SERIES_END + 1));
    }
    let rows = fx
        .store
        .search(&live_query(Filter::And(leaves), 10))
        .await
        .expect("capped search");
    assert!(!rows.is_empty());
    fx.db.close().await;
}
