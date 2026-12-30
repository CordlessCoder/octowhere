//! The clock face: hours on the field, minutes and seconds knocked out of a band across the
//! circle in the state's colour, a status symbol, UTC and the battery in the band over a wide
//! battery well, the date and the zone as two lines of tokens, a 24-hour rail, and two quiet
//! scatter fields behind. It is K1 of `context/design/`, on the round 4 spec
//! (`context/design/specs/CLOCK-FACE-ROUND4-SPEC.md`) and the clock face spec before it, with
//! the battery of the 29 September implementation update.

use core::fmt::Write as _;

use embedded_graphics::{
    prelude::{Point, Size, Transform as _},
    primitives::Rectangle,
};
use heapless::String;

use super::{
    always_on,
    backdrop::Backdrop,
    charging,
    clock::{ClockState, ClockView, DateTime, ZoneMode, ZoneState},
    icon::{self, Glyph, Tile},
    list::{Align, Face, List, Shape, Text, Tokens, Vertical, draw_across, format},
    motion::{build, rouse},
    reveal::Reveal,
    scatter::{Changes, Field, Law, Look, Scatter, Tones},
    screens::Battery,
};
use crate::chrome::{self, Color, CoverageTarget, FontdueRenderer, Window};

const DIGITS_PX: u8 = 136;
/// The pens that centre the digits' ink on columns 103 and 185, and the seconds' on 401 and
/// 425, in Mono ExtraBold or in the withheld time's Bold dashes.
const HOURS: Point = Point::new(62, 184);
const MINUTES: Point = Point::new(62, 305);
const SECONDS: Point = Point::new(389, 244);
const SECONDS_PX: u8 = 40;
const LABEL: Point = Point::new(262, 225);
const TILE: Tile = Tile {
    corner: Point::new(262, 90),
    module: 16,
    padding: 8,
};
/// The band ends on the page's own circle, just inside the glass, so a swipe carries
/// its ends round with the page.
const BAND_ROWS: core::ops::Range<i32> = 198..318;
/// What the scatter leaves to the hours, whatever they show.
const HOURS_INK: Rectangle = Rectangle::new(Point::new(62, 85), Size::new(166, 103));
/// Where `NO DATA`'s ink starts, on the digits' ink column, and the row it is centred on.
const NO_DATA: Point = Point::new(71, 257);
/// The band's two lines, UTC and the battery, by their baselines and their pen.
const BAND_LINES: [i32; 2] = [248, 266];
const BAND_LINE_LEFT: i32 = 262;
/// The battery gauge under the band lines: a black well, and the fill inset three, from the
/// left. No outline: the black keeps a fill in the band's colour apart from the band.
const WELL: Rectangle = Rectangle::new(Point::new(262, 281), Size::new(178, 30));
pub(super) const FILL: Rectangle = Rectangle::new(Point::new(265, 284), Size::new(172, 24));
const LOW: u8 = 15;
/// The token lines by their caps' tops, their sizes, and the widest the zone's line may be
/// before its name moves to a line of its own.
const LINE_TOPS: [i32; 3] = [340, 368, 386];
const LINE_SIZES: [u8; 3] = [19, 14, 14];
const ZONE_LINE_MAX: f32 = 320.0;
/// The 24-hour rail: a cell an hour, and a hollow marker on the local hour.
const RAIL_LEFT: i32 = 92;
const RAIL_PITCH: i32 = 12;
const RAIL_CELL: Rectangle = Rectangle::new(Point::new(0, 412), Size::new(5, 3));
const RAIL_MARKER: Rectangle = Rectangle::new(Point::new(-1, 408), Size::new(8, 11));
const RAIL_HOLE: Rectangle = Rectangle::new(Point::new(1, 410), Size::new(4, 7));
const RAIL: Rectangle = Rectangle::new(Point::new(91, 408), Size::new(284, 11));
const RAIL_LEVEL: u8 = 74;
/// The scatter: denser upper right, quieter lower left, clear of the band.
const UPPER: Field = Field {
    center: Point::new(304, 139),
    radius: 220.0,
    seed: 0x6f63_6b31,
    law: Law::Radial,
};
const LOWER: Field = Field {
    center: Point::new(164, 363),
    radius: 178.0,
    seed: 0x6f63_6b32,
    law: Law::Radial,
};
const UPPER_LOOK: Look = Look {
    facing: -0.60,
    density: 0.48,
};
const LOWER_LOOK: Look = Look {
    facing: 2.55,
    density: 0.28,
};
const SCATTER_LEVEL: u8 = 125;
/// The chance at which the scatter's marks take its brighter purples: the densest tenth of its
/// marks lie at it or above.
const DENSE: f32 = 0.8;
/// While the face builds in: the row the hours stretch about, the part of the band that fills in
/// a cell at a time, and how bright its hairlines and outlines are.
const BUILD_MIDDLE: i32 = 138;
const BUILD_SMALL: Rectangle = Rectangle::new(Point::new(258, 198), Size::new(208, 120));
const BUILD_HAIR_LEVEL: u8 = 101;
const RTC: Glyph = [0b11111, 0b10001, 0b10101, 0b10001, 0b11111];
const STOPPED: Glyph = [0b01010, 0b01010, 0b01010, 0b01010, 0b01010];
const NO_ZONE: Glyph = [0b01110, 0b10001, 0b00110, 0b00000, 0b00100];

