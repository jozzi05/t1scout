//! EXPLAIN QUERY PLAN checks that declared fixture indexes are used.

use super::columns::{FixtureColumn, FixtureExtColumn};
use super::fixture::{
    CoreField, ExtField, Fixture, FixtureExt, FixtureTable, T, default_core_query,
    default_ext_query, ext_col, ext_core_col, insert_many, instant, open_fixture,
};
use crate::query::sql::explain_search;
use crate::query::{CmpOp, Dir, Field, Filter, NoExt, Query, SortKey, Value, Visibility};

async fn plan_core(fx: &super::fixture::Fixture, q: &Query<CoreField>) -> String {
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let text = explain_search::<NoExt<FixtureTable>>(&mut conn, q).await;
    drop(conn);
    text
}

async fn plan_ext(fx: &super::fixture::Fixture, q: &Query<ExtField>) -> String {
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let text = explain_search::<FixtureExt>(&mut conn, q).await;
    drop(conn);
    text
}

fn live_core(filter: Filter<FixtureColumn>, sort: Vec<SortKey<CoreField>>) -> Query<CoreField> {
    let mut q = default_core_query(filter);
    q.visibility = Visibility::Live;
    q.sort = sort;
    q
}

const PLAN_ROWS: usize = 1_500;

async fn populate_and_analyze(fx: &Fixture) {
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    insert_many(&mut conn, PLAN_ROWS).await;
    sqlx::query("ANALYZE")
        .execute(&mut *conn)
        .await
        .expect("ANALYZE");
    drop(conn);
}

fn e1_query() -> Query<CoreField> {
    live_core(
        Filter::And(vec![
            Filter::Cmp {
                col: FixtureColumn::MeasuredAt,
                op: CmpOp::Gte,
                value: Value::Instant(instant(T)),
            },
            Filter::Cmp {
                col: FixtureColumn::MeasuredAt,
                op: CmpOp::Lt,
                value: Value::Instant(instant(T + 10)),
            },
        ]),
        vec![SortKey {
            col: Field::Core(FixtureColumn::MeasuredAt),
            dir: Dir::Desc,
        }],
    )
}

fn e2_query() -> Query<CoreField> {
    live_core(
        Filter::And(vec![
            Filter::Cmp {
                col: FixtureColumn::Kind,
                op: CmpOp::Eq,
                value: Value::Text("sgv".into()),
            },
            Filter::Cmp {
                col: FixtureColumn::MeasuredAt,
                op: CmpOp::Gt,
                value: Value::Instant(instant(T)),
            },
        ]),
        vec![SortKey {
            col: Field::Core(FixtureColumn::MeasuredAt),
            dir: Dir::Desc,
        }],
    )
}

fn e6_query() -> Query<ExtField> {
    let mut q = default_ext_query(Filter::Cmp {
        col: ext_core_col(FixtureColumn::MeasuredAt),
        op: CmpOp::Gt,
        value: Value::Instant(instant(T)),
    });
    q.sort = vec![
        SortKey {
            col: Field::Core(FixtureColumn::MeasuredAt),
            dir: Dir::Desc,
        },
        SortKey {
            col: Field::Ext(FixtureExtColumn::ExtId),
            dir: Dir::Desc,
        },
        SortKey {
            col: Field::Ext(FixtureExtColumn::DateStringAt),
            dir: Dir::Desc,
        },
    ];
    q
}

fn assert_e1_plan(plan: &str) {
    assert!(
        plan.contains("SEARCH i USING INDEX fixture_items_measured_at"),
        "{plan}"
    );
    assert!(!plan.contains("TEMP B-TREE"), "{plan}");
}

fn assert_e2_plan(plan: &str) {
    assert!(
        plan.contains("USING INDEX fixture_items_kind_measured_at (kind=? AND measured_at>?)"),
        "{plan}"
    );
    assert!(!plan.contains("TEMP B-TREE"), "{plan}");
}

fn assert_e6_plan(plan: &str) {
    assert!(
        plan.contains("SEARCH i USING INDEX fixture_items_measured_at"),
        "{plan}"
    );
    assert!(plan.contains("USE TEMP B-TREE FOR LAST"), "{plan}");
    assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
    assert!(!plan.contains("SCAN i"), "{plan}");
}

#[tokio::test]
async fn e1_measured_at_range_uses_measured_at_index() {
    let fx = open_fixture().await;
    let plan = plan_core(&fx, &e1_query()).await;
    assert_e1_plan(&plan);
    fx.db.close().await;
}

