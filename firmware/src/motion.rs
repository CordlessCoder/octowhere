//! The IMU and the magnetometer, and the compass worked out from them.

use core::sync::atomic::{AtomicBool, Ordering};

use defmt::{debug, info, warn};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use embassy_time::{Duration, Instant, Timer};
use esp_hal::gpio::Input;
use octowhere::{
    motion::{
        compass::{
            AxisMap, Calibration, CalibrationEvent, CompassSensor, CompassView, Holds, LastSamples,
            StoredCalibration, Vec3,
        },
        fusion::Fusion,
        imu::{accel_micro_ms2, gyro_micro_rad_s},
    },
    peripherals::magnetometer::Bmm350,
    settings,
    ui::stage::Motion,
};

use crate::{SharedI2cDevice, saves};

type SensorImu = ph_qmi8658::Qmi8658I2c<SharedI2cDevice, core::convert::Infallible, Input<'static>>;
pub static MOTION_STATE: Signal<CriticalSectionRawMutex, Motion> = Signal::new();
/// Set by the frame loop while the compass or the member face shows; `motion_task` then samples
/// fast.
pub static COMPASS_ACTIVE: AtomicBool = AtomicBool::new(false);
pub static COMPASS_RECALIBRATE: AtomicBool = AtomicBool::new(false);

pub struct MotionTask {
    pub magnetometer: Option<Bmm350<SharedI2cDevice>>,
    pub imu: SensorImu,
    pub accel_lsb_per_g: i32,
    pub gyro_lsb_per_dps: i32,
    /// The compass calibration kept from before the restart.
    pub calibration: Option<StoredCalibration>,
}

/// Sensor axes into the screen frame of `ui::compass`, fitted from twelve logged poses by the
/// axis check screen and its fitting script, which git history keeps. Both chips sit face down on
/// their boards.
const IMU_AXES: AxisMap = AxisMap([(1, 1.0), (0, 1.0), (2, -1.0)]);
const MAG_AXES: AxisMap = AxisMap([(0, -1.0), (1, -1.0), (2, 1.0)]);
const MOTION_PERIOD: Duration = Duration::from_millis(250);
/// Faster than the frame loop redraws, so every frame has a fresh sample.
const COMPASS_PERIOD: Duration = Duration::from_millis(20);
/// The least time between two saves of a calibration that keeps moving, which spares the flash.
const CALIBRATION_SAVE_INTERVAL: Duration = Duration::from_secs(600);
/// The longest step the fusion integrates the gyro over, in seconds, so a stall does not throw
/// the orientation.
const MAX_FUSION_STEP: f32 = 0.3;

