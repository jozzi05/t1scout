//! SQL rendering and the per-statement progress-handler deadline.
//!
//! Every SQL fragment is a `'static` identifier or literal pushed through [`push_static`]; every
//! value is bound. Engine statements are not persistent, so client filter shapes cannot churn the
//! connection's statement cache.

use std::time::{Duration, Instant};

use sqlx::sqlite::SqliteRow;
use sqlx::{FromRow, QueryBuilder, Row, Sqlite, SqliteConnection};

use super::column::{Column, ColumnDef, Shape, ValueType};
use super::filter::{CmpOp, Dir, Filter, Query, SortKey, Value, Visibility};
use super::page::{Cursor, KeyValue, Page, PageQuery};
use super::table::{FieldOf, QueryExtension, RowOf, Table};
use super::{MAX_SORT_KEYS, QueryError, SQLITE_INTERRUPT, validate_delete};
use crate::change_feed::{ChangeEvent, Op};
use crate::db::WriteTx;
use crate::id::CoreId;
use crate::time::EpochMillis;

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

fn render_order<C: Column>(b: &mut QueryBuilder<Sqlite>, sort: &[SortKey<C>], id: &'static str) {
    push_static(b, " ORDER BY ");
    let id_dir = sort.last().map(|k| k.dir).unwrap_or(Dir::Asc);
    for key in sort {
        push_static(b, key.col.def().sql);
        match key.dir {
            Dir::Asc => push_static(b, " ASC, "),
            Dir::Desc => push_static(b, " DESC, "),
        }
    }
    push_static(b, id);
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
    render_order(&mut b, &q.sort, T::<X>::ID);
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
    render_count_prefixed::<X>("", filter, visibility)
}

fn render_count_prefixed<X: QueryExtension>(
    prefix: &'static str,
    filter: &Filter<FieldOf<X>>,
    visibility: Visibility,
) -> QueryBuilder<Sqlite> {
    type T<X> = <X as QueryExtension>::Base;
    let mut b = QueryBuilder::<Sqlite>::new(prefix);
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
        // Decode each row as it arrives so the raw `SqliteRow` is dropped before the next
        // row is read. `fetch_all` of raw rows would hold the page twice.
        builder
            .build()
            .persistent(false)
            .try_map(|row| {
                let core = <T<X> as Table>::Row::from_row(&row)?;
                let ext = <X as QueryExtension>::Row::from_row(&row)?;
                Ok((core, ext))
            })
            .fetch_all(&mut *conn)
            .await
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

/// Output aliases for appended cursor columns. Length is [`MAX_SORT_KEYS`], so `q_k0`…`q_k7`
/// cover every sort; `q_id` is the trailing core id.
const CURSOR_KEY_ALIASES: [&str; MAX_SORT_KEYS] = [
    "q_k0", "q_k1", "q_k2", "q_k3", "q_k4", "q_k5", "q_k6", "q_k7",
];
const _: () = assert!(
    CURSOR_KEY_ALIASES.len() == MAX_SORT_KEYS,
    "cursor key aliases must cover MAX_SORT_KEYS"
);

fn decode_error(reason: &'static str) -> sqlx::Error {
    sqlx::Error::Decode(reason.into())
}

fn cursor_key_alias(i: usize) -> Result<&'static str, sqlx::Error> {
    CURSOR_KEY_ALIASES
        .get(i)
        .copied()
        .ok_or_else(|| decode_error("sort key index exceeds cursor alias table"))
}

fn cursor_mismatch(
    table: &'static str,
    sort_len: usize,
    cursor_len: usize,
    reason: &'static str,
    key_index: Option<usize>,
) -> QueryError {
    match key_index {
        Some(key_index) => {
            tracing::error!(
                sort_len,
                cursor_len,
                table,
                reason,
                key_index,
                "cursor does not match the page query"
            );
        }
        None => {
            tracing::error!(
                sort_len,
                cursor_len,
                table,
                reason,
                "cursor does not match the page query"
            );
        }
    }
    QueryError::Cursor
}

fn key_matches(def: ColumnDef, cell: &KeyValue) -> bool {
    match (def.ty, cell) {
        (_, KeyValue::Null) => def.nullable,
        (ValueType::Integer | ValueType::Instant | ValueType::Bool, KeyValue::Int(_)) => true,
        (ValueType::Real, KeyValue::Real(v)) => v.is_finite(),
        (ValueType::Text, KeyValue::Text(_)) => true,
        _ => false,
    }
}

