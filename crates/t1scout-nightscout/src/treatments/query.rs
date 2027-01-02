//! Nightscout treatments query mapping: allow-list and `ns_treatments` extension.

use sqlx::FromRow;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use t1scout_core::query::{
    Column, ColumnDef, Dir, Field, FieldMap, Join, QueryExtension, Shape, SortKey, ValueType,
    Visibility,
};
use t1scout_core::treatments::{Treatment, TreatmentColumn, TreatmentTable};

use super::doc::{NsJoinRow, NsTreatmentRow};
use crate::v1_query::{InstantSrc, V1Collection};

/// Filterable `ns_treatments` columns. Nightscout names live in [`TREATMENT_FIELDS`].
/// `ns_id`, `id_kind`, `client_ids_numeric` and `extra` are selected for decode and are not
/// filter columns (same as entries `ns_id` / `id_kind` / `extra`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NsTreatmentsColumn {
    NsIdMatch,
    Identifier,
    Subject,
    ModifiedBy,
    App,
    IsReadOnly,
    ReadOnly,
    Readonly,
    SyncIdentifier,
    ClientId,
    ClientUuid,
    NsclientId,
    PumpId,
    PumpSerial,
    PumpType,
    ProfilePlugin,
    IsAnnouncement,
    DateAt,
    UnitsText,
    PreBolusMin,
}

