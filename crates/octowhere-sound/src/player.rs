//! Turns a cue's notes into samples.

use core::f32::consts::TAU;

use crate::{Cue, SAMPLE_RATE};

/// The loudest a sample gets, 3 dB below full scale.
pub const PEAK: i16 = 23_197;

/// Notes that may sound at once.
const VOICES: usize = 4;
/// What one note may reach, so that a note over the end of another stays under [`PEAK`].
const NOTE_PEAK: f32 = 15_000.0;
/// A note comes up and goes out over these, since a step in the wave is heard as a click.
const ATTACK_MS: u32 = 4;
const RELEASE_MS: u32 = 25;
/// How far a note has died away by its end, in nepers.
const DECAY: f32 = 3.5;
/// The second partial's share, which makes the note a chime rather than a test tone. It dies away
/// twice as fast.
const OVERTONE: f32 = 0.3;

/// One note: a struck tone that starts at `start_ms` and dies away over `ms`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Note {
    pub(crate) start_ms: u32,
    pub(crate) hz: f32,
    pub(crate) ms: u32,
    pub(crate) level: f32,
}

pub(crate) const fn note(start_ms: u32, hz: f32, ms: u32, level: f32) -> Note {
    Note {
        start_ms,
        hz,
        ms,
        level,
    }
}

const fn samples(ms: u32) -> u32 {
    ms * (SAMPLE_RATE / 1_000)
}

/// A decaying sine, turned one sample at a time, which costs four multiplications and no sine.
#[derive(Clone, Copy)]
struct Partial {
    sin: f32,
    cos: f32,
    turn_sin: f32,
    turn_cos: f32,
}

impl Partial {
    #[expect(clippy::disallowed_methods, reason = "once a note")]
    fn new(hz: f32, level: f32, decay: f32) -> Self {
        let turn = TAU * hz / SAMPLE_RATE as f32;
        let keep = libm::expf(-decay);
        Self {
            sin: 0.0,
            cos: level,
            turn_sin: libm::sinf(turn) * keep,
            turn_cos: libm::cosf(turn) * keep,
        }
    }

    fn next(&mut self) -> f32 {
        let now = self.sin;
        let (sin, cos) = (self.sin, self.cos);
        self.sin = sin * self.turn_cos + cos * self.turn_sin;
        self.cos = cos * self.turn_cos - sin * self.turn_sin;
        now
    }
}

#[derive(Clone, Copy)]
struct Voice {
    partials: [Partial; 2],
    age: u32,
    length: u32,
}

impl Voice {
    fn new(note: &Note) -> Self {
        let length = samples(note.ms);
        let decay = DECAY / length as f32;
        let level = note.level * NOTE_PEAK / (1.0 + OVERTONE);
        Self {
            partials: [
                Partial::new(note.hz, level, decay),
                Partial::new(note.hz * 2.0, level * OVERTONE, decay * 2.0),
            ],
            age: 0,
            length,
        }
    }

    /// The next sample, or `None` once the note has ended.
    fn next(&mut self) -> Option<f32> {
        let left = self.length.checked_sub(self.age).filter(|&left| left > 0)?;
        let wave: f32 = self.partials.iter_mut().map(Partial::next).sum();
        let ramp = |at: u32, over: u32| (at as f32 / over as f32).min(1.0);
        let envelope = ramp(self.age, samples(ATTACK_MS)) * ramp(left, samples(RELEASE_MS));
        self.age += 1;
        Some(wave * envelope)
    }
}

/// Plays one cue, a buffer at a time.
#[derive(Clone)]
pub struct Player {
    /// The notes that have not started.
    waiting: &'static [Note],
    voices: [Option<Voice>; VOICES],
    at: u32,
}

impl Player {
    #[must_use]
    pub fn new(cue: Cue) -> Self {
        Self {
            waiting: cue.notes(),
            voices: [None; VOICES],
            at: 0,
        }
    }

    /// Lets go of the notes sounding, which then end in a moment without a click, and drops the
    /// rest.
    pub fn stop(&mut self) {
        self.waiting = &[];
        for voice in self.voices.iter_mut().flatten() {
            voice.length = voice.length.min(voice.age + samples(RELEASE_MS));
        }
    }

    /// Writes the next samples, and returns how many there were: fewer than `out` holds once the
    /// cue has ended.
    pub fn fill(&mut self, out: &mut [i16]) -> usize {
        for (i, sample) in out.iter_mut().enumerate() {
            let Some(next) = self.next() else {
                return i;
            };
            *sample = next;
        }
        out.len()
    }
}

