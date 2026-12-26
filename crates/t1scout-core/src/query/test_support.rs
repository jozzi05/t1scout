//! Contract checks for [`Table`] and [`QueryExtension`] impls. Shared with collection crates
//! through the `test-support` feature.

#![expect(
    clippy::panic,
    reason = "contract checks abort the calling test on a broken table impl"
)]

use std::collections::HashSet;

use sqlx::{AssertSqlSafe, Row, SqliteConnection};

use super::column::{Column, FieldMap, Shape, ValueType};
use super::filter::{Filter, Query, Visibility};
use super::page::{Cursor, PageQuery};
use super::sql;
use super::table::{FieldOf, Join, QueryExtension, Table};

fn is_table_name(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b == b'_' || b.is_ascii_digit())
        && s.as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_lowercase() || *b == b'_')
}

fn is_alias(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase())
}

fn is_column_name(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b == b'_' || b.is_ascii_digit())
        && s.as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_lowercase() || *b == b'_')
}

fn split_qualified(sql: &str) -> Option<(&str, &str)> {
    let (alias, column) = sql.split_once('.')?;
    if sql.bytes().filter(|b| *b == b'.').count() != 1 {
        return None;
    }
    if is_alias(alias) && is_column_name(column) {
        Some((alias, column))
    } else {
        None
    }
}

fn from_alias<'a>(from: &'a str, table: &str) -> Option<&'a str> {
    let (name, alias) = from.split_once(' ')?;
    if name == table && is_alias(alias) && !alias.contains(' ') {
        Some(alias)
    } else {
        None
    }
}

struct TableColumn {
    name: String,
    notnull: i64,
    declared_type: String,
}

async fn table_xinfo(conn: &mut SqliteConnection, table: &str) -> Vec<TableColumn> {
    assert!(is_table_name(table), "table name {table}");
    let sql = format!("SELECT name, \"notnull\", \"type\" FROM pragma_table_xinfo('{table}')");
    let rows = sqlx::query(AssertSqlSafe(sql))
        .fetch_all(&mut *conn)
        .await
        .unwrap_or_else(|err| panic!("pragma_table_xinfo({table}): {err}"));
    rows.iter()
        .map(|row| TableColumn {
            name: row.get::<String, _>("name"),
            notnull: row.get::<i64, _>("notnull"),
            declared_type: row.get::<String, _>("type"),
        })
        .collect()
}

fn sqlite_type_for(ty: ValueType) -> &'static str {
    match ty {
        ValueType::Instant | ValueType::Integer | ValueType::Bool => "INTEGER",
        ValueType::Real => "REAL",
        ValueType::Text => "TEXT",
    }
}

fn assert_declared_type(column: &str, ty: ValueType, declared: &str) {
    let expected = sqlite_type_for(ty);
    assert!(
        declared.eq_ignore_ascii_case(expected),
        "column {column} ty {ty:?} declared type {declared}"
    );
}

fn xinfo_column<'a>(xinfo: &'a [TableColumn], name: &str, table: &str) -> &'a TableColumn {
    xinfo
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("column {name} missing from {table}"))
}

async fn explain_prepares(conn: &mut SqliteConnection, sql: &str) {
    let explain = format!("EXPLAIN QUERY PLAN {sql}");
    sqlx::query(AssertSqlSafe(explain))
        .fetch_all(&mut *conn)
        .await
        .unwrap_or_else(|err| panic!("EXPLAIN failed for {sql}: {err}"));
}