/// How far each of the face's accents has come in, 0 to 255 along each one's own window: the
/// band label and lines, the first token line, the zone's lines, the scatter's bloom, its
/// breath and the battery fill's growth; how many rows of the icon's modules show, 0 to 5. Also the reveals of the time, across hours, minutes and seconds, and of the date line,
/// which run only when a fix or a zone change replaces the time. The face applies each part's
/// curve. `bands` is the charging slices' frame in their build or loop, and `exposed` how far they
/// show through the solid fill, from 0, covered, to 255.
/// The time and date are centre content, so a page's entry and exit leave them whole.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Accents {
    pub icon_rows: u8,
    pub label: u8,
    pub plate: u8,
    pub zone: u8,
    /// The hour rail, which opens with the zone line but for longer.
    pub rail: u8,
    pub scatter: u8,
    pub breath: u8,
    pub battery: u8,
    pub time: u8,
    pub date: u8,
    pub bands: u8,
    pub exposed: u8,
}

impl Accents {
    pub const FULL: Self = Self {
        icon_rows: 5,
        label: u8::MAX,
        plate: u8::MAX,
        zone: u8::MAX,
        rail: u8::MAX,
        scatter: u8::MAX,
        breath: u8::MAX,
        battery: u8::MAX,
        time: u8::MAX,
        date: u8::MAX,
        bands: charging::OPEN,
        exposed: 0,
    };
}

impl Default for Accents {
    fn default() -> Self {
        Self::FULL
    }
}

// The entry's curves, from an accent's progress.

fn unit(progress: u8) -> f32 {
    f32::from(progress) / 255.0
}

fn out_cubic(progress: u8) -> f32 {
    let u = 1.0 - unit(progress);
    1.0 - u * u * u
}

/// Overshoots by up to about a tenth before it settles.
fn out_back(progress: u8) -> f32 {
    let u = unit(progress) - 1.0;
    1.0 + 2.701_58 * u * u * u + 1.701_58 * u * u
}

fn in_quad(progress: u8) -> f32 {
    unit(progress) * unit(progress)
}

/// A curve's value back as progress for a reveal, 0 to 255.
fn level(value: f32) -> u8 {
    libm::roundf(value.clamp(0.0, 1.0) * 255.0) as u8
}

/// What the face shows, in the order that decides between them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    /// The clock could not be read.
    NoData,
    /// The clock stopped since it was last set, so its time is unreliable.
    Stopped,
    /// No zone has ever been found.
    NoZone,
    /// Local time, and whether GNSS has set the clock since the firmware started.
    Local { gnss: bool },
}

impl Mode {
    #[must_use]
    pub fn of(clock: &ClockState, zone: &ZoneState) -> Self {
        match () {
            () if clock.utc.is_none() => Self::NoData,
            () if clock.stopped => Self::Stopped,
            () if zone.zone.is_none() => Self::NoZone,
            () => Self::Local {
                gnss: clock.set_from_gnss,
            },
        }
    }

    fn icon(self) -> (&'static Glyph, Color) {
        match self {
            Self::NoData => (&icon::NO_DATA, chrome::RED),
            Self::Stopped => (&STOPPED, chrome::ORANGE),
            Self::NoZone => (&NO_ZONE, chrome::WHITE),
            Self::Local { gnss: true } => (&icon::GNSS, chrome::BLUE),
            Self::Local { gnss: false } => (&RTC, chrome::GRAY),
        }
    }

