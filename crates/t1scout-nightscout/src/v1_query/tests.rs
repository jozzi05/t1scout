//! 135a required tests: decode, caps, `count`. Synthetic values only.

use super::count::resolve;
use super::qs::RawNode;
use super::{Count, Method, ParseError, V1Params};

fn decode(raw: &str) -> V1Params {
    V1Params::decode(raw).expect("decode")
}

fn leaf<'a>(params: &'a V1Params, path: &[&str]) -> &'a str {
    let mut node = None;
    let find = params.find().expect("find");
    for (i, key) in path.iter().enumerate() {
        node = if i == 0 {
            find.get(key)
        } else {
            node.and_then(|n: &RawNode| n.get(key))
        };
    }
    node.and_then(RawNode::as_leaf).expect("leaf")
}

fn read_count(raw: &str) -> super::CountOutcome {
    resolve(&decode(raw), Method::Read).expect("count")
}

#[test]
fn a1_nested_find_gte_is_a_string_leaf() {
    let params = decode("find[sgv][$gte]=100");
    assert_eq!(leaf(&params, &["sgv", "$gte"]), "100");
}

#[test]
fn a2_token_secret_and_unknown_keys_are_absent() {
    let params = decode("find[type]=sgv&token=abc&secret=x&rr=1");
    assert_eq!(leaf(&params, &["type"]), "sgv");
    assert!(params.find().expect("find").get("token").is_none());
    assert!(params.find().expect("find").get("secret").is_none());
    assert!(params.find().expect("find").get("rr").is_none());
    assert_eq!(
        resolve(&params, Method::Read).expect("count").count,
        Count::Default
    );
}

#[test]
fn a3_absent_or_empty_count_is_default() {
    assert_eq!(read_count("").count, Count::Default);
    assert_eq!(read_count("count=").count, Count::Default);
}

#[test]
fn a4_read_count_space_padded_five_is_limit() {
    assert_eq!(read_count("count=%205%20").count, Count::Limit(5));
}

#[test]
fn a4_read_count_abc_is_bad() {
    assert_eq!(
        resolve(&decode("count=abc"), Method::Read),
        Err(ParseError::BadCountRead)
    );
}

#[test]
fn a4_read_count_1e2_is_bad() {
    assert_eq!(
        resolve(&decode("count=1e2"), Method::Read),
        Err(ParseError::BadCountRead)
    );
}

#[test]
fn a4_read_count_1_5_is_bad() {
    assert_eq!(
        resolve(&decode("count=1.5"), Method::Read),
        Err(ParseError::BadCountRead)
    );
}

#[test]
fn a4_read_count_minus_3_is_bad() {
    assert_eq!(
        resolve(&decode("count=-3"), Method::Read),
        Err(ParseError::BadCountRead)
    );
}

#[test]
fn a4_read_count_0x10_is_bad() {
    assert_eq!(
        resolve(&decode("count=0x10"), Method::Read),
        Err(ParseError::BadCountRead)
    );
}

#[test]
fn a5_delete_count_zero_is_bad() {
    assert_eq!(
        resolve(&decode("count=0"), Method::Delete),
        Err(ParseError::BadCountDelete)
    );
}

#[test]
fn a5_delete_count_five_is_limit() {
    let outcome = resolve(&decode("count=5"), Method::Delete).expect("count");
    assert_eq!(outcome.count, Count::Limit(5));
}

#[test]
fn a6_read_leading_count_before_question_mark() {
    let outcome = read_count("count=1?token=x");
    assert_eq!(outcome.count, Count::Limit(1));
    assert!(outcome.deprecation.leading_number);
    assert!(!outcome.deprecation.count_zero);
}

#[test]
fn a7_read_count_zero_with_two_sided_date_is_unlimited() {
    let outcome = read_count("count=0&find[date][$gte]=1&find[date][$lte]=2");
    assert_eq!(outcome.count, Count::Unlimited);
    assert!(outcome.deprecation.count_zero);
}

#[test]
fn a8_read_count_zero_without_window_is_default() {
    let outcome = read_count("count=0&find[type]=sgv");
    assert_eq!(outcome.count, Count::Default);
    assert!(outcome.deprecation.count_zero);
}

#[test]
fn a9_read_count_100000_is_limit() {
    assert_eq!(read_count("count=100000").count, Count::Limit(100_000));
}

