//! Query surface for `activity`: filterable columns, the [`Table`] impl, and the default sort.
//!
//! Callers fill [`Query::sort`](crate::query::Query::sort) and run
//! [`search`](crate::query::search)`::<`[`NoExt`](crate::query::NoExt)`<`[`ActivityTable`]`>>`.
//! There is no activity-local search wrapper. Nightscout field names stay out of this module.

use std::sync::LazyLock;

use super::Activity;
use super::repo;
use crate::query::{Column, ColumnDef, Dir, Shape, SortKey, Table, ValueType};

/// Columns a query may filter or sort on. `id` is the table primary key ([`Table::ID`]); the engine
/// appends it to every sort. `modified_at` and `server_created_at` are selected for decode and are
/// not filter columns in this slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityColumn {
    OccurredAt,
    Kind,
    Bpm,
    Steps,
    Accuracy,
    Heartrate,
    Author,
    DeletedAt,
    /// `deleted_at IS NULL`: the live expression a client `isValid` filter compares.
    IsLive,
}

impl Column for ActivityColumn {
    fn def(self) -> ColumnDef {
        match self {
            Self::OccurredAt => ColumnDef {
                sql: "a.occurred_at",
                ty: ValueType::Instant,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::Kind => ColumnDef {
                sql: "a.kind",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Bpm => ColumnDef {
                sql: "a.bpm",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Steps => ColumnDef {
                sql: "a.steps",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Accuracy => ColumnDef {
                sql: "a.accuracy",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Heartrate => ColumnDef {
                sql: "a.heartrate",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Author => ColumnDef {
                sql: "a.author",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::DeletedAt => ColumnDef {
                sql: "a.deleted_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::IsLive => ColumnDef {
                sql: "(a.deleted_at IS NULL)",
                ty: ValueType::Bool,
                nullable: false,
                shape: Shape::Plain,
            },
        }
    }
}

/// Core `activity` table. Alias `a` matches [`Table::FROM`].
pub struct ActivityTable;

static SELECT: LazyLock<String> = LazyLock::new(|| {
    format!(
        "id, modified_at, server_created_at, deleted_at, {}",
        repo::VALUE_COLUMNS.join(", ")
    )
});

static COLUMNS: [ActivityColumn; 9] = [
    ActivityColumn::OccurredAt,
    ActivityColumn::Kind,
    ActivityColumn::Bpm,
    ActivityColumn::Steps,
    ActivityColumn::Accuracy,
    ActivityColumn::Heartrate,
    ActivityColumn::Author,
    ActivityColumn::DeletedAt,
    ActivityColumn::IsLive,
];

impl Table for ActivityTable {
    const TABLE: &'static str = "activity";
    const FROM: &'static str = "activity a";
    const ID: &'static str = "a.id";
    const DELETED_AT: &'static str = "a.deleted_at";
    const MODIFIED_AT: &'static str = "a.modified_at";
    const COLLECTION: crate::change_feed::Collection = crate::change_feed::Collection::Activity;

    fn select() -> &'static str {
        SELECT.as_str()
    }

    fn columns() -> &'static [Self::Column] {
        &COLUMNS
    }

    type Column = ActivityColumn;
    type Row = Activity;
}

/// Default activity sort: `occurred_at DESC`. The engine appends `id DESC`.
///
/// Callers pass this when the client gives no sort. An empty [`Query::sort`](crate::query::Query::sort)
/// sorts the matched range by `id` (`ASC`) and can build a temp B-tree.
pub const DEFAULT_SORT: SortKey<ActivityColumn> = SortKey {
    col: ActivityColumn::OccurredAt,
    dir: Dir::Desc,
};
