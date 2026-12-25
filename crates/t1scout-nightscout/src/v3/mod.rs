//! Nightscout API v3 query parsing. HTTP routes are M2-24.

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3 search routes (M2-24)")
)]
pub(crate) mod params;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3 search routes (M2-24)")
)]
pub(crate) mod search;
