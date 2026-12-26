//! SQLite fixture for query execution tests: tables, rows, and search helpers.

use sqlx::{FromRow, Row, SqliteConnection, sqlite::SqliteRow};

use super::columns::{FixtureColumn, FixtureExtColumn};
use crate::id::{CoreId, IdSource};
use crate::number::FiniteF64;
use crate::query::{
    DEFAULT_STATEMENT_BUDGET, Dir, Field, Filter, Join, NoExt, Query, QueryExtension, SortKey,
    Table, Visibility,
};
use crate::test_db::{self, TestDb};
use crate::time::EpochMillis;

pub const T: i64 = 1_768_464_000_000;

pub const FIXTURE_SQL: &str = "
CREATE TABLE fixture_items (id BLOB PRIMARY KEY CHECK (length(id) = 16), modified_at INTEGER, deleted_at INTEGER,
  measured_at INTEGER NOT NULL, kind TEXT CHECK (kind IN ('sgv','mbg','cal','other')), glucose REAL,
  trend INTEGER, device TEXT, is_cal INTEGER CHECK (is_cal IN (0,1))) STRICT;
CREATE INDEX fixture_items_measured_at ON fixture_items(measured_at, id);
CREATE INDEX fixture_items_kind_measured_at ON fixture_items(kind, measured_at, id);
CREATE TABLE fixture_ext (item_id BLOB PRIMARY KEY REFERENCES fixture_items(id) ON DELETE CASCADE,
  ext_id TEXT NOT NULL, client_id TEXT, date_string_at INTEGER, extra BLOB) STRICT;
CREATE INDEX fixture_ext_client_id ON fixture_ext(client_id) WHERE client_id IS NOT NULL;
CREATE INDEX fixture_ext_date_string ON fixture_ext(date_string_at) WHERE date_string_at IS NOT NULL;
CREATE TABLE fixture_parts (item_id BLOB NOT NULL REFERENCES fixture_items(id) ON DELETE CASCADE,
  position INTEGER NOT NULL, value REAL, PRIMARY KEY (item_id, position)) STRICT;
";

/// Core fixture table.
pub struct FixtureTable;

impl Table for FixtureTable {
    const TABLE: &'static str = "fixture_items";
    const FROM: &'static str = "fixture_items i";
    const ID: &'static str = "i.id";
    const DELETED_AT: &'static str = "i.deleted_at";
    const MODIFIED_AT: &'static str = "i.modified_at";
    const COLLECTION: crate::change_feed::Collection = crate::change_feed::Collection::Entries;

    fn select() -> &'static str {
        "id, modified_at, deleted_at, measured_at, kind, glucose, trend, device, is_cal"
    }

    fn columns() -> &'static [Self::Column] {
        &[
            FixtureColumn::MeasuredAt,
            FixtureColumn::Kind,
            FixtureColumn::Glucose,
            FixtureColumn::Trend,
            FixtureColumn::Device,
            FixtureColumn::IsCal,
            FixtureColumn::DeletedAt,
            FixtureColumn::IsLive,
            FixtureColumn::HasParts,
        ]
    }

    type Column = FixtureColumn;
    type Row = FixtureRow;
}

/// Extension fixture (`fixture_ext`).
pub struct FixtureExt;

impl QueryExtension for FixtureExt {
    type Base = FixtureTable;
    const JOIN: Option<Join> = Some(Join {
        table: "fixture_ext",
        alias: "x",
        key: "item_id",
    });

    fn select() -> &'static str {
        ", x.ext_id AS ext_ext_id, x.client_id AS ext_client_id, x.date_string_at AS ext_date_string_at"
    }

    fn columns() -> &'static [Self::Column] {
        &[
            FixtureExtColumn::ExtId,
            FixtureExtColumn::ClientId,
            FixtureExtColumn::DateStringAt,
        ]
    }

    type Column = FixtureExtColumn;
    type Row = FixtureExtRow;
}

#[derive(Debug, Clone, PartialEq)]
pub struct FixtureRow {
    pub id: CoreId,
    pub measured_at: i64,
    pub kind: Option<String>,
    pub glucose: Option<f64>,
    pub trend: Option<i64>,
    pub device: Option<String>,
    pub is_cal: Option<bool>,
    pub deleted_at: Option<i64>,
}

