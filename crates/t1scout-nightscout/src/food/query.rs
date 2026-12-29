//! Nightscout food query mapping: allow-list, `ns_food` extension, and the v3 default sort.
//!
//! Unknown Nightscout names, `foods`, `device` and any `extra` key answer
//! [`t1scout_core::query::InvalidQuery::UnknownField`] in [`FOOD_FIELDS`] before any SQL runs.
//! Search joins `food` with `ns_food`. The default order spans columns no index can serve; at
//! single-user scale the AAPS `limit=1000` read is a full scan plus a temp B-tree. This slice
//! adds no index for it.

use sqlx::FromRow;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use t1scout_core::food::{FoodColumn, FoodTable};
use t1scout_core::query::{
    Column, ColumnDef, Dir, Field, FieldMap, Join, QueryExtension, Shape, SortKey, ValueType,
};

use super::doc::NsFoodJoinRow;
use super::sql;

/// Filterable `ns_food` columns. Nightscout names live in [`FOOD_FIELDS`]. `id_kind` and `ns_id`
/// are sort keys of [`FOOD_V3_DEFAULT_SORT`]; they have no Nightscout API name of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NsFoodColumn {
    NsIdMatch,
    NsId,
    IdKind,
    Identifier,
    DateAt,
    App,
    Subject,
    ModifiedBy,
    IsReadOnly,
    ReadOnly,
    Readonly,
}

impl Column for NsFoodColumn {
    fn def(self) -> ColumnDef {
        match self {
            Self::NsIdMatch => ColumnDef {
                sql: "n.ns_id_match",
                ty: ValueType::Text,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::NsId => ColumnDef {
                sql: "n.ns_id",
                ty: ValueType::Text,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::IdKind => ColumnDef {
                sql: "n.id_kind",
                ty: ValueType::Integer,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::Identifier => ColumnDef {
                sql: "n.identifier",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::DateAt => ColumnDef {
                sql: "n.date_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::App => ColumnDef {
                sql: "n.app",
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
        }
    }
}

/// `LEFT JOIN ns_food` on the core food id.
pub(crate) struct NsFoodExt;

const NS_COLUMNS: [NsFoodColumn; 11] = [
    NsFoodColumn::NsIdMatch,
    NsFoodColumn::NsId,
    NsFoodColumn::IdKind,
    NsFoodColumn::Identifier,
    NsFoodColumn::DateAt,
    NsFoodColumn::App,
    NsFoodColumn::Subject,
    NsFoodColumn::ModifiedBy,
    NsFoodColumn::IsReadOnly,
    NsFoodColumn::ReadOnly,
    NsFoodColumn::Readonly,
];

impl QueryExtension for NsFoodExt {
    type Base = FoodTable;
    const JOIN: Option<Join> = Some(Join {
        table: "ns_food",
        alias: "n",
        key: "food_id",
    });

    fn select() -> &'static str {
        ", n.ns_id AS ext_ns_id, n.id_kind AS ext_id_kind, n.identifier AS ext_identifier, \
         n.date_at AS ext_date_at, n.app AS ext_app, n.subject AS ext_subject, \
         n.modified_by AS ext_modified_by, n.is_read_only AS ext_is_read_only, \
         n.read_only AS ext_read_only, n.readonly AS ext_readonly, json(n.extra) AS ext_extra"
    }

    fn columns() -> &'static [Self::Column] {
        &NS_COLUMNS
    }

    type Column = NsFoodColumn;
    type Row = NsFoodJoinRow;
}

impl<'r> FromRow<'r, SqliteRow> for NsFoodJoinRow {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        let ns_id: Option<String> = row.try_get("ext_ns_id")?;
        if ns_id.is_none() {
            return Ok(Self(None));
        }
        Ok(Self(Some(sql::ns_food_row(row, "ext_")?)))
    }
}

/// Core or ns field of a Nightscout food query.
pub(crate) type FoodField = Field<FoodColumn, NsFoodColumn>;

/// Nightscout API names → [`FoodField`]. Exact, case-sensitive.
/// Unknown → [`t1scout_core::query::InvalidQuery::UnknownField`].
pub(crate) const FOOD_FIELDS: FieldMap<FoodField> = FieldMap::new(&[
    ("type", Field::Core(FoodColumn::Kind)),
    ("created_at", Field::Core(FoodColumn::OccurredAt)),
    ("utcOffset", Field::Core(FoodColumn::UtcOffsetMin)),
    ("name", Field::Core(FoodColumn::Name)),
    ("category", Field::Core(FoodColumn::Category)),
    ("subcategory", Field::Core(FoodColumn::Subcategory)),
    ("portion", Field::Core(FoodColumn::Portion)),
    ("unit", Field::Core(FoodColumn::Unit)),
    ("carbs", Field::Core(FoodColumn::Carbs)),
    ("fat", Field::Core(FoodColumn::Fat)),
    ("protein", Field::Core(FoodColumn::Protein)),
    ("energy", Field::Core(FoodColumn::Energy)),
    ("gi", Field::Core(FoodColumn::Gi)),
    ("hidden", Field::Core(FoodColumn::Hidden)),
    ("hideafteruse", Field::Core(FoodColumn::HideAfterUse)),
    ("position", Field::Core(FoodColumn::Position)),
    ("srvModified", Field::Core(FoodColumn::ModifiedAt)),
    ("identifier", Field::Ext(NsFoodColumn::Identifier)),
    ("_id", Field::Ext(NsFoodColumn::NsIdMatch)),
    ("date", Field::Ext(NsFoodColumn::DateAt)),
    ("app", Field::Ext(NsFoodColumn::App)),
    ("subject", Field::Ext(NsFoodColumn::Subject)),
    ("modifiedBy", Field::Ext(NsFoodColumn::ModifiedBy)),
    ("isReadOnly", Field::Ext(NsFoodColumn::IsReadOnly)),
    ("readOnly", Field::Ext(NsFoodColumn::ReadOnly)),
    ("readonly", Field::Ext(NsFoodColumn::Readonly)),
]);

/// v3 search default: `identifier`, `created_at`, `date`, then `_id` as `(id_kind DESC, ns_id ASC)`
/// (strings before ObjectIds). NULLs first on `identifier`, `created_at`, `date`; a food with no
/// Nightscout row (no `_id`) sorts after the others in its tie. The engine appends core `id ASC`.
pub(crate) const FOOD_V3_DEFAULT_SORT: &[SortKey<FoodField>] = &[
    SortKey {
        col: Field::Ext(NsFoodColumn::Identifier),
        dir: Dir::Asc,
    },
    SortKey {
        col: Field::Core(FoodColumn::OccurredAt),
        dir: Dir::Asc,
    },
    SortKey {
        col: Field::Ext(NsFoodColumn::DateAt),
        dir: Dir::Asc,
    },
    SortKey {
        col: Field::Ext(NsFoodColumn::IdKind),
        dir: Dir::Desc,
    },
    SortKey {
        col: Field::Ext(NsFoodColumn::NsId),
        dir: Dir::Asc,
    },
];
