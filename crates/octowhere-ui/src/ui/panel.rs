//! The S1 settings panel: four indexed rows on each of two sideways-scrolling pages.

use core::fmt::Write as _;

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};
use heapless::String;

use super::{
    clock_screen,
    icon::{self, Glyph, Tile},
    scatter::{Changes, Field, Law, Look, Scatter, Tones},
    screens::PeripheralState,
    text::{self, style},
};
use crate::chrome::{
    self, Color, CoverageTarget, DISPLAY, FontdueRenderer, MONO, MONO_BOLD, MONO_HEAVY,
    OnBackground, Window,
};

/// Distance between the two complete pages, of which one shows at a time.
pub const PAGE_WIDTH: i32 = 466;
pub const MAX_SCROLL: i32 = PAGE_WIDTH;
/// Each row's top rule, then the rule under the last.
const RULE_TOP: [i32; 5] = [83, 160, 227, 294, 370];
const RULE_LEFT: [i32; 4] = [83, 57, 57, 83];
const RULE_RIGHT: [i32; 4] = [383, 409, 409, 383];
const CENTER: Point = Point::new(233, 233);
const TITLE: &str = "SETTINGS";
const TITLE_TOP: i32 = 29;
const MARKERS_TOP: i32 = 387;
const MARKER: i32 = 8;
const MARKERS_LEFT: i32 = 221;
const MARKER_PITCH: i32 = 16;
pub const HINT: &str = "DRAG UP TO CLOSE";
const HINT_TOP: i32 = 406;
/// The S1 prototype's halftone (`settings_study.py`): an 8 px grid inside radius 219, dense in
/// two lobes beside the rows and sparse elsewhere, and none over the title or the hint. The
/// density eases out of the lobes, and the panel's rows lie over it (owner, 2026-10-04). Its
/// marks' purples brighten with the density.
const SCATTER: Scatter = Scatter {
    origin: Point::new(24, 24),
    gap: None,
    color: chrome::PURPLE,
    tones: Some(Tones {
        colors: &chrome::HALFTONE,
        dense: LOBE,
    }),
    fields: &[Field {
        center: Point::new(236, 236),
        radius: 219.0,
        seed: 0x53_31_4c,
        law: Law::Lobes {
            lobes: &[
                Rectangle::new(Point::new(0, 91), Size::new(80, 127)),
                Rectangle::new(Point::new(387, 245), Size::new(79, 125)),
            ],
            quiet: 0.09,
            peak: LOBE,
            reach: 56.0,
        },
    }],
};
/// The lobes' chance, at which marks take the brighter purples.
const LOBE: f32 = 0.43;
const SCATTER_LOOK: Look = Look {
    facing: 0.0,
    density: 1.0,
};
/// A mark is left out when it meets the title or the hint.
const PANEL_CLEAR: [Rectangle; 2] = [
    Rectangle::new(Point::new(109, 0), Size::new(254, 83)),
    Rectangle::new(Point::new(118, 376), Size::new(236, 90)),
];
/// The screens the panel opens keep the rows' block clear too.
const SCREEN_CLEAR: [Rectangle; 3] = [
    PANEL_CLEAR[0],
    PANEL_CLEAR[1],
    Rectangle::new(Point::new(85, 88), Size::new(302, 283)),
];

pub const ZONE: Glyph = [0b11011, 0b10001, 0b00100, 0b10001, 0b11011];
pub const BRIGHTNESS: Glyph = [0b00001, 0b00011, 0b00111, 0b01111, 0b11111];
pub const TIMEOUT: Glyph = [0b11111, 0b01110, 0b00100, 0b01110, 0b11111];
pub const ALWAYS_ON: Glyph = [0b00000, 0b01110, 0b11011, 0b01110, 0b00000];
const CALIBRATING: Glyph = [0b01110, 0b10001, 0b10000, 0b10001, 0b01110];
pub const DEVICE: Glyph = [0b00100, 0b00000, 0b01100, 0b00100, 0b01110];

