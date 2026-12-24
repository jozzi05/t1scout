//! Pure v1 entries normalisation: date/`dateString` → `sysTime`/`utcOffset`, and `_id` forms (v1-entries-054).
//!
//! `date` and `dateString` are decided on the JSON value before any cast. Empty strings and JS-falsy numbers
//! (`0`, `-0`, `0.0`) are skipped and stored `Absent` (KD-35). `false` stays a 400 (KD-3).

use bson::oid::ObjectId;
use serde::Deserialize;
use serde_json::Value;
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, UtcOffsetMinutes};

use super::doc::Sent;
use crate::cast::{CastError, Instant};
use crate::ids::parse_object_id;
use crate::pipeline::error::{FieldPath, PipelineError, Reason, cap_text};

/// Result of the v1 entries date-source rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EntryTimes {
    pub sys_time: DocInstant,
    /// From the `dateString` parse when that field produced the instant; otherwise 0.
    pub utc_offset: UtcOffsetMinutes,
    /// `""` / falsy `0` → `Absent` (KD-35); else cast.
    pub date: Sent<DocInstant>,
    /// `""` / falsy `0` → `Absent`; successful parse → `Value(instant)`.
    pub date_string: Sent<DocInstant>,
}

/// `id` after v1-entries-054, and a copied `identifier` when a non-hex string `_id` landed on a JS-falsy one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NormalisedId {
    pub id: Option<ObjectId>,
    /// `Some` when a non-hex string `_id` was copied onto a JS-falsy `identifier`. Cap already checked.
    pub identifier: Option<BoundedText<1024>>,
}

/// Pure. `None` = key missing. Empty string and JS-falsy numbers (`0`, `-0`, `0.0`) are treated as
/// missing for the sysTime choice and stored `Absent` (KD-35), decided on the JSON value before any
/// cast. `now` is the request clock, already a `DocInstant`. `doc` is the array index, `None` for a
/// single object. Failure names `date` or `dateString`, with `[i].` when `doc` is `Some`.
pub(crate) fn entry_times(
    date: Option<&Value>,
    date_string: Option<&Value>,
    now: DocInstant,
    doc: Option<usize>,
) -> Result<EntryTimes, PipelineError> {
    let (stored_date_string, parsed_string) = parse_if_used(date_string, "dateString", doc)?;
    let (stored_date, parsed_date) = parse_if_used(date, "date", doc)?;

    let (sys_time, utc_offset) = if let Some((at, offset)) = parsed_string {
        (at, offset_or_zero(offset))
    } else if let Some((at, _)) = parsed_date {
        (at, UtcOffsetMinutes::UTC)
    } else {
        (now, UtcOffsetMinutes::UTC)
    };

    Ok(EntryTimes {
        sys_time,
        utc_offset,
        date: stored_date,
        date_string: stored_date_string,
    })
}

