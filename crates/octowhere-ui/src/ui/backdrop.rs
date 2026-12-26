//! The patterns behind the settings, the group's screens, the drawer and the slides that confirm
//! something, one for each place so that they tell apart at a glance (`context/design/`
//! `DECISIONS.md` 52): barcodes, linked nodes, a log's lines, a radio's rings and a hazard's
//! bars, which all stand still, and the halftone in chevrons, which breathes behind help.
//!
//! The clock face and the start-up's identity keep the plain halftone, their own
//! [`Scatter`]s.

use embassy_sync::once_lock::OnceLock;
use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};
use octowhere_motion::trig;

use super::{
    clock_screen,
    compass_screen::{Texture, Turn},
    group::layout::Shape,
    members, power_off,
    scatter::{self, Changes, Field, Law, Look, Scatter, Tones},
    stroke,
};
use crate::chrome::{self, CENTER, Color, CoverageTarget, DISPLAY_SIZE, FontdueRenderer, GLASS};

/// A pattern that stands still.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pattern {
    /// Barcodes down both sides, as on the start-up's identity: the settings.
    Barcode,
    /// Nodes and the links between them: the group, its members and pairing.
    Links,
    /// Lines of dashes in from the glass, as a log runs: the events.
    Log,
    /// Rings going out from a sender on the glass's edge: the messages.
    Rings,
    /// Slanted bars in dim `ORANGE`: what gives something up, by a slide or a second press.
    Hazard,
}

/// What a list draws under its items.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Backdrop {
    /// A pattern beside the screen's middle, which keeps off it by itself.
    Beside(Pattern),
    /// A pattern clear of every text's ink, for a screen that fills the glass.
    Behind(Pattern),
    /// The halftone's chevrons breathing at a level, clear of every text's ink.
    Chevrons(u8),
    /// The chevrons at full, clear of the power-off confirmation's boxes.
    PowerOff,
    /// The member face's grid, turned this many degrees anticlockwise so that it keeps to
    /// true north.
    Grid(u16),
    /// The barcodes' bars that end within this many pixels of the panel's sides.
    Barcode(u8),
    /// The clock's scatter at a level, clear of every [`Shape::Space`] and line of tokens.
    Scatter(u8),
    /// The compass's field, and what turns with the heading over it.
    Compass(Option<Texture>, Option<Turn>),
    /// Nothing: the items lie over whatever was drawn before them.
    None,
}

impl Default for Backdrop {
    /// The group's, since most lists are its screens.
    fn default() -> Self {
        Self::Beside(Pattern::Links)
    }
}

/// How far a backdrop keeps from the box of what it avoids.
pub const GAP: i32 = 2;

impl Backdrop {
    /// Whether it keeps clear of `shape`.
    pub(super) fn avoids(self, shape: &Shape) -> bool {
        match self {
            Self::Behind(_) | Self::Chevrons(_) => matches!(shape, Shape::Text(_)),
            Self::Scatter(_) => matches!(shape, Shape::Space(_) | Shape::Tokens(_)),
            _ => false,
        }
    }

    /// How far past the box of what it avoids it shows again once that is gone. The halftones work
    /// out their own damage.
    pub(super) fn uncovers(self) -> i32 {
        match self {
            Self::Behind(_) => GAP,
            _ => 0,
        }
    }

    /// Draws it on black, clear of the boxes in `clear`.
    pub(super) fn draw<D: CoverageTarget<Color = Color>>(
        self,
        clear: &[Rectangle],
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        match self {
            Self::Beside(pattern) => draw(pattern, target),
            Self::Behind(pattern) => {
                draw(pattern, target)?;
                clear
                    .iter()
                    .try_for_each(|clear| target.fill_solid(clear, chrome::BLACK))
            }
            Self::Chevrons(breath) => draw_chevrons(breath, clear, target),
            Self::PowerOff => draw_chevrons(u8::MAX, &power_off::CLEAR, target),
            Self::Grid(turn) => members::draw_grid(turn, target),
            Self::Barcode(reach) => draw_barcode(reach.into(), target),
            Self::Scatter(level) => clock_screen::draw_scatter(level, clear, target),
            Self::Compass(field, turn) => {
                field.map_or(Ok(()), |field| field.draw(font, target))?;
                turn.map_or(Ok(()), |turn| turn.draw(font, target))
            }
            Self::None => Ok(()),
        }
    }

