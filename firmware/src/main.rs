#![feature(impl_trait_in_assoc_type)]
#![feature(allocator_api)]
#![no_std]
#![no_main]
// These replace the frame loop or the mesh, and leave what they replace unused.
#![cfg_attr(
    any(
        feature = "fontdue-target-bench",
        feature = "lora-link-tx",
        feature = "lora-link-rx"
    ),
    allow(unused)
)]
#![deny(clippy::mem_forget)]
#![warn(unused_must_use)]
#[cfg(all(feature = "lora-link-tx", feature = "lora-link-rx"))]
compile_error!("lora-link-tx and lora-link-rx are mutually exclusive");
extern crate alloc;

use alloc::boxed::Box;
use core::future::Future;
use defmt::{debug, error, info, warn};
use embassy_embedded_hal::shared_bus::asynch::i2c::I2cDevice;
use embassy_executor::{SendSpawner, Spawner};
use embassy_futures::join::join5;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel, mutex::Mutex};
use embassy_time::{Duration, Instant, TimeoutError, Timer, with_timeout};
use esp_hal::{
    gpio::{Input, InputConfig, Level, Output, OutputConfig, Pull},
    i2c::master::I2c,
    peripherals,
    time::Rate,
    timer::timg::TimerGroup,
};
use esp_println as _;
use lc76g::{Lc76g, NmeaParser};
use octowhere::{
    board, chrome,
    motion::compass::{CompassSensor, CompassView, StoredCalibration},
    peripherals::{
        magnetometer::{Bmm350, MagnetometerError},
        power::{Axp2101Error, Axp2101Power},
        rtc::{Pcf85063aRtc, RtcError},
        touch::{Cst9217, Cst9217Config, Cst9217Error},
    },
    reference_position::{Position, Tracker},
    settings::{self, Store},
    tz::DATABASE,
    ui::{
        screens::{DEFAULT_BRIGHTNESS, PeripheralState},
        settings::choice_label,
        stage::{Motion, Stage},
        startup::{self, Outcome, Part, Report},
    },
};
use static_cell::StaticCell;

use esp_alloc as _;

#[cfg(feature = "fontdue-target-bench")]
mod bench;
mod boot_key;
mod display;
mod frame_loop;
mod gnss;
mod lora;
mod mesh;
mod motion;
mod recovery;
mod rest;
mod saves;
mod sensors;
mod sound;
mod touch;
#[cfg(feature = "touch-inject")]
mod touch_inject;
mod zone;

use crate::{
    boot_key::boot_key_task,
    frame_loop::frame_loop,
    gnss::{GNSS_SETTLE, GnssTask, answer_gnss, gnss_task, restart_gnss},
    lora::{LoraPath, RadioTask, radio_task, reset_lora, start_lora},
    motion::{MOTION_STATE, MotionTask, motion_task},
    rest::{Awake, Rest},
    saves::settings_task,
    sensors::{SensorSnapshot, SensorTask, sensor_task},
    sound::{Speaker, sound_task},
    touch::touch_task,
    zone::{ZONE_STATE, ZoneTracker, zone_task},
};

esp_bootloader_esp_idf::esp_app_desc!();

/// Runs every task that uses the I2C bus on core 0 from a software interrupt, so the GNSS and
/// radio timing preempts the frame loop instead of waiting for it to yield. Once `bring_up` has
/// spawned them, nothing in thread mode may take the bus: two tasks here waiting on it wake each
/// other in turn and never let a thread-mode holder run to release it.
static BUS_EXECUTOR: StaticCell<esp_rtos::embassy::InterruptExecutor<2>> = StaticCell::new();
type I2cBus = I2c<'static, esp_hal::Async>;
type SharedI2cDevice = I2cDevice<'static, CriticalSectionRawMutex, I2cBus>;

static I2C_BUS: StaticCell<Mutex<CriticalSectionRawMutex, I2cBus>> = StaticCell::new();
pub static PSRAM_HEAP: esp_alloc::EspHeap = esp_alloc::EspHeap::empty();

/// A view of messages made in place in PSRAM, kept while the firmware runs: tens of kilobytes.
fn psram_messages() -> &'static mut octowhere::ui::group::view::MessagesView {
    // SAFETY: `Zeroable` promises that all zeroes is a valid view.
    Box::leak(unsafe { Box::new_zeroed_in(&PSRAM_HEAP).assume_init() })
}

