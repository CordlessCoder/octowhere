//! The firmware's UI stage as a WebAssembly module, for the page in `www/`. The page steps it on
//! the browser's clock with the pointer as the touchscreen and its controls as the readings,
//! and paints the RGBA frame [`pixels`] points at. `build.sh` has the commands.
//!
//! One device runs on a scripted mesh, whose other device pairs with whatever it asks. Several
//! run side by side, each its stage and the firmware's own mesh node, on `octowhere-sim`'s
//! simulated air, whose virtual time follows the page's clock at a speed the page sets. The
//! exports that read or set one device act on the one [`select`] chose.
//!
//! The exports take and return plain numbers, so the page needs no generated bindings. The
//! readings are synthetic, like the desktop simulator's.

use std::{cell::RefCell, fmt::Write};

use embedded_graphics::{
    pixelcolor::{Rgb888, RgbColor},
    prelude::Point,
};
use octowhere_node::Command;
use octowhere_sim::air::{DUBLIN, Paced, Reach, SPEEDS, position};
use octowhere_sound::{Cue, Player, SAMPLE_RATE, Sound};
use octowhere_ui::{
    board::{LCD_HEIGHT, LCD_WIDTH},
    chrome::{self, Clip, FB},
    ui::{
        clock::{ClockState, ZoneMode, ZoneState},
        compass::{CompassSensor, CompassView},
        drawer::{Child, Root},
        group::view::{Carriage, GroupView, MessagesView, Name, Phase, Position, Request, Text},
        rest::{Rest, Timeout},
        screens::{Battery, Gnss, GnssHealth, PeripheralState, Screen},
        second::{Choices, Page},
        shift,
        stage::{Input, Key, Motion, Sensors, Stage, Store, Touch, TouchGesture},
        startup::{Outcome, Part, Report},
    },
};
use octowhere_ui_script::sim::{self, Arrival, Sim as Mesh};

const WIDTH: usize = LCD_WIDTH as usize;
const HEIGHT: usize = LCD_HEIGHT as usize;
/// The longest press the touch controller's gesture mode takes for a tap.
const TAP_US: u64 = 300_000;
/// The motion task's sample periods, fast while a compass screen shows, and the sensor task's.
const FAST_SAMPLE_US: u64 = 20_000;
const SLOW_SAMPLE_US: u64 = 250_000;
const SENSOR_PERIOD_US: u64 = 1_000_000;
/// How long a key is held before it counts as a long press, as the power controller is set to.
const KEY_LONG_US: u64 = 1_000_000;
/// How long PWR is held to power the board on, as the power controller is set to (ONLEVEL).
const POWER_ON_US: u64 = 512_000;
/// How far the heading turns each step while it spins, in degrees.
const SPIN_STEP: f32 = 0.5;
/// The members beside a device whose mesh is scripted, how often one of them is heard, in turn,
/// and how far each walks about its place, in degrees × 10⁷ of latitude, and how fast, in turns
/// a second.
const MEMBERS: [&str; 4] = ["Ridge", "Cove", "Moss", "Fell"];
const HEARD_EVERY_US: u64 = 5_000_000;
const WALK: f64 = 2_500.0;
const WALK_RATE: f64 = 0.02;
/// How long before the switch a scripted member's request to remove another gives.
const REMOVAL_US: u64 = 8 * 60 * 1_000_000;
/// What the members say when the page has one send a message, in turn.
const SAYINGS: [&str; 4] = [
    "Where are you?",
    "At the bridge. Come and find me.",
    "Take the north path. The south one is flooded.",
    "Back in ten minutes.",
];
/// The most devices the page runs.
const MOST: usize = 4;
/// The most log lines the air keeps, and that the page is handed at once.
const LINES_KEPT: usize = 2_000;

/// When boot reports each part at start-up, in ms from power-on, as the desktop simulator's
/// start-up scene has it, and when it gives up on one that does not answer.
const BOOT_REPORTS: [(Part, u64, u64); 7] = [
    (Part::Power, 150, 200),
    (Part::Clock, 250, 400),
    (Part::Touch, 500, 700),
    (Part::Motion, 600, 850),
    (Part::Magnet, 750, 1_000),
    (Part::Gnss, 1_300, 1_300),
    (Part::Radio, 1_302, 1_500),
];
/// When the radio's check starts, which shows as the list scrolls to it.
const RADIO_STARTED: u64 = 1_300;

/// What boot reports with `absent` not answering, the latest first.
fn boot_reports(absent: Option<Part>) -> Vec<(Report, u64)> {
    let mut reports = vec![(Report::Started(Part::Radio), RADIO_STARTED)];
    reports.extend(BOOT_REPORTS.map(|(part, answers, deadline)| {
        if absent == Some(part) {
            (Report::Decided(part, Outcome::NoReply), deadline)
        } else {
            (Report::Decided(part, Outcome::Answered), answers)
        }
    }));
    reports.sort_by_key(|&(_, at)| core::cmp::Reverse(at));
    reports
}

/// The supplies the page offers: whether a battery is fitted, whether USB is in, and whether
/// the battery charges.
const SUPPLIES: [(bool, bool, bool); 3] = [
    (true, true, true),
    (true, false, false),
    (false, true, false),
];

/// A cell's voltage at each level, roughly, between which [`millivolts`] interpolates.
const DISCHARGE: [(u8, u16); 6] = [
    (0, 3300),
    (10, 3600),
    (20, 3700),
    (50, 3800),
    (80, 3950),
    (100, 4150),
];

/// The voltage the settings' battery screen shows at `percent`.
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

/// The clock's states the page offers: whether GNSS has set it, whether it stopped, and whether
/// it can be read.
const CLOCKS: [(bool, bool, bool); 4] = [
    (true, false, true),
    (false, false, true),
    (false, true, true),
    (false, false, false),
];

/// The zones the page offers, and whether each was chosen by hand. `None` is automatic mode
/// before any fix.
const ZONES: [Option<(&str, ZoneMode)>; 4] = [
    None,
    Some(("Europe/Dublin", ZoneMode::Automatic)),
    Some(("America/New_York", ZoneMode::Manual)),
    Some(("Asia/Kolkata", ZoneMode::Manual)),
];

/// The readings [`set`] and [`get`] name by number, in the page's order.
#[derive(Clone, Copy)]
enum Reading {
    Heading,
    Pitch,
    Roll,
    Calibration,
    Disturbed,
    /// Which sensor has stopped: none (0), the motion sensor (1) or the magnetometer (2).
    Stopped,
    Upright,
    Zone,
    Clock,
    Supply,
    Fix,
    Spinning,
    Level,
    Receiver,
    /// The part that did not answer the last start-up, from 1 by its place in the self-test, or
    /// 0. A new one takes effect when the device next starts.
    Absent,
}

