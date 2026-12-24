//! Validation runs before any SQL: invalid queries never touch missing tables.

use super::columns::FixtureColumn;
use super::fixture::{FixtureTable, default_core_query, open_empty};
use crate::query::{
    CmpOp, DEFAULT_STATEMENT_BUDGET, Filter, InvalidQuery, NoExt, Pattern, QueryError, RegexBudget,
    Value, search,
};

#[tokio::test]
async fn v10_validation_precedes_sql() {
    let db = open_empty().await;
    let mut conn = db.pool.acquire().await.expect("acquire");

    let mut budget = RegexBudget::new();
    assert_eq!(
        Pattern::new("(", false, &mut budget),
        Err(InvalidQuery::Pattern)
    );

    let flood = Filter::Or((0..129).map(|_| Filter::And(vec![])).collect());
    let q = default_core_query(flood);
    let err = search::<NoExt<FixtureTable>>(&mut conn, &q, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect_err("node flood");
    assert!(matches!(
        err,
        QueryError::Invalid(InvalidQuery::TooManyNodes)
    ));

    let q = default_core_query(Filter::Cmp {
        col: FixtureColumn::Kind,
        op: CmpOp::Eq,
        value: Value::Text("sgv".into()),
    });
    let err = search::<NoExt<FixtureTable>>(&mut conn, &q, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect_err("missing table");
    assert!(matches!(err, QueryError::Db(_)));

    drop(conn);
    db.close().await;
}