fn check_cursor<C: Column>(
    sort: &[SortKey<C>],
    after: &Cursor,
    table: &'static str,
) -> Result<(), QueryError> {
    if after.keys().len() != sort.len() {
        return Err(cursor_mismatch(
            table,
            sort.len(),
            after.keys().len(),
            "count",
            None,
        ));
    }
    for (i, (key, cell)) in sort.iter().zip(after.keys()).enumerate() {
        if !key_matches(key.col.def(), cell) {
            return Err(cursor_mismatch(
                table,
                sort.len(),
                after.keys().len(),
                "type",
                Some(i),
            ));
        }
    }
    Ok(())
}

fn bind_key_value(b: &mut QueryBuilder<Sqlite>, value: &KeyValue) {
    match value {
        KeyValue::Null => {}
        KeyValue::Int(v) => {
            b.push_bind(*v);
        }
        KeyValue::Real(v) => {
            b.push_bind(*v);
        }
        KeyValue::Text(v) => {
            b.push_bind(v.as_str());
        }
    }
}

fn bind_id(b: &mut QueryBuilder<Sqlite>, id: CoreId) {
    b.push_bind(id.as_bytes().to_vec());
}

fn id_dir<C>(sort: &[SortKey<C>]) -> Dir {
    sort.last().map(|k| k.dir).unwrap_or(Dir::Asc)
}

fn leading_not_null<C: Column>(sort: &[SortKey<C>]) -> bool {
    sort.first().map(|k| !k.col.def().nullable).unwrap_or(true)
}

fn render_cursor_select<X: QueryExtension>(
    b: &mut QueryBuilder<Sqlite>,
    sort: &[SortKey<FieldOf<X>>],
) -> Result<(), sqlx::Error> {
    type T<X> = <X as QueryExtension>::Base;
    push_static(b, "SELECT ");
    push_static(b, T::<X>::select());
    push_static(b, X::select());
    for (i, key) in sort.iter().enumerate() {
        push_static(b, ", ");
        push_static(b, key.col.def().sql);
        push_static(b, " AS ");
        push_static(b, cursor_key_alias(i)?);
    }
    push_static(b, ", ");
    push_static(b, T::<X>::ID);
    push_static(b, " AS q_id");
    Ok(())
}

fn push_col(b: &mut QueryBuilder<Sqlite>, sql: &'static str, residual: bool) {
    if residual {
        push_static(b, "+");
    }
    push_static(b, sql);
}

fn render_eq_cell(
    b: &mut QueryBuilder<Sqlite>,
    sql: &'static str,
    cell: &KeyValue,
    residual: bool,
) {
    push_col(b, sql, residual);
    match cell {
        KeyValue::Null => push_static(b, " IS NULL"),
        _ => {
            push_static(b, " = ");
            bind_key_value(b, cell);
        }
    }
}

fn after_omitted(dir: Dir, cell: &KeyValue) -> bool {
    matches!((dir, cell), (Dir::Desc, KeyValue::Null))
}

fn render_after_cell(
    b: &mut QueryBuilder<Sqlite>,
    sql: &'static str,
    dir: Dir,
    cell: &KeyValue,
    residual: bool,
) {
    match (dir, cell) {
        (Dir::Desc, KeyValue::Null) => {}
        (Dir::Asc, KeyValue::Null) => {
            push_col(b, sql, residual);
            push_static(b, " IS NOT NULL");
        }
        (Dir::Asc, _) => {
            push_col(b, sql, residual);
            push_static(b, " > ");
            bind_key_value(b, cell);
        }
        (Dir::Desc, _) => {
            push_static(b, "(");
            push_col(b, sql, residual);
            push_static(b, " < ");
            bind_key_value(b, cell);
            push_static(b, " OR ");
            push_col(b, sql, residual);
            push_static(b, " IS NULL)");
        }
    }
}

fn render_after_id(b: &mut QueryBuilder<Sqlite>, sql: &'static str, dir: Dir, id: CoreId) {
    push_static(b, sql);
    match dir {
        Dir::Asc => push_static(b, " > "),
        Dir::Desc => push_static(b, " < "),
    }
    bind_id(b, id);
}

