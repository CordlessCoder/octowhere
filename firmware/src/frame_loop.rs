//! Steps the stage with what the other tasks report, draws it, and acts on what it asks for.

use alloc::boxed::Box;
use core::{cell::Cell, sync::atomic::Ordering};

use defmt::{info, warn};
use embassy_futures::select::{Either, Either4, select, select4};
use embassy_time::{Duration, Instant, Timer};
use embedded_graphics::prelude::*;
use octowhere::{
    chrome::{self, Dirty},
    crash::Part,
    peripherals::{
        power::PowerKey,
        touch::{Gesture, TouchData},
    },
    settings,
    ui::{
        screens::Gnss,
        stage::{
            Input as StageInput, Key as StageKey, Motion, Sensors, Stage, Store as Choice, Touch,
            TouchGesture,
        },
        startup::Report,
    },
};

#[cfg(feature = "fix-inject")]
use crate::sensors::fix_inject;
#[cfg(feature = "touch-inject")]
use crate::touch_inject;
use crate::{
    BOOT_REPORTS,
    boot_key::BOOT_KEY_PRESSES,
    display::{DISPLAY_UP, Frames, SwapState},
    gnss::{GNSS_HEALTH, POWER_OFF},
    mesh,
    motion::{COMPASS_ACTIVE, COMPASS_RECALIBRATE, MOTION_STATE},
    recovery,
    rest::Rest,
    saves,
    sensors::{KEY_PRESSES, SENSOR_STATE, SensorSnapshot},
    sound,
    touch::{TOUCH_POLL, TOUCH_WAKE_GESTURES, TouchRead, take_touch_read},
    zone::{ZONE_CHOICE, ZoneChoice},
};

/// The panel's frame, from TE's period. The charging gauge changes no faster, so the frame loop
/// steps it once a frame rather than as fast as it can.
const PANEL_FRAME: Duration = Duration::from_micros(16_800);

/// Marks the one-pixel border of `region`.
#[cfg(feature = "damage-debug")]
fn add_outline(damage: &mut Dirty, region: embedded_graphics::primitives::Rectangle) {
    let Some(corner) = region.bottom_right() else {
        return;
    };
    let (left, top) = (region.top_left.x, region.top_left.y);
    for (from, to) in [
        ((left, top), (corner.x, top)),
        ((left, corner.y), (corner.x, corner.y)),
        ((left, top), (left, corner.y)),
        ((corner.x, top), (corner.x, corner.y)),
    ] {
        damage.add(embedded_graphics::primitives::Rectangle::with_corners(
            Point::new(from.0, from.1),
            Point::new(to.0, to.1),
        ));
    }
}

/// How often the touch controller is asked again while a finger is down.
const TOUCH_REPOLL: Duration = Duration::from_micros(16_667);

/// What ended the frame loop's wait.
enum Woke {
    Touch(TouchRead),
    Sensors(SensorSnapshot),
    Motion(Motion),
    Boot(Report),
    PowerKey(PowerKey),
    BootKey(StageKey),
    /// The deadline, or a change to the mesh, which every step looks for.
    Nothing,
}

async fn wait_until(deadline: Instant) -> Woke {
    match select4(
        take_touch_read(),
        select4(
            SENSOR_STATE.wait(),
            BOOT_REPORTS.receive(),
            KEY_PRESSES.receive(),
            select(BOOT_KEY_PRESSES.receive(), mesh::VIEW_CHANGED.wait()),
        ),
        MOTION_STATE.wait(),
        Timer::at(deadline),
    )
    .await
    {
        Either4::First(read) => Woke::Touch(read),
        Either4::Second(Either4::First(state)) => Woke::Sensors(state),
        Either4::Second(Either4::Second(report)) => Woke::Boot(report),
        Either4::Second(Either4::Third(key)) => Woke::PowerKey(key),
        Either4::Second(Either4::Fourth(Either::First(key))) => Woke::BootKey(key),
        Either4::Third(motion) => Woke::Motion(motion),
        Either4::Second(Either4::Fourth(Either::Second(()))) | Either4::Fourth(()) => Woke::Nothing,
    }
}