    /// Whether nothing drawn over `was` stays as it was over this one.
    pub(super) fn replaces(self, was: Self) -> bool {
        match (was, self) {
            (Self::Chevrons(_), Self::Chevrons(_)) | (Self::Scatter(_), Self::Scatter(_)) => false,
            (Self::Compass(was, _), Self::Compass(is, _)) => was != is,
            (was, is) => was != is,
        }
    }

    /// Marks what differs between two backdrops, each with the boxes it keeps clear of, but for
    /// what a pattern [uncovers](Self::uncovers), and for one that [replaces](Self::replaces) the
    /// other.
    pub(super) fn damage(
        (was, old): (Self, &[Rectangle]),
        (is, new): (Self, &[Rectangle]),
        font: &FontdueRenderer<'static, Color>,
        damage: &mut chrome::Dirty,
    ) {
        match (was, is) {
            _ if (was, old) == (is, new) => {}
            (Self::Chevrons(was), Self::Chevrons(is)) => {
                chevron_changes().damage((was, old), (is, new), damage);
            }
            (Self::Scatter(was), Self::Scatter(is)) => {
                clock_screen::changes().damage((was, old), (is, new), damage);
            }
            (Self::Compass(_, old), Self::Compass(_, new)) => {
                for turn in [old, new].into_iter().flatten() {
                    turn.mark(font, damage);
                }
            }
            _ => {}
        }
    }
}

/// What the screens' own rows and boxes take. [`Pattern::Barcode`], [`Pattern::Links`] and
/// [`Pattern::Hazard`] keep off it by themselves.
pub const MIDDLE: Rectangle = Rectangle::new(Point::new(85, 88), Size::new(302, 283));

/// The purples, darkest first.
const PURPLES: [Color; 3] = chrome::HALFTONE;
const ORANGES: [Color; 3] = chrome::HAZARD;

const WIDTH: i32 = DISPLAY_SIZE.width as i32;
const HEIGHT: i32 = DISPLAY_SIZE.height as i32;

/// Draws `pattern` on black.
pub fn draw<D: CoverageTarget<Color = Color>>(
    pattern: Pattern,
    target: &mut D,
) -> Result<(), D::Error> {
    match pattern {
        Pattern::Barcode => draw_barcode(MIDDLE.top_left.x, target),
        Pattern::Links => draw_links(target),
        Pattern::Log => draw_log(target),
        Pattern::Rings => {
            draw_rings(target);
            Ok(())
        }
        Pattern::Hazard => draw_hazard(target),
    }
}

fn box_at(x: i32, y: i32, width: i32, height: i32) -> Rectangle {
    Rectangle::new(
        Point::new(x, y),
        Size::new(width.max(0) as u32, height.max(0) as u32),
    )
}

/// Half the glass's width `off` pixels from its centre, across or down.
fn half_chord(off: i32) -> i32 {
    trig::sqrt((GLASS * GLASS - off * off).max(0) as f32) as i32
}

/// A bar of a barcode: how far in from the panel's side it starts, its width, its tone, and
/// whether it stops short at both ends.
struct Bar(i32, i32, usize, bool);

