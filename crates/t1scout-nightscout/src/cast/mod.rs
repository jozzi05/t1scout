//! Cast Nightscout JSON values to column types (ADR 0006 §5).
//!
//! Expected results follow Nightscout (`Number()` for coerced numbers, the spec IDs), then the known
//! differences in ADR 0006 §8. `null` is stored as absent.

mod instant;
mod number;
mod units;

use std::fmt;

use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};

pub(crate) use instant::{Instant, V3Instant, parse_query_ns_date, time_clip};
pub(crate) use number::{Integer, Real};
pub(crate) use units::NsUnits;

/// Why a value couldn't be cast. Messages name the reason, never the value (ADR §3 step 6).
/// A value of the wrong JSON type gets the adapter's own "expected …" variant; there is no generic wrong-type error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum CastError {
    #[error("expected a number")]
    NotANumber,
    #[error("number is not finite")]
    NotFinite,
    #[error("expected a whole number")]
    NotWhole,
    #[error("number is out of range")]
    OutOfRange,
    #[error("expected a date")]
    NotADate,
    #[error("expected a boolean")]
    NotABoolean,
    #[error("expected text")]
    NotText,
    #[error("text is longer than {max} characters")]
    TooLong { max: usize },
    #[error("unknown glucose unit")]
    UnknownUnit,
    #[error("more than {} stores", t1scout_core::profile::MAX_STORES_PER_PROFILE)]
    TooManyStores,
    #[error(
        "more than {} schedule items",
        t1scout_core::profile::MAX_SCHEDULE_ITEMS
    )]
    TooManyScheduleItems,
    #[error("expected HH:MM")]
    BadTime,
    #[error("glucose value is out of range")]
    GlucoseOutOfRange,
}

impl CastError {
    /// The variant whose Display equals `msg` exactly, else `None`. Step 5 (`pipeline::error`) needs it because a
    /// cast adapter's error comes back from `serde_json::Error`, which keeps only the message
    /// (`D::Error::custom(cast_error)`), and a `Value` deserializer adds no position to it. Anchored: the whole
    /// message must match (a prefix, suffix or position text gives `None`), so a serde message that merely contains a
    /// cast text is never taken for one. `TooLong` takes `text is longer than ` + ASCII digits + ` characters`, and
    /// the candidate must render back to `msg` (so `007` is refused).
    pub(crate) fn from_message(msg: &str) -> Option<CastError> {
        let candidate = match msg
            .strip_prefix("text is longer than ")
            .and_then(|rest| rest.strip_suffix(" characters"))
        {
            Some(digits) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
                CastError::TooLong {
                    max: digits.parse().ok()?,
                }
            }
            Some(_) => return None,
            None => [
                CastError::NotANumber,
                CastError::NotFinite,
                CastError::NotWhole,
                CastError::OutOfRange,
                CastError::NotADate,
                CastError::NotABoolean,
                CastError::NotText,
                CastError::UnknownUnit,
                CastError::TooManyStores,
                CastError::TooManyScheduleItems,
                CastError::BadTime,
                CastError::GlucoseOutOfRange,
            ]
            .into_iter()
            .find(|candidate| candidate.to_string() == msg)?,
        };
        (candidate.to_string() == msg).then_some(candidate)
    }
}

/// ECMAScript StrWhiteSpaceChar (ECMA-262 §7.1.4.1): `char::is_whitespace` minus U+0085, plus U+FEFF. Also the set of
/// JavaScript's regex `\s`, so it serves moment's `^\s*`.
pub(crate) fn is_js_whitespace(c: char) -> bool {
    (c.is_whitespace() && c != '\u{0085}') || c == '\u{FEFF}'
}