impl Reading {
    const ALL: [Self; 15] = [
        Self::Heading,
        Self::Pitch,
        Self::Roll,
        Self::Calibration,
        Self::Disturbed,
        Self::Stopped,
        Self::Upright,
        Self::Zone,
        Self::Clock,
        Self::Supply,
        Self::Fix,
        Self::Spinning,
        Self::Level,
        Self::Receiver,
        Self::Absent,
    ];
}

#[derive(Clone, Copy)]
struct Readings {
    heading: f32,
    pitch: i32,
    roll: i32,
    calibration: u8,
    disturbed: bool,
    stopped: Option<CompassSensor>,
    upright: bool,
    zone: usize,
    clock: usize,
    /// A zone chosen in the settings panel, which the sensor task would report from then on.
    chosen: Option<ZoneState>,
    supply: usize,
    /// The battery's level, 0 to 100.
    level: u8,
    fix: bool,
    spinning: bool,
    /// Where GNSS places the device, in degrees × 10⁷.
    position: (i32, i32),
    /// The GNSS receiver: answering (0), being reset after it stopped with 0 to 2 resets failed
    /// (1 to 3), or faulted after three (4).
    receiver: u8,
    /// The part that does not answer at the next start-up, and the one that did not at the last.
    failing: Option<Part>,
    absent: Option<Part>,
}

/// The receiver faulted, as [`Readings::receiver`] has it.
const RECEIVER_FAULTED: u8 = 4;
/// The clock unreadable, by its place in [`CLOCKS`].
const CLOCK_UNREADABLE: usize = 3;

impl Readings {
    fn at(position: (i32, i32)) -> Self {
        Self {
            heading: 37.0,
            pitch: 0,
            roll: 0,
            calibration: 100,
            disturbed: false,
            stopped: None,
            upright: false,
            zone: 1,
            clock: 0,
            chosen: None,
            supply: 0,
            level: 87,
            fix: true,
            spinning: false,
            position,
            receiver: 0,
            failing: None,
            absent: None,
        }
    }

    /// Whether the RTC can be read, which the mesh takes UTC from without GPS.
    fn rtc_readable(&self) -> bool {
        let (_, stopped, readable) = CLOCKS[self.clock()];
        readable && !stopped
    }

    /// The clock's state, by its place in [`CLOCKS`]. One that did not answer at start-up stays
    /// unreadable, and the parts below stay as silent.
    fn clock(&self) -> usize {
        match self.absent {
            Some(Part::Clock) => CLOCK_UNREADABLE,
            _ => self.clock,
        }
    }

    fn stopped(&self) -> Option<CompassSensor> {
        match self.absent {
            Some(Part::Motion) => Some(CompassSensor::Motion),
            Some(Part::Magnet) => Some(CompassSensor::Magnetometer),
            _ => self.stopped,
        }
    }

    fn receiver(&self) -> u8 {
        match self.absent {
            Some(Part::Gnss) => RECEIVER_FAULTED,
            _ => self.receiver,
        }
    }

    fn fix(&self) -> bool {
        self.fix && self.absent != Some(Part::Gnss)
    }

