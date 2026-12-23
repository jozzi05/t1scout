//! Extension join decoding and core-only `NoExt` searches.

use super::fixture::{default_core_query, default_ext_query, open_fixture, search_ext};
use crate::query::Filter;

#[tokio::test]
async fn x1_search_ext_decodes_missing_row() {
    let fx = open_fixture().await;
    let q = default_ext_query(Filter::And(vec![]));
    let rows = search_ext(&fx, &q).await.expect("search ext");
    assert_eq!(rows.len(), 6);
    for (core, ext) in &rows {
        let row = fx.rows_of(&[core.id])[0];
        if row == 6 {
            assert!(!ext.present(), "row 6 has no extension");
        } else {
            assert!(ext.present(), "row {row} has an extension");
        }
    }
    fx.db.close().await;
}

#[tokio::test]
async fn x3_search_no_ext_returns_no_row() {
    let fx = open_fixture().await;
    let q = default_core_query(Filter::And(vec![]));
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let rows = crate::query::search::<crate::query::NoExt<super::fixture::FixtureTable>>(
        &mut conn,
        &q,
        crate::query::DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect("search");
    assert_eq!(rows.len(), 6);
    for (_, ext) in &rows {
        assert_eq!(*ext, crate::query::NoRow);
    }
    drop(conn);
    fx.db.close().await;
}
