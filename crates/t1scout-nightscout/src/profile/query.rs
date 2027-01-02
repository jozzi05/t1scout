//! Nightscout profile query mapping: the `ns_profile` extension of the core [`ProfileTable`].
//!
//! The search joins `profile` with `ns_profile` and decodes the `ns_profile` columns under the same unprefixed names
//! as the load by core ids ([`super::sql`]), so [`NsProfileRow`] serves both. None of them collides with a core
//! `profile` column.

use sqlx::sqlite::SqliteRow;
use sqlx::{FromRow, Row};
use t1scout_core::profile::{ProfileColumn, ProfileTable};
use t1scout_core::query::{
    Column, ColumnDef, Dir, Field, FieldMap, Join, QueryExtension, Shape, SortKey, ValueType,
    Visibility,
};

use super::NsProfileRow;
use crate::v1_query::{InstantSrc, V1Collection};

/// Filterable `ns_profile` columns. Nightscout names live in [`PROFILE_FIELDS`]. `ns_id` and `id_kind` are the `_id`
/// order keys of the Nightscout tie rule; they have no Nightscout API name of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NsProfileColumn {
    NsIdMatch,
    NsId,
    IdKind,
    Identifier,
    UnitsText,
    App,
    Subject,
    ModifiedBy,
    IsReadOnly,
    ReadOnly,
    Readonly,
}

impl Column for NsProfileColumn {
    fn def(self) -> ColumnDef {
        let (sql, ty, nullable) = match self {
            Self::NsIdMatch => ("n.ns_id_match", ValueType::Text, false),
            Self::NsId => ("n.ns_id", ValueType::Text, false),
            Self::IdKind => ("n.id_kind", ValueType::Integer, false),
            Self::Identifier => ("n.identifier", ValueType::Text, true),
            Self::UnitsText => ("n.units_text", ValueType::Text, true),
            Self::App => ("n.app", ValueType::Text, true),
            Self::Subject => ("n.subject", ValueType::Text, true),
            Self::ModifiedBy => ("n.modified_by", ValueType::Text, true),
            Self::IsReadOnly => ("n.is_read_only", ValueType::Bool, true),
            Self::ReadOnly => ("n.read_only", ValueType::Bool, true),
            Self::Readonly => ("n.readonly", ValueType::Bool, true),
        };
        ColumnDef {
            sql,
            ty,
            nullable,
            shape: Shape::Plain,
        }
    }
}

/// `LEFT JOIN ns_profile` on the core profile id.
pub(crate) struct NsProfileExt;

const NS_COLUMNS: [NsProfileColumn; 11] = [
    NsProfileColumn::NsIdMatch,
    NsProfileColumn::NsId,
    NsProfileColumn::IdKind,
    NsProfileColumn::Identifier,
    NsProfileColumn::UnitsText,
    NsProfileColumn::App,
    NsProfileColumn::Subject,
    NsProfileColumn::ModifiedBy,
    NsProfileColumn::IsReadOnly,
    NsProfileColumn::ReadOnly,
    NsProfileColumn::Readonly,
];

impl QueryExtension for NsProfileExt {
    type Base = ProfileTable;
    const JOIN: Option<Join> = Some(Join {
        table: "ns_profile",
        alias: "n",
        key: "profile_id",
    });

    fn select() -> &'static str {
        ", n.profile_id, n.ns_id, n.id_kind, n.identifier, n.subject, n.modified_by, n.app, \
         n.is_read_only, n.read_only, n.readonly, n.units_text, json(n.extra) AS extra"
    }

    fn columns() -> &'static [Self::Column] {
        &NS_COLUMNS
    }

    type Column = NsProfileColumn;
    type Row = NsProfileJoinRow;
}

/// Query-engine extension row. `None` when the core profile has no `ns_profile` row (`ns_id` is `NOT NULL`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NsProfileJoinRow(pub(crate) Option<NsProfileRow>);