#[esp_hal::main]
fn main() -> ! {
    static EXECUTOR: StaticCell<esp_rtos::embassy::Executor> = StaticCell::new();
    let executor = EXECUTOR.init_with(esp_rtos::embassy::Executor::new);
    executor.run(|spawner| {
        spawner.spawn(async_main(spawner).unwrap());
    })
}

/// What `bring_up` takes to `BUS_EXECUTOR`.
struct BringUp {
    parts: Parts,
    mesh: mesh::Start,
    calibration: Option<StoredCalibration>,
    /// The last GNSS fix stored, for the GNSS module.
    last_fix: Option<Position>,
    /// Spawns onto the thread-mode executor.
    threads: SendSpawner,
}

/// Spawns `bring_up` from inside `BUS_EXECUTOR`, whose own spawner takes tasks that are not
/// `Send`.
#[embassy_executor::task]
async fn start_bring_up(bring_up_with: BringUp) {
    // SAFETY: this runs as an embassy task, polled with the executor's own context.
    let spawner = unsafe { Spawner::for_current_executor() }.await;
    spawner.spawn(bring_up(bring_up_with).unwrap());
}

/// What each part gets before the self-test fails it. The touch controller's own start-up
/// settles for 220 ms, and the magnetometer's reads its trim in steps with waits between.
const POWER_DEADLINE: Duration = Duration::from_millis(200);
const CLOCK_DEADLINE: Duration = Duration::from_millis(200);
const TOUCH_DEADLINE: Duration = Duration::from_millis(600);
const MOTION_DEADLINE: Duration = Duration::from_millis(500);
const MAGNET_DEADLINE: Duration = Duration::from_millis(500);
/// Reading the radio's version and configuring it takes about 2 ms over its own SPI bus.
const RADIO_DEADLINE: Duration = Duration::from_millis(200);
/// How long the GNSS gets to answer before it is reset, and in all, a reset and its settle
/// included.
const GNSS_ANSWER: Duration = Duration::from_millis(1500);
const GNSS_DEADLINE: Duration = Duration::from_millis(4500);

/// When boot starts checking each part and how the check ends, for the self-test.
static BOOT_REPORTS: Channel<CriticalSectionRawMutex, Report, { 2 * startup::PARTS }> =
    Channel::new();

/// Runs one part's bring-up against its deadline and reports when it starts and how it ended.
/// Returns whether the part answered.
async fn probe(
    part: Part,
    deadline: Duration,
    bring_up: impl Future<Output = Result<(), Outcome>>,
) -> bool {
    if BOOT_REPORTS.try_send(Report::Started(part)).is_err() {
        warn!("[BOOT] report queue full, {} start not shown", part);
    }
    let started = Instant::now();
    let outcome = match with_timeout(deadline, bring_up).await {
        Ok(Ok(())) => Outcome::Answered,
        Ok(Err(outcome)) => outcome,
        Err(TimeoutError) => Outcome::NoReply,
    };
    info!(
        "[BOOT] {} {} in {}ms",
        part,
        outcome,
        started.elapsed().as_millis()
    );
    if BOOT_REPORTS
        .try_send(Report::Decided(part, outcome))
        .is_err()
    {
        warn!("[BOOT] report queue full, {} not shown", part);
    }
    outcome == Outcome::Answered
}

/// The peripherals the parts behind the self-test take.
struct Parts {
    i2c: peripherals::I2C0<'static>,
    scl: peripherals::GPIO14<'static>,
    sda: peripherals::GPIO15<'static>,
    lora_spi: peripherals::SPI3<'static>,
    lora_sck: peripherals::GPIO16<'static>,
    lora_mosi: peripherals::GPIO43<'static>,
    lora_miso: peripherals::GPIO17<'static>,
    lora_cs: peripherals::GPIO18<'static>,
    lora_dio0: peripherals::GPIO44<'static>,
    touch_rst: peripherals::GPIO40<'static>,
    touch_int: peripherals::GPIO11<'static>,
    imu_int2: peripherals::GPIO21<'static>,
    sound: sound::Parts,
}

#[embassy_executor::task]
async fn async_main(spawner: Spawner) {
    let (stage, fb_st, rest) = start(spawner);
    frame_loop(stage, fb_st, rest).await;
}

