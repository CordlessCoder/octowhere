//! The sounds octowhere makes: what each is for, its notes, and the samples that play them.
//! The firmware plays the samples through the codec; the simulators and `examples/wav.rs` play the
//! same ones on a computer.

#![cfg_attr(not(test), no_std)]

mod cue;
mod player;

pub use cue::{Cue, Sound, Volume};
pub use player::{PEAK, Player};

/// Samples a second, one channel.
pub const SAMPLE_RATE: u32 = 16_000;
