//! Nightscout dates (ADR 0006 §5; known differences KD-1…KD-8 and KD-75 in §8).
//!
//! Expected results follow Nightscout 15.0.9 (`lib/api3/shared/dateTools.js`, `lib/server/treatments.js:499`,
//! `lib/server/devicestatus.js:110`) and moment 2.30.1 (`src/lib/create/from-string.js`, `from-anything.js`,
//! `check-overflow.js`). Numbers follow JavaScript's `Date` (ECMA-262 TimeClip).

use std::fmt;

use jiff::Timestamp;
use jiff::civil::{DateTime, Time};
use jiff::fmt::temporal::{Pieces, PiecesOffset};
use jiff::tz::Offset;
use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use t1scout_core::time::{EpochMillis, UtcOffsetMinutes};

use super::{CastError, cast_err, is_js_whitespace, js_number, reject_visits};

/// 2000-01-01T00:00:00Z. v3: a smaller number is read as seconds, a smaller result is unparsable (`dateTools.js:49-64`,
/// `const.json:49`). v1: a smaller numeric **string** is rejected (KD-1, a product decision; this constant is the
/// only place that encodes it).
const MIN_NUMERIC_MS: i64 = 946_684_800_000;

/// JavaScript `Date` reaches ±8.64e15 ms (ECMA-262 TimeClip); beyond it `new Date(n)` is invalid.
const JS_DATE_MAX_MS: i64 = 8_640_000_000_000_000;
const JS_DATE_MAX_MS_F64: f64 = 8.64e15;

/// ECMA-262 TimeClip on an f64: `None` when NaN or `|n| > 8.64e15`, else truncated toward zero.
/// Same Float arm as [`JsonNumber::clip`].
pub(crate) fn time_clip(n: f64) -> Option<i64> {
    if n.is_nan() || n.abs() > JS_DATE_MAX_MS_F64 {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "|n| ≤ 8.64e15 checked above"
    )]
    Some(n.trunc() as i64)
}

/// A parsed Nightscout date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ParsedInstant {
    pub at: EpochMillis,
    /// Some only when a string carried an offset ("Z", "-00:00" → 0). None for numbers and for offset-less ISO.
    /// #126 stores `utcOffset` 0 for None when the client sent none (Nightscout uses the server's local offset,
    /// which is 0 in the reference container: v3-common-062, U-common-2).
    pub offset: Option<UtcOffsetMinutes>,
}

/// Nightscout v1 date rules (`moment(x).isValid() ? moment.parseZone(x) : moment()`). Used for the v1 `created_at`
/// of treatments (`treatments.js:499`) and devicestatus (`devicestatus.js:110`), for v1 entries `date` and
/// `dateString` (#126), and for treatment `eventTime` (#127; KD-1, KD-2, KD-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Instant(pub ParsedInstant);

/// Nightscout v3 date rules (`dateTools.parseToMoment`, v3-common-061), for one value: `date` or `created_at`.
/// The v3-common-060 fallback is the caller's: `V3Instant::deserialize(&value)` on `date`, then on `created_at`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct V3Instant(pub ParsedInstant);

#[derive(Debug, Clone, Copy)]
enum JsonNumber {
    Int(i64),
    UInt(u64),
    Float(f64),
}

impl JsonNumber {
    /// Steps N1 and N2: None beyond ±8.64e15 (checked on the incoming type, before any cast or arithmetic), else
    /// truncated toward zero to whole ms (TimeClip).
    fn clip(self) -> Option<i64> {
        match self {
            Self::Int(n) => (-JS_DATE_MAX_MS..=JS_DATE_MAX_MS).contains(&n).then_some(n),
            Self::UInt(n) => i64::try_from(n).ok().filter(|n| *n <= JS_DATE_MAX_MS),
            Self::Float(n) => time_clip(n),
        }
    }
}

/// Step N3: jiff's range (KD-8).
fn in_range(ms: i64) -> Result<EpochMillis, CastError> {
    Timestamp::from_millisecond(ms)
        .map(|_| EpochMillis::new(ms))
        .map_err(|_| CastError::OutOfRange)
}

fn from_ms(ms: i64) -> Result<ParsedInstant, CastError> {
    Ok(ParsedInstant {
        at: in_range(ms)?,
        offset: None,
    })
}

impl Instant {
    /// v1 rule 1: a JSON number is epoch ms; no minimum.
    fn from_number(n: JsonNumber) -> Result<Self, CastError> {
        let ms = n.clip().ok_or(CastError::OutOfRange)?;
        from_ms(ms).map(Self)
    }

    /// v1 rule 2: a numeric string is epoch ms at or after 2000 (KD-1); any other string is a date string.
    fn from_str(s: &str) -> Result<Self, CastError> {
        let Ok(n) = js_number(s) else {
            return parse_date_string(s).map(Self);
        };
        let ms = JsonNumber::Float(n).clip().ok_or(CastError::OutOfRange)?;
        if ms < MIN_NUMERIC_MS {
            return Err(CastError::NotADate);
        }
        from_ms(ms).map(Self)
    }
}

/// Query-string Instant text for NsDate fields (v1-query-063, then v1 date rules).
///
/// Unlike [`Instant::from_str`], a numeric string is **not** TimeClip-truncated: the caller
/// applies operator rounding. A numeric string below 2000-01-01 is still KD-1 (`NotADate`).
/// ISO / RFC 2822 results are whole milliseconds.
pub(crate) fn parse_query_ns_date(s: &str) -> Result<f64, CastError> {
    let repaired = repair_space_offset(s);
    let text = repaired.as_ref();
    if let Ok(n) = js_number(text) {
        if n < MIN_NUMERIC_MS as f64 {
            return Err(CastError::NotADate);
        }
        return Ok(n);
    }
    parse_date_string(text).map(|parsed| parsed.at.get() as f64)
}

/// `2026-01-15T10:00:00 02:00` → `2026-01-15T10:00:00+02:00` (v1-query-063).
///
/// Upstream `lib/server/query.js:100-101`:
/// `value.replace(/([T ]\d[\d:.,]*) (\d{2}:\d{2}|\d{4}|\d{2})$/, '$1+$2')`.
/// Repair only when the head is ISO-shaped `YYYY-MM-DD[Tt]HH:MM…`.
fn repair_space_offset(s: &str) -> std::borrow::Cow<'_, str> {
    let Some((head, tail)) = s.rsplit_once(' ') else {
        return std::borrow::Cow::Borrowed(s);
    };
    if head.is_empty() || !decoded_plus_offset(head, tail) {
        return std::borrow::Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    out.push_str(head);
    out.push('+');
    out.push_str(tail);
    std::borrow::Cow::Owned(out)
}

fn decoded_plus_offset(head: &str, tail: &str) -> bool {
    if !head.as_bytes().last().is_some_and(u8::is_ascii_digit) {
        return false;
    }
    if !iso_shaped_datetime_head(head) {
        return false;
    }
    matches_unsigned_offset(tail)
}

