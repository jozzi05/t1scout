//! Regex parity with SQLite `REGEXP` and Unicode property matching.

use super::fixture::{install_schema, open_empty};
use crate::query::{Pattern, RegexBudget};

const REJECTED: [&str; 15] = [
    "(", "(?=a)", "(?!a)", "(?<=a)b", "(?<!a)b", r"(a)\1", r"\k<n>", "a{", r"\Qa\E", "a*+",
    "(?>a)", "(?R)", "(?R:x)", "[^]", r"\cJ",
];

const ACCEPTED: [&str; 9] = [
    "Change",
    "^Site",
    r"\p{Greek}",
    "[[:alpha:]]+",
    "(?i)x",
    "a\\x00b",
    "a\0b",
    "(a*)+",
    "a*?",
];

/// Patterns `regex` would accept with a different meaning than MongoDB PCRE; SQLite may accept them.
const RUST_ONLY_REJECTED: [&str; 3] = ["a*+", "(?R)", "(?R:x)"];

async fn sqlite_regexp_ok(conn: &mut sqlx::SqliteConnection, pattern: &str) -> bool {
    sqlx::query_scalar::<_, i64>("SELECT 'x' REGEXP ?")
        .bind(pattern)
        .fetch_one(&mut *conn)
        .await
        .is_ok()
}

#[tokio::test]
async fn r1_pattern_parity_with_sqlite_regexp() {
    let db = open_empty().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    install_schema(&mut conn).await;

    for pattern in REJECTED {
        let mut budget = RegexBudget::new();
        let rust_ok = Pattern::new(pattern, false, &mut budget).is_ok();
        assert!(!rust_ok, "{pattern} must be rejected in Rust");
        if RUST_ONLY_REJECTED.contains(&pattern) {
            assert!(
                sqlite_regexp_ok(&mut conn, pattern).await,
                "{pattern} is rejected only in Rust; SQLite REGEXP must accept it"
            );
            continue;
        }
        assert!(
            !sqlite_regexp_ok(&mut conn, pattern).await,
            "{pattern} must also fail SQLite REGEXP"
        );
    }
    for pattern in ACCEPTED {
        let mut budget = RegexBudget::new();
        let compiled = Pattern::new(pattern, false, &mut budget).expect(pattern);
        assert!(
            sqlite_regexp_ok(&mut conn, compiled.as_str()).await,
            "{pattern} must succeed in SQLite REGEXP"
        );
    }
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn r2_greek_property_matches_lambda() {
    let db = open_empty().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let mut budget = RegexBudget::new();
    let pattern = Pattern::new(r"\p{Greek}", false, &mut budget).expect("greek");
    let matched: i64 = sqlx::query_scalar("SELECT 'λ' REGEXP ?")
        .bind(pattern.as_str())
        .fetch_one(&mut *conn)
        .await
        .expect("regexp");
    assert_eq!(matched, 1);
    drop(conn);
    db.close().await;
}
