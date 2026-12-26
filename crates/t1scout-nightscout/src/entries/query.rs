//! Nightscout entries query mapping: allow-list, `ns_entries` extension, kind hint, history builder.

use sqlx::FromRow;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use t1scout_core::entries::{EntryColumn, EntryKind, EntryTable};
use t1scout_core::query::{
    CmpOp, Column, ColumnDef, Dir, Field, FieldMap, Filter, InvalidQuery, Join, MAX_LIMIT,
    PageQuery, Query, QueryExtension, Shape, SortKey, Value, ValueType, Visibility,
    validate_delete,
};
use t1scout_core::time::EpochMillis;

use super::doc::{NsEntryRow, NsJoinRow};
use super::sql;

/// Filterable `ns_entries` columns. Nightscout names live in [`ENTRY_FIELDS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NsEntriesColumn {
    NsIdMatch,
    Identifier,
    Subject,
    ModifiedBy,
    App,
    IsReadOnly,
    ReadOnly,
    Readonly,
    ClientId,
    TypeText,
    SysTimeAt,
    DateStringAt,
    DirectionText,
}

impl Column for NsEntriesColumn {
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
            Self::ClientId => ColumnDef {
                sql: "n.client_id",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::TypeText => ColumnDef {
                sql: "n.type_text",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::SysTimeAt => ColumnDef {
                sql: "n.sys_time_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::DateStringAt => ColumnDef {
                sql: "n.date_string_at",
                ty: ValueType::Instant,
                nullable: true,
                shape: Shape::Plain,
            },
            Self::DirectionText => ColumnDef {
                sql: "n.direction_text",
                ty: ValueType::Text,
                nullable: true,
                shape: Shape::Plain,
            },
        }
    }
}

/// `LEFT JOIN ns_entries` on the core entry id.
pub(crate) struct NsEntriesExt;

const NS_COLUMNS: [NsEntriesColumn; 13] = [
    NsEntriesColumn::NsIdMatch,
    NsEntriesColumn::Identifier,
    NsEntriesColumn::Subject,
    NsEntriesColumn::ModifiedBy,
    NsEntriesColumn::App,
    NsEntriesColumn::IsReadOnly,
    NsEntriesColumn::ReadOnly,
    NsEntriesColumn::Readonly,
    NsEntriesColumn::ClientId,
    NsEntriesColumn::TypeText,
    NsEntriesColumn::SysTimeAt,
    NsEntriesColumn::DateStringAt,
    NsEntriesColumn::DirectionText,
];

impl QueryExtension for NsEntriesExt {
    type Base = EntryTable;
    const JOIN: Option<Join> = Some(Join {
        table: "ns_entries",
        alias: "n",
        key: "entry_id",
    });

    fn select() -> &'static str {
        ", n.ns_id AS ext_ns_id, n.id_kind AS ext_id_kind, n.identifier AS ext_identifier, \
         n.subject AS ext_subject, n.modified_by AS ext_modified_by, n.app AS ext_app, \
         n.is_read_only AS ext_is_read_only, n.read_only AS ext_read_only, n.readonly AS ext_readonly, \
         n.client_id AS ext_client_id, n.type_text AS ext_type_text, n.sys_time_at AS ext_sys_time_at, \
         n.date_string_at AS ext_date_string_at, n.direction_text AS ext_direction_text, \
         json(n.extra) AS ext_extra"
    }

    fn columns() -> &'static [Self::Column] {
        &NS_COLUMNS
    }

    type Column = NsEntriesColumn;
    type Row = NsJoinRow;
}

impl<'r> FromRow<'r, SqliteRow> for NsJoinRow {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        let ns_id: Option<String> = row.try_get("ext_ns_id")?;
        if ns_id.is_none() {
            return Ok(Self(None));
        }
        Ok(Self(Some(sql::ns_entry_row(row, "ext_")?)))
    }
}

/// Core or ns field of a Nightscout entries query.
pub(crate) type EntryField = Field<EntryColumn, NsEntriesColumn>;