/// `YYYY-MM-DD[Tt]HH:MM` at the start of `head`, with optional seconds / fraction after.
fn iso_shaped_datetime_head(head: &str) -> bool {
    let b = head.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    digit(0)
        && digit(1)
        && digit(2)
        && digit(3)
        && b.get(4) == Some(&b'-')
        && digit(5)
        && digit(6)
        && b.get(7) == Some(&b'-')
        && digit(8)
        && digit(9)
        && matches!(b.get(10), Some(b'T' | b't'))
        && digit(11)
        && digit(12)
        && b.get(13) == Some(&b':')
        && digit(14)
        && digit(15)
}

fn matches_unsigned_offset(tail: &str) -> bool {
    let bytes = tail.as_bytes();
    match bytes {
        [h1, h2, b':', m1, m2] | [h1, h2, m1, m2]
            if [*h1, *h2, *m1, *m2].iter().all(u8::is_ascii_digit) =>
        {
            true
        }
        [h1, h2] if h1.is_ascii_digit() && h2.is_ascii_digit() => true,
        _ => false,
    }
}

impl V3Instant {
    /// v3 rule 4: range check, truncate, then seconds → ms below 2000 (`dateTools.js:43-55`). Rule 1 (falsy `0`,
    /// `-0`, `dateTools.js:26`) needs no branch of its own: 0 × 1 000 is below 2000, so it is `NotADate` here too.
    fn from_number(n: JsonNumber) -> Result<Self, CastError> {
        let mut ms = n.clip().ok_or(CastError::NotADate)?;
        if ms < MIN_NUMERIC_MS {
            ms = ms.checked_mul(1_000).ok_or(CastError::NotADate)?;
            if ms < MIN_NUMERIC_MS {
                return Err(CastError::NotADate);
            }
        }
        from_ms(ms).map(Self)
    }

    /// v3 rules 3 and 5. A falsy `""` (rule 1) is not a number and not a date string, so it is `NotADate` here too.
    pub(crate) fn from_str(s: &str) -> Result<Self, CastError> {
        if let Ok(n) = js_number(s) {
            return Self::from_number(JsonNumber::Float(n));
        }
        let parsed = parse_date_string(s)?;
        if parsed.at.get() < MIN_NUMERIC_MS {
            return Err(CastError::NotADate);
        }
        Ok(Self(parsed))
    }
}

/// Step S: ISO 8601 as moment reads it, else RFC 2822 via `jiff::fmt::rfc2822` (KD-5, KD-75), else `NotADate`.
/// An ISO civil datetime whose offset pushes the instant outside the supported range answers `OutOfRange`
/// (still 400), not `NotADate`.
fn parse_date_string(s: &str) -> Result<ParsedInstant, CastError> {
    if let Some((datetime, offset)) = parse_iso(s.trim_start_matches(is_js_whitespace)) {
        let minutes = offset.map_or(0, UtcOffsetMinutes::get);
        let jiff_offset =
            Offset::from_seconds(i32::from(minutes) * 60).map_err(|_| CastError::NotADate)?;
        let timestamp = jiff_offset
            .to_timestamp(datetime)
            .map_err(|_| CastError::OutOfRange)?;
        return Ok(ParsedInstant {
            at: in_range(timestamp.as_millisecond())?,
            offset,
        });
    }
    let (timestamp, offset) = parse_rfc2822(s)?;
    Ok(ParsedInstant {
        at: in_range(timestamp.as_millisecond())?,
        offset: Some(offset),
    })
}

/// Step S2: jiff's `Pieces`, narrowed to moment's ISO regexes (`from-string.js:12-15`). None → try RFC 2822.
/// The input has its leading whitespace stripped (`^\s*`); trailing whitespace makes `Pieces` fail (`$`).
fn parse_iso(s: &str) -> Option<(DateTime, Option<UtcOffsetMinutes>)> {
    // moment's regexes have no `[…]` annotation; jiff takes time zone, calendar and other annotations, and only
    // reports the time zone one, so check the text.
    if s.contains('[') || !date_and_time_in_same_form(s) {
        return None;
    }
    let pieces = Pieces::parse(s).ok()?;
    let offset = match pieces.offset() {
        None => None,
        Some(PiecesOffset::Zulu) => Some(UtcOffsetMinutes::new(0).ok()?),
        Some(PiecesOffset::Numeric(numeric)) => {
            // jiff reports `+02:00:00` like `+02:00`; only the text shows moment's `[+-]HH(:?mm)?`.
            if !ends_with_moment_offset(s) {
                return None;
            }
            let minutes = i16::try_from(numeric.offset().seconds() / 60).ok()?;
            // KD-6: beyond ±24:00, or minutes above 59 (jiff already rejects the latter).
            Some(UtcOffsetMinutes::new(minutes).ok()?)
        }
        Some(_) => return None,
    };
    let time = pieces.time().unwrap_or(Time::midnight());
    // moment sets the millisecond field to the truncated fraction, then builds the date from fields, so truncate
    // before applying the offset (truncating the instant would move pre-1970 values up).
    let millis_as_nanos = time.subsec_nanosecond() / 1_000_000 * 1_000_000;
    let time = Time::new(time.hour(), time.minute(), time.second(), millis_as_nanos).ok()?;
    Some((DateTime::from_parts(pieces.date(), time), offset))
}

/// moment's extended regex takes `-` in the date only with `:` in the time, the basic one neither
/// (`from-string.js:12,14`); jiff decides per part. A time of only the hour (`T08`) fits both.
fn date_and_time_in_same_form(s: &str) -> bool {
    let Some((date, rest)) = s.split_once(['T', 't', ' ']) else {
        return true;
    };
    let time = rest
        .split_once(['Z', 'z', '+', '-'])
        .map_or(rest, |(time, _)| time);
    if time.len() <= 2 {
        return true;
    }
    date.trim_start_matches(['+', '-']).contains('-') == time.contains(':')
}

/// The input ends with moment's offset `[+-]\d\d(:?\d\d)?` (`from-string.js:12,15`).
fn ends_with_moment_offset(s: &str) -> bool {
    let sign = |c: u8| c == b'+' || c == b'-';
    let digits = |cs: &[u8]| cs.iter().all(u8::is_ascii_digit);
    match s.as_bytes() {
        [.., sg, h1, h2, b':', m1, m2] if sign(*sg) && digits(&[*h1, *h2, *m1, *m2]) => true,
        [.., sg, h1, h2, m1, m2] if sign(*sg) && digits(&[*h1, *h2, *m1, *m2]) => true,
        [.., sg, h1, h2] => sign(*sg) && digits(&[*h1, *h2]),
        _ => false,
    }
}

/// RFC 2822 after JavaScript-whitespace trim. A civil year below 1950 is `NotADate` (KD-5).
/// A timestamp jiff cannot represent (`Fri, 31 Dec 9999 23:00:00 GMT`) is `NotADate` (D23).
fn parse_rfc2822(s: &str) -> Result<(Timestamp, UtcOffsetMinutes), CastError> {
    let s = s.trim_matches(is_js_whitespace);
    let zdt = jiff::fmt::rfc2822::parse(s).map_err(|_| CastError::NotADate)?;
    if zdt.year() < 1950 {
        return Err(CastError::NotADate);
    }
    let minutes = i16::try_from(zdt.offset().seconds() / 60).map_err(|_| CastError::NotADate)?;
    let offset = UtcOffsetMinutes::new(minutes).map_err(|_| CastError::NotADate)?;
    Ok((zdt.timestamp(), offset))
}

