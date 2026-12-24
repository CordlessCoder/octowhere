//! The PMIC and the RTC, the snapshot of every reading the screens are given, and powering off.

use core::cell::Cell;

use defmt::{debug, error, info, warn};
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel, signal::Signal,
};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use lc76g::GnssState;
#[cfg(feature = "fix-inject")]
use octowhere::ui::screens::GnssHealth;
use octowhere::{
    peripherals::{
        power::{Axp2101Power, PowerKey},
        rtc::{DateTime as RtcDateTime, Pcf85063aRtc},
    },
    tz,
    ui::{
        clock::{ClockState, ZoneState},
        screens::Battery,
    },
};

#[cfg(feature = "fix-inject")]
use crate::gnss::{GNSS_HEALTH, GPS_TIME, GpsTime};
use crate::{
    SharedI2cDevice,
    gnss::{GNSS_PARKED, GNSS_STATE},
    mesh, saves,
    zone::{ZONE_FIX, ZONE_STATE},
};

pub static SENSOR_STATE: Signal<CriticalSectionRawMutex, SensorSnapshot> = Signal::new();

/// A time a debugger writes for `sensor_task` to set the RTC to; `tools/rtc-inject.py` does.
#[cfg(feature = "rtc-inject")]
mod rtc_inject {
    use core::sync::atomic::{AtomicU32, Ordering};

    /// UTC seconds since 1970.
    #[unsafe(no_mangle)]
    static OCTOWHERE_RTC_INJECT_TIME: AtomicU32 = AtomicU32::new(0);
    /// 0 when none is pending, [`AS_RTC`] or [`AS_GNSS`]. The debugger writes it after the time.
    #[unsafe(no_mangle)]
    static OCTOWHERE_RTC_INJECT_MODE: AtomicU32 = AtomicU32::new(0);

    /// As though the RTC had kept the time: the clock shows it unconfirmed.
    pub const AS_RTC: u32 = 1;
    /// As though GNSS had just set it.
    pub const AS_GNSS: u32 = 2;

    /// Takes a pending time and its mode.
    pub fn take() -> Option<(u32, u32)> {
        let mode = OCTOWHERE_RTC_INJECT_MODE.swap(0, Ordering::Acquire);
        (mode != 0).then(|| (OCTOWHERE_RTC_INJECT_TIME.load(Ordering::Relaxed), mode))
    }
}
/// A position a debugger writes for the firmware to take as a GNSS fix, stamped with the RTC's
/// time; `tools/fix-inject.py` does.
#[cfg(feature = "fix-inject")]
pub mod fix_inject {
    use core::sync::atomic::{AtomicI32, AtomicU32, Ordering};

    /// Degrees × 10⁷.
    #[unsafe(no_mangle)]
    static OCTOWHERE_FIX_INJECT_LATITUDE: AtomicI32 = AtomicI32::new(0);
    #[unsafe(no_mangle)]
    static OCTOWHERE_FIX_INJECT_LONGITUDE: AtomicI32 = AtomicI32::new(0);
    /// 0 while none stands, [`SCREENS`] or [`MESH`]. The debugger writes it after the position.
    #[unsafe(no_mangle)]
    static OCTOWHERE_FIX_INJECT_ON: AtomicU32 = AtomicU32::new(0);

    /// The screens take the position as this device's fix.
    #[expect(dead_code, reason = "any value but MESH is taken this way")]
    pub const SCREENS: u32 = 1;
    /// The mesh takes it too, with GPS time from the RTC. Two RTCs disagree by more than the
    /// slots' guard, so only one device in a group may claim it.
    pub const MESH: u32 = 2;
    /// The HDOP an injected fix reports, in thousandths.
    pub const HDOP_MILLI: u32 = 1_000;

    /// The position standing as a fix, while one does, and whether the mesh takes it.
    pub fn position() -> Option<((i32, i32), bool)> {
        let on = OCTOWHERE_FIX_INJECT_ON.load(Ordering::Acquire);
        (on != 0).then(|| {
            (
                (
                    OCTOWHERE_FIX_INJECT_LATITUDE.load(Ordering::Relaxed),
                    OCTOWHERE_FIX_INJECT_LONGITUDE.load(Ordering::Relaxed),
                ),
                on == MESH,
            )
        })
    }
}
/// Power key presses, from `sensor_task`, which owns the PMIC, for the frame loop.
pub static KEY_PRESSES: Channel<CriticalSectionRawMutex, PowerKey, 2> = Channel::new();

