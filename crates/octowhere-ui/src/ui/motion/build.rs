//! The clock face building in, as the screen wakes onto it and as the start-up hands over to it:
//! upright bars grow out from the middle row, the outer ones first, and fill the panel; they snap
//! down into the band as the hours drop into place, the middle last; the big parts show as
//! outlines for one step and then as they are; and the small text fills in a cell at a time.
//! It never runs on a page change, nor over a fault.

use embedded_graphics::{
    Pixel,
    draw_target::DrawTarget,
    prelude::{OriginDimensions, Point, Size},
    primitives::Rectangle,
};

use crate::{
    board,
    chrome::{self, Color, CoverageTarget},
};

const WIDTH: i32 = board::LCD_WIDTH as i32;
const HEIGHT: i32 = board::LCD_HEIGHT as i32;
const MIDDLE: i32 = HEIGHT / 2;

/// The step the bars start to snap down on, the one that shows outlines, the one the big parts
/// show from, and the one the face is whole on.
pub const SNAP: u32 = 5;
pub const OUTLINE: u32 = 9;
pub const BIG: u32 = 10;
pub const WHOLE: u32 = 15;

/// The bars' first columns, and the ones after their last.
const BARS: [(i32, i32); 15] = [
    (8, 22),
    (30, 38),
    (46, 54),
    (70, 96),
    (104, 136),
    (152, 178),
    (186, 218),
    (226, 234),
    (262, 290),
    (298, 322),
    (330, 358),
    (368, 376),
    (386, 404),
    (412, 420),
    (434, 456),
];
/// How far a bar has grown from the middle row to the edge at each of its steps, and how far it
/// still stands past the band at each step of its fall, in hundredths. A bar at the panel's edge
/// starts to grow `LEAD` steps before one in the middle, and to fall `LAG` tenths of a step.
const GROWN: [i32; 4] = [2, 10, 42, 100];
const LEAD: i32 = 2;
const FALLEN: [i32; 4] = [100, 45, 12, 0];
const LAG: i32 = 22;
/// The hairlines ahead of a growing bar's ends: every so many columns, over these rows from it.
const HAIR_PITCH: usize = 6;
const HAIRS: core::ops::Range<i32> = 10..60;
/// The bars whose ends stand above the band too as they fall: those clear of the hours.
const CLEAR_OF_HOURS: (i32, i32) = (56, 364);
/// How much taller the hours are drawn at each step of the fall, in hundredths.
const TALL: [i32; 4] = [340, 190, 125, 100];
/// The small text's cells, a side.
const CELL: i32 = 8;

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rectangle {
    Rectangle::new(
        Point::new(left, top),
        Size::new((right - left).max(0) as u32, (bottom - top).max(0) as u32),
    )
}

/// How far a bar's middle is from the panel's, in hundredths of the way to its edge.
fn outward((left, right): (i32, i32)) -> i32 {
    ((left + right) / 2 - WIDTH / 2).abs() * 200 / WIDTH
}

/// The bars at `step`, before [`OUTLINE`]: growing, held, then falling into the rows of `band`.
pub fn draw_bars<D: DrawTarget<Color = Color>>(
    step: u32,
    band: &core::ops::Range<i32>,
    hair: Color,
    target: &mut D,
) -> Result<(), D::Error> {
    for bar in BARS {
        let ((left, right), out) = (bar, outward(bar));
        if step >= SNAP {
            // In tenths of a step.
            let along = (step - SNAP) as i32 * 10 + out * LAG / 100;
            let past = FALLEN[((along / 10) as usize).min(FALLEN.len() - 1)];
            let top = if right < CLEAR_OF_HOURS.0 || left > CLEAR_OF_HOURS.1 {
                band.start * (100 - past) / 100
            } else {
                band.start
            };
            let bottom = band.end + (HEIGHT - band.end) * past / 100;
            target.fill_solid(&rect(left, top, right, bottom), chrome::PURPLE)?;
            continue;
        }
        let at = (step as i32 + (out * LEAD + 50) / 100 - 1).clamp(0, GROWN.len() as i32 - 1);
        let half = if step + 1 == SNAP {
            MIDDLE
        } else {
            MIDDLE * GROWN[at as usize] / 100
        };
        for x in (left..right).step_by(HAIR_PITCH).filter(|_| half < MIDDLE) {
            let (above, below) = (MIDDLE - half, MIDDLE + half);
            let (near, far) = (HAIRS.start, HAIRS.end);
            target.fill_solid(&rect(x, above - far, x + 1, above - near), hair)?;
            target.fill_solid(&rect(x, below + near, x + 1, below + far), hair)?;
        }
        target.fill_solid(
            &rect(left, MIDDLE - half, right, MIDDLE + half),
            chrome::PURPLE,
        )?;
    }
    Ok(())
}