#[test]
fn a10_plus_in_find_value_is_space() {
    let params = decode("find[type]=Temp+Basal");
    assert_eq!(leaf(&params, &["type"]), "Temp Basal");
}

#[test]
fn a11_unknown_key_ignored_count_kept() {
    let params = decode("count=1&foo=bar");
    assert!(!params.find_present());
    assert!(params.find().expect("find").is_empty());
    assert_eq!(
        resolve(&params, Method::Read).expect("count").count,
        Count::Limit(1)
    );
}

#[test]
fn a12_d5_query_caps() {
    let too_long = "a".repeat(16 * 1024 + 1);
    assert_eq!(V1Params::decode(&too_long), Err(ParseError::QueryTooLong));

    let too_many = (0..1001)
        .map(|i| format!("k{i}=1"))
        .collect::<Vec<_>>()
        .join("&");
    assert_eq!(V1Params::decode(&too_many), Err(ParseError::TooManyParams));

    assert_eq!(
        V1Params::decode("find[a][b][c][d][e][f]=1"),
        Err(ParseError::KeyTooDeep)
    );

    let long_key = format!("find[{}]=1", "a".repeat(123));
    assert_eq!(V1Params::decode(&long_key), Err(ParseError::KeyTooLong));

    let long_token = format!("find[sgv][${}]=1", "a".repeat(32));
    assert_eq!(V1Params::decode(&long_token), Err(ParseError::TokenTooLong));
}

#[test]
fn a13_malformed_percent_kept_raw() {
    let params = decode("find[type]=%ZZ");
    assert_eq!(leaf(&params, &["type"]), "%ZZ");
}

#[test]
fn a13_unclosed_bracket_key_is_ignored() {
    let params = decode("find[date=1");
    assert!(!params.find_present());
    assert!(params.find().expect("find").is_empty());
}

#[test]
fn a13_find_plain_is_shape_error() {
    let params = decode("find=plain");
    assert_eq!(params.find(), Err(ParseError::FindNotObject));
}

#[test]
fn a13_duplicate_count_is_400() {
    let params = decode("count=1&count=2");
    assert_eq!(
        resolve(&params, Method::Read),
        Err(ParseError::BadCountRead)
    );
}

#[test]
fn a14_errors_do_not_echo_values_or_token() {
    let long = "Z".repeat(200);
    let params = decode(&format!("count=1&count={long}&token=sekrit"));
    let err = resolve(&params, Method::Read).expect_err("dup");
    let display = err.to_string();
    let debug = format!("{err:?}");
    assert!(!display.contains(&long));
    assert!(!debug.contains(&long));
    assert!(!display.contains("sekrit"));
    assert!(!debug.contains("sekrit"));

    let err = resolve(&decode("count=not-a-count-value"), Method::Read).expect_err("bad");
    let display = err.to_string();
    let debug = format!("{err:?}");
    assert!(!display.contains("not-a-count-value"));
    assert!(!debug.contains("not-a-count-value"));
}

#[test]
fn d1_encoded_and_literal_brackets_same_tree() {
    let encoded = decode("find%5Bdate%5D%5B%24gte%5D=1");
    let literal = decode("find[date][$gte]=1");
    assert_eq!(leaf(&encoded, &["date", "$gte"]), "1");
    assert_eq!(leaf(&literal, &["date", "$gte"]), "1");
    let gt = decode("find[date][$gt]=1");
    assert_eq!(leaf(&gt, &["date", "$gt"]), "1");
}

#[test]
fn d2_bad_escapes_keep_raw_plus_still_space() {
    assert_eq!(
        leaf(&decode("find[type]=Temp%20Basal%"), &["type"]),
        "Temp%20Basal%"
    );
    assert_eq!(leaf(&decode("find[type]=%E0%A4%A"), &["type"]), "%E0%A4%A");
    assert_eq!(
        leaf(&decode("find[type]=Temp+Basal"), &["type"]),
        "Temp Basal"
    );
}

#[test]
fn d3_missing_equals_empty_parts_and_bracket_split() {
    let exists = decode("find[sgv][$exists]");
    assert_eq!(leaf(&exists, &["sgv", "$exists"]), "");
    let skipped = decode("a=1&&b=2&");
    assert!(skipped.find().expect("find").is_empty());
    let nested = decode("find[a=b]=c");
    assert_eq!(leaf(&nested, &["a=b"]), "c");
}

