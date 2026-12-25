//! Keyset paging: ties, NULLs, plans, caps and cursor checks.

use std::collections::HashSet;
use std::time::Duration;

use sqlx::SqliteConnection;

use super::columns::{FixtureColumn, FixtureExtColumn};
use super::fixture::{
    CoreField, ExtField, Fixture, FixtureExt, FixtureRow, FixtureTable, T, default_core_query,
    default_ext_query, ext_col, ext_core_col, insert_live, insert_many, insert_tied_rows, instant,
    open_empty, open_fixture, search_core, search_ext,
};
use crate::id::{CoreId, IdSource};
use crate::query::sql::{explain_search_page, render_search_page_sql};
use crate::query::test_support::assert_select_columns_unique;
use crate::query::{
    CmpOp, Cursor, DEFAULT_STATEMENT_BUDGET, Dir, Field, Filter, InvalidQuery, KeyValue, NoExt,
    PageQuery, Query, QueryError, SortKey, Value, Visibility, search_page,
};

const PLAN_ROWS: usize = 1_500;
const PAGE_SIZES: [u32; 4] = [1, 2, 3, 7];

fn core_page(sort: Vec<SortKey<CoreField>>, limit: u32) -> PageQuery<CoreField> {
    PageQuery {
        filter: Filter::And(vec![]),
        visibility: Visibility::Live,
        sort,
        limit,
        residual_leading_sort: false,
    }
}

fn ext_page(sort: Vec<SortKey<ExtField>>, limit: u32) -> PageQuery<ExtField> {
    PageQuery {
        filter: Filter::And(vec![]),
        visibility: Visibility::Live,
        sort,
        limit,
        residual_leading_sort: false,
    }
}

fn core_sort(col: FixtureColumn, dir: Dir) -> SortKey<CoreField> {
    SortKey {
        col: Field::Core(col),
        dir,
    }
}

fn ext_core_sort(col: FixtureColumn, dir: Dir) -> SortKey<ExtField> {
    SortKey {
        col: Field::Core(col),
        dir,
    }
}

fn ext_sort(col: FixtureExtColumn, dir: Dir) -> SortKey<ExtField> {
    SortKey {
        col: Field::Ext(col),
        dir,
    }
}

async fn open_tied() -> Fixture {
    let fx = open_fixture().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    insert_tied_rows(&mut conn).await;
    drop(conn);
    fx
}

