//! Allow-listed columns a query may filter or sort on.

use super::InvalidQuery;

/// A column a query may filter or sort on. Implemented by a closed enum per table; `def` returns
/// `'static` data, so SQL text of a column is never built from input.
pub trait Column: Copy + Eq + std::fmt::Debug + Send + Sync + 'static {
    fn def(self) -> ColumnDef;
}

/// Static description of one filterable or sortable column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColumnDef {
    /// `Plain`: qualified column, e.g. `i.measured_at`. `Presence`: fixed correlated predicate,
    /// e.g. `EXISTS (SELECT 1 FROM fixture_parts p WHERE p.item_id = i.id)`.
    pub sql: &'static str,
    pub ty: ValueType,
    pub nullable: bool,
    pub shape: Shape,
}

/// How a column is rendered in SQL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Plain,
    Presence,
}

/// The value type a column stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueType {
    Integer,
    Real,
    Instant,
    Text,
    Bool,
}

/// Core or extension field of a search (ADR 0006 §4).
///
/// `Field::Ext(e).def()` always forces `nullable: true`: `LEFT JOIN` produces `NULL` for core rows
/// without an extension row, even when the extension column is `NOT NULL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field<C, E> {
    Core(C),
    Ext(E),
}

impl<C: Column, E: Column> Column for Field<C, E> {
    fn def(self) -> ColumnDef {
        match self {
            Self::Core(c) => c.def(),
            Self::Ext(e) => ColumnDef {
                nullable: true,
                ..e.def()
            },
        }
    }
}

/// Allow-list from API field names to columns. Exact, case-sensitive match; anything else is
/// [`InvalidQuery::UnknownField`].
pub struct FieldMap<F: 'static>(&'static [(&'static str, F)]);

impl<F: Copy> FieldMap<F> {
    pub const fn new(names: &'static [(&'static str, F)]) -> Self {
        Self(names)
    }

    pub fn get(&self, name: &str) -> Result<F, InvalidQuery> {
        self.0
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, field)| *field)
            .ok_or(InvalidQuery::UnknownField)
    }

    /// API names in declaration order. Used by contract checks that names are unique.
    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.0.iter().map(|(n, _)| *n)
    }
}
