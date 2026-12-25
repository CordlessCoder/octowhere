//! The settings panel's way over the faces and back, and the drawer's: a slab crosses the panel
//! with a drag, down to open and up to close, and lands on release.

use super::gesture::{Drag, Micros};
use super::motion::{
    self,
    wipe::{BACK_STEPS, LAND_STEPS, Slab},
};

/// A release past this fraction of the height completes the open or the close.
const COMMIT_FRACTION: i32 = 4;
/// A release faster than this, in pixels per second, completes it however short the drag.
const FLICK_VELOCITY: f32 = 600.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    Rest,
    /// Following a drag, which has moved this far, down when positive.
    Dragging {
        moved: i32,
    },
    /// Let go after `moved` rows, to open or close if `lands`, and otherwise to go back. The slab
    /// has made `step` cuts since `start`.
    Settling {
        moved: i32,
        lands: bool,
        start: Micros,
        step: u32,
    },
}

/// Whether the panel is open, and the slab opening or closing it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    height: i32,
    /// Whether it is open at rest, or was before the slab set out.
    open: bool,
    motion: Motion,
}

impl Sheet {
    #[must_use]
    pub const fn new(height: i32) -> Self {
        Self {
            height,
            open: false,
            motion: Motion::Rest,
        }
    }

    /// How much of the height the panel has taken, by the slab's leading edge: 0 closed, all of
    /// it open.
    #[must_use]
    pub fn offset(&self) -> i32 {
        let reached = self.slab().map_or(0, Slab::reached);
        if self.open {
            self.height - reached
        } else {
            reached
        }
    }

    /// The slab, while one crosses: from what shows at rest to what is to come.
    #[must_use]
    pub fn slab(&self) -> Option<Slab> {
        let slab = match self.motion {
            Motion::Rest => None,
            Motion::Dragging { moved } => Slab::following(moved),
            Motion::Settling {
                moved,
                lands: true,
                step,
                ..
            } => Some(Slab::landing(self.open, moved, step)),
            Motion::Settling { moved, step, .. } => Slab::returning(moved, step),
        };
        slab.map(Slab::upright)
    }

    #[must_use]
    pub const fn is_moving(&self) -> bool {
        !matches!(self.motion, Motion::Rest)
    }

    /// Whether it closes, or began to: what shows at rest is the panel.
    #[must_use]
    pub const fn was_open(&self) -> bool {
        self.open
    }

    /// Open and at rest.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open && matches!(self.motion, Motion::Rest)
    }

    /// Closed and at rest.
    #[must_use]
    pub const fn is_closed(&self) -> bool {
        !self.open && matches!(self.motion, Motion::Rest)
    }

    /// Completes a settle in progress at once.
    pub fn finish(&mut self) {
        if let Motion::Settling { lands, .. } = self.motion {
            self.open ^= lands;
            self.motion = Motion::Rest;
        }
    }

    /// Starts following a drag.
    pub fn grab(&mut self, drag: &Drag) {
        self.finish();
        self.motion = Motion::Dragging {
            moved: self.follow(drag),
        };
    }

    pub fn drag(&mut self, drag: &Drag) {
        if let Motion::Dragging { .. } = self.motion {
            self.motion = Motion::Dragging {
                moved: self.follow(drag),
            };
        }
    }

    /// How far a drag moves the slab, which has only the one way to go.
    fn follow(&self, drag: &Drag) -> i32 {
        let moved = drag.offset().y;
        if self.open {
            moved.clamp(-self.height, 0)
        } else {
            moved.clamp(0, self.height)
        }
    }

    /// Lets go: completes the open or close the drag was making if it went far or fast
    /// enough, and otherwise goes back.
    pub fn release(&mut self, drag: &Drag, now: Micros) {
        let Motion::Dragging { moved } = self.motion else {
            return;
        };
        let velocity = if self.open {
            -drag.velocity.1
        } else {
            drag.velocity.1
        };
        let lands = moved.abs() >= self.height / COMMIT_FRACTION || velocity >= FLICK_VELOCITY;
        self.settle(moved, lands, now);
    }

    /// Lets go of a drag its gesture will not end, going back to where it started.
    pub fn cancel(&mut self, now: Micros) {
        if let Motion::Dragging { moved } = self.motion {
            self.settle(moved, false, now);
        }
    }

    /// Opens or closes by a slab that crosses from the edge.
    pub fn go(&mut self, open: bool, now: Micros) {
        self.finish();
        let moved = match self.motion {
            Motion::Dragging { moved } => moved,
            _ => 0,
        };
        self.settle(moved, open != self.open, now);
    }

    /// Shows it open or closed at once.
    pub fn set(&mut self, open: bool) {
        self.open = open;
        self.motion = Motion::Rest;
    }

    fn settle(&mut self, moved: i32, lands: bool, now: Micros) {
        self.motion = if moved == 0 && !lands {
            Motion::Rest
        } else {
            Motion::Settling {
                moved,
                lands,
                start: now,
                step: 0,
            }
        };
    }

    /// Advances a settle to `now`. Call it before taking each frame's slab.
    pub fn step(&mut self, now: Micros) {
        let Motion::Settling {
            lands, start, step, ..
        } = &mut self.motion
        else {
            return;
        };
        *step = motion::steps(*start, now);
        if *step >= if *lands { LAND_STEPS } else { BACK_STEPS } {
            self.finish();
        }
    }
}

