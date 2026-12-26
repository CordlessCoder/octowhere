//! The board under a simulator's stage: the readings its sensors would give, its keys and its
//! touch controller, handed to the stage when the firmware's tasks would.

use alloc::vec::Vec;

use embedded_graphics::prelude::Point;
use octowhere_ui::{
    tz::DATABASE,
    ui::{
        clock::{ClockState, ZoneMode, ZoneState},
        compass::{CompassSensor, CompassView},
        gesture::Micros,
        screens::{Battery, Gnss, GnssHealth},
        stage::{Input, Key, Motion, Sensors, Stage, Store, Touch, TouchGesture, Update},
        startup::{Outcome, Part, Report},
    },
};

/// The longest press the touch controller's gesture mode takes for a tap.
const TAP: Micros = 300_000;
/// The motion task's sample periods, fast while a compass screen shows.
const FAST_SAMPLE: Micros = 20_000;
const SLOW_SAMPLE: Micros = 250_000;
/// How often the other readings come again. The firmware's sensor task sends them every 250 ms.
const SENSOR_PERIOD: Micros = 1_000_000;
/// How long PWR or BOOT is held before it counts as a long press, and how long PWR to power the
/// board on, as the power controller is set to.
const KEY_LONG: Micros = 1_000_000;
const POWER_ON: Micros = 512_000;
/// How far the heading turns each step while it spins, in degrees.
const SPIN_STEP: f32 = 0.5;

/// The supplies a simulator offers: whether a battery is fitted, whether USB is in, and whether
/// the battery charges.
pub const SUPPLIES: [(bool, bool, bool); 3] = [
    (true, true, true),
    (true, false, false),
    (false, true, false),
];

/// The clock's states: whether GNSS has set it, whether it stopped, and whether it can be read.
pub const CLOCKS: [(bool, bool, bool); 4] = [
    (true, false, true),
    (false, false, true),
    (false, true, true),
    (false, false, false),
];
const CLOCK_UNREADABLE: usize = 3;

/// The clock's zones, and whether each was chosen by hand. `None` is automatic mode before any
/// fix.
pub const ZONES: [Option<(&str, ZoneMode)>; 4] = [
    None,
    Some(("Europe/Dublin", ZoneMode::Automatic)),
    Some(("America/New_York", ZoneMode::Manual)),
    Some(("Asia/Kolkata", ZoneMode::Manual)),
];

/// The receiver faulted, as [`Readings::receiver`] has it.
pub const RECEIVER_FAULTED: u8 = 4;

/// A cell's voltage at each level, roughly, between which [`millivolts`] interpolates.
const DISCHARGE: [(u8, u16); 6] = [
    (0, 3300),
    (10, 3600),
    (20, 3700),
    (50, 3800),
    (80, 3950),
    (100, 4150),
];

fn millivolts(percent: u8) -> u16 {
    let above = DISCHARGE
        .iter()
        .position(|&(at, _)| at >= percent)
        .unwrap_or(DISCHARGE.len() - 1)
        .max(1);
    let ((p0, v0), (p1, v1)) = (DISCHARGE[above - 1], DISCHARGE[above]);
    let along = u32::from(percent.clamp(p0, p1) - p0);
    (u32::from(v0) + u32::from(v1 - v0) * along / u32::from(p1 - p0)) as u16
}

/// What each part of the self-test reports and when, in ms from power-on, with `absent` not
/// answering, which boot gives up on at its deadline. The radio's check starts as GNSS's ends and
/// takes about 2 ms, as on the board.
#[must_use]
pub fn boot_reports(absent: Option<Part>) -> Vec<(Report, u64)> {
    /// When each part answers, and its deadline.
    const PARTS: [(Part, u64, u64); 7] = [
        (Part::Power, 150, 200),
        (Part::Clock, 250, 400),
        (Part::Touch, 500, 700),
        (Part::Motion, 600, 850),
        (Part::Magnet, 750, 1_000),
        (Part::Gnss, 1_300, 1_300),
        (Part::Radio, 1_302, 1_500),
    ];
    let mut reports: Vec<_> = PARTS
        .iter()
        .map(|&(part, answers, deadline)| {
            if absent == Some(part) {
                (Report::Decided(part, Outcome::NoReply), deadline)
            } else {
                (Report::Decided(part, Outcome::Answered), answers)
            }
        })
        .collect();
    reports.push((Report::Started(Part::Radio), 1_300));
    reports.sort_by_key(|&(_, at)| at);
    reports
}