/// Starts everything the frame loop runs beside. The start's own values take kilobytes of stack,
/// so its frame is apart from the frame loop's, which everything else runs on top of.
#[inline(never)]
fn start(spawner: Spawner) -> (&'static mut Stage, display::Frames, Rest) {
    // A third of the heap lives in the RAM the bootloader frees, which is not static memory, so
    // core 0's stack gets the rest of DRAM.
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: 64 * 1024);
    esp_alloc::heap_allocator!(size: 128 * 1024);
    // The glyph raster, at the most any screen draws, before anything else can split the heap: the
    // start-up's other buffers leave no block large enough for it to grow into later.
    let raster = chrome::raster_buffer();

    // PERF: How low do we want to drop the clock speed?
    let peripherals =
        esp_hal::init(esp_hal::Config::default().with_cpu_clock(esp_hal::clock::CpuClock::_240MHz));
    // The panel's reset runs out while the settings load, before core 1 starts the controller.
    let mut panel_reset = Output::new(peripherals.GPIO39, Level::Low, OutputConfig::default());
    esp_hal::delay::Delay::new().delay_micros(co5300::RESET_PULSE_US);
    panel_reset.set_high();
    let panel_reset_at = Instant::now();

    let psram_config = esp_hal::psram::PsramConfig {
        mode: esp_hal::psram::PsramMode::OctalSpi,
        size: esp_hal::psram::PsramSize::AutoDetect,
        core_clock: None,
        flash_frequency: esp_hal::psram::FlashFreq::FlashFreq80m,
        ram_frequency: esp_hal::psram::SpiRamFreq::Freq80m,
    };
    // SAFETY: the PSRAM is mapped for as long as the firmware runs, and only this heap uses it.
    unsafe {
        let psram = esp_hal::psram::Psram::new(peripherals.PSRAM, psram_config);
        let (start, size) = psram.raw_parts();
        PSRAM_HEAP.add_region(esp_alloc::HeapRegion::new(
            start,
            size,
            esp_alloc::MemoryCapability::External.into(),
        ));
    }
    let crash = recovery::start();
    let timg0 = TimerGroup::new(peripherals.TIMG0);

    // Before the scheduler starts, since its idle hook could sleep from then on.
    let rest = Rest::new(Awake::hold());
    #[cfg(not(feature = "light-sleep"))]
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);
    #[cfg(feature = "light-sleep")]
    esp_rtos::start_with_idle_hook(
        timg0.timer0,
        peripherals.FROM_CPU_INTR0,
        esp_rtos::sleep::configure(peripherals.LPWR).light_sleep_hook,
    );

    #[cfg(feature = "fontdue-target-bench")]
    {
        embassy_futures::block_on(bench::run_fontdue_target_benchmark(chrome::FONTS[0]));
    }

    recovery::arm(peripherals.RTC_TIMER);
    // Settings load before the display core starts, since a flash read holds it.
    // SAFETY: the display core has not started, and `settings_task` holds it for every write.
    // The seed only spreads wear across pages, so the RNG need not be at full entropy.
    let seed = esp_hal::rng::Rng::new().random();
    let mut store = unsafe { Store::new(esp_storage::FlashStorage::new(peripherals.FLASH), seed) };
    let saved = store.load();
    let last_crash = recovery::keep(&mut store, crash);
    let restarted_from = last_crash.as_ref().and_then(recovery::Last::told);
    // The ADC's noise makes the RNG truly random, which the mesh's keys and nonces need. It
    // stays on.
    static TRNG_SOURCE: StaticCell<esp_hal::rng::TrngSource<'static>> = StaticCell::new();
    TRNG_SOURCE.init(esp_hal::rng::TrngSource::new(
        peripherals.RNG,
        peripherals.ADC1,
    ));
    let mesh_saved = store.load_mesh();
    info!(
        "[SETTINGS] zone mode={} manual={} automatic={} brightness={} timeout={} always_on={} sound={} position={}",
        saved.zone_mode,
        saved.manual_zone.map(|zone| DATABASE.zone(zone).name),
        saved.automatic_zone.map(|zone| DATABASE.zone(zone).name),
        saved.brightness,
        saved.timeout.map(|timeout| timeout.label()),
        saved.always_on.map(choice_label),
        saved.volume.map(|volume| volume.label()),
        saved.position.is_some(),
    );
    spawner.spawn(settings_task(store).unwrap());
    if let Some(last_crash) = last_crash {
        spawner.spawn(recovery::report_task(last_crash).unwrap());
    }
    #[cfg(feature = "pair-inject")]
    spawner.spawn(mesh::inject::task().unwrap());
    // The board has no pull-up of its own on GPIO0 past reset.
    let boot_key = Input::new(
        peripherals.GPIO0,
        InputConfig::default().with_pull(Pull::Up),
    );
    spawner.spawn(boot_key_task(boot_key).unwrap());

    // The panel comes up first, so the self-test shows while the parts come up behind it.
    let fb_st = display::start(
        display::Panel {
            sck: peripherals.GPIO38,
            sio0: peripherals.GPIO4,
            sio1: peripherals.GPIO5,
            sio2: peripherals.GPIO6,
            sio3: peripherals.GPIO7,
            cs: peripherals.GPIO12,
            te: peripherals.GPIO13,
            reset: panel_reset,
            reset_at: panel_reset_at,
            spi: peripherals.SPI2,
            dma: peripherals.DMA_CH2,
        },
        peripherals.CPU_CTRL,
        peripherals.FROM_CPU_INTR1,
    );
    // Making the identity's keys takes a while, and needs no flash.
    let mesh_start = mesh_start(mesh_saved);
    mesh::publish_start(&mesh_start);

    static STAGE: StaticCell<Stage> = StaticCell::new();
    let stage = STAGE.init(Stage::starting(PeripheralState {
        brightness: saved.brightness.unwrap_or(DEFAULT_BRIGHTNESS),
        timeout: saved.timeout.unwrap_or_default(),
        always_on: saved.always_on.unwrap_or_default(),
        volume: saved.volume.unwrap_or_default(),
        firmware: env!("CARGO_PKG_VERSION"),
        ..PeripheralState::default()
    }));
    stage.use_raster(raster);
    if let Some(crash) = restarted_from {
        stage.restarted_from(crash);
    }
    stage.use_messages(psram_messages());
    mesh::lend_messages(psram_messages());
    let parts = Parts {
        i2c: peripherals.I2C0,
        scl: peripherals.GPIO14,
        sda: peripherals.GPIO15,
        lora_spi: peripherals.SPI3,
        lora_sck: peripherals.GPIO16,
        lora_mosi: peripherals.GPIO43,
        lora_miso: peripherals.GPIO17,
        lora_cs: peripherals.GPIO18,
        lora_dio0: peripherals.GPIO44,
        touch_rst: peripherals.GPIO40,
        touch_int: peripherals.GPIO11,
        imu_int2: peripherals.GPIO21,
        sound: sound::Parts {
            i2s: peripherals.I2S0,
            dma: peripherals.DMA_CH0,
            mclk: peripherals.GPIO42,
            bclk: peripherals.GPIO9,
            ws: peripherals.GPIO45,
            dout: peripherals.GPIO8,
            amplifier: peripherals.GPIO46,
        },
    };
    let zones = ZoneTracker::new(saved.zone_mode, saved.manual_zone, saved.automatic_zone);
    ZONE_STATE.lock(|state| state.set(zones.state()));
    spawner.spawn(zone_task(zones).unwrap());
    // The self-test's checks run there too, above thread mode, so that its frames do not hold
    // them up.
    let bus = BUS_EXECUTOR
        .init(esp_rtos::embassy::InterruptExecutor::new(
            peripherals.FROM_CPU_INTR2,
        ))
        .start(esp_hal::interrupt::Priority::Priority1);
    bus.spawn(
        start_bring_up(BringUp {
            parts,
            mesh: mesh_start,
            calibration: saved.compass,
            last_fix: saved.position,
            threads: spawner.make_send(),
        })
        .unwrap(),
    );
    (stage, fb_st, rest)
}

