//! 136.2 required tests: sort, limit, skip, fields, composed query, e2e search. Synthetic data only.

use t1scout_core::query::{
    Column, ColumnDef, DEFAULT_STATEMENT_BUDGET, Dir, Field, FieldMap, NoColumn, NoExt, Query,
    Shape, SortKey, Table, ValueType, search,
};
use t1scout_core::test_db::{self, TestDb};

use super::error::SearchError;
use super::query::query;
use super::skip::skip;
use crate::v3::params::{Projection, V3Params};

/// 2026-01-15T08:00:00Z.
const T: i64 = 1_768_464_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryCol {
    Date,
    Sgv,
}

impl Column for EntryCol {
    fn def(self) -> ColumnDef {
        match self {
            Self::Date => ColumnDef {
                sql: "e.measured_at",
                ty: ValueType::Instant,
                nullable: false,
                shape: Shape::Plain,
            },
            Self::Sgv => ColumnDef {
                sql: "e.sgv_mgdl",
                ty: ValueType::Real,
                nullable: true,
                shape: Shape::Plain,
            },
        }
    }
}

const ENTRIES: FieldMap<EntryCol> =
    FieldMap::new(&[("date", EntryCol::Date), ("sgv", EntryCol::Sgv)]);

fn decode(raw: &str) -> V3Params {
    V3Params::decode(raw).expect("decode")
}

fn query_entries(raw: &str) -> Query<EntryCol> {
    query(&decode(raw), &ENTRIES).expect("query").0
}

fn query_err(raw: &str) -> SearchError {
    query(&decode(raw), &ENTRIES).expect_err("query error")
}

/// v3-search-030: `sort` ascending, `sort$desc` descending; both given answer 400.
#[test]
fn t01_v3_search_030_sort_and_sort_desc() {
    assert_eq!(
        query_entries("sort=date").sort,
        vec![SortKey {
            col: EntryCol::Date,
            dir: Dir::Asc,
        }]
    );
    assert_eq!(
        query_entries("sort$desc=date").sort,
        vec![SortKey {
            col: EntryCol::Date,
            dir: Dir::Desc,
        }]
    );
    assert_eq!(
        query_err("sort=date&sort$desc=date").to_string(),
        "Parameters sort and sort_desc cannot be combined"
    );
    assert_eq!(
        query_entries("sort=&sort$desc=date").sort,
        vec![SortKey {
            col: EntryCol::Date,
            dir: Dir::Desc,
        }]
    );
    assert_eq!(
        query_err("sort=%20").to_string(),
        "unknown or unsupported field"
    );
    assert_eq!(
        query_err("sort=nope").to_string(),
        "unknown or unsupported field"
    );
    assert_eq!(
        query_err("sort=a&sort=b").to_string(),
        "duplicate query parameter"
    );
}

/// v3-search-031: the parser keeps only the requested sort key; with no sort parameter the sort list is empty (tie-breakers are the engine's core `id`, search.md KD).
#[test]
fn t02_v3_search_031_requested_key_only() {
    let none = query_entries("");
    assert!(none.sort.is_empty());
    let desc = query_entries("sort$desc=date");
    assert_eq!(
        desc.sort,
        vec![SortKey {
            col: EntryCol::Date,
            dir: Dir::Desc,
        }]
    );
}

/// v3-search-040: `limit` default 1000, empty means default, surrounding spaces allowed; out of range or non-digits answer 400.
#[test]
fn t03_v3_search_040_limit() {
    assert_eq!(decode("").limit().expect("default"), 1000);
    assert_eq!(decode("limit=").limit().expect("empty"), 1000);
    assert_eq!(decode("limit=%2010%20").limit().expect("spaces"), 10);
    assert_eq!(decode("limit=0005").limit().expect("zeros"), 5);
    assert_eq!(
        decode("limit=%20")
            .limit()
            .expect_err("whitespace")
            .to_string(),
        "Parameter limit out of tolerance"
    );
    assert_eq!(
        decode("limit=0").limit().expect_err("0").to_string(),
        "Parameter limit out of tolerance"
    );
    assert_eq!(
        decode("limit=00").limit().expect_err("00").to_string(),
        "Parameter limit out of tolerance"
    );
    assert_eq!(
        decode("limit=1001").limit().expect_err("1001").to_string(),
        "Parameter limit out of tolerance"
    );
    assert_eq!(
        decode("limit=-1").limit().expect_err("-1").to_string(),
        "Parameter limit out of tolerance"
    );
    assert_eq!(
        decode("limit=1e2").limit().expect_err("1e2").to_string(),
        "Parameter limit out of tolerance"
    );
    assert_eq!(
        decode("limit=0x10").limit().expect_err("0x10").to_string(),
        "Parameter limit out of tolerance"
    );
    assert_eq!(
        decode("limit=10000000000000000000")
            .limit()
            .expect_err("20 digits")
            .to_string(),
        "Parameter limit out of tolerance"
    );
    assert_eq!(
        decode("limit=1&limit=2")
            .limit()
            .expect_err("dup")
            .to_string(),
        "Parameter limit out of tolerance"
    );
}