/// JavaScript `Number(string)` for decimal literals (ECMA-262 §7.1.4.1.1 StringToNumber): trim `is_js_whitespace`
/// at both ends; reject empty; accept only `[0-9+\-.eE]` (so 0x/0b/0o, Infinity, inf, NaN, `_` separators and
/// non-ASCII digits are rejected); then `f64::from_str` (whose grammar for these characters equals
/// StrDecimalLiteral: "1.", ".5", "1.e5" ok; "1e", ".", "+-1" error); then finite, else NotFinite.
pub(crate) fn js_number(s: &str) -> Result<f64, CastError> {
    let trimmed = s.trim_matches(is_js_whitespace);
    if trimmed.is_empty() {
        return Err(CastError::NotANumber);
    }
    if !trimmed
        .bytes()
        .all(|b| matches!(b, b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E'))
    {
        return Err(CastError::NotANumber);
    }
    let n = trimmed.parse::<f64>().map_err(|_| CastError::NotANumber)?;
    if n.is_finite() {
        Ok(n)
    } else {
        Err(CastError::NotFinite)
    }
}

fn cast_err<E: de::Error>(err: CastError) -> E {
    E::custom(err)
}

/// Reject JSON types this adapter does not take. Every `visit_*` a JSON value can reach is listed so serde's
/// default `invalid type` message, which echoes the value, cannot appear.
macro_rules! reject_visits {
    ($val:ty, $err:expr, bool) => {
        fn visit_bool<E: de::Error>(self, _: bool) -> Result<$val, E> {
            Err(cast_err($err))
        }
    };
    ($val:ty, $err:expr, number) => {
        fn visit_i64<E: de::Error>(self, _: i64) -> Result<$val, E> {
            Err(cast_err($err))
        }
        fn visit_u64<E: de::Error>(self, _: u64) -> Result<$val, E> {
            Err(cast_err($err))
        }
        fn visit_f64<E: de::Error>(self, _: f64) -> Result<$val, E> {
            Err(cast_err($err))
        }
    };
    ($val:ty, $err:expr, str) => {
        fn visit_str<E: de::Error>(self, _: &str) -> Result<$val, E> {
            Err(cast_err($err))
        }
        fn visit_string<E: de::Error>(self, _: String) -> Result<$val, E> {
            Err(cast_err($err))
        }
        fn visit_borrowed_str<E: de::Error>(self, _: &'de str) -> Result<$val, E> {
            Err(cast_err($err))
        }
    };
    ($val:ty, $err:expr, rest) => {
        fn visit_unit<E: de::Error>(self) -> Result<$val, E> {
            Err(cast_err($err))
        }
        fn visit_none<E: de::Error>(self) -> Result<$val, E> {
            Err(cast_err($err))
        }
        fn visit_some<D: Deserializer<'de>>(self, _: D) -> Result<$val, D::Error> {
            Err(cast_err($err))
        }
        fn visit_seq<A: SeqAccess<'de>>(self, _: A) -> Result<$val, A::Error> {
            Err(cast_err($err))
        }
        fn visit_map<A: MapAccess<'de>>(self, _: A) -> Result<$val, A::Error> {
            Err(cast_err($err))
        }
    };
}
pub(super) use reject_visits;

/// JSON `true`/`false` only; anything else is [`CastError::NotABoolean`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Bool(pub bool);

impl<'de> Deserialize<'de> for Bool {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(BoolVisitor)
    }
}

struct BoolVisitor;

impl<'de> Visitor<'de> for BoolVisitor {
    type Value = Bool;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a boolean")
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Bool, E> {
        Ok(Bool(v))
    }

    reject_visits!(Bool, CastError::NotABoolean, number);
    reject_visits!(Bool, CastError::NotABoolean, str);
    reject_visits!(Bool, CastError::NotABoolean, rest);
}

/// JSON string of at most `MAX` Unicode scalar values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Text<const MAX: usize>(pub String);

impl<'de, const MAX: usize> Deserialize<'de> for Text<MAX> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(TextVisitor::<MAX>)
    }
}

struct TextVisitor<const MAX: usize>;

impl<const MAX: usize> TextVisitor<MAX> {
    fn check_len<E: de::Error>(s: &str) -> Result<(), E> {
        if s.len() > MAX && s.chars().count() > MAX {
            Err(cast_err(CastError::TooLong { max: MAX }))
        } else {
            Ok(())
        }
    }
}

impl<'de, const MAX: usize> Visitor<'de> for TextVisitor<MAX> {
    type Value = Text<MAX>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("text")
    }

    fn visit_str<E: de::Error>(self, s: &str) -> Result<Text<MAX>, E> {
        Self::check_len(s)?;
        Ok(Text(s.to_owned()))
    }
    fn visit_string<E: de::Error>(self, s: String) -> Result<Text<MAX>, E> {
        Self::check_len(&s)?;
        Ok(Text(s))
    }
    fn visit_borrowed_str<E: de::Error>(self, s: &'de str) -> Result<Text<MAX>, E> {
        Self::check_len(s)?;
        Ok(Text(s.to_owned()))
    }
    reject_visits!(Text<MAX>, CastError::NotText, bool);
    reject_visits!(Text<MAX>, CastError::NotText, number);
    reject_visits!(Text<MAX>, CastError::NotText, rest);
}

#[cfg(test)]
pub(crate) mod tests {
    use serde::Deserialize;
    use serde_json::Value;

    use super::*;

    /// JSON text → `Value` → `Option::<A>::deserialize(&value)`. Exact (bit-exact for reals) or
    /// `err.to_string() == CastError::X.to_string()`. Echo check when the input has ≥ 3 non-whitespace chars.
    type MatrixRow<A> = (&'static str, Result<Option<A>, CastError>, &'static str);

