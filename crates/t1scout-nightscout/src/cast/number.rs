//! Real and Integer casts (ADR 0006 §5).

use std::fmt;

use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use t1scout_core::number::FiniteF64;

use super::{CastError, cast_err, js_number, reject_visits};

/// JSON number, or a numeric string as `Number()` reads it; finite; `-0` stored as `0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Real(pub FiniteF64);

/// Whole number in `i64`. Accepts numeric strings (`"120"` → 120), as Nightscout v1's `Number()` does.
/// #126 must not use this for v3 `utcOffset`: v3-common-063 (`operationTools.js:70-75`) requires
/// `typeof utcOffset === 'number'`, so `"120"` answers 400 there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Integer(pub i64);

const I64_MIN_F64: f64 = -9_223_372_036_854_775_808.0;
const I64_MAX_EXCL_F64: f64 = 9_223_372_036_854_775_808.0;

fn real_from_f64(n: f64) -> Result<Real, CastError> {
    FiniteF64::try_from(n)
        .map(Real)
        .map_err(|_| CastError::NotFinite)
}

fn integer_from_f64(n: f64) -> Result<Integer, CastError> {
    if !n.is_finite() {
        return Err(CastError::NotFinite);
    }
    if n.fract() != 0.0 {
        return Err(CastError::NotWhole);
    }
    if !(I64_MIN_F64..I64_MAX_EXCL_F64).contains(&n) {
        return Err(CastError::OutOfRange);
    }
    // Range and fraction checked above.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "range and fraction checked above"
    )]
    Ok(Integer(n as i64))
}

fn integer_from_u64(n: u64) -> Result<Integer, CastError> {
    if n > i64::MAX as u64 {
        return Err(CastError::OutOfRange);
    }
    #[expect(clippy::cast_possible_wrap, reason = "n <= i64::MAX checked above")]
    Ok(Integer(n as i64))
}

impl Real {
    fn from_i64(n: i64) -> Result<Self, CastError> {
        real_from_f64(n as f64)
    }
    fn from_u64(n: u64) -> Result<Self, CastError> {
        real_from_f64(n as f64)
    }
    fn from_str_js(s: &str) -> Result<Self, CastError> {
        real_from_f64(js_number(s)?)
    }
}

impl Integer {
    fn from_str_js(s: &str) -> Result<Self, CastError> {
        integer_from_f64(js_number(s)?)
    }
}

impl<'de> Deserialize<'de> for Real {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(RealVisitor)
    }
}

struct RealVisitor;

impl RealVisitor {
    fn from_str<E: de::Error>(s: &str) -> Result<Real, E> {
        Real::from_str_js(s).map_err(cast_err)
    }
}

impl<'de> Visitor<'de> for RealVisitor {
    type Value = Real;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a number")
    }

    fn visit_i64<E: de::Error>(self, n: i64) -> Result<Real, E> {
        Real::from_i64(n).map_err(cast_err)
    }
    fn visit_u64<E: de::Error>(self, n: u64) -> Result<Real, E> {
        Real::from_u64(n).map_err(cast_err)
    }
    fn visit_f64<E: de::Error>(self, n: f64) -> Result<Real, E> {
        real_from_f64(n).map_err(cast_err)
    }
    fn visit_str<E: de::Error>(self, s: &str) -> Result<Real, E> {
        Self::from_str(s)
    }
    fn visit_string<E: de::Error>(self, s: String) -> Result<Real, E> {
        Self::from_str(&s)
    }
    fn visit_borrowed_str<E: de::Error>(self, s: &'de str) -> Result<Real, E> {
        Self::from_str(s)
    }
    reject_visits!(Real, CastError::NotANumber, bool);
    reject_visits!(Real, CastError::NotANumber, rest);
}

impl<'de> Deserialize<'de> for Integer {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(IntegerVisitor)
    }
}

struct IntegerVisitor;

impl IntegerVisitor {
    fn from_str<E: de::Error>(s: &str) -> Result<Integer, E> {
        Integer::from_str_js(s).map_err(cast_err)
    }
}

