//! Nightscout compatibility and translation layer.

// Keep the ADR 0006 §1 layering until the translators use core directly.
use t1scout_core as _;

pub mod v3 {}
pub mod legacy {}