    fn compass(&self) -> CompassView {
        if let Some(sensor) = self.stopped() {
            return CompassView::without(sensor);
        }
        CompassView {
            live: true,
            calibration_percent: self.calibration,
            heading_decidegrees: (self.calibration >= 100 && !self.upright)
                .then(|| (self.heading.rem_euclid(360.0) * 10.0).round() as u16 % 3600),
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
            zone: octowhere_ui::tz::DATABASE.find(name).map(|zone| zone.id),
        })
    }

    /// The sensor task's snapshot at UTC second `utc`, the receiver having last answered at
    /// `answered` on the device's clock.
    fn sensors(&self, utc: i64, answered: Option<u64>) -> Sensors {
        let (gnss, stopped, readable) = CLOCKS[self.clock()];
        let (fix, receiver) = (self.fix(), self.receiver());
        Sensors {
            clock: ClockState {
                utc: readable.then_some(utc),
                set_from_gnss: gnss,
                stopped,
            },
            zone: self.zone_state(),
            battery: (self.absent != Some(Part::Power)).then(|| self.battery()),
            gnss: Gnss {
                fix,
                in_use: if fix { 9 } else { 0 },
                in_view: if self.absent == Some(Part::Gnss) {
                    0
                } else {
                    14
                },
                // The firmware keeps the last fix's position while there is none.
                position: (self.absent != Some(Part::Gnss)).then_some(self.position),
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

    fn get(&self, reading: Reading) -> f64 {
        match reading {
            Reading::Heading => f64::from(self.heading.rem_euclid(360.0)),
            Reading::Pitch => f64::from(self.pitch),
            Reading::Roll => f64::from(self.roll),
            Reading::Calibration => f64::from(self.calibration),
            Reading::Disturbed => f64::from(u8::from(self.disturbed)),
            Reading::Stopped => match self.stopped() {
                None => 0.0,
                Some(CompassSensor::Motion) => 1.0,
                Some(CompassSensor::Magnetometer) => 2.0,
            },
            Reading::Upright => f64::from(u8::from(self.upright)),
            Reading::Zone => self.zone as f64,
            Reading::Clock => self.clock() as f64,
            Reading::Supply => self.supply as f64,
            Reading::Fix => f64::from(u8::from(self.fix())),
            Reading::Spinning => f64::from(u8::from(self.spinning)),
            Reading::Level => f64::from(self.level),
            Reading::Receiver => f64::from(self.receiver()),
            Reading::Absent => self.failing.map_or(0.0, |part| {
                let at = Part::ALL.iter().position(|&other| other == part);
                at.map_or(0.0, |at| (at + 1) as f64)
            }),
        }
    }

    fn set(&mut self, reading: Reading, value: f64) {
        let index = |len: usize| (value.max(0.0) as usize).min(len - 1);
        match reading {
            Reading::Heading => self.heading = value as f32,
            Reading::Pitch => self.pitch = value as i32,
            Reading::Roll => self.roll = value as i32,
            Reading::Calibration => self.calibration = value.clamp(0.0, 100.0) as u8,
            Reading::Disturbed => self.disturbed = value != 0.0,
            Reading::Stopped => {
                self.stopped = match value as i32 {
                    1 => Some(CompassSensor::Motion),
                    2 => Some(CompassSensor::Magnetometer),
                    _ => None,
                }
            }
            Reading::Upright => self.upright = value != 0.0,
            Reading::Zone => {
                self.zone = index(ZONES.len());
                self.chosen = None;
            }
            Reading::Clock => self.clock = index(CLOCKS.len()),
            Reading::Supply => self.supply = index(SUPPLIES.len()),
            Reading::Fix => self.fix = value != 0.0,
            Reading::Spinning => self.spinning = value != 0.0,
            Reading::Level => self.level = value.clamp(0.0, 100.0) as u8,
            Reading::Receiver => {
                self.receiver = value.clamp(0.0, f64::from(RECEIVER_FAULTED)) as u8;
            }
            Reading::Absent => {
                self.failing = (value as usize)
                    .checked_sub(1)
                    .and_then(|at| Part::ALL.get(at).copied());
            }
        }
    }
}

/// A key held down: when it went down, and whether it has already reported a long press.
#[derive(Default)]
struct Held(Option<(u64, bool)>);

impl Held {
    /// The press `down` makes at `now`: long once held a second, short if let go before.
    fn press(&mut self, down: bool, now: u64) -> Option<Key> {
        match (down, self.0) {
            (true, None) => self.0 = Some((now, false)),
            (true, Some((since, false))) if now - since >= KEY_LONG_US => {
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

/// What a step asks of the device's surroundings, and whether its frame changed.
#[derive(Default)]
struct Stepped {
    changed: bool,
    mesh: Option<Request>,
    /// The device powered off (false) or on again (true).
    powered: Option<bool>,
    sound: Option<Sound>,
}

struct Device {
    stage: Stage,
    fb: Box<FB>,
    /// What the page paints: the framebuffer moved by the pixel shift, as RGBA.
    rgba: Vec<[u8; 4]>,
    shift: Point,
    readings: Readings,
    /// The page's clock when the device started, in µs, so that the stage's clock starts at 1
    /// on a device with no node to take its clock from.
    origin: Option<u64>,
    next_motion: u64,
    next_sensors: u64,
    samples_fast: bool,
    readings_changed: bool,
    sensors_changed: bool,
    redraw: bool,
    power_key: Held,
    boot_key: Held,
    /// When the pointer went down while the controller watched for gestures.
    pressed_at: Option<u64>,
    /// The start-up's reports not yet stepped in.
    reports: Vec<(Report, u64)>,
    powered_off: bool,
    /// The stage's time at the last step.
    now: u64,
    /// What the last step sent the panel, as the display core's flush would: x, y, width and
    /// height, on the panel.
    flushed: Vec<[i32; 4]>,
    /// When PWR went down while powered off, on the page's clock.
    power_on_since: Option<u64>,
    /// A mesh with no radio behind it, whose other device pairs with whatever this one asks,
    /// for a device with no air around it.
    scripted: Option<Mesh>,
    /// How many views the device's node had published when its stage last took one, and how
    /// many times its messages.
    seen: u32,
    messages_seen: u32,
    /// When the GNSS receiver last answered, on the device's clock.
    answered: Option<u64>,
    /// Where the scripted members stand, about which they walk, and which is heard next and when.
    places: Vec<(u8, (i32, i32))>,
    next_heard: (usize, u64),
    /// How many messages the page has had members send.
    said: usize,
}

/// A device's scripted mesh, in a group with [`MEMBERS`] and with their conversations, or in
/// none, at `now` on its clock.
fn scripted(in_group: bool, now: u64) -> Mesh {
    if !in_group {
        return Mesh::new(None);
    }
    let mut group = sim::group(MEMBERS.len() as u8 + 1, now);
    for (member, name) in group.members.iter_mut().flatten().skip(1).zip(MEMBERS) {
        member.name = Name::new(name.as_bytes()).expect("a member's name is printable");
        // The fixture leaves one with no position and one without a time for it.
        member.heard = member.heard.or(Some(now as i64 - 40_000_000));
        if !matches!(member.position, Position::At(_)) {
            member.position = Position::At(now as i64 - 40_000_000);
        }
    }
    let mut mesh = Mesh::new(Some(group));
    mesh.conversations(now);
    mesh
}

/// Memory for a device's messages, kept for the page's life: a stage borrows it for good.
fn messages() -> &'static mut MessagesView {
    Box::leak(MessagesView::boxed())
}

impl Device {
    fn new(
        start_up: bool,
        readings: Readings,
        scripted: Option<Mesh>,
        messages: &'static mut MessagesView,
    ) -> Self {
        let peripherals = PeripheralState {
            firmware: "0.1.0",
            ..PeripheralState::default()
        };
        // On the air a device's time can run many times faster than the page's, and its screen
        // would hardly come on before it rested.
        let peripherals = PeripheralState {
            timeout: if scripted.is_some() {
                peripherals.timeout
            } else {
                Timeout::Never
            },
            ..peripherals
        };
        let mut stage = if start_up {
            Stage::starting(peripherals)
        } else {
            Stage::new(peripherals)
        };
        messages.clear();
        stage.use_messages(messages);
        // A device started on the clock face has no self-test to fail.
        let readings = Readings {
            absent: readings.failing.filter(|_| start_up),
            ..readings
        };
        Self {
            stage,
            fb: FB::boxed(),
            rgba: vec![[0, 0, 0, 0xff]; WIDTH * HEIGHT],
            shift: Point::zero(),
            readings,
            origin: None,
            next_motion: 0,
            next_sensors: 0,
            samples_fast: false,
            readings_changed: true,
            sensors_changed: true,
            redraw: true,
            power_key: Held::default(),
            boot_key: Held::default(),
            pressed_at: None,
            reports: if start_up {
                boot_reports(readings.absent)
            } else {
                Vec::new()
            },
            powered_off: false,
            now: 0,
            flushed: Vec::new(),
            power_on_since: None,
            places: scripted.as_ref().map_or_else(Vec::new, places),
            scripted,
            seen: 0,
            messages_seen: 0,
            answered: None,
            next_heard: (0, HEARD_EVERY_US),
            said: 0,
        }
    }

    /// Starts the device again, through the start-up when `start_up`, as a reset does, keeping
    /// its readings but the zone the settings chose.
    fn reset(&mut self, start_up: bool) {
        let readings = Readings {
            chosen: None,
            ..self.readings
        };
        let seen = self.seen;
        let messages = self.stage.take_messages().unwrap_or_else(messages);
        let scripted = self.scripted.as_ref().map(|mesh| {
            // The device keeps the group it stored, and its clock starts again.
            scripted(mesh.view().group.is_some(), 1)
        });
        *self = Self::new(start_up, readings, scripted, messages);
        self.seen = seen;
    }

    /// Has the scripted members heard in turn, each a little further round its walk.
    fn hear_members(&mut self, now: u64) {
        let (turn, due) = self.next_heard;
        if now < due || self.places.is_empty() {
            return;
        }
        self.next_heard = (turn + 1, now + HEARD_EVERY_US);
        let (id, (latitude, longitude)) = self.places[turn % self.places.len()];
        let angle = now as f64 / 1e6 * WALK_RATE * std::f64::consts::TAU + f64::from(id) * 1.7;
        if let Some(mesh) = &mut self.scripted
            && mesh
                .view()
                .group
                .as_ref()
                .is_some_and(|group| group.member(id).is_some())
            && let Some(group) = &mut mesh.view_mut().group
            && let Some(member) = &mut group.members[usize::from(id)]
        {
            member.heard = Some(now as i64);
            member.position = Position::At(now as i64);
            member.coordinates = Some((
                latitude + (WALK * angle.sin()) as i32,
                // A degree of longitude is shorter this far north.
                longitude + (WALK * 1.68 * angle.cos()) as i32,
            ));
        }
    }

    /// Lets go of every control without the press it would make.
    fn release_controls(&mut self) {
        (self.power_key, self.boot_key) = (Held::default(), Held::default());
        self.pressed_at = None;
    }

    /// Steps the stage at the page's time `page_us`, or at `clock` on the device's node when
    /// it has one, with UTC at `utc`, and redraws what changed.
    fn step(
        &mut self,
        page_us: u64,
        clock: Option<u64>,
        utc: i64,
        contact: Option<Point>,
        held: Controls,
    ) -> Stepped {
        let mut stepped = Stepped::default();
        if self.powered_off {
            if !held.power {
                self.power_on_since = None;
                return stepped;
            }
            let since = *self.power_on_since.get_or_insert(page_us);
            if page_us - since < POWER_ON_US {
                return stepped;
            }
            self.reset(true);
            // The power controller took that press, and the firmware never sees it.
            self.power_key = Held(Some((0, true)));
            stepped.powered = Some(true);
            // The node starts again with it, from zero on its clock.
            return stepped;
        }
        let now = match clock {
            Some(clock) => clock + 1,
            None => page_us - *self.origin.get_or_insert(page_us) + 1,
        };
        self.now = now;
        if self.readings.spinning {
            self.readings.heading += SPIN_STEP;
            self.readings_changed = true;
        }
        let motion_due = now >= self.next_motion || self.readings_changed;
        if motion_due {
            let period = if self.samples_fast {
                FAST_SAMPLE_US
            } else {
                SLOW_SAMPLE_US
            };
            self.next_motion = now + period;
            self.readings_changed = false;
        }
        let sensors_due = now >= self.next_sensors || self.sensors_changed;
        if sensors_due {
            self.next_sensors = now + SENSOR_PERIOD_US;
            self.sensors_changed = false;
        }
        let boot = match self.reports.last() {
            Some(&(report, at)) if now >= at * 1_000 => {
                self.reports.pop();
                Some(report)
            }
            _ => None,
        };
        let touch = if held.cover {
            Some(Touch::Cover)
        } else if self.readings.absent == Some(Part::Touch) {
            // The firmware reads no touch from a controller that did not answer.
            None
        } else if self.stage.watches_for_wake() {
            // The controller's gesture mode reports a tap as the finger lifts, and no contacts.
            match (contact, self.pressed_at) {
                (Some(_), None) => {
                    self.pressed_at = Some(now);
                    None
                }
                (None, Some(at)) => {
                    self.pressed_at = None;
                    (now - at < TAP_US).then_some(Touch::Gesture(TouchGesture::Tap))
                }
                _ => None,
            }
        } else {
            self.pressed_at = None;
            Some(Touch::Contacts([contact, None]))
        };
        self.hear_members(now);
        if let Some(scripted) = &mut self.scripted {
            if scripted.step(now) {
                let mut view = scripted.view().clone();
                view.radio = self.readings.absent != Some(Part::Radio);
                self.stage.set_mesh(view);
            }
            if scripted.messages_changed() {
                self.stage.update_messages(|messages| {
                    messages.copy_from(scripted.messages());
                    true
                });
            }
        }
        let update = self.stage.step(Input {
            now,
            touch,
            motion: motion_due.then(|| Motion {
                compass: self.readings.compass(),
            }),
            sensors: sensors_due.then(|| {
                if self.readings.receiver() == 0 {
                    self.answered = Some(now);
                }
                self.readings.sensors(utc, self.answered)
            }),
            boot,
            key: self.power_key.press(held.power, now),
            boot_key: self.boot_key.press(held.boot, now),
        });
        self.samples_fast = update.samples_fast;
        stepped.sound = update.sound;
        if let Some(request) = update.mesh {
            match &mut self.scripted {
                Some(scripted) => scripted.request(request, now),
                None => stepped.mesh = Some(request),
            }
        }
        if update.recalibrate {
            self.readings.calibration = 0;
            self.readings_changed = true;
        }
        if let Some(Store::ManualZone(_) | Store::AutomaticZone | Store::Clear) = update.store {
            // As the sensor task takes the choice and reports it from then on.
            let zone = self.stage.peripherals().clock.zone();
            self.readings.chosen = Some(ZoneState {
                zone: zone.zone.or(self.readings.zone_state().zone),
                ..zone
            });
            self.sensors_changed = true;
        }
        if update.power_off {
            self.powered_off = true;
            stepped.powered = Some(false);
        }
        stepped.changed = self.draw();
        stepped
    }

    /// Draws the stage's damage, or all of it after a start, and refreshes `rgba`. Says whether
    /// anything changed.
    fn draw(&mut self) -> bool {
        let changed = self.stage.changed();
        let moved = self.stage.shift() != self.shift;
        self.shift = self.stage.shift();
        let whole = core::mem::take(&mut self.redraw);
        self.flushed.clear();
        if !whole && changed.is_empty() && !moved {
            return false;
        }
        if whole || changed.is_full() || moved {
            self.flushed.push([0, 0, WIDTH as i32, HEIGHT as i32]);
        } else {
            let shift = self.shift;
            self.flushed
                .extend(changed.rectangles(chrome::FLUSH_OVERHEAD).map(|region| {
                    let corner = region.top_left + shift;
                    [
                        corner.x,
                        corner.y,
                        region.size.width as i32,
                        region.size.height as i32,
                    ]
                }));
        }
        // One buffer, so each step repaints only its own damage, as the firmware's buffers
        // would with the step before added.
        if whole || changed.is_full() {
            self.stage.draw(&mut *self.fb);
        } else if !changed.is_empty() {
            self.stage.draw(&mut Clip::new(&mut *self.fb, changed));
        }
        for (index, pixel) in self.rgba.iter_mut().enumerate() {
            let point = Point::new(
                shift::source((index % WIDTH) as i32, self.shift.x, WIDTH as i32),
                shift::source((index / WIDTH) as i32, self.shift.y, HEIGHT as i32),
            );
            let color = Rgb888::from(self.fb.pixel(point).expect("inside the panel"));
            *pixel = [color.r(), color.g(), color.b(), 0xff];
        }
        true
    }

    fn status(&self) -> u32 {
        let rest = match self.stage.rest() {
            Rest::Awake => 0,
            Rest::Dimmed { .. } | Rest::Darkening { .. } => 1,
            Rest::AlwaysOn => 2,
            Rest::Off => 3,
        };
        let screen = match self.stage.screen() {
            Screen::Clock => 0,
            Screen::Compass => 1,
            Screen::Members => 2,
        };
        let view = if self.stage.power_off().is_some() {
            9
        } else if self.stage.help().is_some() {
            24
        } else if let Some(drawer) = self.stage.drawer() {
            match (drawer.child(), drawer.root()) {
                (Some(Child::Event(_)), _) => 13,
                (Some(Child::Manage), _) => 14,
                (Some(Child::Thread(_)), _) => 15,
                (Some(Child::Recipients), _) => 16,
                (Some(Child::Draft), _) => 17,
                (Some(Child::Review), _) => 18,
                (Some(Child::Details(_)), _) => 19,
                (Some(Child::Decline(_)), _) => 20,
                (Some(Child::Rivals { .. }), _) => 21,
                (Some(Child::Phrases(_)), _) => 23,
                (None, Root::Events) => 11,
                (None, Root::Messages) => 12,
            }
        } else if let Some(page) = self.stage.page() {
            match page {
                Page::Brightness(_) => 2,
                Page::Device(_) => 3,
                Page::Clear(_) => 4,
                Page::Picker(_) => 5,
                Page::Choose(chooser) => match chooser.of {
                    Choices::Replay => 6,
                    Choices::Timeout => 7,
                    Choices::AlwaysOn => 8,
                    Choices::Sound => 22,
                },
                Page::Group(_) => 10,
            }
        } else {
            u32::from(self.stage.panel_offset() > 0)
        };
        u32::from(self.stage.starting_up())
            | rest << 1
            | u32::from(self.powered_off) << 4
            | view << 5
            | screen << 10
    }
}

/// Where each member of a scripted mesh's group but this device stands.
fn places(mesh: &Mesh) -> Vec<(u8, (i32, i32))> {
    let Some(group) = &mesh.view().group else {
        return Vec::new();
    };
    let stands = |(id, member): (u8, &octowhere_ui::ui::group::view::MemberView)| {
        (id != group.own).then_some((id, member.coordinates?))
    };
    group.members().filter_map(stands).collect()
}

/// Which of the board's controls are held.
#[derive(Clone, Copy)]
struct Controls {
    power: bool,
    boot: bool,
    cover: bool,
}

/// The simulated air several devices share, and the log lines the page has not taken.
struct Air {
    paced: Paced,
    /// How a packet from each device reaches each other, as the page set it. A device whose radio
    /// did not answer is out of everyone's reach whatever this says.
    reach: [[Reach; MOST]; MOST],
    /// The number of the next log line the page has not taken.
    taken: usize,
}

/// The devices on the page, and the air between them when there are several.
struct World {
    devices: Vec<Device>,
    air: Option<Air>,
    /// The device the pointer, the controls and the exports that read one act on.
    selected: usize,
    /// Text handed to the page, which stays at its address until the next call that fills it.
    text: String,
    /// The last sound a device made, until the page takes it, and the samples it took.
    sound: Option<Sound>,
    samples: Vec<f32>,
    /// What the last sound taken told.
    cue: Option<Cue>,
}

impl World {
    /// Links the devices as the page set them, but for those with no radio.
    fn relink(&self) {
        let Some(air) = &self.air else {
            return;
        };
        let silent = |n: usize| self.devices[n].readings.absent == Some(Part::Radio);
        for from in 0..self.devices.len() {
            for to in (0..self.devices.len()).filter(|&to| to != from) {
                let reach = if silent(from) || silent(to) {
                    Reach::None
                } else {
                    air.reach[from][to]
                };
                air.paced.set_reach(from, to, reach);
            }
        }
    }
}

thread_local! {
    static WORLD: RefCell<Option<World>> = const { RefCell::new(None) };
}

fn with_world<T>(f: impl FnOnce(&mut World) -> T) -> T {
    WORLD.with_borrow_mut(|world| f(world.as_mut().expect("`start` runs first")))
}

fn with<T>(f: impl FnOnce(&mut Device) -> T) -> T {
    with_world(|world| f(&mut world.devices[world.selected]))
}

#[link(wasm_import_module = "env")]
unsafe extern "C" {
    /// Logs `len` bytes of UTF-8 at `text` as an error in the browser's console.
    fn console_error(text: *const u8, len: usize);
}

fn set_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let text = info.to_string();
        // SAFETY: the page's import reads `len` bytes at `text`, which outlive the call.
        unsafe { console_error(text.as_ptr(), text.len()) };
    }));
}

/// Device `n`'s readings from the last run, or new ones where it stands.
fn readings_from(last: Option<&World>, n: usize) -> Readings {
    last.and_then(|world| world.devices.get(n)).map_or_else(
        || Readings::at(position(n)),
        |device| Readings {
            chosen: None,
            ..device.readings
        },
    )
}

/// Starts the simulation again with one device on a scripted mesh, on the start-up sequence
/// when `start_up` is non-zero or on the clock face, in a group with some members when
/// `in_group` is or else in none. The readings carry over from the last run.
#[unsafe(no_mangle)]
pub extern "C" fn start(start_up: u32, in_group: u32) {
    set_panic_hook();
    WORLD.with_borrow_mut(|world| {
        let readings = readings_from(world.as_ref(), 0);
        *world = Some(World {
            devices: vec![Device::new(
                start_up != 0,
                readings,
                Some(scripted(in_group != 0, 1)),
                messages(),
            )],
            air: None,
            selected: 0,
            text: String::new(),
            sound: None,
            samples: Vec::new(),
            cue: None,
        });
    });
}

/// Starts the simulation again with `count` devices, up to four, on the simulated air, each on
/// its clock face, all in one group when `in_group` is non-zero or else each alone, with UTC at
/// `utc` seconds. The first device is selected.
#[unsafe(no_mangle)]
pub extern "C" fn start_devices(count: u32, in_group: u32, utc: f64) {
    set_panic_hook();
    let count = (count as usize).clamp(2, MOST);
    let paced = Paced::new(count, in_group != 0, utc as i64, LINES_KEPT);
    paced.sim.record(true);
    WORLD.with_borrow_mut(|world| {
        let devices = (0..count)
            .map(|n| Device::new(false, readings_from(world.as_ref(), n), None, messages()))
            .collect();
        *world = Some(World {
            devices,
            air: Some(Air {
                paced,
                reach: [[Reach::InReach; MOST]; MOST],
                taken: 0,
            }),
            selected: 0,
            text: String::new(),
            sound: None,
            samples: Vec::new(),
            cue: None,
        });
    });
}

/// Chooses the device the pointer, the controls and the exports that read one act on.
#[unsafe(no_mangle)]
pub extern "C" fn select(n: u32) {
    with_world(|world| {
        if (n as usize) < world.devices.len() {
            world.selected = n as usize;
        }
    });
}

/// Gives device `n` the pointer and the controls. The device left behind lets go of them
/// without the press they would make.
#[unsafe(no_mangle)]
pub extern "C" fn focus(n: u32) {
    with_world(|world| {
        if (n as usize) < world.devices.len() && n as usize != world.selected {
            world.devices[world.selected].release_controls();
            world.selected = n as usize;
        }
    });
}

/// Steps every device at the page's clock, `page_ms`, with the host's UTC time in seconds, and
/// the selected one with the pointer at (`x`, `y`) in panel pixels when `down` and `controls`
/// holding which of PWR (1), BOOT (2) and a hand over the screen (4) are held. Several devices
/// take UTC from the air instead. Returns a bit for each device whose frame changed, the
/// first device's lowest. Held long enough on a device powered off, PWR powers it on again.
#[unsafe(no_mangle)]
pub extern "C" fn step(page_ms: f64, utc: f64, x: f64, y: f64, down: u32, controls: u32) -> u32 {
    with_world(|world| {
        let page_us = (page_ms * 1_000.0) as u64;
        let input = down != 0 || controls != 0;
        if let Some(air) = &mut world.air {
            air.paced.advance(page_us, input);
        }
        let utc = world
            .air
            .as_ref()
            .map_or(utc as i64, |air| air.paced.utc_s());
        let mut changed = 0;
        let mut restarted = false;
        for (n, device) in world.devices.iter_mut().enumerate() {
            let selected = n == world.selected;
            let contact =
                (selected && down != 0).then(|| Point::new(x.round() as i32, y.round() as i32));
            let held = Controls {
                power: selected && controls & 1 != 0,
                boot: selected && controls & 2 != 0,
                cover: selected && controls & 4 != 0,
            };
            let clock = world.air.as_ref().map(|air| {
                let readings = &device.readings;
                air.paced.sense(
                    n,
                    readings.fix().then_some(readings.position),
                    readings.rtc_readable(),
                );
                if let Some((mut view, seen)) = air.paced.sim.view_since(n, device.seen) {
                    device.seen = seen;
                    view.radio &= readings.absent != Some(Part::Radio);
                    device.stage.set_mesh(view);
                }
                let (seen, sim) = (device.messages_seen, &air.paced.sim);
                let mut taken = None;
                device.stage.update_messages(|messages| {
                    taken = sim.messages_since(n, seen, messages);
                    taken.is_some()
                });
                if let Some(seen) = taken {
                    device.messages_seen = seen;
                }
                air.paced.sim.clock(n) as u64
            });
            let stepped = device.step(page_us, clock, utc, contact, held);
            if let Some(air) = &mut world.air {
                if let Some(request) = stepped.mesh {
                    air.paced.sim.command(n, request.into());
                }
                match stepped.powered {
                    Some(false) => air.paced.sim.power_off(n),
                    Some(true) => {
                        air.paced.sim.restart(n);
                        restarted = true;
                    }
                    None => {}
                }
            }
            world.sound = stepped.sound.or(world.sound);
            changed |= u32::from(stepped.changed) << n;
        }
        if restarted {
            world.relink();
        }
        changed
    })
}

/// Makes the samples of the last sound a device made since the last call, as loud as its volume
/// setting has it, and returns how many there are, or 0 for no sound. They stay at [`sound`] until
/// the next call.
#[unsafe(no_mangle)]
pub extern "C" fn take_sound() -> u32 {
    with_world(|world| {
        world.samples.clear();
        let sound = world.sound.take();
        world.cue = sound.map(|sound| sound.cue).or(world.cue);
        if let Some(sound) = sound
            && let Some(decibels) = sound.volume.decibels()
        {
            let gain = 10f32.powf(f32::from(decibels) / 20.0) / f32::from(i16::MAX);
            let samples = Player::new(sound.cue).map(|sample| f32::from(sample) * gain);
            world.samples.extend(samples);
        }
        world.samples.len() as u32
    })
}

/// What the last sound [`take_sound`] took told, by its name in `octowhere-sound`, as text. It
/// stays at [`text`] until the next call that fills it.
#[unsafe(no_mangle)]
pub extern "C" fn describe_sound() {
    with_world(|world| {
        world.text.clear();
        world.text.push_str(world.cue.map_or("", Cue::name));
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn sound() -> *const f32 {
    with_world(|world| world.samples.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn sample_rate() -> u32 {
    SAMPLE_RATE
}

/// Resets the selected device, as its reset button does: it starts again, through the
/// start-up when `start_up` is non-zero or on the clock face, and its node starts from what it
/// stored.
#[unsafe(no_mangle)]
pub extern "C" fn reset(start_up: u32) {
    with_world(|world| {
        world.devices[world.selected].reset(start_up != 0);
        if let Some(air) = &mut world.air {
            air.paced.sim.restart(world.selected);
        }
        world.relink();
    });
}

/// Has another member of the selected device's group do something, and returns the number of the
/// device that does, from 1, or [`SCRIPTED_MEMBER`] for one with no device on the page, or 0 where
/// there is no other member. `what` is to send the group a message (0), send the selected device
/// one (1), call the group for help (2), call that off (3), or ask to remove a member (4): the
/// third where there is one, and otherwise the selected device.
#[unsafe(no_mangle)]
pub extern "C" fn member_does(what: u32) -> u32 {
    with_world(|world| {
        let selected = world.selected;
        let device = &mut world.devices[selected];
        let text = SAYINGS[device.said % SAYINGS.len()];
        let Some(group) = device.stage.mesh().group else {
            return 0;
        };
        let now = device.now;
        if let Some(mesh) = &mut device.scripted {
            // The members take turns, but a call for help is one member's until it is over.
            let others: Vec<u8> = others(&group).collect();
            let calling = {
                let mut calls = mesh.messages().calls().map(|call| call.from);
                calls.rfind(|&from| from != group.own)
            };
            let next = others.get(device.said % others.len().max(1)).copied();
            let Some(from) = calling.filter(|_| what == 3).or(next) else {
                return 0;
            };
            match what {
                0 | 1 => {
                    let arrival = Arrival {
                        from,
                        to: (what == 1).then_some(group.own),
                        text,
                        ago: 0,
                        carriage: Carriage::Received,
                        unread: true,
                    };
                    mesh.arrive(arrival, now);
                }
                2 | 3 => {
                    if (what == 2) == calling.is_some() {
                        return 0;
                    }
                    mesh.call(from, what == 2, 0, now);
                }
                _ => {
                    let Some(&removed) = others.iter().find(|&&id| id != from) else {
                        return 0;
                    };
                    mesh.request_removal(from, removed, REMOVAL_US, now);
                }
            }
            device.said += 1;
            return SCRIPTED_MEMBER;
        }
        // The next device round that is on and in the group.
        let count = world.devices.len();
        let on = |n: usize| {
            let device = &world.devices[n];
            let own = device.stage.mesh().group.as_ref()?.own;
            (!device.powered_off && group.member(own).is_some()).then_some((n, own))
        };
        let Some((n, id)) = (1..count).find_map(|by| on((selected + by) % count)) else {
            return 0;
        };
        let Some(air) = &world.air else {
            return 0;
        };
        let text = Text::new(text.as_bytes()).expect("a saying is printable");
        let command = match what {
            0 => Command::Send { to: None, text },
            1 => Command::Send {
                to: Some(group.own),
                text,
            },
            2 => Command::Help,
            3 => Command::HelpOver,
            _ => {
                let third = others(&group).find(|&other| other != id);
                Command::Remove(third.unwrap_or(group.own))
            }
        };
        air.paced.sim.command(n, command);
        world.devices[selected].said += 1;
        n as u32 + 1
    })
}

/// A member of a scripted group, which has no device on the page.
const SCRIPTED_MEMBER: u32 = 100;

/// The ids of a group's members but this device.
fn others(group: &GroupView) -> impl Iterator<Item = u8> {
    group
        .members()
        .map(|(id, _)| id)
        .filter(|&id| id != group.own)
}

/// Which of the air's speeds runs, by its place in their list: 1, 2, 5, 10, 30, 60 and 120
/// virtual seconds a second.
#[unsafe(no_mangle)]
pub extern "C" fn speed() -> u32 {
    with_world(|world| world.air.as_ref().map_or(0, |air| air.paced.speed as u32))
}

#[unsafe(no_mangle)]
pub extern "C" fn set_speed(index: u32) {
    with_world(|world| {
        if let Some(air) = &mut world.air {
            air.paced.speed = (index as usize).min(SPEEDS.len() - 1);
        }
    });
}

/// The air's time since it started, in seconds.
#[unsafe(no_mangle)]
pub extern "C" fn air_seconds() -> f64 {
    with_world(|world| world.air.as_ref().map_or(0.0, |air| air.paced.sim.now_s()))
}

/// How the page has a packet from device `from` reach device `to`: 0 not at all, 1 in reach, 2
/// lossy.
#[unsafe(no_mangle)]
pub extern "C" fn link(from: u32, to: u32) -> u32 {
    with_world(|world| match world.air.as_ref() {
        Some(air) => match air.reach[from as usize % MOST][to as usize % MOST] {
            Reach::None => 0,
            Reach::InReach => 1,
            Reach::Lossy => 2,
        },
        None => 0,
    })
}

/// Sets how a packet from device `from` reaches device `to`, as [`link`] numbers it.
#[unsafe(no_mangle)]
pub extern "C" fn set_link(from: u32, to: u32, reach: u32) {
    with_world(|world| {
        let (from, to) = (from as usize, to as usize);
        if let Some(air) = &mut world.air
            && from != to
            && from.max(to) < world.devices.len()
        {
            air.reach[from][to] = match reach {
                0 => Reach::None,
                1 => Reach::InReach,
                _ => Reach::Lossy,
            };
            world.relink();
        }
    });
}

/// How many degrees × 10⁷ a metre is, north, and east at Dublin's latitude.
fn degrees_per_metre() -> (f64, f64) {
    let north = 1e7 / 111_320.0;
    let latitude = (f64::from(DUBLIN.0) / 1e7).to_radians();
    (north, north / latitude.cos())
}

/// Metres east and north of where the first device starts.
fn metres((latitude, longitude): (i32, i32)) -> (f64, f64) {
    let (north, east) = degrees_per_metre();
    (
        f64::from(longitude - DUBLIN.1) / east,
        f64::from(latitude - DUBLIN.0) / north,
    )
}

/// Moves device `n` to `east` and `north` metres from where the first device starts, which its
/// GNSS receiver reports from then on.
#[unsafe(no_mangle)]
pub extern "C" fn place(n: u32, east: f64, north: f64) {
    with_world(|world| {
        if let Some(device) = world.devices.get_mut(n as usize) {
            let (per_north, per_east) = degrees_per_metre();
            device.readings.position = (
                DUBLIN.0 + (north * per_north) as i32,
                DUBLIN.1 + (east * per_east) as i32,
            );
            device.sensors_changed = true;
        }
    });
}

/// Where every device stands, and where the selected device's node last heard each other device
/// was, as text, a line each: `at` or `held`, the device's number from 1, and metres east and
/// north. It stays at [`text`] until the next call that fills it.
#[unsafe(no_mangle)]
pub extern "C" fn describe_places() {
    with_world(|world| {
        let mut text = std::mem::take(&mut world.text);
        text.clear();
        for (n, device) in world.devices.iter().enumerate() {
            let (east, north) = metres(device.readings.position);
            let _ = writeln!(text, "at\t{}\t{east:.0}\t{north:.0}", n + 1);
        }
        let mesh = world.devices[world.selected].stage.mesh();
        if let Some(group) = &mesh.group
            && world.air.is_some()
        {
            for (_, member) in group.members().filter(|&(id, _)| id != group.own) {
                if let Some(coordinates) = member.coordinates {
                    let (east, north) = metres(coordinates);
                    // The air gives each device an address that ends in its number.
                    let n = member.mac[5];
                    let _ = writeln!(text, "held\t{}\t{east:.0}\t{north:.0}", n + 1);
                }
            }
        }
        world.text = text;
    });
}

/// The packets that have ended since the last call, as text, a line each: the sender's number
/// from 1, its length in bytes, and which devices heard it, a bit each, the first lowest. It
/// stays at [`text`] until the next call that fills it.
#[unsafe(no_mangle)]
pub extern "C" fn take_packets() {
    with_world(|world| {
        let mut text = std::mem::take(&mut world.text);
        text.clear();
        if let Some(air) = &world.air {
            for sent in air.paced.sim.take_recorded() {
                let _ = writeln!(
                    text,
                    "{}\t{}\t{}",
                    sent.sender + 1,
                    sent.bytes.len(),
                    sent.heard
                );
            }
        }
        world.text = text;
    });
}

/// What the selected device's node holds of its group, as text: its name, then its id, the
/// generation of the key it stored, its members and those it has heard, or that it has none.
/// It stays at [`text`] until the next call that fills it, [`text_len`] bytes long.
#[unsafe(no_mangle)]
pub extern "C" fn describe() {
    with_world(|world| {
        let n = world.selected;
        let device = &world.devices[n];
        let view = device.stage.mesh();
        let mut text = std::mem::take(&mut world.text);
        text.clear();
        let _ = writeln!(text, "{}", view.name);
        if device.powered_off {
            text.push_str("powered off");
        } else if let Some(group) = &view.group {
            let generation = world
                .air
                .as_ref()
                .and_then(|air| air.paced.sim.key(n))
                .map_or(0, |(_, generation)| generation);
            let members = group.members().count();
            let heard = group
                .members()
                .filter(|(_, member)| member.heard.is_some())
                .count();
            let _ = write!(
                text,
                "id {}, generation {generation}, {members} members, {heard} heard",
                group.own
            );
        } else {
            text.push_str("no group");
        }
        world.text = text;
    });
}

/// The log lines every node wrote since the last call, one a line: the device's number from
/// 1, the level, and the text, apart by tabs. Only the latest are kept. They stay at [`text`]
/// until the next call that fills it, [`text_len`] bytes long.
#[unsafe(no_mangle)]
pub extern "C" fn take_log() {
    with_world(|world| {
        let mut text = std::mem::take(&mut world.text);
        text.clear();
        if let Some(air) = &mut world.air {
            let (lines, next) = air.paced.sim.lines_since(air.taken);
            air.taken = next;
            for line in lines {
                let _ = writeln!(text, "{}\t{}\t{}", line.node + 1, line.level, line.text);
            }
        }
        world.text = text;
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn text() -> *const u8 {
    with_world(|world| world.text.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn text_len() -> u32 {
    with_world(|world| world.text.len() as u32)
}

/// The frame as RGBA, `WIDTH` × `HEIGHT`, row by row. It stays at this address until the next
/// [`start`].
#[unsafe(no_mangle)]
pub extern "C" fn pixels() -> *const u8 {
    with(|device| device.rgba.as_ptr().cast())
}

#[unsafe(no_mangle)]
pub extern "C" fn size() -> u32 {
    WIDTH as u32
}

/// The display's level against the stored one, which the page shows by dimming the frame.
#[unsafe(no_mangle)]
pub extern "C" fn light() -> f32 {
    with(|device| {
        let stored = device.stage.peripherals().brightness.max(1);
        (f32::from(device.stage.shown_level()) / f32::from(stored)).min(1.0)
    })
}

/// Where the device is: bit 0 while it starts up, bits 1–2 its rest (awake, dimming, on the
/// always-on face, dark), bit 4 once powered off, bits 5–9 what shows over the faces, and bits
/// 10–11 the face (0 clock, 1 compass, 2 members). Over the faces: nothing (0), the settings
/// panel (1), a screen it opened (2 brightness, 3 device, 4 clear, 5 zone picker, 6 replay,
/// 7 timeout, 8 always on, 10 group), the power-off confirmation (9), or the drawer (11
/// events, 12 messages, 13 an event, 14 managing history, 15 a conversation, 16 SEND TO, 17
/// a draft, 18 its review, 19 a removal's request, 20 declining it, 21 two that compete, 23 the
/// ready messages). HELP is 24.
#[unsafe(no_mangle)]
pub extern "C" fn status() -> u32 {
    with(|device| device.status())
}

/// Where the selected device's latest pairing is: none (0), searching (1), a device found (2),
/// exchanging keys (3), comparing the code (4), confirmed here (5), sending the group (6), storing
/// it (7), waiting for the last acknowledgement (8), done (9) or ended without a group (10).
#[unsafe(no_mangle)]
pub extern "C" fn pairing() -> u32 {
    with(|device| match &device.stage.mesh().pairing {
        None => 0,
        Some(pairing) => match pairing.phase {
            Phase::Searching => 1,
            Phase::Found => 2,
            Phase::Connecting => 3,
            Phase::Compare { .. } => 4,
            Phase::Waiting { .. } => 5,
            Phase::Transfer { .. } => 6,
            Phase::Storing => 7,
            Phase::Finishing => 8,
            Phase::Done(_) => 9,
            Phase::Ended(_) => 10,
        },
    })
}

/// How many messages the selected device shows, and how many calls for help are open among them.
#[unsafe(no_mangle)]
pub extern "C" fn messages_held() -> u32 {
    with(|device| device.stage.messages().map_or(0, |held| held.len() as u32))
}

#[unsafe(no_mangle)]
pub extern "C" fn calls_open() -> u32 {
    let calls = |held: &MessagesView| held.calls().count() as u32;
    with(|device| device.stage.messages().map_or(0, calls))
}

/// Whether the touch controller did not answer the last start-up, so that the screen takes no
/// touch.
#[unsafe(no_mangle)]
pub extern "C" fn touch_absent() -> u32 {
    with(|device| u32::from(device.readings.absent == Some(Part::Touch)))
}

/// What the last step flushed, as [`flushed_count`] runs of x, y, width and height on the
/// panel: the whole panel after a full redraw or a move, and otherwise the regions the display
/// core sends. It stays at this address until the next step.
#[unsafe(no_mangle)]
pub extern "C" fn flushed() -> *const i32 {
    with(|device| device.flushed.as_ptr().cast())
}

#[unsafe(no_mangle)]
pub extern "C" fn flushed_count() -> u32 {
    with(|device| device.flushed.len() as u32)
}

/// Pixel shift: the picture's position in the round in bits 0–3, plus 16 while it is pinned.
#[unsafe(no_mangle)]
pub extern "C" fn shift_state() -> u32 {
    with(|device| {
        let state = device.stage.shift_state();
        state.position() as u32 | u32::from(state.is_pinned()) << 4
    })
}

/// How far the picture shows moved on the panel, across and down. The start-up shows unmoved.
#[unsafe(no_mangle)]
pub extern "C" fn shift_x() -> i32 {
    with(|device| device.stage.shift().x)
}

#[unsafe(no_mangle)]
pub extern "C" fn shift_y() -> i32 {
    with(|device| device.stage.shift().y)
}

/// How long ago, in ms, the picture last moved.
#[unsafe(no_mangle)]
pub extern "C" fn shift_age() -> f64 {
    with(|device| {
        device
            .now
            .saturating_sub(device.stage.shift_state().moved_at()) as f64
            / 1_000.0
    })
}

/// Holds the picture at position `index` of the round, or with a negative `index` lets the
/// stage move it again.
#[unsafe(no_mangle)]
pub extern "C" fn pin_shift(index: i32) {
    with(|device| {
        let now = device.now;
        device.stage.pin_shift(usize::try_from(index).ok(), now);
    });
}

/// Sets a reading, by its place in [`Reading::ALL`].
#[unsafe(no_mangle)]
pub extern "C" fn set(reading: u32, value: f64) {
    with(|device| {
        let Some(&reading) = Reading::ALL.get(reading as usize) else {
            return;
        };
        device.readings.set(reading, value);
        match reading {
            Reading::Zone
            | Reading::Clock
            | Reading::Supply
            | Reading::Level
            | Reading::Fix
            | Reading::Receiver => {
                device.sensors_changed = true;
            }
            _ => device.readings_changed = true,
        }
    });
}

/// A reading, by its place in [`Reading::ALL`]. The stage changes some of them itself, as a
/// recalibration resets the calibration.
#[unsafe(no_mangle)]
pub extern "C" fn get(reading: u32) -> f64 {
    with(|device| {
        Reading::ALL
            .get(reading as usize)
            .map_or(f64::NAN, |&reading| device.readings.get(reading))
    })
}
