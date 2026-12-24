//! Where each touch goes: the pager, the panel and its grid, the drawer, or the page that is open.

use embedded_graphics::prelude::Point;
use octowhere_sound::{Cue, Sound, Volume};

use super::{Stage, Touch, Update};
use crate::{
    board,
    ui::{
        clock::{ZoneMode, ZoneState},
        drawer::Drawer,
        ease::Ease,
        gesture::{Drag, GestureEvent, Micros},
        group::{self, Flow},
        panel::{self, Cell},
        picker::Picker,
        rest::{AlwaysOn, Timeout},
        screens::{DEFAULT_BRIGHTNESS, Screen},
        second::{self, Effects, Next, Page, Store},
    },
};

/// A release faster than this, in pixels per second, scrolls the grid on in its direction.
pub(super) const SNAP_FLICK: f32 = 600.0;

/// Where the drag in progress goes, decided when it leaves the tap slop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Route {
    Pager,
    Sheet,
    Grid,
    /// The drawer's travel up over the faces.
    Drawer,
    Nowhere,
}

/// The same drag seen upside down, so that the drawer's travel up is the panel's travel down.
pub(super) fn mirrored(drag: &Drag) -> Drag {
    let flip = |point: Point| Point::new(point.x, board::LCD_HEIGHT as i32 - point.y);
    Drag {
        start: flip(drag.start),
        current: flip(drag.current),
        velocity: (drag.velocity.0, -drag.velocity.1),
        lasted: drag.lasted,
    }
}

/// The grid's sideways scroll, in pixels, and its motion.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Grid {
    pub(super) scroll: i32,
    /// The scroll when the current drag started.
    pub(super) grabbed: Option<i32>,
    /// Easing from one scroll to another, since a time.
    pub(super) snap: Option<(i32, i32, Micros)>,
}

impl Grid {
    pub(super) fn finish(&mut self) {
        if let Some((_, to, _)) = self.snap.take() {
            self.scroll = to;
        }
    }

    pub(super) fn snap_to(&mut self, to: i32, now: Micros) {
        self.snap = (to != self.scroll).then_some((self.scroll, to, now));
    }

    pub(super) fn step(&mut self, now: Micros) {
        let Some((from, to, start)) = self.snap else {
            return;
        };
        let (scroll, arrived) = Ease::new(from as f32, to, start).at(now);
        self.scroll = libm::roundf(scroll) as i32;
        if arrived {
            self.snap = None;
        }
    }
}

impl Stage {
    /// Closes the drawer and opens the group screens over the faces at `flow`.
    pub(super) fn open_group(&mut self, flow: Flow, now: Micros, effects: &mut Effects) {
        self.close_drawer();
        if let Some((mut page, _)) = self.page.take() {
            if let Page::Group(flow) = &mut page {
                flow.interrupt(&self.mesh, &mut effects.mesh);
            }
            page.discard(effects);
        }
        self.sheet.set(true);
        self.page = Some((Page::Group(flow), now));
    }

    /// Follows where the group screens go: back to the panel, or to a removal's request in the
    /// drawer.
    pub(super) fn group_exit(&mut self, exit: group::Exit, now: Micros) {
        match exit {
            group::Exit::Stay => {}
            group::Exit::Panel => self.page = None,
            group::Exit::Write(to) => {
                self.page = None;
                self.sheet.set(false);
                let mut drawer = Drawer::new();
                drawer.keep_draft(self.kept_draft.take());
                drawer.write_to(to);
                self.drawer = Some(drawer);
                self.drawer_sheet.go(true, now);
            }
            group::Exit::Find(device) => {
                self.page = None;
                self.sheet.set(false);
                self.find(device);
            }
            group::Exit::Request(key) => {
                // Checked as it is tapped: the request it names, ended or not, or none.
                let Some(id) = self.events.removal(key).map(|event| event.id) else {
                    if let Some((Page::Group(flow), _)) = &mut self.page {
                        flow.request_gone();
                    }
                    return;
                };
                self.events.read(id);
                self.page = None;
                self.sheet.set(false);
                let mut drawer = Drawer::at_event(id, &self.events);
                drawer.keep_draft(self.kept_draft.take());
                self.drawer = Some(drawer);
                self.drawer_sheet.go(true, now);
            }
        }
    }

    /// What this step's report, or its absence, makes of the contact.
    pub(super) fn gesture(&mut self, touch: Option<Touch>, now: Micros) -> GestureEvent {
        match touch {
            Some(_) if self.swallowed => GestureEvent::None,
            Some(Touch::Gesture(_)) => self.gesture.expire(now),
            Some(Touch::Lifted(last)) => self.gesture.lift(Some(last), now),
            Some(_) => self.gesture.update(self.raw_touch[0], now),
            None => self.gesture.expire(now),
        }
    }