/// The left barcode's bars and rows, then the right's.
const BARCODES: [(&[Bar], core::ops::Range<i32>); 2] = [
    (
        &[
            Bar(4, 2, 2, false),
            Bar(9, 6, 2, false),
            Bar(19, 8, 2, true),
            Bar(30, 3, 2, true),
            Bar(36, 2, 1, true),
            Bar(42, 6, 1, false),
            Bar(51, 2, 1, false),
            Bar(56, 2, 1, true),
            Bar(61, 6, 0, true),
            Bar(73, 3, 0, false),
        ],
        108..262,
    ),
    (
        &[
            Bar(4, 2, 2, false),
            Bar(10, 2, 2, false),
            Bar(15, 6, 2, true),
            Bar(24, 5, 2, true),
            Bar(33, 2, 2, true),
            Bar(38, 8, 1, false),
            Bar(49, 5, 1, false),
            Bar(57, 5, 1, true),
            Bar(68, 8, 0, true),
        ],
        204..358,
    ),
];
/// How much a short bar leaves at each end.
const BAR_SHORT: i32 = 14;

/// The barcodes, with only the bars that end within `reach` of the panel's sides.
pub fn draw_barcode<D: CoverageTarget<Color = Color>>(
    reach: i32,
    target: &mut D,
) -> Result<(), D::Error> {
    for (side, (bars, rows)) in BARCODES.into_iter().enumerate() {
        for &Bar(start, width, tone, short) in bars {
            if start + width > reach {
                continue;
            }
            let short = if short { BAR_SHORT } else { 0 };
            let chord = half_chord(GLASS - start);
            let top = (rows.start + short).max(GLASS - chord);
            let bottom = (rows.end - short).min(GLASS + chord);
            let x = if side == 0 {
                start
            } else {
                WIDTH - start - width
            };
            target.fill_solid(&box_at(x, top, width, bottom - top), PURPLES[tone])?;
        }
    }
    Ok(())
}

/// The nodes' centres, and whether each is one of the larger.
const NODES: [(i16, i16, bool); 17] = [
    (34, 142, true),
    (70, 104, false),
    (66, 178, false),
    (18, 204, false),
    (38, 246, true),
    (74, 226, false),
    (66, 290, false),
    (30, 304, false),
    (62, 344, true),
    (20, 268, false),
    (406, 110, false),
    (436, 150, true),
    (402, 190, false),
    (448, 222, false),
    (414, 254, true),
    (438, 300, false),
    (402, 326, false),
];
/// The pairs of [`NODES`] with a link between them.
const LINKS: [(usize, usize); 20] = [
    (0, 1),
    (0, 2),
    (2, 3),
    (3, 4),
    (2, 5),
    (5, 4),
    (4, 6),
    (6, 7),
    (6, 8),
    (7, 8),
    (4, 9),
    (10, 11),
    (11, 12),
    (11, 13),
    (12, 13),
    (13, 14),
    (12, 14),
    (14, 15),
    (15, 16),
    (14, 16),
];
/// In quarters of a pixel.
const LINK_WIDTH: u8 = 7;

fn draw_links<D: CoverageTarget<Color = Color>>(target: &mut D) -> Result<(), D::Error> {
    let color = PURPLES[2];
    for (from, to) in LINKS {
        let quarters = |node: usize| (NODES[node].0 * 4, NODES[node].1 * 4);
        stroke::draw_path(&[quarters(from), quarters(to)], LINK_WIDTH, color, target);
    }
    for (x, y, large) in NODES {
        let square = |half: i32| {
            box_at(
                i32::from(x) - half,
                i32::from(y) - half,
                2 * half + 1,
                2 * half + 1,
            )
        };
        let half = if large { 8 } else { 4 };
        // Black around each, where its links stop.
        target.fill_solid(&square(half + 2), chrome::BLACK)?;
        target.fill_solid(&square(half), color)?;
        target.fill_solid(&square(half - 2), chrome::BLACK)?;
        if large {
            target.fill_solid(&square(half - 4), color)?;
        }
    }
    Ok(())
}

/// The log's rows, one every `LOG_PITCH`.
const LOG_ROWS: core::ops::Range<i32> = 92..380;
const LOG_PITCH: i32 = 7;
const LOG_LINE: i32 = 3;
const LOG_GAP: i32 = 4;
const LOG_SEED: u32 = 0x6c_6f67;