/// The cells, in reading order across the two pages.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum Cell {
    Zone,
    Brightness,
    Timeout,
    AlwaysOn,
    Compass,
    Group,
    Name,
    Device,
}

impl Cell {
    pub const ALL: [Self; 8] = [
        Self::Zone,
        Self::Brightness,
        Self::Timeout,
        Self::AlwaysOn,
        Self::Compass,
        Self::Group,
        Self::Name,
        Self::Device,
    ];

    #[must_use]
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&cell| cell == self).unwrap_or(0)
    }

    #[must_use]
    pub fn page(self) -> i32 {
        self.index() as i32 / 4
    }

    fn name(self) -> &'static str {
        match self {
            Self::Zone => "ZONE",
            Self::Brightness => "BRIGHTNESS",
            Self::Timeout => "TIMEOUT",
            Self::AlwaysOn => "ALWAYS ON",
            Self::Compass => "COMPASS",
            Self::Group => "GROUP",
            Self::Name => "NAME",
            Self::Device => "DEVICE",
        }
    }

    /// The row's tap region on its page.
    #[must_use]
    pub fn bounds(self, scroll: i32) -> Rectangle {
        let row = self.index() % 4;
        Rectangle::with_corners(
            Point::new(
                page_left(self.page(), scroll) + RULE_LEFT[row],
                RULE_TOP[row],
            ),
            Point::new(
                page_left(self.page(), scroll) + RULE_RIGHT[row],
                if row == 3 {
                    RULE_TOP[4]
                } else {
                    RULE_TOP[row + 1] - 1
                },
            ),
        )
    }
}

/// The page's horizontal origin.
#[must_use]
pub fn page_left(page: i32, scroll: i32) -> i32 {
    PAGE_WIDTH * page - scroll
}

/// Whether the page is settled and all four rows are touchable.
#[must_use]
pub fn in_view(page: i32, scroll: i32) -> bool {
    page_left(page, scroll) == 0
}

/// The cell under `point`, if any.
#[must_use]
pub fn cell_at(point: Point, scroll: i32) -> Option<Cell> {
    Cell::ALL
        .into_iter()
        .find(|cell| cell.bounds(scroll).contains(point))
}

/// What a cell shows from the readings.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Content {
    glyph: &'static Glyph,
    icon: Color,
    value: String<16>,
    value_color: Color,
    tag: Option<&'static str>,
}

/// A brightness level as a percentage of full, rounded.
#[must_use]
pub fn percent(level: u8) -> u8 {
    ((u16::from(level) * 100 + 127) / 255) as u8
}

fn content(cell: Cell, peripherals: &PeripheralState) -> Content {
    let mut value = String::new();
    let (glyph, mut icon, mut value_color, mut tag) = (&ZONE, chrome::WHITE, chrome::WHITE, None);
    let glyph = match cell {
        Cell::Zone => {
            let view = &peripherals.clock;
            tag = Some(match view.zone().mode {
                super::clock::ZoneMode::Automatic => "AUTO",
                super::clock::ZoneMode::Manual => "MANUAL",
            });
            match clock_screen::abbreviation(view) {
                Some(abbreviation) => _ = value.push_str(abbreviation),
                None if view.zone().zone.is_none() => {
                    _ = value.push_str("NO ZONE");
                    value_color = chrome::GRAY;
                }
                None => {
                    _ = value.push_str("--");
                    value_color = chrome::GRAY;
                }
            }
            glyph
        }
        Cell::Brightness => {
            _ = write!(value, "{}%", percent(peripherals.brightness));
            &BRIGHTNESS
        }
        Cell::Timeout => {
            _ = value.push_str(peripherals.timeout.label());
            &TIMEOUT
        }
        Cell::AlwaysOn => {
            if peripherals.always_on.is_on() {
                tag = Some("ON");
            } else {
                value_color = chrome::GRAY;
            }
            _ = value.push_str(&super::second::choice_label(peripherals.always_on));
            &ALWAYS_ON
        }
        Cell::Compass => {
            let compass = &peripherals.compass;
            if compass.live {
                let percent = compass.calibration_percent.min(100);
                _ = write!(value, "CAL {percent}%");
                if percent < 100 {
                    (icon, value_color) = (chrome::ORANGE, chrome::ORANGE);
                }
                &CALIBRATING
            } else {
                _ = value.push_str("NO DATA");
                (icon, value_color) = (chrome::RED, chrome::RED);
                &icon::NO_DATA
            }
        }
        Cell::Group => {
            match peripherals.members {
                Some(count) => _ = write!(value, "{count:02} MEMBERS"),
                None => {
                    _ = value.push_str("NO GROUP");
                    (icon, value_color) = (chrome::GRAY, chrome::GRAY);
                }
            }
            &super::group::GROUP
        }
        Cell::Name => {
            _ = value.push_str(peripherals.name.as_str());
            (icon, value_color) = (chrome::VIOLET, chrome::VIOLET);
            &super::group::NAME
        }
        Cell::Device => {
            _ = value.push_str(peripherals.firmware);
            &DEVICE
        }
    };
    Content {
        glyph,
        icon,
        value,
        value_color,
        tag,
    }
}