#[test]
fn d4_huge_or_index_is_400_without_large_alloc() {
    assert_eq!(
        V1Params::decode("find[$or][4294967295][type]=sgv"),
        Err(ParseError::IndexTooLarge)
    );
    assert_eq!(
        V1Params::decode("find[sgv][$in][99999999]=1"),
        Err(ParseError::IndexTooLarge)
    );
    assert_eq!(
        V1Params::decode("find[sgv][$in][101]=1"),
        Err(ParseError::IndexTooLarge)
    );
}

#[test]
fn d4_sparse_indices_compact_in_order() {
    let params = decode("find[sgv][$in][0]=1&find[sgv][$in][2]=3");
    let list = params
        .find()
        .expect("find")
        .get("sgv")
        .and_then(|n| n.get("$in"))
        .and_then(RawNode::as_list)
        .expect("list");
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].as_leaf(), Some("1"));
    assert_eq!(list[1].as_leaf(), Some("3"));
}

#[test]
fn d4_duplicate_scalar_leaf_is_find_error() {
    let params = decode("find[type]=a&find[type]=b");
    assert_eq!(params.find(), Err(ParseError::DuplicateFindLeaf));
}

#[test]
fn d6_hostile_top_level_keys_ignored_find_fields_kept() {
    let params = decode("__proto__=1&constructor=1");
    assert!(params.find().expect("find").is_empty());
    let drop = decode("find[a;DROP]=1");
    assert_eq!(leaf(&drop, &["a;DROP"]), "1");
    let json = decode("find[json_extract(x)]=1");
    assert_eq!(leaf(&json, &["json_extract(x)"]), "1");
}

#[test]
fn c1_read_count_plain_five() {
    assert_eq!(read_count("count=5").count, Count::Limit(5));
}

#[test]
fn c1_read_count_spaced_five() {
    assert_eq!(read_count("count= 5 ").count, Count::Limit(5));
}

#[test]
fn c1_read_count_nbsp_five() {
    assert_eq!(read_count("count=\u{00A0}5").count, Count::Limit(5));
}

#[test]
fn c1_read_count_leading_zeros() {
    assert_eq!(read_count("count=00005").count, Count::Limit(5));
}

#[test]
fn c1_read_count_max_safe_integer_clamped() {
    assert_eq!(
        read_count("count=9007199254740991").count,
        Count::Limit(100_000)
    );
}

#[test]
fn c1_read_count_above_safe_integer_is_bad() {
    assert_eq!(
        resolve(&decode("count=9007199254740992"), Method::Read),
        Err(ParseError::BadCountRead)
    );
}

#[test]
fn c1_read_count_one_million_clamped() {
    assert_eq!(read_count("count=1000000").count, Count::Limit(100_000));
}

#[test]
fn c1_delete_count_zero_is_bad_one_or_greater() {
    let err = resolve(&decode("count=0"), Method::Delete).expect_err("delete zero");
    assert_eq!(err, ParseError::BadCountDelete);
    assert!(err.to_string().contains("1 or greater"));
}

#[test]
fn c2_delete_leading_question_count_is_bad() {
    let err = resolve(&decode("count=1?x"), Method::Delete).expect_err("delete leading");
    assert_eq!(err, ParseError::BadCountDelete);
    assert!(err.to_string().contains("1 or greater"));
}

#[test]
fn c2_read_count_zero_question_applies_zero_rule_and_both_flags() {
    let outcome = read_count("count=0?x&find[date][$gte]=1&find[date][$lte]=2");
    assert_eq!(outcome.count, Count::Unlimited);
    assert!(outcome.deprecation.leading_number);
    assert!(outcome.deprecation.count_zero);
}

#[test]
fn c3_count_array_is_400() {
    let params = decode("count[]=1");
    assert_eq!(
        resolve(&params, Method::Read),
        Err(ParseError::BadCountRead)
    );
}

#[test]
fn c3_duplicate_count_is_400() {
    let params = decode("count=1&count=2");
    assert_eq!(
        resolve(&params, Method::Read),
        Err(ParseError::BadCountRead)
    );
}

#[test]
fn c3_bad_count_wins_over_bad_find_operator() {
    let params = decode("count=abc&find[$where]=1");
    assert_eq!(
        resolve(&params, Method::Read),
        Err(ParseError::BadCountRead)
    );
}