/// Nightscout API names → [`EntryField`]. Exact, case-sensitive. Unknown → [`InvalidQuery::UnknownField`].
pub(crate) const ENTRY_FIELDS: FieldMap<EntryField> = FieldMap::new(&[
    ("date", Field::Core(EntryColumn::MeasuredAt)),
    ("dateString", Field::Ext(NsEntriesColumn::DateStringAt)),
    ("sysTime", Field::Ext(NsEntriesColumn::SysTimeAt)),
    ("type", Field::Ext(NsEntriesColumn::TypeText)),
    ("sgv", Field::Core(EntryColumn::SgvMgdl)),
    ("mbg", Field::Core(EntryColumn::MbgMgdl)),
    ("device", Field::Core(EntryColumn::Device)),
    ("utcOffset", Field::Core(EntryColumn::UtcOffsetMin)),
    ("srvModified", Field::Core(EntryColumn::ModifiedAt)),
    ("srvCreated", Field::Core(EntryColumn::ServerCreatedAt)),
    ("delta", Field::Core(EntryColumn::Delta)),
    ("filtered", Field::Core(EntryColumn::RawFiltered)),
    ("unfiltered", Field::Core(EntryColumn::RawUnfiltered)),
    ("trend", Field::Core(EntryColumn::Trend)),
    ("trendRate", Field::Core(EntryColumn::TrendRate)),
    ("noise", Field::Core(EntryColumn::Noise)),
    ("rssi", Field::Core(EntryColumn::Rssi)),
    ("slope", Field::Core(EntryColumn::CalSlope)),
    ("intercept", Field::Core(EntryColumn::CalIntercept)),
    ("scale", Field::Core(EntryColumn::CalScale)),
    ("isCalibration", Field::Core(EntryColumn::IsCalibration)),
    ("identifier", Field::Ext(NsEntriesColumn::Identifier)),
    ("_id", Field::Ext(NsEntriesColumn::NsIdMatch)),
    ("id", Field::Ext(NsEntriesColumn::ClientId)),
    ("app", Field::Ext(NsEntriesColumn::App)),
    ("subject", Field::Ext(NsEntriesColumn::Subject)),
    ("modifiedBy", Field::Ext(NsEntriesColumn::ModifiedBy)),
    ("isReadOnly", Field::Ext(NsEntriesColumn::IsReadOnly)),
    ("readOnly", Field::Ext(NsEntriesColumn::ReadOnly)),
    ("readonly", Field::Ext(NsEntriesColumn::Readonly)),
]);

/// v1 list default: newest `date` first. The engine appends `id DESC`.
pub(crate) const V1_DEFAULT_SORT: SortKey<EntryField> = SortKey {
    col: Field::Core(EntryColumn::MeasuredAt),
    dir: Dir::Desc,
};

/// v3 history: `srvModified` ascending. The engine appends `id ASC`.
pub(crate) const HISTORY_SORT: SortKey<EntryField> = SortKey {
    col: Field::Core(EntryColumn::ModifiedAt),
    dir: Dir::Asc,
};

fn top_terms(filter: &Filter<EntryField>) -> &[Filter<EntryField>] {
    match filter {
        Filter::And(children) => children,
        other => std::slice::from_ref(other),
    }
}

fn is_date_term(filter: &Filter<EntryField>) -> bool {
    match filter {
        Filter::Cmp { col, .. }
        | Filter::In { col, .. }
        | Filter::Regex { col, .. }
        | Filter::Exists { col, .. } => *col == Field::Core(EntryColumn::MeasuredAt),
        Filter::Not(_) | Filter::And(_) | Filter::Or(_) => false,
    }
}

fn type_strings(filter: &Filter<EntryField>) -> Option<Vec<&str>> {
    match filter {
        Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::TypeText),
            op: CmpOp::Eq,
            value: Value::Text(text),
        } => Some(vec![text.as_str()]),
        Filter::In {
            col: Field::Ext(NsEntriesColumn::TypeText),
            values,
            negated: false,
        } => {
            let mut out = Vec::with_capacity(values.len());
            for value in values {
                match value {
                    Value::Text(text) => out.push(text.as_str()),
                    _ => return None,
                }
            }
            Some(out)
        }
        Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::TypeText),
            op: CmpOp::Eq,
            ..
        } => None,
        _ => Some(Vec::new()),
    }
}

