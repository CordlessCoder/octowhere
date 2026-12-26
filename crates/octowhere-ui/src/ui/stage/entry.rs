//! When the accents of the faces start as each settles into view, and how far each has come.

use super::{Stage, surface::Surface};
use crate::ui::{
    charging, clock_screen,
    compass_screen::{self, Accents, Mode},
    gesture::Micros,
    motion::ring::Follow,
    rest::Rest,
    screens::Screen,
};

/// How long each of the compass's accents takes when its state changes. The icon's modules land a
/// row per `ICON_ROW`.
pub(super) const ICON_ROW: Micros = 30_000;
/// A settings page's icon builds as the compass's does, and its hint takes this.
pub(super) const HINT_REVEAL: Micros = 160_000;
pub(super) const CAPTION_REVEAL: Micros = 120_000;
pub(super) const DIAL_SWEEP: Micros = 170_000;
pub(super) const COMPASS_TEXTURE_SETTLE: Micros = 400_000;
/// A heading back from HOLD LEVEL within this shows the dial at once, so tilting through
/// vertical does not replay anything.
pub(super) const LEVEL_GRACE: Micros = 750_000;

/// The compass page since it settled.
pub(super) struct CompassSettled {
    pub(super) times: CompassTimes,
    /// The state shown, with the value it had when that state began.
    pub(super) shown: Mode,
    /// When the change of state running started, and the state it left.
    pub(super) change: Option<(Micros, Mode)>,
    pub(super) ring: Follow,
}

/// When each of the compass's accents started, or starts. `None` shows it whole at once.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct CompassTimes {
    pub(super) icon: Option<Micros>,
    pub(super) caption: Option<Micros>,
    pub(super) dial: Option<Micros>,
    pub(super) texture: Option<Micros>,
}

/// When each of the clock face's accents starts after the page settles. The icon's modules land
/// a row per step, and the reveals run over their durations.
pub(super) const CLOCK_ENTRY: ClockTimes<Micros> = ClockTimes {
    icon: 60_000,
    label: 100_000,
    plate: 160_000,
    zone: 240_000,
    scatter: 0,
    battery: 160_000,
};
pub(super) const CLOCK_ICON_BUILD: Micros = 150_000;
pub(super) const CLOCK_SCATTER_BLOOM: Micros = 120_000;
pub(super) const CLOCK_BATTERY_RISE: Micros = 80_000;
pub(super) const CLOCK_LABEL_REVEAL: Micros = 120_000;
pub(super) const CLOCK_PLATE_REVEAL: Micros = 120_000;
pub(super) const CLOCK_ZONE_REVEAL: Micros = 160_000;
/// The hour rail opens with the zone line, a cell each side at a steady rate.
pub(super) const CLOCK_RAIL_REVEAL: Micros = 400_000;
/// A time that a fix or a zone change replaces, rather than one that ticks, types in again:
/// the hours, minutes and seconds over the first duration, and the date line after a delay.
pub(super) const CLOCK_TIME_REVEAL: Micros = 180_000;
pub(super) const CLOCK_DATE_DELAY: Micros = 120_000;
pub(super) const CLOCK_DATE_REVEAL: Micros = 160_000;
/// How far, in seconds, the shown time may drift from the time elapsed since it last changed
/// before it counts as replaced. Readings are whole seconds, taken up to about 250 ms late.
pub(super) const CLOCK_TICK_SLACK: i64 = 2;

/// The clock page since it settled.
pub(super) struct ClockSettled {
    pub(super) times: ClockTimes,
    pub(super) shown: clock_screen::Keys,
    /// The local time last shown, in seconds, and when it changed to that.
    pub(super) time: Option<(i64, Micros)>,
    /// When the time last began to type in again.
    pub(super) retyped: Option<Micros>,
}