impl<'r> FromRow<'r, SqliteRow> for FixtureRow {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        let id_bytes: [u8; 16] = row.try_get("id")?;
        Ok(Self {
            id: CoreId::from_bytes(id_bytes),
            measured_at: row.try_get("measured_at")?,
            kind: row.try_get("kind")?,
            glucose: row.try_get("glucose")?,
            trend: row.try_get("trend")?,
            device: row.try_get("device")?,
            is_cal: row.try_get("is_cal")?,
            deleted_at: row.try_get("deleted_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FixtureExtRow {
    pub ext_id: Option<String>,
    pub client_id: Option<String>,
    pub date_string_at: Option<i64>,
}

impl FixtureExtRow {
    pub fn present(&self) -> bool {
        self.ext_id.is_some()
    }
}

impl<'r> FromRow<'r, SqliteRow> for FixtureExtRow {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        let ext_id: Option<String> = row.try_get("ext_ext_id")?;
        if ext_id.is_none() {
            return Ok(Self {
                ext_id: None,
                client_id: None,
                date_string_at: None,
            });
        }
        Ok(Self {
            ext_id,
            client_id: row.try_get("ext_client_id")?,
            date_string_at: row.try_get("ext_date_string_at")?,
        })
    }
}

pub type CoreField = Field<FixtureColumn, crate::query::NoColumn>;
pub type ExtField = Field<FixtureColumn, FixtureExtColumn>;

pub fn ext_col(col: FixtureExtColumn) -> ExtField {
    Field::Ext(col)
}

pub fn ext_core_col(col: FixtureColumn) -> ExtField {
    Field::Core(col)
}

pub fn map_core_filter(filter: Filter<FixtureColumn>) -> Filter<CoreField> {
    match filter {
        Filter::Cmp { col, op, value } => Filter::Cmp {
            col: Field::Core(col),
            op,
            value,
        },
        Filter::In {
            col,
            values,
            negated,
        } => Filter::In {
            col: Field::Core(col),
            values,
            negated,
        },
        Filter::Regex { col, pattern } => Filter::Regex {
            col: Field::Core(col),
            pattern,
        },
        Filter::Exists { col, exists } => Filter::Exists {
            col: Field::Core(col),
            exists,
        },
        Filter::Not(inner) => Filter::Not(Box::new(map_core_filter(*inner))),
        Filter::And(children) => Filter::And(children.into_iter().map(map_core_filter).collect()),
        Filter::Or(children) => Filter::Or(children.into_iter().map(map_core_filter).collect()),
    }
}

pub fn default_core_query(filter: Filter<FixtureColumn>) -> Query<CoreField> {
    Query {
        filter: map_core_filter(filter),
        visibility: Visibility::Live,
        sort: vec![SortKey {
            col: Field::Core(FixtureColumn::MeasuredAt),
            dir: Dir::Asc,
        }],
        limit: 1000,
        skip: 0,
    }
}

pub fn default_ext_query(filter: Filter<ExtField>) -> Query<ExtField> {
    Query {
        filter,
        visibility: Visibility::Live,
        sort: vec![SortKey {
            col: Field::Core(FixtureColumn::MeasuredAt),
            dir: Dir::Asc,
        }],
        limit: 1000,
        skip: 0,
    }
}

pub struct Fixture {
    pub db: TestDb,
    pub ids: [CoreId; 7],
}

impl Fixture {
    pub fn id(&self, row: usize) -> CoreId {
        self.ids[row - 1]
    }

    pub fn rows_of(&self, ids: &[CoreId]) -> Vec<usize> {
        ids.iter()
            .map(|id| {
                self.ids
                    .iter()
                    .position(|known| known == id)
                    .map(|i| i + 1)
                    .expect("row id from fixture")
            })
            .collect()
    }
}

pub async fn open_empty() -> TestDb {
    test_db::open().await
}

pub async fn install_schema(conn: &mut SqliteConnection) {
    sqlx::raw_sql(FIXTURE_SQL)
        .execute(&mut *conn)
        .await
        .expect("fixture schema");
}

pub async fn open_fixture() -> Fixture {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    install_schema(&mut conn).await;
    let ids = insert_seven(&mut conn).await;
    drop(conn);
    Fixture { db, ids }
}

async fn insert_seven(conn: &mut SqliteConnection) -> [CoreId; 7] {
    let source = IdSource::sequence(T as u64, 1);
    let mut ids = [CoreId::from_bytes([0; 16]); 7];
    for slot in &mut ids {
        *slot = source.next_id();
    }

    insert_item(
        conn,
        ids[0],
        T,
        Some("sgv"),
        Some(100.0),
        Some(4),
        Some("Site Change"),
        Some(0),
        None,
    )
    .await;
    insert_ext(conn, ids[0], "e1", Some("c1"), Some(T)).await;
    insert_part(conn, ids[0], 1, 1.0).await;

    insert_item(
        conn,
        ids[1],
        T + 1,
        Some("sgv"),
        Some(120.5),
        None,
        Some("site change"),
        None,
        None,
    )
    .await;
    insert_ext(conn, ids[1], "e2", None, None).await;

    insert_item(
        conn,
        ids[2],
        T + 2,
        Some("mbg"),
        Some(99.0),
        Some(-1),
        Some("a"),
        Some(1),
        None,
    )
    .await;
    insert_ext(conn, ids[2], "e3", Some("c3"), Some(T + 2)).await;
    insert_part(conn, ids[2], 1, 1.0).await;
    insert_part(conn, ids[2], 2, 2.0).await;

    insert_item(
        conn,
        ids[3],
        T + 2,
        Some("cal"),
        None,
        Some(0),
        Some("a\0b"),
        None,
        None,
    )
    .await;
    insert_ext(conn, ids[3], "e4", None, None).await;

    insert_item(
        conn,
        ids[4],
        T + 3,
        Some("other"),
        Some(250.0),
        None,
        None,
        Some(0),
        None,
    )
    .await;
    insert_ext(conn, ids[4], "e5", Some("a;DROP"), None).await;

    insert_item(
        conn,
        ids[5],
        T + 4,
        None,
        Some(40.0),
        Some(2),
        Some("json_extract(extra,'$.a')"),
        None,
        None,
    )
    .await;
    insert_part(conn, ids[5], 1, 1.0).await;

    insert_item(
        conn,
        ids[6],
        T + 5,
        Some("sgv"),
        Some(150.0),
        Some(1),
        Some("deleted"),
        Some(0),
        Some(T),
    )
    .await;
    insert_ext(conn, ids[6], "e7", Some("c7"), Some(T + 5)).await;

    ids
}

#[expect(clippy::too_many_arguments, reason = "fixture row columns")]
async fn insert_item(
    conn: &mut SqliteConnection,
    id: CoreId,
    measured_at: i64,
    kind: Option<&str>,
    glucose: Option<f64>,
    trend: Option<i64>,
    device: Option<&str>,
    is_cal: Option<i64>,
    deleted_at: Option<i64>,
) {
    sqlx::query(
        "INSERT INTO fixture_items (id, modified_at, deleted_at, measured_at, kind, glucose, trend, device, is_cal)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )
    .bind(id.as_bytes().as_slice())
    .bind(measured_at)
    .bind(deleted_at)
    .bind(measured_at)
    .bind(kind)
    .bind(glucose)
    .bind(trend)
    .bind(device)
    .bind(is_cal)
    .execute(&mut *conn)
    .await
    .expect("insert fixture item");
}

async fn insert_ext(
    conn: &mut SqliteConnection,
    id: CoreId,
    ext_id: &str,
    client_id: Option<&str>,
    date_string_at: Option<i64>,
) {
    sqlx::query(
        "INSERT INTO fixture_ext (item_id, ext_id, client_id, date_string_at) VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(id.as_bytes().as_slice())
    .bind(ext_id)
    .bind(client_id)
    .bind(date_string_at)
    .execute(&mut *conn)
    .await
    .expect("insert fixture ext");
}

async fn insert_part(conn: &mut SqliteConnection, id: CoreId, position: i64, value: f64) {
    sqlx::query("INSERT INTO fixture_parts (item_id, position, value) VALUES (?1, ?2, ?3)")
        .bind(id.as_bytes().as_slice())
        .bind(position)
        .bind(value)
        .execute(&mut *conn)
        .await
        .expect("insert fixture part");
}

pub async fn search_core(
    fx: &Fixture,
    q: &Query<CoreField>,
) -> Result<Vec<FixtureRow>, crate::query::QueryError> {
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let rows =
        crate::query::search::<NoExt<FixtureTable>>(&mut conn, q, DEFAULT_STATEMENT_BUDGET).await?;
    Ok(rows.into_iter().map(|(core, _)| core).collect())
}

pub async fn search_core_rows(fx: &Fixture, filter: Filter<FixtureColumn>) -> Vec<usize> {
    let q = default_core_query(filter);
    let rows = search_core(fx, &q).await.expect("search");
    fx.rows_of(&rows.iter().map(|r| r.id).collect::<Vec<_>>())
}

pub async fn search_ext(
    fx: &Fixture,
    q: &Query<ExtField>,
) -> Result<Vec<(FixtureRow, FixtureExtRow)>, crate::query::QueryError> {
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    crate::query::search::<FixtureExt>(&mut conn, q, DEFAULT_STATEMENT_BUDGET).await
}

pub async fn search_ext_rows(fx: &Fixture, filter: Filter<ExtField>) -> Vec<usize> {
    let q = default_ext_query(filter);
    let rows = search_ext(fx, &q).await.expect("search ext");
    fx.rows_of(&rows.iter().map(|(r, _)| r.id).collect::<Vec<_>>())
}

pub async fn count_core(
    fx: &Fixture,
    filter: Filter<FixtureColumn>,
    visibility: Visibility,
) -> u64 {
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    crate::query::count::<NoExt<FixtureTable>>(
        &mut conn,
        &map_core_filter(filter),
        visibility,
        DEFAULT_STATEMENT_BUDGET,
    )
    .await
    .expect("count")
}

pub async fn count_ext(fx: &Fixture, filter: Filter<ExtField>, visibility: Visibility) -> u64 {
    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    crate::query::count::<FixtureExt>(&mut conn, &filter, visibility, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("count ext")
}

pub fn real(x: f64) -> FiniteF64 {
    FiniteF64::try_from(x).expect("finite")
}

pub fn instant(ms: i64) -> EpochMillis {
    EpochMillis::new(ms)
}

pub async fn insert_many(conn: &mut SqliteConnection, n: usize) {
    insert_many_device(conn, n, "bulk").await;
}

/// Inserts one live `sgv` fixture row. Used by paging tests that mutate the table between pages.
pub async fn insert_live(
    conn: &mut SqliteConnection,
    id: CoreId,
    measured_at: i64,
    device: Option<&str>,
    ext: Option<(&str, Option<&str>)>,
) {
    insert_item(
        conn,
        id,
        measured_at,
        Some("sgv"),
        Some(100.0),
        Some(1),
        device,
        Some(0),
        None,
    )
    .await;
    if let Some((ext_id, client_id)) = ext {
        insert_ext(conn, id, ext_id, client_id, Some(measured_at)).await;
    }
}

struct TiedRow {
    measured_at: i64,
    device: Option<&'static str>,
    ext: Option<(&'static str, Option<&'static str>)>,
}

/// Fourteen live rows with heavy `device` ties (NULL ×4, `a` ×4, `a\0b` ×3, three distinct
/// devices) and repeated `measured_at`. One row has no `fixture_ext` row.
pub async fn insert_tied_rows(conn: &mut SqliteConnection) -> Vec<CoreId> {
    let source = IdSource::sequence(T as u64, 8);
    let specs = [
        TiedRow {
            measured_at: T + 10,
            device: None,
            ext: Some(("t8", Some("c8"))),
        },
        TiedRow {
            measured_at: T + 10,
            device: None,
            ext: Some(("t9", Some("c9"))),
        },
        TiedRow {
            measured_at: T + 11,
            device: None,
            ext: Some(("t10", Some("c10"))),
        },
        TiedRow {
            measured_at: T + 12,
            device: None,
            ext: None,
        },
        TiedRow {
            measured_at: T + 10,
            device: Some("a"),
            ext: Some(("t12", Some("c12"))),
        },
        TiedRow {
            measured_at: T + 11,
            device: Some("a"),
            ext: Some(("t13", Some("c13"))),
        },
        TiedRow {
            measured_at: T + 12,
            device: Some("a"),
            ext: Some(("t14", Some("c14"))),
        },
        TiedRow {
            measured_at: T + 13,
            device: Some("a"),
            ext: Some(("t15", Some("c15"))),
        },
        TiedRow {
            measured_at: T + 10,
            device: Some("a\0b"),
            ext: Some(("t16", Some("c16"))),
        },
        TiedRow {
            measured_at: T + 11,
            device: Some("a\0b"),
            ext: Some(("t17", Some("c17"))),
        },
        TiedRow {
            measured_at: T + 12,
            device: Some("a\0b"),
            ext: Some(("t18", Some("c18"))),
        },
        TiedRow {
            measured_at: T + 14,
            device: Some("z1"),
            ext: Some(("t19", Some("c19"))),
        },
        TiedRow {
            measured_at: T + 15,
            device: Some("z2"),
            ext: Some(("t20", Some("c20"))),
        },
        TiedRow {
            measured_at: T + 16,
            device: Some("z3"),
            ext: Some(("t21", Some("c21"))),
        },
    ];
    let mut ids = Vec::with_capacity(specs.len());
    for spec in specs {
        let id = source.next_id();
        insert_live(conn, id, spec.measured_at, spec.device, spec.ext).await;
        ids.push(id);
    }
    ids
}

pub async fn insert_many_device(conn: &mut SqliteConnection, n: usize, device: &str) {
    if n == 0 {
        return;
    }
    let n = i64::try_from(n).expect("row count");
    sqlx::query(
        "INSERT INTO fixture_items (id, modified_at, deleted_at, measured_at, kind, glucose, trend, device, is_cal)
         SELECT unhex(printf('%032x', x + 1000)), ?1 + 1000 + x, NULL, ?1 + 1000 + x, 'sgv', 100.0, 1, ?2, 0
         FROM (
           WITH RECURSIVE seq(x) AS (
             SELECT 0
             UNION ALL
             SELECT x + 1 FROM seq WHERE x + 1 < ?3
           )
           SELECT x FROM seq
         )",
    )
    .bind(T)
    .bind(device)
    .bind(n)
    .execute(&mut *conn)
    .await
    .expect("bulk insert");
}
