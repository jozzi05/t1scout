//! t1scout's own data model and services.

pub mod clock;
pub mod db;
pub mod entries;
pub mod glucose;
pub mod id;
pub mod number;
pub mod query;
pub mod text;
pub mod time;

#[cfg(any(test, feature = "test-support"))]
pub mod test_db;