/// Checks table identifiers, column SQL, and that Presence predicates prepare.
/// Also asserts that every `fields` target is listed in [`Table::columns`].
pub async fn assert_table_contract<T: Table>(
    conn: &mut SqliteConnection,
    fields: &FieldMap<T::Column>,
) {
    assert!(is_table_name(T::TABLE), "TABLE {}", T::TABLE);
    let alias = from_alias(T::FROM, T::TABLE).unwrap_or_else(|| panic!("FROM {}", T::FROM));
    let (id_alias, id_col) = split_qualified(T::ID).unwrap_or_else(|| panic!("ID {}", T::ID));
    let (del_alias, del_col) =
        split_qualified(T::DELETED_AT).unwrap_or_else(|| panic!("DELETED_AT {}", T::DELETED_AT));
    assert_eq!(id_alias, alias, "ID alias");
    assert_eq!(del_alias, alias, "DELETED_AT alias");

    let xinfo = table_xinfo(conn, T::TABLE).await;
    xinfo_column(&xinfo, id_col, T::TABLE);
    xinfo_column(&xinfo, del_col, T::TABLE);

    for col in T::columns() {
        let def = col.def();
        match def.shape {
            Shape::Plain => {
                if let Some((col_alias, name)) = split_qualified(def.sql) {
                    assert_eq!(col_alias, alias, "column alias {}", def.sql);
                    let info = xinfo_column(&xinfo, name, T::TABLE);
                    if !def.nullable {
                        assert_eq!(
                            info.notnull, 1,
                            "Plain column {name} has nullable: false but pragma_table_xinfo.notnull is {}",
                            info.notnull
                        );
                    }
                    assert_declared_type(name, def.ty, &info.declared_type);
                } else if def.sql.starts_with('(') && def.sql.ends_with(')') {
                    // Fixed expressions must be parenthesised.
                    let sql = format!("SELECT 1 FROM {} WHERE {}", T::FROM, def.sql);
                    explain_prepares(conn, &sql).await;
                } else {
                    panic!("plain column SQL {}", def.sql);
                }
            }
            Shape::Presence => {
                let sql = format!("SELECT 1 FROM {} WHERE {}", T::FROM, def.sql);
                explain_prepares(conn, &sql).await;
            }
        }
    }

    assert_field_map_targets_in_columns(fields, T::columns());
}

fn select_output_names(select: &str) -> Vec<String> {
    let trimmed = select.trim().trim_start_matches(',').trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    trimmed
        .split(',')
        .map(|part| {
            let part = part.trim();
            if let Some((_, alias)) = part.rsplit_once(" AS ") {
                alias.trim().to_string()
            } else if let Some((_, alias)) = part.rsplit_once(" as ") {
                alias.trim().to_string()
            } else if let Some((_, name)) = part.rsplit_once('.') {
                name.trim().to_string()
            } else {
                part.to_string()
            }
        })
        .collect()
}

/// Core `SELECT` names are unprefixed; extension names use `ext_prefix`; all unique.
///
/// [`Table::select`] and [`QueryExtension::select`] must be a flat list of `a.col AS name`
/// (or unprefixed `col`) entries. The parser splits on commas, so expressions such as
/// `fn(a, b) AS x` are not supported.
pub fn assert_select_columns_unique<X: QueryExtension>(ext_prefix: &str) {
    type T<X> = <X as QueryExtension>::Base;
    let core = select_output_names(T::<X>::select());
    let ext = select_output_names(X::select());
    for name in &core {
        assert!(
            !name.contains('.'),
            "core select name {name} should be unprefixed"
        );
        assert!(
            !name.starts_with(ext_prefix),
            "core select name {name} must not use the {ext_prefix} prefix"
        );
        assert!(
            !name.starts_with("q_"),
            "core select name {name} must not start with q_"
        );
    }
    for name in &ext {
        assert!(
            name.starts_with(ext_prefix),
            "extension select name {name} must be {ext_prefix}-prefixed"
        );
        assert!(
            !name.starts_with("q_"),
            "extension select name {name} must not start with q_"
        );
    }
    let mut seen = HashSet::new();
    for name in core.iter().chain(ext.iter()) {
        assert!(seen.insert(name.clone()), "duplicate select name {name}");
    }
}

async fn sole_pk_column(conn: &mut SqliteConnection, table: &str, key: &str) {
    assert!(is_table_name(table), "join table {table}");
    let sql = format!("SELECT name, pk FROM pragma_table_info('{table}')");
    let rows = sqlx::query(AssertSqlSafe(sql))
        .fetch_all(&mut *conn)
        .await
        .unwrap_or_else(|err| panic!("pragma_table_info({table}): {err}"));
    let pk: Vec<String> = rows
        .iter()
        .filter(|row| row.get::<i64, _>("pk") > 0)
        .map(|row| row.get::<String, _>("name"))
        .collect();
    assert_eq!(pk, vec![key.to_string()], "sole PK of {table}");
}