impl<'de> Deserialize<'de> for Instant {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(InstantVisitor)
    }
}

struct InstantVisitor;

impl<'de> Visitor<'de> for InstantVisitor {
    type Value = Instant;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a date")
    }

    fn visit_i64<E: de::Error>(self, n: i64) -> Result<Instant, E> {
        Instant::from_number(JsonNumber::Int(n)).map_err(cast_err)
    }
    fn visit_u64<E: de::Error>(self, n: u64) -> Result<Instant, E> {
        Instant::from_number(JsonNumber::UInt(n)).map_err(cast_err)
    }
    fn visit_f64<E: de::Error>(self, n: f64) -> Result<Instant, E> {
        Instant::from_number(JsonNumber::Float(n)).map_err(cast_err)
    }
    fn visit_str<E: de::Error>(self, s: &str) -> Result<Instant, E> {
        Instant::from_str(s).map_err(cast_err)
    }
    fn visit_string<E: de::Error>(self, s: String) -> Result<Instant, E> {
        Instant::from_str(&s).map_err(cast_err)
    }
    fn visit_borrowed_str<E: de::Error>(self, s: &'de str) -> Result<Instant, E> {
        Instant::from_str(s).map_err(cast_err)
    }
    // KD-3: booleans, arrays and objects.
    reject_visits!(Instant, CastError::NotADate, bool);
    reject_visits!(Instant, CastError::NotADate, rest);
}

impl<'de> Deserialize<'de> for V3Instant {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(V3InstantVisitor)
    }
}

struct V3InstantVisitor;

