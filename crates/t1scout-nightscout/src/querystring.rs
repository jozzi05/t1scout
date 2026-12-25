//! Flat `application/x-www-form-urlencoded` decode shared by the v1 and v3 query parsers.
//!
//! Rules, in order:
//! 1. Refuse a raw string longer than 16 KiB.
//! 2. Split on `&`.
//! 3. Skip empty parts.
//! 4. Split key and value at `]=` plus one when that substring is present, otherwise at the first
//!    `=`. A part with no `=` has the value `""`.
//! 5. Split before decoding, so `a%3Db=c` yields key `a=b`.
//! 6. Replace `+` with space, then decode like `decodeURIComponent`. On failure keep the whole
//!    component raw (`+` already replaced).
//! 7. Skip empty keys.
//! 8. Cap 1000 non-empty parts. The count is the number of non-empty parts after rule 3; the
//!    1001st such part is an error. Empty keys and dropped `token`/`secret` still count.
//! 9. Drop keys `token` and `secret`.
//!
//! Callers keep duplicate handling, dropping `now`, and v1 bracket nesting.

/// Longest raw query string accepted (ADR 0006 §7).
pub(crate) const MAX_QUERY_BYTES: usize = 16 * 1024;
/// Most non-empty `&`-separated parts (qs `parameterLimit`).
pub(crate) const MAX_QUERY_PARTS: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum QsError {
    #[error("query string is longer than {MAX_QUERY_BYTES} bytes")]
    TooLong,
    #[error("query string has more than {MAX_QUERY_PARTS} parameters")]
    TooManyParams,
}

/// Decode `raw` (without a leading `?`) into `(key, value)` pairs.
pub(crate) fn decode(raw: &str) -> Result<Vec<(String, String)>, QsError> {
    if raw.len() > MAX_QUERY_BYTES {
        return Err(QsError::TooLong);
    }

    let mut pairs = Vec::new();
    let mut parts = 0_usize;
    for part in raw.split('&') {
        if part.is_empty() {
            continue;
        }
        parts = parts.saturating_add(1);
        if parts > MAX_QUERY_PARTS {
            return Err(QsError::TooManyParams);
        }

        let (raw_key, raw_value) = split_part(part);
        let key = decode_component(raw_key);
        if key.is_empty() {
            continue;
        }
        if key == "token" || key == "secret" {
            continue;
        }
        pairs.push((key, decode_component(raw_value)));
    }
    Ok(pairs)
}

fn split_part(part: &str) -> (&str, &str) {
    if let Some(bracket_eq) = part.find("]=") {
        let split_at = bracket_eq.saturating_add(1);
        let key = part.get(..split_at).unwrap_or(part);
        let value = part.get(split_at.saturating_add(1)..).unwrap_or("");
        (key, value)
    } else if let Some(eq) = part.find('=') {
        let key = part.get(..eq).unwrap_or(part);
        let value = part.get(eq.saturating_add(1)..).unwrap_or("");
        (key, value)
    } else {
        (part, "")
    }
}

fn decode_component(raw: &str) -> String {
    let with_spaces = raw.replace('+', " ");
    decode_uri_component(&with_spaces).unwrap_or(with_spaces)
}

/// `decodeURIComponent`: `%HH` sequences, then UTF-8. `None` if any escape is malformed or the
/// bytes are not valid UTF-8.
fn decode_uri_component(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = *bytes.get(i)?;
        if b == b'%' {
            let hi = from_hex(*bytes.get(i.saturating_add(1))?)?;
            let lo = from_hex(*bytes.get(i.saturating_add(2))?)?;
            out.push((hi << 4) | lo);
            i = i.saturating_add(3);
        } else {
            out.push(b);
            i = i.saturating_add(1);
        }
    }
    String::from_utf8(out).ok()
}