    pub(crate) fn assert_cast_matrix<A>(rows: &[MatrixRow<A>])
    where
        A: for<'de> Deserialize<'de> + CastEq + fmt::Debug,
    {
        for (index, (json_text, expected, source)) in rows.iter().enumerate() {
            let value: Value = serde_json::from_str(json_text).expect("matrix row is JSON text");
            let got = Option::<A>::deserialize(&value);
            match (got, expected) {
                (Ok(got), Ok(expected)) => {
                    assert!(
                        CastEq::cast_eq(&got, expected),
                        "row {index} ({source}): got {got:?}, expected {expected:?}"
                    );
                }
                (Err(err), Err(expected)) => {
                    let message = err.to_string();
                    assert_eq!(message, expected.to_string(), "row {index} ({source})");
                    if json_text.chars().filter(|c| !c.is_whitespace()).count() >= 3 {
                        assert!(
                            !message.contains(json_text),
                            "row {index} ({source}): error echoed the input"
                        );
                    }
                    if let Some(decoded) = value.as_str()
                        && decoded.chars().filter(|c| !c.is_whitespace()).count() >= 3
                    {
                        assert!(
                            !message.contains(decoded),
                            "row {index} ({source}): error echoed the decoded string"
                        );
                    }
                }
                (got, expected) => {
                    panic!("row {index} ({source}): got {got:?}, expected {expected:?}");
                }
            }
        }
    }

    pub(crate) trait CastEq {
        fn cast_eq(&self, other: &Self) -> bool;
    }

    impl CastEq for Real {
        fn cast_eq(&self, other: &Self) -> bool {
            self.0.get().to_bits() == other.0.get().to_bits()
        }
    }

    impl<T: CastEq> CastEq for Option<T> {
        fn cast_eq(&self, other: &Self) -> bool {
            match (self, other) {
                (None, None) => true,
                (Some(a), Some(b)) => a.cast_eq(b),
                _ => false,
            }
        }
    }

    impl CastEq for Integer {
        fn cast_eq(&self, other: &Self) -> bool {
            self == other
        }
    }
    impl CastEq for Bool {
        fn cast_eq(&self, other: &Self) -> bool {
            self == other
        }
    }
    impl<const MAX: usize> CastEq for Text<MAX> {
        fn cast_eq(&self, other: &Self) -> bool {
            self == other
        }
    }
    impl CastEq for NsUnits {
        fn cast_eq(&self, other: &Self) -> bool {
            self == other
        }
    }
    impl CastEq for Instant {
        fn cast_eq(&self, other: &Self) -> bool {
            self == other
        }
    }
    impl CastEq for V3Instant {
        fn cast_eq(&self, other: &Self) -> bool {
            self == other
        }
    }

    fn all_cast_messages() -> Vec<String> {
        [
            CastError::NotANumber,
            CastError::NotFinite,
            CastError::NotWhole,
            CastError::OutOfRange,
            CastError::NotADate,
            CastError::NotABoolean,
            CastError::NotText,
            CastError::TooLong { max: 5 },
            CastError::UnknownUnit,
            CastError::TooManyStores,
            CastError::TooManyScheduleItems,
            CastError::BadTime,
            CastError::GlucoseOutOfRange,
        ]
        .into_iter()
        .map(|e| e.to_string())
        .collect()
    }

    #[test]
    fn js_whitespace_set() {
        for c in '\u{0009}'..='\u{000D}' {
            assert!(is_js_whitespace(c), "{c:?}");
        }
        for c in [
            '\u{0020}', '\u{00A0}', '\u{1680}', '\u{2028}', '\u{2029}', '\u{202F}', '\u{205F}',
            '\u{3000}', '\u{FEFF}',
        ] {
            assert!(is_js_whitespace(c), "{c:?}");
        }
        for c in '\u{2000}'..='\u{200A}' {
            assert!(is_js_whitespace(c), "{c:?}");
        }
        assert!(!is_js_whitespace('\u{0085}'));
        assert!(!is_js_whitespace('\u{200B}'));
        assert!(!is_js_whitespace('a'));
    }

