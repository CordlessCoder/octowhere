//! A notice arriving over the face: guide lines along its edges, then the box flickering between
//! solid and outline until it holds. And a screen opening from what was tapped, a notice or a row:
//! its colour takes the panel in three cuts before the screen shows, first inverted.

use embedded_graphics::{
    Pixel,
    draw_target::DrawTarget,
    prelude::{Dimensions, Point, RgbColor, Size},
    primitives::Rectangle,
};

use crate::{
    board,
    chrome::{self, Color, CoverageTarget},
    ui::group::layout::List,
};

const WIDTH: i32 = board::LCD_WIDTH as i32;
const HEIGHT: i32 = board::LCD_HEIGHT as i32;

/// The step a notice shows as it is from.
pub const ARRIVED: u32 = 10;
/// How far outside the box each outline of the two outline steps stands.
const ECHOES: [i32; 4] = [0, 7, 14, 21];

/// Turns `list`, which draws a notice in `area`, into `step` of its arrival in `color`.
pub fn arrive(list: &mut List, area: Rectangle, color: Color, step: u32) {
    let echoes = match step {
        0 => {
            list.truncate(0);
            for line in guides(area) {
                list.fill(line, color);
            }
            return;
        }
        2 => &ECHOES[..],
        9 => &ECHOES[..2],
        ARRIVED.. => return,
        _ => {
            list.knock_out(color);
            return;
        }
    };
    list.truncate(0);
    list.fill(area, chrome::BLACK);
    for &echo in echoes {
        for side in sides(area.offset(echo)) {
            list.fill(side, color);
        }
    }
}

/// Lines across the whole panel along the edges of `area`.
fn guides(area: Rectangle) -> [Rectangle; 4] {
    let (left, top) = (area.top_left.x, area.top_left.y);
    let (right, bottom) = (
        left + area.size.width as i32 - 1,
        top + area.size.height as i32 - 1,
    );
    let across = |y| Rectangle::new(Point::new(0, y), Size::new(WIDTH as u32, 1));
    let down = |x| Rectangle::new(Point::new(x, 0), Size::new(1, HEIGHT as u32));
    [across(top), across(bottom), down(left), down(right)]
}

/// The four sides of `area`.
fn sides(area: Rectangle) -> [Rectangle; 4] {
    let (x, y) = (area.top_left.x, area.top_left.y);
    let Size { width, height } = area.size;
    [
        Rectangle::new(Point::new(x, y), Size::new(width, 1)),
        Rectangle::new(Point::new(x, y + height as i32 - 1), Size::new(width, 1)),
        Rectangle::new(Point::new(x, y), Size::new(1, height)),
        Rectangle::new(Point::new(x + width as i32 - 1, y), Size::new(1, height)),
    ]
}

/// The step a slab that lands is in its screen from.
pub const LANDED: u32 = 4;

/// Draws `step` of a slab landing in `area`, before [`LANDED`]: guide lines, a bar from edge to
/// edge, its outlines, and it alone.
pub fn land<D: DrawTarget<Color = Color>>(
    step: u32,
    area: Rectangle,
    color: Color,
    target: &mut D,
) -> Result<(), D::Error> {
    let bar = Rectangle::new(
        Point::new(0, area.top_left.y),
        Size::new(WIDTH as u32, area.size.height),
    );
    let fill = |target: &mut D, areas: &[Rectangle]| {
        areas
            .iter()
            .try_for_each(|area| target.fill_solid(area, color))
    };
    match step {
        0 => fill(target, &guides(area)),
        1 => fill(target, &[bar]),
        2 => ECHOES
            .iter()
            .try_for_each(|&echo| fill(target, &sides(area.offset(echo)))),
        _ => fill(target, &[area]),
    }
}

/// The step of the arrival that shows `step` cuts after the notice has had its time, while one
/// does: its outline, the wider ones, and the guide lines.
#[must_use]
pub fn leaves(step: u32) -> Option<u32> {
    [9, 2, 0].get(step as usize).copied()
}

/// The step of an opening that its colour covers the panel on, the one that shows the drawer
/// inverted, and the one it shows as it is on.
pub const COVERED: u32 = 3;
pub const INVERTED: u32 = 4;
pub const OPENED: u32 = 5;

/// How many steps a row flickers for as the screen it opened gives way to it.
pub const BACK: u32 = 4;

/// Whether the row is solid at `step`: twice, the first for longer.
#[must_use]
pub fn flickers(step: u32) -> bool {
    matches!(step, 0 | 1 | 3)
}

/// What an opening's colour covers at `step`, before [`COVERED`]: nothing, a band about what was
/// tapped in `area`, then most of the panel.
#[must_use]
pub fn flood(step: u32, area: Rectangle) -> Option<Rectangle> {
    let (above, below) = (area.top_left.y, area.top_left.y + area.size.height as i32);
    let (top, bottom) = match step {
        0 => return None,
        1 => (above - 40, below + 20),
        2 => (above * 2 / 5, (below + 120).min(HEIGHT)),
        _ => (0, HEIGHT),
    };
    Some(Rectangle::new(
        Point::new(0, top),
        Size::new(WIDTH as u32, (bottom - top) as u32),
    ))
}

/// A view of `parent` with what is lit drawn black, and what is black or faint in `ground`.
pub struct Inverted<'a, T> {
    parent: &'a mut T,
    ground: Color,
}

impl<'a, T> Inverted<'a, T> {
    pub fn new(parent: &'a mut T, ground: Color) -> Self {
        Self { parent, ground }
    }

    fn turned(&self, color: Color) -> Color {
        // Half of each channel's most: the scatters and the rules are fainter.
        let lit = color.r() > Color::MAX_R / 2
            || color.g() > Color::MAX_G / 2
            || color.b() > Color::MAX_B / 2;
        if lit { chrome::BLACK } else { self.ground }
    }
}

impl<T: DrawTarget> Dimensions for Inverted<'_, T> {
    fn bounding_box(&self) -> Rectangle {
        self.parent.bounding_box()
    }
}

impl<T: DrawTarget<Color = Color>> DrawTarget for Inverted<'_, T> {
    type Color = Color;
    type Error = T::Error;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Color>>,
    {
        for Pixel(point, color) in pixels {
            self.fill_solid(&Rectangle::new(point, Size::new_equal(1)), color)?;
        }
        Ok(())
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Color) -> Result<(), Self::Error> {
        let color = self.turned(color);
        self.parent.fill_solid(area, color)
    }
}

impl<T: CoverageTarget<Color = Color>> CoverageTarget for Inverted<'_, T> {
    fn visible(&self, area: &Rectangle) -> bool {
        self.parent.visible(area)
    }

    fn blend_row(&mut self, x: i32, y: i32, coverage: &[u8], color: Color) {
        let color = self.turned(color);
        self.parent.blend_row(x, y, coverage, color);
    }
}
