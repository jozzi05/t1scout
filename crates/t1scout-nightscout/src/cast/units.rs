//! Nightscout glucose-unit spellings (ADR 0006 §5, v1-status-032).

use std::fmt;
use std::str::FromStr;

use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use t1scout_core::glucose::GlucoseUnit;

use super::{CastError, cast_err, reject_visits};

/// A glucose unit as Nightscout clients spell it (v1-status-032, ADR §5 Units): "mg/dl", "mg/dL", "mmol", "mmol/L",
/// any case. `original` is Some(text) when the text isn't exactly `GlucoseUnit::as_str()`, so output round-trips.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NsUnits {
    pub unit: GlucoseUnit,
    pub original: Option<String>,
}

impl NsUnits {
    pub(crate) fn parse(s: &str) -> Result<Self, CastError> {
        let unit = if s.eq_ignore_ascii_case("mmol") {
            GlucoseUnit::MmolL
        } else {
            GlucoseUnit::from_str(s).map_err(|_| CastError::UnknownUnit)?
        };
        let original = (s != unit.as_str()).then(|| s.to_owned());
        Ok(Self { unit, original })
    }
}

impl<'de> Deserialize<'de> for NsUnits {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(NsUnitsVisitor)
    }
}

struct NsUnitsVisitor;

impl NsUnitsVisitor {
    fn from_str<E: de::Error>(s: &str) -> Result<NsUnits, E> {
        NsUnits::parse(s).map_err(cast_err)
    }
}

impl<'de> Visitor<'de> for NsUnitsVisitor {
    type Value = NsUnits;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a glucose unit")
    }

    fn visit_str<E: de::Error>(self, s: &str) -> Result<NsUnits, E> {
        Self::from_str(s)
    }
    fn visit_string<E: de::Error>(self, s: String) -> Result<NsUnits, E> {
        Self::from_str(&s)
    }
    fn visit_borrowed_str<E: de::Error>(self, s: &'de str) -> Result<NsUnits, E> {
        Self::from_str(s)
    }
    reject_visits!(NsUnits, CastError::UnknownUnit, bool);
    reject_visits!(NsUnits, CastError::UnknownUnit, number);
    reject_visits!(NsUnits, CastError::UnknownUnit, rest);
}

#[cfg(test)]
mod tests {
    use t1scout_core::glucose::GlucoseUnit;

    use super::*;
    use crate::cast::CastError;
    use crate::cast::tests::assert_cast_matrix;

    fn units(unit: GlucoseUnit, original: Option<&str>) -> Option<NsUnits> {
        Some(NsUnits {
            unit,
            original: original.map(str::to_owned),
        })
    }

    #[test]
    fn cast_matrix_units() {
        assert_cast_matrix(&[
            (
                "\"mg/dl\"",
                Ok(units(GlucoseUnit::MgDl, Some("mg/dl"))),
                "v1-status-032",
            ),
            (
                "\"mg/dL\"",
                Ok(units(GlucoseUnit::MgDl, None)),
                "v1-status-032",
            ),
            (
                "\"MG/DL\"",
                Ok(units(GlucoseUnit::MgDl, Some("MG/DL"))),
                "v1-status-032",
            ),
            (
                "\"mmol\"",
                Ok(units(GlucoseUnit::MmolL, Some("mmol"))),
                "v1-status-032",
            ),
            (
                "\"mmol/L\"",
                Ok(units(GlucoseUnit::MmolL, None)),
                "v1-status-032",
            ),
            (
                "\"mmol/l\"",
                Ok(units(GlucoseUnit::MmolL, Some("mmol/l"))),
                "v1-status-032",
            ),
            ("\"mgdl\"", Err(CastError::UnknownUnit), "ADR §5"),
            ("\"mg\"", Err(CastError::UnknownUnit), "ADR §5"),
            ("\"foo\"", Err(CastError::UnknownUnit), "ADR §5"),
            ("\"\"", Err(CastError::UnknownUnit), "ADR §5"),
            ("12", Err(CastError::UnknownUnit), "adapter variant"),
            ("true", Err(CastError::UnknownUnit), "adapter variant"),
            ("null", Ok(None), "§5-null"),
        ]);
    }
}
