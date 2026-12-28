//! Query surface for `food`: filterable columns, the [`Table`] impl, and the default sort.
//!
//! Callers fill [`Query::sort`](crate::query::Query::sort) and run
//! [`search`](crate::query::search)`::<`[`NoExt`](crate::query::NoExt)`<`[`FoodTable`]`>>`.
//! There is no food-local search wrapper. Nightscout field names stay out of this module.

use std::sync::LazyLock;

use sqlx::FromRow;
use sqlx::sqlite::SqliteRow;

use super::Food;
use super::repo;
use crate::query::{Column, ColumnDef, Field, NoColumn, Shape, SortKey, Table, ValueType};

/// Columns a query may filter or sort on. `id` is the table primary key ([`Table::ID`]); the engine
/// appends it to every sort. Native names; Nightscout spellings live in the Nightscout `FieldMap`.
/// `server_created_at` and `deleted_at` are selected for decode and are not filter columns in this
/// slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoodColumn {
    OccurredAt,
    UtcOffsetMin,
    Kind,
    Name,
    Category,
    Subcategory,
    Portion,
    Unit,
    Carbs,
    Fat,
    Protein,
    Energy,
    Gi,
    Hidden,
    HideAfterUse,
    Position,
    ModifiedAt,
}

impl Column for FoodColumn {
    fn def(self) -> ColumnDef {
        match self {
            Self::OccurredAt => ColumnDef {
                sql: "f.occurred_at",
                ty: ValueType::Instant,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::UtcOffsetMin => ColumnDef {
                sql: "f.utc_offset_min",
                ty: ValueType::Integer,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Kind => ColumnDef {
                sql: "f.kind",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Name => ColumnDef {
                sql: "f.name",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Category => ColumnDef {
                sql: "f.category",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Subcategory => ColumnDef {
                sql: "f.subcategory",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Portion => ColumnDef {
                sql: "f.portion",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Unit => ColumnDef {
                sql: "f.unit",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Carbs => ColumnDef {
                sql: "f.carbs",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Fat => ColumnDef {
                sql: "f.fat",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Protein => ColumnDef {
                sql: "f.protein",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Energy => ColumnDef {
                sql: "f.energy",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Gi => ColumnDef {
                sql: "f.gi",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Hidden => ColumnDef {
                sql: "f.hidden",
                ty: ValueType::Bool,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::HideAfterUse => ColumnDef {
                sql: "f.hide_after_use",
                ty: ValueType::Bool,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Position => ColumnDef {
                sql: "f.position",
                ty: ValueType::Integer,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::ModifiedAt => ColumnDef {
                sql: "f.modified_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
        }
    }
}

/// Core `food` table. Alias `f` matches [`Table::FROM`].
pub struct FoodTable;

static SELECT: LazyLock<String> = LazyLock::new(|| {
    format!(
        "id, modified_at, server_created_at, deleted_at, {}",
        repo::VALUE_COLUMNS.join(", ")
    )
});

static COLUMNS: [FoodColumn; 17] = [
    FoodColumn::OccurredAt,
    FoodColumn::UtcOffsetMin,
    FoodColumn::Kind,
    FoodColumn::Name,
    FoodColumn::Category,
    FoodColumn::Subcategory,
    FoodColumn::Portion,
    FoodColumn::Unit,
    FoodColumn::Carbs,
    FoodColumn::Fat,
    FoodColumn::Protein,
    FoodColumn::Energy,
    FoodColumn::Gi,
    FoodColumn::Hidden,
    FoodColumn::HideAfterUse,
    FoodColumn::Position,
    FoodColumn::ModifiedAt,
];

impl Table for FoodTable {
    const TABLE: &'static str = "food";
    const FROM: &'static str = "food f";
    const ID: &'static str = "f.id";
    const DELETED_AT: &'static str = "f.deleted_at";
    const MODIFIED_AT: &'static str = "f.modified_at";
    const COLLECTION: crate::change_feed::Collection = crate::change_feed::Collection::Food;

    fn select() -> &'static str {
        SELECT.as_str()
    }

    fn columns() -> &'static [Self::Column] {
        &COLUMNS
    }

    type Column = FoodColumn;
    type Row = Food;
}

impl<'r> FromRow<'r, SqliteRow> for Food {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        repo::food_from_row(row)
    }
}

/// Default core food sort: empty. The engine appends `id ASC`.
///
/// Callers pass this when the client gives no sort. Nightscout v3 default order lives in the
/// Nightscout layer.
pub const FOOD_CORE_DEFAULT_SORT: &[SortKey<Field<FoodColumn, NoColumn>>] = &[];