impl<'de> Visitor<'de> for V3InstantVisitor {
    type Value = V3Instant;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a date")
    }

    fn visit_i64<E: de::Error>(self, n: i64) -> Result<V3Instant, E> {
        V3Instant::from_number(JsonNumber::Int(n)).map_err(cast_err)
    }
    fn visit_u64<E: de::Error>(self, n: u64) -> Result<V3Instant, E> {
        V3Instant::from_number(JsonNumber::UInt(n)).map_err(cast_err)
    }
    fn visit_f64<E: de::Error>(self, n: f64) -> Result<V3Instant, E> {
        V3Instant::from_number(JsonNumber::Float(n)).map_err(cast_err)
    }
    fn visit_str<E: de::Error>(self, s: &str) -> Result<V3Instant, E> {
        V3Instant::from_str(s).map_err(cast_err)
    }
    fn visit_string<E: de::Error>(self, s: String) -> Result<V3Instant, E> {
        V3Instant::from_str(&s).map_err(cast_err)
    }
    fn visit_borrowed_str<E: de::Error>(self, s: &'de str) -> Result<V3Instant, E> {
        V3Instant::from_str(s).map_err(cast_err)
    }
    // `false` is falsy (`dateTools.js:26`), `true` and objects unparsable (`:71-72`), arrays KD-4.
    reject_visits!(V3Instant, CastError::NotADate, bool);
    reject_visits!(V3Instant, CastError::NotADate, rest);
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::cast::tests::assert_cast_matrix;

    /// 2026-01-15T08:00:00Z.
    const T: i64 = 1_768_464_000_000;

    fn parsed(ms: i64, offset: Option<i16>) -> ParsedInstant {
        ParsedInstant {
            at: EpochMillis::new(ms),
            offset: offset.map(|m| UtcOffsetMinutes::new(m).expect("offset in range")),
        }
    }

    fn v1(ms: i64, offset: Option<i16>) -> Result<Option<Instant>, CastError> {
        Ok(Some(Instant(parsed(ms, offset))))
    }

    fn v3(ms: i64, offset: Option<i16>) -> Result<Option<V3Instant>, CastError> {
        Ok(Some(V3Instant(parsed(ms, offset))))
    }

    const NOT_A_DATE: CastError = CastError::NotADate;
    const OUT_OF_RANGE: CastError = CastError::OutOfRange;

    #[test]
    fn min_numeric_ms_is_2000_01_01() {
        let ts: Timestamp = "2000-01-01T00:00:00Z".parse().expect("timestamp");
        assert_eq!(ts.as_millisecond(), MIN_NUMERIC_MS);
    }

    #[test]
    fn cast_matrix_instant() {
        assert_cast_matrix::<Instant>(&[
            ("1768464000000", v1(T, None), "fa:80-83"),
            ("1768464000000.0", v1(T, None), "fa:80-83"),
            (
                "1768464000123.9",
                v1(T + 123, None),
                "fa:82 (TimeClip truncates)",
            ),
            ("1768464000", v1(1_768_464_000, None), "fa:82"),
            ("1768464000.5", v1(1_768_464_000, None), "fa:82"),
            // KD-1 group: numeric strings, MIN_NUMERIC_MS. A different KD-1 answer changes only these rows.
            ("\"1768464000000\"", v1(T, None), "KD-1"),
            ("\" 1768464000000 \"", v1(T, None), "KD-1"),
            ("\"\\ufeff1768464000000\"", v1(T, None), "KD-1"),
            ("\"1768464000.9\"", Err(NOT_A_DATE), "KD-1"),
            ("\"946684800\"", Err(NOT_A_DATE), "KD-1"),
            ("\"+0120\"", Err(NOT_A_DATE), "KD-1"),
            ("\"120\"", Err(NOT_A_DATE), "KD-1"),
            ("\"2026\"", Err(NOT_A_DATE), "KD-1"),
            ("\"1e2\"", Err(NOT_A_DATE), "KD-1"),
            ("\"20260115\"", Err(NOT_A_DATE), "KD-1"),
            ("\"1.5\"", Err(NOT_A_DATE), "KD-1"),
            ("\"0\"", Err(NOT_A_DATE), "KD-1"),
            // End of the KD-1 group.
            ("946684800000", v1(MIN_NUMERIC_MS, None), "fa:82"),
            ("946684800000.5", v1(MIN_NUMERIC_MS, None), "fa:82"),
            ("946684799.9", v1(946_684_799, None), "fa:82"),
            ("946684799999", v1(946_684_799_999, None), "fa:82"),
            ("0", v1(0, None), "fa:82"),
            ("-0", v1(0, None), "fa:82"),
            ("0.0", v1(0, None), "fa:82"),
            ("-1", v1(-1, None), "fa:82"),
            ("-1.5", v1(-1, None), "fa:82 (toward zero)"),
            ("253402207200999", v1(253_402_207_200_999, None), "fa:82"),
            ("253402207201000", Err(OUT_OF_RANGE), "KD-8"),
            ("8640000000000000", Err(OUT_OF_RANGE), "KD-8"),
            ("-8640000000000000", Err(OUT_OF_RANGE), "KD-8"),
            ("8640000000000001", Err(OUT_OF_RANGE), "N1; fa:80-83"),
            ("9223372036854775808", Err(OUT_OF_RANGE), "N1; fa:80-83"),
            ("18446744073709551615", Err(OUT_OF_RANGE), "N1; fa:80-83"),
            ("1e20", Err(OUT_OF_RANGE), "N1; fa:80-83"),
            ("-9223372036854775808", Err(OUT_OF_RANGE), "N1; fa:80-83"),
            ("-1e20", Err(OUT_OF_RANGE), "N1; fa:80-83"),
            ("\"8640000000000001\"", Err(OUT_OF_RANGE), "N1; fa:80-83"),
            ("\"\"", Err(NOT_A_DATE), "fa:38"),
            ("\" \"", Err(NOT_A_DATE), "fs:247"),
            ("\"garbage\"", Err(NOT_A_DATE), "fs:247"),
            ("\"NaN\"", Err(NOT_A_DATE), "fs:247"),
            ("\"Infinity\"", Err(NOT_A_DATE), "fs:247"),
            ("\"1e400\"", Err(NOT_A_DATE), "fs:247"),
            ("\"0x10\"", Err(NOT_A_DATE), "fs:12,46; KD-2"),
            ("\"2026-01-15T08:00:00Z\"", v1(T, Some(0)), "fs:12"),
            (
                "\"2026-01-15T10:00:00+02:00\"",
                v1(T, Some(120)),
                "fs:12, off:43-46",
            ),
            ("\"2026-01-15T10:00:00+0200\"", v1(T, Some(120)), "fs:12,15"),
            ("\"2026-01-15T10:00:00+02\"", v1(T, Some(120)), "fs:12,15"),
            (
                "\"2026-01-15 10:00:00+02:00\"",
                v1(T, Some(120)),
                "fs:12 (T| )",
            ),
            ("\"2026-01-15T06:00:00-02:00\"", v1(T, Some(-120)), "fs:12"),
            ("\"2026-01-15T08:00:00-00:00\"", v1(T, Some(0)), "off:69"),
            (
                "\"2026-01-15T10:00:00+24:00\"",
                v1(1_768_384_800_000, Some(1440)),
                "fs:12, off:55-70",
            ),
            ("\"2026-01-15T08:00:00\"", v1(T, None), "off:194-195"),
            (
                "\"2026-01-15\"",
                v1(1_768_435_200_000, None),
                "fs:12,18, off:194-195",
            ),
            ("\"20260115T080000Z\"", v1(T, Some(0)), "fs:14,24,39"),
            ("\"2026-01-15T08Z\"", v1(T, Some(0)), "fs:12,41 (HH)"),
            ("\"2026-01-15T08:00Z\"", v1(T, Some(0)), "fs:12,36 (HH:mm)"),
            ("\"+002026-01-15T08:00:00Z\"", v1(T, Some(0)), "fs:12,17"),
            (
                "\"\\u2212002026-01-15T08:00:00Z\"",
                Err(NOT_A_DATE),
                "fs:12,17 (ASCII sign)",
            ),
            ("\"9999-12-31T23:00:00-02:00\"", Err(OUT_OF_RANGE), "KD-8"),
            ("\" 2026-01-15T08:00:00Z\"", v1(T, Some(0)), "fs:12 ^\\s*"),
            (
                "\"\\u30002026-01-15T08:00:00Z\"",
                v1(T, Some(0)),
                "fs:12 ^\\s*",
            ),
            (
                "\"2026-01-15T080000Z\"",
                Err(NOT_A_DATE),
                "fs:12,14 (mixed); KD-2",
            ),
            (
                "\"20260115T08:00:00Z\"",
                Err(NOT_A_DATE),
                "fs:12,14 (mixed); KD-2",
            ),
            (
                "\"2026-01-15T08:00:00Z \"",
                Err(NOT_A_DATE),
                "fs:12 $, fs:46; KD-2",
            ),
            (
                "\"2026-01-15T08:00:00.123456Z\"",
                v1(T + 123, Some(0)),
                "msec:57",
            ),
            (
                "\"2026-01-15T08:00:00.123456789Z\"",
                v1(T + 123, Some(0)),
                "msec:57",
            ),
            (
                "\"2026-01-15T08:00:00,123Z\"",
                v1(T + 123, Some(0)),
                "fs:12,34",
            ),
            (
                "\"1969-12-31T23:59:59.9995Z\"",
                v1(-1, Some(0)),
                "msec:57, fs:12",
            ),
            (
                "\"1969-12-31T23:59:59.999999Z\"",
                v1(-1, Some(0)),
                "msec:57, fs:12",
            ),
            (
                "\"2026-01-15T08:00:00.1234567891Z\"",
                Err(NOT_A_DATE),
                "KD-5",
            ),
            ("\"2026-01-15T24:00:00Z\"", Err(NOT_A_DATE), "KD-5"),
            ("\"2026-01-15T08:00:60Z\"", v1(T + 59_000, Some(0)), "KD-7"),
            (
                "\"2026-01-15t08:00:00z\"",
                v1(T, Some(0)),
                "fs:247 (Date() accepts)",
            ),
            ("\"2026-01-15T08:00:00 Z\"", Err(NOT_A_DATE), "KD-5"),
            ("\"2026-01-15T10:00:00+02:00:30\"", Err(NOT_A_DATE), "fs:12"),
            (
                "\"2026-01-15T10:00:00+02:00:00\"",
                Err(NOT_A_DATE),
                "fs:12,15; KD-2",
            ),
            (
                "\"2026-01-15T10:00:00+020000\"",
                Err(NOT_A_DATE),
                "fs:12,15; KD-2",
            ),
            ("\"2026-01-15T10:00:00+25:00\"", Err(NOT_A_DATE), "KD-6"),
            ("\"2026-01-15T08:00:00+02:99\"", Err(NOT_A_DATE), "KD-6"),
            (
                "\"2026-01-15T08:00:00Z[Europe/Warsaw]\"",
                Err(NOT_A_DATE),
                "fs:12; KD-2",
            ),
            (
                "\"2026-01-15T08:00:00Z[u-ca=iso8601]\"",
                Err(NOT_A_DATE),
                "fs:12 (no annotation)",
            ),
            ("\"2026-W03-4\"", Err(NOT_A_DATE), "KD-5"),
            ("\"2026-015\"", Err(NOT_A_DATE), "KD-5"),
            ("\"2026-01\"", Err(NOT_A_DATE), "KD-5"),
            (
                "\"Thu, 15 Jan 2026 10:00:00 +0200\"",
                v1(T, Some(120)),
                "fs:46,178-190",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 GMT\"",
                v1(T, Some(0)),
                "fs:46-49,181-183",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 UT\"",
                v1(T, Some(0)),
                "fs:46-49,181-183",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 Z\"",
                v1(T, Some(0)),
                "fs:46-49,181-183",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 z\"",
                v1(T, Some(0)),
                "fs:46-49,181-183",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 -0000\"",
                v1(T, Some(0)),
                "fs:46-49,181-183",
            ),
            (
                "\"Thu, 15 Jan 2026 03:00:00 EST\"",
                v1(T, Some(-300)),
                "fs:51",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 +2400\"",
                v1(1_768_377_600_000, Some(1440)),
                "fs:185-188",
            ),
            (
                "\"Thu, 15 Jan 2026 06:30:00 -0130\"",
                v1(T, Some(-90)),
                "fs:185-188",
            ),
            ("\"15 Jan 2026 08:00:00 GMT\"", v1(T, Some(0)), "fs:46"),
            (
                "\"Thu, 15 Jan 2026 08:00 GMT\"",
                v1(T, Some(0)),
                "fs:46,134",
            ),
            (
                "\"Thu, 15 Jan 26 08:00:00 GMT\"",
                v1(T, Some(0)),
                "fs:141-149",
            ),
            (
                "\"Fri, 15 Jan 99 08:00:00 GMT\"",
                v1(916_387_200_000, Some(0)),
                "fs:141-149",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 GMT (comment)\"",
                v1(T, Some(0)),
                "fs:151-158",
            ),
            (
                "\" Thu,  15 Jan 2026 08:00:00 GMT \"",
                v1(T, Some(0)),
                "fs:151-158",
            ),
            (
                "\"Thu,\\t15 Jan 2026\\n08:00:00 GMT\"",
                v1(T, Some(0)),
                "fs:151-158",
            ),
            (
                "\"\\u00a0Thu, 15 Jan 2026 08:00:00 GMT\\u00a0\"",
                v1(T, Some(0)),
                "fs:151-158",
            ),
            (
                "\"\\ufeffThu, 15 Jan 2026 08:00:00 GMT\\ufeff\"",
                v1(T, Some(0)),
                "fs:151-158",
            ),
            ("\"thu, 15 jan 2026 08:00:00 GMT\"", v1(T, Some(0)), "KD-75"),
            ("\"Thu, 15 Jan 2026 08:00:00 gmt\"", v1(T, Some(0)), "KD-75"),
            ("\"THU, 15 JAN 2026 08:00:00 GMT\"", v1(T, Some(0)), "KD-75"),
            ("\"Thu 15 Jan 2026 08:00:00 GMT\"", Err(NOT_A_DATE), "KD-75"),
            (
                "\"Thu, 15 (note) Jan 2026 08:00:00 GMT\"",
                Err(NOT_A_DATE),
                "KD-75",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 (note) GMT\"",
                Err(NOT_A_DATE),
                "KD-75",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:60 GMT\"",
                v1(T + 59_000, Some(0)),
                "KD-75",
            ),
            ("\"Thu, 15 Jan 2026 08:00:00 A\"", v1(T, Some(0)), "KD-75"),
            ("\"Thu, 15 Jan 2026 08:00:00 M\"", v1(T, Some(0)), "KD-75"),
            ("\"Thu, 15 Jan 2026 08:00:00 UTC\"", v1(T, Some(0)), "KD-75"),
            ("\"Thu, 15 Jan 2026 08:00:00 XXX\"", v1(T, Some(0)), "KD-75"),
            ("\"Thu, 15 Jan 2026 08:00:00 J\"", Err(NOT_A_DATE), "fs:46"),
            ("\"Thu,15 Jan 2026 08:00:00 GMT\"", v1(T, Some(0)), "KD-75"),
            (
                "\"Thu , 15 Jan 2026 08:00:00 GMT\"",
                v1(T, Some(0)),
                "KD-75",
            ),
            (
                "\"Thu, 15 Jan 2026 08 : 00 : 00 GMT\"",
                v1(T, Some(0)),
                "KD-75",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 GMT (w(a)t)\"",
                v1(T, Some(0)),
                "KD-75",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 GMT ((comment))\"",
                v1(T, Some(0)),
                "KD-75",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 GMT (a) (b)\"",
                Err(NOT_A_DATE),
                "KD-75",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 GMT(comment)\"",
                Err(NOT_A_DATE),
                "KD-75",
            ),
            (
                "\"Thu, 15\\u00A0Jan 2026 08:00:00 GMT\"",
                Err(NOT_A_DATE),
                "KD-75",
            ),
            (
                "\"Fri, 15 Jan 2026 08:00:00 GMT\"",
                Err(NOT_A_DATE),
                "fs:160-176; KD-2",
            ),
            (
                "\"Fri, 15 Jan 026 08:00:00 GMT\"",
                Err(NOT_A_DATE),
                "fs:160-176",
            ),
            ("\"Thu, 15 Jan 026 08:00:00 GMT\"", Err(NOT_A_DATE), "KD-5"),
            (
                "\"Thu, 15 Jan 126 08:00:00 GMT\"",
                v1(T, Some(0)),
                "fs:141-149",
            ),
            ("\"15 Jan 0026 08:00:00 GMT\"", Err(NOT_A_DATE), "KD-5"),
            ("\"Thu, 15 Jan 0026 08:00:00 GMT\"", Err(NOT_A_DATE), "KD-5"),
            ("\"15 Jan 0999 08:00:00 GMT\"", Err(NOT_A_DATE), "KD-5"),
            ("\"Mon, 01 Jan 0001 00:00:00 GMT\"", Err(NOT_A_DATE), "KD-5"),
            ("\"15 Jan 1926 08:00:00 GMT\"", Err(NOT_A_DATE), "KD-5"),
            (
                "\"Mon, 30 Feb 2026 08:00:00 GMT\"",
                Err(NOT_A_DATE),
                "co:25-34",
            ),
            (
                "\"Thu, 15 Jan 2026 24:00:00 GMT\"",
                Err(NOT_A_DATE),
                "co:25-34",
            ),
            (
                "\"Thu, 15 Jan 2026 10:00:00 +2500\"",
                Err(NOT_A_DATE),
                "KD-6",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 +0099\"",
                Err(NOT_A_DATE),
                "KD-6",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 +2360\"",
                Err(NOT_A_DATE),
                "KD-6",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 +02:00\"",
                Err(NOT_A_DATE),
                "fs:46",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 +00\"",
                Err(NOT_A_DATE),
                "fs:46",
            ),
            ("\"Thu, 15 Jan 2026 08:00:00\"", Err(NOT_A_DATE), "fs:46"),
            ("\"Fri, 31 Dec 9999 23:00:00 GMT\"", Err(NOT_A_DATE), "KD-8"),
            (
                "\"Thu Jan 15 2026 08:00:00 GMT+0000\"",
                Err(NOT_A_DATE),
                "KD-2",
            ),
            ("\"2026/01/15 08:00\"", Err(NOT_A_DATE), "KD-2"),
            ("\"/Date(1768464000000)/\"", Err(NOT_A_DATE), "KD-2"),
            (
                "\"1999-12-31T23:59:59Z\"",
                v1(946_684_799_000, Some(0)),
                "fs:12",
            ),
            ("null", Ok(None), "§5-null"),
            ("true", Err(NOT_A_DATE), "KD-3"),
            ("false", Err(NOT_A_DATE), "KD-3"),
            ("[]", Err(NOT_A_DATE), "KD-3"),
            ("[1768464000000]", Err(NOT_A_DATE), "KD-3"),
            ("{}", Err(NOT_A_DATE), "KD-3"),
        ]);
    }

    #[test]
    fn cast_matrix_v3_instant() {
        assert_cast_matrix::<V3Instant>(&[
            ("1768464000000", v3(T, None), "dt:43-55"),
            ("1768464000000.0", v3(T, None), "dt:43-55"),
            ("1768464000123.9", v3(T + 123, None), "dt:44"),
            ("1768464000", v3(T, None), "dt:49-50, mom:9-10"),
            ("1768464000.5", v3(T, None), "dt:44 truncates, then dt:50"),
            ("\"1768464000000\"", v3(T, None), "dt:39-41"),
            ("\" 1768464000000 \"", v3(T, None), "dt:39-41, st:8"),
            ("\"\\ufeff1768464000000\"", v3(T, None), "dt:39-41, st:8"),
            ("\"1768464000.9\"", v3(T, None), "dt:40,44,50"),
            ("\"946684800\"", v3(MIN_NUMERIC_MS, None), "dt:40,49-50"),
            ("\"+0120\"", Err(NOT_A_DATE), "dt:52"),
            ("\"120\"", Err(NOT_A_DATE), "dt:52"),
            ("\"2026\"", Err(NOT_A_DATE), "dt:39-41,52"),
            ("\"1e2\"", Err(NOT_A_DATE), "dt:52"),
            ("\"20260115\"", Err(NOT_A_DATE), "dt:39-41,52"),
            ("\"1.5\"", Err(NOT_A_DATE), "dt:52"),
            ("\"0\"", Err(NOT_A_DATE), "dt:40,52"),
            ("946684800000", v3(MIN_NUMERIC_MS, None), "dt:49,52 (<)"),
            ("946684800000.5", v3(MIN_NUMERIC_MS, None), "dt:44,49"),
            ("946684799.9", Err(NOT_A_DATE), "dt:44,50,52"),
            ("946684799999", Err(OUT_OF_RANGE), "KD-8"),
            ("0", Err(NOT_A_DATE), "dt:26"),
            ("-0", Err(NOT_A_DATE), "dt:26"),
            ("0.0", Err(NOT_A_DATE), "dt:26"),
            ("-1", Err(NOT_A_DATE), "dt:50,52"),
            ("-1.5", Err(NOT_A_DATE), "dt:52"),
            ("253402207200999", v3(253_402_207_200_999, None), "dt:43-55"),
            ("253402207201000", Err(OUT_OF_RANGE), "KD-8"),
            ("8640000000000000", Err(OUT_OF_RANGE), "KD-8"),
            ("-8640000000000000", Err(NOT_A_DATE), "dt:50-52"),
            ("8640000000000001", Err(NOT_A_DATE), "dt:46"),
            ("9223372036854775808", Err(NOT_A_DATE), "dt:46"),
            ("18446744073709551615", Err(NOT_A_DATE), "dt:46"),
            ("1e20", Err(NOT_A_DATE), "dt:46"),
            ("-9223372036854775808", Err(NOT_A_DATE), "dt:46"),
            ("-1e20", Err(NOT_A_DATE), "dt:46"),
            ("\"8640000000000001\"", Err(NOT_A_DATE), "dt:46"),
            ("\"\"", Err(NOT_A_DATE), "dt:26"),
            ("\" \"", Err(NOT_A_DATE), "dt:59-65"),
            ("\"garbage\"", Err(NOT_A_DATE), "dt:59-65"),
            ("\"NaN\"", Err(NOT_A_DATE), "dt:59-65"),
            ("\"Infinity\"", Err(NOT_A_DATE), "dt:59-65"),
            ("\"1e400\"", Err(NOT_A_DATE), "dt:39, dt:59-65"),
            ("\"0x10\"", Err(NOT_A_DATE), "dt:40,52"),
            ("\"2026-01-15T08:00:00Z\"", v3(T, Some(0)), "dt:59, fs:12"),
            (
                "\"2026-01-15T10:00:00+02:00\"",
                v3(T, Some(120)),
                "fs:12, off:43-46",
            ),
            ("\"2026-01-15T10:00:00+0200\"", v3(T, Some(120)), "fs:12,15"),
            ("\"2026-01-15T10:00:00+02\"", v3(T, Some(120)), "fs:12,15"),
            (
                "\"2026-01-15 10:00:00+02:00\"",
                v3(T, Some(120)),
                "fs:12 (T| )",
            ),
            ("\"2026-01-15T06:00:00-02:00\"", v3(T, Some(-120)), "fs:12"),
            ("\"2026-01-15T08:00:00-00:00\"", v3(T, Some(0)), "off:69"),
            (
                "\"2026-01-15T10:00:00+24:00\"",
                v3(1_768_384_800_000, Some(1440)),
                "fs:12, off:55-70",
            ),
            ("\"2026-01-15T08:00:00\"", v3(T, None), "off:194-195"),
            (
                "\"2026-01-15\"",
                v3(1_768_435_200_000, None),
                "fs:12,18, off:194-195",
            ),
            ("\"20260115T080000Z\"", v3(T, Some(0)), "fs:14,24,39"),
            ("\"2026-01-15T08Z\"", v3(T, Some(0)), "fs:12,41 (HH)"),
            ("\"2026-01-15T08:00Z\"", v3(T, Some(0)), "fs:12,36 (HH:mm)"),
            ("\"+002026-01-15T08:00:00Z\"", v3(T, Some(0)), "fs:12,17"),
            (
                "\"\\u2212002026-01-15T08:00:00Z\"",
                Err(NOT_A_DATE),
                "fs:12,17 (ASCII sign)",
            ),
            ("\"9999-12-31T23:00:00-02:00\"", Err(OUT_OF_RANGE), "KD-8"),
            ("\" 2026-01-15T08:00:00Z\"", v3(T, Some(0)), "fs:12 ^\\s*"),
            (
                "\"\\u30002026-01-15T08:00:00Z\"",
                v3(T, Some(0)),
                "fs:12 ^\\s*",
            ),
            (
                "\"2026-01-15T080000Z\"",
                Err(NOT_A_DATE),
                "fs:12,14 (mixed)",
            ),
            (
                "\"20260115T08:00:00Z\"",
                Err(NOT_A_DATE),
                "fs:12,14 (mixed)",
            ),
            (
                "\"2026-01-15T08:00:00Z \"",
                Err(NOT_A_DATE),
                "fs:12,46, dt:64",
            ),
            (
                "\"2026-01-15T08:00:00.123456Z\"",
                v3(T + 123, Some(0)),
                "msec:57",
            ),
            (
                "\"2026-01-15T08:00:00.123456789Z\"",
                v3(T + 123, Some(0)),
                "msec:57",
            ),
            (
                "\"2026-01-15T08:00:00,123Z\"",
                v3(T + 123, Some(0)),
                "fs:12,34",
            ),
            ("\"1969-12-31T23:59:59.9995Z\"", Err(NOT_A_DATE), "dt:64"),
            ("\"1969-12-31T23:59:59.999999Z\"", Err(NOT_A_DATE), "dt:64"),
            (
                "\"2026-01-15T08:00:00.1234567891Z\"",
                Err(NOT_A_DATE),
                "KD-5",
            ),
            ("\"2026-01-15T24:00:00Z\"", Err(NOT_A_DATE), "KD-5"),
            ("\"2026-01-15T08:00:60Z\"", v3(T + 59_000, Some(0)), "KD-7"),
            ("\"2026-01-15t08:00:00z\"", v3(T, Some(0)), "KD-7"),
            ("\"2026-01-15T08:00:00 Z\"", Err(NOT_A_DATE), "KD-5"),
            ("\"2026-01-15T10:00:00+02:00:30\"", Err(NOT_A_DATE), "fs:12"),
            (
                "\"2026-01-15T10:00:00+02:00:00\"",
                Err(NOT_A_DATE),
                "fs:12,15",
            ),
            (
                "\"2026-01-15T10:00:00+020000\"",
                Err(NOT_A_DATE),
                "fs:12,15",
            ),
            ("\"2026-01-15T10:00:00+25:00\"", Err(NOT_A_DATE), "KD-6"),
            ("\"2026-01-15T08:00:00+02:99\"", Err(NOT_A_DATE), "KD-6"),
            (
                "\"2026-01-15T08:00:00Z[Europe/Warsaw]\"",
                Err(NOT_A_DATE),
                "fs:12",
            ),
            (
                "\"2026-01-15T08:00:00Z[u-ca=iso8601]\"",
                Err(NOT_A_DATE),
                "fs:12 (no annotation)",
            ),
            ("\"2026-W03-4\"", Err(NOT_A_DATE), "KD-5"),
            ("\"2026-015\"", Err(NOT_A_DATE), "KD-5"),
            ("\"2026-01\"", Err(NOT_A_DATE), "KD-5"),
            (
                "\"Thu, 15 Jan 2026 10:00:00 +0200\"",
                v3(T, Some(120)),
                "dt:62",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 GMT\"",
                v3(T, Some(0)),
                "fs:46-49,181-183",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 UT\"",
                v3(T, Some(0)),
                "fs:46-49,181-183",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 Z\"",
                v3(T, Some(0)),
                "fs:46-49,181-183",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 z\"",
                v3(T, Some(0)),
                "fs:46-49,181-183",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 -0000\"",
                v3(T, Some(0)),
                "fs:46-49,181-183",
            ),
            (
                "\"Thu, 15 Jan 2026 03:00:00 EST\"",
                v3(T, Some(-300)),
                "fs:51",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 +2400\"",
                v3(1_768_377_600_000, Some(1440)),
                "fs:185-188",
            ),
            (
                "\"Thu, 15 Jan 2026 06:30:00 -0130\"",
                v3(T, Some(-90)),
                "fs:185-188",
            ),
            ("\"15 Jan 2026 08:00:00 GMT\"", v3(T, Some(0)), "fs:46"),
            (
                "\"Thu, 15 Jan 2026 08:00 GMT\"",
                v3(T, Some(0)),
                "fs:46,134",
            ),
            (
                "\"Thu, 15 Jan 26 08:00:00 GMT\"",
                v3(T, Some(0)),
                "fs:141-149",
            ),
            ("\"Fri, 15 Jan 99 08:00:00 GMT\"", Err(NOT_A_DATE), "dt:64"),
            (
                "\"Thu, 15 Jan 2026 08:00:00 GMT (comment)\"",
                v3(T, Some(0)),
                "fs:151-158",
            ),
            (
                "\" Thu,  15 Jan 2026 08:00:00 GMT \"",
                v3(T, Some(0)),
                "fs:151-158",
            ),
            (
                "\"Thu,\\t15 Jan 2026\\n08:00:00 GMT\"",
                v3(T, Some(0)),
                "fs:151-158",
            ),
            (
                "\"\\u00a0Thu, 15 Jan 2026 08:00:00 GMT\\u00a0\"",
                v3(T, Some(0)),
                "fs:151-158",
            ),
            (
                "\"\\ufeffThu, 15 Jan 2026 08:00:00 GMT\\ufeff\"",
                v3(T, Some(0)),
                "fs:151-158",
            ),
            ("\"thu, 15 jan 2026 08:00:00 GMT\"", v3(T, Some(0)), "KD-75"),
            ("\"Thu, 15 Jan 2026 08:00:00 gmt\"", v3(T, Some(0)), "KD-75"),
            ("\"THU, 15 JAN 2026 08:00:00 GMT\"", v3(T, Some(0)), "KD-75"),
            ("\"Thu 15 Jan 2026 08:00:00 GMT\"", Err(NOT_A_DATE), "KD-75"),
            (
                "\"Thu, 15 (note) Jan 2026 08:00:00 GMT\"",
                Err(NOT_A_DATE),
                "KD-75",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 (note) GMT\"",
                Err(NOT_A_DATE),
                "KD-75",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:60 GMT\"",
                v3(T + 59_000, Some(0)),
                "KD-75",
            ),
            ("\"Thu, 15 Jan 2026 08:00:00 A\"", v3(T, Some(0)), "KD-75"),
            ("\"Thu, 15 Jan 2026 08:00:00 M\"", v3(T, Some(0)), "KD-75"),
            ("\"Thu, 15 Jan 2026 08:00:00 UTC\"", v3(T, Some(0)), "KD-75"),
            ("\"Thu, 15 Jan 2026 08:00:00 XXX\"", v3(T, Some(0)), "KD-75"),
            ("\"Thu, 15 Jan 2026 08:00:00 J\"", Err(NOT_A_DATE), "fs:46"),
            ("\"Thu,15 Jan 2026 08:00:00 GMT\"", v3(T, Some(0)), "KD-75"),
            (
                "\"Thu , 15 Jan 2026 08:00:00 GMT\"",
                v3(T, Some(0)),
                "KD-75",
            ),
            (
                "\"Thu, 15 Jan 2026 08 : 00 : 00 GMT\"",
                v3(T, Some(0)),
                "KD-75",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 GMT (w(a)t)\"",
                v3(T, Some(0)),
                "KD-75",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 GMT ((comment))\"",
                v3(T, Some(0)),
                "KD-75",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 GMT (a) (b)\"",
                Err(NOT_A_DATE),
                "KD-75",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 GMT(comment)\"",
                Err(NOT_A_DATE),
                "KD-75",
            ),
            (
                "\"Thu, 15\\u00A0Jan 2026 08:00:00 GMT\"",
                Err(NOT_A_DATE),
                "KD-75",
            ),
            (
                "\"Fri, 15 Jan 2026 08:00:00 GMT\"",
                Err(NOT_A_DATE),
                "fs:160-176",
            ),
            (
                "\"Fri, 15 Jan 026 08:00:00 GMT\"",
                Err(NOT_A_DATE),
                "fs:160-176",
            ),
            ("\"Thu, 15 Jan 026 08:00:00 GMT\"", Err(NOT_A_DATE), "KD-5"),
            (
                "\"Thu, 15 Jan 126 08:00:00 GMT\"",
                v3(T, Some(0)),
                "fs:141-149",
            ),
            ("\"15 Jan 0026 08:00:00 GMT\"", Err(NOT_A_DATE), "KD-5"),
            ("\"Thu, 15 Jan 0026 08:00:00 GMT\"", Err(NOT_A_DATE), "KD-5"),
            ("\"15 Jan 0999 08:00:00 GMT\"", Err(NOT_A_DATE), "KD-5"),
            ("\"Mon, 01 Jan 0001 00:00:00 GMT\"", Err(NOT_A_DATE), "KD-5"),
            (
                "\"15 Jan 1926 08:00:00 GMT\"",
                Err(NOT_A_DATE),
                "v3-common-061",
            ),
            (
                "\"Mon, 30 Feb 2026 08:00:00 GMT\"",
                Err(NOT_A_DATE),
                "co:25-34",
            ),
            (
                "\"Thu, 15 Jan 2026 24:00:00 GMT\"",
                Err(NOT_A_DATE),
                "co:25-34",
            ),
            (
                "\"Thu, 15 Jan 2026 10:00:00 +2500\"",
                Err(NOT_A_DATE),
                "KD-6",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 +0099\"",
                Err(NOT_A_DATE),
                "KD-6",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 +2360\"",
                Err(NOT_A_DATE),
                "KD-6",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 +02:00\"",
                Err(NOT_A_DATE),
                "fs:46",
            ),
            (
                "\"Thu, 15 Jan 2026 08:00:00 +00\"",
                Err(NOT_A_DATE),
                "fs:46",
            ),
            ("\"Thu, 15 Jan 2026 08:00:00\"", Err(NOT_A_DATE), "fs:46"),
            ("\"Fri, 31 Dec 9999 23:00:00 GMT\"", Err(NOT_A_DATE), "KD-8"),
            (
                "\"Thu Jan 15 2026 08:00:00 GMT+0000\"",
                Err(NOT_A_DATE),
                "fsf:24-31",
            ),
            ("\"2026/01/15 08:00\"", Err(NOT_A_DATE), "fsf:24-31"),
            ("\"/Date(1768464000000)/\"", Err(NOT_A_DATE), "fsf:24-31"),
            ("\"1999-12-31T23:59:59Z\"", Err(NOT_A_DATE), "dt:64"),
            ("null", Ok(None), "§5-null"),
            ("true", Err(NOT_A_DATE), "dt:71-72"),
            ("false", Err(NOT_A_DATE), "dt:26"),
            ("[]", Err(NOT_A_DATE), "dt:29-36"),
            ("[1768464000000]", Err(NOT_A_DATE), "KD-4"),
            ("{}", Err(NOT_A_DATE), "dt:71-72"),
        ]);
    }

    #[test]
    fn v3_instant_deserializes_from_value_ref() {
        let number = json!(1_768_464_000_000_i64);
        let text: Value = json!("2026-01-15T10:00:00+02:00");
        let from_number = V3Instant::deserialize(&number).expect("number date");
        let from_text = V3Instant::deserialize(&text).expect("ISO date");
        assert_eq!(from_number, V3Instant(parsed(T, None)));
        assert_eq!(from_text, V3Instant(parsed(T, Some(120))));
        // Still usable: #126 reads `date`, then `created_at`, from the same document.
        assert_eq!(number.as_i64(), Some(T));
        assert_eq!(text.as_str(), Some("2026-01-15T10:00:00+02:00"));
    }

    #[test]
    fn rfc2822_year_floor() {
        assert_eq!(
            Instant::from_str("Fri, 15 Jan 026 08:00:00 GMT"),
            Err(CastError::NotADate)
        );
        assert_eq!(
            Instant::from_str("Thu, 15 Jan 126 08:00:00 GMT"),
            Ok(Instant(parsed(T, Some(0))))
        );
        assert_eq!(
            Instant::from_str("15 Jan 1926 08:00:00 GMT"),
            Err(CastError::NotADate)
        );
        assert_eq!(
            V3Instant::from_str("Thu, 15 Jan 126 08:00:00 GMT"),
            Ok(V3Instant(parsed(T, Some(0))))
        );
        assert_eq!(
            V3Instant::from_str("15 Jan 1926 08:00:00 GMT"),
            Err(CastError::NotADate)
        );
    }

    #[test]
    fn rfc2822_overflow_is_not_a_date() {
        assert_eq!(
            Instant::from_str("Fri, 31 Dec 9999 23:00:00 GMT"),
            Err(CastError::NotADate)
        );
        assert_eq!(
            V3Instant::from_str("Fri, 31 Dec 9999 23:00:00 GMT"),
            Err(CastError::NotADate)
        );
        assert_eq!(
            Instant::from_str("9999-12-31T23:00:00-02:00"),
            Err(CastError::OutOfRange)
        );
    }

    #[test]
    fn rfc2822_js_whitespace_trim() {
        assert_eq!(
            Instant::from_str("\u{00A0}Thu, 15 Jan 2026 08:00:00 GMT\u{00A0}"),
            Ok(Instant(parsed(T, Some(0))))
        );
        assert_eq!(
            Instant::from_str("\u{FEFF}Thu, 15 Jan 2026 08:00:00 GMT\u{FEFF}"),
            Ok(Instant(parsed(T, Some(0))))
        );
        assert_eq!(
            V3Instant::from_str("\u{00A0}Thu, 15 Jan 2026 08:00:00 GMT\u{00A0}"),
            Ok(V3Instant(parsed(T, Some(0))))
        );
        assert_eq!(
            V3Instant::from_str("\u{FEFF}Thu, 15 Jan 2026 08:00:00 GMT\u{FEFF}"),
            Ok(V3Instant(parsed(T, Some(0))))
        );
    }

    #[test]
    fn query_063_repairs_iso_space_offset() {
        assert_eq!(
            repair_space_offset("2026-01-15T10:00:00 02").as_ref(),
            "2026-01-15T10:00:00+02"
        );
        assert_eq!(
            repair_space_offset("2026-01-15T10:00:00 0200").as_ref(),
            "2026-01-15T10:00:00+0200"
        );
        assert_eq!(
            parse_query_ns_date("2026-01-15T10:00:00 02").expect("repaired +02"),
            T as f64
        );
        assert_eq!(
            parse_query_ns_date("2026-01-15T10:00:00 0200").expect("repaired +0200"),
            T as f64
        );
    }

    #[test]
    fn query_063_leaves_non_space_offset_untouched() {
        for raw in [
            "2026-01-15T10:00:00 -02:00",
            "2026-01-15 10:00",
            "2026-01-15T10:00:00 2",
            "2026-01-15T10:00:00 02:0",
        ] {
            assert_eq!(repair_space_offset(raw).as_ref(), raw, "{raw}");
        }
    }
}
