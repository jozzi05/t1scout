//! Nightscout compatibility and translation layer.

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 activity routes (#155)")
)]
pub(crate) mod activity;
pub(crate) mod cast;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 devicestatus routes (#128)")
)]
pub(crate) mod devicestatus;
pub(crate) mod doc;
pub(crate) mod entries;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3 food routes (#149)")
)]
pub(crate) mod food;
mod http_date;
pub(crate) mod ids;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the import routes (#212)")
)]
pub(crate) mod import;
pub(crate) mod pipeline;
pub(crate) mod profile;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3 settings routes (#150)")
)]
pub(crate) mod settings;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v2 roles API (#165)")
)]
pub(crate) mod shiro;
pub(crate) mod sql;
pub use shiro::nightscout_string;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the writes and deletes are first used by the v1 treatments write routes"
    )
)]
pub(crate) mod treatments;

pub(crate) mod querystring;
pub(crate) mod v1_query;

pub mod legacy;
pub mod v1;
pub mod v3;

#[cfg(test)]
mod audit_tests;
#[cfg(test)]
mod credentials_migration_tests;
