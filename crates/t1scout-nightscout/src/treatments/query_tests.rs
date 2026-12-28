//! Nightscout treatments query tests: allow-list, store search/count/page, EXPLAIN.

use std::sync::Arc;

use sqlx::SqlitePool;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::IdSource;
use t1scout_core::query::test_support::{
    assert_extension_contract, assert_field_map_names_unique, assert_select_columns_unique,
    explain_count, explain_search, explain_search_page,
};
use t1scout_core::query::{
    CmpOp, Column, Field, FieldMap, Filter, InvalidQuery, PageQuery, Query, QueryError,
    QueryExtension, SortKey, Table, Value, ValueType, Visibility,
};
use t1scout_core::test_db::{self, TestDb};
use t1scout_core::time::EpochMillis;
use t1scout_core::treatments::query_fixture::{FOUR_DAY_MS, SERIES_END, T as FIXTURE_T};
use t1scout_core::treatments::{TreatmentColumn, TreatmentTable};

use super::query::{NsTreatmentsColumn, TREATMENT_FIELDS, V1_DEFAULT_SORT};
use super::query_seed::{
    EXTRA_JSON_AT, EXTRA_JSON_NS_ID, HEX24_NS_ID, JOIN_MISS_AT, UUID_IDENT, seed_ns,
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
}

async fn open() -> Fx {
    let db = test_db::open().await;
    let store = TreatmentsStore::new(
        db.pool.clone(),
        Clock::fixed(EpochMillis::new(FIXTURE_T + 1000)),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(FIXTURE_T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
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
        "isValid",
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
    let first = fx.store.search_page(&page_q, None).await.expect("page 1");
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
            .search_page(&page_q, Some(&cursor))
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
