//! Restarting after a crash: the panic handler, the watchdog that catches a hang, and the record
//! either leaves for the next start, which stores it.
//!
//! The watchdog is the RTC's, which runs whatever the cores do. It is fed only while both cores,
//! the frame loop and the bus tasks all keep going (`crash::Pulse`), so a hang in any of them
//! restarts the board. A panic restarts it at once, and the watchdog does if the panic cannot.

use alloc::boxed::Box;
use core::{
    cell::RefCell,
    panic::PanicInfo,
    sync::atomic::{AtomicU32, Ordering},
};

use defmt::{error, info, warn};
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};
use embassy_time::Timer;
use esp_backtrace::Backtrace;
use esp_hal::{
    Persistable, peripherals,
    rtc_cntl::{Rtc, RwdtStage, RwdtStageAction, SocResetReason},
    system::Cpu,
    time::{Duration, Instant},
};
use octowhere::{
    crash::{self, Cause, MESSAGE, Memory, Part, Pulse, Record, Stopped},
    settings::Store,
    tz,
};

use octowhere_ui::ui::events;

use crate::PSRAM_HEAP;

struct Kept(Memory);

// SAFETY: a `Memory` is atomic words, which take any bit pattern.
unsafe impl Persistable for Kept {}

/// The RTC's fast memory keeps this through every reset but the loss of power, which clears it.
#[esp_hal::ram(unstable(rtc_fast, persistent))]
static MEMORY: Kept = Kept(Memory::new());

/// How long the start-up has until every part has been heard from. Formatting the settings on the
/// first start and a GNSS module that has to be reset both take seconds.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the firmware may go without a part being heard from. Powering off takes `sensor_task`
/// from its loop for up to 8 s.
const RUN_TIMEOUT: Duration = Duration::from_secs(15);
/// How long the log gets to leave over USB before a panic restarts the board.
const LOG_DRAIN_MS: u32 = 50;
/// A log read over USB misses the first seconds of a start, so the last crash waits for them.
const REPORT_AFTER: embassy_time::Duration = embassy_time::Duration::from_secs(5);

struct Watchdog {
    /// `None` until it is armed.
    rtc: Option<Rtc<'static>>,
    pulse: Pulse,
    /// Fed once, so it holds to `RUN_TIMEOUT`.
    running: bool,
}

static WATCHDOG: Mutex<CriticalSectionRawMutex, RefCell<Watchdog>> =
    Mutex::new(RefCell::new(Watchdog {
        rtc: None,
        pulse: Pulse::new(),
        running: false,
    }));

fn uptime_ms() -> u32 {
    Instant::now().duration_since_epoch().as_millis() as u32
}

/// Starts the watchdog. Every part owes it [`heard`] from here on.
pub fn arm(timer: peripherals::RTC_TIMER<'static>) {
    let mut rtc = Rtc::new(timer);
    rtc.rwdt.enable();
    rtc.rwdt.set_timeout(RwdtStage::Stage0, START_TIMEOUT);
    // The default resets the RTC too, and with it the record.
    rtc.rwdt
        .set_stage_action(RwdtStage::Stage0, RwdtStageAction::ResetCore);
    rtc.rwdt.feed();
    WATCHDOG.lock(|watchdog| watchdog.borrow_mut().rtc = Some(rtc));
}

/// Tells the watchdog that `part` still runs.
pub fn heard(part: Part) {
    WATCHDOG.lock(|watchdog| {
        let watchdog = &mut *watchdog.borrow_mut();
        let now = uptime_ms();
        MEMORY.0.heard(part, now);
        if !watchdog.pulse.heard(part, now) {
            return;
        }
        let Some(rtc) = &mut watchdog.rtc else {
            return;
        };
        if !watchdog.running {
            watchdog.running = true;
            rtc.rwdt.set_timeout(RwdtStage::Stage0, RUN_TIMEOUT);
        }
        rtc.rwdt.feed();
    });
}

/// Keeps the RTC's time for a crash's record.
pub fn note_utc(seconds: i64) {
    MEMORY.0.utc(u32::try_from(seconds).unwrap_or(0));
}

/// A radio operation under way, until it is dropped. One that never ends stops the watchdog being
/// fed. An operation inside another ends the outer one's watch with its own, so it comes last.
pub struct RadioOperation(());

impl RadioOperation {
    pub fn start() -> Self {
        set_radio(Some(uptime_ms()));
        Self(())
    }
}

impl Drop for RadioOperation {
    fn drop(&mut self) {
        set_radio(None);
    }
}

fn set_radio(started: Option<u32>) {
    WATCHDOG.lock(|watchdog| {
        MEMORY.0.radio(started);
        watchdog.borrow_mut().pulse.radio(started);
    });
}

