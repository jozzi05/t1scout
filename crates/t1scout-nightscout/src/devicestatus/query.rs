//! Nightscout device-status query mapping: allow-list, `ns_devicestatus` extension, v1 collection, default sort.
//!
//! Child fields (`uploader.battery`, `loop.enacted`, …) map to the core's fixed correlated predicates, so they
//! compare typed at every depth (KD-93). Anything only in `original` is not mapped and answers
//! [`InvalidQuery::UnknownField`](t1scout_core::query::InvalidQuery::UnknownField): nothing filters on `original`
//! (KD-42).

use sqlx::sqlite::SqliteRow;
use sqlx::{FromRow, Row};
use t1scout_core::devicestatus::{DeviceStatusColumn, DeviceStatusHead, DeviceStatusTable};
use t1scout_core::query::{
    Column, ColumnDef, Dir, Field, FieldMap, Join, QueryExtension, Shape, SortKey, ValueType,
    Visibility,
};

use crate::v1_query::{InstantSrc, V1Collection};

/// Filterable `ns_devicestatus` columns. Nightscout names live in [`DEVICESTATUS_FIELDS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NsDevicestatusColumn {
    NsIdMatch,
    Identifier,
    /// Nightscout's top-level `uploaderBattery` (xDrip+), not `uploader.battery`.
    UploaderBattery,
}

impl Column for NsDevicestatusColumn {
    fn def(self) -> ColumnDef {
        let (sql, ty, nullable) = match self {
            Self::NsIdMatch => ("n.ns_id_match", ValueType::Text, false),
            Self::Identifier => ("n.identifier", ValueType::Text, true),
            Self::UploaderBattery => ("n.uploader_battery", ValueType::Integer, true),
        };
        ColumnDef {
            sql,
            ty,
            nullable,
            shape: Shape::Plain,
        }
    }
}

const NS_COLUMNS: [NsDevicestatusColumn; 3] = [
    NsDevicestatusColumn::NsIdMatch,
    NsDevicestatusColumn::Identifier,
    NsDevicestatusColumn::UploaderBattery,
];

/// `LEFT JOIN ns_devicestatus` on the core id. Selects only what a reader renders: the stored id and `original`.
pub(crate) struct NsDevicestatusExt;

impl QueryExtension for NsDevicestatusExt {
    type Base = DeviceStatusTable;
    const JOIN: Option<Join> = Some(Join {
        table: "ns_devicestatus",
        alias: "n",
        key: "devicestatus_id",
    });

    fn select() -> &'static str {
        ", n.ns_id AS ext_ns_id, json(n.original) AS ext_original"
    }

    fn columns() -> &'static [Self::Column] {
        &NS_COLUMNS
    }

    type Column = NsDevicestatusColumn;
    type Row = NsDevicestatusJoin;
}

/// The `ns_devicestatus` columns a search returns; `original` as JSON text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NsDevicestatusJoinRow {
    pub(crate) ns_id: String,
    pub(crate) original: String,
}

/// Extension row of a search: `None` when the core row has no ns row (`ext_ns_id` is NULL).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NsDevicestatusJoin(pub(crate) Option<NsDevicestatusJoinRow>);

impl<'r> FromRow<'r, SqliteRow> for NsDevicestatusJoin {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        let Some(ns_id) = row.try_get::<Option<String>, _>("ext_ns_id")? else {
            return Ok(Self(None));
        };
        Ok(Self(Some(NsDevicestatusJoinRow {
            ns_id,
            original: row.try_get("ext_original")?,
        })))
    }
}

/// Search hit: core parent columns plus the optional Nightscout companion.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsDevicestatusHit {
    pub(crate) core: DeviceStatusHead,
    pub(crate) ns: Option<NsDevicestatusJoinRow>,
}

impl NsDevicestatusHit {
    pub(crate) fn from_row((core, join): (DeviceStatusHead, NsDevicestatusJoin)) -> Self {
        Self { core, ns: join.0 }
    }
}

/// Core or ns field of a Nightscout device-status query.
pub(crate) type DevicestatusField = Field<DeviceStatusColumn, NsDevicestatusColumn>;

/// Nightscout API names → [`DevicestatusField`]. Exact, case-sensitive. `isValid` maps to the live expression;
/// naming it also turns off the default hiding of soft-deleted rows (v1-query-090).
pub(crate) const DEVICESTATUS_FIELDS: FieldMap<DevicestatusField> = FieldMap::new(&[
    ("created_at", Field::Core(DeviceStatusColumn::RecordedAt)),
    ("_id", Field::Ext(NsDevicestatusColumn::NsIdMatch)),
    ("identifier", Field::Ext(NsDevicestatusColumn::Identifier)),
    ("device", Field::Core(DeviceStatusColumn::Device)),
    ("isValid", Field::Core(DeviceStatusColumn::IsLive)),
    (
        "uploaderBattery",
        Field::Ext(NsDevicestatusColumn::UploaderBattery),
    ),
    ("uploader", Field::Core(DeviceStatusColumn::Uploader)),
    (
        "uploader.battery",
        Field::Core(DeviceStatusColumn::UploaderBattery),
    ),
    ("pump", Field::Core(DeviceStatusColumn::Pump)),
    (
        "pump.reservoir",
        Field::Core(DeviceStatusColumn::PumpReservoir),
    ),
    (
        "pump.battery.percent",
        Field::Core(DeviceStatusColumn::PumpBatteryPercent),
    ),
    ("openaps", Field::Core(DeviceStatusColumn::Openaps)),
    (
        "openaps.iob.iob",
        Field::Core(DeviceStatusColumn::OpenapsIob),
    ),
    ("loop", Field::Core(DeviceStatusColumn::Loop)),
    ("loop.enacted", Field::Core(DeviceStatusColumn::LoopEnacted)),
    (
        "loop.failureReason",
        Field::Core(DeviceStatusColumn::LoopFailureReason),
    ),
    ("loop.iob.iob", Field::Core(DeviceStatusColumn::LoopIob)),
    ("loop.cob.cob", Field::Core(DeviceStatusColumn::LoopCob)),
]);

/// v1 `find` names → [`DevicestatusField`] and the Instant fields of a device status, for
/// [`crate::v1_query::build_find`].
pub(crate) const DEVICESTATUS: V1Collection<DevicestatusField> = V1Collection {
    fields: &DEVICESTATUS_FIELDS,
    slash_regex: &[],
    default_visibility: Visibility::Live,
    date_field: "created_at",
    date_col: Field::Core(DeviceStatusColumn::RecordedAt),
    date_string_field: None,
    id_col: Field::Ext(NsDevicestatusColumn::NsIdMatch),
    identifier_col: Some(Field::Ext(NsDevicestatusColumn::Identifier)),
    instant_src: &[("created_at", InstantSrc::NsDate)],
};

/// v1 list default: newest `created_at` first (v1-devicestatus-003). The engine appends `id DESC`.
pub(crate) const V1_DEFAULT_SORT: SortKey<DevicestatusField> = SortKey {
    col: Field::Core(DeviceStatusColumn::RecordedAt),
    dir: Dir::Desc,
};
