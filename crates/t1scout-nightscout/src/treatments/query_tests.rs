//! Nightscout treatments query tests: allow-list, store search/count/page/delete/history, EXPLAIN.

use std::collections::HashSet;
use std::sync::Arc;

use sqlx::SqlitePool;
use t1scout_core::change_feed::{ChangeFeed, Collection, Op};
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::query::test_support::{
    assert_extension_contract, assert_field_map_names_unique, assert_select_columns_unique,
    explain_count, explain_delete_where, explain_search, explain_search_page,
};
use t1scout_core::query::{
    CmpOp, Column, Field, FieldMap, Filter, InvalidQuery, MAX_DELETE_ROWS, MAX_LIMIT, PageQuery,
    Query, QueryError, QueryExtension, SortKey, Table, Value, ValueType, Visibility, history_query,
};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::time::EpochMillis;
use t1scout_core::treatments::query_fixture::{FOUR_DAY_MS, SERIES_END, T as FIXTURE_T};
use t1scout_core::treatments::{TreatmentColumn, TreatmentTable};

use super::query::{NsTreatmentsColumn, TREATMENT_FIELDS, TREATMENTS, V1_DEFAULT_SORT};
use super::query_seed::{
    EVERY_NS_AT, EVERY_NS_ID, EXTRA_JSON_AT, EXTRA_JSON_NS_ID, HEX24_NS_ID, JOIN_MISS_AT,
    UUID_IDENT, seed_every_ns_column, seed_ns,
};
use super::*;
use crate::ids::{NsIdSource, ns_id_lookup_key};

/// Nightscout API names of `ns_treatments` columns. Exact, case-sensitive.
const NS_FIELDS: FieldMap<NsTreatmentsColumn> = FieldMap::new(&[
    ("_id", NsTreatmentsColumn::NsIdMatch),
    ("identifier", NsTreatmentsColumn::Identifier),
    ("subject", NsTreatmentsColumn::Subject),
    ("modifiedBy", NsTreatmentsColumn::ModifiedBy),
    ("app", NsTreatmentsColumn::App),
    ("isReadOnly", NsTreatmentsColumn::IsReadOnly),
    ("readOnly", NsTreatmentsColumn::ReadOnly),
    ("readonly", NsTreatmentsColumn::Readonly),
    ("syncIdentifier", NsTreatmentsColumn::SyncIdentifier),
    ("id", NsTreatmentsColumn::ClientId),
    ("uuid", NsTreatmentsColumn::ClientUuid),
    ("NSCLIENT_ID", NsTreatmentsColumn::NsclientId),
    ("pumpId", NsTreatmentsColumn::PumpId),
    ("pumpSerial", NsTreatmentsColumn::PumpSerial),
    ("pumpType", NsTreatmentsColumn::PumpType),
    ("profilePlugin", NsTreatmentsColumn::ProfilePlugin),
    ("isAnnouncement", NsTreatmentsColumn::IsAnnouncement),
    ("date", NsTreatmentsColumn::DateAt),
    ("units", NsTreatmentsColumn::UnitsText),
    ("preBolus", NsTreatmentsColumn::PreBolusMin),
]);

fn instant(ms: i64) -> Value {
    Value::Instant(EpochMillis::new(ms))
}

fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

fn cmp(field: TreatmentField, op: CmpOp, value: Value) -> Filter<TreatmentField> {
    Filter::Cmp {
        col: field,
        op,
        value,
    }
}

fn occurred_term(op: CmpOp, ms: i64) -> Filter<TreatmentField> {
    cmp(Field::Core(TreatmentColumn::OccurredAt), op, instant(ms))
}

fn window_filter() -> Filter<TreatmentField> {
    occurred_term(CmpOp::Gte, SERIES_END - FOUR_DAY_MS)
}

fn v1_sort() -> Vec<SortKey<TreatmentField>> {
    vec![V1_DEFAULT_SORT]
}

fn live_query(filter: Filter<TreatmentField>, limit: u32) -> Query<TreatmentField> {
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
    store: TreatmentsStore,
    feed: ChangeFeed,
}

async fn open() -> Fx {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let store = TreatmentsStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(FIXTURE_T + 1000)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(FIXTURE_T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        feed.clone(),
    );
    Fx { db, store, feed }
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

async fn plan_search(pool: &SqlitePool, q: &Query<TreatmentField>) -> String {
    let mut conn = pool.acquire().await.expect("acquire");
    explain_search::<NsTreatmentsExt>(&mut conn, q).await
}

async fn plan_count(pool: &SqlitePool, filter: &Filter<TreatmentField>) -> String {
    let mut conn = pool.acquire().await.expect("acquire");
    explain_count::<NsTreatmentsExt>(&mut conn, filter, Visibility::Live).await
}

async fn plan_page(pool: &SqlitePool, q: &PageQuery<TreatmentField>) -> String {
    let mut conn = pool.acquire().await.expect("acquire");
    explain_search_page::<NsTreatmentsExt>(&mut conn, q, None).await
}

async fn plan_delete(pool: &SqlitePool, filter: &Filter<TreatmentField>, max_rows: u32) -> String {
    let mut conn = pool.acquire().await.expect("acquire");
    explain_delete_where::<NsTreatmentsExt>(&mut conn, filter, max_rows).await
}

async fn assert_plan_before_after_analyze<C, Fut>(pool: &SqlitePool, mut check: C)
where
    C: FnMut() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    check().await;
    analyze(pool).await;
    check().await;
}

async fn in_window_uuid(pool: &SqlitePool) -> String {
    sqlx::query_scalar(
        "SELECT n.client_uuid FROM ns_treatments n
         JOIN treatments t ON t.id = n.treatment_id
         WHERE n.client_uuid IS NOT NULL
           AND t.occurred_at >= ?
           AND t.deleted_at IS NULL
         LIMIT 1",
    )
    .bind(SERIES_END - FOUR_DAY_MS)
    .fetch_one(pool)
    .await
    .expect("in-window uuid")
}

fn field_ty(name: &str) -> ValueType {
    TREATMENT_FIELDS.get(name).expect("mapped").def().ty
}

fn assert_no_scan(plan: &str) {
    assert!(!plan.contains("SCAN "), "{plan}");
}

/// Extension contract, prefixed select including `json(n.extra) AS ext_extra`.
#[tokio::test]
async fn ns_extension_contract() {
    let fx = open().await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    assert_extension_contract::<NsTreatmentsExt>(&mut conn, &NS_FIELDS).await;
    drop(conn);
    assert_select_columns_unique::<NsTreatmentsExt>("ext_");
    assert!(
        NsTreatmentsExt::select().contains("json(n.extra) AS ext_extra"),
        "{}",
        NsTreatmentsExt::select()
    );
    assert_eq!(NsTreatmentsExt::columns().len(), 20);
    fx.db.close().await;
}

