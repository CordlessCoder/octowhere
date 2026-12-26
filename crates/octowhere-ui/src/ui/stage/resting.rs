//! The screen timeout and the levels it steps through, the power key, waking, and powering off.

use super::{Key, MINUTE, Stage, Touch, TouchGesture, Update, lists::Lists, surface::Surface};
use octowhere_sound::Cue;

use crate::ui::{
    always_on,
    gesture::{GestureEvent, Micros},
    group::view::Request,
    help::{self, Answer, Help},
    power_off::{self, PowerOff},
    rest::{self, Fade, Rest},
    screens::Screen,
    second::{Effects, Page, Store},
};

/// How long without a cover report before another cover is a new hand. The controller does not
/// always report the hand lifting, and a held hand repeats its report up to about 180 ms apart.
/// Covering again after lifting took about 350 ms.
pub(super) const COVER_REARM: Micros = 260_000;

/// How the screen showed before the power key or a notice woke it, to go back to.
#[derive(Clone, Copy, Debug)]
pub(super) struct Prior {
    pub(super) rest: Rest,
    /// The display's level then.
    level: u8,
    /// When that was, so that a dim or darkening resumes with the time it had left.
    at: Micros,
}

/// What the power key opens over everything else. It takes every touch until it closes.
pub(super) struct Modal {
    pub(super) page: ModalPage,
    /// The last touch, or when it came fully into view, whichever is later.
    since: Micros,
    pub(super) prior: Prior,
}

pub(super) enum ModalPage {
    Help(Help),
    PowerOff(PowerOff),
}

impl Modal {
    /// Restarts the time left before it closes itself.
    pub(super) fn touched(&mut self, now: Micros) {
        self.since = self.since.max(now);
    }

    /// When it closes itself, or the board powers off once that is confirmed.
    pub(super) fn due(&self) -> Micros {
        match &self.page {
            ModalPage::Help(help) => self.since + help.timeout(),
            ModalPage::PowerOff(power_off) => match power_off.confirmed() {
                Some(confirmed) => confirmed + power_off::SHUT,
                None => self.since + power_off::TIMEOUT,
            },
        }
    }
}

impl Stage {
    /// How the screen shows now.
    pub(super) fn prior(&self, now: Micros) -> Prior {
        Prior {
            rest: self.rest,
            level: self.shown_level,
            at: now,
        }
    }

    /// Whether `touch` is a hand newly covering the screen, rather than one still held there.
    pub(super) fn new_cover(&mut self, touch: Touch, now: Micros) -> bool {
        let fresh = self
            .covered_at
            .is_none_or(|at| now.saturating_sub(at) >= COVER_REARM);
        match touch {
            Touch::Cover => self.covered_at = Some(now),
            // A finger means the hand has gone. A report without one does not: the controller
            // sends unreadable reports while a hand is held, and those arrive as no contacts.
            Touch::Contacts(contacts) if contacts.iter().any(Option::is_some) => {
                self.covered_at = None;
            }
            Touch::Contacts(_) | Touch::Lifted(_) | Touch::Gesture(_) => {}
        }
        touch == Touch::Cover && fresh
    }

    /// Acts on the power key. A short press rests the screen, or wakes it, and closes the help
    /// page and the power-off confirmation; a long one wakes the screen onto the help page.
    pub(super) fn press(&mut self, key: Key, now: Micros, update: &mut Update) {
        if self
            .power_off()
            .is_some_and(|power_off| power_off.confirmed().is_some())
        {
            return;
        }
        // Either press ends a pairing before it rests the screen or asks to power off.
        if let Some((Page::Group(flow), _)) = &mut self.page {
            flow.interrupt(&self.mesh, &mut update.mesh);
        }
        let prior = self.prior(now);
        let resting = prior.rest != Rest::Awake;
        if resting {
            self.wake(now, update);
        }
        match key {
            Key::Short => {
                let covered = self.modal.is_some();
                if covered {
                    self.close_modal();
                }
                if !resting {
                    let showed = (!covered).then(|| self.surface());
                    self.sleep(showed, now, update);
                }
            }
            Key::Long if self.modal.is_none() => {
                self.drop_drag(now);
                let shown = match prior.rest {
                    Rest::AlwaysOn | Rest::Off => self.entry_from,
                    Rest::Dimmed { .. } | Rest::Darkening { .. } => now + rest::UNDIM_FADE,
                    Rest::Awake => now,
                };
                self.open_help(prior, shown, now);
            }
            Key::Long => {
                if let Some(Modal {
                    page: ModalPage::Help(help),
                    ..
                }) = &mut self.modal
                {
                    help.again();
                }
            }
        }
    }

