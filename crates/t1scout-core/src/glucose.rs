//! Glucose values and units (ADR 0006 §5 Units). A value keeps the unit it was sent in; conversion happens on read.

use std::str::FromStr;

use crate::number::FiniteF64;

/// Nightscout's conversion factor between mg/dL and mmol/L (`MMOL_TO_MGDL`, `lib/constants.json:10`).
/// Used whenever this type converts; display and API surfaces that round do so after this conversion
/// (ADR 0006 §5). The SQL CHECKs in `migrations/0006_treatments.sql` and
/// `migrations/0013_profile_children.sql` keep `× 18.0` as a looser backstop; this Rust guard
/// (`× MGDL_PER_MMOL`) is the strict one, so the CHECK is never hit by the app.
pub const MGDL_PER_MMOL: f64 = 18.01559;

/// Storage mapping is exact (`mg/dL`, `mmol/L`) via `sqlx::Type`. [`FromStr`] is the lenient input parser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type)]
pub enum GlucoseUnit {
    #[sqlx(rename = "mg/dL")]
    MgDl,
    #[sqlx(rename = "mmol/L")]
    MmolL,
}

impl GlucoseUnit {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MgDl => "mg/dL",
            Self::MmolL => "mmol/L",
        }
    }
}

/// Canonical spellings only, in any case: "mg/dL" and "mmol/L" (so "mg/dl" parses too). Other spellings Nightscout
/// clients send belong to the Nightscout layer. There is no default unit. This is the lenient input parser; stored
/// values decode with the exact `sqlx::Type` mapping above.
impl FromStr for GlucoseUnit {
    type Err = GlucoseError;

    fn from_str(s: &str) -> Result<Self, GlucoseError> {
        [Self::MgDl, Self::MmolL]
            .into_iter()
            .find(|unit| unit.as_str().eq_ignore_ascii_case(s))
            .ok_or(GlucoseError::UnknownUnit)
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum GlucoseError {
    #[error("unknown glucose unit")]
    UnknownUnit,
    #[error("glucose value is out of range")]
    OutOfRange,
}

/// A glucose value in the unit it was sent in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glucose {
    value: FiniteF64,
    unit: GlucoseUnit,
}

impl Glucose {
    /// Rejects values whose mg/dL form would not be finite (`value × MGDL_PER_MMOL`), whatever the unit, so both
    /// conversions stay finite. No domain range is checked.
    pub fn new(value: FiniteF64, unit: GlucoseUnit) -> Result<Self, GlucoseError> {
        if !(value.get() * MGDL_PER_MMOL).is_finite() {
            return Err(GlucoseError::OutOfRange);
        }
        Ok(Self { value, unit })
    }

    /// The value as sent, bit for bit.
    pub const fn value(self) -> FiniteF64 {
        self.value
    }

    pub const fn unit(self) -> GlucoseUnit {
        self.unit
    }

    pub fn to_mgdl(self) -> FiniteF64 {
        match self.unit {
            GlucoseUnit::MgDl => self.value,
            // Finite: `new` checked `value × MGDL_PER_MMOL`.
            GlucoseUnit::MmolL => FiniteF64::from_finite(self.value.get() * MGDL_PER_MMOL),
        }
    }

    pub fn to_mmol(self) -> FiniteF64 {
        match self.unit {
            GlucoseUnit::MmolL => self.value,
            // Finite: dividing a finite value by `MGDL_PER_MMOL` can't overflow.
            GlucoseUnit::MgDl => FiniteF64::from_finite(self.value.get() / MGDL_PER_MMOL),
        }
    }
}

/// `targetTop`/`targetBottom` in one unit: the Rust side of the target CHECKs. Nightscout v1 targets are mg/dL.
/// The SQL CHECKs in `migrations/0006_treatments.sql` and `migrations/0013_profile_children.sql` are the
/// looser backstop (`× 18.0`); the Rust guard is the strict one (`× MGDL_PER_MMOL`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlucoseTargets {
    unit: GlucoseUnit,
    top: Option<FiniteF64>,
    bottom: Option<FiniteF64>,
}

impl GlucoseTargets {
    /// `OutOfRange` when both are `None` or a value × `MGDL_PER_MMOL` isn't finite.
    pub fn new(
        unit: GlucoseUnit,
        top: Option<FiniteF64>,
        bottom: Option<FiniteF64>,
    ) -> Result<Self, GlucoseError> {
        if top.is_none() && bottom.is_none() {
            return Err(GlucoseError::OutOfRange);
        }
        for value in [top, bottom].into_iter().flatten() {
            if !(value.get() * MGDL_PER_MMOL).is_finite() {
                return Err(GlucoseError::OutOfRange);
            }
        }
        Ok(Self { unit, top, bottom })
    }

    pub const fn unit(self) -> GlucoseUnit {
        self.unit
    }

    pub const fn top(self) -> Option<FiniteF64> {
        self.top
    }

    pub const fn bottom(self) -> Option<FiniteF64> {
        self.bottom
    }
}

#[cfg(test)]
mod tests {
    use sqlx::Connection;
    use sqlx::Row;

