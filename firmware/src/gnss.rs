//! The GNSS module: its configuration, its bursts of NMEA, the time they give, and its resets.

use core::cell::Cell;

use defmt::{debug, info, warn};
use embassy_futures::select::{Either, select};
use embassy_sync::{
    blocking_mutex::{Mutex as BlockingMutex, raw::CriticalSectionRawMutex},
    signal::Signal,
};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use lc76g::{
    AltitudeMm, GnssDateTime, GnssError, GnssState, LatitudeE7, Lc76g, LongitudeE7, LowPowerMode,
    NmeaOutputRate, NmeaParser, NmeaSentence, NmeaUpdate, PairAckStatus, ReferencePosition,
    command,
};
use octowhere::{
    board,
    gnss_time::SecondEstimator,
    peripherals::rtc::Pcf85063aRtc,
    reference_position::{self, Position, Tracker},
    settings, tz,
    ui::{screens::GnssHealth, startup::Outcome},
};
use tca9554::Tca9554;

use crate::{SharedI2cDevice, mesh, saves};

/// Set by the frame loop once the panel is off after the power-off confirmation, for
/// `gnss_task` to park the GNSS module.
pub static POWER_OFF: Signal<CriticalSectionRawMutex, ()> = Signal::new();
/// Set by `gnss_task` once the GNSS module is parked, for `sensor_task` to power the board off.
pub static GNSS_PARKED: Signal<CriticalSectionRawMutex, ()> = Signal::new();
/// The receiver's state after each burst of NMEA, from `gnss_task` for `sensor_task`.
pub static GNSS_STATE: Signal<CriticalSectionRawMutex, GnssState> = Signal::new();
/// Whether the GNSS module answers, from `gnss_task`, for the screens' events.
pub static GNSS_HEALTH: BlockingMutex<CriticalSectionRawMutex, Cell<GnssHealth>> =
    BlockingMutex::new(Cell::new(GnssHealth {
        recovering: false,
        failed_resets: 0,
        last_response: None,
        last_fix: None,
    }));
/// Changes what the screens are told of the module, keeping the rest.
pub fn update_health(change: impl FnOnce(&mut GnssHealth)) {
    GNSS_HEALTH.lock(|held| {
        let mut health = held.get();
        change(&mut health);
        held.set(health);
    });
}

/// The local timer minus UTC, from `gnss_task`, for the mesh.
pub static GPS_TIME: BlockingMutex<CriticalSectionRawMutex, Cell<Option<GpsTime>>> =
    BlockingMutex::new(Cell::new(None));

#[derive(Clone, Copy)]
pub struct GpsTime {
    /// The local timer minus UTC, in microseconds.
    pub offset: i64,
    /// When a fix last refined it. The local timer drifts from UTC by its crystal's error after.
    pub updated: Instant,
}
/// How long powering off waits for the GNSS module to save its navigation data.
const NAVIGATION_SAVE: Duration = Duration::from_secs(2);

#[cfg(feature = "gnss-full-power")]
const GNSS_LOW_POWER_MODE: LowPowerMode = LowPowerMode::Disabled;
#[cfg(not(feature = "gnss-full-power"))]
const GNSS_LOW_POWER_MODE: LowPowerMode = LowPowerMode::Adaptive;
/// GSA and GSV, which give the satellites in view and the signal, go out every fourth fix.
/// GSV alone carries every satellite in view, so at every fix it is most of the traffic.
const GNSS_SATELLITE_RATE: NmeaOutputRate = match NmeaOutputRate::every(4) {
    Some(rate) => rate,
    None => panic!("an output rate is 1 to 20 fixes"),
};

#[cfg(feature = "gnss-raw-log")]
fn log_raw_nmea(data: &[u8], line: &mut [u8; 256], line_len: &mut usize) {
    for &byte in data {
        if *line_len == line.len() {
            warn!("[GNSS] RAW_TRUNCATED");
            *line_len = 0;
        }
        line[*line_len] = byte;
        *line_len += 1;

        if byte == b'\n' {
            let mut end = *line_len;
            while end != 0 && matches!(line[end - 1], b'\r' | b'\n') {
                end -= 1;
            }
            match core::str::from_utf8(&line[..end]) {
                Ok(sentence) => info!("[GNSS] RAW {=str}", sentence),
                Err(_) => warn!("[GNSS] RAW_NON_UTF8 len={}", end),
            }
            *line_len = 0;
        }
    }
}