impl<'r> FromRow<'r, SqliteRow> for NsProfileJoinRow {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        let ns_id: Option<String> = row.try_get("ns_id")?;
        if ns_id.is_none() {
            return Ok(Self(None));
        }
        Ok(Self(Some(NsProfileRow::from_row(row)?)))
    }
}

/// Core or ns field of a Nightscout profile query.
pub(crate) type ProfileField = Field<ProfileColumn, NsProfileColumn>;

/// Nightscout's profile order (`startDate` DESC, `_id` DESC) as SQL keys: `valid_from` DESC, `id_kind` ASC
/// (ObjectIds before strings), `ns_id` DESC; the engine appends the core id DESC. Used where the whole order must
/// be in SQL (the prune boundary); the list reads search in core order and [`super::rank`] instead.
pub(crate) const PROFILE_V1_DEFAULT_SORT: [SortKey<ProfileField>; 3] = [
    SortKey {
        col: Field::Core(ProfileColumn::ValidFrom),
        dir: Dir::Desc,
    },
    SortKey {
        col: Field::Ext(NsProfileColumn::IdKind),
        dir: Dir::Asc,
    },
    SortKey {
        col: Field::Ext(NsProfileColumn::NsId),
        dir: Dir::Desc,
    },
];

/// Nightscout API names → [`ProfileField`], modelled columns only (ADR 0006 decision 4). Exact, case-sensitive.
/// `loopSettings.*`, `utcOffset`, `dateString`, `enteredBy`, `store.*` and every other `extra` key are unknown →
/// [`t1scout_core::query::InvalidQuery::UnknownField`]. `isValid` maps to the live expression; naming it also
/// turns off the default hiding of soft-deleted rows. `units` is the value as sent, as Nightscout compares it.
pub(crate) const PROFILE_FIELDS: FieldMap<ProfileField> = FieldMap::new(&[
    ("startDate", Field::Core(ProfileColumn::ValidFrom)),
    ("created_at", Field::Core(ProfileColumn::RecordedAt)),
    ("defaultProfile", Field::Core(ProfileColumn::DefaultStore)),
    ("srvModified", Field::Core(ProfileColumn::ModifiedAt)),
    ("srvCreated", Field::Core(ProfileColumn::ServerCreatedAt)),
    ("isValid", Field::Core(ProfileColumn::IsLive)),
    ("_id", Field::Ext(NsProfileColumn::NsIdMatch)),
    ("identifier", Field::Ext(NsProfileColumn::Identifier)),
    ("units", Field::Ext(NsProfileColumn::UnitsText)),
    ("app", Field::Ext(NsProfileColumn::App)),
    ("subject", Field::Ext(NsProfileColumn::Subject)),
    ("modifiedBy", Field::Ext(NsProfileColumn::ModifiedBy)),
    ("isReadOnly", Field::Ext(NsProfileColumn::IsReadOnly)),
    ("readOnly", Field::Ext(NsProfileColumn::ReadOnly)),
    ("readonly", Field::Ext(NsProfileColumn::Readonly)),
]);

/// `/profiles` `find` (v1-profile-005…008): the 4-day window on `startDate` unless `startDate` or `_id` is
/// constrained, a UUID `_id` rewritten to `identifier` (v1-query-071), soft-deleted rows hidden unless `isValid` asks.
pub(crate) const PROFILES: V1Collection<ProfileField> = V1Collection {
    fields: &PROFILE_FIELDS,
    slash_regex: &[],
    default_visibility: Visibility::Live,
    date_field: "startDate",
    date_col: Field::Core(ProfileColumn::ValidFrom),
    date_string_field: None,
    id_col: Field::Ext(NsProfileColumn::NsIdMatch),
    identifier_col: Some(Field::Ext(NsProfileColumn::Identifier)),
    instant_src: &[
        ("startDate", InstantSrc::NsDate),
        ("created_at", InstantSrc::NsDate),
        ("srvModified", InstantSrc::NsNumber),
        ("srvCreated", InstantSrc::NsNumber),
    ],
};