    use super::*;

    fn finite(f: f64) -> FiniteF64 {
        FiniteF64::try_from(f).expect("test value should be finite")
    }

    fn glucose(f: f64, unit: GlucoseUnit) -> Glucose {
        Glucose::new(finite(f), unit).expect("test value should be in range")
    }

    #[test]
    fn mgdl_per_mmol_is_nightscout_factor() {
        // Nightscout `MMOL_TO_MGDL` (`lib/constants.json:10`).
        assert_eq!(MGDL_PER_MMOL, 18.01559);
    }

    #[test]
    fn mmol_to_mgdl() {
        // × 18 gives 99.0.
        assert_eq!(glucose(5.5, GlucoseUnit::MmolL).to_mgdl().get(), 99.085745);
    }

    #[test]
    fn mgdl_to_mmol() {
        // ÷ 18 gives 5.5.
        assert_eq!(
            glucose(99.0, GlucoseUnit::MgDl).to_mmol().get(),
            5.495_240_511_135_078
        );
    }

    #[test]
    fn mgdl_118_to_mmol() {
        // ÷ 18 gives 6.5556; the 1-decimal display is 6.5 vs 6.6.
        assert_eq!(
            glucose(118.0, GlucoseUnit::MgDl).to_mmol().get(),
            6.549_882_629_433_729
        );
    }

    #[test]
    fn mmol_6_8_to_mgdl() {
        // × 18 gives 122.4; the integer is 123 vs 122.
        assert_eq!(glucose(6.8, GlucoseUnit::MmolL).to_mgdl().get(), 122.506012);
    }

    #[test]
    fn values_round_trip_as_sent() {
        for f in [5.5, 0.015] {
            let g = glucose(f, GlucoseUnit::MmolL);
            assert_eq!(g.value().get().to_bits(), f.to_bits());
            assert_eq!(g.to_mmol().get().to_bits(), f.to_bits());
        }
        let g = glucose(120.0, GlucoseUnit::MgDl);
        assert_eq!(g.to_mgdl().get().to_bits(), 120.0f64.to_bits());
    }

    /// Proves only that the type converts nothing when the unit matches (identity). That the value survives a
    /// SQLite `REAL` write and read bit for bit is tested with the first glucose column.
    #[test]
    fn every_three_decimal_mmol_value_round_trips() {
        for k in 0..=100_000_u32 {
            let f = f64::from(k) / 1000.0;
            let g = glucose(f, GlucoseUnit::MmolL);
            assert_eq!(g.to_mmol().get().to_bits(), f.to_bits(), "{k}");
        }
    }

    #[test]
    fn conversion_overflow_rejected() {
        let limit = f64::MAX / MGDL_PER_MMOL;
        let next = f64::from_bits(limit.to_bits() + 1);
        for sign in [1.0, -1.0] {
            assert_eq!(
                glucose(sign * limit, GlucoseUnit::MmolL).to_mgdl().get(),
                sign * f64::MAX
            );
            assert_eq!(
                Glucose::new(finite(sign * next), GlucoseUnit::MmolL),
                Err(GlucoseError::OutOfRange),
                "{:e}",
                sign * next
            );
            assert_eq!(
                Glucose::new(finite(sign * f64::MAX), GlucoseUnit::MmolL),
                Err(GlucoseError::OutOfRange),
                "{:e}",
                sign * f64::MAX
            );
        }
    }

    #[test]
    fn conversion_never_yields_negative_zero() {
        let mmol = glucose(-5e-324, GlucoseUnit::MgDl).to_mmol();
        assert_eq!(mmol.get().to_bits(), 0.0f64.to_bits());
    }

    #[test]
    fn negative_value_accepted() {
        assert!(Glucose::new(finite(-5.0), GlucoseUnit::MgDl).is_ok());
    }

    #[test]
    fn canonical_spellings_parse_and_round_trip() {
        assert_eq!("mg/dL".parse(), Ok(GlucoseUnit::MgDl));
        assert_eq!("MG/DL".parse(), Ok(GlucoseUnit::MgDl));
        assert_eq!("mg/dl".parse(), Ok(GlucoseUnit::MgDl));
        assert_eq!("mmol/L".parse(), Ok(GlucoseUnit::MmolL));
        assert_eq!("MMOL/l".parse(), Ok(GlucoseUnit::MmolL));
        for unit in [GlucoseUnit::MgDl, GlucoseUnit::MmolL] {
            assert_eq!(unit.as_str().parse(), Ok(unit));
        }
    }

    #[test]
    fn unknown_unit_rejected() {
        for s in ["mmol", "mg", "mgdl", "", " mg/dL", "mmol/dl", "foo"] {
            assert_eq!(
                s.parse::<GlucoseUnit>(),
                Err(GlucoseError::UnknownUnit),
                "{s:?}"
            );
        }
    }