impl Column for NsTreatmentsColumn {
    fn def(self) -> ColumnDef {
        match self {
            Self::NsIdMatch => ColumnDef {
                sql: "n.ns_id_match",
                ty: ValueType::Text,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::Identifier => ColumnDef {
                sql: "n.identifier",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Subject => ColumnDef {
                sql: "n.subject",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::ModifiedBy => ColumnDef {
                sql: "n.modified_by",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::App => ColumnDef {
                sql: "n.app",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::IsReadOnly => ColumnDef {
                sql: "n.is_read_only",
                ty: ValueType::Bool,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::ReadOnly => ColumnDef {
                sql: "n.read_only",
                ty: ValueType::Bool,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::Readonly => ColumnDef {
                sql: "n.readonly",
                ty: ValueType::Bool,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::SyncIdentifier => ColumnDef {
                sql: "n.sync_identifier",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::ClientId => ColumnDef {
                sql: "n.client_id",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::ClientUuid => ColumnDef {
                sql: "n.client_uuid",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::NsclientId => ColumnDef {
                sql: "n.nsclient_id",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::PumpId => ColumnDef {
                sql: "n.pump_id",
                ty: ValueType::Integer,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::PumpSerial => ColumnDef {
                sql: "n.pump_serial",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::PumpType => ColumnDef {
                sql: "n.pump_type",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::ProfilePlugin => ColumnDef {
                sql: "n.profile_plugin",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::IsAnnouncement => ColumnDef {
                sql: "n.is_announcement",
                ty: ValueType::Bool,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::DateAt => ColumnDef {
                sql: "n.date_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::UnitsText => ColumnDef {
                sql: "n.units_text",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::PreBolusMin => ColumnDef {
                sql: "n.pre_bolus_min",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
        }
    }
}

/// `LEFT JOIN ns_treatments` on the core treatment id.
pub(crate) struct NsTreatmentsExt;

const NS_COLUMNS: [NsTreatmentsColumn; 20] = [
    NsTreatmentsColumn::NsIdMatch,
    NsTreatmentsColumn::Identifier,
    NsTreatmentsColumn::Subject,
    NsTreatmentsColumn::ModifiedBy,
    NsTreatmentsColumn::App,
    NsTreatmentsColumn::IsReadOnly,
    NsTreatmentsColumn::ReadOnly,
    NsTreatmentsColumn::Readonly,
    NsTreatmentsColumn::SyncIdentifier,
    NsTreatmentsColumn::ClientId,
    NsTreatmentsColumn::ClientUuid,
    NsTreatmentsColumn::NsclientId,
    NsTreatmentsColumn::PumpId,
    NsTreatmentsColumn::PumpSerial,
    NsTreatmentsColumn::PumpType,
    NsTreatmentsColumn::ProfilePlugin,
    NsTreatmentsColumn::IsAnnouncement,
    NsTreatmentsColumn::DateAt,
    NsTreatmentsColumn::UnitsText,
    NsTreatmentsColumn::PreBolusMin,
];

impl QueryExtension for NsTreatmentsExt {
    type Base = TreatmentTable;
    const JOIN: Option<Join> = Some(Join {
        table: "ns_treatments",
        alias: "n",
        key: "treatment_id",
    });

    fn select() -> &'static str {
        ", n.ns_id AS ext_ns_id, n.id_kind AS ext_id_kind, n.identifier AS ext_identifier, \
         n.subject AS ext_subject, n.modified_by AS ext_modified_by, n.app AS ext_app, \
         n.is_read_only AS ext_is_read_only, n.read_only AS ext_read_only, n.readonly AS ext_readonly, \
         n.sync_identifier AS ext_sync_identifier, n.client_id AS ext_client_id, \
         n.client_uuid AS ext_client_uuid, n.nsclient_id AS ext_nsclient_id, \
         n.client_ids_numeric AS ext_client_ids_numeric, n.pump_id AS ext_pump_id, \
         n.pump_serial AS ext_pump_serial, n.pump_type AS ext_pump_type, \
         n.profile_plugin AS ext_profile_plugin, n.is_announcement AS ext_is_announcement, \
         n.date_at AS ext_date_at, n.units_text AS ext_units_text, \
         n.pre_bolus_min AS ext_pre_bolus_min, json(n.extra) AS ext_extra"
    }

    fn columns() -> &'static [Self::Column] {
        &NS_COLUMNS
    }

    type Column = NsTreatmentsColumn;
    type Row = NsJoinRow;
}

impl<'r> FromRow<'r, SqliteRow> for NsJoinRow {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        let ns_id: Option<String> = row.try_get("ext_ns_id")?;
        if ns_id.is_none() {
            return Ok(Self(None));
        }
        Ok(Self(Some(NsTreatmentRow::from_row(row)?)))
    }
}

/// Core or ns field of a Nightscout treatments query.
pub(crate) type TreatmentField = Field<TreatmentColumn, NsTreatmentsColumn>;

/// Nightscout API names → [`TreatmentField`]. Exact, case-sensitive. Unknown → [`t1scout_core::query::InvalidQuery::UnknownField`].
/// `isValid` maps to the live expression; naming it also turns off the default hiding of soft-deleted rows.
pub(crate) const TREATMENT_FIELDS: FieldMap<TreatmentField> = FieldMap::new(&[
    ("created_at", Field::Core(TreatmentColumn::OccurredAt)),
    ("utcOffset", Field::Core(TreatmentColumn::UtcOffsetMin)),
    ("eventType", Field::Core(TreatmentColumn::EventType)),
    ("insulin", Field::Core(TreatmentColumn::Insulin)),
    ("carbs", Field::Core(TreatmentColumn::Carbs)),
    ("fat", Field::Core(TreatmentColumn::Fat)),
    ("protein", Field::Core(TreatmentColumn::Protein)),
    ("duration", Field::Core(TreatmentColumn::DurationMin)),
    ("rate", Field::Core(TreatmentColumn::Rate)),
    ("percent", Field::Core(TreatmentColumn::Percent)),
    ("absolute", Field::Core(TreatmentColumn::Absolute)),
    ("relative", Field::Core(TreatmentColumn::Relative)),
    ("notes", Field::Core(TreatmentColumn::Notes)),
    ("enteredBy", Field::Core(TreatmentColumn::Author)),
    ("glucose", Field::Core(TreatmentColumn::Glucose)),
    ("glucoseType", Field::Core(TreatmentColumn::GlucoseSource)),
    ("targetTop", Field::Core(TreatmentColumn::TargetTop)),
    ("targetBottom", Field::Core(TreatmentColumn::TargetBottom)),
    ("profile", Field::Core(TreatmentColumn::ProfileName)),
    ("srvModified", Field::Core(TreatmentColumn::ModifiedAt)),
    ("srvCreated", Field::Core(TreatmentColumn::ServerCreatedAt)),
    ("isValid", Field::Core(TreatmentColumn::IsLive)),
    ("_id", Field::Ext(NsTreatmentsColumn::NsIdMatch)),
    ("identifier", Field::Ext(NsTreatmentsColumn::Identifier)),
    ("subject", Field::Ext(NsTreatmentsColumn::Subject)),
    ("modifiedBy", Field::Ext(NsTreatmentsColumn::ModifiedBy)),
    ("app", Field::Ext(NsTreatmentsColumn::App)),
    ("isReadOnly", Field::Ext(NsTreatmentsColumn::IsReadOnly)),
    ("readOnly", Field::Ext(NsTreatmentsColumn::ReadOnly)),
    ("readonly", Field::Ext(NsTreatmentsColumn::Readonly)),
    (
        "syncIdentifier",
        Field::Ext(NsTreatmentsColumn::SyncIdentifier),
    ),
    ("id", Field::Ext(NsTreatmentsColumn::ClientId)),
    ("uuid", Field::Ext(NsTreatmentsColumn::ClientUuid)),
    ("NSCLIENT_ID", Field::Ext(NsTreatmentsColumn::NsclientId)),
    ("pumpId", Field::Ext(NsTreatmentsColumn::PumpId)),
    ("pumpSerial", Field::Ext(NsTreatmentsColumn::PumpSerial)),
    ("pumpType", Field::Ext(NsTreatmentsColumn::PumpType)),
    (
        "profilePlugin",
        Field::Ext(NsTreatmentsColumn::ProfilePlugin),
    ),
    (
        "isAnnouncement",
        Field::Ext(NsTreatmentsColumn::IsAnnouncement),
    ),
    ("date", Field::Ext(NsTreatmentsColumn::DateAt)),
    ("units", Field::Ext(NsTreatmentsColumn::UnitsText)),
    ("preBolus", Field::Ext(NsTreatmentsColumn::PreBolusMin)),
]);

/// v1 list default: newest `created_at` first. The engine appends `id DESC`.
pub(crate) const V1_DEFAULT_SORT: SortKey<TreatmentField> = SortKey {
    col: Field::Core(TreatmentColumn::OccurredAt),
    dir: Dir::Desc,
};

/// Search hit: core row plus optional Nightscout companion.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsTreatmentHit {
    pub(crate) core: Treatment,
    pub(crate) ns: Option<NsTreatmentRow>,
}

impl NsTreatmentHit {
    pub(crate) fn from_row((core, join): (Treatment, NsJoinRow)) -> Self {
        Self { core, ns: join.0 }
    }
}

/// v1 `find` names → [`TreatmentField`] and the Instant fields of a treatment, for [`crate::v1_query::build_find`].
/// `eventType`, `notes` and `enteredBy` take a `/pattern/flags` value as a regular expression (v1-treatments-005).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 treatments read")
)]
pub(crate) const TREATMENTS: V1Collection<TreatmentField> = V1Collection {
    fields: &TREATMENT_FIELDS,
    slash_regex: &["eventType", "notes", "enteredBy"],
    default_visibility: Visibility::Live,
    date_field: "created_at",
    date_col: Field::Core(TreatmentColumn::OccurredAt),
    date_string_field: None,
    id_col: Field::Ext(NsTreatmentsColumn::NsIdMatch),
    identifier_col: Some(Field::Ext(NsTreatmentsColumn::Identifier)),
    instant_src: &[
        ("created_at", InstantSrc::NsDate),
        ("date", InstantSrc::NsNumber),
        ("srvModified", InstantSrc::NsNumber),
        ("srvCreated", InstantSrc::NsNumber),
    ],
};
