//! Finite floating-point numbers.

/// A finite f64 (no NaN, no ±∞). `-0.0` is stored as `0.0` (`JSON.stringify(-0)` is "0"); nothing else is rounded.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct FiniteF64(f64);

impl FiniteF64 {
    pub const fn get(self) -> f64 {
        self.0
    }

    /// For results the caller has already proven finite. Adding `0.0` turns `-0.0` into `0.0` and keeps every
    /// other finite value bit for bit.
    pub(crate) fn from_finite(f: f64) -> Self {
        debug_assert!(f.is_finite());
        Self(f + 0.0)
    }
}

impl TryFrom<f64> for FiniteF64 {
    type Error = NotFinite;

    fn try_from(f: f64) -> Result<Self, NotFinite> {
        if f.is_finite() {
            Ok(Self(f + 0.0))
        } else {
            Err(NotFinite)
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("number is not finite")]
pub struct NotFinite;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finite_values_kept_bit_for_bit() {
        for f in [0.015, 5.5, 1e-300, 5e-324, f64::MAX] {
            let kept = FiniteF64::try_from(f).expect("finite value should be accepted");
            assert_eq!(kept.get().to_bits(), f.to_bits(), "{f:e}");
        }
    }

    #[test]
    fn nan_and_infinities_rejected() {
        assert_eq!(FiniteF64::try_from(f64::NAN), Err(NotFinite));
        assert_eq!(FiniteF64::try_from(f64::INFINITY), Err(NotFinite));
        assert_eq!(FiniteF64::try_from(f64::NEG_INFINITY), Err(NotFinite));
    }

    #[test]
    fn negative_zero_normalised() {
        let zero = FiniteF64::try_from(-0.0).expect("-0.0 is finite");
        assert_eq!(zero.get().to_bits(), 0.0f64.to_bits());
    }
}
