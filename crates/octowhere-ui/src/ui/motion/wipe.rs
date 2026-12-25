//! The change of page: a notched slab in the colour of what is to come crosses the panel, sideways
//! between pages, and up or down for the settings and the drawer. What it leaves stands still on
//! one side of it and what is to come on the other. The slab
//! follows the finger, and once let go crosses in [`LAND_STEPS`] cuts. Neither side moves, so a
//! step redraws only what the slab crossed.

use embedded_graphics::{
    draw_target::DrawTarget,
    prelude::{Point, Size},
    primitives::Rectangle,
};

use crate::{
    board,
    chrome::{self, Color, Dirty},
    ui::screens::Screen,
};

const WIDTH: i32 = board::LCD_WIDTH as i32;
const HEIGHT: i32 = board::LCD_HEIGHT as i32;
/// One slab serves both ways across.
const _: () = assert!(WIDTH == HEIGHT);

/// The slab that brings the settings panel, in the colour of what is edited there, and the
/// drawer, in the unread arc's.
pub const SETTINGS: Color = chrome::VIOLET;
pub const DRAWER: Color = chrome::WHITE;

/// The cuts a slab let go past the commit point crosses the rest of the panel in, and the ones a
/// slab let go short of it goes back in.
pub const LAND_STEPS: u32 = 5;
pub const BACK_STEPS: u32 = 3;

/// The slab at its widest, and how much of the finger's way it is wide until then, in tenths.
const WIDEST: i32 = 120;
const GROWTH: i32 = 6;
/// The slab's edges step in and out by whole notches, a count for each of its rows.
const NOTCH: i32 = 18;
const ROWS: usize = 16;
const LEADING: [i32; ROWS] = [0, 2, 2, 1, 1, 3, 3, 3, 0, 0, 1, 4, 4, 2, 2, 1];
const TRAILING: [i32; ROWS] = [3, 3, 1, 0, 0, 2, 4, 4, 2, 1, 1, 0, 3, 3, 1, 0];
/// Up to three square holes near the trailing edge of every third row, as many as the row holds.
const HOLE: u32 = 10;
const HOLE_PITCH: i32 = 26;
const HOLE_INSET: i32 = 22;
const HOLE_DROP: i32 = 9;

/// The slab's colour, by the page to come.
#[must_use]
pub fn color(to: Screen) -> Color {
    match to {
        Screen::Compass => chrome::DEEP_BLUE,
        Screen::Clock => chrome::LIME,
        Screen::Members => chrome::PURPLE,
    }
}

/// Where the slab is. Its places count from the edge it goes towards, so that going back mirrors
/// going on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Slab {
    /// To the next page, so from the right to the left.
    forward: bool,
    /// It travels up when forward, and down going back, rather than sideways.
    upright: bool,
    edge: i32,
    width: i32,
}

impl Slab {
    /// The slab behind a finger that has moved `moved` columns, to the left when negative, or
    /// none before it has moved.
    #[must_use]
    pub fn following(moved: i32) -> Option<Self> {
        let distance = moved.abs().min(WIDTH);
        (distance > 0).then(|| Self {
            forward: moved < 0,
            upright: false,
            edge: WIDTH - distance,
            width: (distance * GROWTH / 10).clamp(1, WIDEST),
        })
    }

    /// The slab `step` cuts after a finger that had moved `moved` columns let go of it to cross.
    #[must_use]
    pub fn landing(forward: bool, moved: i32, step: u32) -> Self {
        let from = WIDTH - moved.abs().min(WIDTH);
        let end = -(WIDEST + NOTCH * TRAILING.iter().max().unwrap_or(&0));
        let (step, steps) = (step.min(LAND_STEPS - 1) as i32 + 1, LAND_STEPS as i32 + 1);
        Self {
            forward,
            upright: false,
            edge: from + (end - from) * step / steps,
            width: WIDEST,
        }
    }

    /// The slab `step` cuts after a finger that had moved `moved` columns let go of it to go
    /// back.
    #[must_use]
    pub fn returning(moved: i32, step: u32) -> Option<Self> {
        let left = BACK_STEPS.saturating_sub(step) as i32;
        Self::following(moved * left / (BACK_STEPS as i32 + 1))
    }

    /// The same slab travelling up or down: up where it went left.
    #[must_use]
    pub fn upright(self) -> Self {
        Self {
            upright: true,
            ..self
        }
    }

    /// The same slab from the other edge.
    #[must_use]
    pub fn reversed(self) -> Self {
        Self {
            forward: !self.forward,
            ..self
        }
    }

    /// How far its leading edge has come, of the panel's width.
    #[must_use]
    pub fn reached(self) -> i32 {
        (WIDTH - self.edge).clamp(0, WIDTH)
    }

    /// The first column of row `row` and the one after its last. The notches grow with the slab.
    fn row(self, row: usize) -> (i32, i32) {
        let notches = |count: i32| count * NOTCH * self.width / WIDEST;
        let lead = self.edge + notches(LEADING[row]);
        (
            lead,
            (self.edge + self.width + notches(TRAILING[row])).max(lead),
        )
    }

