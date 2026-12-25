//! Powering off: the slide's colour takes the panel, says so, and shuts to a line, a dot and
//! nothing.

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};

use crate::{
    board,
    chrome::{self, Color, CoverageTarget, FontdueRenderer, MONO_HEAVY, OnBackground},
    ui::{
        gesture::Micros,
        motion::STEP,
        screens,
        text::{self, style},
    },
};

const WIDTH: i32 = board::LCD_WIDTH as i32;
const HEIGHT: i32 = board::LCD_HEIGHT as i32;

/// The steps the words show on, and the ones it shuts in after them.
const SAYS: u32 = 2;
const SHUTS: u32 = 9;
/// What is left lit as it shuts, by width and height.
const LEFT: [(i32, i32); 4] = [(WIDTH, 120), (WIDTH, 24), (300, 4), (40, 4)];
/// The step nothing is left lit on.
const DARK: u32 = SHUTS + LEFT.len() as u32;
/// How long all of it takes, the dark picture included.
pub const DURATION: Micros = (DARK + 1) as Micros * STEP;

const WORDS: &str = "POWERING OFF";

/// Draws `step`, after a slide whose rows are `slider`.
pub fn draw<D: CoverageTarget<Color = Color>>(
    step: u32,
    slider: Rectangle,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    let lit = |width: i32, height: i32| {
        Rectangle::new(
            Point::new((WIDTH - width) / 2, (HEIGHT - height) / 2),
            Size::new(width as u32, height as u32),
        )
    };
    match step {
        0 => {
            screens::clear(target)?;
            let rows = Rectangle::new(
                Point::new(0, slider.top_left.y),
                Size::new(WIDTH as u32, slider.size.height),
            );
            target.fill_solid(&rows, chrome::ORANGE)
        }
        1..SHUTS => {
            screens::clear_to(target, chrome::ORANGE)?;
            if step < SAYS {
                return Ok(());
            }
            let words = style(font, chrome::BLACK, 34, MONO_HEAVY);
            let pen = Point::new(
                text::pen_x_for_ink_centre(&words, WORDS, WIDTH as f32 / 2.0),
                text::baseline_for_ink_top(&words, WORDS, 221),
            );
            words.draw_on_baseline(WORDS, pen, &mut OnBackground::new(target, chrome::ORANGE))
        }
        _ => {
            screens::clear(target)?;
            match LEFT.get((step - SHUTS) as usize) {
                Some(&(width, height)) => target.fill_solid(&lit(width, height), chrome::ORANGE),
                None => Ok(()),
            }
        }
    }
}
