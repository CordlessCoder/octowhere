//! Single-contact gestures from raw touch samples: taps, and drags with their velocity.

use embedded_graphics_core::geometry::Point;

/// Microseconds on any monotonic clock.
pub type Micros = u64;

/// Travel on either axis, in pixels, beyond which a contact is a drag rather than a tap.
pub const TAP_SLOP: i32 = 16;
/// A contact that stays inside the tap slop this long is a press.
pub const PRESS: Micros = 50_000;
/// A press that leaves the tap slop is still a tap if it lifts before a report this long after
/// it left, and its drag starts only on that report: a finger's last reports before it lifts can
/// be a key's width from where it pressed (`design/DECISIONS.md` 36).
pub const LIFT_ROLL: Micros = 40_000;
/// Velocity is measured over the samples in this trailing window.
pub const VELOCITY_WINDOW: Micros = 80_000;
/// How long after a lift is reported the contact counts as lifted. The controller reports a
/// fast-moving finger lifted mid-drag and finds it again up to about 25 ms later.
pub const LIFT_GRACE: Micros = 30_000;
/// How long a contact goes without a report before it counts as lifted anyway. A finger that
/// leaves the panel while moving fast can go without a lift report. A finger held still has
/// gone up to about 100 ms between reports.
pub const SILENT_LIFT: Micros = 150_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub start: Point,
    pub current: Point,
    /// Pixels per second over [`VELOCITY_WINDOW`], x then y.
    pub velocity: (f32, f32),
    /// How long the contact had lasted when it reached `current`.
    pub lasted: Micros,
}

impl Drag {
    #[must_use]
    pub fn offset(&self) -> Point {
        self.current - self.start
    }

    /// Whether it has gone at least as far across as down or up. Taken at the drag's start, it
    /// says which axis the drag is on.
    #[must_use]
    pub fn is_horizontal(&self) -> bool {
        let offset = self.offset();
        offset.x.abs() >= offset.y.abs()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GestureEvent {
    None,
    /// Contact landed. Every contact starts with this, and ends with `Tap`, `DragEnd` or `Dropped`.
    Down(Point),
    /// Contact left the tap slop. A press's drag starts on its first report [`LIFT_ROLL`] after
    /// it left. Later movement is reported as `DragMove`.
    DragStart(Drag),
    DragMove(Drag),
    /// Contact lifted after a drag, at the last position it touched.
    DragEnd(Drag),
    /// Contact lifted without starting a drag, reported where it landed.
    Tap(Point),
    /// Contact ended by what it was on going away, or by something opening over it. It acts on
    /// nothing, and what it held goes back.
    Dropped,
}

const HISTORY: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    /// Inside the tap slop.
    #[default]
    Still,
    /// A press that left the slop at this time, not yet reported as a drag.
    Leaving(Micros),
    Dragging,
}

#[derive(Clone, Copy, Debug, Default)]
struct Contact {
    start: Point,
    landed: Micros,
    phase: Phase,
    /// The most recent samples with a position, newest at `history[newest]`.
    history: [(Point, Micros); HISTORY],
    newest: usize,
    len: usize,
    /// When a lift was reported, if no contact has been reported since.
    lifted: Option<Micros>,
}

impl Contact {
    fn push(&mut self, position: Point, now: Micros) {
        self.newest = (self.newest + 1) % HISTORY;
        self.history[self.newest] = (position, now);
        self.len = (self.len + 1).min(HISTORY);
    }

    fn current(&self) -> Point {
        self.history[self.newest].0
    }

    fn velocity(&self) -> (f32, f32) {
        let (newest, newest_time) = self.history[self.newest];
        let mut oldest = (newest, newest_time);
        for back in 1..self.len {
            let sample = self.history[(self.newest + HISTORY - back) % HISTORY];
            if newest_time - sample.1 > VELOCITY_WINDOW {
                break;
            }
            oldest = sample;
        }
        let elapsed = (newest_time - oldest.1) as f32 / 1e6;
        if elapsed <= 0.0 {
            return (0.0, 0.0);
        }
        let travel = newest - oldest.0;
        (travel.x as f32 / elapsed, travel.y as f32 / elapsed)
    }

