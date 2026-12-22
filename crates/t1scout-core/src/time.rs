//! Instants and UTC offsets.

/// UTC instant as epoch milliseconds, the storage form of every instant column (ADR 0006 §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EpochMillis(i64);

impl EpochMillis {
    /// 10000-01-01T00:00:00Z, the first instant an HTTP date (`Last-Modified`) cannot express. Change stamps stay
    /// below it (the CHECK of migration 0002). It is well inside the range of JavaScript's `Date` and
    /// `Number.MAX_SAFE_INTEGER`, which clients parse `srvModified` with.
    pub const HTTP_DATE_LIMIT: Self = Self(253_402_300_800_000);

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
    fn http_date_limit_is_year_10000() {
        // Days from 1970-01-01 to 10000-01-01: the 8030 years 1970..=9999, 1947 of them leap years (years 1..=9999
        // have 2499 - 99 + 24 = 2424, years 1..=1969 have 492 - 19 + 4 = 477).
        let days: i64 = 8030 * 365 + 1947;
        assert_eq!(days, 2_932_897);
        assert_eq!(EpochMillis::HTTP_DATE_LIMIT.get(), days * 86_400_000);
    }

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
