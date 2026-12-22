//! Instants and UTC offsets.

/// UTC instant as epoch milliseconds, the storage form of every instant column (ADR 0006 §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EpochMillis(i64);

impl EpochMillis {
    pub const fn new(ms: i64) -> Self {
        Self(ms)
    }

    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Client-supplied UTC offset in whole minutes, −1440..=1440 (the `utc_offset_min` column of ADR 0006; the range
/// is v3-common-063 in `docs/api/v3/conventions.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UtcOffsetMinutes(i16);

impl UtcOffsetMinutes {
    pub const MAX_ABS: i16 = 1440;

    pub fn new(minutes: i16) -> Result<Self, OffsetOutOfRange> {
        if minutes.unsigned_abs() > Self::MAX_ABS.unsigned_abs() {
            return Err(OffsetOutOfRange);
        }
        Ok(Self(minutes))
    }

    pub const fn get(self) -> i16 {
        self.0
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("UTC offset is outside -1440..=1440 minutes")]
pub struct OffsetOutOfRange;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_offset_bounds() {
        assert_eq!(
            UtcOffsetMinutes::new(-1440).map(UtcOffsetMinutes::get),
            Ok(-1440)
        );
        assert_eq!(UtcOffsetMinutes::new(0).map(UtcOffsetMinutes::get), Ok(0));
        assert_eq!(
            UtcOffsetMinutes::new(1440).map(UtcOffsetMinutes::get),
            Ok(1440)
        );
        assert_eq!(UtcOffsetMinutes::new(-1441), Err(OffsetOutOfRange));
        assert_eq!(UtcOffsetMinutes::new(1441), Err(OffsetOutOfRange));
    }
}