fn draw_log<D: CoverageTarget<Color = Color>>(target: &mut D) -> Result<(), D::Error> {
    // Each line takes its numbers from a run of the generator of its own.
    const NUMBERS: u32 = 64;
    for (row, y) in LOG_ROWS.step_by(LOG_PITCH as usize).enumerate() {
        if !target.visible(&box_at(0, y, WIDTH, LOG_LINE)) {
            continue;
        }
        let chord = half_chord(y - GLASS);
        for side in 0..2 {
            let mut n = (2 * row as u32 + side) * NUMBERS;
            let mut number = || {
                n += 1;
                scatter::number(LOG_SEED, n)
            };
            // The lines' lengths swell and fall down each side, the two out of step.
            let swell = 0.5 + 0.5 * trig::sin(y as f32 / 27.0 + 2.4 * side as f32);
            let length = 14 + (number() * 26.0 + swell * 52.0) as i32;
            let mut along = 0;
            while along < length {
                let dash = (4 + (number() * 22.0) as i32).min(length - along);
                let tone = if number() < 0.3 {
                    2
                } else {
                    usize::from(along < 40)
                };
                let x = if side == 0 {
                    GLASS - chord + along
                } else {
                    GLASS + chord - along - dash
                };
                target.fill_solid(&box_at(x, y, dash, LOG_LINE), PURPLES[tone])?;
                along += dash + LOG_GAP;
            }
        }
    }
    Ok(())
}

/// The rings' centre, on the panel's left edge, so that a row meets each ring once.
const RINGS_Y: i32 = 330;
/// The innermost ring's radius, the step to the next, and how many reach the glass.
const RING_FIRST: i32 = 44;
const RING_STEP: i32 = 30;
const RINGS: usize = 15;
/// Every third ring is bold.
const BOLD_EVERY: usize = 3;
/// Rings' widths, in quarters of a pixel.
const RING_WIDTH: i32 = 8;
const RING_BOLD: i32 = 20;
/// Between these columns, where the text lies, every ring takes the darkest tone.
const RINGS_DARK: core::ops::Range<i32> = 84..390;

/// A circle about the rings' centre, met a row at a time: where it lies on the edge between two
/// rows, in quarters of a pixel. The next row's is found by stepping from this one, since it is
/// near, which takes no square root.
#[derive(Clone, Copy, Default)]
struct Circle {
    squared: i32,
    x: i32,
}

impl Circle {
    const fn new(radius: i32) -> Self {
        Self {
            squared: radius * radius,
            x: 0,
        }
    }

    /// Where the circle lies `y` quarters of a pixel below or above its centre, 0 where it does
    /// not reach.
    fn at(&mut self, y: i32) -> i32 {
        let room = (self.squared - y * y).max(0);
        while (self.x + 1) * (self.x + 1) <= room {
            self.x += 1;
        }
        while self.x * self.x > room {
            self.x -= 1;
        }
        self.x
    }
}

/// How much of each pixel in a row, one after another, lies left of a line that crosses the row's
/// top and bottom edges, in 4096ths of 255 and unbounded either way.
struct Slant {
    covers: i32,
    falls: i32,
}

impl Slant {
    /// From the pixel in column `x`, for a line whose ends are in quarters of a pixel.
    fn new((top, bottom): (i32, i32), x: i32) -> Self {
        // Its middle to the pixel's, in eighths of a pixel.
        let ahead = top + bottom - (8 * x + 4);
        let slope = (255 << 12) / (2 * (top - bottom).abs().max(4));
        Self {
            covers: ahead * slope + (1 << 11),
            falls: 8 * slope,
        }
    }

    fn next(&mut self) -> i32 {
        let covers = (self.covers >> 12).clamp(0, 255);
        self.covers -= self.falls;
        covers
    }
}