/// How long the board may run on after the PMIC was told to power off, before it restarts.
const POWER_OFF_GRACE: Duration = Duration::from_secs(3);
/// How long powering off waits for the settings queued before it to be saved.
const SETTINGS_SETTLE: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SensorSnapshot {
    pub gnss: GnssState,
    pub clock: ClockState,
    pub zone: ZoneState,
    /// `None` while the power controller does not answer.
    pub battery: Option<Battery>,
    /// The last fix's latitude and longitude, kept while there is none.
    pub position: Option<(i32, i32)>,
}

pub struct SensorTask {
    pub power: Option<Axp2101Power<SharedI2cDevice>>,
    pub rtc: Option<Pcf85063aRtc<SharedI2cDevice>>,
    pub state: SensorSnapshot,
    pub rtc_sync_pending: bool,
}

#[embassy_executor::task]
pub async fn sensor_task(task: SensorTask) {
    let SensorTask {
        mut power,
        mut rtc,
        mut state,
        mut rtc_sync_pending,
    } = task;
    // Whether GNSS has set the clock since the firmware started.
    let mut clock_set = false;
    // Once a time is injected, GNSS no longer sets the clock, so a fix cannot undo it.
    #[cfg(feature = "rtc-inject")]
    let mut injected = false;
    #[cfg(not(feature = "rtc-inject"))]
    let injected = false;
    // The GPS time an injected fix gives the mesh, fixed as it starts so that slots hold still.
    #[cfg(feature = "fix-inject")]
    let mut injected_offset: Option<i64> = None;

    loop {
        Timer::after(Duration::from_millis(250)).await;

        if GNSS_PARKED.try_take().is_some() {
            power_off(power.as_mut()).await;
        }
        if let Some(power) = &mut power {
            match power.take_key_press().await {
                Ok(Some(key)) => {
                    info!("[PMIC] power key {}", key);
                    if KEY_PRESSES.try_send(key).is_err() {
                        warn!("[PMIC] key queue full, {} dropped", key);
                    }
                }
                Ok(None) => {}
                Err(_) => warn!("[PMIC] key read failed"),
            }
            let present = power.is_battery_present().await.ok();
            let battery_present = present.unwrap_or(false);
            let battery_mv = power.get_battery_voltage().await.ok();
            let vbus_mv = power.get_vbus_voltage().await.ok();
            let vsys_mv = power.get_system_voltage().await.ok();
            let percent = power.get_battery_percent().await.ok();
            let charging = power.is_charging().await.ok();
            let usb = power.is_vbus_in().await.ok();
            // A reading that failed keeps the last whole one rather than stand in a value.
            match (present, percent, battery_mv, charging, usb) {
                (Some(present), Some(percent), Some(millivolts), Some(charging), Some(usb)) => {
                    state.battery = Some(Battery {
                        present,
                        percent: percent.min(100),
                        millivolts,
                        charging,
                        usb,
                    });
                }
                _ => warn!("[PMIC] battery read failed"),
            }
            debug!(
                "[PMIC] sample battery_present={} VBAT={}mV VBUS={}mV VSYS={}mV",
                battery_present, battery_mv, vbus_mv, vsys_mv
            );
        }

        if let Some(gnss) = GNSS_STATE.try_take() {
            state.gnss = gnss;
        }
        #[cfg(feature = "rtc-inject")]
        if let Some((seconds, mode)) = rtc_inject::take()
            && let Some(rtc) = &mut rtc
        {
            let time = tz::DateTime::from_unix(seconds.into());
            let as_gnss = mode == rtc_inject::AS_GNSS;
            if !(2000..=2099).contains(&time.year) || !(mode == rtc_inject::AS_RTC || as_gnss) {
                warn!("[RTC] injection refused: {} mode={}", seconds, mode);
            } else {
                let rtc_time = RtcDateTime::with_weekday(
                    (time.year % 100) as u8,
                    time.month,
                    time.day,
                    time.weekday(),
                    time.hour,
                    time.minute,
                    time.second,
                );
                match rtc.set_time(&rtc_time).await {
                    Ok(()) => {
                        clock_set = as_gnss;
                        injected = true;
                        info!(
                            "[RTC] injected {:04}-{:02}-{:02} {:02}:{:02}:{:02} as {}",
                            time.year,
                            time.month,
                            time.day,
                            time.hour,
                            time.minute,
                            time.second,
                            if as_gnss { "GNSS" } else { "RTC" },
                        );
                    }
                    Err(_) => warn!("[RTC] injection failed"),
                }
            }
        }
        if state.gnss.utc.is_none() {
            rtc_sync_pending = true;
        } else if rtc_sync_pending
            && !injected
            && let Some(utc) = state.gnss.utc
            && let Some(rtc) = &mut rtc
        {
            if !(2000..=2099).contains(&utc.year) {
                warn!("[RTC] GNSS year outside RTC range: {}", utc.year);
            } else {
                let rtc_time = RtcDateTime::with_weekday(
                    (utc.year % 100) as u8,
                    utc.month,
                    utc.day,
                    utc.weekday,
                    utc.hours,
                    utc.minutes,
                    utc.seconds,
                );
                match rtc.set_time(&rtc_time).await {
                    Ok(()) => {
                        rtc_sync_pending = false;
                        clock_set = true;
                        info!(
                            "[RTC] synchronized from GNSS {:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
                            utc.year,
                            utc.month,
                            utc.day,
                            utc.hours,
                            utc.minutes,
                            utc.seconds,
                            utc.milliseconds,
                        );
                    }
                    Err(_) => warn!("[RTC] GNSS synchronization failed"),
                }
            }
        }
        let utc = match &mut rtc {
            Some(rtc) => rtc.get_time().await.ok(),
            None => None,
        };
        let utc = utc.map(|time| {
            tz::DateTime {
                year: 2000 + i32::from(time.year),
                month: time.month,
                day: time.day,
                hour: time.hours,
                minute: time.minutes,
                second: time.seconds,
            }
            .to_unix()
        });
        let stopped = rtc.as_ref().is_some_and(|rtc| rtc.oscillator_stopped());
        state.clock = ClockState {
            utc,
            set_from_gnss: clock_set,
            stopped,
        };
        if let Some(utc) = utc.filter(|_| !stopped) {
            mesh::RTC_TIME.lock(|time| time.set(Some((utc, Instant::now()))));
        }

        if let Some(fix) = state.gnss.fix {
            state.position = Some((fix.latitude.get(), fix.longitude.get()));
            ZONE_FIX.signal((fix.latitude.get(), fix.longitude.get()));
        }
        #[cfg(feature = "fix-inject")]
        match (fix_inject::position(), utc.filter(|_| !stopped)) {
            (Some((position, mesh_takes)), Some(utc)) => {
                let now = Instant::now();
                state.position = Some(position);
                ZONE_FIX.signal(position);
                GNSS_HEALTH.lock(|health| {
                    health.set(GnssHealth {
                        last_fix: Some(now.as_micros()),
                        ..health.get()
                    });
                });
                if mesh_takes {
                    let offset =
                        *injected_offset.get_or_insert(now.as_micros() as i64 - utc * 1_000_000);
                    GPS_TIME.lock(|time| {
                        time.set(Some(GpsTime {
                            offset,
                            updated: now,
                        }))
                    });
                    mesh::FIX.lock(|latest| {
                        latest.set(Some(mesh::Fix {
                            latitude: position.0,
                            longitude: position.1,
                            // The mesh's second, not the RTC's, which the offset left up to a
                            // second ahead: a packet leaves out a position stamped after it.
                            stamp: (now.as_micros() as i64 - offset).div_euclid(1_000_000) as u32,
                            quality: octowhere_mesh::packet::Quality::Autonomous,
                            hdop_milli: Some(fix_inject::HDOP_MILLI),
                        }))
                    });
                }
            }
            _ => injected_offset = None,
        }
        state.zone = ZONE_STATE.lock(Cell::get);

        SENSOR_STATE.signal(state);
    }
}

/// Powers the board off once the settings queued before it are saved, through the PMIC where
/// there is one, and restarts the board if it is still running after. `gnss_task` has parked
/// the GNSS module first.
async fn power_off(power: Option<&mut Axp2101Power<SharedI2cDevice>>) -> ! {
    let settled = with_timeout(SETTINGS_SETTLE, async {
        while !saves::all_done() {
            Timer::after(Duration::from_millis(10)).await;
        }
    })
    .await;
    if settled.is_err() {
        warn!("[SETTINGS] still saving; powering off anyway");
    }
    info!("[POWER] powering off");
    // The log line gets out before the rails drop.
    Timer::after(Duration::from_millis(50)).await;
    if let Some(power) = power {
        for _ in 0..2 {
            if power.power_off().await.is_ok() {
                break;
            }
            error!("[POWER] power off failed");
        }
    }
    // Still running, the PMIC did not cut the power: start again rather than sit dark.
    Timer::after(POWER_OFF_GRACE).await;
    error!("[POWER] still running after powering off; restarting");
    Timer::after(Duration::from_millis(50)).await;
    esp_hal::system::software_reset();
}
