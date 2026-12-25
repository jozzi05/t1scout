//! Operator, sort, skip, count and visibility tests against the SQLite fixture.

use super::columns::{FixtureColumn, FixtureExtColumn};
use super::fixture::{
    T, count_core, count_ext, default_core_query, ext_col, instant, open_fixture, real,
    search_core, search_core_rows, search_ext_rows,
};
use crate::query::Field;
use crate::query::{CmpOp, Dir, Filter, Pattern, RegexBudget, SortKey, Value, Visibility};

fn cmp(col: FixtureColumn, op: CmpOp, value: Value) -> Filter<FixtureColumn> {
    Filter::Cmp { col, op, value }
}

fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

#[tokio::test]
async fn o1_kind_eq_sgv() {
    let fx = open_fixture().await;
    assert_eq!(
        search_core_rows(&fx, cmp(FixtureColumn::Kind, CmpOp::Eq, text("sgv"))).await,
        vec![1, 2]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o2_kind_ne_sgv_matches_null() {
    let fx = open_fixture().await;
    assert_eq!(
        search_core_rows(&fx, cmp(FixtureColumn::Kind, CmpOp::Ne, text("sgv"))).await,
        vec![3, 4, 5, 6]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o3_glucose_comparisons() {
    let fx = open_fixture().await;
    assert_eq!(
        search_core_rows(
            &fx,
            cmp(FixtureColumn::Glucose, CmpOp::Gt, Value::Real(real(99.0)))
        )
        .await,
        vec![1, 2, 5]
    );
    assert_eq!(
        search_core_rows(
            &fx,
            cmp(FixtureColumn::Glucose, CmpOp::Gte, Value::Real(real(99.0)))
        )
        .await,
        vec![1, 2, 3, 5]
    );
    assert_eq!(
        search_core_rows(&fx, cmp(FixtureColumn::Glucose, CmpOp::Lt, Value::Int(100))).await,
        vec![3, 6]
    );
    assert_eq!(
        search_core_rows(
            &fx,
            cmp(FixtureColumn::Glucose, CmpOp::Lte, Value::Int(100))
        )
        .await,
        vec![1, 3, 6]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o4_glucose_eq_int_100() {
    let fx = open_fixture().await;
    assert_eq!(
        search_core_rows(&fx, cmp(FixtureColumn::Glucose, CmpOp::Eq, Value::Int(100))).await,
        vec![1]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o5_trend_real_comparisons() {
    let fx = open_fixture().await;
    assert_eq!(
        search_core_rows(
            &fx,
            cmp(FixtureColumn::Trend, CmpOp::Gt, Value::Real(real(0.5)))
        )
        .await,
        vec![1, 6]
    );
    assert_eq!(
        search_core_rows(
            &fx,
            cmp(FixtureColumn::Trend, CmpOp::Lt, Value::Real(real(-0.5)))
        )
        .await,
        vec![3]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o6_measured_at_range() {
    let fx = open_fixture().await;
    let filter = Filter::And(vec![
        cmp(
            FixtureColumn::MeasuredAt,
            CmpOp::Gte,
            Value::Instant(instant(T + 2)),
        ),
        cmp(
            FixtureColumn::MeasuredAt,
            CmpOp::Lt,
            Value::Instant(instant(T + 4)),
        ),
    ]);
    assert_eq!(search_core_rows(&fx, filter).await, vec![3, 4, 5]);
    fx.db.close().await;
}

#[tokio::test]
async fn o7_is_cal_eq_and_ne() {
    let fx = open_fixture().await;
    assert_eq!(
        search_core_rows(&fx, cmp(FixtureColumn::IsCal, CmpOp::Eq, Value::Bool(true))).await,
        vec![3]
    );
    assert_eq!(
        search_core_rows(&fx, cmp(FixtureColumn::IsCal, CmpOp::Ne, Value::Bool(true))).await,
        vec![1, 2, 4, 5, 6]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o8_in_and_nin() {
    let fx = open_fixture().await;
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::In {
                col: FixtureColumn::Kind,
                values: vec![text("sgv"), text("cal")],
                negated: false,
            }
        )
        .await,
        vec![1, 2, 4]
    );
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::In {
                col: FixtureColumn::Kind,
                values: vec![],
                negated: false,
            }
        )
        .await,
        Vec::<usize>::new()
    );
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::In {
                col: FixtureColumn::Kind,
                values: vec![text("sgv"), text("cal")],
                negated: true,
            }
        )
        .await,
        vec![3, 5, 6]
    );
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::In {
                col: FixtureColumn::Kind,
                values: vec![],
                negated: true,
            }
        )
        .await,
        vec![1, 2, 3, 4, 5, 6]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o9_glucose_in_int_and_real() {
    let fx = open_fixture().await;
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::In {
                col: FixtureColumn::Glucose,
                values: vec![Value::Int(100), Value::Real(real(120.5))],
                negated: false,
            }
        )
        .await,
        vec![1, 2]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o10_regex_device() {
    let fx = open_fixture().await;
    let mut budget = RegexBudget::new();
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::Regex {
                col: FixtureColumn::Device,
                pattern: Pattern::new("Change", false, &mut budget).expect("pattern"),
            }
        )
        .await,
        vec![1]
    );
    let mut budget = RegexBudget::new();
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::Regex {
                col: FixtureColumn::Device,
                pattern: Pattern::new("change", true, &mut budget).expect("pattern"),
            }
        )
        .await,
        vec![1, 2]
    );
    let mut budget = RegexBudget::new();
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::Regex {
                col: FixtureColumn::Device,
                pattern: Pattern::new("^a", false, &mut budget).expect("pattern"),
            }
        )
        .await,
        vec![3, 4]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o11_exists_device() {
    let fx = open_fixture().await;
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::Exists {
                col: FixtureColumn::Device,
                exists: true,
            }
        )
        .await,
        vec![1, 2, 3, 4, 6]
    );
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::Exists {
                col: FixtureColumn::Device,
                exists: false,
            }
        )
        .await,
        vec![5]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o12_exists_has_parts() {
    let fx = open_fixture().await;
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::Exists {
                col: FixtureColumn::HasParts,
                exists: true,
            }
        )
        .await,
        vec![1, 3, 6]
    );
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::Exists {
                col: FixtureColumn::HasParts,
                exists: false,
            }
        )
        .await,
        vec![2, 4, 5]
    );
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::Not(Box::new(Filter::Exists {
                col: FixtureColumn::HasParts,
                exists: true,
            }))
        )
        .await,
        vec![2, 4, 5]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o13_not_and_empty_logic() {
    let fx = open_fixture().await;
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::Not(Box::new(cmp(
                FixtureColumn::Glucose,
                CmpOp::Gt,
                Value::Int(99)
            )))
        )
        .await,
        vec![3, 4, 6]
    );
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::Not(Box::new(Filter::In {
                col: FixtureColumn::Kind,
                values: vec![text("sgv")],
                negated: false,
            }))
        )
        .await,
        vec![3, 4, 5, 6]
    );
    assert_eq!(
        search_core_rows(&fx, Filter::And(vec![])).await,
        vec![1, 2, 3, 4, 5, 6]
    );
    assert_eq!(
        search_core_rows(&fx, Filter::Or(vec![])).await,
        Vec::<usize>::new()
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o14_device_byte_order_with_nul() {
    let fx = open_fixture().await;
    assert_eq!(
        search_core_rows(&fx, cmp(FixtureColumn::Device, CmpOp::Gt, text("a"))).await,
        vec![2, 4, 6]
    );
    assert_eq!(
        search_core_rows(&fx, cmp(FixtureColumn::Device, CmpOp::Lt, text("a\0b"))).await,
        vec![1, 3]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o15_sort_device_nulls() {
    let fx = open_fixture().await;
    let mut q = default_core_query(Filter::And(vec![]));
    q.sort = vec![SortKey {
        col: Field::Core(FixtureColumn::Device),
        dir: Dir::Asc,
    }];
    let rows = search_core(&fx, &q).await.expect("sort asc");
    assert_eq!(
        fx.rows_of(&rows.iter().map(|r| r.id).collect::<Vec<_>>()),
        vec![5, 1, 3, 4, 6, 2]
    );
    q.sort = vec![SortKey {
        col: Field::Core(FixtureColumn::Device),
        dir: Dir::Desc,
    }];
    let rows = search_core(&fx, &q).await.expect("sort desc");
    assert_eq!(
        fx.rows_of(&rows.iter().map(|r| r.id).collect::<Vec<_>>()),
        vec![2, 6, 4, 3, 1, 5]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o16_sort_measured_at_desc_tie_breaks_on_id() {
    let fx = open_fixture().await;
    let mut q = default_core_query(Filter::And(vec![]));
    q.sort = vec![SortKey {
        col: Field::Core(FixtureColumn::MeasuredAt),
        dir: Dir::Desc,
    }];
    let rows = search_core(&fx, &q).await.expect("sort");
    assert_eq!(
        fx.rows_of(&rows.iter().map(|r| r.id).collect::<Vec<_>>()),
        vec![6, 5, 4, 3, 2, 1]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o17_limit_and_skip() {
    let fx = open_fixture().await;
    let mut q = default_core_query(Filter::And(vec![]));
    q.limit = 2;
    q.skip = 1;
    let rows = search_core(&fx, &q).await.expect("page");
    assert_eq!(
        fx.rows_of(&rows.iter().map(|r| r.id).collect::<Vec<_>>()),
        vec![2, 3]
    );
    q.skip = u64::MAX;
    let rows = search_core(&fx, &q).await.expect("skip max");
    assert!(rows.is_empty());
    fx.db.close().await;
}

#[tokio::test]
async fn o18_or_ext_client_id_and_date_string() {
    let fx = open_fixture().await;
    let filter = Filter::Or(vec![
        Filter::Cmp {
            col: ext_col(FixtureExtColumn::ClientId),
            op: CmpOp::Eq,
            value: text("c1"),
        },
        Filter::Cmp {
            col: ext_col(FixtureExtColumn::DateStringAt),
            op: CmpOp::Eq,
            value: Value::Instant(instant(T + 2)),
        },
    ]);
    assert_eq!(search_ext_rows(&fx, filter).await, vec![1, 3]);
    fx.db.close().await;
}

#[tokio::test]
async fn o19_ext_client_id_missing_includes_row_without_ext() {
    let fx = open_fixture().await;
    assert_eq!(
        search_ext_rows(
            &fx,
            Filter::Exists {
                col: ext_col(FixtureExtColumn::ClientId),
                exists: false,
            }
        )
        .await,
        vec![2, 4, 6]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o20_nested_or_and_not() {
    let fx = open_fixture().await;
    let filter = Filter::Or(vec![
        Filter::And(vec![
            cmp(FixtureColumn::Kind, CmpOp::Eq, text("sgv")),
            cmp(FixtureColumn::Glucose, CmpOp::Gt, Value::Int(110)),
        ]),
        Filter::Not(Box::new(Filter::Exists {
            col: FixtureColumn::Device,
            exists: true,
        })),
    ]);
    assert_eq!(search_core_rows(&fx, filter).await, vec![2, 5]);
    fx.db.close().await;
}

#[tokio::test]
async fn o21_count_kind_and_all_live() {
    let fx = open_fixture().await;
    assert_eq!(
        count_core(
            &fx,
            cmp(FixtureColumn::Kind, CmpOp::Eq, text("sgv")),
            Visibility::Live
        )
        .await,
        2
    );
    assert_eq!(
        count_core(&fx, Filter::And(vec![]), Visibility::Live).await,
        6
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o22_count_ext_client_id() {
    let fx = open_fixture().await;
    assert_eq!(
        count_ext(
            &fx,
            Filter::Cmp {
                col: ext_col(FixtureExtColumn::ClientId),
                op: CmpOp::Eq,
                value: text("c1"),
            },
            Visibility::Live
        )
        .await,
        1
    );
    assert_eq!(
        count_ext(
            &fx,
            Filter::Exists {
                col: ext_col(FixtureExtColumn::ClientId),
                exists: false,
            },
            Visibility::Live
        )
        .await,
        3
    );
    fx.db.close().await;
}

#[tokio::test]
async fn o23_numeric_precision_and_i64_max_instant() {
    let fx = open_fixture().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let source = crate::id::IdSource::sequence(T as u64, 100);
    let id = source.next_id();
    let big = (1_i64 << 53) as f64;
    sqlx::query(
        "INSERT INTO fixture_items (id, modified_at, deleted_at, measured_at, kind, glucose, trend, device, is_cal)
         VALUES (?1, ?2, NULL, ?3, 'sgv', ?4, 0, 'big', 0)",
    )
    .bind(id.as_bytes().as_slice())
    .bind(T + 10)
    .bind(T + 10)
    .bind(big)
    .execute(&mut *conn)
    .await
    .expect("insert extra row");
    drop(conn);

    assert_eq!(
        search_core_rows(
            &fx,
            cmp(
                FixtureColumn::Glucose,
                CmpOp::Eq,
                Value::Int((1_i64 << 53) + 1)
            )
        )
        .await,
        Vec::<usize>::new()
    );
    assert_eq!(
        search_core_rows(
            &fx,
            cmp(FixtureColumn::Trend, CmpOp::Eq, Value::Real(real(4.0)))
        )
        .await,
        vec![1]
    );
    let q = default_core_query(cmp(
        FixtureColumn::MeasuredAt,
        CmpOp::Gt,
        Value::Instant(instant(i64::MAX)),
    ));
    let rows = search_core(&fx, &q).await.expect("i64::MAX instant");
    assert!(rows.is_empty());
    fx.db.close().await;
}

#[tokio::test]
async fn t2_visibility_live_hides_deleted_row() {
    let fx = open_fixture().await;
    let mut live = default_core_query(Filter::And(vec![]));
    live.visibility = Visibility::Live;
    let rows = search_core(&fx, &live).await.expect("live");
    assert_eq!(
        fx.rows_of(&rows.iter().map(|r| r.id).collect::<Vec<_>>()),
        vec![1, 2, 3, 4, 5, 6]
    );
    assert_eq!(
        count_core(&fx, Filter::And(vec![]), Visibility::Live).await,
        6
    );

    let mut all = default_core_query(Filter::And(vec![]));
    all.visibility = Visibility::All;
    let rows = search_core(&fx, &all).await.expect("all");
    assert_eq!(
        fx.rows_of(&rows.iter().map(|r| r.id).collect::<Vec<_>>()),
        vec![1, 2, 3, 4, 5, 6, 7]
    );
    assert_eq!(
        count_core(&fx, Filter::And(vec![]), Visibility::All).await,
        7
    );
    fx.db.close().await;
}

#[tokio::test]
async fn b17_is_live_exists_true_all_rows_false_none() {
    let fx = open_fixture().await;
    let mut q = default_core_query(Filter::Exists {
        col: FixtureColumn::IsLive,
        exists: true,
    });
    q.visibility = Visibility::All;
    let rows = search_core(&fx, &q).await.expect("exists true");
    assert_eq!(
        fx.rows_of(&rows.iter().map(|r| r.id).collect::<Vec<_>>()),
        vec![1, 2, 3, 4, 5, 6, 7]
    );

    let mut q = default_core_query(Filter::Exists {
        col: FixtureColumn::IsLive,
        exists: false,
    });
    q.visibility = Visibility::All;
    let rows = search_core(&fx, &q).await.expect("exists false");
    assert_eq!(
        fx.rows_of(&rows.iter().map(|r| r.id).collect::<Vec<_>>()),
        Vec::<usize>::new()
    );
    fx.db.close().await;
}
