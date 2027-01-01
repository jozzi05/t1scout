//! Nightscout profile store deletes (#153): DELETE by `_id` (v1-profile-040) and prune (v1-profile-041). Synthetic
//! ids and payloads only.

use serde_json::json;
use t1scout_core::audit::test_audit_context;
use t1scout_core::query::DEFAULT_STATEMENT_BUDGET;
use t1scout_core::query::test_support::{explain_delete_where, explain_search};

use super::tests::{
    AAAA, BBBB, Fx, T, count, extra_json, fx, oid, profile_audit_rows, store_with_basal, write_with,
};
use super::*;
use crate::doc::NsId;

const DAY_MS: i64 = 86_400_000;
const AAAA_UPPER: &str = "AAAAAAAAAAAAAAAAAAAAAAAA";

/// The `n`-th synthetic ObjectId (24 lower-case hex, increasing with `n`).
fn hex(n: u32) -> String {
    format!("65a{n:021x}")
}

fn text_id(text: &str) -> NsId {
    NsId::text(text.to_owned()).expect("string _id")
}

/// One profile per `_id`, `startDate` as given (`None`: no `startDate`).
fn profiles(rows: &[(NsId, Option<i64>)]) -> Vec<NsProfileWrite> {
    rows.iter()
        .map(|(id, start)| write_with(Some(id.clone()), *start))
        .collect()
}

/// `n` profiles with ids `hex(0..n)`, one per day back from `T` (`hex(0)` the newest).
fn days(n: u32) -> Vec<(NsId, Option<i64>)> {
    (0..n)
        .map(|i| (oid(&hex(i)), Some(T - i64::from(i) * DAY_MS)))
        .collect()
}

async fn stored_ids(fx: &Fx) -> Vec<String> {
    let mut ids: Vec<String> = sqlx::query_scalar("SELECT ns_id FROM ns_profile")
        .fetch_all(fx.pool())
        .await
        .expect("ids");
    ids.sort();
    ids
}

fn sorted(ids: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut ids: Vec<String> = ids.into_iter().collect();
    ids.sort();
    ids
}