fn from_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(raw: &str) -> Vec<(String, String)> {
        decode(raw).expect("decode")
    }

    fn one(raw: &str) -> (String, String) {
        let mut got = pairs(raw);
        assert_eq!(got.len(), 1, "{raw}");
        got.pop().expect("one pair")
    }

    #[test]
    fn qs1_plain_pair() {
        assert_eq!(pairs("a=b"), vec![("a".into(), "b".into())]);
    }

    #[test]
    fn qs2_plus_becomes_space() {
        assert_eq!(one("q=a+b"), ("q".into(), "a b".into()));
    }

    #[test]
    fn qs3_percent_twenty_becomes_space() {
        assert_eq!(one("q=a%20b"), ("q".into(), "a b".into()));
    }

    #[test]
    fn qs4_encoded_dollar_in_sort_key() {
        assert_eq!(one("sort%24desc=date"), ("sort$desc".into(), "date".into()));
    }

    #[test]
    fn qs5_encoded_dollar_in_date_key() {
        assert_eq!(one("date%24gt=1"), ("date$gt".into(), "1".into()));
    }

    #[test]
    fn qs6_encoded_pipe_in_type_in_value() {
        assert_eq!(
            one("type$in=sgv%7Cmbg"),
            ("type$in".into(), "sgv|mbg".into())
        );
    }

    #[test]
    fn qs7_plus_and_percent_in_event_type_in_value() {
        assert_eq!(
            one("eventType$in=Carb+Correction|Meal%20Bolus"),
            ("eventType$in".into(), "Carb Correction|Meal Bolus".into())
        );
    }

    #[test]
    fn qs8_malformed_or_non_utf8_percent_keeps_the_whole_component_raw() {
        assert_eq!(one("%ZZ=1"), ("%ZZ".into(), "1".into()));
        assert_eq!(one("a=%ZZ"), ("a".into(), "%ZZ".into()));
        assert_eq!(one("a=%E0%A4%A"), ("a".into(), "%E0%A4%A".into()));
        assert_eq!(one("a=%FF"), ("a".into(), "%FF".into()));
    }

    #[test]
    fn qs9_empty_parts_and_empty_keys_are_skipped() {
        assert_eq!(
            pairs("a=1&&b=2"),
            vec![("a".into(), "1".into()), ("b".into(), "2".into())]
        );
        assert_eq!(pairs("a=1&"), vec![("a".into(), "1".into())]);
        assert!(pairs("=5").is_empty());
    }

    #[test]
    fn qs10_missing_equals_gives_empty_value() {
        assert_eq!(one("type"), ("type".into(), String::new()));
    }

    #[test]
    fn qs11_literal_dollar_brackets_stay_in_the_key() {
        assert_eq!(one("sgv[$gte]=1"), ("sgv[$gte]".into(), "1".into()));
    }

    #[test]
    fn qs12_split_before_decoding_percent_equals() {
        assert_eq!(one("a%3Db=c"), ("a=b".into(), "c".into()));
    }

    #[test]
    fn qs13_equals_inside_brackets_does_not_split() {
        assert_eq!(one("a[x=1]=2"), ("a[x=1]".into(), "2".into()));
    }

    #[test]
    fn qs14_nested_find_key_stays_flat() {
        assert_eq!(
            one("find[sgv][$gte]=100"),
            ("find[sgv][$gte]".into(), "100".into())
        );
    }

    #[test]
    fn qs15_duplicate_find_pairs_are_kept() {
        assert_eq!(
            pairs("find[type]=a&find[type]=b"),
            vec![
                ("find[type]".into(), "a".into()),
                ("find[type]".into(), "b".into())
            ]
        );
    }

    #[test]
    fn qs16_token_is_dropped() {
        assert!(pairs("token=x").is_empty());
    }

    #[test]
    fn qs17_secret_is_dropped() {
        assert!(pairs("secret=x").is_empty());
    }

    #[test]
    fn qs18_duplicate_token_and_secret_are_dropped() {
        assert!(pairs("token=a&token=b").is_empty());
        assert!(pairs("secret=a&secret=b").is_empty());
    }

    #[test]
    fn qs19_query_longer_than_16_kib_is_refused_without_echo() {
        let raw = format!("token=sekrit&{}", "a".repeat(MAX_QUERY_BYTES));
        assert!(raw.len() > MAX_QUERY_BYTES);
        let err = decode(&raw).expect_err("too long");
        assert_eq!(err, QsError::TooLong);
        let display = err.to_string();
        assert!(!display.contains("sekrit"));
        assert!(!display.contains("token=sekrit"));
        assert!(!display.contains(&raw));
    }

    #[test]
    fn qs20_one_thousand_non_empty_parts_are_accepted() {
        let raw = (0..MAX_QUERY_PARTS)
            .map(|i| format!("k{i}=1"))
            .collect::<Vec<_>>()
            .join("&");
        assert_eq!(pairs(&raw).len(), MAX_QUERY_PARTS);
    }

    #[test]
    fn qs21_one_thousand_and_first_non_empty_part_is_refused() {
        let raw = (0..=MAX_QUERY_PARTS)
            .map(|i| format!("k{i}=1"))
            .collect::<Vec<_>>()
            .join("&");
        assert_eq!(decode(&raw), Err(QsError::TooManyParams));
    }

    #[test]
    fn qs21_empty_key_and_token_parts_count_toward_the_cap() {
        let raw = (0..=MAX_QUERY_PARTS)
            .map(|i| if i % 2 == 0 { "=5" } else { "token=" })
            .collect::<Vec<_>>()
            .join("&");
        assert_eq!(decode(&raw), Err(QsError::TooManyParams));
    }

    #[test]
    fn qs22_duplicate_count_pairs_are_kept() {
        assert_eq!(
            pairs("count=1&count=2"),
            vec![("count".into(), "1".into()), ("count".into(), "2".into())]
        );
    }

    #[test]
    fn qs23_encoded_brackets_decode_in_the_key() {
        assert_eq!(
            one("find%5Bdate%5D%5B%24gte%5D=1"),
            ("find[date][$gte]".into(), "1".into())
        );
    }

    #[test]
    fn qs24_trailing_percent_keeps_the_whole_value_raw() {
        assert_eq!(one("a=Temp%20Basal%"), ("a".into(), "Temp%20Basal%".into()));
    }

    #[test]
    fn qs25_bracket_equals_anywhere_splits_key_and_value() {
        assert_eq!(one("sgv=a]=b"), ("sgv=a]".into(), "b".into()));
    }
}
