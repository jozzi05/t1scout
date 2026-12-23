//! Nightscout compatibility and translation layer.

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3/legacy write paths (#126)")
)]
pub(crate) mod cast;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 entries routes (#126)")
)]
pub(crate) mod entries;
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

pub mod legacy;
pub mod v3 {}
