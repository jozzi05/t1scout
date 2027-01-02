//! Nightscout profile list tests (#153 PR 2a): the Nightscout tie order across the page and tie-set searches, the
//! query contract and the EXPLAIN plans of both searches. Synthetic ids and payloads only.

use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::DriftWarner;
use t1scout_core::db::WriteTx;
use t1scout_core::glucose::GlucoseUnit;
use t1scout_core::id::CoreId;
use t1scout_core::profile::{
    self as core, Profile, ProfileColumn, ProfileTable, ProfileWrite, Validity,
};
use t1scout_core::query::test_support::{
    assert_extension_contract, assert_field_map_names_unique, assert_table_contract, explain_search,
};
use t1scout_core::query::{
    DEFAULT_STATEMENT_BUDGET, Dir, Field, FieldMap, Filter, QueryExtension, Table, Visibility,
};
use t1scout_core::time::EpochMillis;

use super::query::{NsProfileColumn, NsProfileExt, PROFILE_FIELDS};
use super::tests::{AAAA, BBBB, CCCC, Fx, T, fx, instant, oid, values, write_with};
use super::*;
use crate::doc::NsId;
use crate::v1_query::{Method, V1Params, build_find};

fn text_id(text: &str) -> NsId {
    NsId::text(text.to_owned()).expect("string _id")
}

/// `/profile` with `rows`: the `_id`s in answer order.
async fn listed(fx: &Fx, rows: u32) -> Vec<String> {
    list(fx, rows)
        .await
        .iter()
        .map(|profile| profile.ns_id.as_str().to_owned())
        .collect()
}

