//! Instants and UTC offsets.

use sqlx::ValueRef;

/// UTC instant as epoch milliseconds, the storage form of every instant column (ADR 0006 §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, sqlx::Type)]
#[sqlx(transparent)]
pub struct EpochMillis(i64);

impl EpochMillis {
    /// 10000-01-01T00:00:00Z. Change stamps stay below it (the CHECK of migration 0002). `Last-Modified`
    /// formatting works up to [`DocInstant::MAX`] (jiff's range); a change stamp in the last ~26 h of year
    /// 9999 gets no `Last-Modified` (accepted, no machinery). It is well inside the range of JavaScript's
    /// `Date` and `Number.MAX_SAFE_INTEGER`, which clients parse `srvModified` with.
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
    /// Offset 0. Always in range, so callers that need UTC do not go through [`Self::new`].
    pub const UTC: Self = Self(0);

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

impl sqlx::Type<sqlx::Sqlite> for UtcOffsetMinutes {
    fn type_info() -> sqlx::sqlite::SqliteTypeInfo {
        <i16 as sqlx::Type<sqlx::Sqlite>>::type_info()
    }

    fn compatible(ty: &sqlx::sqlite::SqliteTypeInfo) -> bool {
        <i16 as sqlx::Type<sqlx::Sqlite>>::compatible(ty)
    }
}

impl<'r> sqlx::Decode<'r, sqlx::Sqlite> for UtcOffsetMinutes {
    fn decode(
        value: sqlx::sqlite::SqliteValueRef<'r>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync + 'static>> {
        if value.is_null() {
            return Err(Box::new(sqlx::error::UnexpectedNullError));
        }
        let minutes = <i16 as sqlx::Decode<'r, sqlx::Sqlite>>::decode(value)?;
        Self::new(minutes).map_err(Into::into)
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("UTC offset is outside -1440..=1440 minutes")]
pub struct OffsetOutOfRange;

/// An instant a document carries (`date`, `sysTime`, `dateString`), inside jiff's range (KD-8): the Rust side of the
/// document-instant CHECKs. It also keeps every such instant below [`EpochMillis::HTTP_DATE_LIMIT`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocInstant(EpochMillis);

impl DocInstant {
    /// -9999-01-02T01:59:59Z.
    pub const MIN: i64 = -377_705_023_201_000;
    /// 9999-12-30T22:00:00.999Z.
    pub const MAX: i64 = 253_402_207_200_999;

    pub fn new(ms: i64) -> Result<Self, InstantOutOfRange> {
        if (Self::MIN..=Self::MAX).contains(&ms) {
            Ok(Self(EpochMillis::new(ms)))
        } else {
            Err(InstantOutOfRange)
        }
    }

    pub const fn get(self) -> EpochMillis {
        self.0
    }
}

impl sqlx::Type<sqlx::Sqlite> for DocInstant {
    fn type_info() -> sqlx::sqlite::SqliteTypeInfo {
        <i64 as sqlx::Type<sqlx::Sqlite>>::type_info()
    }

    fn compatible(ty: &sqlx::sqlite::SqliteTypeInfo) -> bool {
        <i64 as sqlx::Type<sqlx::Sqlite>>::compatible(ty)
    }
}

impl<'r> sqlx::Decode<'r, sqlx::Sqlite> for DocInstant {
    fn decode(
        value: sqlx::sqlite::SqliteValueRef<'r>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync + 'static>> {
        if value.is_null() {
            return Err(Box::new(sqlx::error::UnexpectedNullError));
        }
        let ms = <i64 as sqlx::Decode<'r, sqlx::Sqlite>>::decode(value)?;
        Self::new(ms).map_err(Into::into)
    }
}

#[derive(Debug, Clone, Copy, thiserror::Error, PartialEq, Eq)]
#[error("instant is outside the supported range")]
pub struct InstantOutOfRange;

#[cfg(test)]
mod tests {
    use sqlx::Connection;
    use sqlx::Row;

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
        assert_eq!(UtcOffsetMinutes::UTC.get(), 0);
        assert_eq!(
            UtcOffsetMinutes::new(1440).map(UtcOffsetMinutes::get),
            Ok(1440)
        );
        assert_eq!(UtcOffsetMinutes::new(-1441), Err(OffsetOutOfRange));
        assert_eq!(UtcOffsetMinutes::new(1441), Err(OffsetOutOfRange));
    }

    #[tokio::test]
    async fn epoch_millis_decodes_from_sqlite() {
        let mut conn = sqlx::SqliteConnection::connect("sqlite::memory:")
            .await
            .expect("memory sqlite");
        sqlx::query("CREATE TABLE t (v INTEGER) STRICT")
            .execute(&mut conn)
            .await
            .expect("create");
        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind(1_768_464_000_000_i64)
            .execute(&mut conn)
            .await
            .expect("insert");
        let row = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select");
        let got: EpochMillis = row.try_get("v").expect("decode EpochMillis");
        assert_eq!(got, EpochMillis::new(1_768_464_000_000));
    }

    #[tokio::test]
    async fn doc_instant_decodes_from_sqlite() {
        let mut conn = sqlx::SqliteConnection::connect("sqlite::memory:")
            .await
            .expect("memory sqlite");
        sqlx::query("CREATE TABLE t (v INTEGER) STRICT")
            .execute(&mut conn)
            .await
            .expect("create");

        for ms in [DocInstant::MIN, DocInstant::MAX, 0] {
            sqlx::query("DELETE FROM t")
                .execute(&mut conn)
                .await
                .expect("clear");
            sqlx::query("INSERT INTO t (v) VALUES (?1)")
                .bind(ms)
                .execute(&mut conn)
                .await
                .expect("insert valid");
            let row = sqlx::query("SELECT v FROM t")
                .fetch_one(&mut conn)
                .await
                .expect("select valid");
            let got: DocInstant = row.try_get("v").expect("decode valid");
            assert_eq!(got.get().get(), ms);
        }

        for ms in [DocInstant::MIN - 1, DocInstant::MAX + 1] {
            sqlx::query("DELETE FROM t")
                .execute(&mut conn)
                .await
                .expect("clear");
            sqlx::query("INSERT INTO t (v) VALUES (?1)")
                .bind(ms)
                .execute(&mut conn)
                .await
                .expect("insert out of range");
            let row = sqlx::query("SELECT v FROM t")
                .fetch_one(&mut conn)
                .await
                .expect("select out of range");
            assert!(
                crate::row::column_decode_source(row.try_get::<DocInstant, _>("v"))
                    .is::<InstantOutOfRange>()
            );
        }

        sqlx::query("DELETE FROM t")
            .execute(&mut conn)
            .await
            .expect("clear");
        sqlx::query("INSERT INTO t (v) VALUES (NULL)")
            .execute(&mut conn)
            .await
            .expect("insert null");
        let null_row = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select null");
        assert!(
            crate::row::column_decode_source(null_row.try_get::<DocInstant, _>("v"))
                .is::<sqlx::error::UnexpectedNullError>()
        );
    }

    #[tokio::test]
    async fn utc_offset_minutes_decodes_from_sqlite() {
        let mut conn = sqlx::SqliteConnection::connect("sqlite::memory:")
            .await
            .expect("memory sqlite");
        sqlx::query("CREATE TABLE t (v INTEGER) STRICT")
            .execute(&mut conn)
            .await
            .expect("create");

        for minutes in [-1440_i64, 1440] {
            sqlx::query("DELETE FROM t")
                .execute(&mut conn)
                .await
                .expect("clear");
            sqlx::query("INSERT INTO t (v) VALUES (?1)")
                .bind(minutes)
                .execute(&mut conn)
                .await
                .expect("insert valid");
            let row = sqlx::query("SELECT v FROM t")
                .fetch_one(&mut conn)
                .await
                .expect("select valid");
            let got: UtcOffsetMinutes = row.try_get("v").expect("decode valid");
            assert_eq!(i64::from(got.get()), minutes);
        }

        for minutes in [-1441_i64, 1441, 70_000] {
            sqlx::query("DELETE FROM t")
                .execute(&mut conn)
                .await
                .expect("clear");
            sqlx::query("INSERT INTO t (v) VALUES (?1)")
                .bind(minutes)
                .execute(&mut conn)
                .await
                .expect("insert out of range");
            let row = sqlx::query("SELECT v FROM t")
                .fetch_one(&mut conn)
                .await
                .expect("select out of range");
            let source = crate::row::column_decode_source(row.try_get::<UtcOffsetMinutes, _>("v"));
            assert!(
                source.is::<OffsetOutOfRange>() || source.is::<std::num::TryFromIntError>(),
                "{minutes}"
            );
        }

        sqlx::query("DELETE FROM t")
            .execute(&mut conn)
            .await
            .expect("clear");
        sqlx::query("INSERT INTO t (v) VALUES (NULL)")
            .execute(&mut conn)
            .await
            .expect("insert null");
        let null_row = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select null");
        assert!(
            crate::row::column_decode_source(null_row.try_get::<UtcOffsetMinutes, _>("v"))
                .is::<sqlx::error::UnexpectedNullError>()
        );
    }
}