/// How often the receiver fixes, which start-up leaves at the module's default.
const FIX_PERIOD: Duration = Duration::from_secs(1);
/// How long before a burst is due the reads start. Bursts come up to about 30 ms either side of
/// a second after the last.
const BURST_EARLY: Duration = Duration::from_millis(100);
/// Each burst's reads start this much later than the last one's, over [`DITHER_STEPS`] bursts,
/// which together span one read and [`POLL_GAP`]. A burst is seen at the first read after it
/// arrives, so a grid that kept its phase to the second would see every burst equally late.
const DITHER_STEP: Duration = Duration::from_micros(1_600);
const DITHER_STEPS: u32 = 8;
/// The pause after a read that found nothing. Straight after a read, the module refuses the
/// next and the driver's retry waits 10 ms.
const POLL_GAP: Duration = Duration::from_millis(2);

pub struct GnssTask {
    pub gnss: Lc76g<SharedI2cDevice, embassy_time::Delay>,
    pub nmea_parser: NmeaParser,
    /// The I/O expander, for the module's reset line.
    pub exio: SharedI2cDevice,
    /// The RTC, read for the time a reset clears; `sensor_task` owns setting it.
    pub rtc: Option<Pcf85063aRtc<SharedI2cDevice>>,
    /// The module answered at boot, which only checked that it does, and still needs its
    /// configuration. One that did not is left to the reset a stuck module gets.
    pub configure: bool,
    /// Once configured, it needs the RTC's time and the last fix, which a reset clears and a
    /// power-on may.
    pub needs_references: bool,
    /// The last fix stored, and which fixes to store.
    pub last_fix: Tracker,
}