fn render_range_prefix<X: QueryExtension>(
    b: &mut QueryBuilder<Sqlite>,
    sort: &[SortKey<FieldOf<X>>],
    after: &Cursor,
    residual: bool,
) {
    type T<X> = <X as QueryExtension>::Base;
    if sort.is_empty() {
        push_static(b, T::<X>::ID);
        push_static(b, " >= ");
        bind_id(b, after.id());
        return;
    }
    let Some(first) = sort.first() else {
        return;
    };
    let Some(cell) = after.keys().first() else {
        return;
    };
    push_col(b, first.col.def().sql, residual);
    match first.dir {
        Dir::Asc => push_static(b, " >= "),
        Dir::Desc => push_static(b, " <= "),
    }
    bind_key_value(b, cell);
}

fn render_keyset<X: QueryExtension>(
    b: &mut QueryBuilder<Sqlite>,
    sort: &[SortKey<FieldOf<X>>],
    after: &Cursor,
    residual_leading: bool,
) {
    type T<X> = <X as QueryExtension>::Base;
    let n = sort.len();
    let mut wrote = false;
    push_static(b, "(");
    for j in 0..=n {
        let omitted = if j < n {
            match (sort.get(j), after.keys().get(j)) {
                (Some(key), Some(cell)) => after_omitted(key.dir, cell),
                _ => false,
            }
        } else {
            false
        };
        if omitted {
            continue;
        }
        if wrote {
            push_static(b, " OR ");
        }
        wrote = true;
        push_static(b, "(");
        for i in 0..j {
            if i > 0 {
                push_static(b, " AND ");
            }
            if let (Some(key), Some(cell)) = (sort.get(i), after.keys().get(i)) {
                render_eq_cell(b, key.col.def().sql, cell, residual_leading && i == 0);
            }
        }
        if j > 0 {
            push_static(b, " AND ");
        }
        if j < n {
            if let (Some(key), Some(cell)) = (sort.get(j), after.keys().get(j)) {
                render_after_cell(
                    b,
                    key.col.def().sql,
                    key.dir,
                    cell,
                    residual_leading && j == 0,
                );
            }
        } else {
            render_after_id(b, T::<X>::ID, id_dir(sort), after.id());
        }
        push_static(b, ")");
    }
    if !wrote {
        // Id is never NULL, so the final disjunct always renders. Keep SQL valid if that changes.
        push_static(b, "0");
    }
    push_static(b, ")");
}

fn render_search_page<X: QueryExtension>(
    prefix: &'static str,
    q: &PageQuery<FieldOf<X>>,
    after: Option<&Cursor>,
) -> Result<QueryBuilder<Sqlite>, sqlx::Error> {
    type T<X> = <X as QueryExtension>::Base;
    let mut b = QueryBuilder::<Sqlite>::new(prefix);
    render_cursor_select::<X>(&mut b, &q.sort)?;
    render_from::<X>(&mut b);
    render_where(&mut b, T::<X>::DELETED_AT, &q.filter, q.visibility);
    if let Some(cursor) = after {
        let residual = q.residual_leading_sort;
        if leading_not_null(&q.sort) {
            push_static(&mut b, " AND (");
            render_range_prefix::<X>(&mut b, &q.sort, cursor, residual);
            push_static(&mut b, ")");
        }
        push_static(&mut b, " AND ");
        render_keyset::<X>(&mut b, &q.sort, cursor, residual);
    }
    render_order(&mut b, &q.sort, T::<X>::ID);
    push_static(&mut b, " LIMIT ");
    b.push_bind(i64::from(q.limit).saturating_add(1));
    Ok(b)
}

#[cfg(test)]
pub(super) fn render_search_page_sql<X: QueryExtension>(
    q: &PageQuery<FieldOf<X>>,
    after: Option<&Cursor>,
) -> String {
    render_search_page::<X>("", q, after)
        .expect("page SQL renders")
        .sql()
        .as_str()
        .to_owned()
}

fn decode_key_cell(row: &SqliteRow, index: usize, def: ColumnDef) -> Result<KeyValue, sqlx::Error> {
    match def.ty {
        ValueType::Integer | ValueType::Instant | ValueType::Bool => {
            let value: Option<i64> = row.try_get(index)?;
            Ok(match value {
                None => KeyValue::Null,
                Some(v) => KeyValue::Int(v),
            })
        }
        ValueType::Real => {
            let value: Option<f64> = row.try_get(index)?;
            match value {
                None => Ok(KeyValue::Null),
                Some(v) if v.is_finite() => Ok(KeyValue::Real(v)),
                Some(_) => Err(decode_error("non-finite real sort key")),
            }
        }
        ValueType::Text => {
            let value: Option<String> = row.try_get(index)?;
            Ok(match value {
                None => KeyValue::Null,
                Some(v) => KeyValue::Text(v),
            })
        }
    }
}

