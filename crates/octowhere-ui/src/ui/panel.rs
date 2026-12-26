//! The S1 settings panel: four indexed rows on each of its two pages.

use core::fmt::Write as _;

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};
use heapless::String;

use super::{
    backdrop, clock_screen,
    icon::{self, Glyph, Tile},
    screens::PeripheralState,
    text::{self, style},
};
use crate::chrome::{
    self, Color, CoverageTarget, DISPLAY, FontdueRenderer, MONO, MONO_BOLD, MONO_HEAVY,
    OnBackground, Window,
};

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
/// How far in from the panel's sides the backdrop may reach, clear of the widest rows.
const BACKDROP_REACH: i32 = 55;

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
    pub fn page(self) -> usize {
        self.index() / 4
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

    /// The row's tap region on its page, which holds everything it draws.
    #[must_use]
    pub fn bounds(self) -> Rectangle {
        let row = self.index() % 4;
        Rectangle::with_corners(
            Point::new(RULE_LEFT[row], RULE_TOP[row]),
            Point::new(
                RULE_RIGHT[row],
                if row == 3 {
                    RULE_TOP[4]
                } else {
                    RULE_TOP[row + 1] - 1
                },
            ),
        )
    }
}

/// The cells of `page`.
pub fn cells(page: usize) -> impl Iterator<Item = Cell> {
    Cell::ALL
        .into_iter()
        .filter(move |cell| cell.page() == page)
}

/// The cell of `page` under `point`, if any.
#[must_use]
pub fn cell_at(point: Point, page: usize) -> Option<Cell> {
    cells(page).find(|cell| cell.bounds().contains(point))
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

fn marker(page: usize) -> Rectangle {
    Rectangle::new(
        Point::new(MARKERS_LEFT + page as i32 * MARKER_PITCH, MARKERS_TOP),
        Size::new_equal(MARKER as u32),
    )
}

fn icon_tile(cell: Cell) -> Tile {
    let row = cell.index() % 4;
    Tile {
        corner: Point::new(RULE_RIGHT[row] - 47, RULE_TOP[row] + 13),
        module: 7,
        padding: 4,
    }
}

fn draw_cell<D: CoverageTarget<Color = Color>>(
    cell: Cell,
    peripherals: &PeripheralState,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    if !target.visible(&cell.bounds()) {
        return Ok(());
    }
    let i = cell.index();
    let row = i % 4;
    let x = RULE_LEFT[row];
    let top = RULE_TOP[row];
    let content = content(cell, peripherals);
    icon_tile(cell).draw(content.glyph, content.icon, 5, target)?;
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
fn draw_rules<D: CoverageTarget<Color = Color>>(target: &mut D) -> Result<(), D::Error> {
    for (rule, top) in RULE_TOP.into_iter().enumerate() {
        let (above, below) = (rule.saturating_sub(1), rule.min(3));
        let start = RULE_LEFT[above].min(RULE_LEFT[below]);
        let end = RULE_RIGHT[above].max(RULE_RIGHT[below]);
        target.fill_solid(
            &Rectangle::new(Point::new(start, top), Size::new((end - start) as u32, 1)),
            chrome::shade(chrome::GRAY, 145),
        )?;
    }
    Ok(())
}

pub fn draw<D: CoverageTarget<Color = Color>>(
    peripherals: &PeripheralState,
    page: usize,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    backdrop::draw_barcode(BACKDROP_REACH, target)?;
    {
        let rows = &mut Window::new(
            &mut *target,
            Point::zero(),
            Rectangle::new(Point::new(0, 83), Size::new(466, 288)),
        );
        draw_rules(rows)?;
        for cell in cells(page) {
            draw_cell(cell, peripherals, font, rows)?;
        }
    }
    let field = &mut OnBackground::new(&mut *target, chrome::BLACK);
    title_style(font).draw_on_baseline(TITLE, title_pen(font), field)?;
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

/// Whether a cell's contents differ between two readings.
#[must_use]
pub fn cell_changed(cell: Cell, before: &PeripheralState, after: &PeripheralState) -> bool {
    content(cell, before) != content(cell, after)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(cell_at(Point::new(300, 115), 1), Some(Cell::Compass));
        assert_eq!(cell_at(Point::new(300, 260), 1), Some(Cell::Name));
        assert_eq!(cell_at(Point::new(420, 100), 0), None);
        assert_eq!(cell_at(Point::new(150, 30), 0), None);
    }

    #[test]
    fn a_level_shows_as_a_rounded_percentage() {
        assert_eq!([120, 26, 255, 128].map(percent), [47, 10, 100, 50]);
    }
}