/// v3-search-041: `skip` default 0; `2.7` truncates to 2, `0x10` becomes 0; negative or non-numeric answers 400.
#[test]
fn t04_v3_search_041_skip() {
    assert_eq!(skip(&decode("")).expect("default"), 0);
    assert_eq!(skip(&decode("skip=")).expect("empty"), 0);
    assert_eq!(skip(&decode("skip=2.7")).expect("2.7"), 2);
    assert_eq!(skip(&decode("skip=0x10")).expect("0x10"), 0);
    assert_eq!(skip(&decode("skip=0b11")).expect("0b11"), 0);
    assert_eq!(skip(&decode("skip=1e3")).expect("1e3"), 1);
    assert_eq!(skip(&decode("skip=%2B5")).expect("+5"), 5);
    assert_eq!(skip(&decode("skip=-0")).expect("-0"), 0);
    assert_eq!(skip(&decode("skip=%205")).expect("space 5"), 5);
    assert_eq!(skip(&decode("skip=1e400")).expect("1e400"), 1);
    assert_eq!(
        skip(&decode("skip=-1")).expect_err("-1").to_string(),
        "Parameter skip out of tolerance"
    );
    assert_eq!(
        skip(&decode("skip=-0.5")).expect_err("-0.5").to_string(),
        "Parameter skip out of tolerance"
    );
    assert_eq!(
        skip(&decode("skip=-0x10")).expect_err("-0x10").to_string(),
        "Parameter skip out of tolerance"
    );
    assert_eq!(
        skip(&decode("skip=-Infinity"))
            .expect_err("-Infinity")
            .to_string(),
        "Parameter skip out of tolerance"
    );
    assert_eq!(
        skip(&decode("skip=-1e400"))
            .expect_err("-1e400")
            .to_string(),
        "Parameter skip out of tolerance"
    );
    assert_eq!(
        skip(&decode("skip=abc")).expect_err("abc").to_string(),
        "Parameter skip out of tolerance"
    );
    assert_eq!(
        skip(&decode("skip=Infinity"))
            .expect_err("Infinity")
            .to_string(),
        "Parameter skip out of tolerance"
    );
    assert_eq!(
        skip(&decode("skip=.5")).expect_err(".5").to_string(),
        "Parameter skip out of tolerance"
    );
    assert_eq!(
        skip(&decode("skip=%20"))
            .expect_err("whitespace")
            .to_string(),
        "Parameter skip out of tolerance"
    );
    assert_eq!(
        skip(&decode("skip=1&skip=2")).expect_err("dup").to_string(),
        "Parameter skip out of tolerance"
    );
    assert_eq!(
        skip(&decode("skip=99999999999999999999")).expect("20 digits"),
        u64::MAX
    );
}

