//! The calibration ring: blocks of uneven length and depth where the compass's dial will stand,
//! landing in clusters as the calibration goes on, each white as it lands. They follow the
//! calibration's own percentage and nothing else. Once it is done they cut between white blocks
//! and long ticks at the heading, which shorten into the dial.

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};

use super::STEP;
use crate::{
    chrome::{self, Color, CoverageTarget, Dirty},
    ui::{compass_screen::CENTER, gesture::Micros, stroke},
};

pub const BLOCKS: u8 = SEGMENTS.len() as u8;
/// How long a block stays white after it lands.
const FLASH: Micros = 2 * STEP;
/// The steps of the close, after which the dial shows.
pub const CLOSED: u32 = 5;
/// The steps of the close that lead the other way, from the dial to the ring.
pub const OPENING: [u32; 2] = [3, 2];
/// The ring stands outside this radius, where the calibration's field is fainter.
pub const INSIDE: i32 = 166;

/// Each block in the order they land: where it starts and ends, in tenths of a degree clockwise
/// from the top, and its inner and outer radius.
const SEGMENTS: [(i16, i16, u16, u16); 36] = [
    (590, 712, 188, 214),
    (3387, 3464, 188, 214),
    (3255, 3382, 172, 222),
    (3151, 3245, 172, 214),
    (984, 1083, 180, 222),
    (896, 974, 172, 222),
    (853, 886, 188, 206),
    (2688, 2809, 188, 222),
    (2583, 2683, 180, 214),
    (2539, 2573, 180, 206),
    (2950, 3076, 180, 206),
    (2819, 2940, 188, 222),
    (459, 580, 172, 206),
    (1464, 1542, 180, 222),
    (1158, 1218, 172, 222),
    (1088, 1148, 172, 206),
    (722, 848, 180, 214),
    (5, 105, 180, 206),
    (110, 231, 172, 214),
    (241, 362, 180, 214),
    (372, 454, 180, 222),
    (2321, 2447, 172, 206),
    (2233, 2311, 172, 222),
    (2189, 2223, 172, 222),
    (2058, 2184, 180, 206),
    (1988, 2048, 188, 222),
    (1901, 1978, 188, 206),
    (1831, 1896, 180, 222),
    (1700, 1821, 180, 214),
    (1595, 1690, 188, 214),
    (1552, 1590, 180, 214),
    (2452, 2529, 180, 222),
    (3081, 3141, 180, 206),
    (3474, 3595, 188, 222),
    (1333, 1454, 180, 206),
    (1228, 1328, 180, 222),
];

/// What the ring shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ring {
    /// The first `landed` blocks, the last `fresh` of them white.
    Filling { landed: u8, fresh: u8 },
    /// A step of the close.
    Closing(u32),
}

/// What a step of the close draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Close {
    Blocks,
    /// Ticks in from the dial's edge to this radius, in a colour.
    Ticks(f32, Color),
}

/// How many blocks a calibration of `percent` has landed. The last lands as it completes.
#[must_use]
pub fn landed(percent: u8) -> u8 {
    (u16::from(percent.min(100)) * u16::from(BLOCKS) / 100) as u8
}

#[must_use]
pub fn close(step: u32) -> Close {
    match step {
        0 | 2 => Close::Blocks,
        1 => Close::Ticks(LONG, chrome::ORANGE),
        3 => Close::Ticks(LONG, chrome::WHITE),
        _ => Close::Ticks(SHORT, chrome::WHITE),
    }
}

const LONG: f32 = 172.0;
const SHORT: f32 = 196.0;

/// Follows the calibration, to know which blocks have just landed and when it closed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Follow {
    landed: u8,
    /// How many had landed before the last to, and when they did.
    before: Option<(u8, Micros)>,
    closed: Option<Micros>,
}

impl Follow {
    /// A ring already as full as `percent` says.
    #[must_use]
    pub fn from(percent: u8) -> Self {
        Self {
            landed: landed(percent),
            ..Self::default()
        }
    }

    /// Takes the percentage at `now`, and returns how many blocks are still white.
    pub fn fill(&mut self, percent: u8, now: Micros) -> u8 {
        let count = landed(percent);
        match count.cmp(&self.landed) {
            core::cmp::Ordering::Greater => self.before = Some((self.landed, now)),
            core::cmp::Ordering::Less => self.before = None,
            core::cmp::Ordering::Equal => {}
        }
        self.landed = count;
        self.closed = None;
        self.before = self
            .before
            .filter(|&(_, at)| now.saturating_sub(at) < FLASH);
        self.before.map_or(0, |(before, _)| count - before)
    }