/// When each of the clock face's accents started, or starts. `None` shows it whole at once.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ClockTimes<T = Option<Micros>> {
    pub(super) icon: T,
    pub(super) label: T,
    pub(super) plate: T,
    pub(super) zone: T,
    pub(super) scatter: T,
    pub(super) battery: T,
}

pub(super) fn texture_step(now: Micros, start: Option<Micros>) -> u8 {
    let Some(start) = start else {
        return 5;
    };
    match now.saturating_sub(start) {
        0 => 0,
        1..80_000 => 1,
        80_000..120_000 => 2,
        120_000..220_000 => 3,
        220_000..COMPASS_TEXTURE_SETTLE => 4,
        _ => 5,
    }
}

/// How far an accent that starts at `start` and takes `duration` has come, 0 to 255.
pub(super) fn progress(now: Micros, start: Option<Micros>, duration: Micros) -> u8 {
    match start {
        None => u8::MAX,
        Some(start) if now < start => 0,
        Some(start) => ((now - start).min(duration) * 255 / duration) as u8,
    }
}

/// How many rows of an icon's modules have landed, a row every `ICON_ROW` from `start`.
pub(super) fn rows_built(now: Micros, start: Option<Micros>) -> u8 {
    match start {
        None => 5,
        Some(start) if now < start => 0,
        Some(start) => ((now - start) / ICON_ROW + 1).min(5) as u8,
    }
}

impl Stage {
    /// Whether a page change is bringing `screen`.
    pub(super) fn wipes_to(&self, screen: Screen) -> bool {
        self.pager
            .view()
            .wipe
            .is_some_and(|wipe| Screen::ALL[wipe.to] == screen)
    }

    /// The clock face's accents with nothing left to come in, as a page change brings it.
    fn whole_clock(&self, now: Micros) -> clock_screen::Accents {
        let exposed = libm::roundf(self.charge.exposed(now) * 255.0) as u8;
        clock_screen::Accents {
            bands: if exposed > 0 {
                self.charge.phase(now)
            } else {
                charging::OPEN
            },
            exposed,
            breath: self.breath,
            ..clock_screen::Accents::FULL
        }
    }

    /// Shows `screen`, which a page change has brought whole, with no entry to run.
    pub(super) fn arrive(&mut self, screen: Screen, now: Micros) {
        match screen {
            Screen::Clock => self.settle_clock(now),
            Screen::Compass => {
                let compass = &self.peripherals.compass;
                self.compass_settled = Some(CompassSettled {
                    times: CompassTimes::default(),
                    shown: Mode::of(compass),
                    change: None,
                    ring: Follow::from(compass.calibration_percent),
                });
            }
            Screen::Members => {}
        }
    }