impl Iterator for Player {
    type Item = i16;

    fn next(&mut self) -> Option<i16> {
        while let Some((note, rest)) = self.waiting.split_first()
            && samples(note.start_ms) <= self.at
        {
            // A note with no voice free is lost, which the tests rule out.
            if let Some(voice) = self.voices.iter_mut().find(|voice| voice.is_none()) {
                *voice = Some(Voice::new(note));
            }
            self.waiting = rest;
        }
        let mut sum = 0.0;
        let mut sounding = false;
        for voice in &mut self.voices {
            match voice.as_mut().and_then(Voice::next) {
                Some(sample) => {
                    sum += sample;
                    sounding = true;
                }
                None => *voice = None,
            }
        }
        if !sounding && self.waiting.is_empty() {
            return None;
        }
        self.at += 1;
        let peak = f32::from(PEAK);
        Some(sum.clamp(-peak, peak) as i16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(cue: Cue) -> Vec<i16> {
        Player::new(cue).collect()
    }

    /// The strength of `hz` in `samples`, by Goertzel's method.
    fn strength(samples: &[i16], hz: f32) -> f32 {
        let turn = 2.0 * (TAU * hz / SAMPLE_RATE as f32).cos();
        let (mut one, mut two) = (0.0, 0.0);
        for &sample in samples {
            (one, two) = (f32::from(sample) + turn * one - two, one);
        }
        (one * one + two * two - turn * one * two).sqrt()
    }

    #[test]
    fn a_cue_lasts_as_long_as_it_says_however_it_is_read() {
        for cue in Cue::ALL {
            let all = whole(cue);
            assert_eq!(all.len() as u32, samples(cue.millis()), "{cue:?}");
            let mut player = Player::new(cue);
            let mut parts = Vec::new();
            let mut buffer = [0; 333];
            loop {
                let count = player.fill(&mut buffer);
                parts.extend_from_slice(&buffer[..count]);
                if count < buffer.len() {
                    break;
                }
            }
            assert_eq!(parts, all, "{cue:?}");
            assert_eq!(player.fill(&mut buffer), 0);
        }
    }

    #[test]
    fn no_cue_reaches_the_limit_or_is_too_quiet_to_hear() {
        for cue in Cue::ALL {
            let loudest = whole(cue).iter().map(|s| s.unsigned_abs()).max();
            let loudest = loudest.expect("a cue has samples");
            assert!(loudest < PEAK.unsigned_abs(), "{cue:?} is clipped");
            assert!(loudest > 8_000, "{cue:?} peaks at {loudest}");
        }
    }

    #[test]
    fn a_cue_starts_and_ends_without_a_click() {
        for cue in Cue::ALL {
            let all = whole(cue);
            assert_eq!(all[0], 0);
            let last = all.last().expect("a cue has samples");
            assert!(last.abs() < 50, "{cue:?} ends at {last}");
        }
    }

    #[test]
    fn stopping_ends_a_cue_soon_and_without_a_click() {
        // Partway into its last note.
        let mut player = Player::new(Cue::GroupMessage);
        let mut played = vec![0; samples(200) as usize];
        player.fill(&mut played);
        player.stop();
        played.extend(player);
        assert_eq!(played.len() as u32, samples(200 + RELEASE_MS));
        let steps = |samples: &[i16]| {
            let step = |pair: &[i16]| pair[0].abs_diff(pair[1]);
            samples.windows(2).map(step).max()
        };
        let (before, after) = played.split_at(samples(200) as usize);
        assert!(steps(&played[before.len() - 1..]) <= steps(before));
        assert!(after[after.len() - 1].abs() < 50);
    }

    #[test]
    fn every_note_finds_a_voice() {
        for cue in Cue::ALL {
            for note in cue.notes() {
                let overlapping = cue
                    .notes()
                    .iter()
                    .filter(|other| other.start_ms <= note.start_ms)
                    .filter(|other| other.start_ms + other.ms > note.start_ms)
                    .count();
                assert!(overlapping <= VOICES, "{cue:?} at {} ms", note.start_ms);
            }
        }
    }

    #[test]
    fn a_note_sounds_at_its_pitch() {
        for cue in Cue::ALL {
            let first = cue.notes()[0];
            let until = cue.notes().get(1).map_or(first.ms, |next| next.start_ms);
            let all = whole(cue);
            let alone = &all[..samples(until) as usize];
            let pitch = strength(alone, first.hz);
            for wrong in [0.8, 1.25] {
                assert!(pitch > 3.0 * strength(alone, first.hz * wrong), "{cue:?}");
            }
        }
    }
}