/// The start of the ELF's SHA-256, which espflash writes into the image. `sha256sum` of the ELF
/// gives the same.
fn build() -> u32 {
    // The compiler knows only the zeroes it holds before espflash fills it in.
    // SAFETY: the static is initialised, and nothing writes it.
    let description = unsafe { core::ptr::read_volatile(&raw const crate::ESP_APP_DESC) };
    let [a, b, c, d, ..] = *description.app_elf_sha256();
    u32::from_be_bytes([a, b, c, d])
}

/// Takes the crash that ended the last run, if one did, and waits before going on where the
/// firmware has crashed several times in a row.
pub fn start() -> Option<Box<Record, &'static esp_alloc::EspHeap>> {
    let ended = match esp_hal::system::reset_reason() {
        Some(SocResetReason::CoreRtcWdt | SocResetReason::SysRtcWdt) => crash::Ended::Watchdog,
        Some(SocResetReason::CoreSw) => crash::Ended::Restart,
        _ => crash::Ended::Outside,
    };
    let (record, streak) = MEMORY.0.start(ended);
    let hold = crash::hold_seconds(streak);
    if hold > 0 {
        warn!("[CRASH] {} crashes in a row; starting in {}s", streak, hold);
        esp_hal::delay::Delay::new().delay_millis(hold * 1000);
    }
    MEMORY.0.run(build());
    record.map(|record| Box::new_in(record, &PSRAM_HEAP))
}

/// The last crash, to log.
pub struct Last {
    record: Box<Record, &'static esp_alloc::EspHeap>,
    /// How many crashes there have been.
    count: u32,
    /// It ended the run before this one.
    fresh: bool,
}

/// Stores `crash`, or finds the last one stored. Call it before the display core starts.
#[inline(never)]
pub fn keep(
    store: &mut Store,
    crash: Option<Box<Record, &'static esp_alloc::EspHeap>>,
) -> Option<Last> {
    let stored = store.load_crash();
    let Some(record) = crash else {
        return stored.map(|(record, count)| Last {
            record: Box::new_in(record, &PSRAM_HEAP),
            count,
            fresh: false,
        });
    };
    let count = stored.map_or(0, |(_, count)| count).saturating_add(1);
    if !store.save_crash(&record, count) {
        warn!("[CRASH] the crash was not stored");
    }
    Some(Last {
        record,
        count,
        fresh: true,
    })
}

impl Last {
    /// What the screens tell of it, if it ended the run before this one.
    pub fn told(&self) -> Option<events::Crash> {
        self.fresh.then(|| events::Crash {
            cause: match self.record.cause() {
                Cause::Panic(core) => events::Cause::Panic(core),
                Cause::Hang => {
                    events::Cause::Hang(self.record.stopped().map(|first| match first {
                        Stopped::StartUp => events::Stopped::StartUp,
                        Stopped::Part(Part::Frames) => events::Stopped::Frames,
                        Stopped::Part(Part::Display) => events::Stopped::Display,
                        Stopped::Part(Part::Sensors) => events::Stopped::Sensors,
                        Stopped::Radio => events::Stopped::Radio,
                    }))
                }
            },
            ran: self.record.uptime_ms() / 1_000,
            count: self.count,
        })
    }
}

/// Logs the last crash at every start, for a log read long after it.
#[embassy_executor::task]
pub async fn report_task(last: Last) {
    Timer::after(REPORT_AFTER).await;
    report(&last);
}

#[inline(never)]
fn report(last: &Last) {
    let Last {
        record,
        count,
        fresh,
    } = last;
    if *fresh {
        warn!("[CRASH] restarted after a crash");
    } else {
        info!("[CRASH] the last crash, before an earlier start:");
    }
    match record.cause() {
        Cause::Panic(core) => {
            info!(
                "[CRASH] number {}: panic on core {} after {}ms",
                count,
                core,
                record.uptime_ms()
            );
            let mut message = [0; MESSAGE];
            info!("[CRASH] {=str}", record.message(&mut message));
        }
        Cause::Hang => {
            info!(
                "[CRASH] number {}: hang after {}ms",
                count,
                record.uptime_ms()
            );
            for part in Part::ALL {
                match record.heard(part) {
                    Some(at) => info!("[CRASH] {=str} last heard at {}ms", part.label(), at),
                    None => info!("[CRASH] {=str} never heard", part.label()),
                }
            }
            if let Some(at) = record.radio() {
                info!("[CRASH] radio busy since {}ms", at);
            }
        }
    }
    if let Some(utc) = record.utc() {
        let time = tz::DateTime::from_unix(utc.into());
        info!(
            "[CRASH] at about {:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
            time.year, time.month, time.day, time.hour, time.minute, time.second
        );
    }
    if record.build() == build() {
        info!("[CRASH] in this build, {=u32:08x}", build());
    } else {
        info!(
            "[CRASH] in build {=u32:08x}, not this one, {=u32:08x}; read the addresses with its ELF",
            record.build(),
            build()
        );
    }
    for address in record.trace() {
        info!("[CRASH] 0x{=u32:x}", address);
    }
}