fn mapped_kinds(texts: &[&str]) -> Vec<Value> {
    let mut kinds: Vec<&'static str> = Vec::new();
    for text in texts {
        let kind = EntryKind::from_type_text(text).as_str();
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    kinds
        .into_iter()
        .map(|kind| Value::Text(kind.to_owned()))
        .collect()
}

fn kind_term(kinds: Vec<Value>) -> Option<Filter<EntryField>> {
    match kinds.as_slice() {
        [] => None,
        [one] => Some(Filter::Cmp {
            col: Field::Core(EntryColumn::Kind),
            op: CmpOp::Eq,
            value: one.clone(),
        }),
        _ => Some(Filter::In {
            col: Field::Core(EntryColumn::Kind),
            values: kinds,
            negated: false,
        }),
    }
}

/// Adds `kind` when the top-level conjunction has a string Eq/In on `type` and a `date` term.
///
/// Dedups mapped kinds. Adds no hint when that would break a filter cap. No hint unless every
/// Eq/In value on `type` is a string. Callers build the hinted [`Query`] / [`PageQuery`] /
/// delete filter and keep the original when that form fails its own `validate`.
pub(crate) fn with_kind_hint(filter: &Filter<EntryField>) -> Filter<EntryField> {
    let terms = top_terms(filter);
    if !terms.iter().any(is_date_term) {
        return filter.clone();
    }
    let mut texts: Vec<&str> = Vec::new();
    let mut saw_type = false;
    for term in terms {
        match type_strings(term) {
            None => return filter.clone(),
            Some(found) if !found.is_empty() || is_type_eq_or_in(term) => {
                if found.is_empty() && is_type_eq_or_in(term) {
                    return filter.clone();
                }
                if !found.is_empty() {
                    saw_type = true;
                    texts.extend(found);
                }
            }
            Some(_) => {}
        }
    }
    if !saw_type {
        return filter.clone();
    }
    let Some(kind) = kind_term(mapped_kinds(&texts)) else {
        return filter.clone();
    };
    let mut hinted_terms = terms.to_vec();
    hinted_terms.push(kind);
    let hinted = Filter::And(hinted_terms);
    if hinted.validate().is_ok() {
        hinted
    } else {
        filter.clone()
    }
}

fn top_term_is_cmp_or_in_on(term: &Filter<EntryField>, col: EntryField) -> bool {
    match term {
        Filter::Cmp { col: found, .. } | Filter::In { col: found, .. } => *found == col,
        Filter::Regex { .. }
        | Filter::Exists { .. }
        | Filter::Not(_)
        | Filter::And(_)
        | Filter::Or(_) => false,
    }
}

/// Top-level `dateString` Cmp/In without a top-level `date` Cmp/In: later pages keep the
/// `dateString` access path. Nested `Or` / `Not` terms do not count.
fn residual_leading_sort_for(filter: &Filter<EntryField>) -> bool {
    let terms = top_terms(filter);
    terms
        .iter()
        .any(|term| top_term_is_cmp_or_in_on(term, Field::Ext(NsEntriesColumn::DateStringAt)))
        && !terms
            .iter()
            .any(|term| top_term_is_cmp_or_in_on(term, Field::Core(EntryColumn::MeasuredAt)))
}

fn is_type_eq_or_in(filter: &Filter<EntryField>) -> bool {
    matches!(
        filter,
        Filter::Cmp {
            col: Field::Ext(NsEntriesColumn::TypeText),
            op: CmpOp::Eq,
            ..
        } | Filter::In {
            col: Field::Ext(NsEntriesColumn::TypeText),
            negated: false,
            ..
        }
    )
}

/// Search query after the kind hint. Used by the store and by EXPLAIN tests.
pub(crate) fn hinted_search_query(q: &Query<EntryField>) -> Query<EntryField> {
    let mut hinted = q.clone();
    hinted.filter = with_kind_hint(&q.filter);
    if hinted.validate().is_ok() {
        hinted
    } else {
        q.clone()
    }
}

/// Page query after the kind hint.
pub(crate) fn hinted_page_query(q: &PageQuery<EntryField>) -> PageQuery<EntryField> {
    let mut hinted = q.clone();
    hinted.filter = with_kind_hint(&q.filter);
    hinted.residual_leading_sort = residual_leading_sort_for(&hinted.filter);
    if hinted.validate().is_ok() {
        hinted
    } else {
        let mut original = q.clone();
        original.residual_leading_sort = residual_leading_sort_for(&original.filter);
        original
    }
}

/// Count filter after the kind hint.
pub(crate) fn hinted_count_filter(filter: &Filter<EntryField>) -> Filter<EntryField> {
    let hinted = with_kind_hint(filter);
    if hinted.validate().is_ok() {
        hinted
    } else {
        filter.clone()
    }
}

/// Delete filter after the kind hint. `max_rows` is the chunk size [`validate_delete`] checks.
pub(crate) fn hinted_delete_filter(
    filter: &Filter<EntryField>,
    max_rows: u32,
) -> Filter<EntryField> {
    let hinted = with_kind_hint(filter);
    if validate_delete(&hinted, max_rows).is_ok() {
        hinted
    } else {
        filter.clone()
    }
}

/// History query: `modified_at` present and compared, all rows, oldest stamp first.
pub(crate) fn history_query(
    since: EpochMillis,
    exclusive: bool,
    limit: u32,
) -> Result<Query<EntryField>, InvalidQuery> {
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(InvalidQuery::Limit);
    }
    Ok(Query {
        filter: Filter::And(vec![
            Filter::Exists {
                col: Field::Core(EntryColumn::ModifiedAt),
                exists: true,
            },
            Filter::Cmp {
                col: Field::Core(EntryColumn::ModifiedAt),
                op: if exclusive { CmpOp::Gt } else { CmpOp::Gte },
                value: Value::Instant(since),
            },
        ]),
        visibility: Visibility::All,
        sort: vec![HISTORY_SORT],
        limit,
        skip: 0,
    })
}

/// History [`PageQuery`]: same filter and sort as [`history_query`], client `limit`.
pub(crate) fn history_page_query(
    since: EpochMillis,
    exclusive: bool,
    limit: u32,
) -> Result<PageQuery<EntryField>, InvalidQuery> {
    let q = history_query(since, exclusive, limit)?;
    Ok(PageQuery {
        filter: q.filter,
        visibility: q.visibility,
        sort: q.sort,
        limit: q.limit,
        residual_leading_sort: false,
    })
}

/// Search hit: core row plus optional Nightscout companion.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsEntryHit {
    pub(crate) core: t1scout_core::entries::Entry,
    pub(crate) ns: Option<NsEntryRow>,
}

impl NsEntryHit {
    pub(crate) fn from_row((core, join): (t1scout_core::entries::Entry, NsJoinRow)) -> Self {
        Self { core, ns: join.0 }
    }
}