#[embassy_executor::task]
pub async fn motion_task(task: MotionTask) {
    let MotionTask {
        mut magnetometer,
        mut imu,
        accel_lsb_per_g,
        gyro_lsb_per_dps,
        calibration: mut stored,
    } = task;
    let mut calibration = stored.map_or(Calibration::new(), Calibration::resume);
    let mut stored_at: Option<Instant> = None;
    let mut fusion = Fusion::new();
    // The heading is set straight from the field when calibration completes, not left to
    // converge from wherever the uncalibrated field put it.
    let mut calibrated = false;
    // The latest calibrated field, for the interference check between magnetometer samples.
    let mut field: Option<Vec3> = None;
    let mut holds = Holds::default();
    let mut last_update: Option<Instant> = None;
    let mut last_samples = LastSamples::new(Instant::now().as_micros());
    let mut stopped = None;
    let mut last_log = Instant::now();

    loop {
        let compass_active = COMPASS_ACTIVE.load(Ordering::Relaxed);
        Timer::after(if compass_active {
            COMPASS_PERIOD
        } else {
            MOTION_PERIOD
        })
        .await;
        let log = last_log.elapsed() >= MOTION_PERIOD;
        if log {
            last_log = Instant::now();
        }
        if COMPASS_RECALIBRATE.swap(false, Ordering::Relaxed) {
            calibration = Calibration::new();
            // The new one is stored as soon as it is worked out.
            (stored, stored_at) = (None, None);
            calibrated = false;
            field = None;
            info!("[COMPASS] recalibrating");
        }
        let mut raw_field = None;
        let mut new_field = None;

        if let Some(magnetometer) = &mut magnetometer
            && magnetometer.data_ready().await.unwrap_or(false)
            && let Ok(data) = magnetometer.read_data().await
            && let Some(compensated) = magnetometer.compensate(&data)
        {
            if log {
                debug!(
                    "[BMM350] sample raw=({}, {}, {}) comp=({}, {}, {})uT temp={}C",
                    data.raw.x,
                    data.raw.y,
                    data.raw.z,
                    compensated.x_microtesla,
                    compensated.y_microtesla,
                    compensated.z_microtesla,
                    compensated.temperature_celsius
                );
            }
            let sample = [
                compensated.x_microtesla,
                compensated.y_microtesla,
                compensated.z_microtesla,
            ];
            let sample = MAG_AXES.apply(sample);
            let event = calibration.update(sample);
            let offset = calibration.offset();
            if event != CalibrationEvent::None {
                info!(
                    "[COMPASS] calibration {} offset={}uT radius={}uT",
                    event,
                    offset,
                    calibration.radius()
                );
            }
            if let Some(now) = calibration.stored()
                && stored.is_none_or(|stored| stored.moved(&now))
                && stored_at.is_none_or(|at| at.elapsed() >= CALIBRATION_SAVE_INTERVAL)
            {
                stored = Some(now);
                stored_at = Some(Instant::now());
                saves::queue(settings::Write::Compass(now.encode()));
            }
            last_samples.magnetometer(Instant::now().as_micros());
            raw_field = Some(sample);
            new_field = Some(core::array::from_fn(|axis| sample[axis] - offset[axis]));
            field = new_field;
        }
        let mut accel = None;
        let mut gyro = None;
        if let Ok(sample) = imu.read_sync_sample(&mut embassy_time::Delay).await {
            let accel_micro = sample.accel.map(|raw| {
                [raw.x, raw.y, raw.z].map(|axis| accel_micro_ms2(axis, accel_lsb_per_g))
            });
            let gyro_micro = sample.gyro.map(|raw| {
                [raw.x, raw.y, raw.z].map(|axis| gyro_micro_rad_s(axis, gyro_lsb_per_dps))
            });
            accel = accel_micro.map(|micro| IMU_AXES.apply(micro.map(|value| value as f32 / 1e6)));
            gyro = gyro_micro.map(|micro| IMU_AXES.apply(micro.map(|value| value as f32 / 1e6)));
            if log {
                debug!(
                    "[IMU] sample accel={} gyro={} si_accel={} si_gyro={}",
                    sample.accel, sample.gyro, accel_micro, gyro_micro
                );
            }
        }

        let now = Instant::now();
        let dt = last_update.map_or(0.0, |last: Instant| {
            ((now - last).as_micros() as f32 / 1e6).min(MAX_FUSION_STEP)
        });
        last_update = Some(now);
        if let Some(gyro) = gyro {
            if stopped == Some(CompassSensor::Motion) {
                // It turned unseen, so the orientation is set afresh rather than carried on.
                calibrated = false;
            }
            last_samples.motion(now.as_micros());
            let trusted = calibration.progress() >= 1.0;
            let trusted_field = new_field.filter(|field| trusted && !calibration.disturbed(*field));
            if trusted && !calibrated {
                calibrated = true;
                if let Some(accel) = accel {
                    fusion.reset(accel, trusted_field);
                }
            }
            fusion.update(gyro, accel, raw_field, trusted_field, dt);
        }
        let was = stopped;
        stopped = last_samples.stopped(now.as_micros());
        if stopped != was {
            warn!("[COMPASS] stopped sensor: {}", stopped);
        }
        let compass = match stopped {
            Some(sensor) => CompassView::without(sensor),
            None => CompassView::new(
                fusion.attitude(),
                field,
                &calibration,
                &mut holds,
                now.as_micros(),
            ),
        };
        if log && compass_active {
            debug!(
                "[COMPASS] screen accel={} field={}uT offset={}uT gyro_offset={} candidate={} view={}",
                accel,
                field,
                calibration.offset(),
                fusion.gyro_offset(),
                calibration
                    .candidate()
                    .map(|candidate| (candidate.progress(), candidate.residual())),
                compass
            );
        }
        MOTION_STATE.signal(Motion { compass });
    }
}
