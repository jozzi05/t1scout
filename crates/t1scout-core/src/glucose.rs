//! Glucose values and units (ADR 0006 §5 Units). A value keeps the unit it was sent in; conversion happens on read.

use std::str::FromStr;

use crate::number::FiniteF64;

/// Nightscout's conversion factor between mg/dL and mmol/L.
pub const MGDL_PER_MMOL: f64 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlucoseUnit {
    MgDl,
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
/// clients send belong to the Nightscout layer. There is no default unit.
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
    /// Rejects values whose mg/dL form would not be finite (`value × 18`), whatever the unit, so both conversions
    /// stay finite. No domain range is checked.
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
            // Finite: `new` checked `value × 18`.
            GlucoseUnit::MmolL => FiniteF64::from_finite(self.value.get() * MGDL_PER_MMOL),
        }
    }

    pub fn to_mmol(self) -> FiniteF64 {
        match self.unit {
            GlucoseUnit::MmolL => self.value,
            // Finite: dividing a finite value by 18 can't overflow.
            GlucoseUnit::MgDl => FiniteF64::from_finite(self.value.get() / MGDL_PER_MMOL),
        }
    }
}

/// `targetTop`/`targetBottom` in one unit: the Rust side of the target CHECKs. Nightscout v1 targets are mg/dL.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlucoseTargets {
    unit: GlucoseUnit,
    top: Option<FiniteF64>,
    bottom: Option<FiniteF64>,
}

impl GlucoseTargets {
    /// `OutOfRange` when both are `None` or a value × 18 isn't finite.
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
    use super::*;

    fn finite(f: f64) -> FiniteF64 {
        FiniteF64::try_from(f).expect("test value should be finite")
    }

    fn glucose(f: f64, unit: GlucoseUnit) -> Glucose {
        Glucose::new(finite(f), unit).expect("test value should be in range")
    }

    #[test]
    fn mmol_to_mgdl() {
        assert_eq!(glucose(5.5, GlucoseUnit::MmolL).to_mgdl().get(), 99.0);
    }

    #[test]
    fn mgdl_to_mmol() {
        assert_eq!(glucose(99.0, GlucoseUnit::MgDl).to_mmol().get(), 5.5);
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
        let below = f64::from_bits(limit.to_bits() - 1);
        for sign in [1.0, -1.0] {
            for too_big in [f64::MAX, limit] {
                assert_eq!(
                    Glucose::new(finite(sign * too_big), GlucoseUnit::MmolL),
                    Err(GlucoseError::OutOfRange),
                    "{:e}",
                    sign * too_big
                );
            }
            let mgdl = glucose(sign * below, GlucoseUnit::MmolL).to_mgdl().get();
            assert!(mgdl.is_finite());
            assert_eq!(mgdl, sign * 1.797_693_134_862_315_5e308);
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