fn decode_id_cell(row: &SqliteRow, index: usize) -> Result<CoreId, sqlx::Error> {
    let bytes: Vec<u8> = row.try_get(index)?;
    let array: [u8; 16] = bytes
        .try_into()
        .map_err(|_| decode_error("core id is not 16 bytes"))?;
    Ok(CoreId::from_bytes(array))
}

fn decode_modified_cell(row: &SqliteRow, index: usize) -> Result<Option<EpochMillis>, sqlx::Error> {
    Ok(row.try_get::<Option<i64>, _>(index)?.map(EpochMillis::new))
}

fn decode_cursor<C: Column>(row: &SqliteRow, sort: &[SortKey<C>]) -> Result<Cursor, sqlx::Error> {
    let n = sort.len();
    let cols = row.len();
    let needed = n.saturating_add(1);
    if cols < needed {
        return Err(decode_error("page row is missing cursor columns"));
    }
    let start = cols.saturating_sub(needed);
    let mut keys = Vec::with_capacity(n);
    for (j, key) in sort.iter().enumerate() {
        keys.push(decode_key_cell(
            row,
            start.saturating_add(j),
            key.col.def(),
        )?);
    }
    let id = decode_id_cell(row, start.saturating_add(n))?;
    Ok(Cursor::new(keys, id))
}

fn table_id_column(id: &'static str) -> Result<&'static str, sqlx::Error> {
    table_column(id, "table id is not alias.column")
}

fn table_column(
    qualified: &'static str,
    reason: &'static str,
) -> Result<&'static str, sqlx::Error> {
    match qualified.split_once('.') {
        Some((_, col)) if !col.is_empty() && !col.contains('.') => Ok(col),
        _ => Err(decode_error(reason)),
    }
}

fn render_delete_where<X: QueryExtension>(
    prefix: &'static str,
    filter: &Filter<FieldOf<X>>,
    max_rows: u32,
) -> Result<QueryBuilder<Sqlite>, sqlx::Error> {
    type T<X> = <X as QueryExtension>::Base;
    let id_col = table_id_column(T::<X>::ID)?;
    let modified_col = table_column(T::<X>::MODIFIED_AT, "table modified_at is not alias.column")?;
    let mut b = QueryBuilder::<Sqlite>::new(prefix);
    push_static(&mut b, "DELETE FROM ");
    push_static(&mut b, T::<X>::TABLE);
    push_static(&mut b, " WHERE ");
    push_static(&mut b, id_col);
    push_static(&mut b, " IN (SELECT ");
    push_static(&mut b, T::<X>::ID);
    render_from::<X>(&mut b);
    push_static(&mut b, " WHERE ");
    render_filter(&mut b, filter);
    push_static(&mut b, " LIMIT ");
    b.push_bind(i64::from(max_rows));
    push_static(&mut b, ") RETURNING ");
    push_static(&mut b, id_col);
    push_static(&mut b, ", ");
    push_static(&mut b, modified_col);
    Ok(b)
}

/// Keyset page. The cursor is decoded per row; a decode error on any row fails the page
/// (sort columns always decode).
pub(super) async fn search_page_rows<X: QueryExtension>(
    conn: &mut SqliteConnection,
    q: &PageQuery<FieldOf<X>>,
    after: Option<&Cursor>,
    budget: std::time::Duration,
) -> Result<Page<RowOf<X>>, QueryError> {
    q.validate()?;
    type T<X> = <X as QueryExtension>::Base;
    if let Some(cursor) = after {
        check_cursor(&q.sort, cursor, T::<X>::TABLE)?;
    }
    let leaves = count_leaves(&q.filter);
    let mut builder = render_search_page::<X>("", q, after).map_err(QueryError::Db)?;
    let start = install_deadline(conn, budget).await?;
    let result = async {
        let limit = usize::try_from(q.limit).map_err(|err| sqlx::Error::Decode(Box::new(err)))?;
        let sort = q.sort.clone();
        let fetched: Vec<(RowOf<X>, Cursor)> = builder
            .build()
            .persistent(false)
            .try_map(|row| {
                let cursor = decode_cursor(&row, &sort)?;
                let core = <T<X> as Table>::Row::from_row(&row)?;
                let ext = <X as QueryExtension>::Row::from_row(&row)?;
                Ok(((core, ext), cursor))
            })
            .fetch_all(&mut *conn)
            .await?;
        let extra = fetched.len() > limit;
        let keep = if extra { limit } else { fetched.len() };
        let next = if extra {
            Some(
                fetched
                    .get(keep.saturating_sub(1))
                    .ok_or_else(|| decode_error("page is missing the last returned row"))?
                    .1
                    .clone(),
            )
        } else {
            None
        };
        let rows = fetched.into_iter().take(keep).map(|(row, _)| row).collect();
        Ok(Page { rows, next })
    }
    .await;
    finish_deadline(conn, result, T::<X>::TABLE, leaves, start).await
}