    fn drag(&self) -> Drag {
        Drag {
            start: self.start,
            current: self.current(),
            velocity: self.velocity(),
            lasted: self.history[self.newest].1 - self.landed,
        }
    }
}

/// Feed it every report the controller writes, with or without contact, and nothing else:
/// velocity comes from the sample times, so repeating a stale report would read as the finger
/// holding still. On a step without a report, call [`GestureTracker::expire`] instead, which
/// ends a contact whose lift came due.
#[derive(Clone, Copy, Debug, Default)]
pub struct GestureTracker {
    contact: Option<Contact>,
}

impl GestureTracker {
    /// Whether a contact is in progress, including one waiting out [`LIFT_GRACE`]. The caller
    /// keeps reading touch until this is false, or the contact never ends.
    #[must_use]
    pub fn in_contact(&self) -> bool {
        self.contact.is_some()
    }

    /// When a reported lift ends the contact, unless a contact is reported first.
    #[must_use]
    pub fn lift_due(&self) -> Option<Micros> {
        self.contact?.lifted.map(|lifted| lifted + LIFT_GRACE)
    }

    /// Ends the contact, if there is one, without it having lifted.
    pub fn drop_contact(&mut self) -> GestureEvent {
        self.contact
            .take()
            .map_or(GestureEvent::None, |_| GestureEvent::Dropped)
    }

    /// Ends the contact if its lift is due.
    pub fn expire(&mut self, now: Micros) -> GestureEvent {
        if self.lift_due().is_none_or(|due| now < due) {
            return GestureEvent::None;
        }
        let Some(contact) = self.contact.take() else {
            return GestureEvent::None;
        };
        if contact.phase == Phase::Dragging {
            GestureEvent::DragEnd(contact.drag())
        } else {
            GestureEvent::Tap(contact.start)
        }
    }

    /// Takes a lift report, with where the finger was last found if the report says. A position
    /// the tracker has not seen, from a report the caller missed, moves the contact there first.
    pub fn lift(&mut self, last: Option<Point>, now: Micros) -> GestureEvent {
        let Some(contact) = &mut self.contact else {
            return GestureEvent::None;
        };
        let moved = contact.lifted.is_none() && last.is_some_and(|last| last != contact.current());
        let event = match last {
            Some(last) if moved => self.moved(last, now, true),
            _ => GestureEvent::None,
        };
        if let Some(contact) = &mut self.contact {
            contact.lifted.get_or_insert(now);
        }
        if event == GestureEvent::None {
            self.expire(now)
        } else {
            event
        }
    }

    /// A contact reported after its lift came due still continues it, since it may have
    /// arrived while the caller was busy and before the deadline.
    pub fn update(&mut self, position: Option<Point>, now: Micros) -> GestureEvent {
        match (position, &mut self.contact) {
            (Some(position), None) => {
                let mut contact = Contact {
                    start: position,
                    landed: now,
                    ..Contact::default()
                };
                contact.push(position, now);
                self.contact = Some(contact);
                GestureEvent::Down(position)
            }
            (Some(position), Some(contact)) => {
                contact.lifted = None;
                self.moved(position, now, false)
            }
            (None, Some(_)) => self.lift(None, now),
            (None, None) => GestureEvent::None,
        }
    }

