//! 135c1 required tests: Instant operands, rounding, KD-1. Synthetic values only.

use t1scout_core::query::{CmpOp, Column, Filter, InvalidQuery, Value, ValueType};
use t1scout_core::time::EpochMillis;

use super::find::build;
use super::tests_build::{
    ACTIVITY, Col, DOTTED, ENTRIES, NOW, TREATMENTS, cmp, count_built, decode_find,
    open_local_fixture,
};
use super::{Method, ParseError};

const ISO: &str = "2026-01-15T00:00:00.000Z";
const ISO_MS: i64 = 1_768_435_200_000;
const T_MS: i64 = 1_768_464_000_000;

fn built(raw: &str) -> Filter<Col> {
    build(&decode_find(raw), &ENTRIES, Method::Read, NOW)
        .expect("build")
        .0
}
fn built_t(raw: &str) -> Filter<Col> {
    build(&decode_find(raw), &TREATMENTS, Method::Read, NOW)
        .expect("build")
        .0
}
fn err(raw: &str) -> ParseError {
    build(&decode_find(raw), &ENTRIES, Method::Read, NOW).expect_err("err")
}
fn err_t(raw: &str) -> ParseError {
    build(&decode_find(raw), &TREATMENTS, Method::Read, NOW).expect_err("err")
}
fn instant(ms: i64) -> Value {
    Value::Instant(EpochMillis::new(ms))
}

#[test]
fn c21_instant_operand_is_value_instant() {
    match built("find[date][$gte]=1768464000000") {
        Filter::Cmp {
            value: Value::Instant(t),
            ..
        } => assert_eq!(t.get(), T_MS),
        other => panic!("{other:?}"),
    }
}

#[test]
fn c22_created_at_rfc2822() {
    let rfc2822 = built_t("find[created_at][$gte]=Thu, 15 Jan 2026 08:00:00 GMT");
    let iso = built_t("find[created_at][$gte]=2026-01-15T08:00:00Z");
    assert_eq!(rfc2822, iso);
    assert_eq!(rfc2822, cmp(Col::CreatedAt, CmpOp::Gte, instant(T_MS)));
}

#[test]
fn c22_c23_c26_created_at_iso_repair_numeric() {
    assert_eq!(
        built_t(&format!("find[created_at][$gte]={ISO}")),
        cmp(Col::CreatedAt, CmpOp::Gte, instant(ISO_MS))
    );
    assert_eq!(
        built_t(
            "find[created_at][$in][]=2026-01-15T00:00:00.000Z&find[created_at][$in][]=2026-01-16T00:00:00.000Z"
        ),
        Filter::In {
            col: Col::CreatedAt,
            values: vec![instant(ISO_MS), instant(1_768_521_600_000)],
            negated: false,
        }
    );
    assert_eq!(
        built_t("find[created_at][$gte]=2026-01-15T10:00:00 02:00"),
        cmp(Col::CreatedAt, CmpOp::Gte, instant(T_MS))
    );
    assert_eq!(
        built_t("find[created_at][$gte]=1768464000000"),
        cmp(Col::CreatedAt, CmpOp::Gte, instant(T_MS))
    );
}

#[test]
fn c24_bad_date_hides_raw() {
    let e = err_t("find[created_at][$gte]=not-a-date");
    assert_eq!(e, ParseError::BadDate);
    assert!(!e.to_string().contains("not-a-date"));
    assert!(!format!("{e:?}").contains("not-a-date"));
    assert_eq!(e.body().message, "invalid date in find");
    assert!(e.body().description.is_none());
}

#[test]
fn c25_c30_c31_c32_datestring_and_ns_number() {
    assert_eq!(
        built(&format!("find[dateString][$gte]={ISO}")),
        cmp(Col::DateString, CmpOp::Gte, instant(ISO_MS))
    );
    assert_eq!(err("find[dateString]=abc"), ParseError::BadDate);
    assert_eq!(err("find[dateString][$gte]=abc"), ParseError::BadDate);
    assert_eq!(
        built("find[date][$gte]=2026-01-15T03:10:00.000Z"),
        cmp(Col::Date, CmpOp::Gte, instant(2026))
    );
    assert_eq!(
        built("find[date][$gte]=1768464000000.0"),
        cmp(Col::Date, CmpOp::Gte, instant(T_MS))
    );
    assert_eq!(err("find[date][$gte]=abc"), ParseError::BadValue);
}

#[test]
fn ns_date_nonfinite_kd8_and_fraction() {
    assert_eq!(err_t("find[created_at]=Infinity"), ParseError::BadDate);
    assert_eq!(err_t("find[created_at][$ne]=Infinity"), ParseError::BadDate);
    assert_eq!(err_t("find[created_at][$gte]=1e400"), ParseError::BadDate);
    assert_eq!(
        err_t("find[created_at][$gte]=300000000000000000"),
        ParseError::BadDate
    );
    assert_eq!(
        built_t("find[created_at][$gte]=1768464000000.5"),
        cmp(Col::CreatedAt, CmpOp::Gte, instant(T_MS + 1))
    );
}