/// The synthetic readings a simulator's controls set.
#[derive(Clone, Copy)]
pub struct Readings {
    pub heading: f32,
    pub spinning: bool,
    pub pitch: i32,
    pub roll: i32,
    pub calibration: u8,
    pub disturbed: bool,
    /// The screen stands too near vertical for a heading.
    pub upright: bool,
    /// The compass's sensor that has stopped.
    pub stopped: Option<CompassSensor>,
    /// Which of [`ZONES`] the clock shows, until the settings choose one.
    pub zone: usize,
    /// The zone the settings chose, which the sensor task reports from then on.
    pub chosen: Option<ZoneState>,
    /// Which of [`CLOCKS`] the clock reads.
    pub clock: usize,
    /// Which of [`SUPPLIES`] the power controller reports, and the battery's level, 0 to 100.
    pub supply: usize,
    pub level: u8,
    /// Whether GNSS has a fix, and where it places the device, in degrees × 10⁷.
    pub fix: bool,
    pub position: (i32, i32),
    /// The GNSS receiver: answering (0), being reset after it stopped with 0 to 2 resets failed
    /// (1 to 3), or faulted after three (4).
    pub receiver: u8,
    /// The part that did not answer the last start-up, and stays silent.
    pub absent: Option<Part>,
}

impl Readings {
    #[must_use]
    pub fn at(position: (i32, i32)) -> Self {
        Self {
            heading: 37.0,
            spinning: false,
            pitch: 0,
            roll: 0,
            calibration: 100,
            disturbed: false,
            upright: false,
            stopped: None,
            zone: 1,
            chosen: None,
            clock: 0,
            supply: 0,
            level: 87,
            fix: true,
            position,
            receiver: 0,
            absent: None,
        }
    }

    /// Which of [`CLOCKS`] the clock is in, the part itself taken into account, as below.
    #[must_use]
    pub fn clock(&self) -> usize {
        match self.absent {
            Some(Part::Clock) => CLOCK_UNREADABLE,
            _ => self.clock,
        }
    }

    /// Whether the RTC can be read, which the mesh takes UTC from without GPS.
    #[must_use]
    pub fn rtc_readable(&self) -> bool {
        let (_, stopped, readable) = CLOCKS[self.clock()];
        readable && !stopped
    }

    #[must_use]
    pub fn stopped(&self) -> Option<CompassSensor> {
        match self.absent {
            Some(Part::Motion) => Some(CompassSensor::Motion),
            Some(Part::Magnet) => Some(CompassSensor::Magnetometer),
            _ => self.stopped,
        }
    }

    #[must_use]
    pub fn receiver(&self) -> u8 {
        match self.absent {
            Some(Part::Gnss) => RECEIVER_FAULTED,
            _ => self.receiver,
        }
    }

    #[must_use]
    pub fn fix(&self) -> bool {
        self.fix && self.absent != Some(Part::Gnss)
    }

    /// The heading, from 0 to under 360.
    #[must_use]
    pub fn heading(&self) -> f32 {
        let turned = self.heading % 360.0;
        if turned < 0.0 { turned + 360.0 } else { turned }
    }

    fn compass(&self) -> CompassView {
        if let Some(sensor) = self.stopped() {
            return CompassView::without(sensor);
        }
        CompassView {
            live: true,
            calibration_percent: self.calibration,
            heading_decidegrees: (self.calibration >= 100 && !self.upright)
                .then(|| libm::roundf(self.heading() * 10.0) as u16 % 3600),
            pitch_deg: self.pitch.clamp(-90, 90) as i8,
            roll_deg: self.roll.clamp(-128, 127) as i8,
            disturbed: self.disturbed,
            stopped: None,
        }
    }