    #[test]
    fn cast_error_messages_are_distinct() {
        let messages = all_cast_messages();
        for (i, a) in messages.iter().enumerate() {
            for b in messages.iter().skip(i + 1) {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn cast_matrix_bool() {
        assert_cast_matrix(&[
            ("true", Ok(Some(Bool(true))), "§5-Boolean"),
            ("false", Ok(Some(Bool(false))), "§5-Boolean"),
            ("\"true\"", Err(CastError::NotABoolean), "§5-Boolean"),
            ("\"false\"", Err(CastError::NotABoolean), "§5-Boolean"),
            ("1", Err(CastError::NotABoolean), "§5-Boolean"),
            ("0", Err(CastError::NotABoolean), "§5-Boolean"),
            ("[]", Err(CastError::NotABoolean), "§5-Boolean"),
            ("{}", Err(CastError::NotABoolean), "§5-Boolean"),
            ("null", Ok(None), "§5-null"),
        ]);
    }

    #[test]
    fn cast_matrix_text() {
        assert_cast_matrix::<Text<5>>(&[
            ("\"abcde\"", Ok(Some(Text("abcde".into()))), "§7 text caps"),
            ("\"\"", Ok(Some(Text(String::new()))), "§7 text caps"),
            ("\"ąęółż\"", Ok(Some(Text("ąęółż".into()))), "§7 text caps"),
            (
                "\"abcdef\"",
                Err(CastError::TooLong { max: 5 }),
                "§8 §7 caps",
            ),
            (
                "\"ąęółżź\"",
                Err(CastError::TooLong { max: 5 }),
                "§8 §7 caps",
            ),
            ("12", Err(CastError::NotText), "§5-Text"),
            ("true", Err(CastError::NotText), "§5-Text"),
            ("[]", Err(CastError::NotText), "§8 wrong types"),
            ("{}", Err(CastError::NotText), "§8 wrong types"),
            ("null", Ok(None), "§5-null"),
        ]);
    }

    fn assert_echo_free<A>(inputs: &[&str])
    where
        A: for<'de> Deserialize<'de> + fmt::Debug,
    {
        let allowed = all_cast_messages();
        for input in inputs {
            let value: Value = serde_json::from_str(input).expect("echo input is JSON");
            let err = Option::<A>::deserialize(&value)
                .expect_err(&format!("expected {input} to be rejected"));
            let message = err.to_string();
            assert!(
                allowed.iter().any(|m| m == &message),
                "{message} is not a CastError message"
            );
            assert!(!message.contains(input), "error echoed {input}: {message}");
            if let Some(decoded) = value.as_str() {
                assert!(
                    !message.contains(decoded),
                    "error echoed decoded {decoded}: {message}"
                );
            }
        }
    }

    #[test]
    fn errors_never_echo_the_input() {
        let inputs = [
            "true",
            "\"secret-123\"",
            "[120]",
            "{\"a\":1}",
            "\"2026-13-45T99:99:99Z\"",
        ];
        assert_echo_free::<Real>(&inputs);
        assert_echo_free::<Integer>(&inputs);
        // `true` is a valid Bool, so leave it out explicitly.
        assert_echo_free::<Bool>(&inputs[1..]);
        assert_echo_free::<Text<5>>(&inputs);
        assert_echo_free::<NsUnits>(&inputs);
        assert_echo_free::<Instant>(&inputs);
        assert_echo_free::<V3Instant>(&inputs);
    }

    #[test]
    fn option_absent_and_null_are_none() {
        fn assert_none<T>()
        where
            T: for<'de> Deserialize<'de>,
        {
            #[derive(Deserialize)]
            struct Wrap<T> {
                #[serde(default = "Option::default")]
                x: Option<T>,
            }
            let absent: Wrap<T> = serde_json::from_str("{}").expect("empty object");
            let null: Wrap<T> = serde_json::from_str("{\"x\":null}").expect("null field");
            assert!(absent.x.is_none());
            assert!(null.x.is_none());
        }
        assert_none::<Real>();
        assert_none::<Instant>();
        assert_none::<V3Instant>();
    }

    #[test]
    fn non_option_null_is_rejected() {
        fn assert_null<T>(expected: CastError)
        where
            T: for<'de> Deserialize<'de> + fmt::Debug,
        {
            #[derive(Debug, Deserialize)]
            struct Wrap<T> {
                #[expect(
                    dead_code,
                    reason = "serde needs the field; the test inspects the error"
                )]
                x: T,
            }
            let null: Value = serde_json::from_str("{\"x\":null}").expect("null field");
            let err = Wrap::<T>::deserialize(&null).expect_err("null should be rejected");
            assert_eq!(err.to_string(), expected.to_string());
            let absent: Value = serde_json::from_str("{}").expect("empty object");
            let missing = Wrap::<T>::deserialize(&absent).expect_err("absent field");
            let message = missing.to_string();
            assert!(message.contains('x'), "{message}");
            assert!(message.contains("missing field"), "{message}");
        }
        assert_null::<Real>(CastError::NotANumber);
        assert_null::<Integer>(CastError::NotANumber);
        assert_null::<Bool>(CastError::NotABoolean);
        assert_null::<Text<5>>(CastError::NotText);
        assert_null::<NsUnits>(CastError::UnknownUnit);
        assert_null::<Instant>(CastError::NotADate);
        assert_null::<V3Instant>(CastError::NotADate);
    }
}