/// Nightscout allow-list names are unique; every target is a listed column.
#[test]
fn treatment_fields_names_unique() {
    assert_field_map_names_unique(&TREATMENT_FIELDS);
    assert_field_map_names_unique(&NS_FIELDS);
    for name in TREATMENT_FIELDS.names() {
        let field = TREATMENT_FIELDS.get(name).expect("mapped");
        match field {
            Field::Core(col) => {
                assert!(TreatmentTable::columns().contains(&col), "{name}");
                assert!(NS_FIELDS.get(name).is_err(), "{name}");
            }
            Field::Ext(col) => {
                assert!(NsTreatmentsExt::columns().contains(&col), "{name}");
                assert_eq!(NS_FIELDS.get(name), Ok(col), "{name}");
            }
        }
    }
    for name in NS_FIELDS.names() {
        assert!(
            matches!(TREATMENT_FIELDS.get(name), Ok(Field::Ext(_))),
            "{name}"
        );
    }
    assert_eq!(
        TREATMENT_FIELDS.get("units"),
        Ok(Field::Ext(NsTreatmentsColumn::UnitsText))
    );
    assert_eq!(
        TREATMENT_FIELDS.get("glucose"),
        Ok(Field::Core(TreatmentColumn::Glucose))
    );
    assert_eq!(field_ty("glucose"), ValueType::Real);
    assert_eq!(
        TREATMENT_FIELDS.get("enteredBy"),
        Ok(Field::Core(TreatmentColumn::Author))
    );
    assert_eq!(field_ty("relative"), ValueType::Real);
    assert_eq!(field_ty("preBolus"), ValueType::Real);
    assert_eq!(field_ty("isAnnouncement"), ValueType::Bool);
    assert_eq!(field_ty("readOnly"), ValueType::Bool);
    assert_eq!(field_ty("readonly"), ValueType::Bool);
}

/// Unknown Nightscout names are rejected with no SQL.
#[test]
fn unknown_field_is_rejected() {
    for name in [
        "amount",
        "mills",
        "endmills",
        "extra",
        "glucose_unit",
        "$where",
        "json_extract(extra,'$.a')",
    ] {
        assert_eq!(
            TREATMENT_FIELDS.get(name),
            Err(InvalidQuery::UnknownField),
            "{name}"
        );
    }
}

/// Every Instant field of the allow-list has exactly one `instant_src` entry, and every entry names an Instant field,
/// so `build_find` never meets an Instant field without a parse rule.
#[test]
fn treatments_collection_maps_every_instant_field() {
    for name in TREATMENTS.fields.names() {
        let hits = TREATMENTS
            .instant_src
            .iter()
            .filter(|(src, _)| *src == name)
            .count();
        let expected = usize::from(field_ty(name) == ValueType::Instant);
        assert_eq!(hits, expected, "{name}");
    }
    for (name, _) in TREATMENTS.instant_src {
        assert_eq!(field_ty(name), ValueType::Instant, "{name}");
    }
}

/// `find[isValid]` (v1-query-090) filters on the live expression, a non-nullable boolean.
#[test]
fn is_valid_maps_to_is_live() {
    assert_eq!(
        TREATMENT_FIELDS.get("isValid"),
        Ok(Field::Core(TreatmentColumn::IsLive))
    );
    let def = TreatmentColumn::IsLive.def();
    assert_eq!(def.sql, "(t.deleted_at IS NULL)");
    assert_eq!(def.ty, ValueType::Bool);
    assert!(!def.nullable);
}

#[tokio::test]
async fn search_core_row_without_ns_row() {
    let fx = seeded().await;
    let rows = fx
        .store
        .search(&live_query(occurred_term(CmpOp::Eq, JOIN_MISS_AT), 10))
        .await
        .expect("search");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].ns.is_none());
    fx.db.close().await;
}

#[tokio::test]
async fn search_decodes_ns_companion() {
    let fx = seeded().await;
    let rows = fx
        .store
        .search(&live_query(occurred_term(CmpOp::Eq, EXTRA_JSON_AT), 10))
        .await
        .expect("search");
    assert_eq!(rows.len(), 1);
    let ns = rows[0].ns.as_ref().expect("companion");
    assert!(ns.client_uuid.is_none());
    let got = fx.store.get_by_ns_id(EXTRA_JSON_NS_ID).await.expect("get");
    assert_eq!(got.len(), 1);
    assert_eq!(ns, &got[0].ns);
    assert_eq!(ns.extra.as_deref(), Some("{\"insulinType\":\"synthetic\"}"));
    fx.db.close().await;
}

/// Query-engine join reads the same `NsTreatmentRow` as `sql::get`.
#[tokio::test]
async fn join_row_equals_get_row() {
    let fx = open().await;
    let id = seed_every_ns_column(fx.pool()).await;
    let rows = fx
        .store
        .search(&live_query(occurred_term(CmpOp::Eq, EVERY_NS_AT), 10))
        .await
        .expect("search");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].core.id, id);
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let got = super::sql::get(&mut conn, EVERY_NS_ID, false)
        .await
        .expect("get");
    drop(conn);
    assert_eq!(got.len(), 1);
    assert_eq!(rows[0].ns.as_ref(), Some(&got[0].1));
    fx.db.close().await;
}

/// Reporter R3: `$ne` keeps a NULL plugin and the join-miss row, and drops the excluded plugin.
#[tokio::test]
async fn search_filters_profile_plugin_ne() {
    let fx = seeded().await;
    let rows = fx
        .store
        .search(&live_query(
            cmp(
                Field::Ext(NsTreatmentsColumn::ProfilePlugin),
                CmpOp::Ne,
                text("synthetic.LocalProfilePlugin"),
            ),
            1_000,
        ))
        .await
        .expect("search");
    assert!(rows.iter().any(|row| row.ns.is_none()));
    assert!(rows.iter().any(|row| {
        row.ns
            .as_ref()
            .is_some_and(|ns| ns.profile_plugin.is_none())
    }));
    assert!(rows.iter().any(|row| {
        row.ns
            .as_ref()
            .is_some_and(|ns| ns.profile_plugin.as_deref() == Some("synthetic.OtherPlugin"))
    }));
    assert!(rows.iter().all(|row| {
        row.ns
            .as_ref()
            .is_none_or(|ns| ns.profile_plugin.as_deref() != Some("synthetic.LocalProfilePlugin"))
    }));
    fx.db.close().await;
}

