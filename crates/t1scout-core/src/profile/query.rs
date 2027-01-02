//! Query surface for `profile`: the [`Table`] impl and its filterable columns, so the query engine can search
//! profiles. Nightscout field names and the Nightscout tie order stay out of this module.

use std::sync::LazyLock;

use super::{Profile, repo};
use crate::query::{Column, ColumnDef, Shape, Table, ValueType};

/// Columns a query may filter or sort on. `id` is the table primary key ([`Table::ID`]); the engine appends it to
/// every sort.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileColumn {
    ValidFrom,
    RecordedAt,
    DefaultStore,
    ModifiedAt,
    ServerCreatedAt,
    /// Fixed expression: true while the profile is not soft-deleted.
    IsLive,
}

impl Column for ProfileColumn {
    fn def(self) -> ColumnDef {
        match self {
            Self::ValidFrom => ColumnDef {
                sql: "p.valid_from",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::RecordedAt => ColumnDef {
                sql: "p.recorded_at",
                ty: ValueType::Instant,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::DefaultStore => ColumnDef {
                sql: "p.default_store",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::ModifiedAt => ColumnDef {
                sql: "p.modified_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::ServerCreatedAt => ColumnDef {
                sql: "p.server_created_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::IsLive => ColumnDef {
                sql: "(p.deleted_at IS NULL)",
                ty: ValueType::Bool,
                nullable: false,
                shape: Shape::Plain,
            },
        }
    }
}

/// Core `profile` table. Alias `p` matches [`Table::FROM`]. The row is the parent only: stores and schedules load
/// after the search with [`super::load_children`].
pub struct ProfileTable;

static SELECT: LazyLock<String> = LazyLock::new(|| {
    format!(
        "id, modified_at, server_created_at, deleted_at, {}",
        repo::VALUE_COLUMNS.join(", ")
    )
});

static COLUMNS: [ProfileColumn; 6] = [
    ProfileColumn::ValidFrom,
    ProfileColumn::RecordedAt,
    ProfileColumn::DefaultStore,
    ProfileColumn::ModifiedAt,
    ProfileColumn::ServerCreatedAt,
    ProfileColumn::IsLive,
];

impl Table for ProfileTable {
    const TABLE: &'static str = "profile";
    const FROM: &'static str = "profile p";
    const ID: &'static str = "p.id";
    const DELETED_AT: &'static str = "p.deleted_at";
    const MODIFIED_AT: &'static str = "p.modified_at";
    const COLLECTION: crate::change_feed::Collection = crate::change_feed::Collection::Profile;

    fn select() -> &'static str {
        SELECT.as_str()
    }

    fn columns() -> &'static [Self::Column] {
        &COLUMNS
    }

    type Column = ProfileColumn;
    type Row = Profile;
}
