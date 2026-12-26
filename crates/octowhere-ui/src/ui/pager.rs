//! Switching between pages by drags: across, in a ring or in a row with two ends, or up and down a
//! column. The pages stand still: a slab crosses from the page being left to the one to come.

use super::gesture::{Drag, GestureEvent, Micros};
use super::motion::{
    self,
    wipe::{BACK_STEPS, LAND_STEPS, Slab},
};

/// A release past this fraction of the way across moves to the next page.
const COMMIT_FRACTION: i32 = 4;
/// A release faster than this, in pixels per second, moves to the next page in its direction
/// however short the drag.
const FLICK_VELOCITY: f32 = 600.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    Rest,
    /// Following a drag along the pages.
    Dragging {
        offset: i32,
    },
    /// A vertical drag, which pages side by side leave alone until it lifts.
    Ignoring,
    /// Let go after `moved` pixels, toward `target`: 0 to stay, or one page's length either way
    /// to change page. The slab has made `step` cuts since `start`.
    Settling {
        moved: i32,
        target: i32,
        start: Micros,
        step: u32,
    },
}

/// What to draw: the current page, and while a slab crosses it, the page that comes behind it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PagerView {
    pub page: usize,
    pub wipe: Option<Wipe>,
}

/// A page change under way.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Wipe {
    pub to: usize,
    pub slab: Slab,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pager {
    page: usize,
    count: usize,
    /// Whether the last page leads on to the first.
    ring: bool,
    /// The pages lie one below the other rather than side by side.
    upright: bool,
    /// How far apart they are.
    length: i32,
    motion: Motion,
}

impl Pager {
    #[must_use]
    pub const fn new(page: usize, count: usize, width: i32) -> Self {
        Self {
            page,
            count,
            ring: true,
            upright: false,
            length: width,
            motion: Motion::Rest,
        }
    }

    /// The pages in a row, with nothing past either end.
    #[must_use]
    pub const fn row(page: usize, count: usize, width: i32) -> Self {
        Self {
            ring: false,
            ..Self::new(page, count, width)
        }
    }

    /// The pages one below the other, with nothing past either end. It follows every drag it is
    /// given, whichever way it set out.
    #[must_use]
    pub const fn column(page: usize, count: usize, height: i32) -> Self {
        Self {
            upright: true,
            ..Self::row(page, count, height)
        }
    }

    #[must_use]
    pub const fn page(&self) -> usize {
        self.page
    }

    /// Whether the pages are off rest, so the view changes without further input.
    #[must_use]
    pub const fn is_moving(&self) -> bool {
        !matches!(self.motion, Motion::Rest | Motion::Ignoring)
    }

    fn wrap(&self, page: isize) -> usize {
        page.rem_euclid(self.count as isize) as usize
    }

    /// Settles any motion in progress at once, as though it had finished.
    pub fn finish(&mut self) {
        if let Motion::Settling { target, .. } = self.motion {
            self.land(target);
        }
        self.motion = Motion::Rest;
    }

    fn land(&mut self, target: i32) {
        if target < 0 {
            self.page = self.wrap(self.page as isize + 1);
        } else if target > 0 {
            self.page = self.wrap(self.page as isize - 1);
        }
        self.motion = Motion::Rest;
    }

    fn settle(&mut self, moved: i32, target: i32, now: Micros) {
        self.motion = if (moved, target) == (0, 0) {
            Motion::Rest
        } else {
            Motion::Settling {
                moved,
                target,
                start: now,
                step: 0,
            }
        };
    }

    /// Goes one page along, as a drag released past the commit point would.
    pub fn advance(&mut self, forward: bool, now: Micros) {
        self.finish();
        self.settle(0, if forward { -self.length } else { self.length }, now);
    }

    /// Goes to `page`, one along at most, as [`advance`](Self::advance) does.
    pub fn go(&mut self, page: usize, now: Micros) {
        self.finish();
        if page != self.page {
            self.advance(page > self.page, now);
        }
    }

    /// Shows `page` at once.
    pub fn show(&mut self, page: usize) {
        self.page = page;
        self.motion = Motion::Rest;
    }

    /// Lets go of a drag its gesture will not end, settling back to the page it started on.
    pub fn cancel(&mut self, now: Micros) {
        match self.motion {
            Motion::Dragging { offset } => self.settle(offset, 0, now),
            Motion::Ignoring => self.motion = Motion::Rest,
            Motion::Rest | Motion::Settling { .. } => {}
        }
    }

