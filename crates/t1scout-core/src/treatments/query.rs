//! Query surface for `treatments`: filterable columns and the [`Table`] impl.
//!
//! Callers fill [`Query::sort`](crate::query::Query::sort) and run
//! [`search`](crate::query::search)`::<`[`NoExt`](crate::query::NoExt)`<`[`TreatmentTable`]`>>`.
//! There is no treatments-local search wrapper. Nightscout field names stay out of this module.

use std::sync::LazyLock;

use super::Treatment;
use super::repo;
use crate::query::{Column, ColumnDef, Shape, Table, ValueType};

/// Columns a query may filter or sort on. `id` is the table primary key ([`Table::ID`]); the engine
/// appends it to every sort. Native names; Nightscout spellings live in the Nightscout `FieldMap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreatmentColumn {
    ModifiedAt,
    ServerCreatedAt,
    DeletedAt,
    OccurredAt,
    UtcOffsetMin,
    EventType,
    Insulin,
    Carbs,
    Fat,
    Protein,
    DurationMin,
    Rate,
    Percent,
    Absolute,
    Relative,
    Notes,
    Author,
    /// Stored number in the row's [`TreatmentColumn::GlucoseUnit`]. A comparison uses that unit;
    /// a native caller pairs it with `GlucoseUnit`. There is no conversion to mg/dL at query time.
    Glucose,
    GlucoseUnit,
    GlucoseSource,
    /// Stored number in the row's [`TreatmentColumn::TargetUnit`]. A comparison uses that unit;
    /// a native caller pairs it with `TargetUnit`. There is no conversion to mg/dL at query time.
    TargetTop,
    /// Stored number in the row's [`TreatmentColumn::TargetUnit`]. A comparison uses that unit;
    /// a native caller pairs it with `TargetUnit`. There is no conversion to mg/dL at query time.
    TargetBottom,
    TargetUnit,
    ProfileName,
    /// Fixed expression: true while the treatment is not soft-deleted.
    IsLive,
}

impl Column for TreatmentColumn {
    fn def(self) -> ColumnDef {
        match self {
            Self::ModifiedAt => ColumnDef {
                sql: "t.modified_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::ServerCreatedAt => ColumnDef {
                sql: "t.server_created_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::DeletedAt => ColumnDef {
                sql: "t.deleted_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::OccurredAt => ColumnDef {
                sql: "t.occurred_at",
                ty: ValueType::Instant,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::UtcOffsetMin => ColumnDef {
                sql: "t.utc_offset_min",
                ty: ValueType::Integer,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::EventType => ColumnDef {
                sql: "t.event_type",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Insulin => ColumnDef {
                sql: "t.insulin",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Carbs => ColumnDef {
                sql: "t.carbs",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Fat => ColumnDef {
                sql: "t.fat",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Protein => ColumnDef {
                sql: "t.protein",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::DurationMin => ColumnDef {
                sql: "t.duration_min",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Rate => ColumnDef {
                sql: "t.rate",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Percent => ColumnDef {
                sql: "t.percent",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Absolute => ColumnDef {
                sql: "t.absolute",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Relative => ColumnDef {
                sql: "t.relative",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Notes => ColumnDef {
                sql: "t.notes",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Author => ColumnDef {
                sql: "t.author",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Glucose => ColumnDef {
                sql: "t.glucose",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::GlucoseUnit => ColumnDef {
                sql: "t.glucose_unit",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::GlucoseSource => ColumnDef {
                sql: "t.glucose_source",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::TargetTop => ColumnDef {
                sql: "t.target_top",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::TargetBottom => ColumnDef {
                sql: "t.target_bottom",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::TargetUnit => ColumnDef {
                sql: "t.target_unit",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::ProfileName => ColumnDef {
                sql: "t.profile_name",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::IsLive => ColumnDef {
                sql: "(t.deleted_at IS NULL)",
                ty: ValueType::Bool,
                nullable: false,
                shape: Shape::Plain,
            },
        }
    }
}

/// Core `treatments` table. Alias `t` matches [`Table::FROM`].
pub struct TreatmentTable;

static SELECT: LazyLock<String> = LazyLock::new(|| {
    format!(
        "id, modified_at, server_created_at, deleted_at, {}",
        repo::VALUE_COLUMNS.join(", ")
    )
});

static COLUMNS: [TreatmentColumn; 25] = [
    TreatmentColumn::ModifiedAt,
    TreatmentColumn::ServerCreatedAt,
    TreatmentColumn::DeletedAt,
    TreatmentColumn::OccurredAt,
    TreatmentColumn::UtcOffsetMin,
    TreatmentColumn::EventType,
    TreatmentColumn::Insulin,
    TreatmentColumn::Carbs,
    TreatmentColumn::Fat,
    TreatmentColumn::Protein,
    TreatmentColumn::DurationMin,
    TreatmentColumn::Rate,
    TreatmentColumn::Percent,
    TreatmentColumn::Absolute,
    TreatmentColumn::Relative,
    TreatmentColumn::Notes,
    TreatmentColumn::Author,
    TreatmentColumn::Glucose,
    TreatmentColumn::GlucoseUnit,
    TreatmentColumn::GlucoseSource,
    TreatmentColumn::TargetTop,
    TreatmentColumn::TargetBottom,
    TreatmentColumn::TargetUnit,
    TreatmentColumn::ProfileName,
    TreatmentColumn::IsLive,
];

impl Table for TreatmentTable {
    const TABLE: &'static str = "treatments";
    const FROM: &'static str = "treatments t";
    const ID: &'static str = "t.id";
    const DELETED_AT: &'static str = "t.deleted_at";
    const MODIFIED_AT: &'static str = "t.modified_at";
    const COLLECTION: crate::change_feed::Collection = crate::change_feed::Collection::Treatments;

    fn select() -> &'static str {
        SELECT.as_str()
    }

    fn columns() -> &'static [Self::Column] {
        &COLUMNS
    }

    type Column = TreatmentColumn;
    type Row = Treatment;
}
