//! Finite floating-point numbers.

use sqlx::ValueRef;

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

impl sqlx::Type<sqlx::Sqlite> for FiniteF64 {
    fn type_info() -> sqlx::sqlite::SqliteTypeInfo {
        <f64 as sqlx::Type<sqlx::Sqlite>>::type_info()
    }

    fn compatible(ty: &sqlx::sqlite::SqliteTypeInfo) -> bool {
        <f64 as sqlx::Type<sqlx::Sqlite>>::compatible(ty)
    }
}

impl<'r> sqlx::Decode<'r, sqlx::Sqlite> for FiniteF64 {
    fn decode(
        value: sqlx::sqlite::SqliteValueRef<'r>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync + 'static>> {
        if value.is_null() {
            return Err(Box::new(sqlx::error::UnexpectedNullError));
        }
        let n = <f64 as sqlx::Decode<'r, sqlx::Sqlite>>::decode(value)?;
        Self::try_from(n).map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use sqlx::Connection;
    use sqlx::Row;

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

    #[tokio::test]
    async fn finite_f64_decodes_from_sqlite() {
        let mut conn = sqlx::SqliteConnection::connect("sqlite::memory:")
            .await
            .expect("memory sqlite");
        sqlx::query("CREATE TABLE t (v REAL) STRICT")
            .execute(&mut conn)
            .await
            .expect("create");

        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind(5.5)
            .execute(&mut conn)
            .await
            .expect("insert valid");
        let row = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select valid");
        let got: FiniteF64 = row.try_get("v").expect("decode valid");
        assert_eq!(got.get().to_bits(), 5.5f64.to_bits());

        sqlx::query("DELETE FROM t")
            .execute(&mut conn)
            .await
            .expect("clear");
        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind(f64::INFINITY)
            .execute(&mut conn)
            .await
            .expect("insert inf");
        let inf = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select inf");
        assert!(
            crate::row::column_decode_source(inf.try_get::<FiniteF64, _>("v")).is::<NotFinite>()
        );

        sqlx::query("DELETE FROM t")
            .execute(&mut conn)
            .await
            .expect("clear");
        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind(-0.0)
            .execute(&mut conn)
            .await
            .expect("insert -0.0");
        let zero = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select -0.0");
        let got: FiniteF64 = zero.try_get("v").expect("decode -0.0");
        assert_eq!(got.get().to_bits(), 0.0f64.to_bits());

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
            crate::row::column_decode_source(null_row.try_get::<FiniteF64, _>("v"))
                .is::<sqlx::error::UnexpectedNullError>()
        );
    }
}