/// The mesh's identity and group as stored, making the identity on first boot.
fn mesh_start(saved: settings::MeshSaved) -> mesh::Start {
    let mac = esp_hal::efuse::base_mac_address();
    let mac: [u8; 6] = mac.as_bytes()[..6].try_into().expect("a six-byte MAC");
    let seed = match saved.seed {
        settings::Seed::Stored(seed) => Some(seed),
        // One for this run alone, which leaves the stored one for the next.
        settings::Seed::Unread => mesh::random(),
        settings::Seed::Missing => mesh::random().inspect(|&seed| {
            info!("[MESH] made this device's key pair");
            if saves::queue_group(settings::GroupWrite::Identity(seed)).is_none() {
                warn!("[MESH] the key pair could not be queued to store");
            }
        }),
    };
    let seed = seed.unwrap_or_else(|| {
        // Without a random source the device cannot pair; this key is never stored.
        warn!("[MESH] no random source for a key pair");
        [0; 32]
    });
    mesh::Start {
        me: octowhere_mesh::identity::Identity::new(
            seed,
            mac,
            saved
                .name
                .unwrap_or_else(|| octowhere_mesh::members::Name::from_mac(&mac)),
        ),
        group: saved.group,
        sequence: saved.sequence,
        rekey: saved.rekey,
        kept: saved.kept,
        notes: saved.notes,
    }
}