/// xDrip+ X5: `uuid` `$eq` one seeded value inside the 4-day window returns exactly that row.
#[tokio::test]
async fn search_filters_uuid() {
    let fx = seeded().await;
    let uuid = in_window_uuid(fx.pool()).await;
    let rows = fx
        .store
        .search(&live_query(
            Filter::And(vec![
                cmp(
                    Field::Ext(NsTreatmentsColumn::ClientUuid),
                    CmpOp::Eq,
                    text(&uuid),
                ),
                window_filter(),
            ]),
            1_000,
        ))
        .await
        .expect("search");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].ns.as_ref().and_then(|ns| ns.client_uuid.as_deref()),
        Some(uuid.as_str())
    );
    fx.db.close().await;
}

/// xDrip4iOS X11: uppercase 24-hex through `ns_id_lookup_key` finds the lowercase stored form.
#[tokio::test]
async fn search_filters_ns_id_match() {
    let fx = seeded().await;
    let rows = fx
        .store
        .search(&live_query(
            cmp(
                Field::Ext(NsTreatmentsColumn::NsIdMatch),
                CmpOp::Eq,
                text(&ns_id_lookup_key("65A4F00000000000000000B1")),
            ),
            10,
        ))
        .await
        .expect("search");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].ns.as_ref().map(|ns| ns.ns_id.as_str()),
        Some(HEX24_NS_ID)
    );
    fx.db.close().await;
}

/// Walking window-bounded pages of live rows yields each id once, `occurred_at DESC, id DESC`.
#[tokio::test]
async fn search_page_does_not_drop_or_repeat() {
    let fx = seeded().await;
    let page_q = PageQuery {
        filter: window_filter(),
        visibility: Visibility::Live,
        sort: v1_sort(),
        // Live DESC: five later extras, then the first of the three-row occurred_at tie at
        // SERIES_END, so page 1 ends inside that tie.
        limit: 6,
        residual_leading_sort: false,
    };
    let first = fx
        .store
        .search_page(&page_q, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page 1");
    assert_eq!(first.rows.len(), 6);
    assert_eq!(
        first.rows[5].core.values.occurred_at.get().get(),
        SERIES_END,
        "page 1 ends inside the SERIES_END tie"
    );
    let mut after = first.next.clone();
    let mut paged: Vec<(i64, t1scout_core::id::CoreId)> = first
        .rows
        .iter()
        .map(|row| (row.core.values.occurred_at.get().get(), row.core.id))
        .collect();
    while let Some(cursor) = after {
        let page = fx
            .store
            .search_page(&page_q, Some(&cursor), DEFAULT_STATEMENT_BUDGET)
            .await
            .expect("page");
        paged.extend(
            page.rows
                .iter()
                .map(|row| (row.core.values.occurred_at.get().get(), row.core.id)),
        );
        after = page.next;
    }
    let live: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM treatments WHERE deleted_at IS NULL AND occurred_at >= ?",
    )
    .bind(SERIES_END - FOUR_DAY_MS)
    .fetch_one(fx.pool())
    .await
    .expect("live window count");
    assert_eq!(i64::try_from(paged.len()).expect("len"), live);
    for pair in paged.windows(2) {
        assert!(
            pair[0].0 > pair[1].0 || (pair[0].0 == pair[1].0 && pair[0].1 > pair[1].1),
            "occurred_at DESC, id DESC"
        );
    }
    let unique: std::collections::HashSet<_> = paged.iter().map(|(_, id)| *id).collect();
    assert_eq!(unique.len(), paged.len());
    fx.db.close().await;
}

#[tokio::test]
async fn count_matches_search_len() {
    let fx = seeded().await;
    let filter = window_filter();
    let n = fx
        .store
        .count(&filter, Visibility::Live)
        .await
        .expect("count");
    let rows = fx
        .store
        .search(&live_query(filter.clone(), 1_000))
        .await
        .expect("search");
    assert_eq!(n, u64::try_from(rows.len()).expect("len"));
    assert!(
        rows.iter().any(|row| row.ns.is_none()),
        "join-miss included"
    );
    assert!(rows.iter().all(|row| row.core.deleted_at.is_none()));

    let all = fx
        .store
        .count(&filter, Visibility::All)
        .await
        .expect("count all");
    let mut all_q = live_query(filter, 1_000);
    all_q.visibility = Visibility::All;
    let all_rows = fx.store.search(&all_q).await.expect("search all");
    assert_eq!(all, u64::try_from(all_rows.len()).expect("len"));
    assert!(all_rows.iter().any(|row| row.core.deleted_at.is_some()));
    assert!(all > n);
    fx.db.close().await;
}

#[tokio::test]
async fn search_invalid_query_no_sql() {
    let fx = open().await;
    sqlx::query("DROP TABLE ns_treatments")
        .execute(fx.pool())
        .await
        .expect("drop ns_treatments");
    sqlx::query("DROP TABLE treatments")
        .execute(fx.pool())
        .await
        .expect("drop treatments");
    let err = fx
        .store
        .search(&live_query(
            cmp(
                Field::Core(TreatmentColumn::OccurredAt),
                CmpOp::Eq,
                text("not-an-instant"),
            ),
            10,
        ))
        .await
        .expect_err("wrong type");
    assert!(matches!(
        err,
        NsTreatmentsError::Query(QueryError::Invalid(InvalidQuery::ValueType))
    ));
    fx.db.close().await;
}

fn v1_window_query() -> Query<TreatmentField> {
    live_query(window_filter(), 100)
}