    fn band(self) -> Color {
        match self {
            Self::NoData => chrome::RED,
            Self::Stopped => chrome::ORANGE,
            Self::NoZone => chrome::WHITE,
            Self::Local { .. } => chrome::LIME,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::NoData => "CLOCK",
            Self::Stopped => "STOPPED",
            Self::NoZone => "NO ZONE",
            Self::Local { .. } => "LOCAL",
        }
    }
}

/// The plate's cells: the mode tag, then values in ruled cells.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Plate {
    tag: &'static str,
    values: heapless::Vec<String<10>, 2>,
}

/// The parts of the face that re-reveal when they change while it shows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Keys {
    pub mode: Mode,
    pub plate: Plate,
    pub zone: Option<&'static str>,
}

impl Keys {
    #[must_use]
    pub fn of(view: &ClockView) -> Self {
        let (clock, zone) = (&view.clock(), &view.zone());
        let mode = Mode::of(clock, zone);
        let tag = match zone.mode {
            ZoneMode::Automatic => "AUTO",
            ZoneMode::Manual => "MANUAL",
        };
        let mut values = heapless::Vec::new();
        match (mode, offset(view)) {
            (Mode::NoZone, _) => _ = values.push(String::try_from("NO FIX YET").unwrap()),
            (_, Some(known)) => {
                let mut offset = String::new();
                let seconds = known.utc_offset;
                let sign = if seconds < 0 { '-' } else { '+' };
                let minutes = seconds.unsigned_abs() / 60;
                _ = write!(offset, "{sign}{:02}:{:02}", minutes / 60, minutes % 60);
                let mut abbreviation = String::new();
                _ = abbreviation.push_str(known.abbreviation);
                _ = values.push(abbreviation);
                _ = values.push(offset);
            }
            _ => {}
        }
        Self {
            mode,
            plate: Plate { tag, values },
            zone: zone
                .zone
                .map(|zone| octowhere_tz::DATABASE.zone(zone).name)
                .filter(|_| mode != Mode::NoZone),
        }
    }
}

/// The zone's offset now, or while the clock is stopped or unreadable, the one it last had.
#[must_use]
pub fn offset(view: &ClockView) -> Option<octowhere_tz::Offset<'static>> {
    let (clock, zone) = (view.clock(), view.zone());
    match (Mode::of(&clock, &zone), view.local()) {
        (Mode::Local { .. }, Some(local)) => Some(local.offset),
        (Mode::Stopped | Mode::NoData, _) => view
            .known()
            .filter(|known| Some(known.zone) == zone.zone)
            .map(|known| known.offset),
        _ => None,
    }
}

/// The zone's abbreviation, from [`offset`].
#[must_use]
pub fn abbreviation(view: &ClockView) -> Option<&'static str> {
    offset(view).map(|offset| offset.abbreviation)
}

pub(crate) const WEEKDAYS: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
pub(crate) const MONTHS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];

pub(super) fn two(value: u8) -> String<2> {
    let mut text = String::new();
    _ = write!(text, "{value:02}");
    text
}

pub(super) fn dashes() -> String<2> {
    String::try_from("--").unwrap()
}

/// The date after the weekday, as `24 SEP 2026`.
fn date(time: &DateTime) -> String<16> {
    let mut text = String::new();
    _ = write!(
        text,
        "{:02} {} {:04}",
        time.day,
        MONTHS[usize::from(time.month - 1)],
        time.year
    );
    text
}

/// The local time the face shows, in seconds, or `None` when it shows none.
#[must_use]
pub fn shown_time(view: &ClockView) -> Option<i64> {
    if !matches!(Mode::of(&view.clock(), &view.zone()), Mode::Local { .. }) {
        return None;
    }
    let local = view.local()?;
    Some(view.clock().utc? + i64::from(local.offset.utc_offset))
}

/// The time's characters: two each for the hours, minutes and seconds.
const TIME_CELLS: usize = 6;

/// The battery line, and the gauge's colour and level, 0 to 100, for `battery` under a band of
/// `band`. With no level, the gauge is `GRAY`.
fn battery(battery: Option<Battery>, band: Color) -> (String<16>, Color, Option<u8>) {
    let mut line = String::new();
    match battery {
        Some(battery) if battery.present => {
            _ = write!(line, "BAT {}%", battery.percent);
            if battery.charging {
                _ = line.push_str(" CHG");
            }
            let color = match () {
                () if battery.percent <= LOW => chrome::ORANGE,
                // A clock fault is not a battery fault.
                () if band == chrome::RED => chrome::WHITE,
                () => band,
            };
            (line, color, Some(battery.percent.min(100)))
        }
        Some(battery) if battery.usb => {
            _ = line.push_str("USB");
            (line, chrome::GRAY, None)
        }
        _ => {
            _ = line.push_str("BAT --");
            (line, chrome::GRAY, None)
        }
    }
}