/// How long the stage can go without a step if nothing arrives.
fn step_timeout(stage: &Stage) -> Duration {
    let timeout = if stage.is_changing() {
        Duration::MIN
    } else if stage.in_contact() {
        TOUCH_REPOLL
    } else if stage.is_animating() {
        PANEL_FRAME
    } else {
        Duration::from_millis(250)
    };
    match stage.next_change() {
        Some(due) => timeout.min(Duration::from_micros(
            due.saturating_sub(Instant::now().as_micros()),
        )),
        None => timeout,
    }
}

/// The stage's input for what woke the loop, all but its time. `kept_motion` is a sample held
/// back from an earlier wake, which a newer one replaces.
fn stage_input(woke: Woke, kept_motion: Option<Motion>) -> StageInput {
    let mut input = StageInput {
        motion: kept_motion,
        ..StageInput::default()
    };
    match woke {
        Woke::Touch(read) => input.touch = read.ok().and_then(touch_input),
        Woke::Sensors(state) => input.sensors = Some(sensors_input(&state)),
        Woke::Motion(motion) => input.motion = Some(motion),
        Woke::Boot(report) => input.boot = Some(report),
        Woke::PowerKey(key) => {
            input.key = Some(match key {
                PowerKey::Short => StageKey::Short,
                PowerKey::Long => StageKey::Long,
            });
        }
        Woke::BootKey(key) => input.boot_key = Some(key),
        Woke::Nothing => {}
    }
    input
}

/// `None` for a stale read: it found no new report, so the stage hears nothing from it.
fn touch_input(read: TouchData) -> Option<Touch> {
    Some(match read {
        TouchData::Points(points) => {
            let mut positions = [None; 2];
            for (slot, point) in positions.iter_mut().zip(points.iter()) {
                *slot = Some(Point::new(point.x as i32, point.y as i32));
            }
            Touch::Contacts(positions)
        }
        TouchData::Lifted(point) => Touch::Lifted(Point::new(point.x as i32, point.y as i32)),
        TouchData::Gesture(gesture) => Touch::Gesture(match gesture {
            Gesture::Tap => TouchGesture::Tap,
            Gesture::SwipeLeft => TouchGesture::SwipeLeft,
            Gesture::SwipeRight => TouchGesture::SwipeRight,
            Gesture::SwipeUp => TouchGesture::SwipeUp,
            Gesture::SwipeDown => TouchGesture::SwipeDown,
        }),
        TouchData::CoverGesture => Touch::Cover,
        TouchData::Stale => return None,
    })
}

fn sensors_input(state: &SensorSnapshot) -> Sensors {
    let signal = state.gnss.signal;
    // The HDOP of a fix a debugger stands in, while one does.
    #[cfg(feature = "fix-inject")]
    let injected = fix_inject::position().map(|_| fix_inject::HDOP_MILLI);
    #[cfg(not(feature = "fix-inject"))]
    let injected: Option<u32> = None;
    Sensors {
        clock: state.clock,
        zone: state.zone,
        battery: state.battery,
        gnss: Gnss {
            fix: state.gnss.fix.is_some() || injected.is_some(),
            in_use: signal.satellites_used.get(),
            in_view: signal.satellites_in_view.get(),
            position: state.position,
            hdop_milli: signal.hdop.map(|hdop| hdop.get()).or(injected),
            health: GNSS_HEALTH.lock(Cell::get),
        },
    }
}

/// What to store for a setting chosen on the screens. Passes a zone on to `zone_task` too.
fn setting_write(choice: Choice) -> settings::Write {
    match choice {
        Choice::Brightness(level) => settings::Write::Brightness(level),
        Choice::Timeout(timeout) => settings::Write::Timeout(timeout),
        Choice::AlwaysOn(on) => settings::Write::AlwaysOn(on),
        Choice::Sound(volume) => settings::Write::Sound(volume),
        Choice::ManualZone(zone) => {
            ZONE_CHOICE.signal(ZoneChoice::Manual(zone));
            settings::Write::ManualZone(zone)
        }
        Choice::AutomaticZone => {
            ZONE_CHOICE.signal(ZoneChoice::Automatic);
            settings::Write::Automatic
        }
        Choice::Clear => {
            ZONE_CHOICE.signal(ZoneChoice::Cleared);
            settings::Write::Clear
        }
    }
}

