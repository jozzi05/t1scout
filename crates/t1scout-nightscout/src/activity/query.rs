//! Nightscout activity query mapping: allow-list, `ns_activity` extension, v1 collection, default sort.
//!
//! Only modelled columns are filterable. `identifier`, `timeStamp`, `class` and every other key kept in `extra`
//! are not mapped and answer [`InvalidQuery::UnknownField`](t1scout_core::query::InvalidQuery::UnknownField):
//! nothing filters on `extra` (ADR 0006 §2).

use sqlx::sqlite::SqliteRow;
use sqlx::{FromRow, Row};
use t1scout_core::activity::{Activity, ActivityColumn, ActivityTable};
use t1scout_core::query::{
    Column, ColumnDef, Dir, Field, FieldMap, Join, QueryExtension, Shape, SortKey, ValueType,
    Visibility,
};

use super::doc::NsActivityRow;
use crate::v1_query::{InstantSrc, V1Collection};

/// Filterable `ns_activity` columns. Nightscout names live in [`ACTIVITY_FIELDS`]. `ns_id`, `id_kind` and `extra`
/// are selected for decode and are not filter columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NsActivityColumn {
    NsIdMatch,
}

impl Column for NsActivityColumn {
    fn def(self) -> ColumnDef {
        match self {
            Self::NsIdMatch => ColumnDef {
                sql: "n.ns_id_match",
                ty: ValueType::Text,
                nullable: false,
                shape: Shape::Plain,
            },
        }
    }
}

const NS_COLUMNS: [NsActivityColumn; 1] = [NsActivityColumn::NsIdMatch];

/// `LEFT JOIN ns_activity` on the core activity id.
pub(crate) struct NsActivityExt;

impl QueryExtension for NsActivityExt {
    type Base = ActivityTable;
    const JOIN: Option<Join> = Some(Join {
        table: "ns_activity",
        alias: "n",
        key: "activity_id",
    });

    fn select() -> &'static str {
        ", n.ns_id AS ext_ns_id, n.id_kind AS ext_id_kind, json(n.extra) AS ext_extra"
    }

    fn columns() -> &'static [Self::Column] {
        &NS_COLUMNS
    }

    type Column = NsActivityColumn;
    type Row = NsActivityJoin;
}

/// Extension row of a search: `None` when the core row has no ns row (`ext_ns_id` is NULL).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NsActivityJoin(pub(crate) Option<NsActivityRow>);

impl<'r> FromRow<'r, SqliteRow> for NsActivityJoin {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        if row.try_get::<Option<String>, _>("ext_ns_id")?.is_none() {
            return Ok(Self(None));
        }
        Ok(Self(Some(NsActivityRow::from_row(row)?)))
    }
}

/// Search hit: core row plus the optional Nightscout companion.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsActivityHit {
    pub(crate) core: Activity,
    pub(crate) ns: Option<NsActivityRow>,
}

impl NsActivityHit {
    pub(crate) fn from_row((core, join): (Activity, NsActivityJoin)) -> Self {
        Self { core, ns: join.0 }
    }
}

/// Core or ns field of a Nightscout activity query.
pub(crate) type NsActivityField = Field<ActivityColumn, NsActivityColumn>;

/// Nightscout API names → [`NsActivityField`]. Exact, case-sensitive. Unknown → 400. Numbers and `isValid`
/// compare typed. `isValid` maps to the live expression.
pub(crate) const ACTIVITY_FIELDS: FieldMap<NsActivityField> = FieldMap::new(&[
    ("created_at", Field::Core(ActivityColumn::OccurredAt)),
    ("type", Field::Core(ActivityColumn::Kind)),
    ("bpm", Field::Core(ActivityColumn::Bpm)),
    ("steps", Field::Core(ActivityColumn::Steps)),
    ("accuracy", Field::Core(ActivityColumn::Accuracy)),
    ("heartrate", Field::Core(ActivityColumn::Heartrate)),
    ("enteredBy", Field::Core(ActivityColumn::Author)),
    ("isValid", Field::Core(ActivityColumn::IsLive)),
    ("_id", Field::Ext(NsActivityColumn::NsIdMatch)),
]);

/// v1 `find` names → [`NsActivityField`] and the Instant fields of an activity, for
/// [`crate::v1_query::build_find`]. Soft-deleted rows are listed by default (v1-activity-005). A UUID `_id` is a
/// plain match: activity has no `identifier` column (v1-activity-009-uuid).
pub(crate) const ACTIVITY: V1Collection<NsActivityField> = V1Collection {
    fields: &ACTIVITY_FIELDS,
    slash_regex: &[],
    default_visibility: Visibility::All,
    date_field: "created_at",
    date_col: Field::Core(ActivityColumn::OccurredAt),
    date_string_field: None,
    id_col: Field::Ext(NsActivityColumn::NsIdMatch),
    identifier_col: None,
    instant_src: &[("created_at", InstantSrc::NsDate)],
};

/// v1 list default: newest `created_at` first. The engine appends `id DESC`.
pub(crate) const V1_DEFAULT_SORT: SortKey<NsActivityField> = SortKey {
    col: Field::Core(ActivityColumn::OccurredAt),
    dir: Dir::Desc,
};