fn assert_v1_window_plan(plan: &str) {
    assert!(
        plan.contains("SEARCH t USING INDEX treatments_occurred_at (occurred_at>?)"),
        "{plan}"
    );
    assert!(
        plan.contains("SEARCH n USING INDEX sqlite_autoindex_ns_treatments_1 (treatment_id=?"),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
    assert_no_scan(plan);
}

fn assert_v1_count_plan(plan: &str) {
    assert!(
        plan.contains("SEARCH t USING INDEX treatments_occurred_at (occurred_at>?)"),
        "{plan}"
    );
    assert_no_scan(plan);
}

/// v1 default list: live, one-sided 4-day `occurred_at` window, sort DESC, limit 100
/// (v1-treatments-001/003). Also plans `explain_count` of that filter, the
/// `/api/v1/count/treatments/where` statement. Core-only filters of Trio T2/T3, AAPS A5,
/// Nightguard N10, urchin U2/U5 and Reporter R12 keep this `t` path.
#[tokio::test]
async fn explain_v1_default_window_with_join() {
    let fx = seeded().await;
    let q = v1_window_query();
    assert_plan_before_after_analyze(fx.pool(), || async {
        assert_v1_window_plan(&plan_search(fx.pool(), &q).await);
        assert_v1_count_plan(&plan_count(fx.pool(), &q.filter).await);
    })
    .await;
    fx.db.close().await;
}

fn n12_query() -> Query<TreatmentField> {
    live_query(
        Filter::And(vec![
            Filter::In {
                col: Field::Core(TreatmentColumn::EventType),
                values: vec![
                    text("Carb Correction"),
                    text("Meal Bolus"),
                    text("Correction Bolus"),
                    text("Bolus Wizard"),
                ],
                negated: false,
            },
            occurred_term(CmpOp::Gte, SERIES_END - 24 * 60 * 60 * 1_000),
        ]),
        500,
    )
}

fn assert_n12_plan(plan: &str) {
    let form_a = plan.contains(
        "SEARCH t USING INDEX treatments_event_type_occurred_at (event_type=? AND occurred_at>",
    ) && plan.contains("USE TEMP B-TREE FOR ORDER BY");
    let form_b = plan.contains("SEARCH t USING INDEX treatments_occurred_at (occurred_at>?)")
        && !plan.contains("USE TEMP B-TREE FOR ORDER BY");
    assert!(
        form_a ^ form_b,
        "N12 accepts only the composite+temp-B-tree plan or the occurred_at plan: {plan}"
    );
    assert_no_scan(plan);
}

/// Nightguard N12: `eventType` `$in` plus a one-day `created_at` range. The client's range is
/// the bound when SQLite sorts with a temp B-tree.
#[tokio::test]
async fn explain_nightguard_n12() {
    let fx = seeded().await;
    let q = n12_query();
    assert_plan_before_after_analyze(fx.pool(), || async {
        assert_n12_plan(&plan_search(fx.pool(), &q).await);
    })
    .await;
    fx.db.close().await;
}

fn r3_page() -> PageQuery<TreatmentField> {
    PageQuery {
        filter: Filter::And(vec![
            cmp(
                Field::Core(TreatmentColumn::EventType),
                CmpOp::Eq,
                text("Profile Switch"),
            ),
            occurred_term(CmpOp::Gte, FIXTURE_T),
            cmp(
                Field::Ext(NsTreatmentsColumn::ProfilePlugin),
                CmpOp::Ne,
                text("synthetic.LocalProfilePlugin"),
            ),
        ]),
        visibility: Visibility::Live,
        sort: v1_sort(),
        limit: 1_000,
        residual_leading_sort: false,
    }
}

fn assert_r3_plan(plan: &str) {
    assert!(
        plan.contains(
            "SEARCH t USING INDEX treatments_event_type_occurred_at (event_type=? AND occurred_at>"
        ),
        "{plan}"
    );
    assert!(plan.contains("LEFT-JOIN"), "{plan}");
    assert!(
        plan.contains("SEARCH n USING INDEX sqlite_autoindex_ns_treatments_1 (treatment_id=?)"),
        "{plan}"
    );
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
    assert_no_scan(plan);
}

/// Reporter R3: `count=10000`, so the read is paged. `$ne` stays residual on the LEFT JOIN.
#[tokio::test]
async fn explain_reporter_r3() {
    let fx = seeded().await;
    let q = r3_page();
    assert_plan_before_after_analyze(fx.pool(), || async {
        assert_r3_plan(&plan_page(fx.pool(), &q).await);
    })
    .await;
    fx.db.close().await;
}

/// xDrip+ X5: `find[uuid]` with the 4-day window the parser adds (v1-treatments-003).
#[tokio::test]
async fn explain_xdrip_x5() {
    let fx = seeded().await;
    let uuid = in_window_uuid(fx.pool()).await;
    let q = live_query(
        Filter::And(vec![
            cmp(
                Field::Ext(NsTreatmentsColumn::ClientUuid),
                CmpOp::Eq,
                text(&uuid),
            ),
            window_filter(),
        ]),
        1_000,
    );
    assert_plan_before_after_analyze(fx.pool(), || async {
        assert_v1_window_plan(&plan_search(fx.pool(), &q).await);
    })
    .await;
    fx.db.close().await;
}

fn assert_ns_id_plan(plan: &str) {
    // Sorted input is the equality tie set of one `_id` (review-rust.md).
    assert!(
        plan.contains("SEARCH n USING INDEX ns_treatments_ns_id"),
        "{plan}"
    );
    assert!(
        plan.contains("SEARCH t USING INDEX sqlite_autoindex_treatments_1 (id=?"),
        "{plan}"
    );
    assert_no_scan(plan);
}

/// xDrip4iOS X11: 24-hex `_id` equality, limit 1.
#[tokio::test]
async fn explain_search_ns_id_uses_unique() {
    let fx = seeded().await;
    let q = live_query(
        cmp(
            Field::Ext(NsTreatmentsColumn::NsIdMatch),
            CmpOp::Eq,
            text(&ns_id_lookup_key(HEX24_NS_ID)),
        ),
        1,
    );
    assert_plan_before_after_analyze(fx.pool(), || async {
        assert_ns_id_plan(&plan_search(fx.pool(), &q).await);
    })
    .await;
    fx.db.close().await;
}

fn uuid_rewrite_query() -> Query<TreatmentField> {
    live_query(
        Filter::Or(vec![
            cmp(
                Field::Ext(NsTreatmentsColumn::Identifier),
                CmpOp::Eq,
                text(UUID_IDENT),
            ),
            cmp(
                Field::Ext(NsTreatmentsColumn::NsIdMatch),
                CmpOp::Eq,
                text(UUID_IDENT),
            ),
        ]),
        1,
    )
}

fn assert_uuid_rewrite_plan(plan: &str) {
    // Sorted input is the equality tie set of the rewritten UUID `_id` (review-rust.md).
    assert!(plan.contains("MULTI-INDEX OR"), "{plan}");
    assert!(plan.contains("ns_treatments_identifier"), "{plan}");
    assert!(plan.contains("ns_treatments_ns_id"), "{plan}");
    assert!(
        plan.contains("SEARCH t USING INDEX sqlite_autoindex_treatments_1 (id=?"),
        "{plan}"
    );
    assert_no_scan(plan);
}

/// UUID `_id` rewrite: `Or[identifier Eq UUID, _id Eq UUID]`, limit 1.
#[tokio::test]
async fn explain_search_uuid_id_rewrite() {
    let fx = seeded().await;
    let q = uuid_rewrite_query();
    assert_plan_before_after_analyze(fx.pool(), || async {
        assert_uuid_rewrite_plan(&plan_search(fx.pool(), &q).await);
    })
    .await;
    fx.db.close().await;
}

async fn insert_deletable(pool: &SqlitePool, n: i64, occurred_at: i64) {
    sqlx::query(
        "INSERT INTO treatments (id, modified_at, server_created_at, deleted_at, occurred_at, event_type)
         WITH RECURSIVE seq(x) AS (
           SELECT 0 UNION ALL SELECT x + 1 FROM seq WHERE x + 1 < ?1
         )
         SELECT unhex(printf('%032x', 100000 + x)), ?2, ?2,
                CASE WHEN x % 2 = 0 THEN ?2 ELSE NULL END,
                ?3, 'Note'
         FROM seq",
    )
    .bind(n)
    .bind(FIXTURE_T)
    .bind(occurred_at)
    .execute(pool)
    .await
    .expect("core");
    sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, app)
         SELECT id, lower(hex(id)), 1, 'synthetic-app' FROM treatments
         WHERE occurred_at = ?1 AND id >= unhex(printf('%032x', 100000))",
    )
    .bind(occurred_at)
    .execute(pool)
    .await
    .expect("ns");
}

