//! Core row ids.

use std::fmt::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use uuid::{Builder, Uuid};

/// Core row id: UUID v7, stored as a 16-byte BLOB. A newtype so it never mixes with v3 identifiers (UUID v5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, sqlx::Type)]
#[sqlx(transparent)]
pub struct CoreId(Uuid);

impl CoreId {
    /// The id stored in a 16-byte `id` column (as read back from the database).
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(Uuid::from_bytes(bytes))
    }

    pub const fn as_uuid(&self) -> &Uuid {
        &self.0
    }

    pub const fn as_bytes(&self) -> &[u8; 16] {
        self.0.as_bytes()
    }
}

/// JSON array of lowercase hex ids for a `json_each` bind (`get_many`, delete-by-id, child inserts).
pub fn ids_json(ids: &[CoreId]) -> String {
    let mut out = String::from("[");
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('"');
        let _ = write!(out, "{}", id.as_uuid().simple());
        out.push('"');
    }
    out.push(']');
    out
}

/// Where new core ids come from.
#[derive(Debug, Clone)]
pub enum IdSource {
    /// `Uuid::now_v7()`: uuid's shared context keeps ids ordered within the process.
    System,
    /// Deterministic v7 ids at a fixed time for tests. The counter, shared by all clones, is written big-endian
    /// into the last 8 of the 10 random bytes; ids are strictly increasing while it stays below 2^62 (the
    /// variant bits mask its top two bits). `millis` must be below 2^48: uuid keeps only its low 48 bits.
    Sequence {
        millis: u64,
        counter: Arc<AtomicU64>,
    },
}

impl IdSource {
    pub fn sequence(millis: u64, start: u64) -> Self {
        Self::Sequence {
            millis,
            counter: Arc::new(AtomicU64::new(start)),
        }
    }

    pub fn next_id(&self) -> CoreId {
        match self {
            Self::System => CoreId(Uuid::now_v7()),
            Self::Sequence { millis, counter } => {
                let [a, b, c, d, e, f, g, h] =
                    counter.fetch_add(1, Ordering::Relaxed).to_be_bytes();
                let random = [0, 0, a, b, c, d, e, f, g, h];
                CoreId(Builder::from_unix_timestamp_millis(*millis, &random).into_uuid())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    const T: u64 = 1_768_464_000_000;

    #[test]
    fn sequence_ids_are_deterministic_v7() {
        let ids = IdSource::sequence(T, 1);
        let first = ids.next_id();
        let second = ids.next_id();
        assert_eq!(
            first.as_uuid().to_string(),
            "019bc0ab-2400-7000-8000-000000000001"
        );
        assert_eq!(
            second.as_uuid().to_string(),
            "019bc0ab-2400-7000-8000-000000000002"
        );
        assert_eq!(first.as_uuid().get_version_num(), 7);
        assert_eq!(second.as_uuid().get_version_num(), 7);
        assert_eq!(first.as_bytes(), first.as_uuid().as_bytes());
    }

    #[test]
    fn sequence_is_shared_across_clones() {
        let a = IdSource::sequence(T, 1);
        let b = a.clone();
        let drawn = [a.next_id(), b.next_id(), a.next_id()].map(|id| id.as_uuid().to_string());
        assert_eq!(
            drawn,
            [
                "019bc0ab-2400-7000-8000-000000000001",
                "019bc0ab-2400-7000-8000-000000000002",
                "019bc0ab-2400-7000-8000-000000000003",
            ]
        );
    }

    #[test]
    fn system_ids_are_v7_and_ordered() {
        let ids: Vec<CoreId> = (0..1000).map(|_| IdSource::System.next_id()).collect();
        assert!(ids.iter().all(|id| id.as_uuid().get_version_num() == 7));
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn sequence_ids_unique_across_threads() {
        let source = IdSource::sequence(T, 0);
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let source = source.clone();
                std::thread::spawn(move || (0..1000).map(|_| source.next_id()).collect::<Vec<_>>())
            })
            .collect();
        let ids: Vec<CoreId> = handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("thread should finish"))
            .collect();
        assert_eq!(ids.len(), 8000);
        assert!(ids.iter().all(|id| id.as_uuid().get_version_num() == 7));
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), 8000);
    }

    #[tokio::test]
    async fn core_id_round_trips_as_blob_and_rejects_wrong_length() {
        use sqlx::Connection;
        use sqlx::Row;

        let mut conn = sqlx::SqliteConnection::connect("sqlite::memory:")
            .await
            .expect("memory sqlite");
        sqlx::query("CREATE TABLE ids (id BLOB NOT NULL)")
            .execute(&mut conn)
            .await
            .expect("create");
        let id = IdSource::sequence(T, 1).next_id();
        sqlx::query("INSERT INTO ids (id) VALUES (?1)")
            .bind(id)
            .execute(&mut conn)
            .await
            .expect("insert");
        let row = sqlx::query("SELECT id FROM ids")
            .fetch_one(&mut conn)
            .await
            .expect("select");
        let got: CoreId = row.try_get("id").expect("decode CoreId");
        assert_eq!(got, id);
        let stored: Vec<u8> = row.try_get("id").expect("stored blob");
        assert_eq!(stored.as_slice(), id.as_bytes());

        sqlx::query("DELETE FROM ids")
            .execute(&mut conn)
            .await
            .expect("clear");
        sqlx::query("INSERT INTO ids (id) VALUES (?1)")
            .bind([0u8; 15].as_slice())
            .execute(&mut conn)
            .await
            .expect("insert short blob");
        let short = sqlx::query("SELECT id FROM ids")
            .fetch_one(&mut conn)
            .await
            .expect("select short");
        assert!(short.try_get::<CoreId, _>("id").is_err());
    }

    #[test]
    fn ids_json_is_lowercase_hex_array() {
        let ids = IdSource::sequence(T, 1);
        let first = ids.next_id();
        let second = ids.next_id();
        assert_eq!(
            ids_json(&[first, second]),
            r#"["019bc0ab240070008000000000000001","019bc0ab240070008000000000000002"]"#
        );
        assert_eq!(ids_json(&[]), "[]");
    }
}