    /// Acts on the BOOT key, which has no behaviour designed yet.
    #[expect(clippy::unused_self, reason = "the BOOT key's behaviour goes here")]
    pub(super) fn press_boot(&self, _key: Key) {}

    /// Rests the screen at once, on the always-on face or off, without the timeout's dim.
    /// `showed` is as [`enter_always_on`](Self::enter_always_on) takes it.
    pub(super) fn sleep(&mut self, showed: Option<Surface>, now: Micros, update: &mut Update) {
        // With no dim shown first, the always-on face follows the stored level rather than one
        // still being edited.
        self.level = self.peripherals.brightness;
        if self.peripherals.always_on.is_on() {
            self.enter_always_on(showed, now, update);
        } else {
            self.enter(Rest::Off, now, update);
        }
    }

    /// Rests the screen on the always-on face, by the way there from `showed`, or in one cut with
    /// none: from the help page and the power-off confirmation, which lay over something else.
    fn enter_always_on(&mut self, showed: Option<Surface>, now: Micros, update: &mut Update) {
        // The drawer closes, but its list is still to leave.
        let drawer = core::mem::take(&mut self.drawer_list);
        self.enter(Rest::AlwaysOn, now, update);
        let Some(done) = showed.and_then(|from| self.settle_to_rest(from, now)) else {
            return;
        };
        if showed == Some(Surface::Drawer) {
            self.drawer_left = drawer;
        }
        if let Some(level) = update.brightness
            && level < self.shown_level
        {
            // What leaves does so at the level it showed at.
            update.brightness = None;
            self.fade_to(level, 0, done);
        }
    }

    /// Moves the screen to `to`. Every change of rest goes through here.
    ///
    /// A wake restarts the timeout, and a finger down as it wakes does nothing else. From a dim
    /// it fades back up over what shows. From the always-on face or off it shows what lay
    /// under them, at the stored level at once, when the panel is out of sleep;
    /// [`wake`](Self::wake) moves on to a face from there.
    ///
    /// A dim or darkening begun at `since` fades on for the time it has left. The always-on
    /// face and off come at once, and take away what would show over the face or wake to the
    /// panel again.
    pub(super) fn enter(&mut self, to: Rest, now: Micros, update: &mut Update) {
        let from = core::mem::replace(&mut self.rest, to);
        match to {
            Rest::Awake if from == Rest::Awake => {}
            Rest::Awake => {
                self.drawer_left = Lists::default();
                self.restart(now);
                self.swallowed = self.raw_touch[0].is_some();
                if !matches!(from, Rest::AlwaysOn | Rest::Off) {
                    self.fade_to(self.level, rest::UNDIM_FADE, now);
                    return;
                }
                self.entry_from = now;
                if from == Rest::Off {
                    update.display_on = Some(true);
                    self.entry_from += rest::PANEL_WAKE;
                    self.shift.advance(now);
                }
                self.drawn_always_on = None;
                self.level = self.peripherals.brightness;
                self.changed.make_full();
                self.fade_to(self.level, 0, self.entry_from);
            }
            Rest::Dimmed { since } => {
                self.fade_on(rest::dim_level(self.level), rest::DIM_FADE, since, now);
            }
            Rest::Darkening { since } => self.fade_on(0, rest::OFF_FADE, since, now),
            Rest::AlwaysOn | Rest::Off => {
                self.drop_drag(now);
                self.close_drawer();
                self.cut = None;
                (self.toast, self.toast_left) = (None, None);
                self.fade = None;
                if to == Rest::AlwaysOn {
                    self.drawn_always_on = None;
                    // The notice went, but the face still has the arc.
                    self.overlay = Lists::default();
                    update.brightness = Some(self.peripherals.always_on.level(self.level));
                } else {
                    update.brightness = Some(0);
                    update.display_on = Some(false);
                }
            }
        }
    }