/// Configures the GNSS module if boot found it answering, then reads it around each second's
/// burst of NMEA, publishes its state, and times UTC from when each burst is first seen. Between
/// bursts it leaves the bus alone. A module that stops answering, or answers with nothing, is
/// reset and configured again.
#[embassy_executor::task]
pub async fn gnss_task(task: GnssTask) {
    let GnssTask {
        mut gnss,
        mut nmea_parser,
        mut exio,
        mut rtc,
        configure,
        needs_references,
        mut last_fix,
    } = task;
    if configure {
        let configured = configure_gnss(&mut gnss, &mut nmea_parser).await;
        info!("[GNSS] configured={}", configured.is_ok());
        if configured.is_ok() && needs_references {
            send_references(&mut gnss, rtc.as_mut(), last_fix.reference()).await;
        }
    }
    let mut nmea = [0u8; 512];
    let mut seconds = SecondEstimator::new();
    // When the last burst was seen, which times the reads before a fix.
    let mut last_burst: Option<Instant> = None;
    let mut bursts = 0u32;
    // The last burst was found waiting, so the reads start too late to see the next one arrive.
    let mut missed = true;
    // When the module last copied its navigation data to its flash.
    let mut navigation_saved: Option<Instant> = None;
    // When a read last found NMEA waiting, when the module was last reset for being stuck, and
    // how many such resets it has had since it last sent NMEA.
    let mut last_data = Instant::now();
    let mut last_reset: Option<Instant> = None;
    let mut resets = 0u32;
    // The last burst had no end.
    let mut overrun = false;
    #[cfg(feature = "gnss-raw-log")]
    let mut raw_nmea_line = [0; 256];
    #[cfg(feature = "gnss-raw-log")]
    let mut raw_nmea_line_len = 0;

    loop {
        let due = seconds
            .next_burst(
                (Instant::now() + BURST_EARLY).as_micros(),
                FIX_PERIOD.as_micros(),
            )
            .map(Instant::from_micros)
            .or_else(|| last_burst.map(|seen| seen + FIX_PERIOD));
        if let Some(due) = due.filter(|_| !missed) {
            let start = due - BURST_EARLY + DITHER_STEP * (bursts % DITHER_STEPS);
            if let Either::Second(()) = select(Timer::at(start), POWER_OFF.wait()).await {
                park_gnss(
                    &mut gnss,
                    &mut nmea_parser,
                    &mut nmea,
                    navigation_saved.is_some(),
                    &mut last_fix,
                )
                .await;
            }
        }

        // A burst counts as seen only after a read found the buffer empty, so bytes left over
        // from the last one are not taken for the next.
        let mut emptied = false;
        let mut empty_reads = 0u32;
        let mut slowest_read = Duration::MIN;
        let mut failures = 0u32;
        let (seen, available) = loop {
            if POWER_OFF.try_take().is_some() {
                park_gnss(
                    &mut gnss,
                    &mut nmea_parser,
                    &mut nmea,
                    navigation_saved.is_some(),
                    &mut last_fix,
                )
                .await;
            }
            if failures >= GNSS_STUCK_FAILURES
                || last_data.elapsed() >= GNSS_STUCK_SILENCE
                || overrun
            {
                // Every reset since it last answered has failed by now.
                update_health(|health| {
                    health.recovering = true;
                    health.failed_resets = resets.min(u32::from(u8::MAX)) as u8;
                });
                if let Some(at) = last_reset
                    && let Either::Second(()) =
                        select(Timer::at(at + GNSS_RESET_INTERVAL), POWER_OFF.wait()).await
                {
                    park_gnss(
                        &mut gnss,
                        &mut nmea_parser,
                        &mut nmea,
                        navigation_saved.is_some(),
                        &mut last_fix,
                    )
                    .await;
                }
                resets += 1;
                warn!(
                    "[GNSS] stuck; resetting it, {} resets since it last sent NMEA",
                    resets
                );
                // Its last fix and time are stale until it sends new ones.
                nmea_parser = NmeaParser::new();
                GNSS_STATE.signal(nmea_parser.state());
                let configured = reset_gnss(&mut exio, &mut gnss, &mut nmea_parser).await;
                info!("[GNSS] reset configured={}", configured.is_ok());
                if configured.is_ok() {
                    send_references(&mut gnss, rtc.as_mut(), last_fix.reference()).await;
                }
                last_reset = Some(Instant::now());
                last_data = Instant::now();
                failures = 0;
                overrun = false;
                emptied = false;
                continue;
            }
            let read_started = Instant::now();
            let length = gnss.nmea_length().await;
            slowest_read = slowest_read.max(read_started.elapsed());
            match length {
                Ok(0) => {
                    emptied = true;
                    empty_reads += 1;
                    Timer::after(POLL_GAP).await;
                }
                Ok(available) => {
                    last_data = Instant::now();
                    resets = 0;
                    update_health(|health| {
                        health.recovering = false;
                        health.failed_resets = 0;
                        health.last_response = Some(last_data.as_micros());
                    });
                    break (emptied.then(Instant::now), available);
                }
                Err(error) => {
                    log_gnss_error(error);
                    failures += 1;
                    emptied = false;
                    Timer::after(Duration::from_millis(250)).await;
                }
            }
        };

        let before = nmea_parser.state().utc;
        let mut updates = 0;
        let read = gnss
            .read_burst(available, BURST_MAX, &mut nmea, |chunk| {
                #[cfg(feature = "gnss-raw-log")]
                log_raw_nmea(chunk, &mut raw_nmea_line, &mut raw_nmea_line_len);
                for &byte in chunk {
                    match nmea_parser.push(byte) {
                        Ok(Some(NmeaUpdate::PairAck(ack)))
                            if matches!(
                                ack.command,
                                command::SET_REFERENCE_TIME | command::SET_REFERENCE_POSITION
                            ) =>
                        {
                            updates += 1;
                            info!(
                                "[GNSS] PAIR_ACK command={} status={}",
                                ack.command, ack.status
                            );
                        }
                        Ok(Some(NmeaUpdate::PairAck(ack))) => {
                            updates += 1;
                            debug!(
                                "[GNSS] PAIR_ACK command={} status={}",
                                ack.command, ack.status
                            );
                        }
                        Ok(Some(NmeaUpdate::NmeaOutputRate { sentence, rate })) => {
                            updates += 1;
                            debug!(
                                "[GNSS] NMEA_OUTPUT_RATE sentence={} rate={}",
                                sentence, rate
                            );
                        }
                        Ok(Some(NmeaUpdate::Pair(message))) => {
                            updates += 1;
                            debug!(
                                "[GNSS] PAIR_RESPONSE command={} fields={=[u8]:a}",
                                message.command(),
                                message.fields()
                            );
                        }
                        Ok(Some(_)) => updates += 1,
                        Ok(None) => {}
                        Err(error) => warn!("[GNSS] NMEA_PARSE_ERROR {=str}", error),
                    }
                }
            })
            .await;
        let bytes = match read {
            Ok(bytes) => bytes,
            Err(error) => {
                log_gnss_error(error);
                0
            }
        };
        overrun = bytes >= BURST_MAX;

        let state = nmea_parser.state();
        GNSS_STATE.signal(state);
        // A burst found waiting says nothing of when bursts arrive: the reads run on until one
        // is seen, at most a period later.
        missed = seen.is_none();
        let previous = last_burst;
        if let Some(seen) = seen {
            last_burst = Some(seen);
            debug!(
                "[GNSS] burst after {}us, {} empty reads before it, slowest {}us",
                previous.map(|last| (seen - last).as_micros()),
                empty_reads,
                slowest_read.as_micros()
            );
            bursts = bursts.wrapping_add(1);
            // Only a valid RMC sets the time, so a new one names this burst's fix.
            if let Some(utc) = state.utc
                && state.utc != before
            {
                let fix = unix_micros(utc);
                if let Some(position) = state.fix {
                    update_health(|health| {
                        health.last_fix = Some(Instant::now().as_micros());
                    });
                    mesh::FIX.lock(|latest| {
                        latest.set(Some(mesh::Fix {
                            latitude: position.latitude.get(),
                            longitude: position.longitude.get(),
                            stamp: (fix / 1_000_000) as u32,
                            quality: mesh::quality(position.quality),
                            hdop_milli: position.hdop.map(|hdop| hdop.get()),
                        }))
                    });
                    let position = Position {
                        latitude: position.latitude.get(),
                        longitude: position.longitude.get(),
                        altitude: position.altitude.map(|altitude| altitude.get()),
                    };
                    if let Some(position) = last_fix.fix(position, seen.as_micros()) {
                        saves::queue(settings::Write::Position(position));
                    }
                }
                let offset = seconds.add(seen.as_micros(), fix);
                GPS_TIME.lock(|time| {
                    time.set(Some(GpsTime {
                        offset,
                        updated: seen,
                    }))
                });
                let late = seen.as_micros() as i64 - fix - offset;
                if seconds.samples() == 1 {
                    info!("[GNSS] UTC anchored to a burst");
                }
                debug!(
                    "[GNSS] burst late={}us over {} fixes",
                    late,
                    seconds.samples()
                );
            }
        }
        let signal = state.signal;
        debug!(
            "[GNSS] acquisition in_view={} with_signal={} used={} strongest_snr_db={} fix_type={} hdop_milli={}",
            signal.satellites_in_view.get(),
            signal.satellites_with_signal.get(),
            signal.satellites_used.get(),
            signal.strongest_snr.map(|value| value.get()),
            signal.fix_type,
            signal.hdop.map(|value| value.get()),
        );
        if let Some(fix) = state.fix {
            debug!(
                "[GNSS] sample bytes={} updates={} lat={} lon={} alt_mm={} sats={} hdop_milli={}",
                bytes,
                updates,
                fix.latitude.get(),
                fix.longitude.get(),
                fix.altitude.map(|value| value.get()),
                fix.satellites,
                fix.hdop.map(|value| value.get()),
            );
        } else {
            debug!("[GNSS] sample bytes={} updates={} no_fix", bytes, updates);
        }

        if state.fix.is_some()
            && navigation_saved.is_none_or(|at| at.elapsed() >= NAVIGATION_SAVE_INTERVAL)
        {
            let saved = gnss.save_navigation_data().await;
            info!("[GNSS] navigation data saved={}", saved.is_ok());
            navigation_saved = Some(Instant::now());
        }
    }
}