fn draw_rings<D: CoverageTarget<Color = Color>>(target: &mut D) {
    let mut rings: [(Circle, Circle); RINGS] = core::array::from_fn(|ring| {
        let radius = 4 * (RING_FIRST + RING_STEP * ring as i32);
        let half = if ring.is_multiple_of(BOLD_EVERY) {
            RING_BOLD / 2
        } else {
            RING_WIDTH / 2
        };
        (Circle::new(radius - half), Circle::new(radius + half))
    });
    let mut glass = Circle::new(4 * GLASS);
    let mut coverage = [0; WIDTH as usize];
    for y in 0..HEIGHT {
        // The circles catch up over the rows missed.
        if !target.visible(&box_at(0, y, WIDTH, 1)) {
            continue;
        }
        let chord = glass.at(4 * (y - GLASS) + 2) / 4 + 1;
        let (left, right) = ((GLASS - chord).max(0), (GLASS + chord).min(WIDTH));
        let (above, below) = (4 * (y - RINGS_Y), 4 * (y + 1 - RINGS_Y));
        for (ring, (inner, outer)) in rings.iter_mut().enumerate() {
            let outside = (outer.at(above), outer.at(below));
            if outside == (0, 0) {
                continue;
            }
            let inside = (inner.at(above), inner.at(below));
            let start = (inside.0.min(inside.1) / 4).max(left);
            let end = ((outside.0.max(outside.1) + 3) / 4).min(right);
            if start >= end {
                continue;
            }
            let (mut outside, mut inside) = (Slant::new(outside, start), Slant::new(inside, start));
            let run = &mut coverage[..(end - start) as usize];
            for covered in &mut *run {
                *covered = (outside.next() - inside.next()).max(0) as u8;
            }
            let bright = PURPLES[if ring.is_multiple_of(BOLD_EVERY) {
                2
            } else {
                1
            }];
            // The run in three parts, most of them empty: left of the text, under it, and right.
            let part = |column: i32| (column - start).clamp(0, end - start) as usize;
            let (dark, right) = (part(RINGS_DARK.start), part(RINGS_DARK.end));
            for (part, color) in [
                (0..dark, bright),
                (dark..right, PURPLES[0]),
                (right..run.len(), bright),
            ] {
                if !part.is_empty() {
                    let x = start + part.start as i32;
                    target.blend_row_over(x, y, &run[part], color, chrome::BLACK);
                }
            }
        }
    }
}

/// The hazard's rows, how far in from the panel's sides it reaches, and its bars: as wide as the
/// gaps between them, and drawn in steps.
const HAZARD_ROWS: core::ops::Range<i32> = 84..384;
const HAZARD_REACH: i32 = 62;
const HAZARD_BAR: i32 = 16;
const HAZARD_STEP: i32 = 4;

fn draw_hazard<D: CoverageTarget<Color = Color>>(target: &mut D) -> Result<(), D::Error> {
    let pitch = 2 * HAZARD_BAR;
    for y in HAZARD_ROWS.step_by(HAZARD_STEP as usize) {
        if !target.visible(&box_at(0, y, WIDTH, HAZARD_STEP)) {
            continue;
        }
        // The wider of the step's rows, since the glass hides what lies past it.
        let off = (y - GLASS).abs().min((y + HAZARD_STEP - 1 - GLASS).abs());
        let edge = GLASS - half_chord(off);
        // The left side's bars, which the right side's mirror.
        let mut x = y.rem_euclid(pitch) - pitch;
        while x < HAZARD_REACH {
            let (start, end) = (x.max(edge), (x + HAZARD_BAR).min(HAZARD_REACH));
            if start < end {
                for x in [start, WIDTH - end] {
                    let bar = box_at(x, y, end - start, HAZARD_STEP);
                    target.fill_solid(&bar, ORANGES[1])?;
                }
            }
            x += pitch;
        }
    }
    Ok(())
}

/// The halftone in chevrons, in dim `ORANGE`: what holding the power key opens, and power off
/// (owner, 2026-12-25).
const CHEVRONS: Scatter = Scatter {
    origin: Point::new(1, 1),
    gap: None,
    color: ORANGES[1],
    tones: Some(Tones {
        colors: &ORANGES,
        dense: CHEVRON_PEAK,
    }),
    fields: &[Field {
        center: CENTER,
        radius: 222.0,
        seed: 0x63_6876,
        law: Law::Chevrons {
            peak: CHEVRON_PEAK,
            from: 90.0,
            whole: 190.0,
        },
    }],
};
const CHEVRON_PEAK: f32 = 0.9;

