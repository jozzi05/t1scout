//! Engine statements are not persistent, so they do not grow the statement cache.

use sqlx::Connection;

use super::columns::FixtureColumn;
use super::fixture::{CoreField, default_core_query, open_fixture};
use crate::query::{CmpOp, Filter, Query, Value};

async fn settled_cache_size(conn: &mut sqlx::SqliteConnection) -> usize {
    conn.ping().await.expect("ping");
    conn.cached_statements_size()
}

fn shape(i: usize) -> Query<CoreField> {
    let filter = match i % 5 {
        0 => Filter::Cmp {
            col: FixtureColumn::Kind,
            op: CmpOp::Eq,
            value: Value::Text(format!("k{i}")),
        },
        1 => Filter::And(
            (0..=(i % 3))
                .map(|n| Filter::Exists {
                    col: FixtureColumn::Device,
                    exists: n % 2 == 0,
                })
                .collect(),
        ),
        2 => Filter::In {
            col: FixtureColumn::Kind,
            values: (0..=(i % 4))
                .map(|n| Value::Text(format!("v{n}")))
                .collect(),
            negated: i.is_multiple_of(2),
        },
        3 => Filter::Or(vec![
            Filter::Exists {
                col: FixtureColumn::Glucose,
                exists: true,
            },
            Filter::Cmp {
                col: FixtureColumn::Trend,
                op: CmpOp::Gt,
                value: Value::Int(i64::try_from(i).expect("i")),
            },
        ]),
        _ => Filter::Not(Box::new(Filter::Exists {
            col: FixtureColumn::IsCal,
            exists: i.is_multiple_of(2),
        })),
    };
    default_core_query(filter)
}

#[tokio::test]
async fn s1_engine_statements_are_not_cached() {
    let fx = open_fixture().await;
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    sqlx::query("SELECT count(*) FROM fixture_items WHERE measured_at >= ?")
        .persistent(true)
        .bind(0_i64)
        .fetch_one(&mut *conn)
        .await
        .expect("persistent");
    let cached = settled_cache_size(&mut conn).await;

    for i in 0..50 {
        let q = shape(i);
        crate::query::search::<crate::query::NoExt<super::fixture::FixtureTable>>(
            &mut conn,
            &q,
            crate::query::DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("search");
    }
    assert_eq!(settled_cache_size(&mut conn).await, cached);

    sqlx::query("SELECT count(*) FROM fixture_items WHERE measured_at >= ?")
        .persistent(true)
        .bind(0_i64)
        .fetch_one(&mut *conn)
        .await
        .expect("persistent again");
    assert_eq!(settled_cache_size(&mut conn).await, cached);
    drop(conn);
    fx.db.close().await;
}