#[test]
fn f4_fractional_bounds_and_nonfinite() {
    let h = "1768464000000.5";
    assert_eq!(
        built(&format!("find[date][$gte]={h}")),
        cmp(Col::Date, CmpOp::Gte, instant(T_MS + 1))
    );
    assert_eq!(
        built(&format!("find[date][$gt]={h}")),
        cmp(Col::Date, CmpOp::Gt, instant(T_MS))
    );
    assert_eq!(
        built(&format!("find[date][$lt]={h}")),
        cmp(Col::Date, CmpOp::Lt, instant(T_MS + 1))
    );
    assert_eq!(
        built(&format!("find[date][$lte]={h}")),
        cmp(Col::Date, CmpOp::Lte, instant(T_MS))
    );
    assert_eq!(built(&format!("find[date][$eq]={h}")), Filter::Or(vec![]));
    assert_eq!(err("find[date][$gte]=1e400"), ParseError::BadValue);
    assert_eq!(err("find[date][$gte]=Infinity"), ParseError::BadValue);
}

#[test]
fn f7_created_at_eq_kd1_and_id_still_validates() {
    assert_eq!(
        built_t(&format!("find[created_at]={ISO}")),
        cmp(Col::CreatedAt, CmpOp::Eq, instant(ISO_MS))
    );
    assert_eq!(err_t("find[created_at]=abc"), ParseError::BadDate);
    assert_eq!(err_t("find[created_at][$gte]=120"), ParseError::BadDate);
    assert_eq!(
        built("find[date][$gte]=120"),
        cmp(Col::Date, CmpOp::Gte, instant(120))
    );
    assert_eq!(
        err_t("find[_id]=aabbccddeeff001122334455&find[created_at][$gte]=not-a-date"),
        ParseError::BadDate
    );
}

#[test]
fn c35_fraction_nin_ne_in() {
    assert_eq!(
        built("find[date][$nin][]=1768464000000.5&find[date][$nin][]=1768464000000"),
        Filter::In {
            col: Col::Date,
            values: vec![instant(T_MS)],
            negated: true,
        }
    );
    assert_eq!(
        built("find[date][$ne]=1768464000000.5"),
        Filter::And(vec![])
    );
    assert_eq!(
        built("find[date][$in][]=1768464000000.5"),
        Filter::In {
            col: Col::Date,
            values: vec![],
            negated: false,
        }
    );
    assert_eq!(
        built("find[date][$in][]=1768464000000.5&find[date][$in][]=1768464000000"),
        Filter::In {
            col: Col::Date,
            values: vec![instant(T_MS)],
            negated: false,
        }
    );
}

#[test]
fn c40_regex_on_instant_is_operator() {
    assert_eq!(
        err("find[date][$regex]=1"),
        ParseError::Invalid(InvalidQuery::Operator)
    );
}

#[test]
fn c41_exists_on_date() {
    assert_eq!(
        built("find[date][$exists]=true"),
        Filter::Exists {
            col: Col::Date,
            exists: true,
        }
    );
}

#[test]
fn c37_instant_src_covers_maps() {
    for collection in [&ENTRIES, &TREATMENTS, &ACTIVITY, &DOTTED] {
        for name in collection.fields.names() {
            let col = collection.fields.get(name).expect("name");
            let hits = collection
                .instant_src
                .iter()
                .filter(|(n, _)| *n == name)
                .count();
            if col.def().ty == ValueType::Instant {
                assert_eq!(hits, 1, "{name}");
            } else {
                assert_eq!(hits, 0, "{name}");
            }
        }
        for (name, _) in collection.instant_src {
            assert_eq!(
                collection.fields.get(name).expect("src").def().ty,
                ValueType::Instant
            );
        }
    }
}

#[tokio::test]
async fn c35_empty_in_matches_no_rows() {
    let db = open_local_fixture().await;
    assert_eq!(
        count_built(
            &db,
            "find[date][$in][]=1768464000000.5",
            &ENTRIES,
            Method::Read
        )
        .await,
        0
    );
    db.close().await;
}

#[tokio::test]
async fn f4_fixture_fraction_row_counts() {
    let db = open_local_fixture().await;
    assert_eq!(
        count_built(
            &db,
            "find[date][$gte]=1768464000000.5",
            &ENTRIES,
            Method::Read
        )
        .await,
        5
    );
    assert_eq!(
        count_built(
            &db,
            "find[date][$lte]=1768464000000.5",
            &ENTRIES,
            Method::Read
        )
        .await,
        1
    );
    assert_eq!(
        count_built(
            &db,
            "find[date][$ne]=1768464000000.5",
            &ENTRIES,
            Method::Read
        )
        .await,
        6
    );
    assert_eq!(
        count_built(
            &db,
            "find[date][$nin][]=1768464000000.5&find[date][$nin][]=1768464000000",
            &ENTRIES,
            Method::Read
        )
        .await,
        5
    );
    db.close().await;
}