    #[test]
    fn targets_require_a_value_and_finite_mgdl() {
        assert_eq!(
            GlucoseTargets::new(GlucoseUnit::MgDl, None, None),
            Err(GlucoseError::OutOfRange)
        );
        assert_eq!(
            GlucoseTargets::new(GlucoseUnit::MmolL, Some(finite(1e308)), None),
            Err(GlucoseError::OutOfRange)
        );
        let targets = GlucoseTargets::new(GlucoseUnit::MgDl, Some(finite(80.0)), None)
            .expect("one bound is enough");
        assert_eq!(targets.unit(), GlucoseUnit::MgDl);
        assert_eq!(targets.top().map(FiniteF64::get), Some(80.0));
        assert_eq!(targets.bottom(), None);
    }

    #[test]
    fn targets_conversion_overflow_rejected() {
        let limit = f64::MAX / MGDL_PER_MMOL;
        let next = f64::from_bits(limit.to_bits() + 1);

        let top_pos = GlucoseTargets::new(GlucoseUnit::MmolL, Some(finite(limit)), None)
            .expect("limit top should be in range");
        assert_eq!(top_pos.top().map(FiniteF64::get), Some(limit));
        assert_eq!(
            GlucoseTargets::new(GlucoseUnit::MmolL, Some(finite(next)), None),
            Err(GlucoseError::OutOfRange)
        );

        let top_neg = GlucoseTargets::new(GlucoseUnit::MmolL, Some(finite(-limit)), None)
            .expect("negative limit top should be in range");
        assert_eq!(top_neg.top().map(FiniteF64::get), Some(-limit));
        assert_eq!(
            GlucoseTargets::new(GlucoseUnit::MmolL, Some(finite(-next)), None),
            Err(GlucoseError::OutOfRange)
        );

        let bottom_pos = GlucoseTargets::new(GlucoseUnit::MmolL, None, Some(finite(limit)))
            .expect("limit bottom should be in range");
        assert_eq!(bottom_pos.bottom().map(FiniteF64::get), Some(limit));
        assert_eq!(
            GlucoseTargets::new(GlucoseUnit::MmolL, None, Some(finite(next))),
            Err(GlucoseError::OutOfRange)
        );

        let bottom_neg = GlucoseTargets::new(GlucoseUnit::MmolL, None, Some(finite(-limit)))
            .expect("negative limit bottom should be in range");
        assert_eq!(bottom_neg.bottom().map(FiniteF64::get), Some(-limit));
        assert_eq!(
            GlucoseTargets::new(GlucoseUnit::MmolL, None, Some(finite(-next))),
            Err(GlucoseError::OutOfRange)
        );
    }

    #[tokio::test]
    async fn glucose_unit_decodes_from_sqlite() {
        let mut conn = sqlx::SqliteConnection::connect("sqlite::memory:")
            .await
            .expect("memory sqlite");
        sqlx::query("CREATE TABLE t (v TEXT) STRICT")
            .execute(&mut conn)
            .await
            .expect("create");

        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind("mg/dL")
            .execute(&mut conn)
            .await
            .expect("insert mg/dL");
        let row = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select mg/dL");
        let got: GlucoseUnit = row.try_get("v").expect("decode mg/dL");
        assert_eq!(got, GlucoseUnit::MgDl);

        sqlx::query("DELETE FROM t")
            .execute(&mut conn)
            .await
            .expect("clear");
        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind("mmol/L")
            .execute(&mut conn)
            .await
            .expect("insert mmol/L");
        let row = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select mmol/L");
        let got: GlucoseUnit = row.try_get("v").expect("decode mmol/L");
        assert_eq!(got, GlucoseUnit::MmolL);

        sqlx::query("DELETE FROM t")
            .execute(&mut conn)
            .await
            .expect("clear");
        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind("mg/dl")
            .execute(&mut conn)
            .await
            .expect("insert mg/dl");
        let row = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select mg/dl");
        let _ = crate::row::column_decode_source(row.try_get::<GlucoseUnit, _>("v"));

        sqlx::query("DELETE FROM t")
            .execute(&mut conn)
            .await
            .expect("clear");
        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind("mmol")
            .execute(&mut conn)
            .await
            .expect("insert mmol");
        let row = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select mmol");
        let _ = crate::row::column_decode_source(row.try_get::<GlucoseUnit, _>("v"));

        sqlx::query("DELETE FROM t")
            .execute(&mut conn)
            .await
            .expect("clear");
        sqlx::query("INSERT INTO t (v) VALUES (NULL)")
            .execute(&mut conn)
            .await
            .expect("insert null");
        let row = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select null");
        let _ = crate::row::column_decode_source(row.try_get::<GlucoseUnit, _>("v"));
    }

    #[test]
    fn errors_never_contain_the_value() {
        let unknown = "secret-unit-42"
            .parse::<GlucoseUnit>()
            .expect_err("unknown unit should be rejected")
            .to_string();
        assert!(!unknown.contains("secret"));
        assert!(!unknown.chars().any(|c| c.is_ascii_digit()));

        let out_of_range = Glucose::new(finite(f64::MAX), GlucoseUnit::MmolL)
            .expect_err("f64::MAX should be rejected")
            .to_string();
        assert!(!out_of_range.chars().any(|c| c.is_ascii_digit()));
        assert!(!out_of_range.contains("mmol"));
    }
}