fn log_gnss_error(
    error: GnssError<embassy_embedded_hal::shared_bus::I2cDeviceError<esp_hal::i2c::master::Error>>,
) {
    match error {
        GnssError::I2c { operation, error } => {
            warn!("[GNSS] I2C_FAILED operation={} error={}", operation, error)
        }
        GnssError::BufferTooSmall { .. } => warn!("[GNSS] NMEA_BUFFER_TOO_SMALL"),
        GnssError::PairCommand(_) => warn!("[GNSS] PAIR_COMMAND_BUILD_FAILED"),
    }
}

/// A receiver time in microseconds since 1970.
fn unix_micros(utc: GnssDateTime) -> i64 {
    let seconds = tz::DateTime {
        year: i32::from(utc.year),
        month: utc.month,
        day: utc.day,
        hour: utc.hours,
        minute: utc.minutes,
        second: utc.seconds,
    }
    .to_unix();
    seconds * 1_000_000 + i64::from(utc.milliseconds) * 1_000
}

/// Has the GNSS module copy its navigation data to its flash when it has had a fix, for a hot
/// start, and waits for it to say the copy is done, then tells `sensor_task` to power off, which
/// waits for the last fix queued here to be stored.
async fn park_gnss(
    gnss: &mut Lc76g<SharedI2cDevice, embassy_time::Delay>,
    parser: &mut NmeaParser,
    nmea: &mut [u8],
    fixed: bool,
    last_fix: &mut Tracker,
) -> ! {
    if let Some(position) = last_fix.power_off() {
        saves::queue(settings::Write::Position(position));
    }
    if fixed {
        let saved = match gnss.save_navigation_data().await {
            Ok(()) => with_timeout(
                NAVIGATION_SAVE,
                gnss.wait_for_ack(command::SAVE_NAVIGATION_DATA, parser, nmea),
            )
            .await
            .ok()
            .map(|status| status == PairAckStatus::Accepted),
            Err(_) => Some(false),
        };
        info!("[GNSS] navigation data saved={}", saved);
    }
    GNSS_PARKED.signal(());
    core::future::pending().await
}
/// With a fix, how often the GNSS module copies its navigation data to its flash, so a loss of
/// power keeps the satellites' orbits and the last position. Its RTC RAM keeps them otherwise.
const NAVIGATION_SAVE_INTERVAL: Duration = Duration::from_secs(30 * 60);
/// How long the GNSS module refuses commands after it powers up or leaves reset.
pub const GNSS_SETTLE: Duration = Duration::from_secs(1);
/// Failed reads in a row, or a time of reads that find nothing, after which the GNSS module is
/// taken as stuck and reset. Moving its antenna's connector can leave it either way.
const GNSS_STUCK_FAILURES: u32 = 8;
const GNSS_STUCK_SILENCE: Duration = Duration::from_secs(10);
/// More NMEA than the module sends in several seconds: one that says it still holds some after
/// this much is taken as stuck too.
const BURST_MAX: usize = 16 * 1024;
/// The least time between two resets of a stuck module.
const GNSS_RESET_INTERVAL: Duration = Duration::from_secs(60);