    pub fn handle(&mut self, event: &GestureEvent, now: Micros) {
        match *event {
            // Catching a settling page completes its move rather than grabbing it mid-way.
            GestureEvent::Down(_) => self.finish(),
            GestureEvent::DragStart(drag) => {
                self.finish();
                self.motion = if self.upright || drag.is_horizontal() {
                    Motion::Dragging {
                        offset: self.offset(&drag),
                    }
                } else {
                    Motion::Ignoring
                };
            }
            GestureEvent::DragMove(drag) => {
                let moved = self.offset(&drag);
                if let Motion::Dragging { offset } = &mut self.motion {
                    *offset = moved;
                }
            }
            GestureEvent::DragEnd(drag) => match self.motion {
                Motion::Dragging { .. } => {
                    let offset = self.offset(&drag);
                    let target = self.release_target(offset, &drag);
                    self.settle(offset, target, now);
                }
                Motion::Ignoring => self.motion = Motion::Rest,
                Motion::Rest | Motion::Settling { .. } => {}
            },
            GestureEvent::Tap(_) | GestureEvent::None => {}
        }
    }

    /// How far a drag moves the slab.
    fn offset(&self, drag: &Drag) -> i32 {
        let offset = drag.offset();
        self.clamp(if self.upright { offset.y } else { offset.x })
    }

    /// `offset`, but none past the end of a row.
    fn clamp(&self, offset: i32) -> i32 {
        let on = self.ring || self.page + 1 < self.count;
        let back = self.ring || self.page > 0;
        offset.clamp(
            if on { -self.length } else { 0 },
            if back { self.length } else { 0 },
        )
    }

    fn release_target(&self, offset: i32, drag: &Drag) -> i32 {
        let (across, along) = drag.velocity;
        let velocity = if self.upright { along } else { across };
        let way = match offset.signum() {
            // A column takes a flick from a finger that came back to where it set out, or past it.
            0 if self.upright => velocity.signum() as i32,
            way => way,
        };
        if offset.abs() >= self.length / COMMIT_FRACTION || velocity * way as f32 >= FLICK_VELOCITY
        {
            self.clamp(way * self.length)
        } else {
            0
        }
    }

    /// Advances a settle to `now`. Call it before taking each frame's view.
    pub fn step(&mut self, now: Micros) {
        let Motion::Settling {
            target,
            start,
            step,
            ..
        } = &mut self.motion
        else {
            return;
        };
        *step = motion::steps(*start, now);
        let last = if *target == 0 { BACK_STEPS } else { LAND_STEPS };
        if *step >= last {
            let target = *target;
            self.land(target);
        }
    }