impl<'de> Visitor<'de> for IntegerVisitor {
    type Value = Integer;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a whole number")
    }

    fn visit_i64<E: de::Error>(self, n: i64) -> Result<Integer, E> {
        Ok(Integer(n))
    }
    fn visit_u64<E: de::Error>(self, n: u64) -> Result<Integer, E> {
        integer_from_u64(n).map_err(cast_err)
    }
    fn visit_f64<E: de::Error>(self, n: f64) -> Result<Integer, E> {
        integer_from_f64(n).map_err(cast_err)
    }
    fn visit_str<E: de::Error>(self, s: &str) -> Result<Integer, E> {
        Self::from_str(s)
    }
    fn visit_string<E: de::Error>(self, s: String) -> Result<Integer, E> {
        Self::from_str(&s)
    }
    fn visit_borrowed_str<E: de::Error>(self, s: &'de str) -> Result<Integer, E> {
        Self::from_str(s)
    }
    reject_visits!(Integer, CastError::NotANumber, bool);
    reject_visits!(Integer, CastError::NotANumber, rest);
}

#[cfg(test)]
mod tests {
    use t1scout_core::number::FiniteF64;

    use super::*;
    use crate::cast::tests::assert_cast_matrix;

    fn real(f: f64) -> Option<Real> {
        Some(Real(FiniteF64::try_from(f).expect("finite")))
    }

    fn int(n: i64) -> Option<Integer> {
        Some(Integer(n))
    }

