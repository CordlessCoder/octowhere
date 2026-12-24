//! A pairing done: the tick on a field of its colour, hatched and then solid; the two swapped;
//! the tick grown, and swapped back; black; and then the result, its heading flickering between
//! outline and solid before the rest of the screen shows. Only a pairing that is stored on both
//! devices has it.

use embedded_graphics::{
    draw_target::DrawTarget,
    prelude::{Point, Size},
    primitives::Rectangle,
};

use crate::{
    board,
    chrome::{self, Color},
    ui::{icon::Glyph, screens},
};

/// The steps each picture shows from. A picture holds until the next one's.
const SOLID: u32 = 3;
const SWAPPED: u32 = 9;
const GROWN: u32 = 13;
const BACK: u32 = 17;
const BLACK: u32 = 18;
/// The result shows from here, its heading alone at first, the rest from `REST`, and as it is
/// from `DONE`.
pub const RESULT: u32 = 20;
const REST: u32 = 24;
pub const DONE: u32 = 25;

/// The tick's modules, before and after it grows.
const MODULE: i32 = 36;
const GROWN_MODULE: i32 = 62;
/// A hatched module keeps two columns of every four.
const HATCH: usize = 4;

/// Draws `step` of the tick, before [`RESULT`].
pub fn draw<D: DrawTarget<Color = Color>>(
    step: u32,
    glyph: &Glyph,
    target: &mut D,
) -> Result<(), D::Error> {
    let (field, ink) = if (SWAPPED..BACK).contains(&step) {
        (chrome::BLACK, chrome::LIME)
    } else {
        (chrome::LIME, chrome::BLACK)
    };
    if step >= BLACK {
        return screens::clear(target);
    }
    screens::clear_to(target, field)?;
    let module = if step >= GROWN { GROWN_MODULE } else { MODULE };
    let corner = Point::new(
        (i32::from(board::LCD_WIDTH) - 5 * module) / 2,
        (i32::from(board::LCD_HEIGHT) - 5 * module) / 2,
    );
    for (row, bits) in glyph.iter().enumerate() {
        for column in (0..5).filter(|column| bits & (0b10000 >> column) != 0) {
            let at = corner + Point::new(column * module, row as i32 * module);
            if step >= SOLID {
                target.fill_solid(&Rectangle::new(at, Size::new_equal(module as u32)), ink)?;
                continue;
            }
            for x in (0..module).step_by(HATCH) {
                let line = Rectangle::new(at + Point::new(x, 0), Size::new(2, module as u32));
                target.fill_solid(&line, ink)?;
            }
        }
    }
    Ok(())
}

/// How the result shows at `step`, from [`RESULT`]: whether its heading is an outline, and
/// whether what is below the heading shows.
#[must_use]
pub fn result(step: u32) -> (bool, bool) {
    ((step - RESULT).is_multiple_of(2), step >= REST)
}
