//! The compass screen: a fixed slab carrying the heading or the calibration progress, a status
//! icon, and a dial that turns with the heading. `context/SCREEN-DESIGN-BRIEF.md` describes it
//! for design work.

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};
use octowhere_motion::trig;

use super::{
    always_on,
    backdrop::Backdrop,
    compass::{CompassSensor, CompassView},
    group::layout::{Align, Face, List, Text, Vertical, format},
    icon::{self, Glyph, Tile},
    motion::{
        ring::{self, Close},
        rouse,
    },
    reveal::Reveal,
    scatter,
    text::{self, style},
};
use crate::chrome::{
    self, CENTER, Color, CoverageTarget, DISPLAY, Dirty, FontdueRenderer, RgbColorExt as _,
};

/// How bright the always-on face's time is as an outline, on its way out.
const ROUSE_LEVEL: u8 = 101;
/// Every state shares the slab, so a state change does not move it. It ends 16 px above the tilt
/// line's ink. Every state fills it, which the clear before the screen relies on.
pub(crate) const SLAB: Rectangle = Rectangle::new(Point::new(135, 204), Size::new(196, 91));
/// The middle of the ink of a state's line of text, between the caption and the slab.
const STATUS_MIDDLE: i32 = 189;
/// `NO DATA` in the slab, set without kerning: each letter and its pen.
const NO_DATA: [(&str, i32); 6] = [
    ("N", 160),
    ("O", 184),
    ("D", 216),
    ("A", 239),
    ("T", 262),
    ("A", 282),
];
/// The middle of the ink of what stands in for the digits: the slab's own middle.
const STAND_IN: Point = Point::new(232, 249);
/// The caption's ink top is row 159.
const CAPTION_BASELINE: i32 = 172;
/// The largest icon whose corners stay inside the letters' orbit at every heading.
const ICON: Tile = Tile {
    corner: Point::new(200, 87),
    module: 10,
    padding: 8,
};
/// The readout's first pen position on its baseline, which centres the digits' ink in the slab's
/// rows, and the column the suffix's ink centres on, level with the digits' top. Heading and
/// calibration share them, so completing a calibration does not move the digits.
const READOUT: Point = Point::new(142, SLAB.top_left.y + 76);
const SUFFIX_CENTRE: f32 = 311.5;
const SUFFIX_BASELINE: i32 = SLAB.top_left.y + 54;
const TILT_BASELINE: i32 = 327;
const LETTER_RADIUS: f32 = 172.0;
/// The entry's fields and HOLD LEVEL's keep off this rectangle.
const TEXTURE_CLEAR: Rectangle = Rectangle::new(Point::new(126, 153), Size::new(214, 194));
/// A settled field shows only this far from the panel's centre, and dims further by
/// `CORE_LEVEL` across the rows and columns the readout stack stands in, bounds exclusive.
const FIELD_RADIUS: i32 = 229;
const CORE_COLUMNS: core::ops::Range<i32> = 116..351;
const CORE_ROWS: core::ops::Range<i32> = 81..344;
const CORE_LEVEL: f32 = 0.27;
/// How bright the calibration's field is under its ring.
const RING_LEVEL: f32 = 0.33;
/// How far a settled field keeps off the foreground's ink.
const HALO: i32 = 2;

/// The field each state settles on, and how bright each shows it; an entering field shows the
/// same in proportion to the heading's, as the design's entry is full bright before the heading
/// settles at 0.62.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TextureKind {
    Blocks,
    Triangles,
    DimBlocks,
    /// HOLD LEVEL's, kept as approved before the design's palette.
    Tiles,
}

impl TextureKind {
    fn settled(self) -> f32 {
        match self {
            Self::Blocks | Self::Tiles => 0.62,
            Self::Triangles => 0.47,
            Self::DimBlocks => 0.26,
        }
    }

    fn entering(self) -> f32 {
        self.settled() / Self::Blocks.settled()
    }

    fn shapes(self) -> &'static [Shape] {
        match self {
            Self::Blocks | Self::Tiles => super::compass_texture::HEADING,
            Self::Triangles => super::compass_texture::CALIBRATION,
            Self::DimBlocks => super::compass_texture::INTERFERENCE,
        }
    }
}

/// A shape of a settled field: a rectangle's corner, width, height and shade, or a triangle with
/// 19 px legs on its corner, rising when its right angle is at the bottom right. A shade is 0 for
/// black, or a palette level from 1 to 5, with 8 added for its highlight.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Shape {
    Rect(i16, i16, u8, u8, u8),
    Triangle(i16, i16, bool, u8),
}

impl Shape {
    fn bounds(self) -> Rectangle {
        match self {
            Self::Rect(x, y, width, height, _) => Rectangle::new(
                Point::new(x.into(), y.into()),
                Size::new(width.into(), height.into()),
            ),
            Self::Triangle(x, y, _, _) => {
                Rectangle::new(Point::new(x.into(), y.into()), Size::new_equal(20))
            }
        }
    }

    fn shade(self) -> u8 {
        match self {
            Self::Rect(.., shade) | Self::Triangle(.., shade) => shade,
        }
    }

