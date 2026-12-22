//! Nightscout compatibility and translation layer.

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3/legacy write paths (#126)")
)]
pub(crate) mod cast;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3/legacy write paths (#126)")
)]
pub(crate) mod ids;

pub mod v3 {}
pub mod legacy {}
