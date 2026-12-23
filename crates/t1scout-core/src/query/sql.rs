//! SQL rendering and the per-statement progress-handler deadline.
//!
//! Every SQL fragment is a `'static` identifier or literal pushed through [`push_static`]; every
//! value is bound. Engine statements are not persistent, so client filter shapes cannot churn the
//! connection's statement cache.

use std::time::{Duration, Instant};

use sqlx::sqlite::SqliteRow;
use sqlx::{FromRow, QueryBuilder, Sqlite, SqliteConnection};

use super::column::{Column, Shape};
use super::filter::{CmpOp, Dir, Filter, Query, Value, Visibility};
use super::table::{FieldOf, QueryExtension, RowOf, Table};
use super::{QueryError, SQLITE_INTERRUPT};

/// How often SQLite invokes the progress handler, in virtual-machine opcodes.
const PROGRESS_STEP_OPS: i32 = 1_000;

/// Pushes a fixed SQL fragment. Callers pass only `'static` identifiers and literals.
fn push_static(b: &mut QueryBuilder<Sqlite>, s: &'static str) {
    b.push(s);
}

fn bind_value(b: &mut QueryBuilder<Sqlite>, value: &Value) {
    match value {
        Value::Int(v) => {
            b.push_bind(*v);
        }
        Value::Real(v) => {
            b.push_bind(v.get());
        }
        Value::Instant(v) => {
            b.push_bind(v.get());
        }
        Value::Text(v) => {
            b.push_bind(v.as_str());
        }
        Value::Bool(v) => {
            b.push_bind(i64::from(*v));
        }
    }
}

fn push_cmp_op(b: &mut QueryBuilder<Sqlite>, op: CmpOp) {
    match op {
        CmpOp::Eq => push_static(b, " = "),
        CmpOp::Ne => push_static(b, " IS NOT "),
        CmpOp::Gt => push_static(b, " > "),
        CmpOp::Gte => push_static(b, " >= "),
        CmpOp::Lt => push_static(b, " < "),
        CmpOp::Lte => push_static(b, " <= "),
    }
}

fn render_filter<C: Column>(b: &mut QueryBuilder<Sqlite>, filter: &Filter<C>) {
    match filter {
        Filter::Cmp { col, op, value } => {
            let sql = col.def().sql;
            push_static(b, "(");
            push_static(b, sql);
            push_cmp_op(b, *op);
            bind_value(b, value);
            push_static(b, ")");
        }
        Filter::In {
            col,
            values,
            negated,
        } => {
            if values.is_empty() {
                if *negated {
                    push_static(b, "1");
                } else {
                    push_static(b, "0");
                }
                return;
            }
            let sql = col.def().sql;
            push_static(b, "(");
            if *negated {
                push_static(b, sql);
                push_static(b, " IS NULL OR ");
                push_static(b, sql);
                push_static(b, " NOT IN (");
            } else {
                push_static(b, sql);
                push_static(b, " IN (");
            }
            for (i, value) in values.iter().enumerate() {
                if i > 0 {
                    push_static(b, ", ");
                }
                bind_value(b, value);
            }
            push_static(b, "))");
        }
        Filter::Regex { col, pattern } => {
            push_static(b, "(");
            push_static(b, col.def().sql);
            push_static(b, " REGEXP ");
            b.push_bind(pattern.as_str());
            push_static(b, ")");
        }
        Filter::Exists { col, exists } => {
            let def = col.def();
            match (def.shape, *exists) {
                (Shape::Plain, true) => {
                    push_static(b, "(");
                    push_static(b, def.sql);
                    push_static(b, " IS NOT NULL)");
                }
                (Shape::Plain, false) => {
                    push_static(b, "(");
                    push_static(b, def.sql);
                    push_static(b, " IS NULL)");
                }
                (Shape::Presence, true) => {
                    push_static(b, "(");
                    push_static(b, def.sql);
                    push_static(b, ")");
                }
                (Shape::Presence, false) => {
                    push_static(b, "(NOT ");
                    push_static(b, def.sql);
                    push_static(b, ")");
                }
            }
        }
        Filter::Not(inner) => {
            push_static(b, "((");
            render_filter(b, inner);
            push_static(b, ") IS NOT 1)");
        }
        Filter::And(children) => {
            if children.is_empty() {
                push_static(b, "1");
                return;
            }
            push_static(b, "(");
            for (i, child) in children.iter().enumerate() {
                if i > 0 {
                    push_static(b, " AND ");
                }
                render_filter(b, child);
            }
            push_static(b, ")");
        }
        Filter::Or(children) => {
            if children.is_empty() {
                push_static(b, "0");
                return;
            }
            push_static(b, "(");
            for (i, child) in children.iter().enumerate() {
                if i > 0 {
                    push_static(b, " OR ");
                }
                render_filter(b, child);
            }
            push_static(b, ")");
        }
    }
}