#[tokio::test]
async fn e1_measured_at_range_uses_measured_at_index_after_analyze() {
    let fx = open_fixture().await;
    populate_and_analyze(&fx).await;
    let plan = plan_core(&fx, &e1_query()).await;
    assert_e1_plan(&plan);
    fx.db.close().await;
}

#[tokio::test]
async fn e2_kind_and_measured_at_uses_composite_index() {
    let fx = open_fixture().await;
    let plan = plan_core(&fx, &e2_query()).await;
    assert_e2_plan(&plan);
    fx.db.close().await;
}

#[tokio::test]
async fn e2_kind_and_measured_at_uses_composite_index_after_analyze() {
    let fx = open_fixture().await;
    populate_and_analyze(&fx).await;
    let plan = plan_core(&fx, &e2_query()).await;
    assert_e2_plan(&plan);
    fx.db.close().await;
}

#[tokio::test]
async fn e3_kind_in_and_measured_at_gte() {
    let fx = open_fixture().await;
    let q = live_core(
        Filter::And(vec![
            Filter::In {
                col: FixtureColumn::Kind,
                values: vec![Value::Text("sgv".into()), Value::Text("mbg".into())],
                negated: false,
            },
            Filter::Cmp {
                col: FixtureColumn::MeasuredAt,
                op: CmpOp::Gte,
                value: Value::Instant(instant(T)),
            },
        ]),
        vec![SortKey {
            col: Field::Core(FixtureColumn::MeasuredAt),
            dir: Dir::Asc,
        }],
    );
    let plan = plan_core(&fx, &q).await;
    assert!(plan.contains("fixture_items_kind_measured_at"), "{plan}");
    fx.db.close().await;
}

#[tokio::test]
async fn e4_ext_client_id_eq_uses_partial_index() {
    let fx = open_fixture().await;
    let q = default_ext_query(Filter::Cmp {
        col: ext_col(FixtureExtColumn::ClientId),
        op: CmpOp::Eq,
        value: Value::Text("c1".into()),
    });
    let plan = plan_ext(&fx, &q).await;
    assert!(
        plan.contains("SEARCH x USING INDEX fixture_ext_client_id"),
        "{plan}"
    );
    assert!(
        plan.contains("USING INDEX sqlite_autoindex_fixture_items_1")
            || plan.contains("i.id=?")
            || plan.contains("USING PRIMARY KEY")
            || plan.contains("SEARCH i"),
        "{plan}"
    );
    fx.db.close().await;
}

#[tokio::test]
async fn e5_or_ext_columns_uses_multi_index_or() {
    let fx = open_fixture().await;
    let q = default_ext_query(Filter::Or(vec![
        Filter::Cmp {
            col: ext_col(FixtureExtColumn::ClientId),
            op: CmpOp::Eq,
            value: Value::Text("c1".into()),
        },
        Filter::Cmp {
            col: ext_col(FixtureExtColumn::DateStringAt),
            op: CmpOp::Eq,
            value: Value::Instant(instant(T + 2)),
        },
    ]));
    let plan = plan_ext(&fx, &q).await;
    assert!(plan.contains("MULTI-INDEX OR"), "{plan}");
    assert!(plan.contains("fixture_ext_client_id"), "{plan}");
    assert!(plan.contains("fixture_ext_date_string"), "{plan}");
    fx.db.close().await;
}

#[tokio::test]
async fn e6_v3_hot_shape_uses_measured_at_and_last_term_sort() {
    let fx = open_fixture().await;
    let plan = plan_ext(&fx, &e6_query()).await;
    assert_e6_plan(&plan);
    fx.db.close().await;
}

#[tokio::test]
async fn e6_v3_hot_shape_uses_measured_at_and_last_term_sort_after_analyze() {
    let fx = open_fixture().await;
    populate_and_analyze(&fx).await;
    let plan = plan_ext(&fx, &e6_query()).await;
    assert_e6_plan(&plan);
    fx.db.close().await;
}

#[tokio::test]
async fn e7_core_or_ext_or_scans_core_and_pk_looks_up_ext() {
    let fx = open_fixture().await;
    let q = default_ext_query(Filter::Or(vec![
        Filter::Cmp {
            col: ext_core_col(FixtureColumn::Kind),
            op: CmpOp::Eq,
            value: Value::Text("sgv".into()),
        },
        Filter::Cmp {
            col: ext_col(FixtureExtColumn::ClientId),
            op: CmpOp::Eq,
            value: Value::Text("c1".into()),
        },
    ]));
    let plan = plan_ext(&fx, &q).await;
    assert!(plan.contains("SCAN i"), "{plan}");
    assert!(
        plan.contains("SEARCH x") || plan.contains("sqlite_autoindex_fixture_ext_1"),
        "{plan}"
    );
    fx.db.close().await;
}