pub(super) async fn delete_where_rows<X: QueryExtension>(
    tx: &mut WriteTx,
    filter: &Filter<FieldOf<X>>,
    max_rows: u32,
    budget: std::time::Duration,
) -> Result<Vec<CoreId>, QueryError> {
    validate_delete(filter, max_rows)?;
    type T<X> = <X as QueryExtension>::Base;
    let leaves = count_leaves(filter);
    let mut builder = render_delete_where::<X>("", filter, max_rows).map_err(QueryError::Db)?;
    let start = install_deadline(tx, budget).await?;
    let result = async {
        let fetched: Vec<SqliteRow> = builder
            .build()
            .persistent(false)
            .fetch_all(&mut **tx)
            .await?;
        let mut deleted = Vec::with_capacity(fetched.len());
        for row in &fetched {
            deleted.push((decode_id_cell(row, 0)?, decode_modified_cell(row, 1)?));
        }
        Ok(deleted)
    }
    .await;
    let deleted = finish_deadline(tx, result, T::<X>::TABLE, leaves, start).await?;
    for (id, srv_modified) in &deleted {
        tx.record(ChangeEvent {
            collection: T::<X>::COLLECTION,
            op: Op::Delete,
            id: *id,
            srv_modified: *srv_modified,
        });
    }
    if !deleted.is_empty() {
        tx.set_audit_action(crate::audit::AuditAction::DeleteByFilter);
    }
    let mut ids: Vec<CoreId> = deleted.into_iter().map(|(id, _)| id).collect();
    ids.sort();
    Ok(ids)
}

#[cfg(any(test, feature = "test-support"))]
#[expect(
    clippy::expect_used,
    reason = "test helper: EXPLAIN failures abort the calling test"
)]
async fn explain_plan(conn: &mut SqliteConnection, mut builder: QueryBuilder<Sqlite>) -> String {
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

#[cfg(any(test, feature = "test-support"))]
#[expect(
    clippy::expect_used,
    reason = "test helper: EXPLAIN failures abort the calling test"
)]
pub(crate) async fn explain_search<X: QueryExtension>(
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

#[cfg(any(test, feature = "test-support"))]
#[expect(
    clippy::expect_used,
    reason = "test helper: EXPLAIN failures abort the calling test"
)]
pub(crate) async fn explain_count<X: QueryExtension>(
    conn: &mut SqliteConnection,
    filter: &Filter<FieldOf<X>>,
    visibility: Visibility,
) -> String {
    filter.validate().expect("explain count filter validates");
    let builder = render_count_prefixed::<X>("EXPLAIN QUERY PLAN ", filter, visibility);
    explain_plan(conn, builder).await
}

#[cfg(any(test, feature = "test-support"))]
#[expect(
    clippy::expect_used,
    reason = "test helper: EXPLAIN failures abort the calling test"
)]
pub(crate) async fn explain_search_page<X: QueryExtension>(
    conn: &mut SqliteConnection,
    q: &PageQuery<FieldOf<X>>,
    after: Option<&Cursor>,
) -> String {
    q.validate().expect("explain page query validates");
    type T<X> = <X as QueryExtension>::Base;
    if let Some(cursor) = after {
        check_cursor(&q.sort, cursor, T::<X>::TABLE).expect("explain cursor matches");
    }
    let builder =
        render_search_page::<X>("EXPLAIN QUERY PLAN ", q, after).expect("explain page renders");
    explain_plan(conn, builder).await
}

#[cfg(any(test, feature = "test-support"))]
#[expect(
    clippy::expect_used,
    reason = "test helper: EXPLAIN failures abort the calling test"
)]
pub(crate) async fn explain_delete_where<X: QueryExtension>(
    conn: &mut SqliteConnection,
    filter: &Filter<FieldOf<X>>,
    max_rows: u32,
) -> String {
    filter.validate().expect("explain delete filter validates");
    let builder = render_delete_where::<X>("EXPLAIN QUERY PLAN ", filter, max_rows)
        .expect("explain delete renders");
    explain_plan(conn, builder).await
}