fn render_where<C: Column>(
    b: &mut QueryBuilder<Sqlite>,
    deleted_at: &'static str,
    filter: &Filter<C>,
    visibility: Visibility,
) {
    push_static(b, " WHERE ");
    if visibility == Visibility::Live {
        push_static(b, "(");
        push_static(b, deleted_at);
        push_static(b, " IS NULL) AND (");
        render_filter(b, filter);
        push_static(b, ")");
    } else {
        render_filter(b, filter);
    }
}

fn render_from<X: QueryExtension>(b: &mut QueryBuilder<Sqlite>) {
    type T<X> = <X as QueryExtension>::Base;
    push_static(b, " FROM ");
    push_static(b, T::<X>::FROM);
    if let Some(join) = X::JOIN {
        push_static(b, " LEFT JOIN ");
        push_static(b, join.table);
        push_static(b, " ");
        push_static(b, join.alias);
        push_static(b, " ON ");
        push_static(b, join.alias);
        push_static(b, ".");
        push_static(b, join.key);
        push_static(b, " = ");
        push_static(b, T::<X>::ID);
    }
}

fn render_order<X: QueryExtension>(b: &mut QueryBuilder<Sqlite>, q: &Query<FieldOf<X>>) {
    type T<X> = <X as QueryExtension>::Base;
    push_static(b, " ORDER BY ");
    let id_dir = q.sort.last().map(|k| k.dir).unwrap_or(Dir::Asc);
    for key in &q.sort {
        push_static(b, key.col.def().sql);
        match key.dir {
            Dir::Asc => push_static(b, " ASC, "),
            Dir::Desc => push_static(b, " DESC, "),
        }
    }
    push_static(b, T::<X>::ID);
    match id_dir {
        Dir::Asc => push_static(b, " ASC"),
        Dir::Desc => push_static(b, " DESC"),
    }
}

pub(super) fn render_select<X: QueryExtension>(q: &Query<FieldOf<X>>) -> QueryBuilder<Sqlite> {
    render_select_prefixed::<X>("", q)
}

fn render_select_prefixed<X: QueryExtension>(
    prefix: &'static str,
    q: &Query<FieldOf<X>>,
) -> QueryBuilder<Sqlite> {
    type T<X> = <X as QueryExtension>::Base;
    let mut b = QueryBuilder::<Sqlite>::new(prefix);
    push_static(&mut b, "SELECT ");
    push_static(&mut b, T::<X>::select());
    push_static(&mut b, X::select());
    render_from::<X>(&mut b);
    render_where(&mut b, T::<X>::DELETED_AT, &q.filter, q.visibility);
    render_order::<X>(&mut b, q);
    push_static(&mut b, " LIMIT ");
    b.push_bind(i64::from(q.limit));
    push_static(&mut b, " OFFSET ");
    let skip = i64::try_from(q.skip).unwrap_or(i64::MAX);
    b.push_bind(skip);
    b
}

pub(super) fn render_count<X: QueryExtension>(
    filter: &Filter<FieldOf<X>>,
    visibility: Visibility,
) -> QueryBuilder<Sqlite> {
    type T<X> = <X as QueryExtension>::Base;
    let mut b = QueryBuilder::<Sqlite>::new("");
    push_static(&mut b, "SELECT count(*)");
    render_from::<X>(&mut b);
    render_where(&mut b, T::<X>::DELETED_AT, filter, visibility);
    b
}

fn count_leaves<C>(filter: &Filter<C>) -> usize {
    let mut stack = vec![filter];
    let mut leaves = 0usize;
    while let Some(node) = stack.pop() {
        match node {
            Filter::Cmp { .. }
            | Filter::In { .. }
            | Filter::Regex { .. }
            | Filter::Exists { .. } => {
                leaves = leaves.saturating_add(1);
            }
            Filter::Not(inner) => stack.push(inner),
            Filter::And(children) | Filter::Or(children) => stack.extend(children.iter()),
        }
    }
    leaves
}