/// Holds a value until the frame it was set in has reached the panel. Core 1 has flushed a
/// frame once the swap after the one that handed it over completes.
struct OnceFlushed<T>(Option<(T, u8)>);

impl<T> Default for OnceFlushed<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> OnceFlushed<T> {
    /// Returns the value this replaces, if one was still held.
    fn set(&mut self, value: T) -> Option<T> {
        self.0.replace((value, 2)).map(|(value, _)| value)
    }

    fn take(&mut self) -> Option<T> {
        self.0.take().map(|(value, _)| value)
    }

    /// Counts a completed swap, and returns the value once its frame is on the panel.
    fn swapped(&mut self) -> Option<T> {
        let (value, swaps) = self.0.take()?;
        if swaps > 1 {
            self.0 = Some((value, swaps - 1));
            return None;
        }
        Some(value)
    }
}

/// Steps and draws the stage for ever, handing each frame to the display core.
pub async fn frame_loop(mut stage: Stage, mut fb_st: Frames, mut rest: Rest) {
    let mut prev_swap_draw = Duration::MIN;
    // The buffer drawn next last held the frame before the current one, so it repaints the
    // current step's damage as well as its own.
    let mut previous_changed = Box::new(Dirty::new_full());
    let mut repaint = Box::new(Dirty::new());
    #[cfg(feature = "damage-debug")]
    let mut outlined = Dirty::new();
    let mut last_touch_poll = Instant::now();
    let mut asked_wake_gestures = false;
    // A write waits for the frame showing its result to reach the panel, since the display
    // freezes while it runs.
    let mut pending_write = OnceFlushed::default();
    // Powering off waits for the frame that switched the panel off.
    let mut power_off = OnceFlushed::default();
    // The count of the mesh's views the stage has, and of its messages.
    let mut mesh_seen = 0;
    let mut messages_seen = 0;
    // A motion sample the stage had no use for yet, for the next step.
    let mut kept_motion = None;
    #[cfg(feature = "sound-demo")]
    let mut demo = sound::Demo::default();
    #[cfg(feature = "touch-inject")]
    let mut injector = touch_inject::Injector::default();
    // The start-up's sequence runs from the stage's first step, so that step waits for a panel
    // that can show it.
    DISPLAY_UP.wait().await;
    loop {
        let start = Instant::now();
        {
            let state = fb_st.get();
            let SwapState {
                fb,
                dirty,
                timings,
                drawn,
                shift,
                brightness,
                display_on,
                #[cfg(feature = "damage-debug")]
                debug_changed,
            } = state;
            let fb = &mut **fb;
            // Keep reading while either tracker holds a contact, or neither sees it lift.
            let in_contact = stage.in_contact();
            if in_contact && last_touch_poll.elapsed() >= TOUCH_REPOLL {
                TOUCH_POLL.signal(());
            }
            #[cfg_attr(not(feature = "touch-inject"), expect(unused_mut))]
            let mut wait_timeout = step_timeout(&stage);
            #[cfg(feature = "touch-inject")]
            if injector.is_stroking() {
                wait_timeout = wait_timeout.min(TOUCH_REPOLL);
            }
            // The member face samples motion every 20 ms, and most samples change nothing it
            // shows. Waiting resumes after one of those, until the same deadline.
            let deadline = Instant::now() + wait_timeout;
            let woke = loop {
                let woke = wait_until(deadline).await;
                if let Woke::Motion(motion) = woke
                    && !stage.needs_motion(&motion)
                {
                    kept_motion = Some(motion);
                    continue;
                }
                break woke;
            };
            let kept_motion = kept_motion.take();
            // A change that came with another wake is taken here too.
            if let Some(seen) = stage.update_mesh(|view| mesh::view_since(mesh_seen, view)) {
                mesh_seen = seen;
            }
            stage.update_messages(
                |messages| match mesh::messages_since(messages_seen, messages) {
                    Some(seen) => {
                        messages_seen = seen;
                        true
                    }
                    None => false,
                },
            );
            if let Woke::Touch(read) = &woke {
                match read {
                    Ok(_) => last_touch_poll = Instant::now(),
                    Err(()) => warn!("[TOUCH] read failed"),
                }
            }
            let mut input = stage_input(woke, kept_motion);
            #[cfg(feature = "touch-inject")]
            {
                let (injected, pressed) = injector.next();
                input.touch = input.touch.or(injected);
                input.key = input.key.or(pressed);
            }
            input.now = Instant::now().as_micros();
            let update = stage.step(input);
            let wake_gestures = stage.watches_for_wake();
            if wake_gestures != asked_wake_gestures {
                TOUCH_WAKE_GESTURES.signal(wake_gestures);
                asked_wake_gestures = wake_gestures;
            }
            rest.set(wake_gestures && !stage.is_changing());
            if let Some(request) = update.mesh {
                info!("[MESH] screens ask {}", request);
                if !mesh::request(request) {
                    warn!("[MESH] command queue full; {} dropped", request);
                }
            }
            if let Some(sound) = update.sound {
                sound::play(sound);
            }
            #[cfg(feature = "sound-demo")]
            if input.boot_key == Some(StageKey::Short) {
                sound::play(demo.next(stage.peripherals().volume));
            }
            if update.recalibrate {
                info!("[COMPASS] recalibrating on request");
                COMPASS_RECALIBRATE.store(true, Ordering::Relaxed);
            }
            *brightness = update.brightness;
            *display_on = update.display_on;
            *shift = stage.shift();
            if let Some(on) = update.display_on {
                info!("[DISPLAY] panel {=str}", if on { "on" } else { "off" });
            }
            if let Some(choice) = update.store {
                info!("[SETTINGS] chosen {}", choice);
                if let Some(earlier) = pending_write.set(setting_write(choice)) {
                    saves::queue(earlier);
                }
            }
            if update.power_off {
                // Nothing more will show, so a write need not wait for its frame.
                if let Some(write) = pending_write.take() {
                    saves::queue(write);
                }
                power_off.set(());
            }
            COMPASS_ACTIVE.store(update.samples_fast, Ordering::Relaxed);
            let changed = stage.changed();
            (*repaint).clone_from(&previous_changed);
            repaint.extend(changed);
            if !*drawn {
                repaint.make_full();
                *drawn = true;
            }
            #[cfg(feature = "touch-inject")]
            touch_inject::drawing(fb.buffer());
            if repaint.is_full() {
                stage.draw(fb);
            } else if !repaint.is_empty() {
                stage.draw(&mut chrome::Clip::new(fb, &repaint));
            }
            // The panel already shows the step before, so only this step's pixels change on it.
            dirty.clone_from(changed);
            #[cfg(feature = "damage-debug")]
            {
                // Erase the outlines the last flush drew, and outline this step's damage.
                dirty.extend(&outlined);
                outlined.clear();
                for region in dirty.rectangles(chrome::FLUSH_OVERHEAD) {
                    if changed.intersects(&region) {
                        add_outline(&mut outlined, region);
                    }
                }
                debug_changed.clone_from(changed);
            }
            (*previous_changed).clone_from(changed);

            timings.frametime = start.elapsed();
            timings.swap_draw = prev_swap_draw;

            #[cfg(feature = "timing-log")]
            info!(
                "timing draw: frame={}us swap={}us",
                timings.frametime.as_micros(),
                timings.swap_draw.as_micros(),
            );
        }

        // Before the swap, which core 1 can hold up: it answers for itself.
        recovery::heard(Part::Frames);
        let start = Instant::now();
        fb_st.swap().await;
        prev_swap_draw = start.elapsed();
        if let Some(write) = pending_write.swapped() {
            saves::queue(write);
        }
        if power_off.swapped().is_some() {
            POWER_OFF.signal(());
        }
    }
}