    #[test]
    fn cast_matrix_real() {
        assert_cast_matrix(&[
            ("120", Ok(real(120.0)), "§5-Real"),
            ("120.0", Ok(real(120.0)), "§5-Real"),
            ("120.5", Ok(real(120.5)), "§5-Real"),
            ("\"120\"", Ok(real(120.0)), "Num, NsNum"),
            ("\"120.0\"", Ok(real(120.0)), "Num, NsNum"),
            ("\"+0120\"", Ok(real(120.0)), "Num"),
            ("\" 12 \"", Ok(real(12.0)), "Num (StrWhiteSpaceChar)"),
            ("\"\\t12\\n\"", Ok(real(12.0)), "Num (StrWhiteSpaceChar)"),
            (
                "\"\\u00a012\\u00a0\"",
                Ok(real(12.0)),
                "Num (StrWhiteSpaceChar)",
            ),
            ("\"\\ufeff12\"", Ok(real(12.0)), "Num (StrWhiteSpaceChar)"),
            (
                "\"\\u300012\\u2028\"",
                Ok(real(12.0)),
                "Num (StrWhiteSpaceChar)",
            ),
            (
                "\"\\u008512\"",
                Err(CastError::NotANumber),
                "Num (U+0085 isn't JS whitespace)",
            ),
            ("\"\"", Err(CastError::NotANumber), "§8-Number"),
            ("\" \"", Err(CastError::NotANumber), "§8-Number"),
            ("\"NaN\"", Err(CastError::NotANumber), "Num (NaN)"),
            ("\"inf\"", Err(CastError::NotANumber), "Num"),
            ("\"Infinity\"", Err(CastError::NotANumber), "§8-Number"),
            ("\"+Infinity\"", Err(CastError::NotANumber), "§8-Number"),
            ("\"1e2\"", Ok(real(100.0)), "Num"),
            ("\"1e400\"", Err(CastError::NotFinite), "§5-Real"),
            ("\"1e-400\"", Ok(real(0.0)), "Num"),
            ("\"0x10\"", Err(CastError::NotANumber), "§8-Number"),
            ("\"0b11\"", Err(CastError::NotANumber), "§8-Number"),
            ("\"0o7\"", Err(CastError::NotANumber), "§8-Number"),
            ("\"-0x10\"", Err(CastError::NotANumber), "Num"),
            ("\"1_000\"", Err(CastError::NotANumber), "Num"),
            ("\"١٢\"", Err(CastError::NotANumber), "Num"),
            ("\"1e\"", Err(CastError::NotANumber), "Num"),
            ("\".\"", Err(CastError::NotANumber), "Num"),
            ("\"+-1\"", Err(CastError::NotANumber), "Num"),
            ("\"1 2\"", Err(CastError::NotANumber), "Num"),
            ("\".5\"", Ok(real(0.5)), "Num"),
            ("\"-.5\"", Ok(real(-0.5)), "Num"),
            ("\"5.\"", Ok(real(5.0)), "Num"),
            ("\"1.\"", Ok(real(1.0)), "Num"),
            ("\"1.e5\"", Ok(real(100_000.0)), "Num"),
            ("\"-0\"", Ok(real(0.0)), "Num; JSON.stringify(-0)"),
            ("-0", Ok(real(0.0)), "JSON.parse(\"-0\")"),
            ("-0.0", Ok(real(0.0)), "JSON.parse(\"-0\")"),
            ("\"1.5\"", Ok(real(1.5)), "Num"),
            (
                "9223372036854775808",
                Ok(real(9.223_372_036_854_776e18)),
                "JSON.parse double",
            ),
            (
                "18446744073709551615",
                Ok(real(1.844_674_407_370_955_2e19)),
                "JSON.parse double",
            ),
            (
                "9223372036854775807",
                Ok(real(9.223_372_036_854_776e18)),
                "JSON.parse double",
            ),
            (
                "\"9223372036854775807\"",
                Ok(real(9.223_372_036_854_776e18)),
                "Num (string → double 2^63)",
            ),
            (
                "-9223372036854775808",
                Ok(real(-9.223_372_036_854_776e18)),
                "JSON.parse double",
            ),
            (
                "9223372036854775808.0",
                Ok(real(9.223_372_036_854_776e18)),
                "KD-9",
            ),
            (
                "-9223372036854775808.0",
                Ok(real(-9.223_372_036_854_776e18)),
                "§5-Integer",
            ),
            ("1e20", Ok(real(1e20)), "KD-9"),
            (
                "41.451325226529804",
                Ok(real(41.451_325_226_529_804)),
                "JSON.parse (correctly rounded)",
            ),
            (
                "29.522828029774182",
                Ok(real(29.522_828_029_774_182)),
                "JSON.parse (correctly rounded)",
            ),
            ("5e-324", Ok(real(5e-324)), "as sent"),
            ("null", Ok(None), "§5-null"),
            ("true", Err(CastError::NotANumber), "§5-Real"),
            ("[]", Err(CastError::NotANumber), "§5-Real"),
            ("[1]", Err(CastError::NotANumber), "§5-Real"),
            ("{}", Err(CastError::NotANumber), "§5-Real"),
            (
                "\"2026-01-15T08:00:00Z\"",
                Err(CastError::NotANumber),
                "Num",
            ),
            ("\"garbage\"", Err(CastError::NotANumber), "Num"),
        ]);
    }