/// The core that is handling a panic, plus one.
static PANICKING: AtomicU32 = AtomicU32::new(0);

#[panic_handler]
fn panic(panic: &PanicInfo) -> ! {
    // Nothing on this core may run in between, or panic itself.
    esp_hal::xtensa_lx::interrupt::disable();
    let core = Cpu::current() as u32;
    match PANICKING.compare_exchange(0, core + 1, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => {}
        // Recording or logging it panicked.
        Err(first) if first == core + 1 => esp_hal::system::software_reset(),
        // The other core restarts the board.
        Err(_) => loop {
            core::hint::spin_loop();
        },
    }
    let backtrace = Backtrace::capture();
    let addresses = || {
        backtrace
            .frames()
            .iter()
            .map(|frame| frame.program_counter() as u32)
    };
    MEMORY.0.panicked(
        core as u8,
        uptime_ms(),
        addresses(),
        format_args!("{panic}"),
    );

    // The other core may hold the logger. It still runs, so it lets go; if it does not, the
    // watchdog restarts the board, with the record made.
    error!("====================== PANIC ======================");
    error!("{}", defmt::Display2Format(panic));
    error!("Backtrace:");
    for address in addresses() {
        error!("0x{=u32:x}", address);
    }
    esp_hal::delay::Delay::new().delay_millis(LOG_DRAIN_MS);
    esp_hal::system::software_reset()
}

/// Crashes and hangs on purpose. Each short press of the BOOT key picks the next in the list and
/// logs its name, and a long press makes it happen once the key is let go, since the key held
/// through a reset starts the ROM's download mode.
#[cfg(feature = "crash-test")]
pub mod test {
    use core::{
        future::pending,
        sync::atomic::{AtomicU32, Ordering},
    };

    use defmt::{info, warn};
    use octowhere::ui::stage::Key;

    #[derive(Clone, Copy, Eq, PartialEq, defmt::Format)]
    #[repr(u32)]
    pub enum Test {
        /// A panic in thread mode on core 0.
        Panic = 1,
        /// A panic on core 1.
        PanicDisplay,
        /// A read of an address that holds nothing.
        Fault,
        /// Thread mode never yields again.
        HangFrames,
        /// Core 1 never yields again.
        HangDisplay,
        /// `BUS_EXECUTOR` never yields again, which stops thread mode too.
        HangBus,
        /// `sensor_task` waits for ever.
        StuckSensors,
        /// The next transmission never starts. Only a device in a group sends.
        StuckRadio,
    }

    const TESTS: [Test; 8] = [
        Test::Panic,
        Test::PanicDisplay,
        Test::Fault,
        Test::HangFrames,
        Test::HangDisplay,
        Test::HangBus,
        Test::StuckSensors,
        Test::StuckRadio,
    ];

    /// The test asked for, as its number.
    static ASKED: AtomicU32 = AtomicU32::new(0);

    fn asked(test: Test) -> bool {
        ASKED.load(Ordering::Relaxed) == test as u32
    }

    #[expect(clippy::empty_loop, reason = "a hang is what is wanted")]
    fn hang() -> ! {
        loop {}
    }

    /// Takes a press of the BOOT key, once it is let go. `picked` is the presses so far.
    pub fn pressed(key: Key, picked: &mut usize) {
        match key {
            Key::Short => {
                *picked += 1;
                info!("[TEST] {} is next", TESTS[(*picked - 1) % TESTS.len()]);
            }
            Key::Long if *picked == 0 => info!("[TEST] pick one with a short press first"),
            Key::Long => {
                let test = TESTS[(*picked - 1) % TESTS.len()];
                warn!("[TEST] {} now", test);
                ASKED.store(test as u32, Ordering::Relaxed);
                match test {
                    Test::Panic => panic!("a test, on core 0"),
                    // SAFETY: not sound, on purpose. The address is mapped to nothing, so the read faults.
                    Test::Fault => _ = unsafe { (0x10 as *const u32).read_volatile() },
                    Test::HangFrames => hang(),
                    _ => {}
                }
            }
        }
    }

    pub fn on_display_core() {
        if asked(Test::PanicDisplay) {
            panic!("a test, on core 1");
        }
        if asked(Test::HangDisplay) {
            hang();
        }
    }

    pub async fn in_sensor_task() {
        if asked(Test::HangBus) {
            hang();
        }
        if asked(Test::StuckSensors) {
            pending::<()>().await;
        }
    }

    pub async fn in_radio_operation() {
        if asked(Test::StuckRadio) {
            pending::<()>().await;
        }
    }
}