    fn zone_state(&self) -> ZoneState {
        if let Some(chosen) = self.chosen {
            return chosen;
        }
        ZONES[self.zone].map_or(ZoneState::default(), |(name, mode)| ZoneState {
            mode,
            zone: DATABASE.find(name).map(|zone| zone.id),
        })
    }

    fn battery(&self) -> Battery {
        let (present, usb, charging) = SUPPLIES[self.supply];
        let level = if present { self.level } else { 0 };
        Battery {
            present,
            percent: level,
            millivolts: if present { millivolts(level) } else { 0 },
            charging,
            usb,
        }
    }

    /// The sensor task's snapshot at UTC second `utc`, the receiver having last answered at
    /// `answered` on the device's clock.
    fn sensors(&self, utc: i64, answered: Option<Micros>) -> Sensors {
        let (set_from_gnss, stopped, readable) = CLOCKS[self.clock()];
        let (fix, receiver) = (self.fix(), self.receiver());
        let gnss = self.absent != Some(Part::Gnss);
        Sensors {
            clock: ClockState {
                utc: readable.then_some(utc),
                set_from_gnss,
                stopped,
            },
            zone: self.zone_state(),
            battery: (self.absent != Some(Part::Power)).then(|| self.battery()),
            gnss: Gnss {
                fix,
                in_use: if fix { 9 } else { 0 },
                in_view: if gnss { 14 } else { 0 },
                // The firmware keeps the last fix's position while there is none.
                position: gnss.then_some(self.position),
                hdop_milli: fix.then_some(1_100),
                health: GnssHealth {
                    recovering: receiver > 0,
                    failed_resets: receiver.saturating_sub(1),
                    last_response: answered,
                    last_fix: answered.filter(|_| fix),
                },
            },
        }
    }
}

/// Which of the board's controls are held: PWR, BOOT, and a hand over the screen.
#[derive(Clone, Copy, Default)]
pub struct Controls {
    pub power: bool,
    pub boot: bool,
    pub cover: bool,
}

/// A key held down: when it went down, and whether it has already reported a long press.
#[derive(Default)]
struct Held(Option<(Micros, bool)>);

impl Held {
    /// The press `down` makes at `now`: long once held a second, short if let go before.
    fn press(&mut self, down: bool, now: Micros) -> Option<Key> {
        match (down, self.0) {
            (true, None) => self.0 = Some((now, false)),
            (true, Some((since, false))) if now - since >= KEY_LONG => {
                self.0 = Some((since, true));
                return Some(Key::Long);
            }
            (false, Some((_, long))) => {
                self.0 = None;
                return (!long).then_some(Key::Short);
            }
            _ => {}
        }
        None
    }
}

/// A board, from when its firmware starts to when it powers off.
pub struct Board {
    pub readings: Readings,
    next_motion: Micros,
    next_sensors: Micros,
    samples_fast: bool,
    compass_changed: bool,
    sensors_changed: bool,
    power_key: Held,
    boot_key: Held,
    /// When a finger went down while the controller watched for gestures.
    pressed_at: Option<Micros>,
    /// The start-up's reports not yet made, in ms from the first step, latest first.
    reports: Vec<(Report, u64)>,
    started: Option<Micros>,
    /// When the GNSS receiver last answered.
    answered: Option<Micros>,
    /// Since when PWR has been held with the board off.
    power_on_since: Option<Micros>,
}

impl Board {
    /// One whose stage shows the clock face, past any start-up.
    #[must_use]
    pub fn new(readings: Readings) -> Self {
        Self {
            readings,
            next_motion: 0,
            next_sensors: 0,
            samples_fast: false,
            compass_changed: true,
            sensors_changed: true,
            power_key: Held::default(),
            boot_key: Held::default(),
            pressed_at: None,
            reports: Vec::new(),
            started: None,
            answered: None,
            power_on_since: None,
        }
    }

    /// One whose stage is starting up, with `absent` not answering.
    #[must_use]
    pub fn starting(readings: Readings, absent: Option<Part>) -> Self {
        let mut reports = boot_reports(absent);
        reports.reverse();
        Self {
            reports,
            ..Self::new(Readings { absent, ..readings })
        }
    }