async fn prune(fx: &Fx, keep: u32) -> u64 {
    fx.store
        .prune(test_audit_context(), keep, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("prune")
}

/// Audit rows other than the seeding writes.
async fn delete_audit_rows(fx: &Fx) -> Vec<(String, i64)> {
    profile_audit_rows(fx.pool())
        .await
        .into_iter()
        .filter(|(action, _)| action != "write")
        .collect()
}

// ---- DELETE /profile/{id} ----

#[tokio::test]
async fn delete_by_ns_id_matches_either_hex_case() {
    let fx = fx().await;
    let mut with_children = write_with(Some(oid(AAAA)), Some(T));
    with_children.stores = vec![store_with_basal(
        Some("0:00"),
        extra_json(json!({"insulinType": "synthetic"})),
    )];
    fx.ok(T, vec![with_children, write_with(Some(oid(BBBB)), Some(T))])
        .await;
    let n = fx
        .store
        .delete_by_ns_id(test_audit_context(), AAAA_UPPER)
        .await
        .expect("delete");
    assert_eq!(n, 1);
    assert_eq!(stored_ids(&fx).await, [BBBB]);
    for table in [
        "profile_store",
        "profile_schedule",
        "ns_profile_store",
        "ns_profile_schedule",
    ] {
        assert_eq!(count(fx.pool(), table).await, 0, "{table}");
    }
    assert_eq!(delete_audit_rows(&fx).await, [("delete".to_owned(), 1)]);
    fx.close().await;
}

/// v1-query-091: a soft-deleted profile is deleted too.
#[tokio::test]
async fn delete_by_ns_id_includes_soft_deleted() {
    let fx = fx().await;
    let mut deleted = write_with(Some(oid(AAAA)), Some(T));
    deleted.validity = Validity::Deleted;
    fx.ok(T, vec![deleted]).await;
    let n = fx
        .store
        .delete_by_ns_id(test_audit_context(), AAAA)
        .await
        .expect("delete");
    assert_eq!(n, 1);
    assert_eq!(count(fx.pool(), "profile").await, 0);
    fx.close().await;
}

#[tokio::test]
async fn delete_by_ns_id_unknown_is_zero_without_audit() {
    let fx = fx().await;
    fx.ok(T, vec![write_with(Some(oid(AAAA)), Some(T))]).await;
    let n = fx
        .store
        .delete_by_ns_id(test_audit_context(), BBBB)
        .await
        .expect("delete");
    assert_eq!(n, 0);
    assert_eq!(stored_ids(&fx).await, [AAAA]);
    assert!(delete_audit_rows(&fx).await.is_empty());
    fx.close().await;
}

// ---- prune ----

/// v1-profile-041, total over `keep`: the newest 10 stay; the 2 older ones and the one without `startDate` go.
#[tokio::test]
async fn prune_keeps_the_newest_and_deletes_the_rest_and_missing_start_dates() {
    let fx = fx().await;
    let mut rows = days(12);
    rows.push((oid(&hex(99)), None));
    fx.ok(T, profiles(&rows)).await;
    assert_eq!(prune(&fx, 10).await, 3);
    assert_eq!(stored_ids(&fx).await, sorted((0..10).map(hex)));
    assert_eq!(
        delete_audit_rows(&fx).await,
        [("delete_by_filter".to_owned(), 3)]
    );
    fx.close().await;
}

/// Upstream `find({})` counts soft-deleted profiles: the newest one is soft-deleted and still takes a kept place.
#[tokio::test]
async fn prune_counts_soft_deleted_rows_in_the_order() {
    let fx = fx().await;
    let mut writes = profiles(&days(11));
    writes[0].validity = Validity::Deleted;
    fx.ok(T, writes).await;
    assert_eq!(prune(&fx, 10).await, 1);
    assert_eq!(stored_ids(&fx).await, sorted((0..10).map(hex)));
    fx.close().await;
}

/// One `startDate` for all: the order is ObjectIds `_id` DESC, then strings, so the boundary at position 10 is the
/// lowest ObjectId. A tie deletes only `_id`s of the boundary's type at or below it (MongoDB `$lte` compares only
/// same-type `_id`s), so the string `_id` after it is kept.
#[tokio::test]
async fn prune_tie_keeps_the_higher_id() {
    let fx = fx().await;
    let mut rows: Vec<(NsId, Option<i64>)> = (0..11).map(|i| (oid(&hex(i)), Some(T))).collect();
    rows.push((text_id("zz-synthetic"), Some(T)));
    fx.ok(T, profiles(&rows)).await;
    assert_eq!(prune(&fx, 10).await, 1);
    let kept = (1..11).map(hex).chain(["zz-synthetic".to_owned()]);
    assert_eq!(stored_ids(&fx).await, sorted(kept));
    fx.close().await;
}

/// A string-`_id` boundary on a tie: the strings at or below it go, the ObjectIds (all before it) stay.
#[tokio::test]
async fn prune_tie_with_a_string_boundary_deletes_only_lower_strings() {
    let fx = fx().await;
    let mut rows: Vec<(NsId, Option<i64>)> = (0..10).map(|i| (oid(&hex(i)), Some(T))).collect();
    rows.extend(["s-a", "s-b", "s-c"].map(|id| (text_id(id), Some(T))));
    fx.ok(T, profiles(&rows)).await;
    // Positions 0…9 are the ObjectIds, 10 is `s-c`, 11 (the boundary) `s-b`.
    assert_eq!(prune(&fx, 11).await, 2);
    let kept = (0..10).map(hex).chain(["s-c".to_owned()]);
    assert_eq!(stored_ids(&fx).await, sorted(kept));
    fx.close().await;
}

#[tokio::test]
async fn prune_nothing_to_delete_is_zero_without_audit() {
    let fx = fx().await;
    fx.ok(T, profiles(&days(10))).await;
    assert_eq!(prune(&fx, 10).await, 0);
    assert_eq!(count(fx.pool(), "profile").await, 10);
    assert!(delete_audit_rows(&fx).await.is_empty());
    fx.close().await;
}

/// The boundary is the row at position `keep` (0-based) of the Nightscout order: `startDate` DESC, then `_id` DESC.
#[tokio::test]
async fn prune_boundary_uses_skip_keep_in_the_default_order() {
    let fx = fx().await;
    // Order: hex(0) (newest), then the tie at T - 1 day: hex(3), hex(2), hex(1), then hex(4).
    let rows = [
        (oid(&hex(0)), Some(T)),
        (oid(&hex(1)), Some(T - DAY_MS)),
        (oid(&hex(2)), Some(T - DAY_MS)),
        (oid(&hex(3)), Some(T - DAY_MS)),
        (oid(&hex(4)), Some(T - 2 * DAY_MS)),
    ];
    fx.ok(T, profiles(&rows)).await;
    let mut conn = fx.pool().acquire().await.expect("acquire");
    for (keep, expected) in [(0, 0), (1, 3), (2, 2), (3, 1), (4, 4)] {
        let found = search::<NsProfileExt>(
            &mut conn,
            &prune_boundary_query(keep),
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("boundary");
        let ids: Vec<&str> = found
            .iter()
            .map(|(_, NsProfileJoinRow(ns))| ns.as_ref().expect("ns row").ns_id.as_str())
            .collect();
        assert_eq!(ids, [hex(expected).as_str()], "keep {keep}");
    }
    drop(conn);
    fx.close().await;
}

/// Total at most `keep`: no boundary row, so nothing is deleted, profiles without `startDate` included
/// (`lib/server/profile.js` `prune`).
#[tokio::test]
async fn prune_under_keep_keeps_missing_start_dates() {
    let fx = fx().await;
    let mut rows = days(3);
    rows.push((oid(&hex(98)), None));
    rows.push((oid(&hex(99)), None));
    fx.ok(T, profiles(&rows)).await;
    assert_eq!(prune(&fx, 10).await, 0);
    assert_eq!(count(fx.pool(), "profile").await, 5);
    fx.close().await;
}

/// A boundary without `startDate`: only the rows without `startDate` at or after it in `_id` DESC order go.
#[tokio::test]
async fn prune_null_boundary_deletes_only_older_null_rows() {
    let fx = fx().await;
    let mut rows = days(10);
    for i in [97, 98, 99] {
        rows.push((oid(&hex(i)), None));
    }
    fx.ok(T, profiles(&rows)).await;
    // Order: the 10 dated, then hex(99), hex(98), hex(97). keep 11 → boundary hex(98).
    assert_eq!(prune(&fx, 11).await, 2);
    assert_eq!(stored_ids(&fx).await, sorted((0..10).chain([99]).map(hex)));
    fx.close().await;
}

/// The filter is fixed by the boundary read: a profile posted after it, newer than the boundary, is not deleted.
#[tokio::test]
async fn prune_newer_profile_posted_during_prune_is_kept() {
    let fx = fx().await;
    fx.ok(T, profiles(&days(11))).await;
    let boundary = {
        let mut conn = fx.pool().acquire().await.expect("acquire");
        search::<NsProfileExt>(
            &mut conn,
            &prune_boundary_query(10),
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("boundary")
        .pop()
        .expect("a boundary row")
    };
    let (core, NsProfileJoinRow(ns)) = boundary;
    let filter = prune_filter(core.values.valid_from, &ns.expect("ns row").ns_id);
    fx.ok(T + 1, profiles(&[(oid(&hex(50)), Some(T + DAY_MS))]))
        .await;
    let n = delete_by_filter::<NsProfileExt>(
        fx.pool(),
        ChangeFeed::new(),
        test_audit_context(),
        EpochMillis::new(T + 2),
        &filter,
        PRUNE_CHUNK_ROWS,
    )
    .await
    .expect("delete");
    assert_eq!(n, 1);
    assert_eq!(stored_ids(&fx).await, sorted((0..10).chain([50]).map(hex)));
    fx.close().await;
}

/// keep 10 of 1 011: 1 001 rows in two chunks, one `delete_by_filter` audit row per chunk.
#[tokio::test]
async fn prune_chunks_of_1000_write_one_delete_by_filter_row_each() {
    let fx = fx().await;
    fx.ok(T, profiles(&days(1_011))).await;
    assert_eq!(prune(&fx, 10).await, 1_001);
    assert_eq!(count(fx.pool(), "profile").await, 10);
    assert_eq!(
        delete_audit_rows(&fx).await,
        [
            ("delete_by_filter".to_owned(), 1_000),
            ("delete_by_filter".to_owned(), 1),
        ]
    );
    fx.close().await;
}

// ---- EXPLAIN (3 000 profiles, with and without ANALYZE) ----

async fn seed_explain(fx: &Fx) {
    let mut rows = days(3_000);
    for row in rows.iter_mut().step_by(500) {
        row.1 = None;
    }
    fx.ok(T, profiles(&rows)).await;
}

async fn analyze(fx: &Fx) {
    sqlx::query("ANALYZE")
        .execute(fx.pool())
        .await
        .expect("ANALYZE");
}

/// The boundary order ends in `ns_profile` columns and covers soft-deleted rows (no partial index), so SQLite
/// scans `profile` and sorts the whole table in a temp B-tree. Accepted (docs/process/review-rust.md, Storage →
/// EXPLAIN, rare write path): measured 14 ms at 30 000 profiles (10x the expected size); prune is rare and no
/// surveyed client sends it.
async fn assert_boundary_plan(fx: &Fx) {
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let plan = explain_search::<NsProfileExt>(&mut conn, &prune_boundary_query(10)).await;
    assert!(
        plan.lines()
            .any(|line| line.starts_with("SCAN p USING INDEX sqlite_autoindex_profile_1")),
        "{plan}"
    );
    assert!(
        plan.lines()
            .any(|line| line.starts_with("SEARCH n USING INDEX sqlite_autoindex_ns_profile_1")),
        "{plan}"
    );
    assert!(plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
}

#[tokio::test]
async fn prune_boundary_plan_is_recorded() {
    let fx = fx().await;
    seed_explain(&fx).await;
    assert_boundary_plan(&fx).await;
    analyze(&fx).await;
    assert_boundary_plan(&fx).await;
    fx.close().await;
}

/// The delete chunk's sub-select scans one of the two tables and searches the other by its key, accepted for the
/// rare prune. A dated boundary (an `OR` over `valid_from` and `ns_profile` columns) scans `profile`, measured 5 ms
/// per chunk at 30 000 profiles. An undated boundary filters only on `ns_profile` columns besides the NULL
/// `valid_from`, so SQLite turns the join inner, scans the narrower `ns_profile` and searches `profile` by its key.
async fn assert_delete_plan(fx: &Fx, filter: &Filter<ProfileField>, scanned: &str, searched: &str) {
    let mut conn = fx.pool().acquire().await.expect("acquire");
    let plan = explain_delete_where::<NsProfileExt>(&mut conn, filter, PRUNE_CHUNK_ROWS).await;
    let scans: Vec<&str> = plan
        .lines()
        .filter(|line| line.starts_with("SCAN "))
        .collect();
    assert_eq!(scans, [format!("SCAN {scanned}")], "{plan}");
    assert!(
        plan.lines()
            .any(|line| line
                .starts_with(&format!("SEARCH {searched} USING INDEX sqlite_autoindex_"))),
        "{plan}"
    );
}

#[tokio::test]
async fn prune_delete_plan_is_recorded() {
    let fx = fx().await;
    seed_explain(&fx).await;
    let dated = prune_filter(
        Some(DocInstant::new(T - DAY_MS).expect("instant")),
        &oid(&hex(1)),
    );
    let undated = prune_filter(None, &oid(&hex(500)));
    assert_delete_plan(&fx, &dated, "p", "n").await;
    assert_delete_plan(&fx, &undated, "n", "p").await;
    analyze(&fx).await;
    assert_delete_plan(&fx, &dated, "p", "n").await;
    assert_delete_plan(&fx, &undated, "n", "p").await;
    fx.close().await;
}