    /// Each row it covers, with its first and last column.
    fn rows(self) -> impl Iterator<Item = (i32, i32, i32)> {
        let bounds = self.bounds();
        let (left, right) = (
            bounds.top_left.x,
            bounds.top_left.x + bounds.size.width as i32 - 1,
        );
        bounds.rows().map(move |y| match self {
            Self::Rect(..) => (y, left, right),
            Self::Triangle(_, _, rising, _) => {
                let down = y - bounds.top_left.y;
                if rising {
                    (y, right - down, right)
                } else {
                    (y, left, right - down)
                }
            }
        })
    }
}

/// `shade` of the palette, dimmed to `k`, the way the design's float image truncates it.
fn noise(shade: u8, k: f32) -> Color {
    if shade == 0 {
        return chrome::BLACK;
    }
    let (r, g, b) = chrome::COMPASS_NOISE[usize::from(shade & 7)];
    let lift = |c: u8| {
        if shade & 8 == 0 {
            c
        } else {
            (libm::floorf(f32::from(c) * 1.30) as u8).saturating_add(2)
        }
    };
    let dim = |c: u8| (f32::from(lift(c)) * k) as u8;
    chrome::color_from_rgb(dim(r), dim(g), dim(b))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Texture {
    kind: TextureKind,
    phase: u8,
}

impl Texture {
    fn of(mode: Mode, phase: u8) -> Option<Self> {
        if phase == 0 || mode == Mode::NoData {
            return None;
        }
        let kind = match mode {
            Mode::Calibrating(_) => TextureKind::Triangles,
            Mode::HoldLevel => TextureKind::Tiles,
            Mode::Interference(_) => TextureKind::DimBlocks,
            Mode::Heading(_) => TextureKind::Blocks,
            Mode::NoData => return None,
        };
        Some(Self { kind, phase })
    }

    pub(super) fn draw<D: CoverageTarget<Color = Color>>(
        self,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        if self.phase == 2 {
            return Ok(());
        }
        if self.phase == 5 && self.kind != TextureKind::Tiles {
            return self.draw_settled(font, target);
        }
        if self.phase == 3 || self.phase == 5 {
            return self.draw_tiles(target);
        }
        let (count, seed) = match self.phase {
            1 => (42, 0x2d49_1801),
            4 => (130, 0x2d49_1803),
            _ => (170, 0x2d49_1804),
        };
        for index in 0..count {
            let n = scatter::mix(seed ^ index);
            let x = 12 + (n % 438) as i32;
            let y = 12 + ((n >> 10) % 438) as i32;
            let (width, height) = if self.phase == 4 {
                (2 + ((n >> 20) % 9) as i32, 2 + ((n >> 24) % 4) as i32)
            } else {
                (
                    [14, 26, 40, 64][((n >> 20) & 3) as usize],
                    [2, 4, 7, 11][((n >> 24) & 3) as usize],
                )
            };
            let area = Rectangle::new(Point::new(x, y), Size::new(width as u32, height as u32));
            if !texture_place(area) || !target.visible(&area) {
                continue;
            }
            let index = ((n >> 28) & 3) as u8;
            let (color, stripe) = if self.kind == TextureKind::Tiles {
                let level = [25, 34, 43, 52][usize::from(index)];
                (
                    chrome::BLACK.lerp(&chrome::BLUE, level),
                    chrome::BLACK.lerp(&chrome::BLUE, level + 15),
                )
            } else {
                let k = self.kind.entering();
                (noise(index + 1, k), noise((index + 1) | 8, k))
            };
            target.fill_solid(&area, color)?;
            if height >= 7 {
                let row = Rectangle::new(Point::new(x, y + 3), Size::new(width as u32, 1));
                target.fill_solid(&row, stripe)?;
            }
        }
        Ok(())
    }

    fn draw_tiles<D: CoverageTarget<Color = Color>>(self, target: &mut D) -> Result<(), D::Error> {
        for row in 0..21 {
            for column in 0..21 {
                let x = 14 + column * 21;
                let y = 14 + row * 21;
                let area = Rectangle::new(Point::new(x, y), Size::new_equal(18));
                if !texture_place(area) || !target.visible(&area) {
                    continue;
                }
                let n = scatter::mix(0x2d49_1805 ^ (row * 21 + column) as u32);
                let dx = x - CENTER.x;
                let dy = y - CENTER.y;
                let chance = if dx * dx + dy * dy > 144 * 144 {
                    44
                } else {
                    16
                };
                if n % 100 >= chance {
                    continue;
                }
                let index = ((n >> 28) & 3) as u8;
                let color = if self.kind == TextureKind::Tiles {
                    chrome::BLACK.lerp(&chrome::BLUE, 20 + index * 10)
                } else {
                    noise(index + 1, self.kind.entering())
                };
                let rising = n & (1 << 19) != 0;
                for step in 0..4 {
                    let left = if rising { x + step * 4 } else { x };
                    target.fill_solid(
                        &Rectangle::new(
                            Point::new(left, y + step * 4),
                            Size::new((18 - step * 4) as u32, 4),
                        ),
                        color,
                    )?;
                }
            }
        }
        Ok(())
    }
}

impl Texture {
    /// The state's settled field: its shapes in order, each row cut to the field's circle and
    /// kept off the foreground, and dimmed further in the core.
    fn draw_settled<D: CoverageTarget<Color = Color>>(
        self,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        let k = self.kind.settled();
        let mut colors = [[chrome::BLACK; 16]; 3];
        for shade in (1..16).filter(|shade| usize::from(shade & 7) < chrome::COMPASS_NOISE.len()) {
            colors[0][usize::from(shade)] = noise(shade, k);
            colors[1][usize::from(shade)] = noise(shade, k * CORE_LEVEL);
            colors[2][usize::from(shade)] = noise(shade, k * RING_LEVEL);
        }
        let clear = foreground(font);
        for shape in self.kind.shapes() {
            if !target.visible(&shape.bounds()) {
                continue;
            }
            let shade = usize::from(shape.shade());
            for (y, left, right) in shape.rows() {
                let dy = y - CENTER.y;
                let row =
                    Rectangle::new(Point::new(left, y), Size::new((right - left + 1) as u32, 1));
                if dy.abs() > FIELD_RADIUS || !target.visible(&row) {
                    continue;
                }
                let reach = trig::sqrt((FIELD_RADIUS * FIELD_RADIUS - dy * dy) as f32) as i32;
                let (left, right) = (left.max(CENTER.x - reach), right.min(CENTER.x + reach));
                // Outside the core's rows, the core is empty at column 0, left of the circle.
                let core = if CORE_ROWS.contains(&y) {
                    CORE_COLUMNS
                } else {
                    0..0
                };
                // The columns inside the calibration's ring, whose field is fainter under it.
                let (mut start, mut end) = (left, right);
                if self.kind == TextureKind::Triangles {
                    let near = ring::INSIDE * ring::INSIDE - dy * dy;
                    let near = trig::sqrt(near.max(0) as f32) as i32;
                    (start, end) = (CENTER.x - near, CENTER.x + near - 1);
                    if !core.is_empty() {
                        (start, end) = (start.min(core.start), end.max(core.end - 1));
                    }
                }
                for (from, to) in outside(y, left, right, clear) {
                    for (from, to, inside) in [
                        (from, to.min(start - 1), 2),
                        (from.max(start), to.min(core.start - 1), 0),
                        (from.max(core.start), to.min(core.end - 1), 1),
                        (from.max(core.end).max(start), to.min(end), 0),
                        (from.max(end + 1), to, 2),
                    ] {
                        if from <= to {
                            let row = Rectangle::new(
                                Point::new(from, y),
                                Size::new((to - from + 1) as u32, 1),
                            );
                            target.fill_solid(&row, colors[inside][shade])?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// Where a settled field keeps clear: every part of the foreground that stands still, its ink
/// grown by the halo. The dial turns, and its ticks and letters are drawn over the field.
fn foreground(font: &FontdueRenderer<'static, Color>) -> &'static [Rectangle; 9] {
    static FOREGROUND: embassy_sync::once_lock::OnceLock<[Rectangle; 9]> =
        embassy_sync::once_lock::OnceLock::new();
    FOREGROUND.get_or_init(|| {
        let revealed = |text: Text| text.reveal(Reveal::of(0, 1)).bounds(font);
        let caption = |mode| revealed(caption_text(mode));
        let line = |mode| revealed(status(mode).unwrap());
        let tilt = tilt("P +00  R +00");
        let style = tilt.style(font);
        [
            ICON.bounds(),
            SLAB,
            caption(Mode::Heading(0)),
            caption(Mode::Calibrating(0)),
            caption(Mode::NoData),
            line(Mode::Interference(0)),
            line(Mode::Calibrating(0)),
            line(Mode::HoldLevel),
            style.baseline_bounds(&tilt.text, tilt.pen(&style)),
        ]
        .map(|area| area.offset(HALO))
    })
}

/// The pieces of row `y` from `left` to `right`, inclusive, that no rectangle of `clear` covers.
fn outside(y: i32, left: i32, right: i32, clear: &[Rectangle]) -> heapless::Vec<(i32, i32), 10> {
    let mut pieces = heapless::Vec::<(i32, i32), 10>::new();
    if left <= right {
        _ = pieces.push((left, right));
    }
    for area in clear.iter().filter(|area| area.rows().contains(&y)) {
        let (start, end) = (
            area.top_left.x,
            area.top_left.x + area.size.width as i32 - 1,
        );
        let mut kept = heapless::Vec::<(i32, i32), 10>::new();
        for (from, to) in pieces {
            if from < start {
                _ = kept.push((from, to.min(start - 1)));
            }
            if to > end {
                _ = kept.push((from.max(end + 1), to));
            }
        }
        pieces = kept;
    }
    pieces
}

fn texture_place(area: Rectangle) -> bool {
    if !area.intersection(&TEXTURE_CLEAR).is_zero_sized()
        || !area.intersection(&ICON.bounds()).is_zero_sized()
    {
        return false;
    }
    let Some(end) = area.bottom_right() else {
        return false;
    };
    [
        area.top_left,
        Point::new(end.x, area.top_left.y),
        Point::new(area.top_left.x, end.y),
        end,
    ]
    .into_iter()
    .all(|p| {
        let dx = p.x - CENTER.x;
        let dy = p.y - CENTER.y;
        dx * dx + dy * dy <= 228 * 228
    })
}

/// What the screen shows, in the order that decides between them.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Mode {
    NoData,
    /// Degrees, 0 to 359.
    Interference(u16),
    Heading(u16),
    Calibrating(u8),
    /// Calibrated, but the screen stands too close to vertical for a heading.
    HoldLevel,
}

impl Mode {
    #[must_use]
    pub fn of(view: &CompassView) -> Self {
        match view.heading_decidegrees {
            _ if !view.live => Self::NoData,
            Some(decidegrees) if view.disturbed => Self::Interference(degrees(decidegrees)),
            Some(decidegrees) => Self::Heading(degrees(decidegrees)),
            None if view.calibration_percent < 100 => Self::Calibrating(view.calibration_percent),
            None => Self::HoldLevel,
        }
    }

    /// Whether the two are the same state, whatever their values.
    #[must_use]
    pub fn same_state(self, other: Self) -> bool {
        core::mem::discriminant(&self) == core::mem::discriminant(&other)
    }

    /// The heading, in the two modes that turn the dial to it.
    #[must_use]
    pub fn heading(self) -> Option<u16> {
        match self {
            Self::Heading(degrees) | Self::Interference(degrees) => Some(degrees),
            _ => None,
        }
    }

    fn icon(self) -> &'static Glyph {
        match self {
            Self::NoData => &icon::NO_DATA,
            Self::Interference(_) => &INTERFERENCE,
            Self::Heading(_) => &ARROW,
            Self::Calibrating(_) => &OPEN_LOOP,
            Self::HoldLevel => &HORIZON,
        }
    }

    /// The slab's colour, which also colours the icon.
    fn color(self) -> Color {
        match self {
            Self::NoData => chrome::RED,
            Self::Interference(_) | Self::Calibrating(_) => chrome::ORANGE,
            Self::Heading(_) | Self::HoldLevel => chrome::WHITE,
        }
    }

    /// The status icon's fill: the slab's colour, except that a heading marks its icon blue.
    fn icon_color(self) -> Color {
        match self {
            Self::Heading(_) => chrome::BLUE,
            _ => self.color(),
        }
    }
}

/// Whole degrees, truncated so that 359.9° reads 359.
#[must_use]
pub fn degrees(decidegrees: u16) -> u16 {
    decidegrees / 10 % 360
}

/// How far each of the screen's accents has come in: how many rows of the icon's modules show
/// (0 to 5), and the caption's reveal and the dial's sweep, each 0 to 255.
/// The stage animates these, and the change of state running.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Accents {
    pub icon_rows: u8,
    pub caption: u8,
    pub dial: u8,
    /// The C1 field's entry step, 0 to 5. A settled field holds at 5.
    pub texture: u8,
    pub change: Change,
    /// How many of the calibration ring's blocks have just landed, and the step of its close.
    pub fresh: u8,
    pub closing: Option<u32>,
}

impl Accents {
    pub const FULL: Self = Self {
        icon_rows: 5,
        caption: u8::MAX,
        dial: u8::MAX,
        texture: 5,
        change: Change::NONE,
        fresh: 0,
        closing: None,
    };
}

/// The slab wipe's steps: how many rows of the slab, from its top, each step gives the new
/// colour.
const WIPE_ROWS: [u32; 4] = [23, 46, 68, 91];
const WIPE_STEP: u64 = 20_000;
/// A state line that goes untypes over this, in µs, and one that replaces it types over the
/// next [`LINE_TYPE`].
const LINE_UNTYPE: u64 = 60_000;
const LINE_TYPE: u64 = 120_000;

/// The part of a change between states that the slab and the state line show: the slab wiping
/// to its new colour, and the old line untyping while the new one types in.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Change {
    /// The state left, while the change runs.
    from: Option<Mode>,
    /// How many of the wipe's steps have run, 1 to 4.
    wipe: u8,
    /// What is left of the old state line, and how far the new one has typed, 0 to 255.
    old_line: u8,
    new_line: u8,
}

impl Change {
    pub const NONE: Self = Self {
        from: None,
        wipe: WIPE_ROWS.len() as u8,
        old_line: 0,
        new_line: u8::MAX,
    };

    /// How far a change from `from` to `to` has come `elapsed` µs after it started. A change
    /// into or out of NO DATA shows at once, as a fault does, and so does one that leaves the
    /// slab's colour and the state line as they were.
    #[must_use]
    pub fn at(from: Mode, to: Mode, elapsed: u64) -> Self {
        if from == Mode::NoData || to == Mode::NoData {
            return Self::NONE;
        }
        let wipe = if from.color() == to.color() {
            WIPE_ROWS.len() as u8
        } else {
            (elapsed / WIPE_STEP + 1).min(WIPE_ROWS.len() as u64) as u8
        };
        let over = |start: u64, duration: u64| {
            (elapsed.saturating_sub(start).min(duration) * 255 / duration) as u8
        };
        let (old_line, new_line) = match (status(from), status(to)) {
            (old, new) if old == new => (0, u8::MAX),
            (Some(_), Some(_)) => (u8::MAX - over(0, LINE_UNTYPE), over(LINE_UNTYPE, LINE_TYPE)),
            (Some(_), None) => (u8::MAX - over(0, LINE_UNTYPE), u8::MAX),
            (None, _) => (0, over(0, LINE_TYPE)),
        };
        let change = Self {
            from: Some(from),
            wipe,
            old_line,
            new_line,
        };
        let settled = Self {
            from: None,
            ..change
        } == Self::NONE;
        if settled { Self::NONE } else { change }
    }

    /// Whether it has finished, so the screen shows the new state whole.
    #[must_use]
    pub fn done(self) -> bool {
        self == Self::NONE
    }
}

impl Default for Change {
    fn default() -> Self {
        Self::NONE
    }
}

impl Default for Accents {
    fn default() -> Self {
        Self::FULL
    }
}

const ARROW: Glyph = [0b00100, 0b01110, 0b10101, 0b00100, 0b00100];
const OPEN_LOOP: Glyph = [0b01110, 0b10001, 0b10000, 0b10001, 0b01110];
const INTERFERENCE: Glyph = [0b10101, 0b01110, 0b11011, 0b01110, 0b10101];
const HORIZON: Glyph = [0b00000, 0b00100, 0b11111, 0b00100, 0b00000];

/// The dial's marks sit every 10°, so the letters share bearings with ticks.
const MARKS: u8 = 36;

/// How many of the dial's bearings, from N clockwise, a sweep at `progress` has passed: every
/// bearing below `360° · progress / 255`.
fn swept(progress: u8) -> u8 {
    (0..MARKS)
        .take_while(|&mark| u32::from(mark) * 10 * 255 < u32::from(progress) * 360)
        .count() as u8
}

/// Builds the screen into `list`.
pub fn view(
    view: &CompassView,
    accents: Accents,
    font: &FontdueRenderer<'static, Color>,
    list: &mut List,
) {
    let mode = Mode::of(view);
    let marks = swept(accents.dial);
    let heading = mode.heading().filter(|_| marks > 0);
    let closing = accents.closing.map(ring::close);
    list.set_backdrop(Backdrop::Compass(
        Texture::of(mode, accents.texture).filter(|_| closing.is_none()),
        match closing {
            None => heading.map(|heading| Turn::Dial(heading, marks)),
            Some(Close::Blocks) => None,
            // Held too steep for a heading, it has no ticks to turn to.
            Some(Close::Ticks(inner, color)) => {
                heading.map(|heading| Turn::Ticks(heading, inner, color))
            }
        },
    ));
    match (mode, closing) {
        (_, Some(Close::Blocks)) => ring::view(ring::BLOCKS, 0, chrome::WHITE, list),
        (Mode::Calibrating(percent), None) => {
            let landed = ring::landed(percent);
            ring::view(landed, accents.fresh, chrome::ORANGE, list);
        }
        _ => {}
    }
    list.tile(ICON, mode.icon(), mode.icon_color(), accents.icon_rows);
    let revealed = |text: Text, progress: u8| {
        let reveal = Reveal::of(progress, text.text.len());
        text.reveal(reveal)
    };
    list.text(revealed(caption_text(mode), accents.caption));

    let change = accents.change;
    let from = change.from.unwrap_or(mode);
    // While the wipe runs, a fill for the rows of each step, so that a step damages its own.
    let wiped = usize::from(change.wipe) == WIPE_ROWS.len();
    let parts = if wiped {
        &WIPE_ROWS[WIPE_ROWS.len() - 1..]
    } else {
        &WIPE_ROWS
    };
    let mut top = 0;
    for (step, &bottom) in (0..).zip(parts) {
        let rows = Rectangle::new(
            SLAB.top_left + Point::new(0, top as i32),
            Size::new(SLAB.size.width, bottom - top),
        );
        let shown = if step < change.wipe { mode } else { from };
        list.fill(rows, shown.color());
        top = bottom;
    }
    match mode {
        Mode::NoData => {
            for (letter, pen) in NO_DATA {
                let letter = Text::new(letter, Face::Title, 28, chrome::BLACK)
                    .at(pen, 259)
                    .align(Align::Pen)
                    .vertical(Vertical::Baseline);
                list.text(letter.on(mode.color()));
            }
        }
        Mode::HoldLevel => list.text(no_heading()),
        Mode::Heading(value) | Mode::Interference(value) => {
            readout(value, "\u{b0}", font, list);
        }
        Mode::Calibrating(percent) => readout(percent.into(), "%", font, list),
    }

    let old = status(from).filter(|_| change.from.is_some());
    for (line, progress) in [(old, change.old_line), (status(mode), change.new_line)] {
        if let Some(line) = line.map(|line| revealed(line, progress)) {
            list.text(line);
        }
    }
    let foot = match (mode, view.stopped) {
        (Mode::NoData, None) => return,
        (Mode::NoData, Some(CompassSensor::Motion)) => tilt("MOTION SENSOR STOPPED"),
        (Mode::NoData, Some(CompassSensor::Magnetometer)) => tilt("MAGNETOMETER STOPPED"),
        _ => tilt(&format(format_args!(
            "P {:+03}  R {:+03}",
            view.pitch_deg, view.roll_deg
        ))),
    };
    list.glyphs(&foot, font);
}

/// The caption over the state line.
#[must_use]
pub fn caption(mode: Mode) -> (&'static str, Color) {
    match mode {
        Mode::NoData => ("COMPASS", chrome::GRAY),
        Mode::Calibrating(_) => ("CALIBRATION", chrome::ORANGE),
        _ => ("MAGNETIC", chrome::GRAY),
    }
}

fn caption_text(mode: Mode) -> Text {
    let (text, color) = caption(mode);
    Text::new(text, Face::Heavy, 18, color)
        .at(CENTER.x, CAPTION_BASELINE)
        .align(Align::Travel)
        .vertical(Vertical::Baseline)
}

/// The tilt under the slab, or with no data the sensor that stopped.
fn tilt(text: &str) -> Text {
    Text::new(text, Face::Mono, 23, chrome::GRAY)
        .at(CENTER.x, TILT_BASELINE)
        .align(Align::Travel)
        .vertical(Vertical::Baseline)
}

fn letter_style(
    font: &FontdueRenderer<'static, Color>,
    color: Color,
) -> FontdueRenderer<'static, Color> {
    style(font, color, 40, DISPLAY)
}

/// The slab's digits and their unit. The slab may be two colours, so they blend with what is there.
fn readout(value: u16, unit: &str, font: &FontdueRenderer<'static, Color>, list: &mut List) {
    list.glyphs(&digits(&format(format_args!("{value:03}"))), font);
    list.text(suffix(unit, font));
}

fn digits(digits: &str) -> Text {
    Text::new(digits, Face::Heavy, 86, chrome::BLACK)
        .at(READOUT.x, READOUT.y)
        .align(Align::Pen)
        .vertical(Vertical::Baseline)
        .over()
}

fn suffix(unit: &str, font: &FontdueRenderer<'static, Color>) -> Text {
    let text = Text::new(unit, Face::Bold, 40, chrome::BLACK);
    let pen = text::pen_x_for_ink_centre(&text.style(font), unit, SUFFIX_CENTRE);
    text.at(pen, SUFFIX_BASELINE)
        .align(Align::Pen)
        .vertical(Vertical::Baseline)
        .over()
}

/// What stands in for the digits with no heading.
fn no_heading() -> Text {
    Text::new("---", Face::Heavy, 86, chrome::BLACK)
        .at(STAND_IN.x, STAND_IN.y)
        .vertical(Vertical::Middle)
        .over()
}

/// Draws `step` of the face taking over from `before`, the always-on face it wakes from, before
/// [`rouse::TURNED`].
pub fn draw_rousing<D: CoverageTarget<Color = Color>>(
    before: &always_on::View,
    view: &CompassView,
    step: u32,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    super::screens::clear(target)?;
    let color = Mode::of(view).color();
    if step == 0 {
        always_on::draw_time(before, chrome::WHITE, font, target)?;
        return rouse::fill(&always_on::blocks(before), color, target);
    }
    let faint = chrome::shade(chrome::WHITE, ROUSE_LEVEL);
    always_on::draw_hollow_time(before, faint, font, target)?;
    rouse::fill(&rouse::slab_pieces(SLAB), color, target)
}

/// Draws `step` of the face giving way to `after`, the always-on face, before
/// [`rouse::UNTURNED`]: the dial back out to its ring, as [`resting`] has it in `list`, and then
/// the wake's steps, last first.
pub fn draw_resting<D: CoverageTarget<Color = Color>>(
    after: &always_on::View,
    view: &CompassView,
    list: &List,
    step: u32,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    if step >= rouse::UNRINGED {
        let step = rouse::UNTURNED - 1 - step;
        return draw_rousing(after, view, step, font, target);
    }
    super::screens::clear(target)?;
    list.draw(font, target)
}

/// The accents of `step` of the face giving way to the always-on face.
#[must_use]
pub fn resting(step: u32) -> Accents {
    Accents {
        closing: ring::OPENING.get(step as usize).copied(),
        ..Accents::FULL
    }
}

/// What turns with the heading, in whole degrees.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Turn {
    /// The dial, with this many of its bearings swept in.
    Dial(u16, u8),
    /// Its ticks alone, in from the edge to this radius, as the calibration's ring closes.
    Ticks(u16, u8, Color),
}

impl Turn {
    pub(super) fn draw<D: CoverageTarget<Color = Color>>(
        self,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        match self {
            Self::Dial(heading, marks) => draw_dial(heading, marks, font, target),
            Self::Ticks(heading, inner, color) => {
                draw_ticks(heading, inner.into(), color, font, target);
                Ok(())
            }
        }
    }

    /// Marks the pixels it can cover, for a dial those of a whole one.
    pub(super) fn mark(self, font: &FontdueRenderer<'static, Color>, damage: &mut Dirty) {
        let Self::Dial(heading, _) = self else {
            damage.add(ring::bounds());
            return;
        };
        let turn = f32::from(heading);
        let (cx, cy) = (CENTER.x as f32, CENTER.y as f32);
        for tick in 0..9 {
            let (mut corners, _) = tick_shape(tick, turn);
            for _ in 0..4 {
                damage.add_polygon(&corners, 1);
                // A quarter turn clockwise about the centre, y down.
                corners = corners.map(|(x, y)| (cx - (y - cy), cy + (x - cx)));
            }
        }
        let style = letter_style(font, chrome::WHITE);
        for (quarter, letter) in LETTERS.into_iter().enumerate() {
            let (at, _, _) = letter_place(quarter, turn);
            damage.add_disc((at.x as f32, at.y as f32), style.rotated_reach(letter));
        }
    }
}

/// The line of text a state puts above the slab.
fn status(mode: Mode) -> Option<Text> {
    let (text, face, size, color) = match mode {
        Mode::Interference(_) => ("INTERFERENCE", Face::Bold, 23, chrome::ORANGE),
        Mode::Calibrating(_) => ("TURN ALL WAYS", Face::Mono, 20, chrome::GRAY),
        Mode::HoldLevel => ("HOLD LEVEL", Face::Mono, 20, chrome::GRAY),
        Mode::Heading(_) | Mode::NoData => return None,
    };
    Some(
        Text::new(text, face, size, color)
            .at(CENTER.x, STATUS_MIDDLE)
            .align(Align::Travel)
            .vertical(Vertical::Middle),
    )
}

const LETTERS: [&str; 4] = ["N", "E", "S", "W"];

/// The corners of tick `tick` of the first quarter turned by `turn` degrees, and its colour.
/// Ticks nine apart are a quarter turn apart and all major or all minor alike.
fn tick_shape(tick: usize, turn: f32) -> ([(f32, f32); 4], Color) {
    let (width, inner, color) = TICKS[usize::from(!tick.is_multiple_of(3))];
    (tick_corners(tick, turn, width, inner), color)
}

/// The width, inner radius and colour of a major tick, and of a minor one.
const TICKS: [(f32, f32, Color); 2] = [(4.0, 202.0, chrome::WHITE), (2.0, 216.0, chrome::GRAY)];
const TICKS_OUTER: f32 = 226.0;

fn tick_corners(tick: usize, turn: f32, width: f32, inner: f32) -> [(f32, f32); 4] {
    let center = (CENTER.x as f32, CENTER.y as f32);
    let (sin, cos) = trig::sin_cos((tick as f32 * 10.0 - turn).to_radians());
    let outer = TICKS_OUTER;
    let point = |along: f32, across: f32| {
        (
            center.0 + sin * along + cos * across,
            center.1 - cos * along + sin * across,
        )
    };
    [
        point(outer, -width / 2.0),
        point(outer, width / 2.0),
        point(inner, width / 2.0),
        point(inner, -width / 2.0),
    ]
}

/// The dial's ticks alone, all in from its edge to `inner`, as the calibration ring closes.
fn draw_ticks<D: CoverageTarget<Color = Color>>(
    heading: u16,
    inner: f32,
    color: Color,
    font: &FontdueRenderer<'static, Color>,
    field: &mut D,
) {
    font.with_raster(|raster, scratch| {
        for tick in 0..9_usize {
            let (width, _, _) = TICKS[usize::from(!tick.is_multiple_of(3))];
            // Heavier than the dial's own, which they give way to.
            let corners = tick_corners(tick, f32::from(heading), width * 1.5, inner);
            super::smooth::polygon_quarters(
                field, raster, scratch, &corners, CENTER, 0b1111, color,
            );
        }
    });
}

/// Where letter `quarter` centres with the dial turned by `turn` degrees, and the cosine and sine
/// it is turned by, so its top faces outward all the way round.
fn letter_place(quarter: usize, turn: f32) -> (Point, f32, f32) {
    let (sin, cos) = trig::sin_cos((quarter as f32 * 90.0 - turn).to_radians());
    let at = Point::new(
        libm::roundf(CENTER.x as f32 + sin * LETTER_RADIUS) as i32,
        libm::roundf(CENTER.y as f32 - cos * LETTER_RADIUS) as i32,
    );
    (at, cos, sin)
}

/// The ticks and the cardinal letters at the first `marks` bearings from N clockwise, turned so
/// the top edge reads `heading`.
fn draw_dial<D>(
    heading: u16,
    marks: u8,
    font: &FontdueRenderer<'static, Color>,
    field: &mut D,
) -> Result<(), D::Error>
where
    D: CoverageTarget<Color = Color>,
{
    let turn = f32::from(heading);
    // One quarter of the ticks is filled, and each is drawn at the quarter turns swept past it.
    let shown = |mark: usize| mark < usize::from(marks);
    font.with_raster(|raster, scratch| {
        for tick in 0..9 {
            let quarters = (0..4)
                .filter(|quarter| shown(quarter * 9 + tick))
                .fold(0, |bits, quarter| bits | 1 << quarter);
            if quarters == 0 {
                continue;
            }
            let (corners, color) = tick_shape(tick, turn);
            super::smooth::polygon_quarters(
                field, raster, scratch, &corners, CENTER, quarters, color,
            );
        }
    });
    for (quarter, letter) in LETTERS
        .into_iter()
        .enumerate()
        .filter(|&(quarter, _)| shown(quarter * 9))
    {
        let (at, cos, sin) = letter_place(quarter, turn);
        let color = if quarter == 0 {
            chrome::ORANGE
        } else {
            chrome::WHITE
        };
        letter_style(font, color).draw_rotated(letter, at, cos, sin, field)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::group::layout::Shape;

    fn view(live: bool, percent: u8, heading: Option<u16>, disturbed: bool) -> CompassView {
        CompassView {
            live,
            calibration_percent: percent,
            heading_decidegrees: heading,
            disturbed,
            ..CompassView::default()
        }
    }

    #[test]
    fn modes_follow_the_handoffs_precedence() {
        assert_eq!(Mode::of(&view(false, 100, Some(900), true)), Mode::NoData);
        assert_eq!(
            Mode::of(&view(true, 100, Some(900), true)),
            Mode::Interference(90)
        );
        assert_eq!(
            Mode::of(&view(true, 100, Some(900), false)),
            Mode::Heading(90)
        );
        // A heading with calibration short of 100 still shows as a heading.
        assert_eq!(
            Mode::of(&view(true, 40, Some(900), false)),
            Mode::Heading(90)
        );
        assert_eq!(Mode::of(&view(true, 54, None, true)), Mode::Calibrating(54));
        assert_eq!(Mode::of(&view(true, 100, None, false)), Mode::HoldLevel);
    }

    #[test]
    fn headings_truncate() {
        assert_eq!(degrees(3599), 359);
        assert_eq!(degrees(0), 0);
    }

    #[test]
    fn c1_field_is_fixed_for_values_and_clear_for_a_fault() {
        let full = Accents::FULL.texture;
        assert_eq!(
            Texture::of(Mode::Heading(0), full),
            Texture::of(Mode::Heading(359), full)
        );
        assert_eq!(
            Texture::of(Mode::Interference(0), full),
            Texture::of(Mode::Interference(359), full)
        );
        assert_eq!(
            Texture::of(Mode::Calibrating(0), full),
            Texture::of(Mode::Calibrating(99), full)
        );
        assert_eq!(Texture::of(Mode::NoData, full), None);
        assert_eq!(Texture::of(Mode::Heading(47), 0), None);
    }

    /// Where a state's line of text sits, as tall as the tallest, `INTERFERENCE`.
    const STATUS_BAND: Rectangle = Rectangle::new(Point::new(0, 180), Size::new(466, 18));

    #[test]
    fn c1_field_keeps_the_readout_and_status_on_black() {
        assert!(!texture_place(SLAB));
        assert!(!texture_place(ICON.bounds()));
        assert!(!texture_place(STATUS_BAND));
        assert!(texture_place(Rectangle::new(
            Point::new(190, 30),
            Size::new(20, 4)
        )));
    }

    fn renderer() -> FontdueRenderer<'static, Color> {
        FontdueRenderer::new(
            chrome::FontdueRendererCtx::new_rc(),
            20,
            chrome::WHITE,
            chrome::FONTS,
        )
    }

    fn ink(text: &Text, font: &FontdueRenderer<'static, Color>) -> Rectangle {
        let style = text.style(font);
        style.baseline_bounds(&text.text, text.pen(&style))
    }

    fn inside(inner: Rectangle, outer: Rectangle) -> bool {
        outer.intersection(&inner) == inner
    }

    #[test]
    fn every_readout_fits_the_slab() {
        let font = renderer();
        for (digits, unit) in [
            ("000", "\u{b0}"),
            ("359", "\u{b0}"),
            ("000", "%"),
            ("100", "%"),
        ] {
            let (ink, mark) = (
                ink(&super::digits(digits), &font),
                ink(&suffix(unit, &font), &font),
            );
            assert!(!mark.is_zero_sized(), "{unit} has no glyph");
            assert!(
                inside(ink, SLAB),
                "{digits} spills out of the slab: {ink:?}"
            );
            assert!(
                inside(mark, SLAB),
                "{unit} spills out of the slab: {mark:?}"
            );
            assert!(
                ink.intersection(&mark).is_zero_sized(),
                "{unit} overlaps {digits}: {ink:?} {mark:?}"
            );
        }
        let mut list = List::default();
        super::view(
            &view(false, 0, None, false),
            Accents::FULL,
            &font,
            &mut list,
        );
        let letters = list.items().iter().filter_map(|item| match &item.shape {
            Shape::Text(text) if text.on == Some(Mode::NoData.color()) => Some(ink(text, &font)),
            _ => None,
        });
        assert_eq!(letters.clone().count(), 6);
        for ink in letters {
            assert!(inside(ink, SLAB), "NO DATA spills out of the slab: {ink:?}");
        }
    }

    #[test]
    fn the_dashes_are_centred_in_the_slab() {
        let font = renderer();
        let ink = ink(&no_heading(), &font);
        let offset = ink.center() - SLAB.center();
        assert!(
            offset.x.abs() <= 1 && offset.y.abs() <= 1,
            "{ink:?} is off centre by {offset:?}"
        );
    }

    #[test]
    fn the_status_lines_sit_in_their_band_and_clear_the_letters() {
        let font = renderer();
        for mode in [Mode::Interference(0), Mode::Calibrating(0), Mode::HoldLevel] {
            let status = status(mode).unwrap();
            let text = &status.text;
            let ink = ink(&status, &font);
            let band = STATUS_BAND;
            assert!(
                ink.top_left.y >= band.top_left.y
                    && ink.bottom_right().unwrap().y <= band.bottom_right().unwrap().y,
                "{text} leaves the status band: {ink:?}"
            );
            // The letters turn with the heading, so one can sit at any angle; a 40 px letter
            // reaches about 20 px inside its centre's radius.
            let corner = ink.top_left - CENTER;
            let reach = trig::hypot(corner.x as f32, corner.y as f32);
            assert!(
                reach < LETTER_RADIUS - 20.0,
                "{text} reaches r {reach}: {ink:?}"
            );
        }
    }
}
