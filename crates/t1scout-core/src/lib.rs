//! t1scout's own data model and services.

pub mod activity;
pub mod app_settings;
pub mod audit;
pub mod auth;
pub mod change_feed;
pub mod clock;
pub mod db;
pub mod devicestatus;
pub mod entries;
pub mod food;
pub mod glucose;
pub mod id;
pub mod import;
pub mod number;
pub mod profile;
pub mod query;
mod row;
pub mod text;
pub mod time;
pub mod treatments;
pub(crate) mod write;

#[cfg(any(test, feature = "test-support"))]
pub mod test_db;
