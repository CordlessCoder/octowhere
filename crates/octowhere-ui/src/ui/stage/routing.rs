//! Where each touch goes: the pager, the panel and its grid, the drawer, or the page that is open.

use embedded_graphics::prelude::Point;
use octowhere_sound::{Cue, Sound, Volume};

use super::{Stage, Touch, Update, cut::From};
use crate::ui::{
    clock::{ZoneMode, ZoneState},
    drawer::Drawer,
    gesture::{Drag, GestureEvent, Micros},
    group::{self, Flow},
    motion::wipe,
    pager::Pager,
    panel::{self, Cell},
    picker::Picker,
    rest::{AlwaysOn, Timeout},
    screens::{DEFAULT_BRIGHTNESS, Screen},
    settings::{self, Chooser, Effects, Next, Page, Store},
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
                self.open_drawer(Drawer::new()).write_to(to);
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
                self.open_drawer(Drawer::at_event(id, &self.events));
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
                effects,
            );
            if let (GestureEvent::Tap(point), true) = (*event, flow.level() > level) {
                self.flood_tap(point, wipe::SETTINGS, now);
            }
            self.group_exit(exit, now, effects);
            return;
        }
        if let Some((page, _)) = &mut self.page {
            let next = page.handle(event, &self.peripherals, now, effects);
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
                self.sheet.pages.finish();
                self.grid.handle(event, now);
            }
            GestureEvent::DragStart(drag) => {
                let route = self.route_for(&drag);
                self.route = Some(route);
                if route == Route::Drawer {
                    self.open_drawer(Drawer::new());
                }
                self.drag(event, now);
            }
            GestureEvent::DragMove(_) | GestureEvent::DragEnd(_) | GestureEvent::Dropped => {
                self.drag(event, now);
            }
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

    /// Passes a drag on to the pages it moves, until it ends.
    pub(super) fn drag(&mut self, event: &GestureEvent, now: Micros) {
        if let Some(pages) = self.dragged() {
            pages.handle(event, now);
        }
        if matches!(event, GestureEvent::DragEnd(_) | GestureEvent::Dropped) {
            self.route = None;
        }
    }

    /// The pages the drag in progress moves.
    fn dragged(&mut self) -> Option<&mut Pager> {
        match self.route? {
            Route::Pager => Some(&mut self.pager),
            Route::Sheet => Some(&mut self.sheet.pages),
            Route::Drawer => Some(&mut self.drawer_sheet.pages),
            Route::Grid => Some(&mut self.grid),
            Route::Nowhere => None,
        }
    }

    /// Ends the contact in progress as what it is on goes away or something opens over it, putting
    /// back what it moved. A finger still down does nothing more until it lifts.
    pub(super) fn drop_contact(&mut self, now: Micros) {
        self.swallowed = self.raw_touch[0].is_some();
        let event = self.gesture.drop_contact();
        // Nothing acts on it, so it has no effects.
        let mut effects = Effects::default();
        if self.drawer.is_some() {
            self.route_drawer(&event, now, &mut effects);
        } else {
            self.route_event(&event, now, &mut effects);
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
        let Some(cell) = panel::cell_at(point, self.grid.page()) else {
            return;
        };
        let page = match cell {
            Cell::Zone => Page::Picker(Picker::new(&self.peripherals)),
            Cell::Brightness => {
                Page::Brightness(settings::Brightness::new(self.peripherals.brightness))
            }
            Cell::Timeout => Page::Choose(Chooser::timeout(self.peripherals.timeout)),
            Cell::AlwaysOn => Page::Choose(Chooser::always_on(self.peripherals.always_on)),
            Cell::Group => Page::Group(Flow::group()),
            Cell::Name => Page::Group(Flow::name(&self.mesh)),
            Cell::Device => Page::Device(settings::Device::default()),
            Cell::Compass if self.peripherals.compass.calibration_percent >= 100 => {
                Page::Group(Flow::recalibrate())
            }
            Cell::Compass => {
                self.recalibrate(now, effects);
                return;
            }
        };
        self.open_page(page, From::Row(cell.bounds()), now);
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
        self.drop_contact(now);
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
