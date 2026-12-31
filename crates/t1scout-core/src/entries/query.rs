//! Query surface for `entries`: filterable columns and the [`Table`] impl.
//!
//! Callers fill [`Query::sort`](crate::query::Query::sort) and run
//! [`search`](crate::query::search)`::<`[`NoExt`](crate::query::NoExt)`<`[`EntryTable`]`>>`.
//! There is no entries-local search wrapper. Nightscout field names stay out of this module.

use std::sync::LazyLock;

use super::Entry;
use super::repo;
use crate::query::{Column, ColumnDef, Shape, Table, ValueType};

/// Columns a query may filter or sort on. `id` is the table primary key ([`Table::ID`]); the engine
/// appends it to every sort. Native names; Nightscout spellings live in the Nightscout `FieldMap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryColumn {
    ModifiedAt,
    ServerCreatedAt,
    DeletedAt,
    MeasuredAt,
    UtcOffsetMin,
    Kind,
    SgvMgdl,
    MbgMgdl,
    Direction,
    Trend,
    TrendRate,
    Delta,
    Noise,
    RawFiltered,
    RawUnfiltered,
    Rssi,
    Device,
    CalSlope,
    CalIntercept,
    CalScale,
    IsCalibration,
    /// Fixed expression: true while the entry is not soft-deleted.
    IsLive,
}

impl Column for EntryColumn {
    fn def(self) -> ColumnDef {
        match self {
            Self::ModifiedAt => ColumnDef {
                sql: "e.modified_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::ServerCreatedAt => ColumnDef {
                sql: "e.server_created_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::DeletedAt => ColumnDef {
                sql: "e.deleted_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::MeasuredAt => ColumnDef {
                sql: "e.measured_at",
                ty: ValueType::Instant,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::UtcOffsetMin => ColumnDef {
                sql: "e.utc_offset_min",
                ty: ValueType::Integer,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Kind => ColumnDef {
                sql: "e.kind",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::SgvMgdl => ColumnDef {
                sql: "e.sgv_mgdl",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::MbgMgdl => ColumnDef {
                sql: "e.mbg_mgdl",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Direction => ColumnDef {
                sql: "e.direction",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Trend => ColumnDef {
                sql: "e.trend",
                ty: ValueType::Integer,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::TrendRate => ColumnDef {
                sql: "e.trend_rate",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Delta => ColumnDef {
                sql: "e.delta",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Noise => ColumnDef {
                sql: "e.noise",
                ty: ValueType::Integer,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::RawFiltered => ColumnDef {
                sql: "e.raw_filtered",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::RawUnfiltered => ColumnDef {
                sql: "e.raw_unfiltered",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Rssi => ColumnDef {
                sql: "e.rssi",
                ty: ValueType::Integer,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Device => ColumnDef {
                sql: "e.device",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::CalSlope => ColumnDef {
                sql: "e.cal_slope",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::CalIntercept => ColumnDef {
                sql: "e.cal_intercept",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::CalScale => ColumnDef {
                sql: "e.cal_scale",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::IsCalibration => ColumnDef {
                sql: "e.is_calibration",
                ty: ValueType::Bool,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::IsLive => ColumnDef {
                sql: "(e.deleted_at IS NULL)",
                ty: ValueType::Bool,
                nullable: false,
                shape: Shape::Plain,
            },
        }
    }
}

/// Core `entries` table. Alias `e` matches [`Table::FROM`].
pub struct EntryTable;

static SELECT: LazyLock<String> = LazyLock::new(|| {
    format!(
        "id, modified_at, server_created_at, deleted_at, {}",
        repo::VALUE_COLUMNS.join(", ")
    )
});

static COLUMNS: [EntryColumn; 22] = [
    EntryColumn::ModifiedAt,
    EntryColumn::ServerCreatedAt,
    EntryColumn::DeletedAt,
    EntryColumn::MeasuredAt,
    EntryColumn::UtcOffsetMin,
    EntryColumn::Kind,
    EntryColumn::SgvMgdl,
    EntryColumn::MbgMgdl,
    EntryColumn::Direction,
    EntryColumn::Trend,
    EntryColumn::TrendRate,
    EntryColumn::Delta,
    EntryColumn::Noise,
    EntryColumn::RawFiltered,
    EntryColumn::RawUnfiltered,
    EntryColumn::Rssi,
    EntryColumn::Device,
    EntryColumn::CalSlope,
    EntryColumn::CalIntercept,
    EntryColumn::CalScale,
    EntryColumn::IsCalibration,
    EntryColumn::IsLive,
];

impl Table for EntryTable {
    const TABLE: &'static str = "entries";
    const FROM: &'static str = "entries e";
    const ID: &'static str = "e.id";
    const DELETED_AT: &'static str = "e.deleted_at";
    const MODIFIED_AT: &'static str = "e.modified_at";
    const COLLECTION: crate::change_feed::Collection = crate::change_feed::Collection::Entries;

    fn select() -> &'static str {
        SELECT.as_str()
    }

    fn columns() -> &'static [Self::Column] {
        &COLUMNS
    }

    type Column = EntryColumn;
    type Row = Entry;
}
