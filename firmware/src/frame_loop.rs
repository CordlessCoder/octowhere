//! Steps the stage with what the other tasks report, draws it, and acts on what it asks for.

use alloc::boxed::Box;
use core::{cell::Cell, sync::atomic::Ordering};

use defmt::{info, warn};
use embassy_futures::select::{Either, Either4, select, select4};
use embassy_time::{Duration, Instant, Timer};
use embedded_graphics::prelude::*;
use octowhere::{
    chrome::{self, Dirty},
    peripherals::{
        power::PowerKey,
        touch::{Gesture, TouchData},
    },
    settings,
    ui::{
        screens::Gnss,
        stage::{
            Input as StageInput, Key as StageKey, Sensors, Stage, Store as Choice, Touch,
            TouchGesture,
        },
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
    saves,
    sensors::{KEY_PRESSES, SENSOR_STATE},
    touch::{TOUCH_POLL, TOUCH_WAKE_GESTURES, take_touch_read},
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

/// Steps and draws the stage for ever, handing each frame to the display core.
pub async fn frame_loop(mut stage: Stage, mut fb_st: Frames) {
    let mut prev_swap_draw = Duration::MIN;
    // The buffer drawn next last held the frame before the current one, so it repaints the
    // current step's damage as well as its own.
    let mut previous_changed = Box::new(Dirty::new_full());
    let mut repaint = Box::new(Dirty::new());
    #[cfg(feature = "damage-debug")]
    let mut outlined = Dirty::new();
    let mut last_touch_poll = Instant::now();
    let mut asked_wake_gestures = false;
    const TOUCH_REPOLL: Duration = Duration::from_micros(16_667);
    // A write waits for the frame showing its result to reach the panel, since the display
    // freezes while it runs: core 1 has flushed a frame once the swap after the one that
    // handed it over completes.
    let mut pending_write: Option<(settings::Write, u8)> = None;
    // Swaps left until the frame that switched the panel off has reached core 1, and the board
    // can power off.
    let mut power_off_after: Option<u8> = None;
    // The count of the mesh's views the stage has, and of its messages.
    let mut mesh_seen = 0;
    let mut messages_seen = 0;
    // A motion sample the stage had no use for yet, for the next step.
    let mut kept_motion = None;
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
            let mut wait_timeout = if stage.is_changing() {
                Duration::from_micros(0)
            } else if in_contact {
                TOUCH_REPOLL
            } else if stage.is_animating() {
                PANEL_FRAME
            } else {
                Duration::from_millis(250)
            };
            if let Some(due) = stage.next_change() {
                let until = Duration::from_micros(due.saturating_sub(Instant::now().as_micros()));
                wait_timeout = wait_timeout.min(until);
            }
            #[cfg(feature = "touch-inject")]
            if injector.is_stroking() {
                wait_timeout = wait_timeout.min(TOUCH_REPOLL);
            }
            // The member face samples motion every 20 ms, and most samples change nothing it
            // shows. Waiting resumes after one of those, until the same deadline.
            let deadline = Instant::now() + wait_timeout;
            let (touch_read, sensor_state, motion_state, boot, key, boot_key) = loop {
                let woke = match select4(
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
                    Either4::First(read) => (Some(read), None, None, None, None, None),
                    Either4::Second(Either4::First(state)) => {
                        (None, Some(state), None, None, None, None)
                    }
                    Either4::Second(Either4::Second(report)) => {
                        (None, None, None, Some(report), None, None)
                    }
                    Either4::Second(Either4::Third(key)) => {
                        (None, None, None, None, Some(key), None)
                    }
                    Either4::Second(Either4::Fourth(Either::First(key))) => {
                        (None, None, None, None, None, Some(key))
                    }
                    Either4::Second(Either4::Fourth(Either::Second(()))) | Either4::Fourth(()) => {
                        (None, None, None, None, None, None)
                    }
                    Either4::Third(state) => (None, None, Some(state), None, None, None),
                };
                if let (None, None, Some(motion), None, None, None) = woke
                    && !stage.needs_motion(&motion)
                {
                    kept_motion = Some(motion);
                    continue;
                }
                break woke;
            };
            let kept = kept_motion.take();
            let motion_state = motion_state.or(kept);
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
            match touch_read {
                Some(Ok(_)) => last_touch_poll = Instant::now(),
                Some(Err(())) => warn!("[TOUCH] read failed"),
                None => {}
            }
            // A stale read found no new report, so the stage hears nothing from it.
            let touch = match touch_read {
                Some(Ok(TouchData::Points(points))) => {
                    let mut positions = [None; 2];
                    for (slot, point) in points.iter().take(2).enumerate() {
                        positions[slot] = Some(Point::new(point.x as i32, point.y as i32));
                    }
                    Some(Touch::Contacts(positions))
                }
                Some(Ok(TouchData::Lifted(point))) => {
                    Some(Touch::Lifted(Point::new(point.x as i32, point.y as i32)))
                }
                Some(Ok(TouchData::Gesture(gesture))) => Some(Touch::Gesture(match gesture {
                    Gesture::Tap => TouchGesture::Tap,
                    Gesture::SwipeLeft => TouchGesture::SwipeLeft,
                    Gesture::SwipeRight => TouchGesture::SwipeRight,
                    Gesture::SwipeUp => TouchGesture::SwipeUp,
                    Gesture::SwipeDown => TouchGesture::SwipeDown,
                })),
                Some(Ok(TouchData::CoverGesture)) => Some(Touch::Cover),
                _ => None,
            };
            let key = key.map(|key| match key {
                PowerKey::Short => StageKey::Short,
                PowerKey::Long => StageKey::Long,
            });
            #[cfg(feature = "touch-inject")]
            let (touch, key) = {
                let (injected, pressed) = injector.next();
                (touch.or(injected), key.or(pressed))
            };
            let update = stage.step(StageInput {
                now: Instant::now().as_micros(),
                touch,
                motion: motion_state,
                sensors: sensor_state.map(|state| {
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
                }),
                boot,
                key,
                boot_key,
            });
            let wake_gestures = stage.watches_for_wake();
            if wake_gestures != asked_wake_gestures {
                TOUCH_WAKE_GESTURES.signal(wake_gestures);
                asked_wake_gestures = wake_gestures;
            }
            if let Some(request) = update.mesh {
                info!("[MESH] screens ask {}", request);
                if !mesh::request(request) {
                    warn!("[MESH] command queue full; {} dropped", request);
                }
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
                let write = match choice {
                    Choice::Brightness(level) => settings::Write::Brightness(level),
                    Choice::Timeout(timeout) => settings::Write::Timeout(timeout),
                    Choice::AlwaysOn(on) => settings::Write::AlwaysOn(on),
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
                };
                if let Some((earlier, _)) = pending_write.replace((write, 2)) {
                    saves::queue(earlier);
                }
            }
            if update.power_off {
                // Nothing more will show, so a write need not wait for its frame.
                if let Some((write, _)) = pending_write.take() {
                    saves::queue(write);
                }
                power_off_after = Some(2);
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

        let start = Instant::now();
        fb_st.swap().await;
        prev_swap_draw = start.elapsed();
        if let Some((write, swaps)) = pending_write.take() {
            if swaps > 1 {
                pending_write = Some((write, swaps - 1));
            } else {
                saves::queue(write);
            }
        }
        match power_off_after {
            Some(swaps) if swaps > 1 => power_off_after = Some(swaps - 1),
            Some(_) => {
                POWER_OFF.signal(());
                power_off_after = None;
            }
            None => {}
        }
    }
}
