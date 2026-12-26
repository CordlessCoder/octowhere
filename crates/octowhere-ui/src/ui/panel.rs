//! The S1 settings panel: four indexed rows on each of its two pages.

use core::fmt::Write as _;

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};
use heapless::String;

use super::{
    backdrop::Backdrop,
    clock_screen,
    group::{
        layout::{Align, Face, List, Text, format, rect},
        view::MeshView,
    },
    icon::{self, Glyph, Tile},
    screens::PeripheralState,
};
use crate::chrome::{self, CENTER, Color};

/// Each row's top rule, then the rule under the last.
const RULE_TOP: [i32; 5] = [83, 160, 227, 294, 370];
const RULE_LEFT: [i32; 4] = [83, 57, 57, 83];
const RULE_RIGHT: [i32; 4] = [383, 409, 409, 383];
const MARKERS_TOP: i32 = 387;
const MARKER: i32 = 8;
const MARKERS_LEFT: i32 = 221;
const MARKER_PITCH: i32 = 16;
/// How far in from the panel's sides the backdrop may reach, clear of the widest rows.
const BACKDROP_REACH: u8 = 55;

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

fn content(cell: Cell, peripherals: &PeripheralState, mesh: &MeshView) -> Content {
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
            match &mesh.group {
                Some(group) => _ = write!(value, "{:02} MEMBERS", group.count()),
                None => {
                    _ = value.push_str("NO GROUP");
                    (icon, value_color) = (chrome::GRAY, chrome::GRAY);
                }
            }
            &super::group::GROUP
        }
        Cell::Name => {
            _ = value.push_str(mesh.name.as_str());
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

/// Builds a page of the panel into `list`.
pub fn view(peripherals: &PeripheralState, mesh: &MeshView, page: usize, list: &mut List) {
    list.set_backdrop(Backdrop::Barcode(BACKDROP_REACH));
    // Each rule spans the wider of the rows it lies between (owner, 2026-10-03).
    for (rule, top) in RULE_TOP.into_iter().enumerate() {
        let (above, below) = (rule.saturating_sub(1), rule.min(3));
        let start = RULE_LEFT[above].min(RULE_LEFT[below]);
        let end = RULE_RIGHT[above].max(RULE_RIGHT[below]);
        list.fill(
            rect(start, top, end, top + 1),
            chrome::shade(chrome::GRAY, 145),
        );
    }
    for cell in cells(page) {
        view_cell(cell, peripherals, mesh, list);
    }
    let subtitle = if page == 0 {
        "DISPLAY / 01"
    } else {
        "DEVICE / 02"
    };
    list.centred("SETTINGS", CENTER.x, 29, Face::Title, 27, chrome::WHITE);
    for (line, top) in [(subtitle, 64), ("DRAG UP TO CLOSE", 406)] {
        list.centred(line, CENTER.x, top, Face::Mono, 12, chrome::GRAY);
    }
    for index in 0..2 {
        let marker = Rectangle::new(
            Point::new(MARKERS_LEFT + index as i32 * MARKER_PITCH, MARKERS_TOP),
            Size::new_equal(MARKER as u32),
        );
        if page == index {
            list.fill(marker, chrome::WHITE);
        } else {
            list.framed(marker, 2, chrome::GRAY);
        }
    }
}

fn view_cell(cell: Cell, peripherals: &PeripheralState, mesh: &MeshView, list: &mut List) {
    let content = content(cell, peripherals, mesh);
    let row = cell.index() % 4;
    let (x, top) = (RULE_LEFT[row], RULE_TOP[row]);
    let tile = Tile {
        corner: Point::new(RULE_RIGHT[row] - 47, top + 13),
        module: 7,
        padding: 4,
    };
    list.tile(tile, content.glyph, content.icon, 5);
    let mut text = |text: &str, x, top, face, size, color| {
        let text = Text::new(text, face, size, color).at(x, top);
        list.text(text.align(Align::Pen));
    };
    let index = format(format_args!("{:02}", cell.index() + 1));
    text(&index, x + 13, top + 10, Face::Mono, 12, chrome::GRAY);
    text(cell.name(), x + 45, top + 9, Face::Heavy, 20, chrome::WHITE);
    let value = match content.tag {
        Some(tag) => format(format_args!("{tag}  {}", content.value)),
        None => format(format_args!("{}", content.value)),
    };
    text(
        &value,
        x + 45,
        top + 38,
        Face::Bold,
        20,
        content.value_color,
    );
    let marker = if cell == Cell::Compass && content.icon == chrome::ORANGE {
        chrome::ORANGE
    } else {
        chrome::shade(chrome::BLUE, 30)
    };
    list.fill(rect(x, top + 12, x + 3, top + 28), marker);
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