/// The parts the face builds in from, which its cuts draw by themselves.
struct Big {
    band: Color,
    icon: (&'static Glyph, Color),
    /// The hours and minutes, `--` while withheld, and `None` with no reading at all.
    hours: Option<Text>,
    minutes: Option<Text>,
}

impl Big {
    fn of(view: &ClockView) -> Self {
        let mode = Mode::of(&view.clock(), &view.zone());
        let time = shown(mode, view);
        let digits = |value: fn(&DateTime) -> u8, color, on, pen| {
            (mode != Mode::NoData)
                .then(|| digits(time.map(|time| value(&time)), DIGITS_PX, color, pen).on(on))
        };
        let band = mode.band();
        Self {
            band,
            icon: mode.icon(),
            hours: digits(|time| time.hour, chrome::WHITE, chrome::BLACK, HOURS),
            minutes: digits(|time| time.minute, chrome::BLACK, band, MINUTES),
        }
    }
}

/// The local time, where the face shows it.
fn shown(mode: Mode, view: &ClockView) -> Option<DateTime> {
    let local = view
        .local()
        .filter(|_| matches!(mode, Mode::Local { .. }))?;
    Some(local.time)
}

/// Two digits, or dashes for a time withheld, their pen at `pen`.
fn digits(value: Option<u8>, size: u8, color: Color, pen: Point) -> Text {
    let (text, face) = match value {
        Some(value) => (two(value), Face::Heavy),
        None => (dashes(), Face::Bold),
    };
    Text {
        color,
        ..placed(&text, face, size, pen)
    }
}

/// Black text with its pen at `pen`.
fn placed(text: &str, face: Face, size: u8, pen: Point) -> Text {
    Text::new(text, face, size, chrome::BLACK)
        .at(pen.x, pen.y)
        .align(Align::Pen)
        .vertical(Vertical::Baseline)
}

/// Builds the face into `list`.
pub fn view(
    view: &ClockView,
    supply: Option<Battery>,
    accents: Accents,
    font: &FontdueRenderer<'static, Color>,
    list: &mut List,
) {
    let keys = Keys::of(view);
    let mode = keys.mode;
    let local = shown(mode, view);
    let Big {
        band,
        icon: (glyph, color),
        hours,
        minutes,
    } = Big::of(view);
    let time = Reveal::of(accents.time, TIME_CELLS);
    let known = mode != Mode::NoData;

    list.set_backdrop(backdrop(view, accents));
    list.push(Shape::Space(HOURS_INK));
    if let Some(hours) = hours {
        list.glyphs(&hours.reveal(time.part(0, 2)), font);
    }
    list.push(Shape::Space(TILE.bounds()));
    list.tile(TILE, glyph, color, accents.icon_rows);

    list.push(Shape::Across(
        BAND_ROWS.start as i16,
        BAND_ROWS.end as i16,
        band,
    ));
    let revealed = level(out_cubic(accents.label));
    let line = |text: &str, face, size, pen| {
        placed(text, face, size, pen)
            .on(band)
            .reveal(Reveal::of(revealed, text.len()))
    };
    list.text(line(mode.label(), Face::Heavy, 18, LABEL));
    if let Some(minutes) = minutes {
        list.glyphs(&minutes.reveal(time.part(2, 2)), font);
        let seconds = local.map(|local| local.second);
        let seconds = digits(seconds, SECONDS_PX, chrome::BLACK, SECONDS).on(band);
        list.glyphs(&seconds.reveal(time.part(4, 2)), font);
    } else {
        list.text(no_data(chrome::BLACK).on(band));
    }
    let (battery_line, level_color, charge) = battery(supply, band);
    if known {
        let utc = match view.clock().utc_time().filter(|_| mode != Mode::Stopped) {
            Some(time) => format(format_args!("UTC {:02}:{:02}", time.hour, time.minute)),
            None => format(format_args!("UTC --:--")),
        };
        for (text, baseline) in [utc.as_str(), &battery_line].into_iter().zip(BAND_LINES) {
            let pen = Point::new(BAND_LINE_LEFT, baseline);
            list.text(line(text, Face::Sans, 16, pen));
        }
    }
    list.fill(WELL, chrome::BLACK);
    gauge(level_color, charge, known, &accents, list);

    let mut tokens = |row: usize, color, progress: u8, runs: &[(&str, bool)]| {
        let mut tokens = Tokens::new(runs, LINE_SIZES[row], color, LINE_TOPS[row]);
        tokens.reveal = Reveal::of(progress, tokens.text.len());
        if tokens.width(font) > ZONE_LINE_MAX && runs.len() == 2 {
            return false;
        }
        list.push(Shape::Tokens(tokens));
        true
    };
    let tag = keys.plate.tag;
    let first = level(out_cubic(accents.plate).min(out_cubic(accents.date)));
    let tagged = [("  [", false), (tag, true), ("]", false)];
    match (mode, local) {
        (Mode::Local { .. }, Some(local)) => {
            let weekday = WEEKDAYS[usize::from(local.weekday())];
            let date = date(&local);
            let [open, tag, close] = tagged;
            let runs = [
                (weekday, true),
                (" ", false),
                (&date, false),
                open,
                tag,
                close,
            ];
            tokens(0, chrome::LIME, first, &runs);
        }
        (Mode::Stopped, _) => {
            tokens(0, chrome::GRAY, first, &[("WAITING FOR GNSS", false)]);
        }
        (Mode::NoZone, _) => {
            let [open, tag, close] = tagged;
            let runs = [("NO FIX YET", false), open, tag, close];
            tokens(0, chrome::GRAY, first, &runs);
        }
        _ => {}
    }
    if !matches!(mode, Mode::NoZone | Mode::NoData)
        && let ([abbreviation, offset], Some(name)) = (keys.plate.values.as_slice(), keys.zone)
    {
        let zone = format(format_args!("{abbreviation} {offset} "));
        let mut comment = format(format_args!("// {name}"));
        comment.make_ascii_uppercase();
        let zone_progress = level(out_cubic(accents.zone));
        let runs = [(zone.as_str(), false), (comment.as_str(), false)];
        if !tokens(1, chrome::GRAY, zone_progress, &runs) {
            tokens(1, chrome::GRAY, zone_progress, &[(zone.trim_end(), false)]);
            tokens(2, chrome::GRAY, zone_progress, &[(&comment, false)]);
        }
    }
    if known && accents.rail > 0 {
        let open = libm::ceilf(12.0 * unit(accents.rail)).min(12.0) as i32;
        rail(local.map(|local| local.hour.into()), open, list);
    }
}

/// The rail's middle `open` cells each side, and the marker once its cell shows.
fn rail(hour: Option<i32>, open: i32, list: &mut List) {
    let across =
        |area: Rectangle, hour: i32| area.translate(Point::new(RAIL_LEFT + RAIL_PITCH * hour, 0));
    list.push(Shape::Space(RAIL));
    let shown = 12 - open..12 + open;
    for cell in shown.clone() {
        let color = chrome::shade(chrome::GRAY, RAIL_LEVEL);
        list.fill(across(RAIL_CELL, cell), color);
    }
    if let Some(hour) = hour.filter(|hour| shown.contains(hour)) {
        list.fill(across(RAIL_MARKER, hour), chrome::LIME);
        list.fill(across(RAIL_HOLE, hour), chrome::BLACK);
    }
}

/// The scatter behind `view`, which alone changes with the breath.
pub fn backdrop(view: &ClockView, accents: Accents) -> Backdrop {
    Backdrop::Scatter(if view.clock().utc.is_none() {
        0
    } else {
        level(in_quad(accents.scatter) * unit(accents.breath))
    })
}

/// Draws the scatter at `level`, clear of `clear`.
pub(super) fn draw_scatter<D: CoverageTarget<Color = Color>>(
    level: u8,
    clear: &[Rectangle],
    target: &mut D,
) -> Result<(), D::Error> {
    scatter().draw_clear_of(&looks(level), clear, target)
}

fn scatter() -> Scatter {
    Scatter {
        origin: Point::new(12, -2),
        gap: Some((193..=322, 0)),
        color: chrome::shade(chrome::PURPLE, SCATTER_LEVEL),
        tones: Some(Tones {
            colors: &chrome::HALFTONE,
            dense: DENSE,
        }),
        fields: &[UPPER, LOWER],
    }
}

/// Where the scatter's marks change with its level.
pub(super) fn changes() -> &'static Changes {
    static KEPT: embassy_sync::once_lock::OnceLock<Changes> =
        embassy_sync::once_lock::OnceLock::new();
    Changes::kept(&KEPT, &scatter(), looks)
}