#[test]
fn c3_delete_duplicate_count_is_bad_count_delete() {
    assert_eq!(
        resolve(&decode("count=1&count=2"), Method::Delete),
        Err(ParseError::BadCountDelete)
    );
}

#[test]
fn c3_count_shape_wins_over_find_depth_cap() {
    let params = decode("count[]=1&find[a][b][c][d][e][f]=1");
    assert_eq!(
        resolve(&params, Method::Read),
        Err(ParseError::BadCountRead)
    );
}

#[test]
fn count_bracket_index_101_is_bad_count() {
    let params = decode("count[101]=1");
    assert_eq!(
        resolve(&params, Method::Read),
        Err(ParseError::BadCountRead)
    );
}

#[test]
fn c4_count_zero_mills_window_unlimited() {
    let outcome = read_count("count=0&find[mills][$gte]=1&find[mills][$lte]=2");
    assert_eq!(outcome.count, Count::Unlimited);
}

#[test]
fn c4_count_zero_srv_modified_window_unlimited() {
    let outcome = read_count("count=0&find[srvModified][$gte]=1&find[srvModified][$lte]=2");
    assert_eq!(outcome.count, Count::Unlimited);
}

#[test]
fn c4_count_zero_bounds_inside_and_are_not_a_window() {
    let outcome = read_count("count=0&find[$and][0][date][$gte]=1&find[$and][0][date][$lte]=2");
    assert_eq!(outcome.count, Count::Default);
    assert!(outcome.deprecation.count_zero);
}

#[test]
fn a15_client_corpus_find_strings_decode() {
    let queries = [
        "find[uuid]=00000000-0000-4000-8000-000000000001",
        "count=2880&find[date][$gt]=1768464000000&rr=1",
        "find[type]=sgv&find[date][$gte]=1768464000000&find[date][$lte]=1768465000000",
        "find[type]=sgv&find[date][$in][]=1768464000000&find[date][$in][]=1768464300000",
        "find[created_at][$gte]=2026-01-15T00:00:00.000Z",
        "find[_id]=e1000000120000000000ff01&count=1",
        "count=10&find[date][$gte]=1768464000000",
        "find[date][$gte]=1768464000000.0&find[date][$lt]=1768465000000.0&count=1440",
        "find[eventType]=Meal Bolus&find[created_at][$gte]=2026-01-15T00:00:00.000Z&count=1",
        "find[created_at][$gte]=2026-01-15T00:00:00.000Z&count=500",
        "count=1000&find[startDate][$lt]=2026-01-15T00:00:00.000Z",
        "find[created_at][$gte]=2025-01-01T00:00:00.000Z&find[eventType]=Profile Switch",
        "find[created_at][$gte]=2025-01-01T00:00:00.000Z&find[eventType]=Profile Switch&find[profilePlugin][$ne]=xLocalProfilePlugin&count=10000",
        "find[created_at][$gte]=2011-01-01T00:00:00.000Z&find[eventType]=Note&count=10000",
        "find[date][$gte]=1768464000000&find[date][$lte]=1768550400000&count=100000",
        "find[created_at][$lt]=2026-01-15T00:00:00.000Z&find[created_at][$gt]=2026-01-14T00:00:00.000Z&count=100&find[eventType][$eq]=Temp%20Basal'",
        "find[created_at][$gte]=2026-01-15T00:00:00.000Z&find[created_at][$lte]=2026-01-16T00:00:00.000Z&count=100000",
        "find[date][$lte]=1768464000000&count=2",
        "find[date][$gte]=1768464000000&count=2",
        "find[created_at][$lte]=2026-01-15T00:00:00.000Z&find[created_at][$gte]=2025-12-15T00:00:00.000Z&find[eventType][$regex]=Change",
        "count=1000&find[date][$gt]=1768464000000",
        "find[eventType]=Temp+Basal&count=10",
        "find[eventType]=Temp+Basal&count=10&find[created_at][$gt]=2026-01-15T00:00:00.000Z",
        "find[$or][0][uploaderBattery][$exists]=true&find[$or][1][uploader][$exists]=true&count=10",
        "find[insulin][$exists]=true&count=10",
        "find[openaps][$exists]=true",
        "find[loop][$exists]=true&find[loop.failureReason][$not][$exists]=true",
        "find[loop.enacted][$exists]=true",
        "count=1600&find[dateString][$gte]=2026-01-15T00:00:00.000Z",
        "find[carbs][$exists]=true&find[$and][0][enteredBy][$ne]=Trio&find[$and][1][enteredBy][$ne]=AndroidAPS&find[$and][2][enteredBy][$ne]=openaps://AndroidAPS&find[$and][3][enteredBy][$ne]=iAPS&find[$and][4][enteredBy][$ne]=loop://iPhone&find[created_at][$gt]=2026-01-14T00:00:00.000Z",
        "find[eventType]=Temporary+Target&find[duration][$exists]=true&find[$and][0][enteredBy][$ne]=Trio&find[created_at][$gt]=2026-01-14T00:00:00.000Z",
        "find[id][$eq]=abc",
        "find[$or][0][id][$eq]=abc&find[$or][1][dateString][$eq]=2026-01-15T00:00:00.000Z",
        "find[created_at][$eq]=2026-01-15T00:00:00.000Z&find[eventType][$eq]=Exercise",
        "find[date][$gt]=1768464000000&count=10",
        "find[date][$gte]=1768463998500&find[date][$lte]=1768464001500&count=100",
    ];
    for query in queries {
        let params = V1Params::decode(query).unwrap_or_else(|err| panic!("{query}: {err}"));
        params
            .find()
            .unwrap_or_else(|err| panic!("{query} find: {err}"));
    }
}