    #[must_use]
    pub fn view(&self) -> PagerView {
        let (toward, slab) = match self.motion {
            Motion::Dragging { offset } => (offset, Slab::following(offset)),
            Motion::Settling {
                moved,
                target: 0,
                step,
                ..
            } => (moved, Slab::returning(moved, step)),
            Motion::Settling {
                moved,
                target,
                step,
                ..
            } => (target, Some(Slab::landing(target < 0, moved, step))),
            Motion::Rest | Motion::Ignoring => (0, None),
        };
        PagerView {
            page: self.page,
            wipe: slab.map(|slab| Wipe {
                to: self.wrap(self.page as isize + if toward < 0 { 1 } else { -1 }),
                slab: if self.upright { slab.upright() } else { slab },
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use embedded_graphics_core::geometry::Point;

    use super::*;
    use crate::ui::motion::STEP;

    const WIDTH: i32 = 466;

    fn drag(dx: i32, dy: i32, velocity: f32) -> Drag {
        Drag {
            start: Point::new(233, 233),
            current: Point::new(233 + dx, 233 + dy),
            velocity: (velocity, 0.0),
            lasted: 0,
        }
    }

    fn settle(pager: &mut Pager, from: Micros) {
        for frame in 1..=100 {
            pager.step(from + frame * 20_000);
        }
    }

    #[test]
    fn a_drag_shows_the_page_it_uncovers() {
        let mut pager = Pager::new(0, 7, WIDTH);
        pager.handle(&GestureEvent::DragStart(drag(-20, 0, 0.0)), 0);
        pager.handle(&GestureEvent::DragMove(drag(-100, 5, 0.0)), 0);
        assert_eq!(
            pager.view(),
            PagerView {
                page: 0,
                wipe: Slab::following(-100).map(|slab| Wipe { to: 1, slab }),
            }
        );
        pager.handle(&GestureEvent::DragMove(drag(60, 0, 0.0)), 0);
        assert_eq!(pager.view().wipe.map(|wipe| wipe.to), Some(6));
    }

    #[test]
    fn a_long_drag_moves_on_and_a_short_one_springs_back() {
        let mut pager = Pager::new(0, 7, WIDTH);
        pager.handle(&GestureEvent::DragStart(drag(-20, 0, 0.0)), 0);
        pager.handle(&GestureEvent::DragEnd(drag(-200, 0, 0.0)), 0);
        assert!(pager.is_moving());
        settle(&mut pager, 0);
        assert_eq!(pager.page(), 1);
        assert!(!pager.is_moving());

        pager.handle(&GestureEvent::DragStart(drag(20, 0, 0.0)), 0);
        pager.handle(&GestureEvent::DragEnd(drag(60, 0, 0.0)), 0);
        settle(&mut pager, 0);
        assert_eq!(pager.page(), 1);
        assert_eq!(pager.view().wipe, None);
    }

    #[test]
    fn a_flick_moves_on_however_short() {
        let mut pager = Pager::new(0, 7, WIDTH);
        pager.handle(&GestureEvent::DragStart(drag(20, 0, 0.0)), 0);
        pager.handle(&GestureEvent::DragEnd(drag(40, 0, 900.0)), 0);
        settle(&mut pager, 0);
        assert_eq!(pager.page(), 6);
    }

    #[test]
    fn the_settle_lands_after_a_fixed_time() {
        let mut pager = Pager::new(0, 7, WIDTH);
        pager.handle(&GestureEvent::DragStart(drag(-20, 0, 0.0)), 0);
        pager.handle(&GestureEvent::DragEnd(drag(-200, 0, 0.0)), 0);
        let land = Micros::from(LAND_STEPS) * STEP;
        pager.step(land - 1);
        assert!(pager.is_moving());
        assert_eq!(pager.view().page, 0);
        pager.step(land);
        assert!(!pager.is_moving());
        assert_eq!(pager.page(), 1);
    }

    #[test]
    fn a_vertical_drag_is_left_alone() {
        let mut pager = Pager::new(3, 7, WIDTH);
        pager.handle(&GestureEvent::DragStart(drag(5, -30, 0.0)), 0);
        pager.handle(&GestureEvent::DragMove(drag(200, -40, 0.0)), 0);
        assert_eq!(pager.view().wipe, None);
        pager.handle(&GestureEvent::DragEnd(drag(200, -40, 0.0)), 0);
        assert_eq!(pager.page(), 3);
    }

    #[test]
    fn landing_during_a_settle_completes_it() {
        let mut pager = Pager::new(0, 7, WIDTH);
        pager.advance(true, 0);
        pager.step(10_000);
        pager.handle(&GestureEvent::Down(Point::new(10, 10)), 10_000);
        assert_eq!(pager.page(), 1);
        assert!(!pager.is_moving());
    }

    #[test]
    fn a_row_stops_at_its_ends() {
        let mut pager = Pager::row(0, 2, WIDTH);
        pager.handle(&GestureEvent::DragStart(drag(20, 0, 0.0)), 0);
        pager.handle(&GestureEvent::DragMove(drag(200, 0, 0.0)), 0);
        assert_eq!(pager.view().wipe, None);
        pager.handle(&GestureEvent::DragEnd(drag(200, 0, 900.0)), 0);
        settle(&mut pager, 0);
        assert_eq!(pager.page(), 0);
        pager.handle(&GestureEvent::DragStart(drag(-20, 0, 0.0)), 0);
        pager.handle(&GestureEvent::DragEnd(drag(-200, 0, 0.0)), 0);
        settle(&mut pager, 0);
        assert_eq!(pager.page(), 1);
    }

    #[test]
    fn advance_goes_one_page_either_way() {
        let mut pager = Pager::new(0, 7, WIDTH);
        pager.advance(false, 0);
        assert_eq!(pager.view().wipe.map(|wipe| wipe.to), Some(6));
        settle(&mut pager, 0);
        assert_eq!(pager.page(), 6);
    }
}