    /// Starts the close.
    pub fn close(&mut self, now: Micros) {
        (self.before, self.closed) = (None, Some(now));
    }

    /// Drops a close under way, for a state that shows at once.
    pub fn stop(&mut self) {
        self.closed = None;
    }

    /// The step of the close at `now`, while it runs.
    pub fn closing(&mut self, now: Micros) -> Option<u32> {
        self.closed = self
            .closed
            .filter(|&closed| super::steps(closed, now) < CLOSED);
        self.closed.map(|closed| super::steps(closed, now))
    }
}

/// A block as [`stroke::draw_arc`] takes it: its middle radius and its depth in quarter pixels,
/// and its span clockwise from the right.
fn arc((from, to, inner, outer): (i16, i16, u16, u16)) -> (u16, u8, (i16, i16)) {
    (
        (inner + outer) * 2,
        ((outer - inner) * 4) as u8,
        (from - 900, to - 900),
    )
}

/// Draws the first `landed` blocks in `color`, but the last `fresh` of them in white.
pub fn draw<D: CoverageTarget<Color = Color>>(landed: u8, fresh: u8, color: Color, target: &mut D) {
    let settled = usize::from(landed.saturating_sub(fresh));
    for (index, &segment) in SEGMENTS.iter().enumerate().take(usize::from(landed)) {
        let color = if index < settled {
            color
        } else {
            chrome::WHITE
        };
        let (radius, width, span) = arc(segment);
        stroke::draw_arc(CENTER, radius, width, span, color, target);
    }
}

/// Marks in `damage` what differs between two rings, each by its landed and fresh blocks.
pub fn damage(before: (u8, u8), after: (u8, u8), damage: &mut Dirty) {
    // What a block shows: nothing, its colour, or white.
    let state = |(landed, fresh): (u8, u8), index: u8| {
        (index < landed, index < landed.saturating_sub(fresh))
    };
    for (index, &segment) in (0..).zip(&SEGMENTS) {
        if state(before, index) != state(after, index) {
            let (radius, width, span) = arc(segment);
            damage.add(stroke::arc_bounds(CENTER, radius, width, span));
        }
    }
}

/// Everything a ring can cover.
#[must_use]
pub fn bounds() -> Rectangle {
    Rectangle::with_center(CENTER, Size::new_equal(456))
        .intersection(&Rectangle::new(Point::zero(), chrome::DISPLAY_SIZE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blocks_fill_the_circle_without_meeting() {
        let mut sorted = SEGMENTS;
        sorted.sort_unstable();
        for pair in sorted.windows(2) {
            assert!(
                pair[0].1 < pair[1].0 && pair[1].0 - pair[0].1 <= 10,
                "{pair:?}"
            );
        }
        assert!(sorted[0].0 <= 10 && sorted[35].1 >= 3590);
        assert!(
            SEGMENTS
                .iter()
                .all(|s| i32::from(s.2) > INSIDE && s.3 < 229)
        );
    }

    #[test]
    fn the_ring_fills_with_the_percentage_and_only_completes_with_it() {
        assert_eq!([0, 2, 3, 50, 99, 100].map(landed), [0, 0, 1, 18, 35, 36]);
    }

    #[test]
    fn a_block_is_white_for_two_steps() {
        let mut follow = Follow::from(50);
        assert_eq!(follow.fill(50, 0), 0);
        assert_eq!(follow.fill(56, 100_000), 2);
        assert_eq!(follow.fill(56, 100_000 + FLASH - 1), 2);
        assert_eq!(follow.fill(56, 100_000 + FLASH), 0);
        assert_eq!(follow.fill(0, 400_000), 0);
    }

    #[test]
    fn the_close_ends() {
        let mut follow = Follow::from(99);
        assert_eq!(follow.closing(0), None);
        follow.close(1_000);
        assert_eq!(follow.closing(1_000), Some(0));
        assert_eq!(follow.closing(1_000 + 4 * STEP), Some(4));
        assert_eq!(follow.closing(1_000 + 5 * STEP), None);
        assert_eq!(follow.closing(1_000), None);
    }
}