fn map_sql_error(
    err: sqlx::Error,
    table: &'static str,
    leaves: usize,
    start: Instant,
) -> QueryError {
    if let sqlx::Error::Database(db) = &err
        && db.code().as_deref() == Some(SQLITE_INTERRUPT)
    {
        let elapsed_ms = start.elapsed().as_millis();
        tracing::warn!(table, leaves, elapsed_ms, "query timed out");
        return QueryError::Timeout;
    }
    QueryError::Db(err)
}

/// Installs a progress-handler deadline. The handle is dropped before the caller awaits SQL.
///
/// The handler is removed after every call so a later statement on the same non-pooled
/// connection is not interrupted. A dropped future skips that removal, so the pool's
/// `after_release` also clears the handler before the connection is reused.
///
/// When `start + budget` overflows `Instant` (for example `Duration::MAX`), no handler is
/// installed and the statement runs without a deadline.
pub(super) async fn install_deadline(
    conn: &mut SqliteConnection,
    budget: Duration,
) -> Result<Instant, QueryError> {
    let start = Instant::now();
    if let Some(deadline) = start.checked_add(budget) {
        let mut handle = conn.lock_handle().await.map_err(QueryError::Db)?;
        handle.set_progress_handler(PROGRESS_STEP_OPS, move || Instant::now() < deadline);
    }
    Ok(start)
}

async fn clear_deadline(conn: &mut SqliteConnection) -> Result<(), sqlx::Error> {
    let mut handle = conn.lock_handle().await?;
    handle.remove_progress_handler();
    Ok(())
}

pub(super) async fn finish_deadline<T>(
    conn: &mut SqliteConnection,
    result: Result<T, sqlx::Error>,
    table: &'static str,
    leaves: usize,
    start: Instant,
) -> Result<T, QueryError> {
    let removed = clear_deadline(conn).await;
    match result {
        Ok(value) => {
            removed.map_err(QueryError::Db)?;
            Ok(value)
        }
        Err(err) => {
            if let Err(remove_err) = removed {
                tracing::debug!(
                    error = %remove_err,
                    "failed to remove statement progress handler"
                );
            }
            Err(map_sql_error(err, table, leaves, start))
        }
    }
}

pub(super) async fn search_rows<X: QueryExtension>(
    conn: &mut SqliteConnection,
    q: &Query<FieldOf<X>>,
    budget: Duration,
) -> Result<Vec<RowOf<X>>, QueryError> {
    q.validate()?;
    type T<X> = <X as QueryExtension>::Base;
    let leaves = count_leaves(&q.filter);
    let mut builder = render_select::<X>(q);
    let start = install_deadline(conn, budget).await?;
    let result = async {
        let rows: Vec<SqliteRow> = builder
            .build()
            .persistent(false)
            .fetch_all(&mut *conn)
            .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let core = <T<X> as Table>::Row::from_row(row)?;
            let ext = <X as QueryExtension>::Row::from_row(row)?;
            out.push((core, ext));
        }
        Ok(out)
    }
    .await;
    finish_deadline(conn, result, T::<X>::TABLE, leaves, start).await
}

pub(super) async fn count_rows<X: QueryExtension>(
    conn: &mut SqliteConnection,
    filter: &Filter<FieldOf<X>>,
    visibility: Visibility,
    budget: Duration,
) -> Result<u64, QueryError> {
    filter.validate()?;
    type T<X> = <X as QueryExtension>::Base;
    let leaves = count_leaves(filter);
    let mut builder = render_count::<X>(filter, visibility);
    let start = install_deadline(conn, budget).await?;
    let result: Result<i64, sqlx::Error> = builder
        .build_query_scalar()
        .persistent(false)
        .fetch_one(&mut *conn)
        .await;
    let n = finish_deadline(conn, result, T::<X>::TABLE, leaves, start).await?;
    u64::try_from(n).map_err(|err| QueryError::Db(sqlx::Error::Decode(Box::new(err))))
}

#[cfg(test)]
pub(super) async fn explain_search<X: QueryExtension>(
    conn: &mut SqliteConnection,
    q: &Query<FieldOf<X>>,
) -> String {
    q.validate().expect("explain query validates");
    let mut builder = render_select_prefixed::<X>("EXPLAIN QUERY PLAN ", q);
    let rows: Vec<SqliteRow> = builder
        .build()
        .persistent(false)
        .fetch_all(&mut *conn)
        .await
        .expect("EXPLAIN QUERY PLAN");
    let details: Vec<String> = rows
        .iter()
        .map(|row| sqlx::Row::get(row, "detail"))
        .collect();
    details.join("\n")
}
