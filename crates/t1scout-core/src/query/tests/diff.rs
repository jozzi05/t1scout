//! Differential test: SQL search/count vs a pure-Rust Mongo-semantics evaluator.

use std::collections::HashSet;

use regex::Regex;

use super::columns::{FixtureColumn, FixtureExtColumn};
use super::fixture::{
    ExtField, T, default_ext_query, ext_col, ext_core_col, instant, open_fixture, real, search_ext,
};
use crate::id::CoreId;
use crate::query::{
    CmpOp, Dir, Field, Filter, Pattern, RegexBudget, SortKey, Value, Visibility, count,
};

#[derive(Clone)]
struct Doc {
    id: CoreId,
    measured_at: i64,
    kind: Option<String>,
    glucose: Option<f64>,
    trend: Option<i64>,
    device: Option<String>,
    is_cal: Option<bool>,
    deleted: bool,
    has_parts: bool,
    ext_id: Option<String>,
    client_id: Option<String>,
    date_string_at: Option<i64>,
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        self.0
    }

    fn pick(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n).expect("n")).expect("mod")
    }

    fn flag(&mut self) -> bool {
        self.next() & 1 == 1
    }
}

fn docs(fx: &super::fixture::Fixture) -> Vec<Doc> {
    vec![
        Doc {
            id: fx.id(1),
            measured_at: T,
            kind: Some("sgv".into()),
            glucose: Some(100.0),
            trend: Some(4),
            device: Some("Site Change".into()),
            is_cal: Some(false),
            deleted: false,
            has_parts: true,
            ext_id: Some("e1".into()),
            client_id: Some("c1".into()),
            date_string_at: Some(T),
        },
        Doc {
            id: fx.id(2),
            measured_at: T + 1,
            kind: Some("sgv".into()),
            glucose: Some(120.5),
            trend: None,
            device: Some("site change".into()),
            is_cal: None,
            deleted: false,
            has_parts: false,
            ext_id: Some("e2".into()),
            client_id: None,
            date_string_at: None,
        },
        Doc {
            id: fx.id(3),
            measured_at: T + 2,
            kind: Some("mbg".into()),
            glucose: Some(99.0),
            trend: Some(-1),
            device: Some("a".into()),
            is_cal: Some(true),
            deleted: false,
            has_parts: true,
            ext_id: Some("e3".into()),
            client_id: Some("c3".into()),
            date_string_at: Some(T + 2),
        },
        Doc {
            id: fx.id(4),
            measured_at: T + 2,
            kind: Some("cal".into()),
            glucose: None,
            trend: Some(0),
            device: Some("a\0b".into()),
            is_cal: None,
            deleted: false,
            has_parts: false,
            ext_id: Some("e4".into()),
            client_id: None,
            date_string_at: None,
        },
        Doc {
            id: fx.id(5),
            measured_at: T + 3,
            kind: Some("other".into()),
            glucose: Some(250.0),
            trend: None,
            device: None,
            is_cal: Some(false),
            deleted: false,
            has_parts: false,
            ext_id: Some("e5".into()),
            client_id: Some("a;DROP".into()),
            date_string_at: None,
        },
        Doc {
            id: fx.id(6),
            measured_at: T + 4,
            kind: None,
            glucose: Some(40.0),
            trend: Some(2),
            device: Some("json_extract(extra,'$.a')".into()),
            is_cal: None,
            deleted: false,
            has_parts: true,
            ext_id: None,
            client_id: None,
            date_string_at: None,
        },
        Doc {
            id: fx.id(7),
            measured_at: T + 5,
            kind: Some("sgv".into()),
            glucose: Some(150.0),
            trend: Some(1),
            device: Some("deleted".into()),
            is_cal: Some(false),
            deleted: true,
            has_parts: false,
            ext_id: Some("e7".into()),
            client_id: Some("c7".into()),
            date_string_at: Some(T + 5),
        },
    ]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Col {
    MeasuredAt,
    Kind,
    Glucose,
    Trend,
    Device,
    IsCal,
    HasParts,
    ExtId,
    ClientId,
    DateStringAt,
}

fn field(col: Col) -> ExtField {
    match col {
        Col::MeasuredAt => ext_core_col(FixtureColumn::MeasuredAt),
        Col::Kind => ext_core_col(FixtureColumn::Kind),
        Col::Glucose => ext_core_col(FixtureColumn::Glucose),
        Col::Trend => ext_core_col(FixtureColumn::Trend),
        Col::Device => ext_core_col(FixtureColumn::Device),
        Col::IsCal => ext_core_col(FixtureColumn::IsCal),
        Col::HasParts => ext_core_col(FixtureColumn::HasParts),
        Col::ExtId => ext_col(FixtureExtColumn::ExtId),
        Col::ClientId => ext_col(FixtureExtColumn::ClientId),
        Col::DateStringAt => ext_col(FixtureExtColumn::DateStringAt),
    }
}

fn num_eq(doc_i: Option<i64>, doc_r: Option<f64>, value: &Value) -> Option<bool> {
    match (doc_i, doc_r, value) {
        (Some(a), _, Value::Int(b)) => Some(a == *b),
        (Some(a), _, Value::Real(b)) => Some((a as f64) == b.get()),
        (_, Some(a), Value::Int(b)) => Some(a == (*b as f64)),
        (_, Some(a), Value::Real(b)) => Some(a == b.get()),
        (None, None, _) => None,
        _ => Some(false),
    }
}

fn num_cmp(doc_i: Option<i64>, doc_r: Option<f64>, value: &Value) -> Option<std::cmp::Ordering> {
    let left = match (doc_i, doc_r) {
        (Some(a), _) => a as f64,
        (_, Some(a)) => a,
        _ => return None,
    };
    let right = match value {
        Value::Int(b) => *b as f64,
        Value::Real(b) => b.get(),
        _ => return Some(std::cmp::Ordering::Equal),
    };
    left.partial_cmp(&right)
}

fn text_of(doc: &Doc, col: Col) -> Option<&str> {
    match col {
        Col::Kind => doc.kind.as_deref(),
        Col::Device => doc.device.as_deref(),
        Col::ExtId => doc.ext_id.as_deref(),
        Col::ClientId => doc.client_id.as_deref(),
        _ => None,
    }
}

fn eval_cmp(doc: &Doc, col: Col, op: CmpOp, value: &Value) -> bool {
    match col {
        Col::HasParts => false,
        Col::MeasuredAt => match value {
            Value::Instant(v) => cmp_ord(Some(doc.measured_at.cmp(&v.get())), op),
            _ => false,
        },
        Col::DateStringAt => match (doc.date_string_at, value) {
            (Some(a), Value::Instant(v)) => cmp_ord(Some(a.cmp(&v.get())), op),
            (None, _) => op == CmpOp::Ne,
            _ => false,
        },
        Col::Kind | Col::Device | Col::ExtId | Col::ClientId => match (text_of(doc, col), value) {
            (Some(a), Value::Text(b)) => cmp_ord(Some(a.cmp(b.as_str())), op),
            (None, _) => op == CmpOp::Ne,
            _ => false,
        },
        Col::Glucose => match num_eq(None, doc.glucose, value) {
            None => op == CmpOp::Ne,
            Some(eq) => match op {
                CmpOp::Eq => eq,
                CmpOp::Ne => !eq,
                _ => cmp_ord(num_cmp(None, doc.glucose, value), op),
            },
        },
        Col::Trend => match (doc.trend, value) {
            (None, _) => op == CmpOp::Ne,
            (Some(_), _) => match op {
                CmpOp::Eq => num_eq(doc.trend, None, value) == Some(true),
                CmpOp::Ne => num_eq(doc.trend, None, value) != Some(true),
                _ => cmp_ord(num_cmp(doc.trend, None, value), op),
            },
        },
        Col::IsCal => match (doc.is_cal, value) {
            (Some(a), Value::Bool(b)) => match op {
                CmpOp::Eq => a == *b,
                CmpOp::Ne => a != *b,
                CmpOp::Gt => a & !*b,
                CmpOp::Gte => a >= *b,
                CmpOp::Lt => !a & *b,
                CmpOp::Lte => a <= *b,
            },
            (None, _) => op == CmpOp::Ne,
            _ => false,
        },
    }
}

fn cmp_ord(ord: Option<std::cmp::Ordering>, op: CmpOp) -> bool {
    match (ord, op) {
        (None, CmpOp::Ne) => true,
        (None, _) => false,
        (Some(std::cmp::Ordering::Equal), CmpOp::Eq | CmpOp::Gte | CmpOp::Lte) => true,
        (Some(std::cmp::Ordering::Equal), _) => false,
        (Some(std::cmp::Ordering::Greater), CmpOp::Ne | CmpOp::Gt | CmpOp::Gte) => true,
        (Some(std::cmp::Ordering::Less), CmpOp::Ne | CmpOp::Lt | CmpOp::Lte) => true,
        _ => false,
    }
}

fn value_eq_col(doc: &Doc, col: Col, value: &Value) -> bool {
    eval_cmp(doc, col, CmpOp::Eq, value)
}

fn eval(doc: &Doc, filter: &Filter<ExtField>) -> bool {
    match filter {
        Filter::Cmp { col, op, value } => eval_cmp(doc, col_of(*col), *op, value),
        Filter::In {
            col,
            values,
            negated,
        } => {
            let c = col_of(*col);
            if c == Col::HasParts {
                return false;
            }
            let missing = match c {
                Col::Kind => doc.kind.is_none(),
                Col::Device => doc.device.is_none(),
                Col::Glucose => doc.glucose.is_none(),
                Col::Trend => doc.trend.is_none(),
                Col::IsCal => doc.is_cal.is_none(),
                Col::ExtId => doc.ext_id.is_none(),
                Col::ClientId => doc.client_id.is_none(),
                Col::DateStringAt => doc.date_string_at.is_none(),
                Col::MeasuredAt => false,
                Col::HasParts => true,
            };
            if values.is_empty() {
                return *negated;
            }
            let hit = values.iter().any(|v| value_eq_col(doc, c, v));
            if *negated { missing || !hit } else { hit }
        }
        Filter::Regex { col, pattern } => {
            let Some(text) = text_of(doc, col_of(*col)) else {
                return false;
            };
            Regex::new(pattern.as_str())
                .map(|re| re.is_match(text))
                .unwrap_or(false)
        }
        Filter::Exists { col, exists } => {
            let present = match col_of(*col) {
                Col::MeasuredAt => true,
                Col::Kind => doc.kind.is_some(),
                Col::Glucose => doc.glucose.is_some(),
                Col::Trend => doc.trend.is_some(),
                Col::Device => doc.device.is_some(),
                Col::IsCal => doc.is_cal.is_some(),
                Col::HasParts => doc.has_parts,
                Col::ExtId => doc.ext_id.is_some(),
                Col::ClientId => doc.client_id.is_some(),
                Col::DateStringAt => doc.date_string_at.is_some(),
            };
            present == *exists
        }
        Filter::Not(inner) => !eval(doc, inner),
        Filter::And(children) => children.iter().all(|c| eval(doc, c)),
        Filter::Or(children) => children.iter().any(|c| eval(doc, c)),
    }
}

fn col_of(field: ExtField) -> Col {
    match field {
        Field::Core(FixtureColumn::MeasuredAt) => Col::MeasuredAt,
        Field::Core(FixtureColumn::Kind) => Col::Kind,
        Field::Core(FixtureColumn::Glucose) => Col::Glucose,
        Field::Core(FixtureColumn::Trend) => Col::Trend,
        Field::Core(FixtureColumn::Device) => Col::Device,
        Field::Core(FixtureColumn::IsCal) => Col::IsCal,
        Field::Core(FixtureColumn::HasParts) => Col::HasParts,
        // DeletedAt and IsLive are not generated (absent from COLS).
        Field::Core(FixtureColumn::DeletedAt) => Col::MeasuredAt,
        Field::Core(FixtureColumn::IsLive) => Col::MeasuredAt,
        Field::Ext(FixtureExtColumn::ExtId) => Col::ExtId,
        Field::Ext(FixtureExtColumn::ClientId) => Col::ClientId,
        Field::Ext(FixtureExtColumn::DateStringAt) => Col::DateStringAt,
    }
}

const COLS: [Col; 10] = [
    Col::MeasuredAt,
    Col::Kind,
    Col::Glucose,
    Col::Trend,
    Col::Device,
    Col::IsCal,
    Col::HasParts,
    Col::ExtId,
    Col::ClientId,
    Col::DateStringAt,
];

fn sample_value(rng: &mut Lcg, col: Col) -> Value {
    match col {
        Col::MeasuredAt | Col::DateStringAt => {
            Value::Instant(instant(T + i64::try_from(rng.pick(6)).expect("t")))
        }
        Col::Kind => {
            let kinds = ["sgv", "mbg", "cal", "other"];
            Value::Text(kinds[rng.pick(kinds.len())].into())
        }
        Col::Glucose => {
            if rng.flag() {
                Value::Int(100)
            } else {
                Value::Real(real(99.0))
            }
        }
        Col::Trend => {
            if rng.flag() {
                Value::Int(4)
            } else {
                Value::Real(real(0.5))
            }
        }
        Col::Device | Col::ExtId | Col::ClientId => {
            let texts = ["a", "c1", "Site Change", "e1", "a\0b"];
            Value::Text(texts[rng.pick(texts.len())].into())
        }
        Col::IsCal | Col::HasParts => Value::Bool(rng.flag()),
    }
}

fn gen_leaf(rng: &mut Lcg, budget: &mut RegexBudget) -> Filter<ExtField> {
    let col = COLS[rng.pick(COLS.len())];
    if col == Col::HasParts {
        return Filter::Exists {
            col: field(col),
            exists: rng.flag(),
        };
    }
    match rng.pick(5) {
        0 => Filter::Cmp {
            col: field(col),
            op: match rng.pick(6) {
                0 => CmpOp::Eq,
                1 => CmpOp::Ne,
                2 => CmpOp::Gt,
                3 => CmpOp::Gte,
                4 => CmpOp::Lt,
                _ => CmpOp::Lte,
            },
            value: sample_value(rng, col),
        },
        1 => {
            let n = rng.pick(3);
            Filter::In {
                col: field(col),
                values: (0..n).map(|_| sample_value(rng, col)).collect(),
                negated: rng.flag(),
            }
        }
        2 if matches!(col, Col::Kind | Col::Device | Col::ExtId | Col::ClientId) => {
            let patterns = ["a", "Change", "^a", "c"];
            let src = patterns[rng.pick(patterns.len())];
            match Pattern::new(src, rng.flag(), budget) {
                Ok(pattern) => Filter::Regex {
                    col: field(col),
                    pattern,
                },
                Err(_) => Filter::Exists {
                    col: field(col),
                    exists: true,
                },
            }
        }
        _ => Filter::Exists {
            col: field(col),
            exists: rng.flag(),
        },
    }
}

fn gen_filter(rng: &mut Lcg, depth: usize, budget: &mut RegexBudget) -> Filter<ExtField> {
    if depth >= 4 || rng.pick(3) == 0 {
        return gen_leaf(rng, budget);
    }
    match rng.pick(3) {
        0 => Filter::Not(Box::new(gen_filter(rng, depth + 1, budget))),
        1 => {
            let n = 1 + rng.pick(3);
            Filter::And((0..n).map(|_| gen_filter(rng, depth + 1, budget)).collect())
        }
        _ => {
            let n = 1 + rng.pick(3);
            Filter::Or((0..n).map(|_| gen_filter(rng, depth + 1, budget)).collect())
        }
    }
}

fn expected(docs: &[Doc], filter: &Filter<ExtField>, visibility: Visibility) -> HashSet<CoreId> {
    docs.iter()
        .filter(|d| visibility == Visibility::All || !d.deleted)
        .filter(|d| eval(d, filter))
        .map(|d| d.id)
        .collect()
}

#[tokio::test]
async fn diff1_three_hundred_trees_match_reference() {
    let fx = open_fixture().await;
    let docs = docs(&fx);
    let mut rng = Lcg(0x1341_b5ee_d00d_f00d);
    for i in 0..300 {
        let mut budget = RegexBudget::new();
        let filter = gen_filter(&mut rng, 1, &mut budget);
        for visibility in [Visibility::Live, Visibility::All] {
            let mut q = default_ext_query(filter.clone());
            q.visibility = visibility;
            q.sort = vec![SortKey {
                col: Field::Core(FixtureColumn::MeasuredAt),
                dir: Dir::Asc,
            }];
            let rows = search_ext(&fx, &q)
                .await
                .unwrap_or_else(|err| panic!("tree {i} search: {err:?} filter {filter:?}"));
            let got: HashSet<CoreId> = rows.iter().map(|(r, _)| r.id).collect();
            let want = expected(&docs, &filter, visibility);
            assert_eq!(got, want, "tree {i} {visibility:?} {filter:?}");

            let mut conn = fx.db.pool.acquire().await.expect("acquire");
            let n = count::<super::fixture::FixtureExt>(
                &mut conn,
                &filter,
                visibility,
                crate::query::DEFAULT_STATEMENT_BUDGET,
            )
            .await
            .unwrap_or_else(|err| panic!("tree {i} count: {err:?}"));
            drop(conn);
            assert_eq!(n, u64::try_from(want.len()).expect("len"), "tree {i} count");
        }
    }
    fx.db.close().await;
}