#[cfg(test)]
mod tests {
    use embedded_graphics_core::geometry::Point;

    use super::*;

    const HEIGHT: i32 = 466;

    fn drag(dy: i32, velocity: f32) -> Drag {
        Drag {
            start: Point::new(233, 100),
            current: Point::new(233, 100 + dy),
            velocity: (0.0, velocity),
            lasted: 0,
        }
    }

    fn settle(sheet: &mut Sheet) {
        for frame in 1..=100 {
            sheet.step(frame * 20_000);
        }
    }

    #[test]
    fn a_drag_past_a_quarter_opens_and_a_short_one_springs_back() {
        let mut sheet = Sheet::new(HEIGHT);
        sheet.grab(&drag(20, 0.0));
        sheet.drag(&drag(200, 0.0));
        assert_eq!(sheet.offset(), 200);
        sheet.release(&drag(200, 0.0), 0);
        settle(&mut sheet);
        assert!(sheet.is_open());

        sheet.grab(&drag(-20, 0.0));
        sheet.release(&drag(-60, 0.0), 0);
        settle(&mut sheet);
        assert!(sheet.is_open());
    }

    #[test]
    fn a_flick_completes_however_short() {
        let mut sheet = Sheet::new(HEIGHT);
        sheet.grab(&drag(30, 0.0));
        sheet.release(&drag(40, 900.0), 0);
        settle(&mut sheet);
        assert!(sheet.is_open());
        sheet.grab(&drag(-30, 0.0));
        sheet.release(&drag(-40, -900.0), 0);
        settle(&mut sheet);
        assert!(sheet.is_closed());
    }

    #[test]
    fn it_closes_upwards_and_lands_after_a_fixed_time() {
        let mut sheet = Sheet::new(HEIGHT);
        sheet.set(true);
        sheet.go(false, 0);
        assert_eq!(sheet.slab(), Some(Slab::landing(true, 0, 0).upright()));
        let land = Micros::from(LAND_STEPS) * motion::STEP;
        sheet.step(land - 1);
        assert!(sheet.is_moving() && sheet.was_open());
        sheet.step(land);
        assert!(sheet.is_closed());
    }

    #[test]
    fn the_panel_stops_at_both_ends() {
        let mut sheet = Sheet::new(HEIGHT);
        sheet.grab(&drag(20, 0.0));
        sheet.drag(&drag(900, 0.0));
        assert_eq!(sheet.offset(), HEIGHT);
        sheet.drag(&drag(-50, 0.0));
        assert_eq!(sheet.offset(), 0);
    }
}