    /// Advances the compass page's builds and reveals to `now`, and returns how far each has
    /// come.
    pub(super) fn compass_accents(&mut self, now: Micros) -> Accents {
        if self.screen != Screen::Compass {
            self.compass_settled = None;
            self.level_since = None;
            return Accents::FULL;
        }
        if self.face_hidden() {
            // It stands whole behind whatever leaves it.
            self.arrive(Screen::Compass, now);
            return Accents::FULL;
        }
        let mode = Mode::of(&self.peripherals.compass);
        let CompassSettled {
            times,
            shown,
            change,
            ring,
        } = match &mut self.compass_settled {
            Some(settled) => settled,
            None => {
                // The ring builds the face in: a calibration's lands as far as it has come, and
                // any other closes, into the dial if there is a heading.
                let from = now.max(self.entry_from);
                let mut ring = Follow::from(0);
                match mode {
                    Mode::Calibrating(percent) => _ = ring.fill(percent, from),
                    Mode::Heading(_) | Mode::HoldLevel => ring.close(from),
                    Mode::NoData | Mode::Interference(_) => {}
                }
                self.compass_settled.insert(CompassSettled {
                    times: CompassTimes::default(),
                    shown: mode,
                    change: None,
                    ring,
                })
            }
        };
        if !shown.same_state(mode) {
            let from_now = |start: Option<Micros>| Some(start.map_or(now, |start| start.max(now)));
            if mode == Mode::NoData {
                (times.icon, times.caption) = (None, None);
                *change = None;
            } else {
                if *shown == Mode::NoData {
                    times.texture = Some(now);
                }
                // Back from HOLD LEVEL within the grace, the dial and icon show at once.
                let quick = *shown == Mode::HoldLevel
                    && mode.heading().is_some()
                    && self
                        .level_since
                        .is_some_and(|since| now.saturating_sub(since) < LEVEL_GRACE);
                if !quick {
                    times.icon = from_now(times.icon);
                    if mode.heading().is_some() && shown.heading().is_none() {
                        times.dial = from_now(times.dial);
                    }
                }
                if compass_screen::caption(*shown).0 != compass_screen::caption(mode).0 {
                    times.caption = from_now(times.caption);
                }
                // A change still running gives way: the new one starts from the state shown.
                *change = Some((now, *shown));
            }
            if mode == Mode::HoldLevel && shown.heading().is_some() {
                self.level_since = Some(now);
            } else if mode != Mode::HoldLevel {
                self.level_since = None;
            }
            let calibrated = matches!(shown, Mode::Calibrating(_));
            match mode {
                Mode::Heading(_) if calibrated => {
                    // The ring closes into the dial, and brings the rest of the heading with it.
                    ring.close(now);
                    (times.icon, times.caption, times.dial) = (None, None, None);
                }
                Mode::HoldLevel if calibrated => ring.close(now),
                Mode::NoData | Mode::Interference(_) => ring.stop(),
                _ => {}
            }
            *shown = mode;
        }
        let fresh = match mode {
            Mode::Calibrating(percent) => ring.fill(percent, now),
            _ => 0,
        };
        let running = change.map_or(compass_screen::Change::NONE, |(start, from)| {
            compass_screen::Change::at(from, mode, now.saturating_sub(start))
        });
        if running.done() {
            *change = None;
        }
        let entry = Accents {
            icon_rows: rows_built(now, times.icon),
            caption: progress(now, times.caption, CAPTION_REVEAL),
            dial: progress(now, times.dial, DIAL_SWEEP),
            texture: texture_step(now, times.texture),
            change: running,
            fresh,
            closing: ring.closing(now),
        };
        self.fading |= entry != Accents::FULL;
        entry
    }