fn chevron_looks(breath: u8) -> [Look; 1] {
    [Look {
        facing: 0.0,
        density: f32::from(breath) / 255.0,
    }]
}

/// The chevrons at `breath`, 255 at full, but for the marks that meet one of `clear`.
pub fn draw_chevrons<D: CoverageTarget<Color = Color>>(
    breath: u8,
    clear: &[Rectangle],
    target: &mut D,
) -> Result<(), D::Error> {
    CHEVRONS.draw_clear_of(&chevron_looks(breath), clear, target)
}

fn chevron_changes() -> &'static Changes {
    static KEPT: OnceLock<Changes> = OnceLock::new();
    Changes::kept(&KEPT, &CHEVRONS, chevron_looks)
}

#[cfg(test)]
mod tests {
    use embedded_graphics::prelude::PointsIter as _;

    use super::*;
    use crate::chrome::FB;

    fn drawn(pattern: Pattern) -> alloc::boxed::Box<FB> {
        let mut fb = FB::boxed();
        draw(pattern, &mut *fb).unwrap();
        fb
    }

    #[test]
    fn the_side_patterns_keep_off_the_middle() {
        for pattern in [Pattern::Barcode, Pattern::Links, Pattern::Hazard] {
            let fb = drawn(pattern);
            let lit = |area: Rectangle| {
                area.points()
                    .filter(|&point| fb.pixel(point) != Some(chrome::BLACK))
                    .count()
            };
            assert_eq!(lit(MIDDLE), 0, "{pattern:?}");
            assert!(lit(chrome::DISPLAY_BBOX) > 1_000, "{pattern:?}");
        }
    }

    #[test]
    fn the_rings_are_circles_about_their_centre() {
        let fb = drawn(Pattern::Rings);
        for point in chrome::DISPLAY_BBOX.points() {
            let (x, y) = (point.x as f32 + 0.5, point.y as f32 + 0.5);
            let from_glass = trig::hypot(x - GLASS as f32, y - GLASS as f32);
            if from_glass > GLASS as f32 - 2.0 {
                continue;
            }
            let from_centre = trig::hypot(x, y - RINGS_Y as f32);
            // How far inside the nearest ring's edge the pixel's centre lies.
            let inside = (0..RINGS)
                .map(|ring| {
                    let bold = ring.is_multiple_of(BOLD_EVERY);
                    let width = if bold { RING_BOLD } else { RING_WIDTH };
                    let radius = (RING_FIRST + RING_STEP * ring as i32) as f32;
                    width as f32 / 8.0 - (from_centre - radius).abs()
                })
                .fold(f32::MIN, f32::max);
            let dark = RINGS_DARK.contains(&point.x);
            let pixel = fb.pixel(point).unwrap();
            if inside < -1.0 {
                assert_eq!(pixel, chrome::BLACK, "{point:?} lies between rings");
            } else if inside > 1.5 {
                let color = PURPLES[if dark { 0 } else { 2 }];
                assert_eq!(pixel, color, "{point:?} lies inside a bold ring");
            }
        }
    }

    #[test]
    fn the_chevrons_damage_what_differs_between_two_breaths() {
        // Lines of text as a page lays them out, before and after they move a little.
        let lines = |down: i32| -> [Rectangle; 9] {
            core::array::from_fn(|line| {
                let top = 60 + 41 * line as i32 - down;
                Rectangle::new(Point::new(70 + 9 * line as i32, top), Size::new(320, 19))
            })
        };
        let clears: [&[Rectangle]; 4] = [&[], &lines(0), &lines(5), &lines(23)];
        scatter::assert_changes_match(chevron_changes(), chevron_looks, &clears);
    }
}