    /// Sends a gesture to what it acts on: the pager or the panel's travel on the faces, the
    /// grid on the open panel, or the screen the panel opened.
    pub(super) fn route_event(
        &mut self,
        event: &GestureEvent,
        now: Micros,
        effects: &mut Effects,
        update: &mut Update,
    ) {
        if let Some((Page::Group(flow), _)) = &mut self.page {
            let exit = flow.handle(
                event,
                &self.mesh,
                &mut self.group_memory,
                now,
                &self.renderer,
                &mut effects.mesh,
            );
            self.group_exit(exit, now);
            return;
        }
        if let Some((page, _)) = &mut self.page {
            let next = page.handle(event, &self.peripherals, effects);
            match next {
                Next::Stay => {}
                Next::Panel => self.page = None,
                Next::Open(page) => self.page = Some((*page, now)),
                Next::ReplayStartUp(replay) => self.replay_startup(replay, now),
            }
            return;
        }
        match *event {
            GestureEvent::Down(_) => {
                self.route = None;
                if self.sheet.is_closed() {
                    self.pager.handle(event, now);
                }
                self.sheet.finish();
                self.grid.finish();
            }
            GestureEvent::DragStart(drag) => {
                let route = self.route_for(&drag);
                self.route = Some(route);
                match route {
                    Route::Pager => self.pager.handle(event, now),
                    Route::Drawer => {
                        let mut drawer = Drawer::new();
                        drawer.keep_draft(self.kept_draft.take());
                        self.drawer = Some(drawer);
                        self.drawer_sheet.grab(&mirrored(&drag));
                    }
                    Route::Sheet => self.sheet.grab(&drag),
                    Route::Grid => {
                        self.grid.grabbed = Some(self.grid.scroll);
                        self.grid.scroll =
                            (self.grid.scroll - drag.offset().x).clamp(0, panel::MAX_SCROLL);
                    }
                    Route::Nowhere => {}
                }
            }
            GestureEvent::DragMove(drag) => match self.route {
                Some(Route::Pager) => self.pager.handle(event, now),
                Some(Route::Sheet) => self.sheet.drag(&drag),
                Some(Route::Drawer) => self.drawer_sheet.drag(&mirrored(&drag)),
                Some(Route::Grid) => {
                    if let Some(from) = self.grid.grabbed {
                        self.grid.scroll = (from - drag.offset().x).clamp(0, panel::MAX_SCROLL);
                    }
                }
                _ => {}
            },
            GestureEvent::DragEnd(drag) => match self.route.take() {
                Some(Route::Pager) => self.pager.handle(event, now),
                Some(Route::Sheet) => self.sheet.release(&drag, now),
                Some(Route::Drawer) => self.drawer_sheet.release(&mirrored(&drag), now),
                Some(Route::Grid) => self.release_grid(&drag, now),
                _ => {}
            },
            GestureEvent::Tap(point) => {
                if self.sheet.is_open() {
                    self.tap_panel(point, now, update);
                } else if self.sheet.is_closed()
                    && self.screen == Screen::Members
                    && !self.pager.is_moving()
                {
                    self.tap_members(point, now);
                }
            }
            GestureEvent::None => {}
        }
    }

    /// Lets go of the drag in progress where its gesture will not end it, putting what it moved
    /// back where it started.
    pub(super) fn drop_drag(&mut self, now: Micros) {
        match self.route.take() {
            Some(Route::Pager) => self.pager.cancel(now),
            Some(Route::Sheet) => self.sheet.cancel(now),
            Some(Route::Drawer) => self.drawer_sheet.cancel(now),
            Some(Route::Grid) => {
                if let Some(from) = self.grid.grabbed.take() {
                    self.grid.snap_to(from, now);
                }
            }
            Some(Route::Nowhere) | None => {}
        }
    }

    pub(super) fn route_for(&self, drag: &Drag) -> Route {
        let offset = drag.offset();
        if self.sheet.is_closed() {
            // Mostly downward opens the panel, mostly upward the drawer; anything else is the
            // pager's.
            if offset.y > 0 && offset.y >= 2 * offset.x.abs() {
                Route::Sheet
            } else if offset.y < 0 && -offset.y >= 2 * offset.x.abs() {
                Route::Drawer
            } else {
                Route::Pager
            }
        } else if self.sheet.is_open() {
            if offset.x.abs() >= offset.y.abs() {
                Route::Grid
            } else if offset.y < 0 {
                Route::Sheet
            } else {
                Route::Nowhere
            }
        } else {
            Route::Sheet
        }
    }

    /// Snaps the grid to a complete page, or follows a flick to the next one.
    pub(super) fn release_grid(&mut self, drag: &Drag, now: Micros) {
        self.grid.grabbed = None;
        let scroll = self.grid.scroll;
        let velocity = drag.velocity.0;
        let page = if velocity <= -SNAP_FLICK {
            scroll.div_euclid(panel::PAGE_WIDTH) + 1
        } else if velocity >= SNAP_FLICK {
            (scroll + panel::PAGE_WIDTH - 1).div_euclid(panel::PAGE_WIDTH) - 1
        } else {
            (scroll + panel::PAGE_WIDTH / 2).div_euclid(panel::PAGE_WIDTH)
        };
        self.grid
            .snap_to((page * panel::PAGE_WIDTH).clamp(0, panel::MAX_SCROLL), now);
    }