fn index_style(font: &FontdueRenderer<'static, Color>) -> FontdueRenderer<'static, Color> {
    style(font, chrome::GRAY, 12, MONO)
}

fn name_style(font: &FontdueRenderer<'static, Color>) -> FontdueRenderer<'static, Color> {
    style(font, chrome::WHITE, 20, MONO_HEAVY)
}

fn value_style(
    font: &FontdueRenderer<'static, Color>,
    color: Color,
) -> FontdueRenderer<'static, Color> {
    style(font, color, 20, MONO_BOLD)
}

fn title_style(font: &FontdueRenderer<'static, Color>) -> FontdueRenderer<'static, Color> {
    style(font, chrome::WHITE, 27, DISPLAY)
}

pub fn hint_style(font: &FontdueRenderer<'static, Color>) -> FontdueRenderer<'static, Color> {
    style(font, chrome::GRAY, 12, MONO)
}

fn title_pen(font: &FontdueRenderer<'static, Color>) -> Point {
    let style = title_style(font);
    Point::new(
        text::pen_x_for_ink_centre(&style, TITLE, CENTER.x as f32),
        text::baseline_for_ink_top(&style, TITLE, TITLE_TOP),
    )
}

pub fn hint_pen(font: &FontdueRenderer<'static, Color>) -> Point {
    let style = hint_style(font);
    Point::new(
        text::pen_x_for_ink_centre(&style, HINT, CENTER.x as f32),
        text::baseline_for_ink_top(&style, HINT, HINT_TOP),
    )
}

fn marker(index: i32) -> Rectangle {
    Rectangle::new(
        Point::new(MARKERS_LEFT + index * MARKER_PITCH, MARKERS_TOP),
        Size::new_equal(MARKER as u32),
    )
}

fn icon_tile(cell: Cell, scroll: i32) -> Tile {
    let row = cell.index() % 4;
    Tile {
        corner: Point::new(
            page_left(cell.page(), scroll) + RULE_RIGHT[row] - 47,
            RULE_TOP[row] + 13,
        ),
        module: 7,
        padding: 4,
    }
}

fn draw_cell<D: CoverageTarget<Color = Color>>(
    cell: Cell,
    peripherals: &PeripheralState,
    scroll: i32,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    let bounds = cell.bounds(scroll);
    if !target.visible(&bounds) {
        return Ok(());
    }
    let i = cell.index();
    let row = i % 4;
    let x = page_left(cell.page(), scroll) + RULE_LEFT[row];
    let top = RULE_TOP[row];
    let content = content(cell, peripherals);
    icon_tile(cell, scroll).draw(content.glyph, content.icon, 5, target)?;
    let mut index = String::<2>::new();
    _ = write!(index, "{:02}", i + 1);
    let style = index_style(font);
    let pen = Point::new(x + 13, text::baseline_for_ink_top(&style, &index, top + 10));
    style.draw_on_baseline(&index, pen, &mut *target)?;
    let style = name_style(font);
    let name = cell.name();
    let pen = Point::new(x + 45, text::baseline_for_ink_top(&style, name, top + 9));
    style.draw_on_baseline(name, pen, &mut *target)?;
    let mut value = String::<24>::new();
    if let Some(tag) = content.tag {
        _ = write!(value, "{tag}  ");
    }
    _ = value.push_str(&content.value);
    let style = value_style(font, content.value_color);
    let pen = Point::new(x + 45, text::baseline_for_ink_top(&style, &value, top + 38));
    style.draw_on_baseline(&value, pen, &mut *target)?;
    let marker = Rectangle::new(Point::new(x, top + 12), Size::new(3, 16));
    target.fill_solid(
        &marker,
        if cell == Cell::Compass && content.icon == chrome::ORANGE {
            chrome::ORANGE
        } else {
            chrome::shade(chrome::BLUE, 30)
        },
    )
}

/// The rules. Each spans the wider of the rows it lies between (owner, 2026-10-03).
fn draw_rules<D: CoverageTarget<Color = Color>>(
    scroll: i32,
    target: &mut D,
) -> Result<(), D::Error> {
    for page in 0..=1 {
        let shift = page_left(page, scroll);
        for (rule, top) in RULE_TOP.into_iter().enumerate() {
            let (above, below) = (rule.saturating_sub(1), rule.min(3));
            let start = shift + RULE_LEFT[above].min(RULE_LEFT[below]);
            let end = shift + RULE_RIGHT[above].max(RULE_RIGHT[below]);
            target.fill_solid(
                &Rectangle::new(Point::new(start, top), Size::new((end - start) as u32, 1)),
                chrome::shade(chrome::GRAY, 145),
            )?;
        }
    }
    Ok(())
}

/// The scatter's looks at its `breath`, 255 at full.
fn breathing_looks(breath: u8) -> [Look; 1] {
    [Look {
        density: SCATTER_LOOK.density * f32::from(breath) / 255.0,
        ..SCATTER_LOOK
    }]
}

/// The scatter the screens the panel opens draw, clear of their middle.
pub fn draw_scatter<D: CoverageTarget<Color = Color>>(target: &mut D) -> Result<(), D::Error> {
    SCATTER.draw_clear_of(&breathing_looks(u8::MAX), &SCREEN_CLEAR, target)
}

/// The scatter breathing at `breath`, clear of `clear`, as the 2026-10-04 screens draw it
/// behind their text.
pub fn draw_breathing_scatter<D: CoverageTarget<Color = Color>>(
    breath: u8,
    clear: &[Rectangle],
    target: &mut D,
) -> Result<(), D::Error> {
    SCATTER.draw_clear_of(&breathing_looks(breath), clear, target)
}

/// Where the scatter's marks change with its breath.
fn changes() -> &'static Changes {
    static KEPT: embassy_sync::once_lock::OnceLock<Changes> =
        embassy_sync::once_lock::OnceLock::new();
    Changes::kept(&KEPT, &SCATTER, breathing_looks)
}

/// Marks the breathing scatter's marks that differ between two breaths and clearings.
pub fn breathing_scatter_damage(
    before: (u8, &[Rectangle]),
    after: (u8, &[Rectangle]),
    damage: &mut chrome::Dirty,
) {
    changes().damage(before, after, damage);
}

/// Marks the panel's marks that differ between two breaths.
pub fn scatter_damage(before: u8, after: u8, damage: &mut chrome::Dirty) {
    breathing_scatter_damage((before, &PANEL_CLEAR), (after, &PANEL_CLEAR), damage);
}

pub fn draw<D: CoverageTarget<Color = Color>>(
    peripherals: &PeripheralState,
    scroll: i32,
    breath: u8,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    draw_breathing_scatter(breath, &PANEL_CLEAR, target)?;
    {
        let rows = &mut Window::new(
            &mut *target,
            Point::zero(),
            Rectangle::new(Point::new(0, 83), Size::new(466, 288)),
        );
        draw_rules(scroll, rows)?;
        for cell in Cell::ALL {
            draw_cell(cell, peripherals, scroll, font, rows)?;
        }
    }
    let field = &mut OnBackground::new(&mut *target, chrome::BLACK);
    title_style(font).draw_on_baseline(TITLE, title_pen(font), field)?;
    let page = ((scroll + PAGE_WIDTH / 2) / PAGE_WIDTH).clamp(0, 1);
    let subtitle = if page == 0 {
        "DISPLAY / 01"
    } else {
        "DEVICE / 02"
    };
    let style = hint_style(font);
    let pen = Point::new(
        text::pen_x_for_ink_centre(&style, subtitle, CENTER.x as f32),
        text::baseline_for_ink_top(&style, subtitle, 64),
    );
    style.draw_on_baseline(
        subtitle,
        pen,
        &mut OnBackground::new(&mut *target, chrome::BLACK),
    )?;
    for index in 0..2 {
        let square = marker(index);
        if page == index {
            target.fill_solid(&square, chrome::WHITE)?;
        } else {
            target.fill_solid(&square, chrome::GRAY)?;
            target.fill_solid(&square.offset(-2), chrome::BLACK)?;
        }
    }
    let field = &mut OnBackground::new(&mut *target, chrome::BLACK);
    hint_style(font).draw_on_baseline(HINT, hint_pen(font), field)
}

/// What a cell covers, for damage: its inside, which holds everything it draws.
#[must_use]
pub fn cell_damage(cell: Cell, scroll: i32) -> Rectangle {
    cell.bounds(scroll)
}

/// Whether a cell's contents differ between two readings.
#[must_use]
pub fn cell_changed(cell: Cell, before: &PeripheralState, after: &PeripheralState) -> bool {
    content(cell, before) != content(cell, after)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_complete_page_is_active_at_each_end() {
        assert!(in_view(0, 0));
        assert!(!in_view(1, 0));
        assert!(!in_view(0, MAX_SCROLL));
        assert!(in_view(1, MAX_SCROLL));
    }

    #[test]
    fn each_page_has_four_rows() {
        assert_eq!(Cell::Zone.page(), 0);
        assert_eq!(Cell::AlwaysOn.page(), 0);
        assert_eq!(Cell::Compass.page(), 1);
        assert_eq!(Cell::Device.page(), 1);
    }

    #[test]
    fn cells_are_hit_between_their_rules() {
        assert_eq!(cell_at(Point::new(150, 115), 0), Some(Cell::Zone));
        assert_eq!(cell_at(Point::new(150, 190), 0), Some(Cell::Brightness));
        assert_eq!(cell_at(Point::new(300, 260), 0), Some(Cell::Timeout));
        assert_eq!(cell_at(Point::new(300, 330), 0), Some(Cell::AlwaysOn));
        assert_eq!(
            cell_at(Point::new(300, 115), MAX_SCROLL),
            Some(Cell::Compass)
        );
        assert_eq!(cell_at(Point::new(300, 260), MAX_SCROLL), Some(Cell::Name));
        assert_eq!(cell_at(Point::new(420, 100), 0), None);
        assert_eq!(cell_at(Point::new(150, 30), 0), None);
    }

    #[test]
    fn a_level_shows_as_a_rounded_percentage() {
        assert_eq!([120, 26, 255, 128].map(percent), [47, 10, 100, 50]);
    }

    #[test]
    fn the_scatter_damages_what_differs_between_two_breaths() {
        // Lines of text as a list lays them out, before and after it scrolls a little.
        let lines = |scroll: i32| -> [Rectangle; 9] {
            core::array::from_fn(|line| {
                let top = 60 + 41 * line as i32 - scroll;
                Rectangle::new(Point::new(70 + 9 * line as i32, top), Size::new(320, 19))
            })
        };
        let clears: [&[Rectangle]; 4] = [&PANEL_CLEAR, &lines(0), &lines(5), &lines(23)];
        super::super::scatter::assert_changes_match(changes(), breathing_looks, &clears);
    }
}
