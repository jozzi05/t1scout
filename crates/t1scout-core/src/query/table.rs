//! Core tables and Nightscout-column extensions the query engine can search.

use std::marker::PhantomData;

use sqlx::FromRow;
use sqlx::sqlite::SqliteRow;

use super::column::{Column, Field};

/// Core table the engine can query. One impl per core collection and the test fixture.
pub trait Table {
    const TABLE: &'static str;
    const FROM: &'static str;
    const ID: &'static str;
    const DELETED_AT: &'static str;
    /// `modified_at` column, qualified like [`Self::DELETED_AT`]. `delete_where` returns it.
    const MODIFIED_AT: &'static str;
    /// Feed collection for rows deleted by [`super::delete_where`].
    const COLLECTION: crate::change_feed::Collection;
    /// Every column of `Row`, unprefixed. Function (not `const`) so impls can return a
    /// `LazyLock<String>` built from a column-name list.
    fn select() -> &'static str;
    /// Columns a query may filter or sort on. Contract checks iterate this list.
    /// Every [`super::column::FieldMap`] target for this table must appear here.
    fn columns() -> &'static [Self::Column];
    type Column: Column;
    type Row: for<'r> FromRow<'r, SqliteRow> + Send + Unpin;
}

/// Fixed 1:1 `LEFT JOIN` spec for an extension table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Join {
    pub table: &'static str,
    pub alias: &'static str,
    pub key: &'static str,
}

/// Extra columns added to a core query (ADR 0006 §4). Implemented outside the core so the core
/// never names those tables.
pub trait QueryExtension {
    type Base: Table;
    /// `Some(Join { .. })` renders `LEFT JOIN {table} {alias} ON {alias}.{key} = {Base::ID}`;
    /// `None` on [`NoExt`].
    const JOIN: Option<Join>;
    /// Prefixed columns (e.g. `, x.ext_id AS ext_ext_id, …`), or `""` on [`NoExt`]. Function so
    /// impls can use `LazyLock<String>`.
    fn select() -> &'static str;
    /// Extension columns a query may filter or sort on. Contract checks iterate this list.
    /// Every [`super::column::FieldMap`] target for this extension must appear here.
    fn columns() -> &'static [Self::Column];
    type Column: Column;
    /// Local type (orphan rule forbids `FromRow` for `Option<Local>`). Decodes "no ext row" when a
    /// `NOT NULL` extension column is `NULL`, never failing.
    type Row: for<'r> FromRow<'r, SqliteRow> + Send + Unpin;
}

/// Empty extension: core tables queried alone.
pub struct NoExt<T>(PhantomData<T>);

/// Uninhabited column type of [`NoExt`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoColumn {}

impl Column for NoColumn {
    fn def(self) -> super::column::ColumnDef {
        match self {}
    }
}

/// Extension row of [`NoExt`]. [`FromRow`] always succeeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoRow;

impl<'r> FromRow<'r, SqliteRow> for NoRow {
    fn from_row(_: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self)
    }
}

impl<T: Table> QueryExtension for NoExt<T> {
    type Base = T;
    const JOIN: Option<Join> = None;

    fn select() -> &'static str {
        ""
    }

    fn columns() -> &'static [Self::Column] {
        &[]
    }

    type Column = NoColumn;
    type Row = NoRow;
}

/// Core or extension field of a search over extension `X`.
pub type FieldOf<X> =
    Field<<<X as QueryExtension>::Base as Table>::Column, <X as QueryExtension>::Column>;

/// Decoded core row plus extension row of a search over `X`.
pub type RowOf<X> = (
    <<X as QueryExtension>::Base as Table>::Row,
    <X as QueryExtension>::Row,
);
