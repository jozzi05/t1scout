//! v3 history page that finishes a run of equal change stamps.
//!
//! Nightscout pages history by a single `srvModified` cursor. The client never sends a document
//! id, so a page that stopped at `limit` inside a run of equal stamps would skip the rest of the
//! run on the next `srvModified > last` request. This helper reads the first page with the client
//! `limit`, then keeps reading that last stamp until it changes or the collection ends.

use std::time::Duration;

use sqlx::SqliteConnection;

use super::column::Column;
use super::filter::{CmpOp, Filter, Value};
use super::page::{Cursor, KeyValue, PageQuery};
use super::table::{FieldOf, QueryExtension, RowOf};
use super::{MAX_LIMIT, QueryError, search_page};
use crate::time::EpochMillis;

/// Tail page of an equal-stamp history run: the history filter plus `modified_at = stamp`,
/// `limit = `[`MAX_LIMIT`].
pub fn history_tail_query<C: Column>(
    history: &PageQuery<C>,
    modified_at: C,
    stamp: EpochMillis,
) -> PageQuery<C> {
    PageQuery {
        filter: Filter::And(vec![
            history.filter.clone(),
            Filter::Cmp {
                col: modified_at,
                op: CmpOp::Eq,
                value: Value::Instant(stamp),
            },
        ]),
        visibility: history.visibility,
        sort: history.sort.clone(),
        limit: MAX_LIMIT,
        residual_leading_sort: history.residual_leading_sort,
    }
}

/// Reads one v3 history answer on `conn`.
///
/// Statement 1 is [`search_page`] with `history` and the client `limit`. When that page sets
/// `next`, the last returned stamp's run is finished with further [`search_page`] calls
/// ([`history_tail_query`], `after = next`, [`MAX_LIMIT`]) until `next` is `None`.
///
/// `cap` counts the whole answer. Production uses [`HISTORY_PAGE_CAP`]. `cap` must be at least
/// `history.limit` (debug-asserted); cap tests keep `limit = 1`. A tail page that would make the
/// answer longer than `cap` returns [`QueryError::HistoryRunTooLong`] without appending, so the
/// error path never buffers more than `cap + MAX_LIMIT` rows. The answer is never a truncated
/// run.
///
/// The caller holds the snapshot (one read transaction) across the loop.
pub async fn search_history<X: QueryExtension>(
    conn: &mut SqliteConnection,
    history: &PageQuery<FieldOf<X>>,
    modified_at: FieldOf<X>,
    cap: u32,
    budget: Duration,
) -> Result<Vec<RowOf<X>>, QueryError> {
    debug_assert!(
        cap >= history.limit,
        "history cap must be at least the client limit"
    );
    let first = search_page::<X>(conn, history, None, budget).await?;
    let mut rows = first.rows;
    let Some(mut next) = first.next else {
        return Ok(rows);
    };
    let stamp = stamp_from_cursor(Some(&next))?;
    let tail = history_tail_query(history, modified_at, stamp);
    loop {
        let page = search_page::<X>(conn, &tail, Some(&next), budget).await?;
        if over_cap(rows.len().saturating_add(page.rows.len()), cap) {
            return Err(QueryError::HistoryRunTooLong { stamp });
        }
        rows.extend(page.rows);
        match page.next {
            Some(cursor) => next = cursor,
            None => return Ok(rows),
        }
    }
}

fn over_cap(len: usize, cap: u32) -> bool {
    u32::try_from(len).map_or(true, |n| n > cap)
}

/// Leading cursor key of a history page. History rows always have `modified_at` (`IS NOT NULL`);
/// a missing or non-`Int` key is [`QueryError::Cursor`], never a panic.
fn stamp_from_cursor(cursor: Option<&Cursor>) -> Result<EpochMillis, QueryError> {
    match cursor.and_then(|cursor| cursor.keys().first()) {
        Some(KeyValue::Int(ms)) => Ok(EpochMillis::new(*ms)),
        _ => Err(QueryError::Cursor),
    }
}
