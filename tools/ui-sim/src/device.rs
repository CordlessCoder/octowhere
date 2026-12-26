//! One device in the window: its stage, the readings the keyboard sets for it, its board keys
//! and its panel, stepped on whatever clock its board runs on.

use std::time::Duration;

use embedded_graphics::prelude::Point;
use minifb::Key;
use octowhere_ui::ui::{
    compass::CompassSensor,
    group::view::{MessagesView, Request},
    screens::PeripheralState,
    stage::Stage,
};
use octowhere_ui_script::{
    board::{Board, CLOCKS, Controls, RECEIVER_FAULTED, Readings, SUPPLIES, ZONES},
    sim::Sim as Scripted,
};

use crate::Panel;

/// Applies a reading's key to `board`, and says whether it was one.
fn press(board: &mut Board, key: Key, shift: bool) -> bool {
    let readings = &mut board.readings;
    let step = if shift { 1.0 } else { 5.0 };
    let tilt = if shift { 1 } else { 5 };
    match key {
        Key::Left => readings.heading -= step,
        Key::Right => readings.heading += step,
        Key::Up => readings.pitch += tilt,
        Key::Down => readings.pitch -= tilt,
        Key::Q => readings.roll -= tilt,
        Key::E => readings.roll += tilt,
        Key::C => {
            readings.calibration = match readings.calibration {
                0 => 54,
                100 => 0,
                _ => 100,
            }
        }
        Key::D => readings.disturbed = !readings.disturbed,
        Key::L => {
            readings.stopped = match readings.stopped {
                None => Some(CompassSensor::Motion),
                Some(CompassSensor::Motion) => Some(CompassSensor::Magnetometer),
                Some(CompassSensor::Magnetometer) => None,
            }
        }
        Key::T => readings.upright = !readings.upright,
        Key::Space => readings.spinning = !readings.spinning,
        _ => {
            match key {
                Key::Z => {
                    readings.zone = (readings.zone + 1) % ZONES.len();
                    readings.chosen = None;
                }
                Key::B => readings.supply = (readings.supply + 1) % SUPPLIES.len(),
                Key::Minus => readings.level = readings.level.saturating_sub(tilt as u8),
                Key::Equal => readings.level = (readings.level + tilt as u8).min(100),
                Key::G => readings.fix = !readings.fix,
                Key::N => readings.receiver = (readings.receiver + 1) % (RECEIVER_FAULTED + 1),
                Key::R => readings.clock = (readings.clock + 1) % CLOCKS.len(),
                _ => return false,
            }
            board.sensors_changed();
            return true;
        }
    }
    board.compass_changed();
    true
}

/// What a step asks of the device's surroundings.
#[derive(Default)]
pub struct Stepped {
    pub mesh: Option<Request>,
    /// The device powered off (false) or on again (true).
    pub powered: Option<bool>,
}

pub struct Device {
    pub stage: Stage,
    pub board: Board,
    pub panel: Panel,
    /// What prefixes the device's lines in the terminal.
    label: String,
    /// The mesh behind a device with no air around it: its other device pairs with whatever
    /// this one asks.
    scripted: Option<Scripted>,
    /// How many views the device's node had published when its stage last took one.
    pub seen: u32,
    /// How many times the device's node had published its messages when its stage last took
    /// them.
    pub messages_seen: u32,
    pub redraw: bool,
    pub powered_off: bool,
    /// The title's account of the last draw.
    pub drawn: Option<String>,
}

fn peripherals() -> PeripheralState {
    PeripheralState {
        firmware: "0.1.0",
        ..PeripheralState::default()
    }
}

impl Device {
    pub fn new(masked: bool, readings: Readings, label: String, scripted: bool) -> Self {
        let mut stage = Stage::new(peripherals());
        stage.use_messages(Box::leak(MessagesView::boxed()));
        Self {
            stage,
            board: Board::new(readings),
            panel: Panel::new(masked),
            label,
            scripted: scripted.then(|| Scripted::new(None)),
            seen: 0,
            messages_seen: 0,
            redraw: true,
            powered_off: false,
            drawn: None,
        }
    }

    /// Applies a reading's key, and says whether it was one.
    pub fn press(&mut self, key: Key, shift: bool) -> bool {
        press(&mut self.board, key, shift)
    }

    /// Starts the device again from power-on, as a reset does, keeping its readings but the
    /// zone the settings chose.
    pub fn reset(&mut self) {
        let messages = self.stage.take_messages();
        self.stage = Stage::starting(peripherals());
        if let Some(messages) = messages {
            messages.clear();
            self.stage.use_messages(messages);
        }
        self.messages_seen = 0;
        if let Some(scripted) = &mut self.scripted {
            scripted.view_mut();
            scripted.change_messages(|_| {});
        }
        let readings = Readings {
            chosen: None,
            ..self.board.readings
        };
        self.board = Board::starting(readings, None);
        // The clock may start again from zero.
        self.panel.forget_touch();
        (self.powered_off, self.redraw) = (false, true);
    }

    /// Lets go of every control without the press it would make, as giving the keyboard to
    /// another device does.
    pub fn release_controls(&mut self) {
        self.board.release_controls();
    }

    /// Steps the stage at `now` on the device's clock, with UTC at `utc_s`, a finger at
    /// `contact` and `held` of its controls, and draws what changed.
    pub fn step(
        &mut self,
        now: u64,
        utc_s: i64,
        contact: Option<Point>,
        held: Controls,
    ) -> Stepped {
        let mut stepped = Stepped::default();
        if self.powered_off {
            // Only the power controller watches the key now.
            if self.board.powers_on(held.power, now) {
                println!("{}powered on", self.label);
                self.reset();
                self.board.powered_on();
                stepped.powered = Some(true);
            }
            return stepped;
        }
        if let Some(scripted) = &mut self.scripted {
            scripted.show(&mut self.stage, now);
        }
        let input = self.board.input(&self.stage, now, utc_s, contact, held);
        let update = self.stage.step(input);
        self.board.apply(&self.stage, &update);
        if update.power_off {
            println!("{}powered off; hold K 512 ms to power on", self.label);
            self.powered_off = true;
            self.panel.forget_touch();
            stepped.powered = Some(false);
        }
        if let Some(request) = update.mesh {
            println!("{}mesh {request:?}", self.label);
            match &mut self.scripted {
                Some(scripted) => scripted.request(request, now),
                None => stepped.mesh = Some(request),
            }
        }
        if let Some(sound) = update.sound {
            println!(
                "{}sound {}, {}",
                self.label,
                sound.cue.name(),
                sound.volume.label()
            );
        }
        if let Some(level) = update.brightness {
            println!("{}brightness {level}", self.label);
        }
        if let Some(store) = update.store {
            println!("{}store {store:?}", self.label);
        }
        if let Some((pixels_drawn, took)) = self.panel.draw(&self.stage, self.redraw) {
            self.drawn = Some(describe(&self.stage, pixels_drawn, took));
            self.redraw = false;
        }
        stepped
    }
}

fn describe(stage: &Stage, pixels_drawn: u32, took: Duration) -> String {
    format!(
        "{:?}, {} px drawn in {:.2} ms on the host",
        stage.screen(),
        pixels_drawn,
        took.as_secs_f64() * 1e3
    )
}