fn looks(bloom: u8) -> [Look; 2] {
    let k = f32::from(bloom) / 255.0;
    [
        Look {
            density: UPPER_LOOK.density * k,
            ..UPPER_LOOK
        },
        Look {
            density: LOWER_LOOK.density * k,
            ..LOWER_LOOK
        },
    ]
}

/// `NO DATA` as the band sets it.
pub(crate) fn no_data(color: Color) -> Text {
    Text::new("NO DATA", Face::Title, 28, color)
        .at(NO_DATA.x, NO_DATA.y)
        .align(Align::Left)
        .vertical(Vertical::Middle)
}

/// Draws `step` of the face building in, before [`build::WHOLE`], whole in `list`.
pub fn draw_building<D>(
    (view, icon_rows): (&ClockView, u8),
    list: &List,
    step: u32,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error>
where
    D: CoverageTarget<Color = Color>,
{
    let big = Big::of(view);
    let hours = big.hours.map(|hours| {
        let style = hours.style(font);
        let pen = hours.pen(&style);
        (style, pen, hours.text)
    });
    let (glyph, color) = big.icon;
    let faint = chrome::shade(big.band, BUILD_HAIR_LEVEL);
    if step >= build::BIG {
        super::screens::clear(target)?;
        list.draw(font, target)?;
        for area in [
            Rectangle::new(Point::zero(), Size::new(466, BAND_ROWS.start as u32)),
            Rectangle::new(
                Point::new(0, BAND_ROWS.end),
                Size::new(466, (466 - BAND_ROWS.end) as u32),
            ),
        ] {
            build::cover(step, area, chrome::BLACK, target)?;
        }
        build::cover(step, BUILD_SMALL, big.band, target)?;
        // The hours and the icon are among the big parts, and the cells above went over them.
        if let Some((style, pen, digits)) = hours {
            style.draw_on_baseline(&digits, pen, target)?;
        }
        return TILE.draw(glyph, color, icon_rows, target);
    }
    super::screens::clear(target)?;
    if step == build::OUTLINE {
        build::draw_outline(&BAND_ROWS, faint, target)?;
        if let Some((mut style, pen, digits)) = hours {
            style.text_color = faint;
            style.draw_hollow_on_baseline(&digits, pen, 2, target)?;
        }
        return TILE.draw(glyph, faint, 0, target);
    }
    build::draw_bars(step, &BAND_ROWS, faint, target)?;
    if step >= build::SNAP {
        let above = Rectangle::new(Point::zero(), Size::new(466, BAND_ROWS.start as u32));
        let above = &mut Window::new(target, Point::zero(), above);
        let tall = &mut build::Tall::at(step, BUILD_MIDDLE, above);
        if let Some((mut style, pen, digits)) = hours {
            style.text_color = chrome::PURPLE;
            style.draw_on_baseline(&digits, pen, tall)?;
        }
        TILE.draw(glyph, chrome::PURPLE, icon_rows, tall)?;
    }
    Ok(())
}

/// Draws `step` of the face taking over from `before`, the always-on face it wakes from, before
/// [`rouse::BIG`]. From there it [builds in](draw_building).
pub fn draw_rousing<D>(
    before: &always_on::View,
    view: &ClockView,
    step: u32,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error>
where
    D: CoverageTarget<Color = Color>,
{
    let big = Big::of(view);
    super::screens::clear(target)?;
    if step >= rouse::BAND {
        let (glyph, _) = big.icon;
        let faint = chrome::shade(big.band, BUILD_HAIR_LEVEL);
        TILE.draw(glyph, faint, 0, target)?;
        draw_across(BAND_ROWS, big.band, target)?;
        for digits in [big.hours, big.minutes].into_iter().flatten() {
            let style = digits.style(font);
            style.draw_on_baseline(&digits.text, digits.pen(&style), target)?;
        }
        return Ok(());
    }
    always_on::draw_time(before, chrome::WHITE, font, target)?;
    let pieces = rouse::pieces(step, &always_on::blocks(before), &BAND_ROWS);
    rouse::fill(&pieces, big.band, target)?;
    // The digits are knocked out of what has closed over them.
    for piece in &pieces {
        let piece = &mut Window::new(&mut *target, Point::zero(), *piece);
        always_on::draw_time(before, chrome::BLACK, font, piece)?;
    }
    Ok(())
}

/// The gauge's fill in `color` for a battery at `charge`, as far as `accents` have it, or the hatch
/// where the level is not known. A fault of the clock's keeps the charging slices still.
fn gauge(color: Color, charge: Option<u8>, moves: bool, accents: &Accents, list: &mut List) {
    let Some(charge) = charge else {
        return list.push(Shape::Hatch(FILL, color));
    };
    let columns = |from: u32, to: u32| {
        Rectangle::new(
            FILL.top_left + Point::new(from as i32, 0),
            Size::new(to.saturating_sub(from), FILL.size.height),
        )
    };
    let whole = FILL.size.width as f32 * f32::from(charge) / 100.0;
    let length = (libm::roundf(whole * out_back(accents.battery)) as u32).min(FILL.size.width);
    // The slices lie over a solid layer centred on the fill, `exposed` columns narrower than it.
    let exposed = libm::roundf(length as f32 * f32::from(accents.exposed) / 255.0) as u32;
    let (from, to) = (exposed / 2, length - exposed.div_ceil(2));
    list.fill(columns(from, to), color);
    if exposed == 0 {
        return;
    }
    for mark in charging::marks(length, if moves { accents.bands } else { charging::OPEN }) {
        let right = mark.left + mark.width;
        for (from, to) in [(mark.left, right.min(from)), (mark.left.max(to), right)] {
            if to > from {
                list.fill(columns(from, to), color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{
        clock::{ClockState, ZoneState},
        list::Item,
    };

    /// The view after reading a clock in `zone`, from `before`.
    fn read(before: ClockView, stopped: bool, readable: bool, zone: &str) -> ClockView {
        let clock = ClockState {
            utc: readable.then_some(
                DateTime {
                    year: 2026,
                    month: 9,
                    day: 24,
                    hour: 12,
                    ..DateTime::default()
                }
                .to_unix(),
            ),
            set_from_gnss: false,
            stopped,
        };
        let zone = ZoneState {
            mode: ZoneMode::Manual,
            zone: octowhere_tz::DATABASE.find(zone).map(|zone| zone.id),
        };
        before.read(clock, zone)
    }

    fn view(stopped: bool, readable: bool, zone: &str) -> ClockView {
        read(ClockView::default(), stopped, readable, zone)
    }

    fn values(view: &ClockView) -> heapless::Vec<String<10>, 2> {
        Keys::of(view).plate.values
    }

    #[test]
    fn a_stopped_or_unread_clock_keeps_the_offset_the_zone_last_had() {
        let trusted = view(false, true, "Europe/Dublin");
        assert_eq!(values(&trusted), ["IST", "+01:00"]);
        for (stopped, readable) in [(true, true), (false, false)] {
            let later = read(trusted, stopped, readable, "Europe/Dublin");
            assert_eq!(
                values(&later),
                ["IST", "+01:00"],
                "stopped {stopped}, readable {readable}"
            );
        }
    }

    fn font() -> FontdueRenderer<'static, Color> {
        FontdueRenderer::new(
            chrome::FontdueRendererCtx::new_rc(chrome::RASTER_CELLS),
            20,
            chrome::WHITE,
            chrome::FONTS,
        )
    }

    /// The face as it starts to reveal, when each text is one item that covers all it will.
    fn revealing(view: &ClockView, supply: Option<Battery>) -> List {
        let mut list = List::default();
        let accents = Accents {
            time: 0,
            ..Accents::FULL
        };
        super::view(view, supply, accents, &font(), &mut list);
        list
    }

    #[test]
    fn the_scatter_leaves_the_hours_their_room() {
        let font = font();
        let pairs = (0..10).map(|digit| Some(11 * digit)).chain([None]);
        for hours in pairs.map(|pair| digits(pair, DIGITS_PX, chrome::WHITE, HOURS)) {
            let bounds = hours.clone().reveal(Reveal::of(0, 2)).bounds(&font);
            assert_eq!(HOURS_INK.intersection(&bounds), bounds, "{}", hours.text);
        }
    }

    #[test]
    fn nothing_on_the_band_meets_anything_else_there() {
        let font = font();
        let mut faces = std::vec![
            (view(false, false, "Europe/Dublin"), None),
            (view(true, true, "Europe/Dublin"), None),
            (view(false, true, ""), None),
        ];
        for value in 0..60 {
            let time = DateTime {
                hour: value % 24,
                minute: value,
                second: value,
                ..DateTime::default()
            };
            let mut clock = view(false, true, "UTC").clock();
            clock.utc = Some(time.to_unix());
            let zone = view(false, true, "UTC").zone();
            let battery = Battery {
                present: true,
                percent: 41 + value,
                charging: true,
                ..Battery::default()
            };
            faces.push((ClockView::default().read(clock, zone), Some(battery)));
        }
        for (view, supply) in faces {
            let list = revealing(&view, supply);
            let over_band = |item: &Item| match &item.shape {
                Shape::Text(text) if text.on != Some(chrome::BLACK) => Some(text.bounds(&font)),
                _ => None,
            };
            let mut parts: std::vec::Vec<_> = list.items().iter().filter_map(over_band).collect();
            parts.push(WELL);
            for (index, part) in parts.iter().enumerate() {
                let end = part.bottom_right().unwrap();
                assert!(part.top_left.y >= BAND_ROWS.start && end.y < BAND_ROWS.end);
                for corner in [part.top_left, end] {
                    let d = corner - chrome::CENTER;
                    assert!(d.x * d.x + d.y * d.y < 226 * 226, "{part:?}");
                }
                for other in &parts[..index] {
                    let meet = part.intersection(other);
                    assert!(meet.is_zero_sized(), "{part:?} meets {other:?}");
                }
            }
        }
    }

    #[test]
    fn no_data_stands_where_the_digits_do() {
        let font = font();
        let ink = |text: Text| {
            let style = text.style(&font);
            style.baseline_bounds(&text.text, text.pen(&style))
        };
        let word = ink(no_data(chrome::BLACK));
        let pair = |digit: u8| ink(digits(Some(11 * digit), DIGITS_PX, chrome::BLACK, MINUTES));
        let left = word.top_left.x;
        assert!(
            (0..10).any(|digit| pair(digit).top_left.x <= left),
            "{word:?}"
        );
        assert!(
            (0..10).any(|digit| pair(digit).top_left.x >= left),
            "{word:?}"
        );
        let digits = pair(8);
        let above = word.top_left.y - digits.top_left.y;
        let below = digits.bottom_right().unwrap().y - word.bottom_right().unwrap().y;
        assert!(above.abs_diff(below) <= 1, "{word:?} {digits:?}");
    }

    #[test]
    fn the_token_lines_stay_inside_the_glass() {
        let font = font();
        let widest = [
            (
                chrome::LIME,
                0,
                &[
                    ("WED", true),
                    (" ", false),
                    ("30 SEP 2026", false),
                    ("  [", false),
                    ("MANUAL", true),
                    ("]", false),
                ][..],
            ),
            (chrome::GRAY, 1, &[("ART -03:00", false)]),
            (
                chrome::GRAY,
                2,
                &[("// AMERICA/ARGENTINA/BUENOS_AIRES", false)],
            ),
        ]
        .map(|(color, row, runs)| Tokens::new(runs, LINE_SIZES[row], color, LINE_TOPS[row]));
        for tokens in widest {
            let bounds = tokens.bounds(&font);
            for corner in [
                bounds.top_left,
                bounds.bottom_right().unwrap(),
                Point::new(bounds.top_left.x, bounds.bottom_right().unwrap().y),
            ] {
                let d = corner - chrome::CENTER;
                assert!(
                    d.x * d.x + d.y * d.y < 228 * 228,
                    "{:?} at {bounds:?}",
                    tokens.text
                );
            }
        }
    }

    #[test]
    fn without_a_trusted_reading_for_the_zone_the_plate_holds_only_the_mode() {
        assert!(values(&view(true, true, "Europe/Dublin")).is_empty());
        let trusted = view(false, true, "Europe/Dublin");
        let moved = read(trusted, true, true, "Asia/Kolkata");
        assert!(values(&moved).is_empty());
    }

    #[test]
    fn the_scatter_damages_what_differs_between_two_levels() {
        let font = font();
        let mut list = List::default();
        let view = view(false, true, "Europe/Dublin");
        super::view(&view, None, Accents::FULL, &font, &mut list);
        list.damage(&font, &mut chrome::Dirty::new());
        let clear = list.clears();
        let moved: heapless::Vec<_, 8> = clear
            .iter()
            .map(|area| area.translate(Point::new(3, 37)))
            .collect();
        super::super::scatter::assert_changes_match(changes(), looks, &[&clear, &[], &moved]);
    }
}
