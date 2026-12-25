//! Test-only column enums, `ColumnDef`s and the H1 `FieldMap`. Reused by the SQLite fixture tests.

use crate::query::{Column, ColumnDef, FieldMap, Shape, ValueType};

/// Core columns of the query fixture (`fixture_items` / `fixture_parts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureColumn {
    MeasuredAt,
    Kind,
    Glucose,
    Trend,
    Device,
    IsCal,
    DeletedAt,
    IsLive,
    HasParts,
}

impl Column for FixtureColumn {
    fn def(self) -> ColumnDef {
        match self {
            Self::MeasuredAt => ColumnDef {
                sql: "i.measured_at",
                ty: ValueType::Instant,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::Kind => ColumnDef {
                sql: "i.kind",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Glucose => ColumnDef {
                sql: "i.glucose",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Trend => ColumnDef {
                sql: "i.trend",
                ty: ValueType::Integer,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Device => ColumnDef {
                sql: "i.device",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::IsCal => ColumnDef {
                sql: "i.is_cal",
                ty: ValueType::Bool,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::DeletedAt => ColumnDef {
                sql: "i.deleted_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::IsLive => ColumnDef {
                sql: "(i.deleted_at IS NULL)",
                ty: ValueType::Bool,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::HasParts => ColumnDef {
                sql: "EXISTS (SELECT 1 FROM fixture_parts p WHERE p.item_id = i.id)",
                ty: ValueType::Bool,
                nullable: false,
                shape: Shape::Presence,
            },
        }
    }
}

/// Extension columns of the query fixture (`fixture_ext`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureExtColumn {
    ExtId,
    ClientId,
    DateStringAt,
}

impl Column for FixtureExtColumn {
    fn def(self) -> ColumnDef {
        match self {
            Self::ExtId => ColumnDef {
                sql: "x.ext_id",
                ty: ValueType::Text,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::ClientId => ColumnDef {
                sql: "x.client_id",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::DateStringAt => ColumnDef {
                sql: "x.date_string_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
        }
    }
}

/// API names used by H1. Exact and case-sensitive; SQL column names are not aliases.
pub const FIXTURE_FIELD_NAMES: &[(&str, FixtureColumn)] = &[
    ("date", FixtureColumn::MeasuredAt),
    ("type", FixtureColumn::Kind),
    ("sgv", FixtureColumn::Glucose),
    ("trend", FixtureColumn::Trend),
    ("device", FixtureColumn::Device),
    ("is_cal", FixtureColumn::IsCal),
    ("deleted_at", FixtureColumn::DeletedAt),
    ("has_parts", FixtureColumn::HasParts),
];

pub const FIXTURE_FIELDS: FieldMap<FixtureColumn> = FieldMap::new(FIXTURE_FIELD_NAMES);

/// API names for the fixture extension columns.
pub const FIXTURE_EXT_FIELD_NAMES: &[(&str, FixtureExtColumn)] = &[
    ("ext_id", FixtureExtColumn::ExtId),
    ("client_id", FixtureExtColumn::ClientId),
    ("date_string", FixtureExtColumn::DateStringAt),
];

pub const FIXTURE_EXT_FIELDS: FieldMap<FixtureExtColumn> = FieldMap::new(FIXTURE_EXT_FIELD_NAMES);