/// The outline step's band: its edges, and a line where each bar stood.
pub fn draw_outline<D: DrawTarget<Color = Color>>(
    band: &core::ops::Range<i32>,
    color: Color,
    target: &mut D,
) -> Result<(), D::Error> {
    for (left, right) in BARS {
        let x = (left + right) / 2;
        target.fill_solid(&rect(x, band.start, x + 1, band.end), color)?;
    }
    target.fill_solid(&rect(0, band.start, WIDTH, band.start + 2), color)?;
    target.fill_solid(&rect(0, band.end - 2, WIDTH, band.end), color)
}

/// Covers in `color` the cells of `area` that `step` has not filled in yet. Every cell keeps its
/// place in the order whatever the area.
pub fn cover<D: DrawTarget<Color = Color>>(
    step: u32,
    area: Rectangle,
    color: Color,
    target: &mut D,
) -> Result<(), D::Error> {
    let filled = step.saturating_sub(BIG) * 100 / (WHOLE - BIG);
    let Some(end) = area.bottom_right() else {
        return Ok(());
    };
    let (start, end) = (area.top_left, end + Point::new_equal(1));
    for row in start.y.div_euclid(CELL)..=(end.y - 1).div_euclid(CELL) {
        let mut from = None;
        let columns = start.x.div_euclid(CELL)..=(end.x - 1).div_euclid(CELL);
        let last = *columns.end();
        for column in columns.chain([last + 1]) {
            let covered = column <= last && order(column, row) >= filled;
            match (from, covered) {
                (None, true) => from = Some(column),
                (Some(first), false) => {
                    let run = rect(first * CELL, row * CELL, column * CELL, (row + 1) * CELL);
                    target.fill_solid(&run.intersection(&area), color)?;
                    from = None;
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Where a cell comes in the order they fill in, from 0 to 99.
fn order(column: i32, row: i32) -> u32 {
    let mut n = (column as u32).wrapping_mul(0x9e37_79b9) ^ (row as u32).wrapping_mul(0x85eb_ca6b);
    n ^= n >> 15;
    n = n.wrapping_mul(0x2c1b_3c6d);
    (n ^ (n >> 12)) % 100
}

/// A view of `parent` stretched upright about row `middle`: what is drawn on a row fills as many
/// of the parent's rows as it is stretched to.
pub struct Tall<'a, T> {
    parent: &'a mut T,
    middle: i32,
    /// In hundredths.
    scale: i32,
}

impl<'a, T> Tall<'a, T> {
    /// The hours' stretch at `step`, from [`SNAP`] to [`OUTLINE`].
    pub fn at(step: u32, middle: i32, parent: &'a mut T) -> Self {
        let index = (step.saturating_sub(SNAP) as usize).min(TALL.len() - 1);
        Self {
            parent,
            middle,
            scale: TALL[index],
        }
    }

    /// The parent's row that row `y` starts on.
    fn row(&self, y: i32) -> i32 {
        self.middle + ((y - self.middle) * self.scale).div_euclid(100)
    }

    fn area(&self, area: &Rectangle) -> Rectangle {
        let (top, bottom) = (area.top_left.y, area.top_left.y + area.size.height as i32);
        rect(
            area.top_left.x,
            self.row(top),
            area.top_left.x + area.size.width as i32,
            self.row(bottom),
        )
    }
}

impl<T: DrawTarget> OriginDimensions for Tall<'_, T> {
    fn size(&self) -> Size {
        self.parent.bounding_box().size
    }
}

impl<T: DrawTarget> DrawTarget for Tall<'_, T> {
    type Color = T::Color;
    type Error = T::Error;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        for Pixel(point, color) in pixels {
            self.fill_solid(&Rectangle::new(point, Size::new_equal(1)), color)?;
        }
        Ok(())
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Self::Color) -> Result<(), Self::Error> {
        let area = self.area(area);
        self.parent.fill_solid(&area, color)
    }
}

impl<T: CoverageTarget> CoverageTarget for Tall<'_, T> {
    fn visible(&self, area: &Rectangle) -> bool {
        self.parent.visible(&self.area(area))
    }

    fn blend_row(&mut self, x: i32, y: i32, coverage: &[u8], color: Self::Color) {
        for row in self.row(y)..self.row(y + 1) {
            self.parent.blend_row(x, row, coverage, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::FB;

    const BAND: core::ops::Range<i32> = 198..318;

    fn bars(step: u32) -> std::boxed::Box<FB> {
        let mut fb = FB::boxed();
        draw_bars(step, &BAND, chrome::LIME, &mut *fb).unwrap();
        fb
    }

    fn lit(fb: &FB, x: i32, y: i32) -> bool {
        fb.pixel(Point::new(x, y)) == Some(chrome::PURPLE)
    }

    #[test]
    fn the_outer_bars_grow_first_and_the_middle_falls_last() {
        // Just past what the third step's bars reach in the middle.
        assert!(lit(&bars(2), 10, 60) && !lit(&bars(2), 230, 60));
        for (left, right) in BARS {
            let x = (left + right) / 2;
            assert!(lit(&bars(SNAP - 1), x, 0) && lit(&bars(SNAP - 1), x, HEIGHT - 1));
            assert!(
                !lit(&bars(OUTLINE - 1), x, BAND.end) && lit(&bars(OUTLINE - 1), x, BAND.start)
            );
        }
        assert!(!lit(&bars(SNAP + 1), 10, 440) && lit(&bars(SNAP), 230, 440));
    }

    #[test]
    fn the_cells_fill_in_and_never_empty_again() {
        let covered = |step| {
            let mut fb = FB::boxed();
            cover(step, rect(3, 5, 463, 461), chrome::WHITE, &mut *fb).unwrap();
            fb
        };
        let count = |fb: &FB| {
            (0..HEIGHT)
                .flat_map(|y| (0..WIDTH).map(move |x| Point::new(x, y)))
                .filter(|&point| fb.pixel(point) == Some(chrome::WHITE))
                .count()
        };
        let steps: std::vec::Vec<_> = (BIG..=WHOLE).map(covered).collect();
        assert_eq!(count(&steps[0]), 460 * 456);
        assert_eq!(count(&steps[(WHOLE - BIG) as usize]), 0);
        for pair in steps.windows(2) {
            assert!(count(&pair[1]) < count(&pair[0]));
            for y in (0..HEIGHT).step_by(4) {
                for x in (0..WIDTH).step_by(4) {
                    let at = Point::new(x, y);
                    assert!(
                        pair[1].pixel(at) != Some(chrome::WHITE)
                            || pair[0].pixel(at) == Some(chrome::WHITE)
                    );
                }
            }
        }
    }

    #[test]
    fn a_tall_view_leaves_no_row_out() {
        let mut fb = FB::boxed();
        let mut tall = Tall::at(SNAP, 138, &mut *fb);
        for y in 85..188 {
            tall.blend_row(100, y, &[255], chrome::WHITE);
        }
        let (top, bottom) = (tall.row(85), tall.row(188));
        assert!(top < 0 && bottom > 300);
        assert!((0..bottom).all(|y| fb.pixel(Point::new(100, y)) == Some(chrome::WHITE)));
    }
}
