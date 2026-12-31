//! `Last-Modified` HTTP dates from client or stored instants.
//!
//! Endpoints must format with [`last_modified`], not `httpdate` or `headers::LastModified`: those
//! panic before 1970 and after 9999.

use axum::http::HeaderValue;
use jiff::Timestamp;
use jiff::fmt::rfc2822::{DateTimeParser, DateTimePrinter};
use t1scout_core::time::EpochMillis;

/// IMF-fixdate `Last-Modified` for `at`, or `None` when the instant cannot be a valid HTTP date.
///
/// The range is jiff's [`Timestamp`] range, the same as [`t1scout_core::time::DocInstant`]. Beyond
/// that range, or when the UTC year is negative, this returns `None` and the caller sends no
/// `Last-Modified`. For the `If-Modified-Since` / 304 check, `None` means "never 304".
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first caller is the v1 entries endpoint (#143)")
)]
pub(crate) fn last_modified(at: EpochMillis) -> Option<HeaderValue> {
    let ts = Timestamp::from_millisecond(at.get()).ok()?;
    let formatted = DateTimePrinter::new()
        .timestamp_to_rfc9110_string(&ts)
        .ok()?;
    HeaderValue::try_from(formatted).ok()
}

/// `If-Modified-Since` in epoch ms, read as an RFC 2822 date (an IMF-fixdate is one). JS `new Date()` also reads ISO
/// strings; here those, garbage and non-ASCII values are `None`, so the caller answers 200, the safe direction (KD-84).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 entries reads (#143)")
)]
pub(crate) fn if_modified_since(value: &HeaderValue) -> Option<EpochMillis> {
    let ts = DateTimeParser::new()
        .parse_timestamp(value.as_bytes())
        .ok()?;
    Some(EpochMillis::new(ts.as_millisecond()))
}

#[cfg(test)]
mod tests {
    use t1scout_core::time::{DocInstant, EpochMillis};

    use axum::http::HeaderValue;

    use super::{if_modified_since, last_modified};

    fn header(ms: i64) -> Option<String> {
        last_modified(EpochMillis::new(ms))
            .map(|value| value.to_str().expect("IMF-fixdate is ASCII").to_owned())
    }

    fn utc_ms(year: i16, month: i8, day: i8, hour: i8, minute: i8, second: i8) -> i64 {
        jiff::tz::Offset::UTC
            .to_timestamp(jiff::civil::datetime(
                year, month, day, hour, minute, second, 0,
            ))
            .expect("UTC civil datetime is in jiff's range")
            .as_millisecond()
    }

    #[test]
    fn known_value() {
        assert_eq!(header(0).as_deref(), Some("Thu, 01 Jan 1970 00:00:00 GMT"));
        assert_eq!(
            header(1_768_464_001_999).as_deref(),
            Some("Thu, 15 Jan 2026 08:00:01 GMT")
        );
    }

    #[test]
    fn pre_epoch_floors_like_js() {
        assert_eq!(header(-1).as_deref(), Some("Wed, 31 Dec 1969 23:59:59 GMT"));
    }

    #[test]
    fn small_positive_year_pads_four_digits() {
        assert_eq!(
            header(utc_ms(50, 1, 1, 0, 0, 0)).as_deref(),
            Some("Sat, 01 Jan 0050 00:00:00 GMT")
        );
    }

    #[test]
    fn doc_instant_max_formats() {
        assert_eq!(
            header(DocInstant::MAX).as_deref(),
            Some("Thu, 30 Dec 9999 22:00:00 GMT")
        );
    }

    #[test]
    fn beyond_jiff_range_gives_none() {
        assert_eq!(header(DocInstant::MAX + 1), None);
        assert_eq!(header(EpochMillis::HTTP_DATE_LIMIT.get() - 1), None);
        assert_eq!(header(EpochMillis::HTTP_DATE_LIMIT.get()), None);
    }

    #[test]
    fn negative_year_gives_none() {
        assert_eq!(header(DocInstant::MIN), None);
        assert_eq!(header(utc_ms(-1, 12, 31, 23, 59, 59)), None);
        assert_eq!(
            header(utc_ms(0, 1, 1, 0, 0, 0)).as_deref(),
            Some("Sat, 01 Jan 0000 00:00:00 GMT")
        );
    }

    #[test]
    fn extremes_never_panic() {
        assert_eq!(header(i64::MIN), None);
        assert_eq!(header(i64::MAX), None);
    }

    fn since(value: &str) -> Option<i64> {
        if_modified_since(&HeaderValue::from_str(value).expect("header")).map(EpochMillis::get)
    }

    #[test]
    fn if_modified_since_reads_imf_fixdate() {
        assert_eq!(
            since("Thu, 15 Jan 2026 08:00:01 GMT"),
            Some(1_768_464_001_000)
        );
        assert_eq!(since("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
    }

    #[test]
    fn if_modified_since_round_trips_last_modified() {
        let sent = header(1_768_464_001_999).expect("header");
        assert_eq!(since(&sent), Some(1_768_464_001_000));
    }

    #[test]
    fn if_modified_since_iso_and_garbage_are_absent() {
        assert_eq!(since("2026-01-15T08:00:01.000Z"), None);
        assert_eq!(since("not a date"), None);
        assert_eq!(since(""), None);
    }
}
