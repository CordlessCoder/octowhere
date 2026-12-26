//! The settings panel's way over the faces and back, and the drawer's: a slab crosses the panel
//! with a drag, one way to open and the other to close, and lands on release.

use super::gesture::Micros;
use super::motion::wipe::Slab;
use super::pager::Pager;
use crate::board;

const HEIGHT: i32 = board::LCD_HEIGHT as i32;

/// What opens over the faces, and the faces: two pages, one above the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    pub pages: Pager,
    /// The page that shows while it is open.
    open: usize,
}

impl Sheet {
    /// Above the faces, so that it opens downwards.
    #[must_use]
    pub const fn above() -> Self {
        Self {
            pages: Pager::column(1, 2, HEIGHT),
            open: 0,
        }
    }

    /// Below them, so that it opens upwards.
    #[must_use]
    pub const fn below() -> Self {
        Self {
            pages: Pager::column(0, 2, HEIGHT),
            open: 1,
        }
    }

    /// How much of the panel it has taken, by the slab's leading edge: 0 closed, all of it open.
    #[must_use]
    pub fn offset(&self) -> i32 {
        let reached = self.slab().map_or(0, Slab::reached);
        if self.was_open() {
            HEIGHT - reached
        } else {
            reached
        }
    }

    /// The slab, while one crosses: from what shows at rest to what is to come.
    #[must_use]
    pub fn slab(&self) -> Option<Slab> {
        self.pages.view().wipe.map(|wipe| wipe.slab)
    }

    /// Whether it closes, or began to: what shows at rest is what it opens.
    #[must_use]
    pub const fn was_open(&self) -> bool {
        self.pages.page() == self.open
    }

    /// Open and at rest.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.was_open() && !self.pages.is_moving()
    }

    /// Closed and at rest.
    #[must_use]
    pub const fn is_closed(&self) -> bool {
        !self.was_open() && !self.pages.is_moving()
    }

    /// Opens or closes by a slab that crosses from the edge.
    pub fn go(&mut self, open: bool, now: Micros) {
        self.pages.go(self.page(open), now);
    }

    /// Shows it open or closed at once.
    pub fn set(&mut self, open: bool) {
        self.pages.show(self.page(open));
    }

    const fn page(&self, open: bool) -> usize {
        if open { self.open } else { 1 - self.open }
    }
}

#[cfg(test)]
mod tests {
    use embedded_graphics_core::geometry::Point;

    use super::*;
    use crate::ui::{
        gesture::{Drag, GestureEvent},
        motion::{self, wipe::LAND_STEPS},
    };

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
            sheet.pages.step(frame * 20_000);
        }
    }

    #[test]
    fn a_drag_past_a_quarter_opens_and_a_short_one_springs_back() {
        let mut sheet = Sheet::above();
        sheet
            .pages
            .handle(&GestureEvent::DragStart(drag(20, 0.0)), 0);
        sheet
            .pages
            .handle(&GestureEvent::DragMove(drag(200, 0.0)), 0);
        assert_eq!(sheet.offset(), 200);
        sheet
            .pages
            .handle(&GestureEvent::DragEnd(drag(200, 0.0)), 0);
        settle(&mut sheet);
        assert!(sheet.is_open());

        sheet
            .pages
            .handle(&GestureEvent::DragStart(drag(-20, 0.0)), 0);
        sheet
            .pages
            .handle(&GestureEvent::DragEnd(drag(-60, 0.0)), 0);
        settle(&mut sheet);
        assert!(sheet.is_open());
    }

    #[test]
    fn a_flick_completes_however_short() {
        let mut sheet = Sheet::above();
        sheet
            .pages
            .handle(&GestureEvent::DragStart(drag(30, 0.0)), 0);
        sheet
            .pages
            .handle(&GestureEvent::DragEnd(drag(40, 900.0)), 0);
        settle(&mut sheet);
        assert!(sheet.is_open());
        sheet
            .pages
            .handle(&GestureEvent::DragStart(drag(-30, 0.0)), 0);
        sheet
            .pages
            .handle(&GestureEvent::DragEnd(drag(-40, -900.0)), 0);
        settle(&mut sheet);
        assert!(sheet.is_closed());
    }

    #[test]
    fn it_closes_upwards_and_lands_after_a_fixed_time() {
        let mut sheet = Sheet::above();
        sheet.set(true);
        sheet.go(false, 0);
        assert_eq!(sheet.slab(), Some(Slab::landing(true, 0, 0).upright()));
        let land = Micros::from(LAND_STEPS) * motion::STEP;
        sheet.pages.step(land - 1);
        assert!(sheet.pages.is_moving() && sheet.was_open());
        sheet.pages.step(land);
        assert!(sheet.is_closed());
    }

    #[test]
    fn the_panel_stops_at_both_ends() {
        let mut sheet = Sheet::above();
        sheet
            .pages
            .handle(&GestureEvent::DragStart(drag(20, 0.0)), 0);
        sheet
            .pages
            .handle(&GestureEvent::DragMove(drag(900, 0.0)), 0);
        assert_eq!(sheet.offset(), HEIGHT);
        sheet
            .pages
            .handle(&GestureEvent::DragMove(drag(-50, 0.0)), 0);
        assert_eq!(sheet.offset(), 0);
    }
}