    pub(super) fn tap_panel(&mut self, point: Point, now: Micros, update: &mut Update) {
        let scroll = self.grid.scroll;
        let Some(cell) = panel::cell_at(point, scroll) else {
            return;
        };
        if !panel::in_view(cell.page(), scroll) {
            return;
        }
        let page = match cell {
            Cell::Zone => Page::Picker(Picker::new(&self.peripherals)),
            Cell::Brightness => {
                Page::Brightness(second::Brightness::new(self.peripherals.brightness))
            }
            Cell::Timeout => Page::Timeout(second::TimeoutChooser::new(self.peripherals.timeout)),
            Cell::AlwaysOn => {
                Page::AlwaysOn(second::AlwaysOnChooser::new(self.peripherals.always_on))
            }
            Cell::Group => Page::Group(Flow::group()),
            Cell::Name => Page::Group(Flow::name(&self.mesh)),
            Cell::Device => Page::Device(second::Device::default()),
            Cell::Compass => {
                update.recalibrate = true;
                // The motion task resets the calibration on its next sample; the panel and the
                // compass show it from now.
                let compass = &mut self.peripherals.compass;
                compass.calibration_percent = 0;
                compass.heading_decidegrees = None;
                self.face(Screen::Compass);
                self.sheet.go(false, now);
                return;
            }
        };
        self.page = Some((page, now));
    }

    /// Takes what a screen asked for into the update, and shows a stored setting at once.
    pub(super) fn apply(&mut self, effects: Effects, update: &mut Update) {
        if effects.mesh.is_some() {
            update.mesh = effects.mesh;
        }
        if let Some(level) = effects.brightness {
            self.level = level;
            update.brightness = Some(level);
        }
        let Some(store) = effects.store else {
            return;
        };
        let mut zone = self.peripherals.clock.zone();
        // Each save holds the display core, so one that changes nothing is not made.
        let unchanged = match store {
            Store::Brightness(level) => level == self.peripherals.brightness,
            Store::ManualZone(id) => zone.mode == ZoneMode::Manual && zone.zone == Some(id),
            Store::AutomaticZone => zone.mode == ZoneMode::Automatic,
            Store::Timeout(timeout) => timeout == self.peripherals.timeout,
            Store::AlwaysOn(choice) => choice == self.peripherals.always_on,
            Store::Sound(volume) => volume == self.peripherals.volume,
            Store::Clear => false,
        };
        if !unchanged {
            update.store = Some(store);
        }
        match store {
            Store::Brightness(level) => {
                self.peripherals.brightness = level;
                self.level = level;
                update.brightness = Some(level);
            }
            Store::ManualZone(id) => {
                zone = ZoneState {
                    mode: ZoneMode::Manual,
                    zone: Some(id),
                }
            }
            Store::AutomaticZone => zone.mode = ZoneMode::Automatic,
            Store::Timeout(timeout) => self.peripherals.timeout = timeout,
            Store::AlwaysOn(choice) => self.peripherals.always_on = choice,
            Store::Sound(volume) => {
                self.peripherals.volume = volume;
                // How loud it is, even when it was that already.
                update.sound = volume.decibels().map(|_| Sound {
                    cue: Cue::GroupMessage,
                    volume,
                });
            }
            Store::Clear => {
                zone = ZoneState {
                    mode: ZoneMode::Automatic,
                    zone: None,
                };
                self.peripherals.timeout = Timeout::default();
                self.peripherals.always_on = AlwaysOn::Off;
                self.peripherals.volume = Volume::default();
                self.peripherals.brightness = DEFAULT_BRIGHTNESS;
                self.level = DEFAULT_BRIGHTNESS;
                update.brightness = Some(DEFAULT_BRIGHTNESS);
            }
        }
        let clock = self.peripherals.clock;
        self.peripherals.clock = clock.read(clock.clock(), zone);
    }

    /// Returns to the clock face from anywhere, discarding any edit in progress.
    pub(super) fn go_home(&mut self, now: Micros, effects: &mut Effects) {
        self.close_drawer();
        if let Some((mut page, _)) = self.page.take() {
            if let Page::Group(flow) = &mut page {
                flow.interrupt(&self.mesh, &mut effects.mesh);
            }
            page.discard(effects);
            self.sheet.set(true);
        }
        self.drop_drag(now);
        if !self.sheet.is_closed() {
            self.face(Screen::Clock);
            self.sheet.go(false, now);
        } else {
            // The faces are a ring of three, so the clock is one page from either of the others.
            match Screen::ALL[self.pager.page()] {
                Screen::Clock => {}
                Screen::Compass => self.pager.advance(false, now),
                Screen::Members => self.pager.advance(true, now),
            }
        }
    }
}