/// Brings up every part behind the self-test, each against its deadline, then starts the tasks
/// that own them and hands the touch controller to the frame loop. A part that fails is left
/// out, and its owner runs without it.
#[embassy_executor::task]
async fn bring_up(bring_up_with: BringUp) {
    let BringUp {
        parts,
        mesh,
        calibration,
        last_fix,
        threads,
    } = bring_up_with;
    // SAFETY: this runs as an embassy task, polled with the executor's own context.
    let bus = unsafe { Spawner::for_current_executor() }.await;

    // The I²C pull-ups share VCC3V3 with the secondary board.
    Timer::after(Duration::from_millis(board::I2C_POWER_SETTLE_MS)).await;

    // A device can end a read early, which leaves the peripheral waiting for commands that never
    // run; without a deadline the driver yields for ever, and a yield on `BUS_EXECUTOR` starves
    // the core. The timeout is about nine byte times at the bus clock.
    let i2c = I2c::new(
        parts.i2c,
        esp_hal::i2c::master::Config::default()
            .with_frequency(Rate::from_hz(board::I2C_FREQ_HZ))
            .with_software_timeout(esp_hal::i2c::master::SoftwareTimeout::PerByte(
                esp_hal::time::Duration::from_micros(200),
            )),
    )
    .expect("I2C failed")
    .with_scl(parts.scl)
    .with_sda(parts.sda)
    .into_async();
    let i2c_bus: &'static Mutex<CriticalSectionRawMutex, I2cBus> =
        I2C_BUS.init(Mutex::<CriticalSectionRawMutex, _>::new(i2c));
    let i2c = I2cDevice::new(i2c_bus);
    // Not a part of the self-test: a device that cannot be heard is still whole.
    bus.spawn(sound_task(Speaker::new(parts.sound, i2c.clone())).unwrap());

    let mut power = Axp2101Power::new(i2c.clone());
    let answered = probe(Part::Power, POWER_DEADLINE, async {
        power.init().await.map_err(|error| match error {
            Axp2101Error::I2c(_) => Outcome::NoReply,
            Axp2101Error::WrongChipId(_) => Outcome::BadReply,
        })?;
        power
            .configure_power_key()
            .await
            .map_err(|_| Outcome::NoReply)
    })
    .await;
    if answered && let Ok(sources) = power.power_sources().await {
        info!(
            "[PMIC] powered on by {=u8:#04x}, last off by {=u8:#04x}",
            sources.on, sources.off
        );
    }
    let power = answered.then_some(power);
    if reset_lora(i2c.clone()).await.is_err() {
        error!("[TCA9554] unavailable; the GNSS and LoRa resets and the RF switch are not driven");
    }

    let mut rtc = Pcf85063aRtc::new(i2c.clone());
    let touch_rst = Output::new(parts.touch_rst, Level::High, OutputConfig::default());
    let touch_int = Input::new(parts.touch_int, InputConfig::default());
    let mut touch = Cst9217::new(i2c.clone(), touch_rst, touch_int, embassy_time::Delay);
    let gyro_range = ph_qmi8658::GyroRange::Dps512;
    let accel_range = ph_qmi8658::AccelRange::G2;
    let lpf = ph_qmi8658::LowPassFilterMode::OdrPercent2_62;
    let config = ph_qmi8658::Config {
        accel: Some(ph_qmi8658::AccelConfig {
            range: accel_range,
            odr: ph_qmi8658::AccelOutputDataRate::Hz125,
            lpf: Some(lpf),
        }),
        gyro: Some(ph_qmi8658::GyroConfig {
            range: gyro_range,
            odr: ph_qmi8658::GyroOutputDataRate::Hz125,
            lpf: Some(lpf),
        }),
    };
    let mut imu = ph_qmi8658::Qmi8658::with_i2c_config(
        i2c.clone(),
        None::<core::convert::Infallible>,
        Some(Input::new(parts.imu_int2, InputConfig::default())),
        config,
        // The QMI8658 I2C output registers are low-byte first.
        ph_qmi8658::I2cConfig::new(board::IMU_I2C_ADDR).with_big_endian(false),
    );
    let mut magnetometer = Bmm350::new(i2c.clone());
    // The parts on the I²C bus come up while the GNSS module settles, each on its own so that
    // one part's waits overlap the others'. Their transactions still take turns on the bus.
    let ((), rtc_ok, touch_ok, imu_ok, magnetometer_ok) = join5(
        async {
            // Counted from the timer's start: the module powered up with the board, before it.
            // A module that a restart left held in reset is released by `reset_lora`, just before
            // this, and has `GNSS_ANSWER` to start in instead.
            debug!("[GNSS] STARTUP settle_begin");
            Timer::at(Instant::MIN + GNSS_SETTLE).await;
            debug!("[GNSS] STARTUP settle_complete");
        },
        probe(Part::Clock, CLOCK_DEADLINE, async {
            rtc.init().await.map_err(|_| Outcome::NoReply)?;
            match rtc.get_time().await {
                Ok(time) => info!(
                    "[RTC] OK 20{:02}-{:02}-{:02} {:02}:{:02}:{:02}",
                    time.year, time.month, time.day, time.hours, time.minutes, time.seconds
                ),
                // It read, and holds no valid time. The clock face shows that.
                Err(RtcError::InvalidDateTime) => warn!("[RTC] TIME_INVALID"),
                Err(RtcError::I2c(_)) => return Err(Outcome::NoReply),
            }
            Ok(())
        }),
        probe(Part::Touch, TOUCH_DEADLINE, async {
            touch.init().await.map_err(|error| match error {
                Cst9217Error::I2CError(_) | Cst9217Error::ResetError(_) => Outcome::NoReply,
                Cst9217Error::IDMismatch
                | Cst9217Error::NoFirmware
                | Cst9217Error::InvalidCheckcode => Outcome::BadReply,
            })
        }),
        probe(Part::Motion, MOTION_DEADLINE, async {
            let outcome = |error| match error {
                ph_qmi8658::Error::Bus | ph_qmi8658::Error::NotPresent => Outcome::NoReply,
                _ => Outcome::BadReply,
            };
            imu.init(&mut embassy_time::Delay).await.map_err(outcome)?;
            imu.set_mode_with_delay(
                &mut embassy_time::Delay,
                ph_qmi8658::OperatingMode::AccelGyroOnly,
            )
            .await
            .map_err(outcome)?;
            imu.set_sync_sample(true).await.map_err(outcome)
        }),
        probe(Part::Magnet, MAGNET_DEADLINE, async {
            let outcome = |error| match error {
                MagnetometerError::I2c(_) => Outcome::NoReply,
                _ => Outcome::BadReply,
            };
            magnetometer.init().await.map_err(outcome)?;
            magnetometer
                .start_normal_mode()
                .await
                .map_err(|_| Outcome::NoReply)?;
            Timer::after(Duration::from_millis(15)).await;
            if !magnetometer
                .data_ready()
                .await
                .map_err(|_| Outcome::NoReply)?
            {
                return Err(Outcome::BadReply);
            }
            let data = magnetometer
                .read_data()
                .await
                .map_err(|_| Outcome::NoReply)?;
            let compensated = magnetometer.compensate(&data).ok_or(Outcome::BadReply)?;
            debug!(
                "[BMM350] COMP x={}uT y={}uT z={}uT temp={}C",
                compensated.x_microtesla,
                compensated.y_microtesla,
                compensated.z_microtesla,
                compensated.temperature_celsius
            );
            Ok(())
        }),
    )
    .await;

    let mut gnss = Lc76g::new(i2c.clone(), embassy_time::Delay);
    // Resetting the module clears its time, so it is reset only when it does not answer: a module
    // left stuck by the firmware before this one needs it.
    let mut gnss_reset = false;
    // The check passes once the module answers. `gnss_task` configures it, off the radio's path.
    let gnss_ok = probe(Part::Gnss, GNSS_DEADLINE, async {
        if matches!(
            with_timeout(GNSS_ANSWER, answer_gnss(&mut gnss)).await,
            Ok(Ok(()))
        ) {
            return Ok(());
        }
        warn!("[GNSS] no answer; resetting it");
        gnss_reset = true;
        restart_gnss(&mut i2c.clone()).await?;
        answer_gnss(&mut gnss).await
    })
    .await;
    // The module starts without a time after a reset or a power-on. A reset of the chip alone,
    // by the button or a debugger, reads as a power-on too, since both drive `CHIP_PU`.
    let powered_on = matches!(
        esp_hal::system::reset_reason(),
        Some(esp_hal::rtc_cntl::SocResetReason::ChipPowerOn)
    );
    info!(
        "[BOOT] answered: power={} clock={} touch={} motion={} magnet={} gnss={}",
        power.is_some(),
        rtc_ok,
        touch_ok,
        imu_ok,
        magnetometer_ok,
        gnss_ok
    );

    // The radio's check comes last: its start scrolls the self-test to the radio's row.
    let mut lora = None;
    probe(Part::Radio, RADIO_DEADLINE, async {
        lora = Some(
            start_lora(
                parts.lora_spi,
                parts.lora_sck,
                parts.lora_mosi,
                parts.lora_miso,
                parts.lora_cs,
            )
            .await?,
        );
        Ok(())
    })
    .await;
    let radio = match lora {
        Some(lora) => Some(RadioTask {
            lora,
            dio0: Input::new(parts.lora_dio0, InputConfig::default()),
            path: LoraPath::new(
                i2c_bus,
                !((1 << board::EXIO_GPS_RESET)
                    | (1 << board::EXIO_LORA_RESET)
                    | (1 << board::EXIO_LORA_TX_SWITCH)),
            ),
            mesh,
        }),
        None => {
            threads.spawn(mesh::offline(mesh).unwrap());
            None
        }
    };

    if touch_ok {
        touch.set_config(Cst9217Config {
            mirror_x: true,
            mirror_y: true,
            scale_x: None,
            scale_y: None,
            swap_xy: false,
        });
        let (resolution, (firmware, checksum)) = (touch.resolution(), touch.firmware());
        info!(
            "[TOUCH] OK resolution={}x{} firmware={=u32:#x} checksum={=u32:#x}",
            resolution.width, resolution.height, firmware, checksum
        );
    }

    bus.spawn(
        sensor_task(SensorTask {
            power,
            rtc: rtc_ok.then_some(rtc),
            state: SensorSnapshot::default(),
            rtc_sync_pending: true,
        })
        .unwrap(),
    );
    bus.spawn(
        gnss_task(GnssTask {
            gnss,
            nmea_parser: NmeaParser::new(),
            exio: i2c.clone(),
            rtc: rtc_ok.then(|| Pcf85063aRtc::new(i2c.clone())),
            configure: gnss_ok,
            needs_references: gnss_reset || powered_on,
            last_fix: Tracker::new(last_fix),
        })
        .unwrap(),
    );
    // The compass needs the IMU for its tilt. Without it, it shows NO DATA and says why.
    if imu_ok {
        bus.spawn(
            motion_task(MotionTask {
                magnetometer: magnetometer_ok.then_some(magnetometer),
                imu,
                accel_lsb_per_g: ph_qmi8658::accel_lsb_per_g(accel_range),
                gyro_lsb_per_dps: ph_qmi8658::gyro_lsb_per_dps(gyro_range),
                calibration,
            })
            .unwrap(),
        );
    } else {
        MOTION_STATE.signal(Motion {
            compass: CompassView::without(CompassSensor::Motion),
        });
    }
    if touch_ok {
        bus.spawn(touch_task(touch).unwrap());
    }
    if let Some(radio) = radio {
        bus.spawn(radio_task(radio).unwrap());
    }
    info!(
        "[MEM] internal_used={} psram_used={}",
        esp_alloc::HEAP.used(),
        PSRAM_HEAP.used()
    );
}