/// Checks `JOIN` identifiers, that JOIN/SELECT prepare, and that `key` is the sole PK.
/// Also asserts that every `fields` target is listed in [`QueryExtension::columns`].
pub async fn assert_extension_contract<X: QueryExtension>(
    conn: &mut SqliteConnection,
    fields: &FieldMap<X::Column>,
) {
    type T<X> = <X as QueryExtension>::Base;
    match X::JOIN {
        None => {
            assert!(X::select().is_empty(), "NoExt select must be empty");
        }
        Some(Join { table, alias, key }) => {
            assert!(is_table_name(table), "JOIN table {table}");
            assert!(is_alias(alias), "JOIN alias {alias}");
            assert!(is_column_name(key), "JOIN key {key}");
            sole_pk_column(conn, table, key).await;
            let join_sql = format!(
                "SELECT 1 FROM {} LEFT JOIN {table} {alias} ON {alias}.{key} = {}",
                T::<X>::FROM,
                T::<X>::ID
            );
            explain_prepares(conn, &join_sql).await;
            let select_sql = format!(
                "SELECT {}{} FROM {} LEFT JOIN {table} {alias} ON {alias}.{key} = {}",
                T::<X>::select(),
                X::select(),
                T::<X>::FROM,
                T::<X>::ID
            );
            explain_prepares(conn, &select_sql).await;
            let ext_xinfo = table_xinfo(conn, table).await;
            for col in X::columns() {
                let def = col.def();
                match def.shape {
                    Shape::Plain => {
                        let (col_alias, name) = split_qualified(def.sql)
                            .unwrap_or_else(|| panic!("plain ext column SQL {}", def.sql));
                        assert_eq!(col_alias, alias, "ext column alias {}", def.sql);
                        let info = xinfo_column(&ext_xinfo, name, table);
                        assert_declared_type(name, def.ty, &info.declared_type);
                    }
                    Shape::Presence => {
                        let sql = format!(
                            "SELECT 1 FROM {} LEFT JOIN {table} {alias} ON {alias}.{key} = {} WHERE {}",
                            T::<X>::FROM,
                            T::<X>::ID,
                            def.sql
                        );
                        explain_prepares(conn, &sql).await;
                    }
                }
            }
            assert_field_map_targets_in_columns(fields, X::columns());
        }
    }
}

fn assert_field_map_targets_in_columns<C: Column>(map: &FieldMap<C>, columns: &[C]) {
    for name in map.names() {
        let col = map
            .get(name)
            .unwrap_or_else(|_| panic!("FieldMap missing {name}"));
        assert!(
            columns.contains(&col),
            "FieldMap target for {name} missing from columns()"
        );
    }
}

/// `FieldMap` names are unique so a duplicate cannot shadow a column.
pub fn assert_field_map_names_unique<F: Copy>(map: &FieldMap<F>) {
    let mut seen = HashSet::new();
    for name in map.names() {
        assert!(seen.insert(name), "duplicate FieldMap name {name}");
    }
}

/// `EXPLAIN QUERY PLAN` of the production search statement.
pub async fn explain_search<X: QueryExtension>(
    conn: &mut SqliteConnection,
    q: &Query<FieldOf<X>>,
) -> String {
    sql::explain_search::<X>(conn, q).await
}

/// `EXPLAIN QUERY PLAN` of the production count statement.
pub async fn explain_count<X: QueryExtension>(
    conn: &mut SqliteConnection,
    filter: &Filter<FieldOf<X>>,
    visibility: Visibility,
) -> String {
    sql::explain_count::<X>(conn, filter, visibility).await
}

/// `EXPLAIN QUERY PLAN` of the production keyset page statement.
pub async fn explain_search_page<X: QueryExtension>(
    conn: &mut SqliteConnection,
    q: &PageQuery<FieldOf<X>>,
    after: Option<&Cursor>,
) -> String {
    sql::explain_search_page::<X>(conn, q, after).await
}

/// `EXPLAIN QUERY PLAN` of the production delete-chunk statement.
pub async fn explain_delete_where<X: QueryExtension>(
    conn: &mut SqliteConnection,
    filter: &Filter<FieldOf<X>>,
    max_rows: u32,
) -> String {
    sql::explain_delete_where::<X>(conn, filter, max_rows).await
}