async fn client_id_at(pool: &SqlitePool, in_window: bool) -> String {
    let sql = if in_window {
        "SELECT n.client_id FROM ns_treatments n
         JOIN treatments t ON t.id = n.treatment_id
         WHERE n.client_id IS NOT NULL AND t.occurred_at >= ?
         LIMIT 1"
    } else {
        "SELECT n.client_id FROM ns_treatments n
         JOIN treatments t ON t.id = n.treatment_id
         WHERE n.client_id IS NOT NULL AND t.occurred_at < ?
         LIMIT 1"
    };
    sqlx::query_scalar(sql)
        .bind(SERIES_END - FOUR_DAY_MS)
        .fetch_one(pool)
        .await
        .expect("client_id")
}

fn t7_filter(client_id: &str) -> Filter<TreatmentField> {
    Filter::And(vec![
        cmp(
            Field::Ext(NsTreatmentsColumn::ClientId),
            CmpOp::Eq,
            text(client_id),
        ),
        window_filter(),
    ])
}

fn t10_filter() -> Filter<TreatmentField> {
    Filter::And(vec![
        occurred_term(CmpOp::Eq, SERIES_END),
        cmp(
            Field::Core(TreatmentColumn::EventType),
            CmpOp::Eq,
            text("Note"),
        ),
    ])
}

fn created_at_range_filter() -> Filter<TreatmentField> {
    Filter::And(vec![
        occurred_term(CmpOp::Gte, SERIES_END - FOUR_DAY_MS),
        occurred_term(CmpOp::Lt, SERIES_END + 1),
    ])
}

