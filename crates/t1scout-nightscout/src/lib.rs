//! Nightscout compatibility and translation layer.

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 activity routes (#155)")
)]
pub(crate) mod activity;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3/legacy write paths (#126)")
)]
pub(crate) mod cast;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 devicestatus routes (#128)")
)]
pub(crate) mod devicestatus;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the Nightscout stores")
)]
pub(crate) mod doc;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 entries routes (#126)")
)]
pub(crate) mod entries;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3 food routes (#149)")
)]
pub(crate) mod food;
mod http_date;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3/legacy write paths (#126)")
)]
pub(crate) mod ids;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3/legacy write paths (#126)")
)]
pub(crate) mod pipeline;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the profile routes (#129)")
)]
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
    expect(dead_code, reason = "first used by the v1 treatments routes")
)]
pub(crate) mod treatments;

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 list routes")
)]
pub(crate) mod querystring;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 list routes")
)]
pub(crate) mod v1_query;

pub mod legacy;
pub mod v1;
pub mod v3;

#[cfg(test)]
mod audit_tests;