    #[test]
    fn cast_matrix_integer() {
        assert_cast_matrix(&[
            ("120", Ok(int(120)), "§5-Integer"),
            ("120.0", Ok(int(120)), "§5-Integer"),
            ("120.5", Err(CastError::NotWhole), "KD-9"),
            ("\"120\"", Ok(int(120)), "Num, NsNum"),
            ("\"120.0\"", Ok(int(120)), "Num, NsNum"),
            ("\"+0120\"", Ok(int(120)), "Num"),
            ("\" 12 \"", Ok(int(12)), "Num (StrWhiteSpaceChar)"),
            ("\"\\t12\\n\"", Ok(int(12)), "Num (StrWhiteSpaceChar)"),
            (
                "\"\\u00a012\\u00a0\"",
                Ok(int(12)),
                "Num (StrWhiteSpaceChar)",
            ),
            ("\"\\ufeff12\"", Ok(int(12)), "Num (StrWhiteSpaceChar)"),
            (
                "\"\\u300012\\u2028\"",
                Ok(int(12)),
                "Num (StrWhiteSpaceChar)",
            ),
            (
                "\"\\u008512\"",
                Err(CastError::NotANumber),
                "Num (U+0085 isn't JS whitespace)",
            ),
            ("\"\"", Err(CastError::NotANumber), "§8-Number"),
            ("\" \"", Err(CastError::NotANumber), "§8-Number"),
            ("\"NaN\"", Err(CastError::NotANumber), "Num (NaN)"),
            ("\"inf\"", Err(CastError::NotANumber), "Num"),
            ("\"Infinity\"", Err(CastError::NotANumber), "§8-Number"),
            ("\"+Infinity\"", Err(CastError::NotANumber), "§8-Number"),
            ("\"1e2\"", Ok(int(100)), "Num"),
            ("\"1e400\"", Err(CastError::NotFinite), "§8-Number"),
            ("\"1e-400\"", Ok(int(0)), "Num"),
            ("\"0x10\"", Err(CastError::NotANumber), "§8-Number"),
            ("\"0b11\"", Err(CastError::NotANumber), "§8-Number"),
            ("\"0o7\"", Err(CastError::NotANumber), "§8-Number"),
            ("\"-0x10\"", Err(CastError::NotANumber), "Num"),
            ("\"1_000\"", Err(CastError::NotANumber), "Num"),
            ("\"١٢\"", Err(CastError::NotANumber), "Num"),
            ("\"1e\"", Err(CastError::NotANumber), "Num"),
            ("\".\"", Err(CastError::NotANumber), "Num"),
            ("\"+-1\"", Err(CastError::NotANumber), "Num"),
            ("\"1 2\"", Err(CastError::NotANumber), "Num"),
            ("\".5\"", Err(CastError::NotWhole), "KD-9"),
            ("\"-.5\"", Err(CastError::NotWhole), "KD-9"),
            ("\"5.\"", Ok(int(5)), "Num"),
            ("\"1.\"", Ok(int(1)), "Num"),
            ("\"1.e5\"", Ok(int(100_000)), "Num"),
            ("\"-0\"", Ok(int(0)), "Num"),
            ("-0", Ok(int(0)), "JSON.parse(\"-0\")"),
            ("-0.0", Ok(int(0)), "JSON.parse(\"-0\")"),
            ("\"1.5\"", Err(CastError::NotWhole), "KD-9"),
            ("9223372036854775808", Err(CastError::OutOfRange), "KD-9"),
            ("18446744073709551615", Err(CastError::OutOfRange), "KD-9"),
            ("9223372036854775807", Ok(int(i64::MAX)), "§5-Integer"),
            (
                "\"9223372036854775807\"",
                Err(CastError::OutOfRange),
                "KD-9",
            ),
            ("-9223372036854775808", Ok(int(i64::MIN)), "§5-Integer"),
            ("9223372036854775808.0", Err(CastError::OutOfRange), "KD-9"),
            ("-9223372036854775808.0", Ok(int(i64::MIN)), "§5-Integer"),
            ("1e20", Err(CastError::OutOfRange), "KD-9"),
            ("5e-324", Err(CastError::NotWhole), "as sent"),
            ("null", Ok(None), "§5-null"),
            (
                "true",
                Err(CastError::NotANumber),
                "§5-Integer; §8 wrong types",
            ),
            (
                "[]",
                Err(CastError::NotANumber),
                "§5-Integer; §8 wrong types",
            ),
            (
                "[1]",
                Err(CastError::NotANumber),
                "§5-Integer; §8 wrong types",
            ),
            (
                "{}",
                Err(CastError::NotANumber),
                "§5-Integer; §8 wrong types",
            ),
            (
                "\"2026-01-15T08:00:00Z\"",
                Err(CastError::NotANumber),
                "Num",
            ),
            ("\"garbage\"", Err(CastError::NotANumber), "Num"),
        ]);
    }
}