/// Pure. Drops unusable `_id` forms. Over-long non-hex `_id` copied onto a falsy `identifier` → error
/// naming `_id` (or `[i]._id`). Over-long non-hex `_id` with a truthy `identifier` is dropped, no error.
pub(crate) fn normalise_entry_id(
    id: Option<&Value>,
    identifier: Option<&Value>,
    doc: Option<usize>,
) -> Result<NormalisedId, PipelineError> {
    let dropped = NormalisedId {
        id: None,
        identifier: None,
    };
    let Some(id) = id else {
        return Ok(dropped);
    };

    // Extended JSON first (`object-id-forms.js:57-63`): exactly one key `$oid`.
    if let Value::Object(map) = id {
        if map.len() == 1
            && let Some(Value::String(hex)) = map.get("$oid")
        {
            return Ok(NormalisedId {
                id: parse_object_id(hex),
                identifier: None,
            });
        }
        return Ok(dropped);
    }

    match id {
        Value::String(text) if text.is_empty() => Ok(dropped),
        Value::String(text) => {
            if let Some(oid) = parse_object_id(text) {
                return Ok(NormalisedId {
                    id: Some(oid),
                    identifier: None,
                });
            }
            if identifier_is_falsy(identifier) {
                let copied = BoundedText::<1024>::new(text.clone()).map_err(|_| {
                    field_error("_id", doc, Reason::Cast(CastError::TooLong { max: 1024 }))
                })?;
                Ok(NormalisedId {
                    id: None,
                    identifier: Some(copied),
                })
            } else {
                Ok(dropped)
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_) => {
            Ok(dropped)
        }
    }
}

/// KD-35: `""` and numbers whose `as_f64()` is `0.0` (`0`, `-0`, `0.0`). `0.4` is not falsy.
fn is_kd35_absent(value: &Value) -> bool {
    match value {
        Value::String(text) => text.is_empty(),
        Value::Number(number) => js_falsy_number(number),
        _ => false,
    }
}

/// JS-falsy number: `0`, `-0`, `0.0`.
fn js_falsy_number(number: &serde_json::Number) -> bool {
    number.as_f64() == Some(0.0)
}

/// Instant used for `sysTime`, with the offset recorded by a `dateString` parse.
type UsedInstant = (DocInstant, Option<UtcOffsetMinutes>);

/// Stored `Sent` and, when the field is used, the parsed instant. Skip is decided on the JSON value.
fn parse_if_used(
    value: Option<&Value>,
    field: &str,
    doc: Option<usize>,
) -> Result<(Sent<DocInstant>, Option<UsedInstant>), PipelineError> {
    match value {
        None => Ok((Sent::Absent, None)),
        Some(Value::Null) => Ok((Sent::Null, None)),
        Some(value) if is_kd35_absent(value) => Ok((Sent::Absent, None)),
        Some(value) => {
            let parsed = cast_instant(value, field, doc)?;
            Ok((Sent::Value(parsed.0), Some(parsed)))
        }
    }
}

fn cast_instant(
    value: &Value,
    field: &str,
    doc: Option<usize>,
) -> Result<UsedInstant, PipelineError> {
    match Option::<Instant>::deserialize(value) {
        Ok(Some(instant)) => {
            let at = DocInstant::new(instant.0.at.get())
                .map_err(|_| field_error(field, doc, Reason::Cast(CastError::OutOfRange)))?;
            Ok((at, instant.0.offset))
        }
        Ok(None) => Err(field_error(field, doc, Reason::Invalid)),
        Err(err) => Err(field_error(
            field,
            doc,
            Reason::from_message(&err.to_string()),
        )),
    }
}

fn offset_or_zero(offset: Option<UtcOffsetMinutes>) -> UtcOffsetMinutes {
    offset.unwrap_or(UtcOffsetMinutes::UTC)
}

fn field_path(field: &str, doc: Option<usize>) -> FieldPath {
    match doc {
        None => FieldPath::At(cap_text(field)),
        Some(i) => FieldPath::At(cap_text(&format!("[{i}].{field}"))),
    }
}

fn field_error(field: &str, doc: Option<usize>, reason: Reason) -> PipelineError {
    PipelineError::Field {
        path: field_path(field, doc),
        reason,
    }
}

/// JS `!doc.identifier`: missing, `null`, `""`, `0` / `-0` / `0.0`, `false`. Arrays and objects are truthy.
fn identifier_is_falsy(identifier: Option<&Value>) -> bool {
    match identifier {
        None | Some(Value::Null) | Some(Value::Bool(false)) => true,
        Some(Value::String(text)) => text.is_empty(),
        Some(Value::Number(number)) => js_falsy_number(number),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::ids::parse_object_id;
    use crate::pipeline::error::FieldPath;

    /// 2026-01-15T08:00:00.000Z.
    const T: i64 = 1_768_464_000_000;
    const HEX: &str = "65a4f0000000000000000001";
    const HEX_UPPER: &str = "65A4F0000000000000000001";
    const UUID: &str = "550e8400-e29b-41d4-a716-446655440000";

    fn now() -> DocInstant {
        DocInstant::new(T + 1000).expect("now in range")
    }

    fn at(ms: i64) -> DocInstant {
        DocInstant::new(ms).expect("instant in range")
    }

    fn offset(minutes: i16) -> UtcOffsetMinutes {
        UtcOffsetMinutes::new(minutes).expect("offset in range")
    }

    fn times(date: Option<&Value>, date_string: Option<&Value>) -> EntryTimes {
        entry_times(date, date_string, now(), None).expect("entry_times")
    }

    fn times_err(
        date: Option<&Value>,
        date_string: Option<&Value>,
        doc: Option<usize>,
    ) -> PipelineError {
        entry_times(date, date_string, now(), doc).expect_err("entry_times should fail")
    }

    fn assert_field(err: &PipelineError, path: &str, sent: &str, expected_display: &str) {
        let PipelineError::Field {
            path: FieldPath::At(got),
            ..
        } = err
        else {
            panic!("expected field error, got {err:?}");
        };
        assert_eq!(got, path);
        assert_eq!(err.to_string(), expected_display);
        let text = err.to_string();
        assert!(!text.contains(sent), "{text} contains {sent}");
        let (_, body) = err.v1_body();
        let body = serde_json::to_string(&body).expect("v1 body");
        assert!(!body.contains(sent), "{body} contains {sent}");
    }

    fn oid(hex: &str) -> ObjectId {
        parse_object_id(hex).expect("hex object id")
    }

    fn long_id() -> String {
        "u".repeat(1025)
    }

    // --- entry_times: dateString ---

    #[test]
    fn a1_datestring_missing_date_absent() {
        let got = times(None, None);
        assert_eq!(got.date_string, Sent::Absent);
        assert_eq!(got.sys_time, now());
        assert_eq!(got.utc_offset, offset(0));
    }

    #[test]
    fn a2_datestring_null_date_t() {
        let date = json!(T);
        let ds = json!(null);
        let got = times(Some(&date), Some(&ds));
        assert_eq!(got.date_string, Sent::Null);
        assert_eq!(got.sys_time, at(T));
        assert_eq!(got.utc_offset, offset(0));
    }

    #[test]
    fn a3_datestring_empty_date_t() {
        let date = json!(T);
        let ds = json!("");
        let got = times(Some(&date), Some(&ds));
        assert_eq!(got.date_string, Sent::Absent);
        assert_eq!(got.sys_time, at(T));
    }

    #[test]
    fn a4_datestring_zero_date_t() {
        let date = json!(T);
        let ds = json!(0);
        let got = times(Some(&date), Some(&ds));
        assert_eq!(got.date_string, Sent::Absent);
        assert_eq!(got.sys_time, at(T));
    }

    #[test]
    fn a5_datestring_neg_zero_date_t() {
        let date = json!(T);
        let ds: Value = serde_json::from_str("-0").expect("-0");
        let got = times(Some(&date), Some(&ds));
        assert_eq!(got.date_string, Sent::Absent);
        assert_eq!(got.sys_time, at(T));
    }

    #[test]
    fn a6_datestring_zero_dot_zero_date_t() {
        let date = json!(T);
        let ds: Value = serde_json::from_str("0.0").expect("0.0");
        let got = times(Some(&date), Some(&ds));
        assert_eq!(got.date_string, Sent::Absent);
        assert_eq!(got.sys_time, at(T));
    }

    #[test]
    fn a7_datestring_truthy_fraction() {
        let ds = json!(0.4);
        let got = times(None, Some(&ds));
        assert_eq!(got.date_string, Sent::Value(at(0)));
        assert_eq!(got.sys_time, at(0));
        assert_eq!(got.utc_offset, offset(0));
    }

    #[test]
    fn a8_datestring_false() {
        let ds = json!(false);
        let err = times_err(None, Some(&ds), None);
        assert_field(
            &err,
            "dateString",
            "false",
            "bad value in field dateString: expected a date",
        );
    }

    #[test]
    fn a9_datestring_true() {
        let ds = json!(true);
        let err = times_err(None, Some(&ds), None);
        assert_field(
            &err,
            "dateString",
            "true",
            "bad value in field dateString: expected a date",
        );
    }

    #[test]
    fn a10_datestring_object() {
        let ds = json!({});
        let err = times_err(None, Some(&ds), None);
        assert_field(
            &err,
            "dateString",
            "{}",
            "bad value in field dateString: expected a date",
        );
    }

    #[test]
    fn a11_datestring_array() {
        let ds = json!([2026, 0, 15]);
        let err = times_err(None, Some(&ds), None);
        assert_field(
            &err,
            "dateString",
            "[2026,0,15]",
            "bad value in field dateString: expected a date",
        );
    }

    #[test]
    fn a12_datestring_number_t() {
        let ds = json!(T);
        let got = times(None, Some(&ds));
        assert_eq!(got.date_string, Sent::Value(at(T)));
        assert_eq!(got.sys_time, at(T));
        assert_eq!(got.utc_offset, offset(0));
    }

    #[test]
    fn a13_datestring_fraction_truncated() {
        let ds = json!(1_768_464_000_000.7);
        let got = times(None, Some(&ds));
        assert_eq!(got.date_string, Sent::Value(at(T)));
        assert_eq!(got.sys_time, at(T));
    }

    #[test]
    fn a14_datestring_numeric_string() {
        let ds = json!("1768464000000");
        let got = times(None, Some(&ds));
        assert_eq!(got.date_string, Sent::Value(at(T)));
        assert_eq!(got.sys_time, at(T));
        assert_eq!(got.utc_offset, offset(0));
    }

    #[test]
    fn a15_datestring_numeric_string_below_2000() {
        let ds = json!("120");
        let err = times_err(None, Some(&ds), None);
        assert_field(
            &err,
            "dateString",
            "120",
            "bad value in field dateString: expected a date",
        );
    }

    #[test]
    fn a16_datestring_xdrip_plus_0100() {
        let ds = json!("2026-01-15T09:00:00.000+0100");
        let got = times(None, Some(&ds));
        assert_eq!(got.sys_time, at(T));
        assert_eq!(got.utc_offset, offset(60));
        assert_eq!(got.date_string, Sent::Value(at(T)));
    }

    #[test]
    fn a17_datestring_juggluco_plus_0200_with_date() {
        let date = json!(T);
        let ds = json!("2026-01-15T10:00:00.000+02:00");
        let got = times(Some(&date), Some(&ds));
        assert_eq!(got.utc_offset, offset(120));
        assert_eq!(got.sys_time, at(T));
        assert_eq!(got.date_string, Sent::Value(at(T)));
        assert_eq!(got.date, Sent::Value(at(T)));
    }

    #[test]
    fn a18_datestring_zulu() {
        let ds = json!("2026-01-15T08:00:00.000Z");
        let got = times(None, Some(&ds));
        assert_eq!(got.utc_offset, offset(0));
        assert_eq!(got.sys_time, at(T));
    }

    #[test]
    fn a19_datestring_java_nine_fraction_digits() {
        let ds = json!("2026-01-15T08:00:00.123456789Z");
        let got = times(None, Some(&ds));
        assert_eq!(got.date_string, Sent::Value(at(T + 123)));
        assert_eq!(got.sys_time, at(T + 123));
    }

    #[test]
    fn a20_datestring_offsetless_iso() {
        let ds = json!("2026-01-15T08:00:00.000");
        let got = times(None, Some(&ds));
        assert_eq!(got.date_string, Sent::Value(at(T)));
        assert_eq!(got.utc_offset, offset(0));
    }

    #[test]
    fn a21_datestring_rfc2822() {
        let ds = json!("Thu, 15 Jan 2026 08:00:00 GMT");
        let got = times(None, Some(&ds));
        assert_eq!(got.date_string, Sent::Value(at(T)));
        assert_eq!(got.utc_offset, offset(0));
    }

    #[test]
    fn a22_datestring_date_only_js() {
        let ds = json!("Thu Jan 15 2026 08:00:00 GMT+0000");
        let err = times_err(None, Some(&ds), None);
        assert_field(
            &err,
            "dateString",
            "Thu Jan 15 2026 08:00:00 GMT+0000",
            "bad value in field dateString: expected a date",
        );
    }

    #[test]
    fn a23_datestring_unparsable_with_valid_date() {
        let date = json!(T);
        let ds = json!("not-a-date");
        let err = times_err(Some(&date), Some(&ds), None);
        assert_field(
            &err,
            "dateString",
            "not-a-date",
            "bad value in field dateString: expected a date",
        );
    }

    #[test]
    fn a24_datestring_offset_plus_25() {
        let ds = json!("2026-01-15T10:00:00+25:00");
        let err = times_err(None, Some(&ds), None);
        assert_field(
            &err,
            "dateString",
            "+25:00",
            "bad value in field dateString: expected a date",
        );
    }

    #[test]
    fn a25_datestring_offset_plus_02_99() {
        let ds = json!("2026-01-15T08:00:00+02:99");
        let err = times_err(None, Some(&ds), None);
        assert_field(
            &err,
            "dateString",
            "+02:99",
            "bad value in field dateString: expected a date",
        );
    }

    #[test]
    fn a26_datestring_out_of_range() {
        let ds = json!(253_402_207_201_000_i64);
        let err = times_err(None, Some(&ds), None);
        assert_field(
            &err,
            "dateString",
            "253402207201000",
            "bad value in field dateString: number is out of range",
        );
    }

    // --- entry_times: date ---

    #[test]
    fn a27_date_missing_datestring_absent() {
        let got = times(None, None);
        assert_eq!(got.date, Sent::Absent);
        assert_eq!(got.sys_time, now());
    }

    #[test]
    fn a28_date_null() {
        let date = json!(null);
        let got = times(Some(&date), None);
        assert_eq!(got.date, Sent::Null);
        assert_eq!(got.sys_time, now());
        assert_eq!(got.utc_offset, offset(0));
    }

    #[test]
    fn a29_date_empty() {
        let date = json!("");
        let got = times(Some(&date), None);
        assert_eq!(got.date, Sent::Absent);
        assert_eq!(got.sys_time, now());
    }

    #[test]
    fn a30_date_zero_no_datestring() {
        let date = json!(0);
        let got = times(Some(&date), None);
        assert_eq!(got.date, Sent::Absent);
        assert_eq!(got.sys_time, now());
    }

    #[test]
    fn a31_date_false() {
        let date = json!(false);
        let err = times_err(Some(&date), None, None);
        assert_field(
            &err,
            "date",
            "false",
            "bad value in field date: expected a date",
        );
    }

    #[test]
    fn a32_date_true() {
        let date = json!(true);
        let err = times_err(Some(&date), None, None);
        assert_field(
            &err,
            "date",
            "true",
            "bad value in field date: expected a date",
        );
    }

    #[test]
    fn a33_date_object() {
        let date = json!({});
        let err = times_err(Some(&date), None, None);
        assert_field(
            &err,
            "date",
            "{}",
            "bad value in field date: expected a date",
        );
    }

    #[test]
    fn a34_date_array() {
        let date = json!([2026, 0, 15]);
        let err = times_err(Some(&date), None, None);
        assert_field(
            &err,
            "date",
            "[2026,0,15]",
            "bad value in field date: expected a date",
        );
    }

    #[test]
    fn a35_date_number_t_only() {
        let date = json!(T);
        let got = times(Some(&date), None);
        assert_eq!(got.sys_time, at(T));
        assert_eq!(got.utc_offset, offset(0));
        assert_eq!(got.date_string, Sent::Absent);
        assert_eq!(got.date, Sent::Value(at(T)));
    }

    #[test]
    fn a36_date_fractional() {
        let date = json!(1_768_464_000_000.7);
        let got = times(Some(&date), None);
        assert_eq!(got.date, Sent::Value(at(T)));
    }

    #[test]
    fn a37_date_numeric_string() {
        let date = json!("1768464000000");
        let got = times(Some(&date), None);
        assert_eq!(got.date, Sent::Value(at(T)));
        assert_eq!(got.sys_time, at(T));
    }

    #[test]
    fn a38_date_iso_plus_0200_offset_zero() {
        let date = json!("2026-01-15T10:00:00.000+02:00");
        let got = times(Some(&date), None);
        assert_eq!(got.date, Sent::Value(at(T)));
        assert_eq!(got.sys_time, at(T));
        assert_eq!(got.utc_offset, offset(0));
    }

    #[test]
    fn a39_date_iso_without_offset() {
        let date = json!("2026-01-15T08:00:00.000");
        let got = times(Some(&date), None);
        assert_eq!(got.date, Sent::Value(at(T)));
        assert_eq!(got.utc_offset, offset(0));
    }

    #[test]
    fn a40_date_rfc2822() {
        let date = json!("Thu, 15 Jan 2026 08:00:00 GMT");
        let got = times(Some(&date), None);
        assert_eq!(got.date, Sent::Value(at(T)));
        assert_eq!(got.utc_offset, offset(0));
    }

    #[test]
    fn a41_date_date_only_js() {
        let date = json!("Thu Jan 15 2026 08:00:00 GMT+0000");
        let err = times_err(Some(&date), None, None);
        assert_field(
            &err,
            "date",
            "Thu Jan 15 2026 08:00:00 GMT+0000",
            "bad value in field date: expected a date",
        );
    }

    #[test]
    fn a42_date_unparsable() {
        let date = json!("not-a-date");
        let err = times_err(Some(&date), None, None);
        assert_field(
            &err,
            "date",
            "not-a-date",
            "bad value in field date: expected a date",
        );
    }

    #[test]
    fn a43_date_out_of_range() {
        let date = json!(253_402_207_201_000_i64);
        let err = times_err(Some(&date), None, None);
        assert_field(
            &err,
            "date",
            "253402207201000",
            "bad value in field date: number is out of range",
        );
    }

    // --- entry_times: both fields, array index ---

    #[test]
    fn a44_datestring_wins_date_still_stored() {
        let date = json!(T + 1);
        let ds = json!(T);
        let got = times(Some(&date), Some(&ds));
        assert_eq!(got.sys_time, at(T));
        assert_eq!(got.date, Sent::Value(at(T + 1)));
        assert_eq!(got.date_string, Sent::Value(at(T)));
    }

    #[test]
    fn a45_both_empty() {
        let date = json!("");
        let ds = json!("");
        let got = times(Some(&date), Some(&ds));
        assert_eq!(got.sys_time, now());
        assert_eq!(got.utc_offset, offset(0));
        assert_eq!(got.date, Sent::Absent);
        assert_eq!(got.date_string, Sent::Absent);
    }

    #[test]
    fn a46_neither_field() {
        let got = times(None, None);
        assert_eq!(got.sys_time, now());
        assert_eq!(got.utc_offset, offset(0));
    }

    #[test]
    fn a47_unparsable_datestring_array_index() {
        let ds = json!("not-a-date");
        let err = times_err(None, Some(&ds), Some(3));
        assert_field(
            &err,
            "[3].dateString",
            "not-a-date",
            "bad value in field [3].dateString: expected a date",
        );
    }

    #[test]
    fn a48a_valid_datestring_unparsable_date() {
        let date = json!("not-a-date");
        let ds = json!(T);
        let err = times_err(Some(&date), Some(&ds), None);
        assert_field(
            &err,
            "date",
            "not-a-date",
            "bad value in field date: expected a date",
        );
    }

    #[test]
    fn a48b_date_zero_valid_datestring() {
        let date = json!(0);
        let ds = json!(T);
        let got = times(Some(&date), Some(&ds));
        assert_eq!(got.date, Sent::Absent);
        assert_eq!(got.sys_time, at(T));
        assert_eq!(got.utc_offset, offset(0));
    }

    // --- normalise_entry_id ---

    #[test]
    fn a49_lowercase_hex_id() {
        let id = json!(HEX);
        let got = normalise_entry_id(Some(&id), None, None).expect("id");
        assert_eq!(got.id, Some(oid(HEX)));
        assert_eq!(got.identifier, None);
    }

    #[test]
    fn a50_uppercase_hex_id() {
        let id = json!(HEX_UPPER);
        let got = normalise_entry_id(Some(&id), None, None).expect("id");
        assert_eq!(got.id, Some(oid(HEX)));
    }

    #[test]
    fn a51_extended_json_oid() {
        let id = json!({"$oid": HEX});
        let got = normalise_entry_id(Some(&id), None, None).expect("id");
        assert_eq!(got.id, Some(oid(HEX)));
    }

    #[test]
    fn a52_extended_json_oid_extra_key() {
        let id = json!({"$oid": HEX, "x": 1});
        let got = normalise_entry_id(Some(&id), None, None).expect("id");
        assert_eq!(got.id, None);
    }

    #[test]
    fn a53_extended_json_oid_nope() {
        let id = json!({"$oid": "nope"});
        let got = normalise_entry_id(Some(&id), None, None).expect("id");
        assert_eq!(got.id, None);
    }

    #[test]
    fn a54_id_null() {
        let id = json!(null);
        let got = normalise_entry_id(Some(&id), None, None).expect("id");
        assert_eq!(got.id, None);
        assert_eq!(got.identifier, None);
    }

    #[test]
    fn a55_id_empty() {
        let id = json!("");
        let got = normalise_entry_id(Some(&id), None, None).expect("id");
        assert_eq!(got.id, None);
        assert_eq!(got.identifier, None);
    }

    #[test]
    fn a56_id_number() {
        let id = json!(1);
        let got = normalise_entry_id(Some(&id), None, None).expect("id");
        assert_eq!(got.id, None);
        assert_eq!(got.identifier, None);
    }

    #[test]
    fn a57_id_true() {
        let id = json!(true);
        let got = normalise_entry_id(Some(&id), None, None).expect("id");
        assert_eq!(got.id, None);
        assert_eq!(got.identifier, None);
    }

    #[test]
    fn a58_id_object() {
        let id = json!({});
        let got = normalise_entry_id(Some(&id), None, None).expect("id");
        assert_eq!(got.id, None);
        assert_eq!(got.identifier, None);
    }

    #[test]
    fn a59_uuid_identifier_missing() {
        let id = json!(UUID);
        let got = normalise_entry_id(Some(&id), None, None).expect("id");
        assert_eq!(got.id, None);
        assert_eq!(got.identifier.as_ref().map(BoundedText::as_str), Some(UUID));
    }

    #[test]
    fn a60_uuid_identifier_null() {
        let id = json!(UUID);
        let identifier = json!(null);
        let got = normalise_entry_id(Some(&id), Some(&identifier), None).expect("id");
        assert_eq!(got.identifier.as_ref().map(BoundedText::as_str), Some(UUID));
    }

    #[test]
    fn a61_uuid_identifier_empty() {
        let id = json!(UUID);
        let identifier = json!("");
        let got = normalise_entry_id(Some(&id), Some(&identifier), None).expect("id");
        assert_eq!(got.identifier.as_ref().map(BoundedText::as_str), Some(UUID));
    }

    #[test]
    fn a62_uuid_identifier_zero() {
        let id = json!(UUID);
        let identifier = json!(0);
        let got = normalise_entry_id(Some(&id), Some(&identifier), None).expect("id");
        assert_eq!(got.identifier.as_ref().map(BoundedText::as_str), Some(UUID));
    }

    #[test]
    fn a63_uuid_identifier_false() {
        let id = json!(UUID);
        let identifier = json!(false);
        let got = normalise_entry_id(Some(&id), Some(&identifier), None).expect("id");
        assert_eq!(got.identifier.as_ref().map(BoundedText::as_str), Some(UUID));
    }

    #[test]
    fn a64_uuid_identifier_kept() {
        let id = json!(UUID);
        let identifier = json!("kept");
        let got = normalise_entry_id(Some(&id), Some(&identifier), None).expect("id");
        assert_eq!(got.id, None);
        assert_eq!(got.identifier, None);
    }

    #[test]
    fn a65_overlong_id_falsy_identifier() {
        let id = json!(long_id());
        let err = normalise_entry_id(Some(&id), None, None).expect_err("too long");
        assert_field(
            &err,
            "_id",
            &long_id(),
            "bad value in field _id: text is longer than 1024 characters",
        );
    }

    #[test]
    fn a66_overlong_id_array_index() {
        let id = json!(long_id());
        let err = normalise_entry_id(Some(&id), None, Some(3)).expect_err("too long");
        assert_field(
            &err,
            "[3]._id",
            &long_id(),
            "bad value in field [3]._id: text is longer than 1024 characters",
        );
    }

    #[test]
    fn a67_overlong_id_truthy_identifier() {
        let id = json!(long_id());
        let identifier = json!("kept");
        let got = normalise_entry_id(Some(&id), Some(&identifier), None).expect("dropped");
        assert_eq!(got.id, None);
        assert_eq!(got.identifier, None);
    }

    #[test]
    fn a77_distinctive_datestring_never_echoed() {
        let ds = json!("secret-not-a-date-xyz");
        let err = times_err(None, Some(&ds), None);
        assert_field(
            &err,
            "dateString",
            "secret-not-a-date-xyz",
            "bad value in field dateString: expected a date",
        );
    }
}