async fn walk_core(fx: &Fixture, q: &PageQuery<CoreField>) -> Vec<CoreId> {
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let mut after = None;
    let mut ids = Vec::new();
    loop {
        let page = search_page::<NoExt<FixtureTable>>(
            &mut conn,
            q,
            after.as_ref(),
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("search_page");
        ids.extend(page.rows.iter().map(|(row, _)| row.id));
        match page.next {
            Some(cursor) => after = Some(cursor),
            None => break,
        }
    }
    drop(conn);
    ids
}

async fn walk_ext(fx: &Fixture, q: &PageQuery<ExtField>) -> Vec<CoreId> {
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let mut after = None;
    let mut ids = Vec::new();
    loop {
        let page =
            search_page::<FixtureExt>(&mut conn, q, after.as_ref(), DEFAULT_STATEMENT_BUDGET)
                .await
                .expect("search_page ext");
        ids.extend(page.rows.iter().map(|(row, _)| row.id));
        match page.next {
            Some(cursor) => after = Some(cursor),
            None => break,
        }
    }
    drop(conn);
    ids
}

fn search_ids_core(rows: &[FixtureRow]) -> Vec<CoreId> {
    rows.iter().map(|row| row.id).collect()
}

fn assert_same_once(paged: &[CoreId], searched: &[CoreId]) {
    assert_eq!(paged, searched);
    let unique: HashSet<_> = paged.iter().copied().collect();
    assert_eq!(unique.len(), paged.len());
}

async fn populate(fx: &Fixture, analyze: bool) {
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    insert_many(&mut conn, PLAN_ROWS).await;
    if analyze {
        sqlx::query("ANALYZE")
            .execute(&mut *conn)
            .await
            .expect("ANALYZE");
    }
    drop(conn);
}

async fn page2_plan_core(fx: &Fixture, q: &PageQuery<CoreField>) -> String {
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let first = search_page::<NoExt<FixtureTable>>(&mut conn, q, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page 1");
    let cursor = first.next.expect("page 2 cursor");
    let plan = explain_search_page::<NoExt<FixtureTable>>(&mut conn, q, Some(&cursor)).await;
    drop(conn);
    plan
}

fn glucose_in(n: usize) -> Filter<CoreField> {
    Filter::In {
        col: Field::Core(FixtureColumn::Glucose),
        values: (0..n)
            .map(|i| Value::Int(i64::try_from(i).expect("in item")))
            .collect(),
        negated: false,
    }
}

fn eight_core_sort() -> Vec<SortKey<ExtField>> {
    vec![
        ext_core_sort(FixtureColumn::MeasuredAt, Dir::Asc),
        ext_core_sort(FixtureColumn::Kind, Dir::Asc),
        ext_core_sort(FixtureColumn::Glucose, Dir::Asc),
        ext_core_sort(FixtureColumn::Trend, Dir::Asc),
        ext_core_sort(FixtureColumn::Device, Dir::Asc),
        ext_core_sort(FixtureColumn::IsCal, Dir::Asc),
        ext_core_sort(FixtureColumn::DeletedAt, Dir::Asc),
        ext_sort(FixtureExtColumn::ClientId, Dir::Asc),
    ]
}

fn dummy_id() -> CoreId {
    CoreId::from_bytes([1; 16])
}

async fn insert_n_live(conn: &mut SqliteConnection, n: usize) {
    let source = IdSource::sequence(T as u64, 100);
    for i in 0..n {
        let id = source.next_id();
        insert_live(
            conn,
            id,
            T + i64::try_from(i).expect("row index"),
            Some("k5"),
            Some(("ek5", None)),
        )
        .await;
    }
}

#[tokio::test]
async fn k1_tied_pages_match_search() {
    let fx = open_tied().await;
    let core_sorts = [
        vec![core_sort(FixtureColumn::Device, Dir::Asc)],
        vec![core_sort(FixtureColumn::Device, Dir::Desc)],
        vec![
            core_sort(FixtureColumn::Device, Dir::Asc),
            core_sort(FixtureColumn::MeasuredAt, Dir::Asc),
        ],
        vec![
            core_sort(FixtureColumn::Device, Dir::Desc),
            core_sort(FixtureColumn::MeasuredAt, Dir::Desc),
        ],
        vec![core_sort(FixtureColumn::MeasuredAt, Dir::Asc)],
    ];
    for sort in core_sorts {
        let mut search_q = default_core_query(Filter::And(vec![]));
        search_q.sort = sort.clone();
        let searched = search_ids_core(&search_core(&fx, &search_q).await.expect("search"));
        for limit in PAGE_SIZES {
            let paged = walk_core(&fx, &core_page(sort.clone(), limit)).await;
            assert_same_once(&paged, &searched);
        }
    }

    let ext_sorts = [
        vec![ext_sort(FixtureExtColumn::ExtId, Dir::Asc)],
        vec![ext_sort(FixtureExtColumn::ExtId, Dir::Desc)],
        vec![
            ext_sort(FixtureExtColumn::ClientId, Dir::Asc),
            ext_core_sort(FixtureColumn::MeasuredAt, Dir::Desc),
        ],
    ];
    for sort in ext_sorts {
        let mut search_q = default_ext_query(Filter::And(vec![]));
        search_q.sort = sort.clone();
        let searched: Vec<CoreId> = search_ext(&fx, &search_q)
            .await
            .expect("search ext")
            .into_iter()
            .map(|(row, _)| row.id)
            .collect();
        for limit in PAGE_SIZES {
            let paged = walk_ext(&fx, &ext_page(sort.clone(), limit)).await;
            assert_same_once(&paged, &searched);
        }
    }
    fx.db.close().await;
}

#[tokio::test]
async fn k2_page_boundaries_on_null_and_non_null_device() {
    let fx = open_tied().await;
    for dir in [Dir::Asc, Dir::Desc] {
        let sort = vec![core_sort(FixtureColumn::Device, dir)];
        let mut search_q = default_core_query(Filter::And(vec![]));
        search_q.sort = sort.clone();
        let searched = search_core(&fx, &search_q).await.expect("search");
        let searched_ids = search_ids_core(&searched);
        for limit in [1_u32, 2] {
            let paged = walk_core(&fx, &core_page(sort.clone(), limit)).await;
            assert_same_once(&paged, &searched_ids);
        }
        let devices: Vec<Option<String>> = searched.iter().map(|row| row.device.clone()).collect();
        assert_eq!(
            devices.first().cloned().flatten().is_none(),
            dir == Dir::Asc,
            "NULL order"
        );
        assert_eq!(
            devices.last().cloned().flatten().is_none(),
            dir == Dir::Desc,
            "NULL order"
        );
    }
    fx.db.close().await;
}

#[tokio::test]
async fn k3_inserts_and_deletes_between_pages() {
    let fx = open_tied().await;
    let q = core_page(vec![core_sort(FixtureColumn::MeasuredAt, Dir::Asc)], 2);
    let mut search_q = default_core_query(Filter::And(vec![]));
    search_q.sort = q.sort.clone();
    let original = search_ids_core(&search_core(&fx, &search_q).await.expect("search"));

    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let page1 = search_page::<NoExt<FixtureTable>>(&mut conn, &q, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page 1");
    let cursor = page1.next.clone().expect("cursor");
    let before_id = IdSource::sequence(T as u64, 50).next_id();
    insert_live(
        &mut conn,
        before_id,
        T - 1,
        Some("before"),
        Some(("eb", None)),
    )
    .await;
    let mut seen: Vec<CoreId> = page1.rows.iter().map(|(row, _)| row.id).collect();
    let mut after = Some(cursor);
    while let Some(cursor) = after {
        let page = search_page::<NoExt<FixtureTable>>(
            &mut conn,
            &q,
            Some(&cursor),
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("later page");
        seen.extend(page.rows.iter().map(|(row, _)| row.id));
        after = page.next;
    }
    assert!(!seen.contains(&before_id));
    let unique: HashSet<_> = seen.iter().copied().collect();
    assert_eq!(unique.len(), seen.len());
    drop(conn);
    fx.db.close().await;

    let fx = open_tied().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let page1 = search_page::<NoExt<FixtureTable>>(&mut conn, &q, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page 1");
    let cursor = page1.next.clone().expect("cursor");
    let after_id = IdSource::sequence(T as u64, 51).next_id();
    insert_live(
        &mut conn,
        after_id,
        T + 100,
        Some("after"),
        Some(("ea", None)),
    )
    .await;
    let mut seen: Vec<CoreId> = page1.rows.iter().map(|(row, _)| row.id).collect();
    let mut next = Some(cursor);
    while let Some(cursor) = next {
        let page = search_page::<NoExt<FixtureTable>>(
            &mut conn,
            &q,
            Some(&cursor),
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("later page");
        seen.extend(page.rows.iter().map(|(row, _)| row.id));
        next = page.next;
    }
    assert_eq!(seen.iter().filter(|id| **id == after_id).count(), 1);
    drop(conn);
    fx.db.close().await;

    let fx = open_tied().await;
    let later = original.get(4).copied().expect("later row");
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let page1 = search_page::<NoExt<FixtureTable>>(&mut conn, &q, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page 1");
    sqlx::query("DELETE FROM fixture_items WHERE id = ?")
        .bind(later.as_bytes().as_slice())
        .execute(&mut *conn)
        .await
        .expect("delete later row");
    let mut seen: Vec<CoreId> = page1.rows.iter().map(|(row, _)| row.id).collect();
    let mut next = page1.next;
    while let Some(cursor) = next {
        let page = search_page::<NoExt<FixtureTable>>(
            &mut conn,
            &q,
            Some(&cursor),
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("later page");
        seen.extend(page.rows.iter().map(|(row, _)| row.id));
        next = page.next;
    }
    assert!(!seen.contains(&later));
    let unique: HashSet<_> = seen.iter().copied().collect();
    assert_eq!(unique.len(), seen.len());
    drop(conn);
    fx.db.close().await;
}

fn assert_k4_plan(plan: &str) {
    assert!(
        plan.contains("SEARCH i USING INDEX fixture_items_measured_at (measured_at<?)"),
        "{plan}"
    );
    assert!(!plan.contains("TEMP B-TREE"), "{plan}");
    assert!(!plan.contains("MULTI-INDEX OR"), "{plan}");
}

fn k4_query() -> PageQuery<CoreField> {
    core_page(vec![core_sort(FixtureColumn::MeasuredAt, Dir::Desc)], 10)
}

#[tokio::test]
async fn k4_page2_measured_at_desc_uses_index() {
    let fx = open_fixture().await;
    populate(&fx, false).await;
    let plan = page2_plan_core(&fx, &k4_query()).await;
    assert_k4_plan(&plan);
    fx.db.close().await;
}

#[tokio::test]
async fn k4_page2_measured_at_desc_uses_index_after_analyze() {
    let fx = open_fixture().await;
    populate(&fx, true).await;
    let plan = page2_plan_core(&fx, &k4_query()).await;
    assert_k4_plan(&plan);
    fx.db.close().await;
}

fn k4b_query() -> PageQuery<CoreField> {
    PageQuery {
        filter: Filter::Cmp {
            col: Field::Core(FixtureColumn::Kind),
            op: CmpOp::Eq,
            value: Value::Text("sgv".into()),
        },
        visibility: Visibility::Live,
        sort: vec![core_sort(FixtureColumn::MeasuredAt, Dir::Desc)],
        limit: 10,
        residual_leading_sort: false,
    }
}

fn assert_k4b_plan(plan: &str) {
    assert!(
        plan.contains("fixture_items_kind_measured_at (kind=? AND measured_at<?)"),
        "{plan}"
    );
    assert!(!plan.contains("TEMP B-TREE"), "{plan}");
}

#[tokio::test]
async fn k4b_page2_kind_and_measured_at_uses_composite_index() {
    let fx = open_fixture().await;
    populate(&fx, false).await;
    let plan = page2_plan_core(&fx, &k4b_query()).await;
    assert_k4b_plan(&plan);
    fx.db.close().await;
}

#[tokio::test]
async fn k4b_page2_kind_and_measured_at_uses_composite_index_after_analyze() {
    let fx = open_fixture().await;
    populate(&fx, true).await;
    let plan = page2_plan_core(&fx, &k4b_query()).await;
    assert_k4b_plan(&plan);
    fx.db.close().await;
}

#[tokio::test]
async fn k5_exact_multiple_and_remainder_pages() {
    let q = core_page(vec![core_sort(FixtureColumn::MeasuredAt, Dir::Asc)], 3);

    let db = open_empty().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    super::fixture::install_schema(&mut conn).await;
    insert_n_live(&mut conn, 6).await;
    let page1 = search_page::<NoExt<FixtureTable>>(&mut conn, &q, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page 1");
    assert!(page1.next.is_some());
    let page2 = search_page::<NoExt<FixtureTable>>(
        &mut conn,
        &q,
        page1.next.as_ref(),
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect("page 2");
    assert_eq!(page2.rows.len(), 3);
    assert!(page2.next.is_none());
    drop(conn);
    db.close().await;

    let db = open_empty().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    super::fixture::install_schema(&mut conn).await;
    insert_n_live(&mut conn, 7).await;
    let page1 = search_page::<NoExt<FixtureTable>>(&mut conn, &q, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page 1");
    let page2 = search_page::<NoExt<FixtureTable>>(
        &mut conn,
        &q,
        page1.next.as_ref(),
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect("page 2");
    let page3 = search_page::<NoExt<FixtureTable>>(
        &mut conn,
        &q,
        page2.next.as_ref(),
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect("page 3");
    assert_eq!(page3.rows.len(), 1);
    assert!(page3.next.is_none());
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn k6a_worst_case_binds_precede_sql() {
    let q = PageQuery {
        filter: Filter::And(vec![
            glucose_in(100),
            glucose_in(100),
            glucose_in(100),
            glucose_in(100),
            glucose_in(100),
            Filter::Cmp {
                col: Field::Core(FixtureColumn::Trend),
                op: CmpOp::Eq,
                value: Value::Int(1),
            },
        ]),
        visibility: Visibility::Live,
        sort: vec![
            core_sort(FixtureColumn::MeasuredAt, Dir::Asc),
            core_sort(FixtureColumn::Kind, Dir::Asc),
            core_sort(FixtureColumn::Glucose, Dir::Asc),
            core_sort(FixtureColumn::Trend, Dir::Asc),
            core_sort(FixtureColumn::Device, Dir::Asc),
            core_sort(FixtureColumn::IsCal, Dir::Asc),
            core_sort(FixtureColumn::DeletedAt, Dir::Asc),
            core_sort(FixtureColumn::MeasuredAt, Dir::Desc),
        ],
        limit: 10,
        residual_leading_sort: false,
    };
    assert_eq!(q.validate(), Err(InvalidQuery::TooManyBinds));
    let db = open_empty().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let err = search_page::<NoExt<FixtureTable>>(&mut conn, &q, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect_err("too many binds");
    assert!(matches!(
        err,
        QueryError::Invalid(InvalidQuery::TooManyBinds)
    ));
    drop(conn);
    db.close().await;
}

async fn insert_k6b_matching_rows(conn: &mut SqliteConnection) {
    let source = IdSource::sequence(T as u64, 200);
    for i in 0..4 {
        let id = source.next_id();
        let at = T + i64::from(i);
        sqlx::query(
            "INSERT INTO fixture_items (id, modified_at, deleted_at, measured_at, kind, glucose, trend, device, is_cal)
             VALUES (?1, ?2, ?2, ?2, 'sgv', ?3, ?4, 'k6b', ?5)",
        )
        .bind(id.as_bytes().as_slice())
        .bind(at)
        .bind(10.0 + f64::from(u8::try_from(i).expect("k6b glucose")))
        .bind(i64::from(u8::try_from(i).expect("k6b trend")) + 1)
        .bind(i64::from(u8::try_from(i % 2).expect("k6b is_cal")))
        .execute(&mut *conn)
        .await
        .expect("insert k6b item");
        sqlx::query(
            "INSERT INTO fixture_ext (item_id, ext_id, client_id, date_string_at) VALUES (?1, ?2, ?3, ?4)",
        )
        .bind(id.as_bytes().as_slice())
        .bind(format!("k6b{i}"))
        .bind(format!("c{i}"))
        .bind(at)
        .execute(&mut *conn)
        .await
        .expect("insert k6b ext");
    }
}

#[tokio::test]
async fn k6b_worst_case_512_binds_every_page_ok() {
    let fx = open_fixture().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    insert_k6b_matching_rows(&mut conn).await;
    let q = PageQuery {
        filter: glucose_in_ext(),
        visibility: Visibility::All,
        sort: eight_core_sort(),
        limit: 2,
        residual_leading_sort: false,
    };
    assert_eq!(q.validate(), Ok(512));

    let mut after = None;
    let mut ids = Vec::new();
    let mut pages = 0_u32;
    loop {
        let page =
            search_page::<FixtureExt>(&mut conn, &q, after.as_ref(), DEFAULT_STATEMENT_BUDGET)
                .await
                .expect("k6b page");
        pages = pages.saturating_add(1);
        ids.extend(page.rows.iter().map(|(row, _)| row.id));
        match page.next {
            Some(cursor) => {
                assert_eq!(cursor.keys().len(), 8);
                for key in cursor.keys() {
                    assert_ne!(key, &KeyValue::Null);
                }
                after = Some(cursor);
            }
            None => break,
        }
    }
    assert!(pages >= 2, "k6b walked {pages} pages");

    let search_q = Query {
        filter: glucose_in_ext(),
        visibility: Visibility::All,
        sort: eight_core_sort(),
        limit: 1000,
        skip: 0,
    };
    drop(conn);
    let searched: Vec<CoreId> = search_ext(&fx, &search_q)
        .await
        .expect("k6b search")
        .into_iter()
        .map(|(row, _)| row.id)
        .collect();
    assert_same_once(&ids, &searched);
    fx.db.close().await;
}

fn glucose_in_ext() -> Filter<ExtField> {
    let filter = Filter::And(vec![
        Filter::In {
            col: ext_core_col(FixtureColumn::Glucose),
            values: (0..100).map(Value::Int).collect(),
            negated: false,
        },
        Filter::In {
            col: ext_core_col(FixtureColumn::Trend),
            values: (0..100).map(Value::Int).collect(),
            negated: false,
        },
        Filter::In {
            col: ext_core_col(FixtureColumn::MeasuredAt),
            values: (0..100).map(|i| Value::Instant(instant(T + i))).collect(),
            negated: false,
        },
        Filter::In {
            col: ext_core_col(FixtureColumn::DeletedAt),
            values: (0..100).map(|i| Value::Instant(instant(T + i))).collect(),
            negated: false,
        },
        Filter::In {
            col: ext_col(FixtureExtColumn::ClientId),
            values: (0..65).map(|i| Value::Text(format!("c{i}"))).collect(),
            negated: false,
        },
    ]);
    assert_eq!(filter.validate().expect("filter binds"), 465);
    filter
}

#[tokio::test]
async fn k6c_limit_zero_and_over_max() {
    let fx = open_fixture().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    for limit in [0_u32, 1001] {
        let q = core_page(vec![core_sort(FixtureColumn::MeasuredAt, Dir::Asc)], limit);
        assert_eq!(q.validate(), Err(InvalidQuery::Limit));
        let err = search_page::<NoExt<FixtureTable>>(&mut conn, &q, None, DEFAULT_STATEMENT_BUDGET)
            .await
            .expect_err("limit");
        assert!(matches!(err, QueryError::Invalid(InvalidQuery::Limit)));
    }
    drop(conn);
    fx.db.close().await;
}

#[tokio::test]
async fn k6d_cursor_key_count_mismatch() {
    let fx = open_fixture().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let q = core_page(vec![core_sort(FixtureColumn::MeasuredAt, Dir::Asc)], 2);
    let after = Cursor::new(vec![], dummy_id());
    let err =
        search_page::<NoExt<FixtureTable>>(&mut conn, &q, Some(&after), DEFAULT_STATEMENT_BUDGET)
            .await
            .expect_err("cursor");
    assert!(matches!(err, QueryError::Cursor));
    drop(conn);
    fx.db.close().await;
}

#[tokio::test]
async fn k6e_cursor_type_mismatch_and_bool_int() {
    let fx = open_fixture().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");

    let instant_q = core_page(vec![core_sort(FixtureColumn::MeasuredAt, Dir::Asc)], 2);
    let text_on_instant = Cursor::new(vec![KeyValue::Text("x".into())], dummy_id());
    let err = search_page::<NoExt<FixtureTable>>(
        &mut conn,
        &instant_q,
        Some(&text_on_instant),
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect_err("text on instant");
    assert!(matches!(err, QueryError::Cursor));

    let int_q = core_page(vec![core_sort(FixtureColumn::Trend, Dir::Asc)], 2);
    let text_on_int = Cursor::new(vec![KeyValue::Text("x".into())], dummy_id());
    let err = search_page::<NoExt<FixtureTable>>(
        &mut conn,
        &int_q,
        Some(&text_on_int),
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect_err("text on integer");
    assert!(matches!(err, QueryError::Cursor));

    let null_on_not_null = Cursor::new(vec![KeyValue::Null], dummy_id());
    let err = search_page::<NoExt<FixtureTable>>(
        &mut conn,
        &instant_q,
        Some(&null_on_not_null),
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect_err("null on not null");
    assert!(matches!(err, QueryError::Cursor));

    let bool_q = core_page(vec![core_sort(FixtureColumn::IsCal, Dir::Asc)], 2);
    let int_on_bool = Cursor::new(vec![KeyValue::Int(0)], dummy_id());
    search_page::<NoExt<FixtureTable>>(
        &mut conn,
        &bool_q,
        Some(&int_on_bool),
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect("int on bool accepted");

    drop(conn);
    fx.db.close().await;
}

#[tokio::test]
async fn k7_page_rows_decode_like_search_despite_shared_names() {
    let fx = open_fixture().await;
    let mut search_q = default_ext_query(Filter::And(vec![]));
    search_q.sort = vec![ext_core_sort(FixtureColumn::MeasuredAt, Dir::Asc)];
    let searched = search_ext(&fx, &search_q).await.expect("search");
    let page_q = ext_page(search_q.sort.clone(), 1000);
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let page = search_page::<FixtureExt>(&mut conn, &page_q, None, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("page");
    drop(conn);
    assert_eq!(page.rows, searched);
    let sql = render_search_page_sql::<FixtureExt>(&page_q, None);
    assert!(sql.contains(" AS q_k0"), "{sql}");
    let select_list = sql.split(" FROM ").next().expect("select list");
    assert!(select_list.ends_with(" AS q_id"), "{sql}");
    assert_select_columns_unique::<FixtureExt>("ext_");
    fx.db.close().await;
}

const BOUNDED_SLOW_SQL: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 100000) SELECT count(*) FROM c";

async fn raw_slow(conn: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(BOUNDED_SLOW_SQL)
        .fetch_one(&mut *conn)
        .await
}

#[tokio::test]
async fn t2_search_page_zero_budget_times_out_and_handler_is_removed() {
    let fx = open_fixture().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    insert_many(&mut conn, 2_000).await;
    let q = PageQuery {
        filter: Filter::Regex {
            col: Field::Core(FixtureColumn::Device),
            pattern: {
                let mut budget = crate::query::RegexBudget::new();
                crate::query::Pattern::new("b+a", false, &mut budget).expect("pattern")
            },
        },
        visibility: Visibility::Live,
        sort: vec![core_sort(FixtureColumn::MeasuredAt, Dir::Asc)],
        limit: 10,
        residual_leading_sort: false,
    };
    let err = search_page::<NoExt<FixtureTable>>(&mut conn, &q, None, Duration::ZERO)
        .await
        .expect_err("timeout");
    assert!(matches!(err, QueryError::Timeout), "{err:?}");
    raw_slow(&mut conn)
        .await
        .expect("handler removed after timeout");
    drop(conn);
    fx.db.close().await;
}

#[tokio::test]
async fn search_page_residual_leading_sort_matches_flag_false_page_by_page() {
    let db = open_empty().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    super::fixture::install_schema(&mut conn).await;
    let source = IdSource::sequence(T as u64, 300);
    for i in 0..20 {
        insert_live(
            &mut conn,
            source.next_id(),
            T + i64::from(i),
            Some("residual"),
            Some(("er", None)),
        )
        .await;
    }
    let filter = Filter::Cmp {
        col: ext_col(FixtureExtColumn::DateStringAt),
        op: CmpOp::Gte,
        value: Value::Instant(instant(T)),
    };
    let with_flag = PageQuery {
        filter: filter.clone(),
        visibility: Visibility::Live,
        sort: vec![ext_core_sort(FixtureColumn::MeasuredAt, Dir::Desc)],
        limit: 7,
        residual_leading_sort: true,
    };
    let without_flag = PageQuery {
        residual_leading_sort: false,
        ..with_flag.clone()
    };
    let mut after_true = None;
    let mut after_false = None;
    let mut pages = 0_u32;
    loop {
        let page_true = search_page::<FixtureExt>(
            &mut conn,
            &with_flag,
            after_true.as_ref(),
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("flag true");
        let page_false = search_page::<FixtureExt>(
            &mut conn,
            &without_flag,
            after_false.as_ref(),
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("flag false");
        let ids_true: Vec<CoreId> = page_true.rows.iter().map(|(row, _)| row.id).collect();
        let ids_false: Vec<CoreId> = page_false.rows.iter().map(|(row, _)| row.id).collect();
        assert_eq!(ids_true, ids_false);
        pages = pages.saturating_add(1);
        match (page_true.next, page_false.next) {
            (Some(next_true), Some(next_false)) => {
                after_true = Some(next_true);
                after_false = Some(next_false);
            }
            (None, None) => break,
            (true_next, false_next) => {
                panic!("page continuation differed: {true_next:?} vs {false_next:?}");
            }
        }
    }
    assert!(pages >= 2, "walked {pages} pages");
    drop(conn);
    db.close().await;
}