    /// Moves the contact to `position`. A lift's own position never starts a drag that a press
    /// is holding back.
    fn moved(&mut self, position: Point, now: Micros, lifting: bool) -> GestureEvent {
        let Some(contact) = &mut self.contact else {
            return GestureEvent::None;
        };
        contact.push(position, now);
        let offset = position - contact.start;
        let outside = offset.x.abs() > TAP_SLOP || offset.y.abs() > TAP_SLOP;
        match contact.phase {
            Phase::Dragging => GestureEvent::DragMove(contact.drag()),
            Phase::Still if !outside => GestureEvent::None,
            Phase::Still if now - contact.landed >= PRESS => {
                contact.phase = Phase::Leaving(now);
                GestureEvent::None
            }
            Phase::Leaving(left) if lifting || now - left < LIFT_ROLL => GestureEvent::None,
            Phase::Still | Phase::Leaving(_) => {
                contact.phase = Phase::Dragging;
                GestureEvent::DragStart(contact.drag())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Micros = 20_000;

    fn run(tracker: &mut GestureTracker, samples: &[Option<(i32, i32)>]) -> Vec<GestureEvent> {
        samples
            .iter()
            .enumerate()
            .map(|(index, sample)| {
                tracker.update(
                    sample.map(|(x, y)| Point::new(x, y)),
                    index as Micros * FRAME,
                )
            })
            .collect()
    }

    #[test]
    fn a_short_contact_is_a_tap_where_it_landed() {
        let mut tracker = GestureTracker::default();
        let events = run(
            &mut tracker,
            &[Some((100, 200)), Some((104, 196)), None, None, None],
        );
        assert_eq!(events[0], GestureEvent::Down(Point::new(100, 200)));
        assert_eq!(events[1..4], [GestureEvent::None; 3]);
        assert_eq!(events[4], GestureEvent::Tap(Point::new(100, 200)));
        assert!(!tracker.in_contact());
    }

    #[test]
    fn a_drag_reports_start_moves_and_end_with_velocity() {
        let mut tracker = GestureTracker::default();
        let events = run(
            &mut tracker,
            &[
                Some((300, 200)),
                Some((280, 200)),
                Some((260, 200)),
                Some((240, 200)),
                None,
                None,
                None,
            ],
        );
        assert!(matches!(
            events[1],
            GestureEvent::DragStart(drag)
                if drag.offset() == Point::new(-20, 0) && drag.lasted == FRAME
        ));
        assert!(matches!(events[3], GestureEvent::DragMove(_)));
        let GestureEvent::DragEnd(end) = events[6] else {
            panic!("expected a drag end, got {:?}", events[6]);
        };
        assert_eq!(end.current, Point::new(240, 200));
        // 20 px per 20 ms sample; the lift samples carry no position and neither slow nor
        // lengthen it.
        assert!((end.velocity.0 + 1000.0).abs() < 1.0);
        assert_eq!(end.velocity.1, 0.0);
        assert_eq!(end.lasted, 3 * FRAME);
    }

    /// The last contact in `docs/logs/touch/finger-hold-lift-2026-09-24.log`: a tap held still
    /// for 198 ms, then 13 and 34 px to the left in the last two reports before the lift.
    #[test]
    fn the_recorded_tap_that_rolls_as_it_lifts_is_a_tap_where_it_landed() {
        let mut tracker = GestureTracker::default();
        let landed = Point::new(290, 241);
        let mut reports: Vec<_> = [
            0, 20, 47, 66, 80, 90, 100, 110, 120, 130, 140, 150, 160, 170, 198,
        ]
        .map(|ms| (ms, Some(landed)))
        .to_vec();
        reports.extend([
            (218, Some(Point::new(277, 240))),
            (230, Some(Point::new(256, 238))),
            (262, None),
        ]);
        for (ms, report) in reports {
            let event = tracker.update(report, ms * 1_000);
            assert!(
                matches!(event, GestureEvent::None | GestureEvent::Down(_)),
                "{event:?} at {ms} ms"
            );
        }
        let due = tracker.lift_due().unwrap();
        assert_eq!(tracker.expire(due), GestureEvent::Tap(landed));
    }

    #[test]
    fn a_press_that_goes_on_moving_starts_its_drag_a_lift_roll_after_it_left() {
        fn at(tracker: &mut GestureTracker, ms: Micros, x: i32) -> GestureEvent {
            tracker.update(Some(Point::new(x, 100)), ms * 1_000)
        }
        let mut tracker = GestureTracker::default();
        at(&mut tracker, 0, 100);
        assert_eq!(at(&mut tracker, PRESS / 1_000, 100), GestureEvent::None);
        let left = PRESS / 1_000 + 10;
        assert_eq!(at(&mut tracker, left, 120), GestureEvent::None);
        assert_eq!(
            at(&mut tracker, left + LIFT_ROLL / 1_000 - 1, 140),
            GestureEvent::None
        );
        let GestureEvent::DragStart(drag) = at(&mut tracker, left + LIFT_ROLL / 1_000, 160) else {
            panic!("expected the drag to start");
        };
        assert_eq!(drag.start, Point::new(100, 100));
        assert_eq!(drag.current, Point::new(160, 100));
        tracker.update(None, (left + 50) * 1_000);
        let due = tracker.lift_due().unwrap();
        assert!(matches!(tracker.expire(due), GestureEvent::DragEnd(_)));
    }

    #[test]
    fn a_lift_found_further_off_during_the_roll_is_still_a_tap() {
        let mut tracker = GestureTracker::default();
        tracker.update(Some(Point::new(100, 100)), 0);
        tracker.update(Some(Point::new(100, 100)), PRESS);
        tracker.update(Some(Point::new(80, 100)), PRESS + 10_000);
        let late = PRESS + 10_000 + LIFT_ROLL;
        assert_eq!(
            tracker.lift(Some(Point::new(40, 100)), late),
            GestureEvent::None
        );
        assert_eq!(
            tracker.expire(late + LIFT_GRACE),
            GestureEvent::Tap(Point::new(100, 100))
        );
    }

    #[test]
    fn a_finger_that_stops_before_lifting_has_no_velocity() {
        let mut tracker = GestureTracker::default();
        let mut samples = vec![Some((100, 100)), Some((140, 100)), Some((180, 100))];
        samples.extend([Some((180, 100)); 6]);
        samples.extend([None; 3]);
        let events = run(&mut tracker, &samples);
        let GestureEvent::DragEnd(end) = events.last().copied().unwrap() else {
            panic!("expected a drag end");
        };
        assert_eq!(end.velocity, (0.0, 0.0));
    }

    #[test]
    fn a_contact_reported_within_the_grace_continues() {
        let mut tracker = GestureTracker::default();
        let events = run(&mut tracker, &[Some((100, 100)), None, Some((101, 100))]);
        assert_eq!(events[1..], [GestureEvent::None; 2]);
        assert!(tracker.in_contact());
    }

    #[test]
    fn a_lift_ends_the_contact_once_the_grace_runs_out() {
        let mut tracker = GestureTracker::default();
        tracker.update(Some(Point::new(100, 100)), 0);
        tracker.update(None, 10_000);
        tracker.update(None, 20_000);
        assert_eq!(tracker.lift_due(), Some(10_000 + LIFT_GRACE));
        assert_eq!(tracker.expire(10_000 + LIFT_GRACE - 1), GestureEvent::None);
        assert_eq!(
            tracker.expire(10_000 + LIFT_GRACE),
            GestureEvent::Tap(Point::new(100, 100))
        );
        assert!(!tracker.in_contact());
        assert_eq!(tracker.lift_due(), None);
    }

    #[test]
    fn a_contact_reported_once_the_lift_is_due_continues() {
        let mut tracker = GestureTracker::default();
        tracker.update(Some(Point::new(100, 100)), 0);
        tracker.update(None, 10_000);
        let late = 10_000 + LIFT_GRACE + FRAME;
        assert_eq!(
            tracker.update(Some(Point::new(101, 100)), late),
            GestureEvent::None
        );
        assert_eq!(tracker.lift_due(), None);
    }

    #[test]
    fn a_lift_from_a_position_not_yet_seen_moves_there_first() {
        let mut tracker = GestureTracker::default();
        tracker.update(Some(Point::new(300, 200)), 0);
        tracker.update(Some(Point::new(250, 200)), 10_000);
        let GestureEvent::DragMove(drag) = tracker.lift(Some(Point::new(190, 200)), 30_000) else {
            panic!("expected the lift to move the drag");
        };
        assert_eq!(drag.current, Point::new(190, 200));
        assert_eq!(tracker.lift_due(), Some(30_000 + LIFT_GRACE));
        let GestureEvent::DragEnd(end) = tracker.expire(30_000 + LIFT_GRACE) else {
            panic!("expected a drag end");
        };
        assert_eq!(end.current, Point::new(190, 200));
    }

    #[test]
    fn a_lift_where_the_finger_was_last_seen_moves_nothing() {
        let mut tracker = GestureTracker::default();
        tracker.update(Some(Point::new(300, 200)), 0);
        tracker.update(Some(Point::new(250, 200)), 10_000);
        assert_eq!(
            tracker.lift(Some(Point::new(250, 200)), 20_000),
            GestureEvent::None
        );
        let GestureEvent::DragEnd(end) = tracker.expire(20_000 + LIFT_GRACE) else {
            panic!("expected a drag end");
        };
        assert!((end.velocity.0 + 5000.0).abs() < 1.0, "{:?}", end.velocity);
    }

    #[test]
    fn a_contact_after_the_grace_is_a_new_one() {
        let mut tracker = GestureTracker::default();
        tracker.update(Some(Point::new(100, 100)), 0);
        tracker.update(None, 10_000);
        let now = 10_000 + LIFT_GRACE;
        assert_eq!(tracker.expire(now), GestureEvent::Tap(Point::new(100, 100)));
        assert_eq!(
            tracker.update(Some(Point::new(300, 100)), now),
            GestureEvent::Down(Point::new(300, 100))
        );
    }

    #[test]
    fn a_drag_that_returns_to_its_start_is_still_a_drag() {
        let mut tracker = GestureTracker::default();
        let events = run(
            &mut tracker,
            &[
                Some((100, 100)),
                Some((160, 100)),
                Some((100, 100)),
                None,
                None,
                None,
            ],
        );
        assert!(matches!(events[5], GestureEvent::DragEnd(_)));
    }
}
