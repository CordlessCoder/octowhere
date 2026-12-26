//! The start-up sequence, and its replay from the settings.

use super::{
    Stage, Update,
    entry::{ClockSettled, ClockTimes},
};
use crate::ui::{
    clock_screen,
    gesture::Micros,
    motion::{self, build},
    screens::Screen,
    startup::{self, Phase, Replay, Report, Startup},
};

impl Stage {
    /// Steps the start-up sequence, with `touched` set when a fresh touch reading came in.
    /// Returns whether it still shows; once it has handed over, the rest of the step shows the
    /// clock face.
    pub(super) fn step_startup(
        &mut self,
        now: Micros,
        boot: Option<Report>,
        touched: bool,
        update: &mut Update,
    ) -> bool {
        let Some(startup) = &mut self.startup else {
            return false;
        };
        startup.begin(now);
        if let Some(report) = boot {
            startup.report(report, now);
        }
        let contact = touched && self.raw_touch[0].is_some();
        if contact {
            startup.touch(now);
        }
        let level = self.peripherals.brightness;
        let phase = startup.phase(now);
        let brightness = match phase {
            Phase::Done { entry, after_card } => {
                // A replay or a demonstration leaves the boot's own record.
                if let Some(finished) = self.startup.take().filter(Startup::is_boot) {
                    finished.forget_title();
                    self.last_boot = Some(finished);
                }
                self.startup_view = None;
                self.startup_due = None;
                // A finger still down came during the sequence, so it is not a gesture.
                self.swallowed = self.raw_touch[0].is_some();
                self.face(Screen::Clock);
                if !entry {
                    self.settle_clock(now);
                }
                self.roused = None;
                let builds = entry && self.build_clock(now, now);
                if builds {
                    // The gauge builds in too, once the big parts show.
                    let big = Micros::from(build::BIG) * motion::STEP;
                    self.charge.enter(now + big);
                }
                self.clock_types_in = after_card && !builds;
                self.clock_builds_gauge = entry && !builds;
                self.level = level;
                level
            }
            _ => startup.brightness(now, level),
        };
        if self.startup_level != Some(brightness) {
            self.startup_level = Some(brightness);
            update.brightness = Some(brightness);
        }
        self.ring_startup(phase, now, update);
        let Some(startup) = &self.startup else {
            return false;
        };
        self.startup_due = startup.next_change(now);
        let view = startup.view(now);
        match (self.startup_view, view) {
            (
                Some(startup::View::SelfTest {
                    cells: before,
                    scroll: was,
                    opening: None,
                }),
                Some(startup::View::SelfTest {
                    cells: after,
                    scroll: is,
                    opening: None,
                }),
            ) => {
                if was != is {
                    self.changed.add(startup::LIST);
                } else {
                    for (i, _) in before
                        .iter()
                        .zip(&after)
                        .enumerate()
                        .filter(|(_, (a, b))| a != b)
                    {
                        self.changed.add(startup::cell_bounds(i, is));
                    }
                }
                if before != after {
                    self.changed
                        .add(startup::counter_bounds(&self.renderer, &before));
                    self.changed
                        .add(startup::counter_bounds(&self.renderer, &after));
                }
            }
            (Some(startup::View::Identity(before)), Some(startup::View::Identity(after))) => {
                self.identity_marks.changes(
                    before,
                    after,
                    &self.peripherals.clock,
                    &mut self.changed,
                );
            }
            (before, after) if before != after => self.changed.make_full(),
            _ => {}
        }
        self.startup_view = view;
        true
    }

    /// Closes the panel and plays the start-up again: the identity and the card, or a
    /// demonstration of a part failing.
    pub(super) fn replay_startup(&mut self, replay: Replay, now: Micros) {
        let startup = match replay {
            Replay::Good => self.last_boot.clone().unwrap_or_default().replay(now),
            Replay::Failing(part) => Startup::demo(part, now),
        };
        self.cut = None;
        self.hold_toast();
        self.show(Screen::Clock);
        self.startup_due = startup.next_change(now);
        self.startup_view = startup.view(now);
        self.startup = Some(startup);
        // The start-up's own buffers need the lists' room.
        (self.front, self.back) = (None, None);
        self.forget_drawn();
    }

    /// Shows the clock face as though its entry had finished.
    pub(super) fn settle_clock(&mut self, now: Micros) {
        let time = clock_screen::shown_time(&self.peripherals.clock);
        self.clock_settled = Some(ClockSettled {
            times: ClockTimes::default(),
            shown: clock_screen::Keys::of(&self.peripherals.clock),
            time: time.map(|time| (time, now)),
            retyped: None,
        });
    }
}