    /// Takes the compass's readings into account at the next step, as [`Self::sensors_changed`]
    /// does the rest, rather than when the firmware's tasks would next read them.
    pub fn compass_changed(&mut self) {
        self.compass_changed = true;
    }

    pub fn sensors_changed(&mut self) {
        self.sensors_changed = true;
    }

    /// Lets go of every control without the press it would make.
    pub fn release_controls(&mut self) {
        (self.power_key, self.boot_key) = (Held::default(), Held::default());
        self.pressed_at = None;
    }

    /// Whether `held`, at `now` with the board off, has been held for long enough to power it on.
    pub fn powers_on(&mut self, held: bool, now: Micros) -> bool {
        if !held {
            self.power_on_since = None;
            return false;
        }
        now - *self.power_on_since.get_or_insert(now) >= POWER_ON
    }

    /// Notes that the press of PWR still held powered the board on, which the power controller
    /// took: the firmware never sees it.
    pub fn powered_on(&mut self) {
        self.power_key = Held(Some((0, true)));
    }

    /// What reaches `stage` at `now`, with UTC at `utc`, a finger at `contact` and `held` of the
    /// controls.
    pub fn input(
        &mut self,
        stage: &Stage,
        now: Micros,
        utc: i64,
        contact: Option<Point>,
        held: Controls,
    ) -> Input {
        let started = *self.started.get_or_insert(now);
        if self.readings.spinning {
            self.readings.heading += SPIN_STEP;
            self.compass_changed = true;
        }
        let motion = now >= self.next_motion || self.compass_changed;
        if motion {
            let period = if self.samples_fast {
                FAST_SAMPLE
            } else {
                SLOW_SAMPLE
            };
            self.next_motion = now + period;
            self.compass_changed = false;
        }
        let sensors = now >= self.next_sensors || self.sensors_changed;
        if sensors {
            self.next_sensors = now + SENSOR_PERIOD;
            self.sensors_changed = false;
            if self.readings.receiver() == 0 {
                self.answered = Some(now);
            }
        }
        let boot = self
            .reports
            .pop_if(|&mut (_, at)| now - started >= at * 1_000)
            .map(|(report, _)| report);
        Input {
            now,
            touch: self.touch(stage, now, contact, held.cover),
            motion: motion.then(|| Motion {
                compass: self.readings.compass(),
            }),
            sensors: sensors.then(|| self.readings.sensors(utc, self.answered)),
            boot,
            key: self.power_key.press(held.power, now),
            boot_key: self.boot_key.press(held.boot, now),
        }
    }

    fn touch(
        &mut self,
        stage: &Stage,
        now: Micros,
        contact: Option<Point>,
        cover: bool,
    ) -> Option<Touch> {
        if cover {
            return Some(Touch::Cover);
        }
        // The firmware reads no touch from a controller that did not answer.
        if self.readings.absent == Some(Part::Touch) {
            return None;
        }
        if !stage.watches_for_wake() {
            self.pressed_at = None;
            return Some(Touch::Contacts([contact, None]));
        }
        // The controller's gesture mode reports a tap as the finger lifts, and no contacts.
        if contact.is_some() {
            self.pressed_at.get_or_insert(now);
            return None;
        }
        let since = self.pressed_at.take()?;
        (now - since < TAP).then_some(Touch::Gesture(TouchGesture::Tap))
    }

    /// Does what a step of `stage` asked of the board's tasks.
    pub fn apply(&mut self, stage: &Stage, update: &Update) {
        self.samples_fast = update.samples_fast;
        if update.recalibrate {
            self.readings.calibration = 0;
            self.compass_changed = true;
        }
        if let Some(Store::ManualZone(_) | Store::AutomaticZone | Store::Clear) = update.store {
            let zone = stage.peripherals().clock.zone();
            self.readings.chosen = Some(ZoneState {
                zone: zone.zone.or(self.readings.zone_state().zone),
                ..zone
            });
            self.sensors_changed = true;
        }
    }
}