/// v3-search-042: when several parameters are invalid, filter then sort then limit then skip decides the answer.
#[test]
fn t05_v3_search_042_error_order_through_query() {
    assert_eq!(
        query_err("sgv$like=1&sort=date&sort$desc=date&limit=0&skip=-1").to_string(),
        "Unsupported filter operator like"
    );
    assert_eq!(
        query_err("sort=date&sort$desc=date&limit=0&skip=-1").to_string(),
        "Parameters sort and sort_desc cannot be combined"
    );
    assert_eq!(
        query_err("limit=0&skip=-1").to_string(),
        "Parameter limit out of tolerance"
    );
    assert_eq!(
        query_err("skip=-1").to_string(),
        "Parameter skip out of tolerance"
    );
    assert_eq!(
        query_err("carbs=1&sort=date&sort$desc=date").to_string(),
        "Parameters sort and sort_desc cannot be combined"
    );
    assert_eq!(
        query_err("carbs=1&limit=0").to_string(),
        "Parameter limit out of tolerance"
    );
    assert_eq!(
        query_err("carbs=1&skip=-1").to_string(),
        "Parameter skip out of tolerance"
    );
    assert_eq!(
        query_err("sort=nope&limit=0").to_string(),
        "Parameter limit out of tolerance"
    );
    assert_eq!(
        query_err("sort=a&sort=b&skip=-1").to_string(),
        "Parameter skip out of tolerance"
    );
    let too_many = format!(
        "fields={}",
        (0..101)
            .map(|i| format!("f{i}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    assert_eq!(query_err(&too_many).to_string(), "too many fields");
}

/// v3-search-052: `fields` absent or `_all` is the whole document; a comma list is split without trimming; a dotted entry is kept as given.
#[test]
fn t06_v3_search_052_fields() {
    assert_eq!(decode("").fields().expect("absent"), Projection::All);
    assert_eq!(decode("fields=").fields().expect("empty"), Projection::All);
    assert_eq!(
        decode("fields=_all").fields().expect("_all"),
        Projection::All
    );
    assert_eq!(
        decode("fields=defaultProfile,date").fields().expect("two"),
        Projection::Only(vec!["defaultProfile".into(), "date".into()])
    );
    assert_eq!(
        decode("fields=a,%20b").fields().expect("no trim"),
        Projection::Only(vec!["a".into(), " b".into()])
    );
    assert_eq!(
        decode("fields=profile.units").fields().expect("dotted"),
        Projection::Only(vec!["profile.units".into()])
    );
    let too_many = format!(
        "fields={}",
        (0..101)
            .map(|i| format!("f{i}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    assert_eq!(
        decode(&too_many).fields().expect_err("101").to_string(),
        "too many fields"
    );
    assert_eq!(
        decode("fields=a&fields=b")
            .fields()
            .expect_err("dup")
            .to_string(),
        "duplicate query parameter"
    );
}

#[test]
fn t07_limit_and_fields_succeed_alone() {
    assert_eq!(decode("limit=500").limit().expect("history limit"), 500);
    assert_eq!(
        decode("fields=defaultProfile,date")
            .fields()
            .expect("read fields"),
        Projection::Only(vec!["defaultProfile".into(), "date".into()])
    );
}

const E2E_FIELDS: FieldMap<Field<EntryCol, NoColumn>> = FieldMap::new(&[
    ("date", Field::Core(EntryCol::Date)),
    ("sgv", Field::Core(EntryCol::Sgv)),
]);

struct E2eTable;

impl Table for E2eTable {
    const TABLE: &'static str = "entries";
    const FROM: &'static str = "entries e";
    const ID: &'static str = "e.id";
    const DELETED_AT: &'static str = "e.deleted_at";
    const MODIFIED_AT: &'static str = "e.modified_at";
    const COLLECTION: t1scout_core::change_feed::Collection =
        t1scout_core::change_feed::Collection::Entries;

    fn select() -> &'static str {
        "id, measured_at, sgv_mgdl, deleted_at"
    }

    fn columns() -> &'static [Self::Column] {
        &[EntryCol::Date, EntryCol::Sgv]
    }

    type Column = EntryCol;
    type Row = E2eRow;
}

#[derive(Debug, Clone, PartialEq)]
struct E2eRow {
    measured_at: i64,
    sgv_mgdl: Option<f64>,
    deleted_at: Option<i64>,
}

impl<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow> for E2eRow {
    fn from_row(row: &'r sqlx::sqlite::SqliteRow) -> Result<Self, sqlx::Error> {
        use sqlx::Row;
        Ok(Self {
            measured_at: row.try_get("measured_at")?,
            sgv_mgdl: row.try_get("sgv_mgdl")?,
            deleted_at: row.try_get("deleted_at")?,
        })
    }
}

async fn open_entries() -> TestDb {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let rows: [(u8, i64, f64, Option<i64>); 4] = [
        (1, T, 100.0, None),
        (2, T + 1, 120.0, None),
        (3, T + 2, 140.0, None),
        (4, T + 3, 200.0, Some(T)),
    ];
    for (n, measured_at, sgv, deleted_at) in rows {
        let mut id = [0_u8; 16];
        id[15] = n;
        sqlx::query(
            "INSERT INTO entries (id, measured_at, sgv_mgdl, kind, deleted_at) VALUES (?1, ?2, ?3, 'sgv', ?4)",
        )
        .bind(id.as_slice())
        .bind(measured_at)
        .bind(sgv)
        .bind(deleted_at)
        .execute(&mut *conn)
        .await
        .expect("insert");
    }
    drop(conn);
    db
}

async fn search_raw(db: &TestDb, raw: &str) -> Vec<E2eRow> {
    let (q, _) = query(&decode(raw), &E2E_FIELDS).expect("query");
    let mut conn = db.pool.acquire().await.expect("acquire");
    let rows = search::<NoExt<E2eTable>>(&mut conn, &q, DEFAULT_STATEMENT_BUDGET)
        .await
        .expect("search");
    rows.into_iter().map(|(row, _)| row).collect()
}

#[tokio::test]
async fn t08_e2e_entries_filter_sort_limit_skip() {
    let db = open_entries().await;

    let paged = search_raw(
        &db,
        &format!("date$gte={T}&sgv$gte=120&sort=date&limit=1&skip=1"),
    )
    .await;
    assert_eq!(paged.len(), 1);
    assert_eq!(paged[0].sgv_mgdl, Some(140.0));
    assert_eq!(paged[0].measured_at, T + 2);
    assert!(paged[0].deleted_at.is_none());

    let live = search_raw(&db, "date$gt=0").await;
    assert_eq!(live.len(), 3);
    assert!(live.iter().all(|row| row.deleted_at.is_none()));
    assert_eq!(live[0].sgv_mgdl, Some(100.0));
    assert_eq!(live[1].sgv_mgdl, Some(120.0));
    assert_eq!(live[2].sgv_mgdl, Some(140.0));

    let newest = search_raw(&db, "sort$desc=date&limit=1").await;
    assert_eq!(newest.len(), 1);
    assert_eq!(newest[0].sgv_mgdl, Some(140.0));
    assert_eq!(newest[0].measured_at, T + 2);
    assert!(newest[0].deleted_at.is_none());

    db.close().await;
}