    /// Advances the clock face's builds and reveals to `now`, and returns how far each has come.
    pub(super) fn advance_clock_accents(&mut self, now: Micros) -> clock_screen::Accents {
        use clock_screen::Accents;
        if self.screen != Screen::Clock {
            self.clock_settled = None;
            let comes = self.wipes_to(Screen::Clock);
            return if comes {
                self.whole_clock(now)
            } else {
                Accents::FULL
            };
        }
        if self.face_hidden() {
            // It stands whole behind whatever leaves it.
            self.arrive(Screen::Clock, now);
            return self.whole_clock(now);
        }
        let keys = clock_screen::Keys::of(&self.peripherals.clock);
        let time = clock_screen::shown_time(&self.peripherals.clock);
        let types_in = self.clock_types_in;
        let settled = match &mut self.clock_settled {
            Some(settled) => settled,
            None => {
                let from = now.max(self.entry_from);
                let start = |delay: Micros| Some(from + delay);
                let mut times = ClockTimes {
                    icon: start(CLOCK_ENTRY.icon),
                    label: start(CLOCK_ENTRY.label),
                    plate: start(CLOCK_ENTRY.plate),
                    zone: start(CLOCK_ENTRY.zone),
                    scatter: start(CLOCK_ENTRY.scatter),
                    battery: start(CLOCK_ENTRY.battery),
                };
                if keys.mode == clock_screen::Mode::NoData {
                    // A fault shows at once.
                    (times.icon, times.label) = (None, None);
                }
                if core::mem::take(&mut self.clock_builds_gauge) {
                    self.charge.enter(from + CLOCK_ENTRY.battery);
                    times.battery = None;
                }
                self.clock_settled.insert(ClockSettled {
                    times,
                    shown: keys.clone(),
                    time: time.map(|time| (time, now)),
                    retyped: (types_in && time.is_some()).then_some(now),
                })
            }
        };
        if types_in {
            self.clock_types_in = false;
        }
        let ClockSettled { times, shown, .. } = settled;
        if *shown != keys {
            if keys.mode == clock_screen::Mode::NoData {
                // A fault shows at once.
                *times = ClockTimes::default();
            } else {
                // The icon rebuilds on any change of state, the label on a change of text, and
                // the plate and the zone name together on any change of zone. One the entry has
                // not reached yet shows the new text when it gets there.
                let restart = |start: &mut Option<Micros>, at: Micros| {
                    if start.is_none_or(|start| start <= now) {
                        *start = Some(at);
                    }
                };
                if shown.mode != keys.mode {
                    restart(&mut times.icon, now);
                }
                if shown.mode.label() != keys.mode.label() {
                    restart(&mut times.label, now);
                }
                if (&shown.plate, shown.zone) != (&keys.plate, keys.zone)
                    && times.plate.is_none_or(|start| start <= now)
                {
                    times.plate = Some(now);
                    restart(
                        &mut times.zone,
                        now + (CLOCK_ENTRY.zone - CLOCK_ENTRY.plate),
                    );
                }
            }
            *shown = keys;
        }
        if time != settled.time.map(|(time, _)| time) {
            let replaced = match (time, settled.time) {
                (None, _) => false,
                (Some(_), None) => true,
                (Some(time), Some((was, since))) => {
                    let elapsed = ((now - since) / 1_000_000) as i64;
                    (time - was - elapsed).abs() > CLOCK_TICK_SLACK
                }
            };
            // Dashes and faults replace the time at once.
            settled.retyped = if replaced {
                Some(now)
            } else {
                settled.retyped.filter(|_| time.is_some())
            };
            settled.time = time.map(|time| (time, now));
        }
        let times = &settled.times;
        let retyped = settled.retyped;
        let icon = 1.0
            - libm::powf(
                1.0 - f32::from(progress(now, times.icon, CLOCK_ICON_BUILD)) / 255.0,
                3.0,
            );
        let exposed = libm::roundf(self.charge.exposed(now) * 255.0) as u8;
        let lit = matches!(
            self.rest,
            Rest::Awake | Rest::Dimmed { .. } | Rest::Darkening { .. }
        );
        let entry = Accents {
            icon_rows: libm::roundf(5.0 * icon) as u8,
            label: progress(now, times.label, CLOCK_LABEL_REVEAL),
            plate: progress(now, times.plate, CLOCK_PLATE_REVEAL),
            zone: progress(now, times.zone, CLOCK_ZONE_REVEAL),
            rail: progress(now, times.zone, CLOCK_RAIL_REVEAL),
            scatter: progress(now, times.scatter, CLOCK_SCATTER_BLOOM),
            battery: progress(now, times.battery, CLOCK_BATTERY_RISE),
            time: progress(now, retyped, CLOCK_TIME_REVEAL),
            date: progress(
                now,
                retyped.map(|start| start + CLOCK_DATE_DELAY),
                CLOCK_DATE_REVEAL,
            ),
            bands: if exposed > 0 {
                self.charge.phase(now)
            } else {
                charging::OPEN
            },
            exposed,
            breath: self.breath,
        };
        self.fading |= entry
            != Accents {
                bands: entry.bands,
                exposed: entry.exposed,
                breath: entry.breath,
                ..Accents::FULL
            };
        // What covers the face, but for help, stands still.
        self.breathing |=
            self.rest == Rest::Awake && matches!(self.surface(), Surface::Face(Screen::Clock));
        self.gauge_moving |= lit && self.faces_show() && self.charge.is_moving(now);
        entry
    }
}
