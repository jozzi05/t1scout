//! Storage of the legacy API secret (auth spec D2): one row holding HMAC-SHA256 tags over the secret's SHA-1 and
//! SHA-512 digests. The core only stores and loads the tags; computing and matching them is the Nightscout
//! layer's job (`t1scout::auth`), so the core holds no crypto.

use sqlx::SqliteConnection;

use super::AccessModelError;
use crate::audit::{AuditAction, AuditEntry};
use crate::db::WriteTx;

/// Length of one HMAC-SHA256 tag in bytes.
pub const TAG_LEN: usize = 32;

const LOAD_SQL: &str = "SELECT sha1_tag, sha512_tag FROM api_secret WHERE id = 1";
const INSERT_SQL: &str =
    "INSERT INTO api_secret (id, sha1_tag, sha512_tag, created_at) VALUES (1, ?1, ?2, ?3)";
/// `REPLACE` deletes the old row and inserts a new one, so every column not listed here starts from its default.
const REPLACE_SQL: &str =
    "REPLACE INTO api_secret (id, sha1_tag, sha512_tag, created_at) VALUES (1, ?1, ?2, ?3)";

/// HMAC-SHA256 tags of the API secret's SHA-1 and SHA-512 digests. Opaque to the core. `Debug` prints no bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiSecretTags {
    pub sha1: [u8; TAG_LEN],
    pub sha512: [u8; TAG_LEN],
}

impl std::fmt::Debug for ApiSecretTags {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiSecretTags").finish_non_exhaustive()
    }
}

/// The stored tags, in one statement. A blob of the wrong length is [`AccessModelError::Corrupt`].
pub async fn load_api_secret(
    conn: &mut SqliteConnection,
) -> Result<Option<ApiSecretTags>, AccessModelError> {
    let row: Option<(Vec<u8>, Vec<u8>)> = sqlx::query_as(LOAD_SQL)
        .fetch_optional(conn)
        .await
        .map_err(AccessModelError::Db)?;
    let Some((sha1, sha512)) = row else {
        return Ok(None);
    };
    Ok(Some(ApiSecretTags {
        sha1: sha1.try_into().map_err(|_| AccessModelError::Corrupt {
            column: "api_secret.sha1_tag",
        })?,
        sha512: sha512.try_into().map_err(|_| AccessModelError::Corrupt {
            column: "api_secret.sha512_tag",
        })?,
    }))
}

/// Inserts the only row. Needs the caller's [`WriteTx`]. Never commits. `created_at` is the transaction's
/// [`WriteTx::at`]. Records one `secret_enable` audit entry (no subject, no target, count 1, no document ids).
/// A primary-key conflict is a bug and surfaces as [`AccessModelError::Db`].
pub async fn insert_api_secret(
    tx: &mut WriteTx,
    tags: &ApiSecretTags,
) -> Result<(), AccessModelError> {
    sqlx::query(INSERT_SQL)
        .bind(tags.sha1.as_slice())
        .bind(tags.sha512.as_slice())
        .bind(tx.at().get())
        .execute(&mut **tx)
        .await
        .map_err(AccessModelError::Db)?;
    tx.set_audit_entry(AuditEntry {
        action: AuditAction::SecretEnable,
        subject: None,
        document_ids: Vec::new(),
        count: 1,
        target: None,
    });
    Ok(())
}