/// Resets the GNSS module, lets it start, and configures it again.
async fn reset_gnss(
    exio: &mut SharedI2cDevice,
    gnss: &mut Lc76g<SharedI2cDevice, embassy_time::Delay>,
    nmea_parser: &mut NmeaParser,
) -> Result<(), Outcome> {
    restart_gnss(exio).await?;
    configure_gnss(gnss, nmea_parser).await
}

/// Resets the GNSS module and lets it start.
pub async fn restart_gnss(exio: &mut SharedI2cDevice) -> Result<(), Outcome> {
    pulse_gnss_reset(exio)
        .await
        .map_err(|()| Outcome::NoReply)?;
    Timer::after(GNSS_SETTLE).await;
    Ok(())
}

/// Reads how much NMEA the GNSS module holds, which shows that it answers and changes nothing.
pub async fn answer_gnss(
    gnss: &mut Lc76g<SharedI2cDevice, embassy_time::Delay>,
) -> Result<(), Outcome> {
    gnss.nmea_length()
        .await
        .map(drop)
        .map_err(|_| Outcome::NoReply)
}

/// Sends the GNSS module the RTC's time and then the last fix, as Quectel's start-up sequence
/// orders them.
async fn send_references(
    gnss: &mut Lc76g<SharedI2cDevice, embassy_time::Delay>,
    rtc: Option<&mut Pcf85063aRtc<SharedI2cDevice>>,
    position: Option<Position>,
) {
    match rtc {
        Some(rtc) => send_reference_time(gnss, rtc).await,
        None => info!("[GNSS] no reference time: no RTC"),
    }
    let Some(position) = position else {
        info!("[GNSS] no reference position: no fix known");
        return;
    };
    let vertical_m = match position.altitude {
        Some(_) => reference_position::VERTICAL_ERROR_M,
        None => reference_position::UNKNOWN_HEIGHT_ERROR_M,
    };
    let sent = gnss
        .set_reference_position(&ReferencePosition {
            latitude: LatitudeE7::new(position.latitude),
            longitude: LongitudeE7::new(position.longitude),
            height: AltitudeMm::new(position.altitude.unwrap_or(0)),
            semi_major_m: reference_position::HORIZONTAL_ERROR_M,
            semi_minor_m: reference_position::HORIZONTAL_ERROR_M,
            bearing_degrees: 0,
            vertical_m,
        })
        .await;
    info!("[GNSS] reference position sent={}", sent.is_ok());
}