    /// What the help page is drawn from.
    fn help_context(&self, now: Micros) -> help::Context<'_> {
        help::Context {
            mesh: &self.mesh,
            messages: self.messages.as_deref(),
            gnss: &self.peripherals.gnss,
            brightness: self.peripherals.brightness,
            breath: self.breath,
            now,
            font: &self.renderer,
        }
    }

    /// Opens the help page over a screen that showed as `prior`, in view from `shown`.
    pub(super) fn open_help(&mut self, prior: Prior, shown: Micros, now: Micros) {
        self.cut = None;
        self.hold_toast();
        self.modal = Some(Modal {
            page: ModalPage::Help(Help::default()),
            since: shown,
            prior,
        });
        self.build_help(now);
        self.changed.make_full();
    }

    /// Builds what the help page shows, and damages what of it changed.
    fn build_help(&mut self, now: Micros) {
        let mut list = self.help_list.blank();
        let Some(help) = self.help() else {
            return;
        };
        help.view(&mut list, &self.help_context(now));
        self.help_list.show(Some(list));
        self.help_list.damage(&self.renderer, &mut self.changed);
    }

    /// Steps what the power key opened, which holds the timeout.
    pub(super) fn step_modal(&mut self, now: Micros, touch: Option<Touch>, update: &mut Update) {
        self.restart(now);
        if self.raw_touch[0].is_none() {
            self.swallowed = false;
        }
        let event = self.gesture(touch, now);
        let cover = touch.is_some_and(|touch| self.new_cover(touch, now));
        if self.raw_touch[0].is_some()
            && let Some(modal) = &mut self.modal
        {
            modal.touched(now);
        }
        if self.help().is_some() {
            self.step_help(event, cover, now, update);
        } else {
            self.step_power_off(event, cover, now, update);
        }
    }

    fn step_help(&mut self, event: GestureEvent, cover: bool, now: Micros, update: &mut Update) {
        if matches!(event, GestureEvent::Down(_)) {
            self.end_cut();
        }
        if self.help().is_some_and(Help::called) {
            self.step_toast(&event, now, update);
        } else if matches!(event, GestureEvent::Down(_)) {
            self.on_toast = false;
        }
        if self.toast_tapped(&event, now) {
            // The drawer opens at the event in place of the page, by a cut of its own.
            self.modal = None;
            self.help_list = Lists::default();
            self.forget_drawn();
            self.build_drawer(now);
            self.track_overlay(now);
            self.step_cut(now);
            self.step_fade(now, update);
            return;
        }
        let event = if self.on_toast {
            GestureEvent::None
        } else {
            event
        };
        let Some(mut modal) = self.modal.take() else {
            return;
        };
        let ModalPage::Help(help) = &mut modal.page else {
            return;
        };
        let context = self.help_context(now);
        let slides = help.step(&context);
        let answer = if cover || now >= modal.since + help.timeout() {
            Answer::Cancel
        } else {
            help.handle(&event, &context)
        };
        self.fading |= slides;
        let mut effects = Effects::default();
        match answer {
            Answer::Cancel => {
                self.cancel_modal(modal.prior, now, update);
                // What happened while the page showed, which wakes the screen again.
                if let Some(id) = self.held_toast.take() {
                    self.announce(id, now, update);
                    self.fading |= self.toast.is_some();
                }
                self.step_fade(now, update);
                return;
            }
            Answer::PowerOff => {
                self.hold_toast();
                self.close_modal();
                self.modal = Some(Modal {
                    page: ModalPage::PowerOff(PowerOff::default()),
                    since: now,
                    prior: modal.prior,
                });
                self.step_fade(now, update);
                return;
            }
            Answer::Call => {
                effects.mesh = Some(Request::Help);
                self.ring(Cue::HelpCalled, now, update);
            }
            Answer::CallOff => effects.mesh = Some(Request::HelpOver),
            Answer::FullBrightness => {
                self.fade = None;
                effects.store = Some(Store::Brightness(u8::MAX));
            }
            Answer::Stay => {}
        }
        self.modal = Some(modal);
        self.breathing = true;
        self.flood_from(&effects, now);
        self.apply(effects, update);
        self.build_help(now);
        self.track_overlay(now);
        self.step_cut(now);
        self.step_fade(now, update);
    }

    /// Takes what the power key opened away from over whatever it showed over.
    pub(super) fn close_modal(&mut self) {
        self.modal = None;
        self.help_list = Lists::default();
        self.cut = None;
        self.forget_drawn();
    }

    /// Closes what the power key opened, and rests the screen again as it was.
    fn cancel_modal(&mut self, prior: Prior, now: Micros, update: &mut Update) {
        self.close_modal();
        self.rest_again(prior, now, update);
        self.step_always_on(now);
    }

    fn step_power_off(
        &mut self,
        event: GestureEvent,
        cover: bool,
        now: Micros,
        update: &mut Update,
    ) {
        // After the answer, so that a cancel turns a fade back before it moves on.
        self.answer_power_off(event, cover, now, update);
        if !self.in_contact()
            && let Some(id) = self.held_toast.take()
        {
            self.announce(id, now, update);
            // This step has gone past drawing it.
            self.fading |= self.toast.is_some();
        }
        self.step_fade(now, update);
    }

    fn answer_power_off(
        &mut self,
        event: GestureEvent,
        cover: bool,
        now: Micros,
        update: &mut Update,
    ) {
        let Some(modal) = &mut self.modal else {
            return;
        };
        let (prior, due) = (modal.prior, now >= modal.due());
        let ModalPage::PowerOff(power_off) = &mut modal.page else {
            return;
        };
        if power_off.confirmed().is_some() {
            if self.powered_off {
                return;
            }
            if due {
                self.powered_off = true;
                update.power_off = true;
                update.brightness = Some(0);
                update.display_on = Some(false);
            } else {
                self.fading = true;
                if power_off.step(now) {
                    self.changed.make_full();
                }
            }
            return;
        }
        let before = power_off.clone();
        let answer = if cover || due {
            power_off::Answer::Cancel
        } else {
            power_off.handle(&event, now)
        };
        let changed = *power_off != before;
        match answer {
            power_off::Answer::Stay if changed => self.changed.add(power_off::SLIDER),
            power_off::Answer::Stay => {}
            power_off::Answer::Cancel => {
                self.cancel_modal(prior, now, update);
            }
            power_off::Answer::Confirm => {
                self.fade = None;
                self.fading = true;
                self.ring(Cue::PowerOff, now, update);
                self.changed.make_full();
            }
        }
    }

    /// Puts the screen back the way it showed before the power key woke it. A dim or darkening
    /// comes back at the level it had reached and carries on with the time it had left.
    pub(super) fn rest_again(&mut self, prior: Prior, now: Micros, update: &mut Update) {
        let to = match prior.rest {
            Rest::Awake => return,
            Rest::AlwaysOn | Rest::Off => return self.sleep(None, now, update),
            Rest::Dimmed { since } => Rest::Dimmed {
                since: now - (prior.at - since),
            },
            Rest::Darkening { since } => Rest::Darkening {
                since: now - (prior.at - since),
            },
        };
        self.shown_level = prior.level;
        update.brightness = Some(prior.level);
        self.enter(to, now, update);
    }

    /// Forgets what each screen showed, so the next step redraws in full.
    pub(super) fn forget_drawn(&mut self) {
        self.drawn = None;
        self.changed.make_full();
    }

    /// Restarts the timeout timer.
    pub(super) fn restart(&mut self, now: Micros) {
        self.active_since = now;
        self.heading_anchor = self.peripherals.compass.heading_decidegrees;
        self.calibration_anchor = self.peripherals.compass.calibration_percent;
    }

    /// Whether a face that asks for the compass to be turned has seen it turn: the calibration
    /// got further.
    pub(super) fn calibration_moved(&mut self, face_shows: bool) -> bool {
        let percent = self.peripherals.compass.calibration_percent;
        // One started again counts from where it is.
        self.calibration_anchor = self.calibration_anchor.min(percent);
        face_shows
            && matches!(self.screen, Screen::Compass | Screen::Members)
            && percent > self.calibration_anchor
    }

    /// Whether the compass shows and its heading has turned far enough to count as use.
    pub(super) fn heading_moved(&mut self, face_shows: bool) -> bool {
        let heading = self.peripherals.compass.heading_decidegrees;
        if !face_shows || !matches!(self.screen, Screen::Compass | Screen::Members) {
            return false;
        }
        match (self.heading_anchor, heading) {
            (Some(anchor), Some(heading)) => {
                rest::heading_apart(anchor, heading) > rest::HEADING_RESTART
            }
            (None, Some(_)) => {
                self.heading_anchor = heading;
                false
            }
            _ => false,
        }
    }

    /// Wakes the screen on a contact, and takes a dimmed screen on to rest. Returns whether the
    /// screen rests, so nothing else steps. A cover while dimmed is dropped from `touch`.
    pub(super) fn step_rest(
        &mut self,
        now: Micros,
        contact: bool,
        touch: &mut Option<Touch>,
        update: &mut Update,
    ) -> bool {
        let double_tapped = self.watches_for_wake() && self.double_tapped(*touch, now);
        match self.rest {
            Rest::Awake => return false,
            Rest::Dimmed { .. } | Rest::Darkening { .. } if contact => {
                self.wake(now, update);
                return false;
            }
            Rest::Dimmed { since } if now.saturating_sub(since) >= rest::DIM_HOLD => {
                if self.peripherals.always_on.is_on() {
                    self.enter_always_on(Some(self.surface()), now, update);
                } else {
                    self.enter(Rest::Darkening { since: now }, now, update);
                    return false;
                }
            }
            Rest::Darkening { since } if now.saturating_sub(since) >= rest::OFF_FADE => {
                self.enter(Rest::Off, now, update);
            }
            Rest::Dimmed { .. } | Rest::Darkening { .. } => {
                if *touch == Some(Touch::Cover) {
                    *touch = None;
                }
                return false;
            }
            Rest::AlwaysOn | Rest::Off if double_tapped => {
                self.wake(now, update);
                return false;
            }
            Rest::AlwaysOn | Rest::Off => {}
        }
        self.step_always_on(now);
        self.step_fade(now, update);
        true
    }

    /// Whether `touch` is the second tap of a double tap on the resting screen.
    pub(super) fn double_tapped(&mut self, touch: Option<Touch>, now: Micros) -> bool {
        if touch != Some(Touch::Gesture(TouchGesture::Tap)) {
            return false;
        }
        match self.rest_tap.take() {
            Some(first) if now.saturating_sub(first) <= rest::DOUBLE_TAP => true,
            _ => {
                self.rest_tap = Some(now);
                false
            }
        }
    }

    /// Works out what the always-on face shows, while the screen rests on it. It must run in
    /// every step that leaves the screen there, or that step draws the face under it.
    pub(super) fn step_always_on(&mut self, now: Micros) {
        if self.rest != Rest::AlwaysOn {
            return;
        }
        // The battery moves with the minute's redraw rather than waking the panel on its own.
        // A stopped or unreadable clock has no minute to redraw on, so the stage's clock marks
        // its minutes instead.
        if self.overlay.list().is_none() || self.drawn_arc != self.arc() {
            self.track_overlay(now);
        }
        let clock = &self.peripherals.clock;
        let (battery, taken) = self.shown_battery;
        let minute = now / MINUTE;
        let held = always_on::View::of(clock, battery);
        let redraw = self.drawn_always_on.as_ref() != Some(&held);
        if redraw || (held.is_still() && taken / MINUTE != minute) {
            self.shown_battery = (self.peripherals.battery, now);
            let view = always_on::View::of(clock, self.peripherals.battery);
            if self.drawn_always_on.as_ref() != Some(&view) {
                self.drawn_always_on = Some(view);
                self.changed.make_full();
                self.shift.advance(now);
            }
        }
        self.step_cut(now);
    }

    /// Wakes the screen for the user, by a contact, a double tap or the key. From the always-on
    /// face or off it wakes onto the face that showed, which builds in, or from
    /// the panel or a page onto the clock face. The level comes back to the stored one, so an unsaved
    /// brightness goes with any other edit.
    pub(super) fn wake(&mut self, now: Micros, update: &mut Update) {
        let hidden = matches!(self.rest, Rest::AlwaysOn | Rest::Off);
        self.roused = self.drawn_always_on.take();
        self.enter(Rest::Awake, now, update);
        if !hidden {
            return;
        }
        if self.page.is_some() || !self.sheet.is_closed() {
            self.show(Screen::Clock);
        } else {
            self.face(self.screen);
        }
        match self.screen {
            Screen::Members => self.scan_members(self.entry_from),
            Screen::Clock => _ = self.build_clock(self.entry_from, now),
            Screen::Compass => self.ring_compass(now),
        }
    }

    /// Fades from the level that shows to `to`, starting at `start`.
    pub(super) fn fade_to(&mut self, to: u8, duration: Micros, start: Micros) {
        self.fade = Some(Fade {
            from: self.shown_level,
            to,
            start,
            duration,
        });
    }

    /// Fades on to `to` from now for what is left of a fade of `duration` begun at `since`.
    pub(super) fn fade_on(&mut self, to: u8, duration: Micros, since: Micros, now: Micros) {
        let elapsed = now - since;
        self.fade = None;
        if elapsed < duration {
            self.fade_to(to, duration - elapsed, now);
        }
    }

    pub(super) fn step_fade(&mut self, now: Micros, update: &mut Update) {
        let Some(fade) = self.fade else {
            return;
        };
        let level = fade.level(now);
        if level != self.shown_level {
            update.brightness = Some(level);
        }
        if fade.done(now) {
            self.fade = None;
        }
    }
}