/// Host recovery (`t1scout admin reset-secret`): stores `tags` as the only row, whether or not one exists, in one
/// statement. Needs the caller's [`WriteTx`]. Never commits. `created_at` is [`WriteTx::at`]. Records one
/// `reset_secret` audit entry (no subject, no target, count 1, no document ids).
///
/// A reset clears every other column on purpose: after a leak, nothing of the old secret (such as a future overlap
/// window) may stay valid.
pub async fn replace_api_secret(
    tx: &mut WriteTx,
    tags: &ApiSecretTags,
) -> Result<(), AccessModelError> {
    sqlx::query(REPLACE_SQL)
        .bind(tags.sha1.as_slice())
        .bind(tags.sha512.as_slice())
        .bind(tx.at().get())
        .execute(&mut **tx)
        .await
        .map_err(AccessModelError::Db)?;
    tx.set_audit_entry(AuditEntry {
        action: AuditAction::ResetSecret,
        subject: None,
        document_ids: Vec::new(),
        count: 1,
        target: None,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use sqlx::Row;

    use super::*;
    use crate::change_feed::ChangeFeed;
    use crate::test_db;

    const T: i64 = 1_768_464_000_000;

    fn tags() -> ApiSecretTags {
        ApiSecretTags {
            sha1: [0x11; TAG_LEN],
            sha512: [0x22; TAG_LEN],
        }
    }

    async fn begin(pool: &sqlx::SqlitePool) -> WriteTx {
        WriteTx::begin_for_tests(pool, ChangeFeed::new())
            .await
            .expect("begin")
    }

    async fn secret_count(pool: &sqlx::SqlitePool) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM api_secret")
            .fetch_one(pool)
            .await
            .expect("secret count")
    }

    async fn audit_count(pool: &sqlx::SqlitePool) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM audit_log")
            .fetch_one(pool)
            .await
            .expect("audit count")
    }

    #[tokio::test]
    async fn insert_then_load_round_trips_the_tags() {
        let db = test_db::open().await;
        let mut tx = begin(&db.pool).await;
        assert_eq!(load_api_secret(&mut tx).await.expect("load"), None);
        insert_api_secret(&mut tx, &tags()).await.expect("insert");
        tx.commit().await.expect("commit");

        let mut conn = db.pool.acquire().await.expect("acquire");
        assert_eq!(
            load_api_secret(&mut conn).await.expect("load"),
            Some(tags())
        );
        let created_at: i64 = sqlx::query_scalar("SELECT created_at FROM api_secret")
            .fetch_one(&mut *conn)
            .await
            .expect("created_at");
        assert_eq!(created_at, T);
        drop(conn);
        db.close().await;
    }

    #[tokio::test]
    async fn insert_api_secret_writes_one_secret_enable_audit_row() {
        let db = test_db::open().await;
        let mut tx = begin(&db.pool).await;
        let at = tx.at();
        insert_api_secret(&mut tx, &tags()).await.expect("insert");
        tx.commit().await.expect("commit");

        assert_eq!(secret_count(&db.pool).await, 1);
        assert_eq!(audit_count(&db.pool).await, 1);
        let row = sqlx::query(
            "SELECT at, actor_kind, actor_id, client_ip, action, subject, document_ids, count, target
             FROM audit_log",
        )
        .fetch_one(&db.pool)
        .await
        .expect("audit row");
        let created_at: i64 = sqlx::query_scalar("SELECT created_at FROM api_secret")
            .fetch_one(&db.pool)
            .await
            .expect("created_at");
        assert_eq!(row.get::<i64, _>("at"), at.get());
        assert_eq!(created_at, at.get());
        assert_eq!(row.get::<String, _>("actor_kind"), "system");
        assert_eq!(row.get::<Option<Vec<u8>>, _>("actor_id"), None);
        assert_eq!(row.get::<Option<String>, _>("client_ip"), None);
        assert_eq!(row.get::<String, _>("action"), "secret_enable");
        assert_eq!(row.get::<Option<String>, _>("subject"), None);
        assert_eq!(row.get::<Option<Vec<u8>>, _>("document_ids"), None);
        assert_eq!(row.get::<i64, _>("count"), 1);
        assert_eq!(row.get::<Option<String>, _>("target"), None);
        db.close().await;
    }

    #[tokio::test]
    async fn insert_api_secret_rollback_writes_no_audit_row() {
        let db = test_db::open().await;
        let mut tx = begin(&db.pool).await;
        insert_api_secret(&mut tx, &tags()).await.expect("insert");
        tx.rollback().await.expect("rollback");
        assert_eq!(secret_count(&db.pool).await, 0);
        assert_eq!(audit_count(&db.pool).await, 0);
        db.close().await;
    }

    #[tokio::test]
    async fn schema_refuses_a_second_row_a_short_tag_and_a_null_tag() {
        let db = test_db::open().await;
        let good = vec![0x33_u8; TAG_LEN];
        let cases: [(i64, Option<Vec<u8>>, &str); 3] = [
            (2, Some(good.clone()), "CHECK constraint failed"),
            (1, Some(vec![0x33; TAG_LEN - 1]), "CHECK constraint failed"),
            (1, None, "NOT NULL constraint failed"),
        ];
        for (id, sha1, expected) in cases {
            let err = sqlx::query(
                "INSERT INTO api_secret (id, sha1_tag, sha512_tag, created_at) VALUES (?1, ?2, ?3, ?4)",
            )
            .bind(id)
            .bind(sha1)
            .bind(good.clone())
            .bind(T)
            .execute(&db.pool)
            .await
            .expect_err("the schema should refuse the row");
            let message = err.as_database_error().expect("database error").message();
            assert!(message.contains(expected), "id {id}: {message}");
        }
        assert_eq!(secret_count(&db.pool).await, 0);
        db.close().await;
    }

    fn other_tags() -> ApiSecretTags {
        ApiSecretTags {
            sha1: [0x44; TAG_LEN],
            sha512: [0x55; TAG_LEN],
        }
    }

    async fn stored_tags(pool: &sqlx::SqlitePool) -> Option<ApiSecretTags> {
        let mut conn = pool.acquire().await.expect("acquire");
        load_api_secret(&mut conn).await.expect("load")
    }

    async fn assert_one_reset_secret_row(pool: &sqlx::SqlitePool, at: i64) {
        assert_eq!(audit_count(pool).await, 1);
        let row = sqlx::query(
            "SELECT at, actor_kind, actor_id, client_ip, action, subject, document_ids, count, target
             FROM audit_log",
        )
        .fetch_one(pool)
        .await
        .expect("audit row");
        assert_eq!(row.get::<i64, _>("at"), at);
        assert_eq!(row.get::<String, _>("actor_kind"), "system");
        assert_eq!(row.get::<Option<Vec<u8>>, _>("actor_id"), None);
        assert_eq!(row.get::<Option<String>, _>("client_ip"), None);
        assert_eq!(row.get::<String, _>("action"), "reset_secret");
        assert_eq!(row.get::<Option<String>, _>("subject"), None);
        assert_eq!(row.get::<Option<Vec<u8>>, _>("document_ids"), None);
        assert_eq!(row.get::<i64, _>("count"), 1);
        assert_eq!(row.get::<Option<String>, _>("target"), None);
    }

    /// Stores `tags()` directly, without an audit row, as a previous start would have.
    async fn seed_secret(pool: &sqlx::SqlitePool) {
        sqlx::query(INSERT_SQL)
            .bind(tags().sha1.as_slice())
            .bind(tags().sha512.as_slice())
            .bind(T - 1)
            .execute(pool)
            .await
            .expect("seed");
    }

    #[tokio::test]
    async fn replace_api_secret_on_an_empty_table_stores_the_row_and_one_reset_secret_entry() {
        let db = test_db::open().await;
        let mut tx = begin(&db.pool).await;
        let at = tx.at();
        replace_api_secret(&mut tx, &tags()).await.expect("replace");
        tx.commit().await.expect("commit");

        assert_eq!(stored_tags(&db.pool).await, Some(tags()));
        let created_at: i64 = sqlx::query_scalar("SELECT created_at FROM api_secret")
            .fetch_one(&db.pool)
            .await
            .expect("created_at");
        assert_eq!(created_at, at.get());
        assert_one_reset_secret_row(&db.pool, at.get()).await;
        db.close().await;
    }

    #[tokio::test]
    async fn replace_api_secret_replaces_the_stored_row() {
        let db = test_db::open().await;
        seed_secret(&db.pool).await;
        let mut tx = begin(&db.pool).await;
        let at = tx.at();
        replace_api_secret(&mut tx, &other_tags())
            .await
            .expect("replace");
        tx.commit().await.expect("commit");

        assert_eq!(secret_count(&db.pool).await, 1);
        assert_eq!(stored_tags(&db.pool).await, Some(other_tags()));
        let created_at: i64 = sqlx::query_scalar("SELECT created_at FROM api_secret")
            .fetch_one(&db.pool)
            .await
            .expect("created_at");
        assert_eq!(created_at, at.get());
        assert_one_reset_secret_row(&db.pool, at.get()).await;
        db.close().await;
    }

    #[tokio::test]
    async fn replace_api_secret_rollback_keeps_the_old_tags_and_writes_no_audit_row() {
        let db = test_db::open().await;
        seed_secret(&db.pool).await;
        let mut tx = begin(&db.pool).await;
        replace_api_secret(&mut tx, &other_tags())
            .await
            .expect("replace");
        tx.rollback().await.expect("rollback");

        assert_eq!(stored_tags(&db.pool).await, Some(tags()));
        assert_eq!(audit_count(&db.pool).await, 0);
        db.close().await;
    }
}