async fn send_reference_time(
    gnss: &mut Lc76g<SharedI2cDevice, embassy_time::Delay>,
    rtc: &mut Pcf85063aRtc<SharedI2cDevice>,
) {
    match rtc.get_time().await {
        Ok(time) if !rtc.oscillator_stopped() => {
            let reference = GnssDateTime {
                year: time.full_year() as u16,
                month: time.month,
                day: time.day,
                weekday: time.weekday,
                hours: time.hours,
                minutes: time.minutes,
                seconds: time.seconds,
                milliseconds: 0,
            };
            let sent = gnss.set_reference_time(&reference).await;
            info!(
                "[GNSS] reference time 20{:02}-{:02}-{:02} {:02}:{:02}:{:02} sent={}",
                time.year,
                time.month,
                time.day,
                time.hours,
                time.minutes,
                time.seconds,
                sent.is_ok()
            );
        }
        _ => info!("[GNSS] no reference time: the RTC has none"),
    }
}

/// Holds the GNSS module in reset for 10 ms, which also clears its time.
///
/// The module's `RESET_N` is pulled up inside it to 1.8 V and must be driven open-drain, so the
/// pin is an output only while it holds the reset. Every write of the output register keeps its
/// bit low (`reset_lora`, `LoraPath`), so only the direction changes here: a read and write of
/// the output register would race `radio_task`'s writes of the RF switch.
async fn pulse_gnss_reset(i2c: &mut SharedI2cDevice) -> Result<(), ()> {
    let reset = 1 << board::EXIO_GPS_RESET;
    let mut exio = Tca9554::new(i2c, board::EXPANDER);
    let direction = exio.read_direction().await.map_err(|_| ())?;
    exio.write_direction(direction & !reset)
        .await
        .map_err(|_| ())?;
    Timer::after(Duration::from_millis(10)).await;
    exio.write_direction(direction | reset)
        .await
        .map_err(|_| ())
}

/// Sends the receiver its configuration and reads what it has sent. It answers if any command
/// is accepted or a read succeeds.
async fn configure_gnss(
    gnss: &mut Lc76g<SharedI2cDevice, embassy_time::Delay>,
    nmea_parser: &mut NmeaParser,
) -> Result<(), Outcome> {
    let mut answered = false;
    debug!(
        "[GNSS] STARTUP PAIR_SEND command=732 mode={}",
        GNSS_LOW_POWER_MODE
    );
    match gnss.set_low_power_mode(GNSS_LOW_POWER_MODE).await {
        Ok(()) => answered = true,
        Err(error) => warn!(
            "[GNSS] STARTUP PAIR_SEND_RESULT command=732 status=error error={}",
            error
        ),
    }
    for (id, result) in [
        (command::SET_SBAS, gnss.set_sbas(true).await),
        (command::QUERY_SBAS, gnss.query_sbas().await),
    ] {
        match result {
            Ok(()) => answered = true,
            Err(error) => warn!(
                "[GNSS] STARTUP PAIR_SEND_RESULT command={} status=error error={}",
                id, error
            ),
        }
    }
    // GLL and VTG repeat what GGA and RMC carry, and nothing reads them.
    for (sentence, rate) in [
        (NmeaSentence::Gsa, GNSS_SATELLITE_RATE),
        (NmeaSentence::Gsv, GNSS_SATELLITE_RATE),
        (NmeaSentence::Gll, NmeaOutputRate::DISABLED),
        (NmeaSentence::Vtg, NmeaOutputRate::DISABLED),
    ] {
        match gnss.set_nmea_output_rate(sentence, rate).await {
            Ok(()) => answered = true,
            Err(error) => warn!(
                "[GNSS] STARTUP PAIR_SEND_RESULT command=062 status=error error={}",
                error
            ),
        }
        match gnss.query_nmea_output_rate(sentence).await {
            Ok(()) => answered = true,
            Err(error) => warn!(
                "[GNSS] STARTUP PAIR_SEND_RESULT command=063 status=error error={}",
                error
            ),
        }
    }
    match gnss.query_gnss_search_mode().await {
        Ok(()) => answered = true,
        Err(error) => warn!(
            "[GNSS] STARTUP PAIR_SEND_RESULT command=067 status=error error={}",
            error
        ),
    }
    let mut nmea = [0u8; 512];
    match gnss.read_nmea_chunk(&mut nmea).await {
        Ok(data) => {
            answered = true;
            for &byte in data {
                if let Err(error) = nmea_parser.push(byte) {
                    warn!("[GNSS] NMEA_PARSE_ERROR {=str}", error);
                }
            }
        }
        Err(error) => log_gnss_error(error),
    }
    if answered {
        Ok(())
    } else {
        Err(Outcome::NoReply)
    }
}
