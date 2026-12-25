//! Where each touch goes: the pager, the panel and its grid, the drawer, or the page that is open.

use embedded_graphics::prelude::Point;
use octowhere_sound::{Cue, Sound, Volume};

use super::{Stage, Touch, Update, cut::From};
use crate::{
    board,
    ui::{
        clock::{ZoneMode, ZoneState},
        drawer::Drawer,
        gesture::{Drag, GestureEvent, Micros},
        group::{self, Flow},
        motion::wipe,
        panel::{self, Cell},
        picker::Picker,
        rest::{AlwaysOn, Timeout},
        screens::{DEFAULT_BRIGHTNESS, Screen},
        second::{self, Effects, Next, Page, Store},
    },
};

/// Where the drag in progress goes, decided when it leaves the tap slop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Route {
    Pager,
    Sheet,
    /// Between the panel's two pages.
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

impl Stage {
    /// Closes the drawer and opens the group screens over the faces at `flow`.
    pub(super) fn open_group(&mut self, flow: Flow, now: Micros, effects: &mut Effects) {
        self.close_drawer();
        self.leave_page(effects);
        self.sheet.set(true);
        self.page = Some((Page::Group(flow), now));
    }

    /// Takes away the page the panel opened, discarding an edit in progress and ending a pairing,
    /// whose peer would wait on it. Returns whether there was one.
    pub(super) fn leave_page(&mut self, effects: &mut Effects) -> bool {
        let Some((mut page, _)) = self.page.take() else {
            return false;
        };
        if let Page::Group(flow) = &mut page {
            flow.interrupt(&self.mesh, &mut effects.mesh);
        }
        page.discard(effects);
        true
    }

    /// Follows where the group screens go: back to the panel, or to a removal's request in the
    /// drawer.
    pub(super) fn group_exit(&mut self, exit: group::Exit, now: Micros, effects: &mut Effects) {
        match exit {
            group::Exit::Stay => {}
            group::Exit::Panel => self.back_to_panel(now),
            group::Exit::Recalibrate => {
                self.page = None;
                self.sheet.set(true);
                self.recalibrate(now, effects);
            }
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
            group::Exit::Face => {
                self.page = None;
                self.sheet.set(false);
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
    pub(super) fn route_event(&mut self, event: &GestureEvent, now: Micros, effects: &mut Effects) {
        if let Some((Page::Group(flow), _)) = &mut self.page {
            let level = flow.level();
            let exit = flow.handle(
                event,
                &self.mesh,
                &mut self.group_memory,
                now,
                &self.renderer,
                &mut effects.mesh,
            );
            if let (GestureEvent::Tap(point), true) = (*event, flow.level() > level) {
                self.flood_tap(point, wipe::SETTINGS, now);
            }
            self.group_exit(exit, now, effects);
            return;
        }
        if let Some((page, _)) = &mut self.page {
            let next = page.handle(event, &self.peripherals, effects);
            match next {
                Next::Stay => {}
                Next::Panel => self.back_to_panel(now),
                Next::Open(page) => {
                    self.page = Some((*page, now));
                    if let GestureEvent::Tap(point) = *event {
                        self.flood_tap(point, wipe::SETTINGS, now);
                    }
                }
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
                self.grid.handle(event, now);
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
                    Route::Grid => self.grid.handle(event, now),
                    Route::Nowhere => {}
                }
            }
            GestureEvent::DragMove(drag) => match self.route {
                Some(Route::Pager) => self.pager.handle(event, now),
                Some(Route::Sheet) => self.sheet.drag(&drag),
                Some(Route::Drawer) => self.drawer_sheet.drag(&mirrored(&drag)),
                Some(Route::Grid) => self.grid.handle(event, now),
                _ => {}
            },
            GestureEvent::DragEnd(drag) => match self.route.take() {
                Some(Route::Pager) => self.pager.handle(event, now),
                Some(Route::Sheet) => self.sheet.release(&drag, now),
                Some(Route::Drawer) => self.drawer_sheet.release(&mirrored(&drag), now),
                Some(Route::Grid) => self.grid.handle(event, now),
                _ => {}
            },
            GestureEvent::Tap(point) => {
                if self.sheet.is_open() {
                    self.tap_panel(point, now, effects);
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
            Some(Route::Grid) => self.grid.cancel(now),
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

    pub(super) fn tap_panel(&mut self, point: Point, now: Micros, effects: &mut Effects) {
        let scroll = self.panel_scroll();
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
            Cell::Compass if self.peripherals.compass.calibration_percent >= 100 => {
                Page::Group(Flow::recalibrate())
            }
            Cell::Compass => {
                self.recalibrate(now, effects);
                return;
            }
        };
        self.open_page(page, From::Row(cell.bounds(scroll)), now);
    }

    /// Starts the compass's calibration again, and closes the panel to the compass, which shows it.
    fn recalibrate(&mut self, now: Micros, effects: &mut Effects) {
        effects.recalibrate = true;
        // The motion task resets the calibration on its next sample; the panel and the compass
        // show it from now.
        let compass = &mut self.peripherals.compass;
        compass.calibration_percent = 0;
        compass.heading_decidegrees = None;
        self.face(Screen::Compass);
        self.arrive(Screen::Compass, now);
        self.sheet.go(false, now);
    }

    /// Takes what a screen asked for into the update, and shows a stored setting at once.
    pub(super) fn apply(&mut self, effects: Effects, update: &mut Update) {
        if effects.mesh.is_some() {
            update.mesh = effects.mesh;
        }
        update.recalibrate |= effects.recalibrate;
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
        if self.leave_page(effects) {
            self.sheet.set(true);
        }
        self.drop_drag(now);
        if !self.sheet.is_closed() {
            self.face(Screen::Clock);
            self.arrive(Screen::Clock, now);
            self.grid.finish();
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