#[test]
fn a16_empty_find_is_absent_object_find_is_present() {
    let empty = decode("find=");
    assert!(!empty.find_present());
    let present = decode("count=&find[type]=sgv");
    assert!(present.find_present());
}

#[test]
fn a17_decode_and_resolve_ignore_find_shape() {
    let plain = V1Params::decode("find=plain").expect("decode");
    assert_eq!(plain.find(), Err(ParseError::FindNotObject));
    resolve(&plain, Method::Read).expect("count");

    let dup = V1Params::decode("find[type]=a&find[type]=b").expect("decode");
    assert_eq!(dup.find(), Err(ParseError::DuplicateFindLeaf));
    resolve(&dup, Method::Read).expect("count");
}

#[test]
fn a18_bad_count_wins_over_plain_find() {
    let params = decode("count=abc&find=plain");
    assert_eq!(
        resolve(&params, Method::Read),
        Err(ParseError::BadCountRead)
    );
}

#[test]
fn a19_duplicate_unknown_and_token_ignored_duplicate_count_400() {
    let rr = decode("rr=1&rr=2");
    assert!(rr.find().expect("find").is_empty());
    let token = decode("token=a&token=b");
    assert!(token.find().expect("find").is_empty());
    assert_eq!(
        resolve(&decode("count=1&count=2"), Method::Read),
        Err(ParseError::BadCountRead)
    );
}

#[test]
fn mixed_empty_scalar_find_then_bracket_is_not_object() {
    let params = decode("find=&find[type]=sgv");
    assert_eq!(params.find(), Err(ParseError::FindNotObject));
    assert!(params.find_present());
}

#[test]
fn mixed_bracket_then_empty_scalar_find_is_not_object() {
    let params = decode("find[type]=sgv&find=");
    assert_eq!(params.find(), Err(ParseError::FindNotObject));
    assert!(params.find_present());
}

#[test]
fn ignored_deep_unknown_key_does_not_fail_decode() {
    let params = decode("rr[a][b][c][d][e][f]=1&count=1");
    assert!(params.find().expect("find").is_empty());
    assert_eq!(
        resolve(&params, Method::Read).expect("count").count,
        Count::Limit(1)
    );
}

#[test]
fn count_zero_window_uses_partial_find_tree_after_shape_error() {
    let params = decode("count=0&find[date][$gte]=1&find[date][$lte]=2&find[type]=a&find[type]=b");
    assert_eq!(params.find(), Err(ParseError::DuplicateFindLeaf));
    let outcome = resolve(&params, Method::Read).expect("count");
    assert_eq!(outcome.count, Count::Unlimited);
    assert!(outcome.deprecation.count_zero);
}

#[test]
fn repeated_scalar_find_with_empty_last_is_present_and_not_object() {
    let params = decode("find=a&find=");
    assert_eq!(params.find(), Err(ParseError::FindNotObject));
    assert!(params.find_present());
}

#[test]
fn repeated_empty_scalar_find_is_present_and_not_object() {
    let params = decode("find=&find=");
    assert_eq!(params.find(), Err(ParseError::FindNotObject));
    assert!(params.find_present());
}

