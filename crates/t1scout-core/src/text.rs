//! Bounded text.

use sqlx::ValueRef;

/// Text of at most `MAX` Unicode scalar values: the Rust side of a `length(x) <= MAX` CHECK. SQLite's `length()`
/// counts characters, and only those before the first NUL, so this bound is never looser than the CHECK.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BoundedText<const MAX: usize>(String);

impl<const MAX: usize> BoundedText<MAX> {
    pub fn new(s: String) -> Result<Self, TextTooLong> {
        // A string of at most MAX bytes has at most MAX characters; count only longer ones.
        if s.len() <= MAX || s.chars().count() <= MAX {
            Ok(Self(s))
        } else {
            Err(TextTooLong { max: MAX })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("text is longer than {max} characters")]
pub struct TextTooLong {
    pub max: usize,
}

impl<const MAX: usize> sqlx::Type<sqlx::Sqlite> for BoundedText<MAX> {
    fn type_info() -> sqlx::sqlite::SqliteTypeInfo {
        <String as sqlx::Type<sqlx::Sqlite>>::type_info()
    }

    fn compatible(ty: &sqlx::sqlite::SqliteTypeInfo) -> bool {
        <String as sqlx::Type<sqlx::Sqlite>>::compatible(ty)
    }
}

impl<'r, const MAX: usize> sqlx::Decode<'r, sqlx::Sqlite> for BoundedText<MAX> {
    fn decode(
        value: sqlx::sqlite::SqliteValueRef<'r>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync + 'static>> {
        if value.is_null() {
            return Err(Box::new(sqlx::error::UnexpectedNullError));
        }
        let text = <String as sqlx::Decode<'r, sqlx::Sqlite>>::decode(value)?;
        Self::new(text).map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use sqlx::Connection;
    use sqlx::Row;

    use super::*;

    #[tokio::test]
    async fn bounded_text_decodes_from_sqlite() {
        let mut conn = sqlx::SqliteConnection::connect("sqlite::memory:")
            .await
            .expect("memory sqlite");
        sqlx::query("CREATE TABLE t (v TEXT) STRICT")
            .execute(&mut conn)
            .await
            .expect("create");

        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind("ok")
            .execute(&mut conn)
            .await
            .expect("insert valid");
        let row = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select valid");
        let got: BoundedText<4> = row.try_get("v").expect("decode valid");
        assert_eq!(got.as_str(), "ok");

        sqlx::query("DELETE FROM t")
            .execute(&mut conn)
            .await
            .expect("clear");
        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind("abcde")
            .execute(&mut conn)
            .await
            .expect("insert too long");
        let too_long = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select too long");
        assert!(
            crate::row::column_decode_source(too_long.try_get::<BoundedText<4>, _>("v"))
                .is::<TextTooLong>()
        );

        sqlx::query("DELETE FROM t")
            .execute(&mut conn)
            .await
            .expect("clear");
        let multibyte = "éééé";
        assert_eq!(multibyte.chars().count(), 4);
        assert!(multibyte.len() > 4);
        sqlx::query("INSERT INTO t (v) VALUES (?1)")
            .bind(multibyte)
            .execute(&mut conn)
            .await
            .expect("insert multibyte");
        let multi = sqlx::query("SELECT v FROM t")
            .fetch_one(&mut conn)
            .await
            .expect("select multibyte");
        let got: BoundedText<4> = multi.try_get("v").expect("decode multibyte");
        assert_eq!(got.as_str(), multibyte);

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
            crate::row::column_decode_source(null_row.try_get::<BoundedText<4>, _>("v"))
                .is::<sqlx::error::UnexpectedNullError>()
        );
    }
}