async fn list(fx: &Fx, rows: u32) -> Vec<NsProfile> {
    fx.store
        .list(
            Filter::And(Vec::new()),
            Visibility::Live,
            Dir::Desc,
            rows,
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("list")
}

/// Three profiles on one `startDate`, written so core order (`id DESC`: AAAA, CCCC, BBBB) differs from Nightscout
/// `_id DESC` order (CCCC, BBBB, AAAA).
fn tie_at(valid_from: Option<i64>) -> Vec<NsProfileWrite> {
    [BBBB, CCCC, AAAA]
        .into_iter()
        .map(|hex| write_with(Some(oid(hex)), valid_from))
        .collect()
}

#[tokio::test]
async fn list_tie_set_straddling_the_limit_uses_ns_id_order() {
    let fx = fx().await;
    let newest = "dddddddddddddddddddddddd";
    let mut writes = tie_at(Some(T));
    writes.push(write_with(Some(oid(newest)), Some(T + 1)));
    fx.ok(T, writes).await;
    assert_eq!(listed(&fx, 2).await, [newest, CCCC]);
    fx.close().await;
}

#[tokio::test]
async fn list_first_equals_current_on_ties() {
    let fx = fx().await;
    fx.ok(T, tie_at(Some(T))).await;
    let first = list(&fx, 1).await;
    let current = fx.store.current().await.expect("current").expect("visible");
    assert_eq!(first, [current]);
    fx.close().await;
}

#[tokio::test]
async fn list_ties_put_object_ids_before_string_ids() {
    let fx = fx().await;
    fx.ok(
        T,
        vec![
            write_with(Some(oid(AAAA)), Some(T)),
            write_with(Some(text_id("zzz")), Some(T)),
        ],
    )
    .await;
    assert_eq!(listed(&fx, 2).await, [AAAA, "zzz"]);
    fx.close().await;
}

#[tokio::test]
async fn list_null_start_dates_sort_last_and_tie_by_id() {
    let fx = fx().await;
    let dated = "dddddddddddddddddddddddd";
    let mut writes = vec![write_with(Some(oid(dated)), Some(T))];
    writes.extend(tie_at(None));
    fx.ok(T, writes).await;
    // The page (core order: dated, AAAA, CCCC) ends in the NULL tie set, so the second search reads all three.
    assert_eq!(listed(&fx, 3).await, [dated, CCCC, BBBB]);
    fx.close().await;
}

#[tokio::test]
async fn list_tie_set_larger_than_the_page_is_cut_after_ranking() {
    let fx = fx().await;
    fx.ok(T, tie_at(Some(T))).await;
    assert_eq!(listed(&fx, 1).await, [CCCC]);
    fx.close().await;
}

fn ranked_row(byte: u8, valid_from: Option<i64>, ns_id: NsId) -> (Profile, NsProfileRow) {
    let id = CoreId::from_bytes([byte; 16]);
    let core = Profile {
        id,
        modified_at: None,
        server_created_at: None,
        deleted_at: None,
        values: values(valid_from, GlucoseUnit::MmolL),
    };
    let ns = NsProfileRow {
        profile_id: id,
        ns_id,
        identifier: None,
        subject: None,
        modified_by: None,
        app: None,
        is_read_only: None,
        read_only: None,
        readonly: None,
        units_text: None,
        extra: None,
    };
    (core, ns)
}

fn rank_input() -> Vec<(Profile, NsProfileRow)> {
    let b = ranked_row(1, Some(T), oid(BBBB));
    let c = ranked_row(2, Some(T), oid(CCCC));
    vec![
        ranked_row(5, None, oid(CCCC)),
        b.clone(),
        ranked_row(3, Some(T), text_id("zzz")),
        c.clone(),
        ranked_row(6, None, oid(BBBB)),
        ranked_row(4, Some(T + 1), oid(AAAA)),
        // Both searches return the rows of the last tie set.
        c,
        b,
    ]
}

fn ranked_ids(dir: Dir) -> Vec<u8> {
    let mut rows = rank_input();
    rank(&mut rows, dir);
    rows.iter().map(|(core, _)| core.id.as_bytes()[0]).collect()
}

#[test]
fn rank_merges_both_searches_without_duplicates() {
    // valid_from DESC (NULLs last), ObjectIds before strings, `_id` DESC.
    assert_eq!(ranked_ids(Dir::Desc), [4, 2, 1, 3, 5, 6]);
    assert_eq!(ranked_ids(Dir::Asc), [6, 5, 3, 1, 2, 4]);
}

#[tokio::test]
async fn search_row_without_ns_profile_is_missing_ns_row() {
    let fx = fx().await;
    fx.ok(T, vec![write_with(Some(oid(AAAA)), Some(T))]).await;
    let mut tx = WriteTx::begin_for_tests(fx.pool(), ChangeFeed::new())
        .await
        .expect("begin");
    core::write(
        &mut tx,
        EpochMillis::new(T + 1),
        &DriftWarner::new(),
        &[ProfileWrite::Insert {
            id: CoreId::from_bytes([9u8; 16]),
            values: values(Some(T + 1), GlucoseUnit::MmolL),
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("core-only row");
    tx.commit().await.expect("commit");
    let err = fx
        .store
        .list(
            Filter::And(Vec::new()),
            Visibility::Live,
            Dir::Desc,
            10,
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect_err("missing ns");
    assert!(matches!(err, NsProfileError::MissingNsRow), "{err:?}");
    fx.close().await;
}

// ---- query contract and plans ----

const CORE_FIELDS: FieldMap<ProfileColumn> =
    FieldMap::new(&[("startDate", ProfileColumn::ValidFrom)]);
const NS_FIELDS: FieldMap<NsProfileColumn> = FieldMap::new(&[
    ("ns_id", NsProfileColumn::NsId),
    ("id_kind", NsProfileColumn::IdKind),
]);

#[tokio::test]
async fn profile_query_contract() {
    let fx = fx().await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    assert_table_contract::<ProfileTable>(&mut conn, &CORE_FIELDS).await;
    assert_extension_contract::<NsProfileExt>(&mut conn, &NS_FIELDS).await;
    drop(conn);
    fx.close().await;
}

/// The day 50 profiles share.
const SHARED: i64 = T + 10_000_000;

/// 3 000 profiles: 20 soft-deleted, 1 in 500 without `startDate`, 50 sharing [`SHARED`].
async fn seed_plans(fx: &Fx) {
    let writes = (0..3_000)
        .map(|i| {
            let mut write = write_with(None, Some(T + i64::from(i)));
            if i % 500 == 0 {
                write.valid_from = None;
            }
            if i % 150 == 1 {
                write.validity = Validity::Deleted;
            }
            if i >= 2_950 {
                write.valid_from = Some(instant(SHARED));
            }
            write
        })
        .collect();
    fx.ok(T, writes).await;
}

async fn plan(fx: &Fx, query: &t1scout_core::query::Query<query::ProfileField>) -> String {
    let mut conn = fx.pool().acquire().await.expect("acquire");
    explain_search::<NsProfileExt>(&mut conn, query).await
}

fn assert_no_temp_sort(plan: &str) {
    // Both wordings the bundled SQLite prints: `FOR ORDER BY` and `FOR LAST n TERMS OF ORDER BY`.
    assert!(!plan.contains("USE TEMP B-TREE"), "{plan}");
}

fn assert_ns_searched(plan: &str) {
    assert!(
        plan.lines()
            .any(|line| line.contains("SEARCH n USING") && line.contains("(profile_id=?)")),
        "{plan}"
    );
}

async fn assert_page_plans(fx: &Fx) {
    for rows in [1, 1_000] {
        let page = list_page_query(Filter::And(Vec::new()), Visibility::Live, Dir::Desc, rows);
        let plan = plan(fx, &page).await;
        assert!(
            plan.starts_with("SCAN p USING INDEX profile_visible_valid_from"),
            "{plan}"
        );
        assert_ns_searched(&plan);
        assert_no_temp_sort(&plan);
    }
}

async fn assert_tie_plans(fx: &Fx) {
    let page = list_page_query(Filter::And(Vec::new()), Visibility::Live, Dir::Desc, 1_000);
    // `valid_from IS NULL` is planned as the same equality search.
    for valid_from in [Some(instant(SHARED)), None] {
        let plan = plan(fx, &list_tie_query(page.clone(), valid_from)).await;
        assert!(
            plan.starts_with("SEARCH p USING INDEX profile_visible_valid_from (valid_from=?)"),
            "{plan}"
        );
        assert_ns_searched(&plan);
        assert_no_temp_sort(&plan);
    }
}

async fn analyze(fx: &Fx) {
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
}

#[tokio::test]
async fn list_page_plan_is_index_ordered() {
    let fx = fx().await;
    seed_plans(&fx).await;
    assert_page_plans(&fx).await;
    analyze(&fx).await;
    assert_page_plans(&fx).await;
    fx.close().await;
}

#[tokio::test]
async fn list_tie_set_plan_searches_valid_from() {
    let fx = fx().await;
    seed_plans(&fx).await;
    assert_tie_plans(&fx).await;
    analyze(&fx).await;
    assert_tie_plans(&fx).await;
    fx.close().await;
}

// ---- GET /profiles: field map and plans ----

/// Nightscout allow-list names are unique; every target is a listed column.
#[test]
fn profile_fields_names_unique_and_targets_listed() {
    assert_field_map_names_unique(&PROFILE_FIELDS);
    for name in PROFILE_FIELDS.names() {
        match PROFILE_FIELDS.get(name).expect("mapped") {
            Field::Core(col) => assert!(ProfileTable::columns().contains(&col), "{name}"),
            Field::Ext(col) => assert!(NsProfileExt::columns().contains(&col), "{name}"),
        }
    }
}

/// Every modelled Nightscout name is filterable; unmodelled ones are unknown (v1-profile-007 differs, §9).
#[test]
fn profile_fields_map_only_modelled_names() {
    for name in [
        "_id",
        "identifier",
        "startDate",
        "created_at",
        "defaultProfile",
        "units",
        "srvModified",
        "srvCreated",
        "isValid",
        "app",
        "subject",
        "modifiedBy",
        "isReadOnly",
        "readOnly",
        "readonly",
    ] {
        assert!(PROFILE_FIELDS.get(name).is_ok(), "{name}");
    }
    for name in [
        "loopSettings.dosingEnabled",
        "utcOffset",
        "dateString",
        "enteredBy",
        "store.Default.dia",
    ] {
        assert!(PROFILE_FIELDS.get(name).is_err(), "{name}");
    }
}

/// The 4-day window bound lands inside the seeded rows.
const PLAN_NOW: i64 = T + 4 * 86_400_000 + 1_500;

/// The `/profiles` page search for `raw` find, as the facade builds it.
fn profiles_page(raw: &str, dir: Dir) -> t1scout_core::query::Query<query::ProfileField> {
    let params = V1Params::decode(raw).expect("decode");
    let (filter, visibility) = build_find(
        params.find().expect("find"),
        &PROFILES,
        Method::Read,
        EpochMillis::new(PLAN_NOW),
    )
    .expect("find");
    list_page_query(filter, visibility, dir, 10)
}

async fn assert_window_plans(fx: &Fx) {
    for dir in [Dir::Desc, Dir::Asc] {
        let page = profiles_page("", dir);
        for plan in [
            plan(fx, &page).await,
            plan(fx, &list_tie_query(page.clone(), Some(instant(SHARED)))).await,
        ] {
            assert!(
                plan.starts_with("SEARCH p USING INDEX profile_visible_valid_from (valid_from"),
                "{plan}"
            );
            assert_ns_searched(&plan);
            assert_no_temp_sort(&plan);
        }
    }
}

#[tokio::test]
async fn profiles_window_plan_searches_valid_from() {
    let fx = fx().await;
    seed_plans(&fx).await;
    let plan = plan(&fx, &profiles_page("", Dir::Desc)).await;
    assert!(plan.contains("(valid_from>?)"), "{plan}");
    assert_window_plans(&fx).await;
    analyze(&fx).await;
    assert_window_plans(&fx).await;
    fx.close().await;
}

#[tokio::test]
async fn profiles_ascending_plan_uses_the_same_index() {
    let fx = fx().await;
    seed_plans(&fx).await;
    for _ in 0..2 {
        let plan = plan(&fx, &profiles_page("", Dir::Asc)).await;
        assert!(
            plan.starts_with("SEARCH p USING INDEX profile_visible_valid_from (valid_from>?)"),
            "{plan}"
        );
        assert_no_temp_sort(&plan);
        analyze(&fx).await;
    }
    fx.close().await;
}

#[tokio::test]
async fn profiles_id_plan_searches_ns_profile_ns_id() {
    let fx = fx().await;
    seed_plans(&fx).await;
    for _ in 0..2 {
        let page = profiles_page("find[_id]=65A000000000000000000001", Dir::Desc);
        let plan = plan(&fx, &page).await;
        let lines: Vec<&str> = plan.lines().collect();
        assert!(
            lines[0].starts_with("SEARCH n USING INDEX ns_profile_ns_id (ns_id_match=?)"),
            "{plan}"
        );
        assert!(
            lines[1].starts_with("SEARCH p USING") && lines[1].contains("(id=?)"),
            "{plan}"
        );
        analyze(&fx).await;
    }
    fx.close().await;
}

/// Client-chosen and not a hot path: `identifier` has no index, so a UUID `_id` (rewritten to `identifier`,
/// v1-query-071) walks every visible profile. Recorded, not optimised.
#[tokio::test]
async fn profiles_uuid_plan_is_recorded() {
    let fx = fx().await;
    seed_plans(&fx).await;
    for _ in 0..2 {
        let page = profiles_page("find[_id]=0b3c5a5e-1d2f-4a6b-8c9d-0e1f2a3b4c5d", Dir::Desc);
        let plan = plan(&fx, &page).await;
        // `identifier` has no index: the walk goes down `profile_visible_valid_from` and probes `ns_profile` per row.
        assert!(
            plan.starts_with("SCAN p USING INDEX profile_visible_valid_from"),
            "{plan}"
        );
        assert_ns_searched(&plan);
        analyze(&fx).await;
    }
    fx.close().await;
}
