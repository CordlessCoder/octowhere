//! The motion the owner chose on 2026-12-24, in the manner of Marathon's interface: hard cuts on
//! a fixed step instead of fades, flat blocks of one colour, and shapes that flicker between
//! outline and solid before they hold. Each part works its frame out from how many steps have
//! passed alone, so a skipped frame changes nothing after it.

use super::gesture::Micros;

pub mod build;
pub mod notice;
pub mod paired;
pub mod ring;
pub mod rouse;
pub mod scan;
pub mod shut;
pub mod wipe;

/// How long each picture holds: two of the panel's frames.
pub const STEP: Micros = 33_333;

/// How many steps have passed since `since`.
#[must_use]
pub fn steps(since: Micros, now: Micros) -> u32 {
    (now.saturating_sub(since) / STEP) as u32
}
