//! The member face building in: a ring of square blocks opens from the middle to the glass's
//! edge, and leaves the face behind it.

use embedded_graphics::{
    draw_target::DrawTarget,
    prelude::{Point, Size},
    primitives::Rectangle,
};

use crate::{
    board,
    chrome::{self, Color},
};

/// The step from which the face shows inside the ring, and the one it shows alone from.
pub const INSIDE: u32 = 3;
pub const DONE: u32 = 6;

/// The blocks along each side of the panel, and the radii, in blocks doubled, the ring covers at
/// each step: from the first up to the second.
const BLOCKS: i32 = 16;
const RINGS: [(i32, i32); DONE as usize] = [(0, 4), (2, 9), (6, 14), (10, 17), (13, 17), (15, 17)];

/// Clears what the ring at `step`, before [`INSIDE`], has left behind it.
pub fn clear_inside<D: DrawTarget<Color = Color>>(
    step: u32,
    target: &mut D,
) -> Result<(), D::Error> {
    let inner = RINGS.get(step as usize).map_or(0, |&(inner, _)| inner);
    draw_ring((0, inner), chrome::BLACK, target)
}

/// Draws `step`'s ring over what is there.
pub fn draw<D: DrawTarget<Color = Color>>(step: u32, target: &mut D) -> Result<(), D::Error> {
    let Some(&ring) = RINGS.get(step as usize) else {
        return Ok(());
    };
    draw_ring(ring, chrome::PURPLE, target)
}

fn draw_ring<D: DrawTarget<Color = Color>>(
    (inner, outer): (i32, i32),
    color: Color,
    target: &mut D,
) -> Result<(), D::Error> {
    let edge = |block: i32| block * i32::from(board::LCD_WIDTH) / BLOCKS;
    // A block's distance from the middle, in half blocks, by its own middle.
    let covered = |row: i32, column: i32| {
        let (x, y) = (2 * column + 1 - BLOCKS, 2 * row + 1 - BLOCKS);
        (inner * inner..outer * outer).contains(&(x * x + y * y))
    };
    for row in 0..BLOCKS {
        let mut column = 0;
        while column < BLOCKS {
            let from = column;
            while column < BLOCKS && covered(row, column) {
                column += 1;
            }
            if column > from {
                let (left, top) = (edge(from), edge(row));
                target.fill_solid(
                    &Rectangle::new(
                        Point::new(left, top),
                        Size::new((edge(column) - left) as u32, (edge(row + 1) - top) as u32),
                    ),
                    color,
                )?;
            }
            column += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_opens_outwards_and_ends() {
        assert!(
            RINGS
                .windows(2)
                .all(|pair| pair[0].0 < pair[1].0 && pair[0].1 <= pair[1].1)
        );
        let mut fb = chrome::FB::boxed();
        draw(DONE, &mut *fb).unwrap();
        assert_eq!(fb.pixel(Point::new(233, 233)), Some(chrome::BLACK));
        draw(0, &mut *fb).unwrap();
        assert_eq!(fb.pixel(Point::new(233, 233)), Some(chrome::PURPLE));
        assert_eq!(fb.pixel(Point::new(233, 10)), Some(chrome::BLACK));
    }
}
