//! Nightscout profile query mapping: the `ns_profile` extension of the core [`ProfileTable`].
//!
//! The search joins `profile` with `ns_profile` and decodes the `ns_profile` columns under the same unprefixed names
//! as the load by core ids ([`super::sql`]), so [`NsProfileRow`] serves both. None of them collides with a core
//! `profile` column.

use sqlx::sqlite::SqliteRow;
use sqlx::{FromRow, Row};
use t1scout_core::profile::{ProfileColumn, ProfileTable};
use t1scout_core::query::{Column, ColumnDef, Field, Join, QueryExtension, Shape, ValueType};

use super::NsProfileRow;

/// Filterable `ns_profile` columns: the `_id` order keys of the Nightscout tie rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NsProfileColumn {
    NsId,
    IdKind,
}

impl Column for NsProfileColumn {
    fn def(self) -> ColumnDef {
        match self {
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
        }
    }
}

/// `LEFT JOIN ns_profile` on the core profile id.
pub(crate) struct NsProfileExt;

const NS_COLUMNS: [NsProfileColumn; 2] = [NsProfileColumn::NsId, NsProfileColumn::IdKind];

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