// ---- sort (v1 reads) ----

fn sort(raw: &str) -> Result<t1scout_core::query::Dir, ParseError> {
    super::resolve_sort(&decode(raw), "date")
}

#[test]
fn sort_absent_is_newest_first() {
    assert_eq!(sort("count=5"), Ok(t1scout_core::query::Dir::Desc));
}

#[test]
fn sort_date_accepts_every_driver_spelling_in_any_case() {
    use t1scout_core::query::Dir::{Asc, Desc};
    for (value, dir) in [
        ("1", Asc),
        ("asc", Asc),
        ("ASC", Asc),
        ("ascending", Asc),
        ("AscEnding", Asc),
        ("-1", Desc),
        ("desc", Desc),
        ("DESC", Desc),
        ("descending", Desc),
        ("Descending", Desc),
    ] {
        assert_eq!(sort(&format!("sort[date]={value}")), Ok(dir), "{value}");
    }
}

#[test]
fn sort_refuses_other_directions_fields_and_shapes() {
    for raw in [
        "sort[date]=2",
        "sort[date]=up",
        "sort[date]=",
        "sort[sgv]=1",
        "sort=date",
        "sort[date][x]=1",
        "sort[date]=1&sort[sgv]=-1",
        "sort[date]=1&sort[date]=-1",
    ] {
        assert_eq!(
            sort(raw),
            Err(ParseError::BadSort { field: "date" }),
            "{raw}"
        );
    }
}

#[test]
fn sort_created_at_accepts_every_driver_spelling() {
    use t1scout_core::query::Dir::{Asc, Desc};
    for (value, dir) in [
        ("1", Asc),
        ("asc", Asc),
        ("ASC", Asc),
        ("ascending", Asc),
        ("AscEnding", Asc),
        ("-1", Desc),
        ("desc", Desc),
        ("DESC", Desc),
        ("descending", Desc),
        ("Descending", Desc),
    ] {
        let raw = format!("sort[created_at]={value}");
        assert_eq!(
            super::resolve_sort(&decode(&raw), "created_at"),
            Ok(dir),
            "{value}"
        );
    }
}

#[test]
fn sort_refuses_other_fields_for_the_collection() {
    assert_eq!(
        super::resolve_sort(&decode("sort[date]=1"), "created_at"),
        Err(ParseError::BadSort {
            field: "created_at"
        })
    );
    assert_eq!(
        super::resolve_sort(&decode("sort[created_at]=1"), "date"),
        Err(ParseError::BadSort { field: "date" })
    );
}

#[test]
fn sort_refusal_names_the_collection_sort_key() {
    assert_eq!(
        ParseError::BadSort {
            field: "created_at"
        }
        .body()
        .message,
        "sort supports only one sort[created_at] key, with 1, -1, asc, desc, ascending or descending"
    );
    assert_eq!(
        ParseError::BadSort { field: "date" }.body().message,
        "sort supports only one sort[date] key, with 1, -1, asc, desc, ascending or descending"
    );
}

// ---- sort (v1 /profiles) ----

fn profile_sort(raw: &str) -> Result<t1scout_core::query::Dir, ParseError> {
    super::resolve_profile_sort(&decode(raw))
}

/// Nightscout `query_sort`: `== '1'` → ascending, any other value → descending; no `sort` → descending.
#[test]
fn profile_sort_reads_start_date_with_any_value() {
    use t1scout_core::query::Dir::{Asc, Desc};
    for (raw, dir) in [
        ("count=5", Desc),
        ("sort[startDate]=1", Asc),
        ("sort[startDate]=-1", Desc),
        ("sort[startDate]=asc", Desc),
        ("sort[startDate]=x", Desc),
        ("sort[startDate]=", Desc),
        ("sort[startDate]=01", Desc),
    ] {
        assert_eq!(profile_sort(raw), Ok(dir), "{raw}");
    }
}

#[test]
fn profile_sort_refuses_other_and_nested_keys() {
    for raw in [
        "sort[created_at]=1",
        "sort[date]=1",
        "sort[startdate]=1",
        "sort=startDate",
        "sort[startDate][x]=1",
        "sort[startDate]=1&sort[created_at]=1",
        "sort[startDate]=1&sort[startDate]=-1",
    ] {
        assert_eq!(profile_sort(raw), Err(ParseError::BadProfileSort), "{raw}");
    }
}
