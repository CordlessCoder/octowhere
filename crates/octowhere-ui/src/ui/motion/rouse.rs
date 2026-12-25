//! Waking from the always-on face. Its digits stand where the clock face's do, so they hold still
//! while its dim blocks light up, spread along their rows and close into the band about the
//! minutes, and the rest of the face fills in after. The other faces take its place: the members'
//! ring opens over it, and for the compass the blocks close into its slab as the digits go.

use embedded_graphics::{
    draw_target::DrawTarget,
    prelude::{Point, Size},
    primitives::Rectangle,
};
use heapless::Vec;

use super::build;
use crate::{board, chrome::Color};

const WIDTH: i32 = board::LCD_WIDTH as i32;

/// The step the band is whole on, and the one the face's big parts show from. From there the small
/// text fills in as in [`build`].
pub const BAND: u32 = 4;
pub const BIG: u32 = 5;
pub const WHOLE: u32 = BIG + build::WHOLE - build::BIG;
/// The step the compass shows from, with its ring starting to close.
pub const TURNED: u32 = 2;
/// The steps the compass takes the other way, and the first of them, its ring opening from its
/// dial, that one still calibrating leaves out.
pub const UNTURNED: u32 = UNRINGED + TURNED;
pub const UNRINGED: u32 = 2;

/// The most pieces a step has.
pub const PIECES: usize = 2 * COLUMNS.len();
/// How far each block has spread to each side on the second step.
const SPREAD: i32 = 26;
/// The band closes in columns: where each starts and ends, how far down from the band's top it
/// reaches on the two steps before it is whole, and the rows of the piece under it that rises to
/// meet it on them, from the band's top too.
const COLUMNS: [Column; 9] = [
    Column::new(0, 48, [34, 92], [(148, 196), (104, 140)]),
    Column::new(48, 104, [18, 58], [(168, 192), (92, 132)]),
    Column::new(104, 150, [46, 84], [(0, 0), (112, 126)]),
    Column::new(150, 206, [24, 50], [(0, 0), (0, 0)]),
    Column::new(206, 262, [58, 104], [(0, 0), (0, 0)]),
    Column::new(262, 306, [30, 72], [(0, 0), (108, 124)]),
    Column::new(306, 362, [14, 44], [(0, 0), (84, 130)]),
    Column::new(362, 420, [42, 80], [(160, 198), (100, 144)]),
    Column::new(420, WIDTH, [26, 64], [(146, 184), (90, 134)]),
];

/// The compass's slab, a step before it is whole: how much of its height each fifth of its width
/// has, from its top, in hundredths.
const SLAB_DOWN: [i32; 5] = [30, 74, 48, 88, 22];

struct Column {
    across: (i32, i32),
    down: [i32; 2],
    under: [(i32, i32); 2],
}

impl Column {
    const fn new(left: i32, right: i32, down: [i32; 2], under: [(i32, i32); 2]) -> Self {
        Self {
            across: (left, right),
            down,
            under,
        }
    }
}

/// What is lit in the band's colour at `step`, before [`BAND`]: `blocks`, then the same spread
/// along their rows, then the columns that close into the rows of `band`.
#[must_use]
pub fn pieces(
    step: u32,
    blocks: &[Rectangle],
    band: &core::ops::Range<i32>,
) -> Vec<Rectangle, PIECES> {
    if step < 2 {
        let spread = SPREAD * step as i32;
        return blocks
            .iter()
            .map(|block| {
                Rectangle::new(
                    block.top_left - Point::new(spread, 0),
                    block.size + Size::new(2 * spread as u32, 0),
                )
            })
            .collect();
    }
    let at = (step as usize - 2).min(1);
    let mut pieces = Vec::new();
    for column in &COLUMNS {
        let (left, right) = column.across;
        for (top, bottom) in [(0, column.down[at]), column.under[at]] {
            if bottom > top {
                // There is room for both of every column's.
                _ = pieces.push(Rectangle::new(
                    Point::new(left, band.start + top),
                    Size::new((right - left) as u32, (bottom - top) as u32),
                ));
            }
        }
    }
    pieces
}

/// The columns that close into the compass's `slab`, on the step before it is whole.
#[must_use]
pub fn slab_pieces(slab: Rectangle) -> [Rectangle; SLAB_DOWN.len()] {
    let count = SLAB_DOWN.len() as i32;
    let (width, height) = (slab.size.width as i32, slab.size.height as i32);
    core::array::from_fn(|i| {
        let edge = |i: i32| width * i / count;
        let (left, right) = (edge(i as i32), edge(i as i32 + 1));
        Rectangle::new(
            slab.top_left + Point::new(left, 0),
            Size::new((right - left) as u32, (height * SLAB_DOWN[i] / 100) as u32),
        )
    })
}

/// Fills `pieces` with `color`.
pub fn fill<D: DrawTarget<Color = Color>>(
    pieces: &[Rectangle],
    color: Color,
    target: &mut D,
) -> Result<(), D::Error> {
    pieces
        .iter()
        .try_for_each(|piece| target.fill_solid(piece, color))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: core::ops::Range<i32> = 198..318;

    fn lit(pieces: &[Rectangle]) -> u32 {
        pieces
            .iter()
            .map(|piece| {
                let rows = piece.intersection(&Rectangle::new(
                    Point::new(0, ROWS.start),
                    Size::new(WIDTH as u32, ROWS.len() as u32),
                ));
                rows.size.width * rows.size.height
            })
            .sum()
    }

    #[test]
    fn the_columns_meet_and_close_the_band_a_step_at_a_time() {
        assert_eq!((COLUMNS[0].across.0, COLUMNS[8].across.1), (0, WIDTH));
        assert!(
            COLUMNS
                .windows(2)
                .all(|pair| pair[0].across.1 == pair[1].across.0)
        );
        let blocks = [Rectangle::new(Point::new(222, 198), Size::new(46, 13))];
        let steps: std::vec::Vec<_> = (0..BAND)
            .map(|step| lit(&pieces(step, &blocks, &ROWS)))
            .collect();
        assert!(steps.windows(2).all(|pair| pair[0] < pair[1]), "{steps:?}");
        assert!(steps[3] < WIDTH as u32 * ROWS.len() as u32);
    }
}