    /// The furthest its leading edge has yet to reach, and the nearest its trailing edge has
    /// come: beyond them one side shows alone.
    fn reach(self) -> (i32, i32) {
        (0..ROWS)
            .map(|row| self.row(row))
            .fold((i32::MIN, i32::MAX), |(lead, trail), (l, t)| {
                (lead.max(l), trail.min(t))
            })
    }

    /// Columns `from..to` of rows `top..bottom`, mirrored when the slab goes back, and turned when
    /// it is upright, on the panel.
    fn area(self, from: i32, to: i32, top: i32, bottom: i32) -> Rectangle {
        let (from, to) = if self.forward {
            (from, to)
        } else {
            (WIDTH - to, WIDTH - from)
        };
        let (from, to) = (from.clamp(0, WIDTH), to.clamp(0, WIDTH));
        let (along, across) = ((to - from).max(0) as u32, (bottom - top) as u32);
        if self.upright {
            Rectangle::new(Point::new(top, from), Size::new(across, along))
        } else {
            Rectangle::new(Point::new(from, top), Size::new(along, across))
        }
    }

    /// Where what is left shows, and what is to come. The slab covers what they share.
    #[must_use]
    pub fn sides(self) -> [Rectangle; 2] {
        let (lead, trail) = self.reach();
        [
            self.area(0, lead, 0, HEIGHT),
            self.area(trail, WIDTH, 0, HEIGHT),
        ]
    }

    /// The first column any row of it covers, and the one after the last.
    fn covers(self) -> (i32, i32) {
        (0..ROWS)
            .map(|row| self.row(row))
            .fold((i32::MAX, i32::MIN), |(from, to), (l, t)| {
                (from.min(l), to.max(t))
            })
    }

    /// Marks in `damage` what differs between two places of the slab on its way to the same page:
    /// everything it crossed.
    pub fn damage(self, before: Self, damage: &mut Dirty) {
        if self != before {
            let ((from, to), (was_from, was_to)) = (self.covers(), before.covers());
            damage.add(self.area(from.min(was_from), to.max(was_to), 0, HEIGHT));
        }
    }

    pub fn draw<D: DrawTarget<Color = Color>>(
        self,
        color: Color,
        target: &mut D,
    ) -> Result<(), D::Error> {
        for row in 0..ROWS {
            let top = |row: usize| (row as i32 * HEIGHT) / ROWS as i32;
            let (from, to) = self.row(row);
            target.fill_solid(&self.area(from, to, top(row), top(row + 1)), color)?;
            if row % 3 != 1 {
                continue;
            }
            let lefts = (0..3).map(|hole| to - HOLE_INSET - HOLE_PITCH * hole);
            for left in lefts.filter(|&left| left >= from) {
                let y = top(row) + HOLE_DROP;
                target.fill_solid(
                    &self.area(left, left + HOLE as i32, y, y + HOLE as i32),
                    chrome::BLACK,
                )?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_place() -> impl Iterator<Item = Slab> {
        let following = (-WIDTH..=WIDTH).filter_map(Slab::following);
        let landing = (0..LAND_STEPS).flat_map(|step| {
            [0, 30, 230, WIDTH].map(|moved| [true, false].map(|on| Slab::landing(on, moved, step)))
        });
        following.chain(landing.flatten())
    }

    #[test]
    fn the_slab_covers_everything_the_two_pages_share() {
        for slab in every_place() {
            let (lead, trail) = slab.reach();
            assert!(
                lead <= trail
                    || (0..ROWS).all(|row| {
                        let (from, to) = slab.row(row);
                        from <= trail && to >= lead
                    }),
                "{slab:?}"
            );
        }
    }

    #[test]
    fn a_landing_goes_one_way_and_leaves_only_the_page_to_come() {
        for moved in [0, 120, 300, WIDTH] {
            let edges = (0..LAND_STEPS).map(|step| Slab::landing(true, moved, step).edge);
            assert!(edges.clone().zip(edges.skip(1)).all(|(a, b)| b < a));
            let last = Slab::landing(true, moved, LAND_STEPS - 1);
            assert!(last.reach().1 < WIDTH / 4, "{last:?}");
        }
    }

    #[test]
    fn a_slab_going_back_mirrors_one_going_on() {
        let [on, back] = [-200, 200].map(|moved| Slab::following(moved).unwrap());
        for (a, b) in on.sides().into_iter().zip(back.sides()) {
            assert_eq!(a.size, b.size);
            assert_eq!(a.top_left.x, WIDTH - b.top_left.x - b.size.width as i32);
        }
        assert_eq!(on.sides()[0].top_left.x, 0);
    }

    #[test]
    fn an_upright_slab_is_the_same_turned() {
        let across = Slab::following(-200).unwrap();
        for (a, b) in across.sides().into_iter().zip(across.upright().sides()) {
            assert_eq!((a.top_left.x, a.top_left.y), (b.top_left.y, b.top_left.x));
            assert_eq!((a.size.width, a.size.height), (b.size.height, b.size.width));
        }
    }

    #[test]
    fn a_slab_let_go_early_returns() {
        let edges: std::vec::Vec<i32> = (0..BACK_STEPS)
            .map(|step| Slab::returning(-80, step).unwrap().edge)
            .collect();
        assert_eq!(edges, [WIDTH - 60, WIDTH - 40, WIDTH - 20]);
        assert_eq!(Slab::returning(-80, BACK_STEPS), None);
    }
}