#[tokio::test]
async fn delete_by_filter_includes_soft_deleted() {
    let fx = open().await;
    insert_deletable(fx.pool(), 4, FIXTURE_T).await;
    let n = fx
        .store
        .delete_by_filter(
            t1scout_core::audit::test_audit_context(),
            &occurred_term(CmpOp::Eq, FIXTURE_T),
        )
        .await
        .expect("delete");
    assert_eq!(n, 4);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("left");
    assert_eq!(left, 0);
    let ns: i64 = sqlx::query_scalar("SELECT count(*) FROM ns_treatments")
        .fetch_one(fx.pool())
        .await
        .expect("ns");
    assert_eq!(ns, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_by_filter_trio_t7_client_id() {
    let fx = seeded().await;
    let older = client_id_at(fx.pool(), false).await;
    let in_window = client_id_at(fx.pool(), true).await;
    let n = fx
        .store
        .delete_by_filter(
            t1scout_core::audit::test_audit_context(),
            &t7_filter(&older),
        )
        .await
        .expect("older");
    assert_eq!(n, 0);
    let still: i64 = sqlx::query_scalar("SELECT count(*) FROM ns_treatments WHERE client_id = ?")
        .bind(&older)
        .fetch_one(fx.pool())
        .await
        .expect("older stays");
    assert_eq!(still, 1);
    let n = fx
        .store
        .delete_by_filter(
            t1scout_core::audit::test_audit_context(),
            &t7_filter(&in_window),
        )
        .await
        .expect("in window");
    assert_eq!(n, 1);
    let treatments: i64 = sqlx::query_scalar("SELECT count(*) FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("treatments");
    let ns: i64 = sqlx::query_scalar("SELECT count(*) FROM ns_treatments")
        .fetch_one(fx.pool())
        .await
        .expect("ns");
    // The seeded fixture keeps one core row without a companion.
    assert_eq!(ns + 1, treatments);
    let gone: i64 = sqlx::query_scalar("SELECT count(*) FROM ns_treatments WHERE client_id = ?")
        .bind(&in_window)
        .fetch_one(fx.pool())
        .await
        .expect("in-window gone");
    assert_eq!(gone, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_by_filter_trio_t10_created_at_event_type() {
    let fx = open().await;
    sqlx::query(
        "INSERT INTO treatments (id, modified_at, server_created_at, deleted_at, occurred_at, event_type)
         VALUES
           (unhex('00000000000000000000000000000001'), ?1, ?1, NULL, ?2, 'Note'),
           (unhex('00000000000000000000000000000002'), ?1, ?1, ?1, ?2, 'Note'),
           (unhex('00000000000000000000000000000003'), ?1, ?1, NULL, ?3, 'Meal Bolus')",
    )
    .bind(FIXTURE_T)
    .bind(SERIES_END)
    .bind(SERIES_END + 1)
    .execute(fx.pool())
    .await
    .expect("rows");
    sqlx::query(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, app)
         SELECT id, lower(hex(id)), 1, 'synthetic-app' FROM treatments",
    )
    .execute(fx.pool())
    .await
    .expect("ns");
    let n = fx
        .store
        .delete_by_filter(t1scout_core::audit::test_audit_context(), &t10_filter())
        .await
        .expect("delete");
    assert_eq!(n, 2);
    let notes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM treatments WHERE occurred_at = ? AND event_type = 'Note'",
    )
    .bind(SERIES_END)
    .fetch_one(fx.pool())
    .await
    .expect("notes");
    assert_eq!(notes, 0);
    let meal: i64 =
        sqlx::query_scalar("SELECT count(*) FROM treatments WHERE event_type = 'Meal Bolus'")
            .fetch_one(fx.pool())
            .await
            .expect("meal");
    assert_eq!(meal, 1);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_by_filter_empty_match_returns_zero() {
    let fx = open().await;
    let n = fx
        .store
        .delete_by_filter(
            t1scout_core::audit::test_audit_context(),
            &occurred_term(CmpOp::Eq, FIXTURE_T),
        )
        .await
        .expect("empty");
    assert_eq!(n, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_by_filter_publishes_one_delete_event_per_row() {
    let fx = open().await;
    insert_deletable(fx.pool(), 3, FIXTURE_T).await;
    let before: Vec<(CoreId, Option<i64>)> =
        sqlx::query_as("SELECT id, modified_at FROM treatments")
            .fetch_all(fx.pool())
            .await
            .expect("rows before");
    let mut rx = fx.feed.subscribe();
    let n = fx
        .store
        .delete_by_filter(
            t1scout_core::audit::test_audit_context(),
            &occurred_term(CmpOp::Eq, FIXTURE_T),
        )
        .await
        .expect("delete");
    assert_eq!(n, 3);
    let batch = rx.try_recv().expect("delete batch");
    assert_eq!(batch.len(), 3);
    let expected: HashSet<_> = before
        .iter()
        .map(|(id, stamp)| (*id, stamp.map(EpochMillis::new)))
        .collect();
    let got: HashSet<_> = batch
        .iter()
        .map(|event| {
            assert_eq!(event.op, Op::Delete);
            assert_eq!(event.collection, Collection::Treatments);
            (event.id, event.srv_modified)
        })
        .collect();
    assert_eq!(got, expected);
    assert!(rx.try_recv().is_err());

    insert_deletable(fx.pool(), 2, FIXTURE_T + 1).await;
    sqlx::query(
        "CREATE TRIGGER fail_treatment_delete BEFORE DELETE ON treatments
         WHEN old.occurred_at = 1768464000001 BEGIN SELECT RAISE(ABORT, 't'); END",
    )
    .execute(fx.pool())
    .await
    .expect("trigger");
    let err = fx
        .store
        .delete_by_filter(
            t1scout_core::audit::test_audit_context(),
            &occurred_term(CmpOp::Eq, FIXTURE_T + 1),
        )
        .await
        .expect_err("delete fails");
    assert!(matches!(err, NsTreatmentsError::Query(QueryError::Db(_))));
    assert!(rx.try_recv().is_err());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM treatments")
        .fetch_one(fx.pool())
        .await
        .expect("left");
    assert_eq!(left, 2);
    fx.db.close().await;
}

#[tokio::test]
async fn history_query_requires_modified_at() {
    let fx = open().await;
    sqlx::query(
        "INSERT INTO treatments (id, modified_at, occurred_at, event_type) VALUES
           (unhex('00000000000000000000000000000001'), NULL, ?1, 'Note'),
           (unhex('00000000000000000000000000000002'), ?1, ?1, 'Note'),
           (unhex('00000000000000000000000000000003'), ?2, ?1, 'Note')",
    )
    .bind(FIXTURE_T)
    .bind(FIXTURE_T + 5)
    .execute(fx.pool())
    .await
    .expect("rows");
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
    let stamp = first[0].core.modified_at.expect("stamp");
    let next = fx.store.history(stamp, true, 10).await.expect("exclusive");
    assert!(!next.is_empty());
    assert!(
        next.iter()
            .all(|row| row.core.modified_at.expect("stamp") > stamp)
    );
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

/// Nightscout can cut a history page inside a run of equal `srvModified` stamps. The next
/// exclusive cursor then skips the rest of that run. This behaviour is kept on purpose
/// because Nightscout does it.
#[tokio::test]
async fn history_equal_stamp_page_can_cut_a_run() {
    let fx = open().await;
    sqlx::query(
        "INSERT INTO treatments (id, modified_at, occurred_at, event_type) VALUES
           (unhex('0000000000000000000000000000000a'), ?1, ?2, 'Note'),
           (unhex('0000000000000000000000000000000b'), ?1, ?2, 'Note'),
           (unhex('0000000000000000000000000000000c'), ?3, ?2, 'Note')",
    )
    .bind(FIXTURE_T + 9)
    .bind(FIXTURE_T)
    .bind(FIXTURE_T + 10)
    .execute(fx.pool())
    .await
    .expect("rows");
    let first = fx
        .store
        .history(EpochMillis::new(FIXTURE_T + 8), true, 1)
        .await
        .expect("first");
    assert_eq!(first.len(), 1);
    assert_eq!(
        first[0].core.modified_at,
        Some(EpochMillis::new(FIXTURE_T + 9))
    );
    let next = fx
        .store
        .history(EpochMillis::new(FIXTURE_T + 9), true, 10)
        .await
        .expect("exclusive");
    assert_eq!(next.len(), 1);
    assert_eq!(
        next[0].core.modified_at,
        Some(EpochMillis::new(FIXTURE_T + 10))
    );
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
            NsTreatmentsError::Query(QueryError::Invalid(InvalidQuery::Limit))
        ));
    }
    fx.db.close().await;
}

fn assert_delete_t7_plan(plan: &str) {
    assert!(
        plan.contains("SEARCH t USING COVERING INDEX treatments_occurred_at (occurred_at>?)"),
        "{plan}"
    );
    assert!(
        plan.contains("SEARCH n USING INDEX sqlite_autoindex_ns_treatments_1 (treatment_id=?"),
        "{plan}"
    );
    assert_no_scan(plan);
}

fn assert_delete_t10_plan(plan: &str) {
    assert!(
        plan.contains(
            "SEARCH t USING COVERING INDEX treatments_event_type_occurred_at (event_type=? AND occurred_at=?)"
        ),
        "{plan}"
    );
    assert!(
        plan.contains("SEARCH ns_treatments USING COVERING INDEX sqlite_autoindex_ns_treatments_1 (treatment_id=?"),
        "{plan}"
    );
    assert_no_scan(plan);
}

fn assert_delete_range_plan(plan: &str) {
    assert!(
        plan.contains(
            "SEARCH t USING COVERING INDEX treatments_occurred_at (occurred_at>? AND occurred_at<?)"
        ),
        "{plan}"
    );
    assert!(
        plan.contains("SEARCH ns_treatments USING COVERING INDEX sqlite_autoindex_ns_treatments_1 (treatment_id=?"),
        "{plan}"
    );
    assert_no_scan(plan);
}

fn assert_history_plan(plan: &str) {
    assert!(
        plan.contains("SEARCH t USING INDEX treatments_modified_at (modified_at>?)"),
        "{plan}"
    );
    assert!(
        plan.contains("SEARCH n USING INDEX sqlite_autoindex_ns_treatments_1 (treatment_id=?"),
        "{plan}"
    );
    assert!(plan.contains("LEFT-JOIN"), "{plan}");
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
    assert_no_scan(plan);
}

#[tokio::test]
async fn explain_delete_trio_t7_windowed() {
    let fx = seeded().await;
    let id = client_id_at(fx.pool(), true).await;
    let filter = t7_filter(&id);
    assert_plan_before_after_analyze(fx.pool(), || async {
        assert_delete_t7_plan(&plan_delete(fx.pool(), &filter, MAX_DELETE_ROWS).await);
        assert_delete_t7_plan(&plan_delete(fx.pool(), &filter, 10).await);
    })
    .await;
    fx.db.close().await;
}

#[tokio::test]
async fn explain_delete_trio_t10() {
    let fx = seeded().await;
    let filter = t10_filter();
    assert_plan_before_after_analyze(fx.pool(), || async {
        assert_delete_t10_plan(&plan_delete(fx.pool(), &filter, MAX_DELETE_ROWS).await);
        assert_delete_t10_plan(&plan_delete(fx.pool(), &filter, 10).await);
    })
    .await;
    fx.db.close().await;
}

#[tokio::test]
async fn explain_delete_created_at_range_uses_occurred_at() {
    let fx = seeded().await;
    let filter = created_at_range_filter();
    assert_plan_before_after_analyze(fx.pool(), || async {
        assert_delete_range_plan(&plan_delete(fx.pool(), &filter, MAX_DELETE_ROWS).await);
        assert_delete_range_plan(&plan_delete(fx.pool(), &filter, 10).await);
    })
    .await;
    fx.db.close().await;
}

#[tokio::test]
async fn explain_history_uses_modified_at() {
    let fx = seeded().await;
    assert_plan_before_after_analyze(fx.pool(), || async {
        for (since, limit) in [
            (FIXTURE_T + 1_500, 1_000),
            (FIXTURE_T + 1_500, 500),
            (FIXTURE_T - 1, 1_000),
            (FIXTURE_T - 1, 500),
        ] {
            let q = history_query(
                Field::Core(TreatmentColumn::ModifiedAt),
                EpochMillis::new(since),
                true,
                limit,
            )
            .expect("history");
            assert_history_plan(&plan_search(fx.pool(), &q).await);
        }
    })
    .await;
    fx.db.close().await;
}

// ---- v1 reads (#144): the statements the production `plan_read` builds from each surveyed client query ----

const OCCURRED_AT_INDEX: &str = "SEARCH t USING INDEX treatments_occurred_at (occurred_at>";
const EVENT_TYPE_INDEX: &str =
    "SEARCH t USING INDEX treatments_event_type_occurred_at (event_type=? AND occurred_at>";

fn read_now() -> EpochMillis {
    EpochMillis::new(SERIES_END + 1)
}

fn iso(ms: i64) -> String {
    crate::doc::iso_utc(ms)
}

/// `plan_read`'s page query with its first-page limit.
fn read_page(raw: &str) -> PageQuery<TreatmentField> {
    let (selection, _) = crate::v1::treatments::plan_read(raw, read_now()).expect("plan");
    let mut q = selection.query;
    q.limit = selection.rows.min(MAX_LIMIT);
    q
}

/// The statements of one client read as executed: its first page, a partial page (limit 10) and, when the read is
/// longer than one page, page 2 at its real cursor. Each is checked before and after `ANALYZE`. True when page 2 was planned.
async fn assert_read_plans(raw: &str, check: impl Fn(&str)) -> bool {
    let fx = seeded().await;
    let full = read_page(raw);
    let mut partial = full.clone();
    partial.limit = 10;
    let first = fx
        .store
        .search_page(&full, None, t1scout_core::query::DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page 1");
    let cursor = first.next;
    for analyzed in [false, true] {
        if analyzed {
            analyze(fx.pool()).await;
        }
        for (q, after) in [(&full, None), (&partial, None), (&full, cursor.as_ref())] {
            let mut conn = fx.pool().acquire().await.expect("acquire");
            let plan = explain_search_page::<NsTreatmentsExt>(&mut conn, q, after).await;
            drop(conn);
            check(&plan);
        }
    }
    fx.db.close().await;
    cursor.is_some()
}

/// Index-ordered top-N on `index`: no temp B-tree, no scan, the ns row joined by its key.
fn ordered_on(index: &'static str) -> impl Fn(&str) {
    move |plan: &str| {
        assert!(plan.contains(index), "{plan}");
        assert!(
            plan.contains("SEARCH n USING INDEX sqlite_autoindex_ns_treatments_1 (treatment_id=?"),
            "{plan}"
        );
        assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
        assert_no_scan(plan);
    }
}

/// xDrip4iOS X7 / F3 and nsfitbit F2: no `find`, the 4-day window alone.
#[tokio::test]
async fn explain_plan_read_xdrip4ios_x7() {
    assert_read_plans("", ordered_on(OCCURRED_AT_INDEX)).await;
    assert_read_plans("count=120", ordered_on(OCCURRED_AT_INDEX)).await;
}

/// xDrip+ X10: `find[created_at][$gte]` one day back.
#[tokio::test]
async fn explain_plan_read_xdrip_x10() {
    let raw = format!(
        "find[created_at][$gte]={}",
        SERIES_END - 24 * 60 * 60 * 1_000
    );
    assert_read_plans(&raw, ordered_on(OCCURRED_AT_INDEX)).await;
}

/// Nightguard N12 fallback: an ISO `created_at` bound and `count=500`.
#[tokio::test]
async fn explain_plan_read_nightguard_n12_fallback() {
    let raw = format!(
        "find[created_at][$gte]={}&count=500",
        iso(SERIES_END - 24 * 60 * 60 * 1_000)
    );
    assert_read_plans(&raw, ordered_on(OCCURRED_AT_INDEX)).await;
}

/// xDrip4iOS X5: `find[uuid]` inside the window the parser adds.
#[tokio::test]
async fn explain_plan_read_xdrip4ios_x5() {
    let uuid = {
        let fx = seeded().await;
        let uuid = in_window_uuid(fx.pool()).await;
        fx.db.close().await;
        uuid
    };
    assert_read_plans(&format!("find[uuid]={uuid}"), ordered_on(OCCURRED_AT_INDEX)).await;
}

/// urchin U5: `find[insulin][$exists]=true&count=n`.
#[tokio::test]
async fn explain_plan_read_urchin_u5() {
    assert_read_plans(
        "find[insulin][$exists]=true&count=30",
        ordered_on(OCCURRED_AT_INDEX),
    )
    .await;
}

/// Trio T2: carbs `$exists`, a top-level `$and` of `enteredBy` `$ne`, and a `created_at` `$gt`.
#[tokio::test]
async fn explain_plan_read_trio_t2() {
    let raw = format!(
        "find[carbs][$exists]=true&find[$and][0][enteredBy][$ne]=Trio\
         &find[$and][1][enteredBy][$ne]=synthetic-a&find[$and][2][enteredBy][$ne]=synthetic-b\
         &find[$and][3][enteredBy][$ne]=synthetic-c&find[$and][4][enteredBy][$ne]=synthetic-d\
         &find[created_at][$gt]={}",
        iso(SERIES_END - 24 * 60 * 60 * 1_000)
    );
    assert_read_plans(&raw, ordered_on(OCCURRED_AT_INDEX)).await;
}

/// Nightguard N10: one `eventType`, a `created_at` bound and `count=1`.
#[tokio::test]
async fn explain_plan_read_nightguard_n10() {
    let raw = format!(
        "find[eventType]=Temporary+Target&find[created_at][$gte]={}&count=1",
        iso(SERIES_END - 2 * FOUR_DAY_MS)
    );
    assert_read_plans(&raw, ordered_on(EVENT_TYPE_INDEX)).await;
}

/// Trio T3: `eventType`, `duration` `$exists`, a `$and` of `enteredBy` `$ne` and a `created_at` `$gt`.
#[tokio::test]
async fn explain_plan_read_trio_t3() {
    let raw = format!(
        "find[eventType]=Temporary+Target&find[duration][$exists]=true\
         &find[$and][0][enteredBy][$ne]=Trio&find[created_at][$gt]={}",
        iso(SERIES_END - 2 * FOUR_DAY_MS)
    );
    assert_read_plans(&raw, ordered_on(EVENT_TYPE_INDEX)).await;
}

/// urchin U2: `find[eventType]=Temp+Basal&count=n` in the default window.
#[tokio::test]
async fn explain_plan_read_urchin_u2() {
    assert_read_plans(
        "find[eventType]=Temp+Basal&count=30",
        ordered_on(EVENT_TYPE_INDEX),
    )
    .await;
}

/// Nightscout Reporter R3: `Profile Switch` since a date, `profilePlugin` `$ne`, `count=10000` (paged).
#[tokio::test]
async fn explain_plan_read_reporter_r3() {
    let raw = format!(
        "find[created_at][$gte]={}&find[eventType]=Profile+Switch\
         &find[profilePlugin][$ne]=synthetic.LocalProfilePlugin&count=10000",
        iso(FIXTURE_T)
    );
    assert_read_plans(&raw, ordered_on(EVENT_TYPE_INDEX)).await;
}

/// Nightscout Reporter R7: a two-sided `created_at` range over the whole fixture, `count=100000` (paged).
#[tokio::test]
async fn explain_plan_read_reporter_r7() {
    let raw = format!(
        "find[created_at][$gte]={}&find[created_at][$lt]={}&count=100000",
        iso(FIXTURE_T),
        iso(SERIES_END + 1)
    );
    assert!(
        assert_read_plans(&raw, ordered_on(OCCURRED_AT_INDEX)).await,
        "R7 reads more than one page"
    );
}

/// Nightscout Reporter R12: an `eventType` `$regex` residual on a two-sided range.
#[tokio::test]
async fn explain_plan_read_reporter_r12() {
    let raw = format!(
        "find[eventType][$regex]=Change&find[created_at][$gte]={}&find[created_at][$lt]={}&count=100000",
        iso(FIXTURE_T),
        iso(SERIES_END + 1)
    );
    assert_read_plans(&raw, ordered_on(OCCURRED_AT_INDEX)).await;
}

/// xDrip4iOS X11: a 24-hex `find[_id]` lifts the window; the sorted input is the tie set of one `_id`.
#[tokio::test]
async fn explain_plan_read_xdrip4ios_x11() {
    assert_read_plans(
        &format!("find[_id]={HEX24_NS_ID}&count=1"),
        assert_ns_id_plan,
    )
    .await;
}

/// A UUID `find[_id]` (v1-query-071, Loop L5 ids): the rewrite to `identifier OR _id` keeps its MULTI-INDEX OR; a lost
/// OR would scan the whole table, since the `_id` lifts the window.
#[tokio::test]
async fn explain_plan_read_uuid_find_id() {
    assert_read_plans(&format!("find[_id]={UUID_IDENT}"), assert_uuid_rewrite_plan).await;
}

/// `sort[created_at]=1` in the default window: the index in ascending order, one page.
#[tokio::test]
async fn explain_plan_read_ascending() {
    assert_read_plans(
        "count=100&sort[created_at]=1",
        ordered_on(OCCURRED_AT_INDEX),
    )
    .await;
}

/// The filter the production `plan_delete` builds for `DELETE /treatments/{id}?find…` (D6: id ANDed with the keys).
fn delete_filter(id: &str, raw: &str) -> Filter<TreatmentField> {
    match crate::v1::treatments::plan_delete(raw, Some(id), read_now()).expect("plan") {
        crate::v1::treatments::DeletePlan::Filter(filter) => filter,
        other => panic!("expected a filter plan, got {other:?}"),
    }
}

/// `DELETE /treatments/<uuid>?find[eventType]=Note`: the UUID `_id` rewrite (no window) ANDed with `event_type`, for a
/// full chunk and a short one, before and after `ANALYZE`. SQLite drives the match from the `event_type` prefix of the
/// composite index (equality, no `occurred_at` bound since the `_id` lifts the window) and checks the id on `n` by
/// `treatment_id`: the rows of that one event type, never a table scan. Only the UUID shape loses the id lookup (a
/// 24-hex id with a `find` still plans `ns_id_match=?`). Measured: 300 000 rows of one event type and a UUID that
/// matches nothing took about 1.3 s in a debug build, inside one `BEGIN IMMEDIATE` chunk, against about 1.3 ms for
/// the 24-hex shape. Accepted: no surveyed client sends this shape (Loop deletes by id without a `find`, which is the
/// id path), and it runs under the statement deadline.
#[tokio::test]
async fn explain_plan_delete_uuid_id_with_event_type() {
    let fx = seeded().await;
    let filter = delete_filter(UUID_IDENT, "find[eventType]=Note");
    assert_plan_before_after_analyze(fx.pool(), || async {
        for rows in [MAX_DELETE_ROWS, 10] {
            let plan = plan_delete(fx.pool(), &filter, rows).await;
            assert!(
                plan.contains(
                    "SEARCH t USING COVERING INDEX treatments_event_type_occurred_at (event_type=?)"
                ),
                "{plan}"
            );
            assert!(
                plan.contains(
                    "SEARCH n USING INDEX sqlite_autoindex_ns_treatments_1 (treatment_id=?)"
                ),
                "{plan}"
            );
            assert_no_scan(&plan);
        }
    })
    .await;
    fx.db.close().await;
}
