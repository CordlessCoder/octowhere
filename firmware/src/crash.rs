//! What the firmware keeps about its last crash, and what it does about crashes that repeat. The
//! board's side, `recovery` in the binary, holds a [`Memory`] in RAM that a restart leaves alone.
//! It has no board dependency, and `host-tests` tests it.

use core::{
    fmt::{self, Write as _},
    sync::atomic::{AtomicU32, Ordering},
};

/// The return addresses kept of a panic.
pub const TRACE: usize = 16;
/// The bytes kept of a panic's message, enough for an exception's cause and its registers up to
/// the address it faulted on.
pub const MESSAGE: usize = 448;

// A record's words. `LAYOUT` changes with them.
const KIND: usize = 0;
/// The start of the SHA-256 of the ELF the firmware was built to, which names the build.
const BUILD: usize = 1;
/// Uptimes are in milliseconds, and wrap after 49 days.
const UPTIME: usize = 2;
/// UTC seconds since 1970 when the RTC was last read, 0 before.
const UTC: usize = 3;
const CORE: usize = 4;
/// When each of `Part::ALL` was last heard from, 0 before.
const HEARD: usize = 5;
/// When the radio operation under way started, 0 while there is none.
const RADIO: usize = HEARD + PARTS;
const TRACE_LEN: usize = RADIO + 1;
const TRACE_AT: usize = TRACE_LEN + 1;
const MESSAGE_LEN: usize = TRACE_AT + TRACE;
const MESSAGE_AT: usize = MESSAGE_LEN + 1;
const RECORD_WORDS: usize = MESSAGE_AT + MESSAGE / 4;

/// `KIND` while the firmware runs, which a watchdog's reset leaves.
const RUNNING: u32 = 1;
const PANIC: u32 = 2;
const HANG: u32 = 3;

/// The first byte of a stored record, and part of what marks a `Memory` as written by a firmware
/// that lays it out as this one does.
const LAYOUT: u8 = 1;
const MARK: u32 = 0x0c70_ca00 | LAYOUT as u32;
/// A stored record: the layout, how many crashes there have been, and the record's words.
pub const STORED_LEN: usize = 1 + 4 + 4 * RECORD_WORDS;

/// A run this long ends a row of crashes.
const SETTLED_MS: u32 = 5 * 60 * 1000;

/// What the watchdog has to hear from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Part {
    /// The frame loop, in thread mode on core 0.
    Frames,
    /// Core 1, which flushes the frames.
    Display,
    /// `sensor_task`, which needs `BUS_EXECUTOR` and the I2C bus.
    Sensors,
}

const PARTS: usize = 3;

impl Part {
    pub const ALL: [Self; PARTS] = [Self::Frames, Self::Display, Self::Sensors];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Frames => "frames",
            Self::Display => "display",
            Self::Sensors => "sensors",
        }
    }
}

/// What stopped in a hang.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stopped {
    /// A part was never heard from.
    StartUp,
    Part(Part),
    /// A radio operation did not end.
    Radio,
}

/// How the last run ended, as far as the reset's reason tells.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ended {
    /// The watchdog's reset.
    Watchdog,
    /// A restart the firmware asked for, after a panic or not.
    Restart,
    /// The power, the reset button or a debugger.
    Outside,
}

/// Words in RAM that outlives a restart, not a loss of power. Only whole words are loaded and
/// stored, since the board's RTC memory has no atomic exchange.
pub struct Memory {
    mark: AtomicU32,
    /// The crashes in a row, this run's not among them.
    streak: AtomicU32,
    record: [AtomicU32; RECORD_WORDS],
}

impl Memory {
    #[expect(clippy::new_without_default, reason = "only a static holds one")]
    pub const fn new() -> Self {
        Self {
            mark: AtomicU32::new(0),
            streak: AtomicU32::new(0),
            record: [const { AtomicU32::new(0) }; RECORD_WORDS],
        }
    }

    fn set(&self, word: usize, value: u32) {
        self.record[word].store(value, Ordering::Relaxed);
    }

    /// Finds the crash that ended the last run, if one did, and how many there have been in a
    /// row. The crash stays until [`run`](Self::run), so that a reset before it leaves it for the
    /// next start.
    pub fn start(&self, ended: Ended) -> (Option<Record>, u32) {
        let known = self.mark.load(Ordering::Relaxed) == MARK;
        let crash = known.then(|| self.crash(ended)).flatten();
        let streak = match &crash {
            // Whoever reset the board wants it to start.
            _ if ended == Ended::Outside => 0,
            None => 0,
            Some(crash) if crash.uptime_ms() >= SETTLED_MS => 1,
            Some(_) => self.streak.load(Ordering::Relaxed).saturating_add(1),
        };
        self.streak.store(streak, Ordering::Relaxed);
        if let Some(Record { words }) = &crash {
            // A hang is known by the watchdog's reset, which the next start may not follow.
            self.set(UPTIME, words[UPTIME]);
            self.set(KIND, words[KIND]);
        }
        (crash, streak)
    }

    /// Starts a run of the firmware `build` names, forgetting the last one.
    pub fn run(&self, build: u32) {
        for word in &self.record {
            word.store(0, Ordering::Relaxed);
        }
        self.set(BUILD, build);
        self.set(KIND, RUNNING);
        self.mark.store(MARK, Ordering::Release);
    }

    fn crash(&self, ended: Ended) -> Option<Record> {
        let mut words = core::array::from_fn(|word| self.record[word].load(Ordering::Relaxed));
        match (words[KIND], ended) {
            (PANIC | HANG, _) => {}
            (RUNNING, Ended::Watchdog) => {
                words[KIND] = HANG;
                words[UPTIME] = words[HEARD..=RADIO].iter().copied().max().unwrap_or(0);
            }
            _ => return None,
        }
        Some(Record { words })
    }

    /// Notes that `part` was heard from at `now`.
    pub fn heard(&self, part: Part, now: u32) {
        self.set(HEARD + part as usize, now);
    }

    /// Notes when the radio operation under way started, or that there is none.
    pub fn radio(&self, started: Option<u32>) {
        self.set(RADIO, started.unwrap_or(0));
    }

    /// Notes the time the RTC gave.
    pub fn utc(&self, seconds: u32) {
        self.set(UTC, seconds);
    }

    /// Records a panic. The next [`Memory::start`] returns it, even where this did not get as far
    /// as the message.
    pub fn panicked(
        &self,
        core: u8,
        uptime_ms: u32,
        trace: impl Iterator<Item = u32>,
        message: fmt::Arguments<'_>,
    ) {
        if self.mark.load(Ordering::Relaxed) != MARK {
            // It came before this run's start, so nothing else here holds.
            self.streak.store(0, Ordering::Relaxed);
            for word in &self.record {
                word.store(0, Ordering::Relaxed);
            }
            self.mark.store(MARK, Ordering::Relaxed);
        }
        self.set(CORE, core.into());
        self.set(UPTIME, uptime_ms);
        self.set(MESSAGE_LEN, 0);
        let mut kept = 0;
        for address in trace.take(TRACE) {
            self.set(TRACE_AT + kept, address);
            kept += 1;
        }
        self.set(TRACE_LEN, kept as u32);
        self.record[KIND].store(PANIC, Ordering::Release);
        // Written here piece by piece, since a panic for want of stack has none for a copy.
        let mut writer = MessageWriter {
            memory: self,
            word: 0,
            len: 0,
        };
        // It fails once the message is cut short, which is what is wanted.
        let _ = writer.write_fmt(message);
    }
}

/// Writes a panic's message into its record.
struct MessageWriter<'a> {
    memory: &'a Memory,
    /// The word being filled.
    word: u32,
    len: usize,
}

impl fmt::Write for MessageWriter<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for &byte in text.as_bytes() {
            // An exception's message opens with blank lines.
            if self.len == 0 && byte.is_ascii_whitespace() {
                continue;
            }
            if self.len == MESSAGE {
                return Err(fmt::Error);
            }
            let shift = 8 * (self.len % 4);
            self.word = if shift == 0 { 0 } else { self.word } | u32::from(byte) << shift;
            self.memory.set(MESSAGE_AT + self.len / 4, self.word);
            self.len += 1;
            self.memory.set(MESSAGE_LEN, self.len as u32);
        }
        Ok(())
    }
}

/// A crash.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Record {
    words: [u32; RECORD_WORDS],
}

/// What crashed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cause {
    /// A panic on this core.
    Panic(u8),
    /// The watchdog ran out.
    Hang,
}

impl Record {
    pub fn cause(&self) -> Cause {
        match self.words[KIND] {
            HANG => Cause::Hang,
            _ => Cause::Panic(self.words[CORE] as u8),
        }
    }

    /// The build that crashed.
    pub fn build(&self) -> u32 {
        self.words[BUILD]
    }

    /// How long the firmware had run: for a hang, until something was last heard.
    pub fn uptime_ms(&self) -> u32 {
        self.words[UPTIME]
    }

    /// The RTC's time shortly before, in UTC seconds since 1970.
    pub fn utc(&self) -> Option<u32> {
        Some(self.words[UTC]).filter(|&utc| utc != 0)
    }

    /// The uptime `part` was last heard from at.
    pub fn heard(&self, part: Part) -> Option<u32> {
        Some(self.words[HEARD + part as usize]).filter(|&at| at != 0)
    }

    /// The uptime at which the radio operation under way had started.
    pub fn radio(&self) -> Option<u32> {
        Some(self.words[RADIO]).filter(|&at| at != 0)
    }

    /// What stopped first in a hang. `None` where everything stopped at once, which does not tell.
    pub fn stopped(&self) -> Option<Stopped> {
        let end = self.uptime_ms();
        let mut first = (end, None);
        for part in Part::ALL {
            let Some(at) = self.heard(part) else {
                return Some(Stopped::StartUp);
            };
            if at < first.0 {
                first = (at, Some(Stopped::Part(part)));
            }
        }
        if let Some(at) = self.radio()
            && end.saturating_sub(at) >= RADIO_STUCK_MS
            && at < first.0
        {
            first = (at, Some(Stopped::Radio));
        }
        first
            .1
            .filter(|_| end.saturating_sub(first.0) >= TOGETHER_MS)
    }

    /// The return addresses, innermost first.
    pub fn trace(&self) -> &[u32] {
        &self.words[TRACE_AT..][..(self.words[TRACE_LEN] as usize).min(TRACE)]
    }

    /// Copies the panic's message into `buffer`, up to anything that is not text.
    pub fn message<'a>(&self, buffer: &'a mut [u8; MESSAGE]) -> &'a str {
        for (bytes, word) in buffer
            .as_chunks_mut()
            .0
            .iter_mut()
            .zip(&self.words[MESSAGE_AT..])
        {
            *bytes = word.to_le_bytes();
        }
        let text = &buffer[..(self.words[MESSAGE_LEN] as usize).min(MESSAGE)];
        match str::from_utf8(text) {
            Ok(text) => text,
            Err(error) => str::from_utf8(&text[..error.valid_up_to()]).unwrap_or_default(),
        }
    }

    /// The record as it is stored, `count` being how many crashes there have been.
    pub fn encode(&self, count: u32) -> [u8; STORED_LEN] {
        let mut stored = [0; STORED_LEN];
        stored[0] = LAYOUT;
        let words = [count].into_iter().chain(self.words);
        for (bytes, word) in stored[1..].as_chunks_mut().0.iter_mut().zip(words) {
            *bytes = word.to_le_bytes();
        }
        stored
    }

    /// Reads a stored record, and how many crashes there had been. `None` for another layout.
    pub fn decode(stored: &[u8]) -> Option<(Self, u32)> {
        let (&LAYOUT, stored) = stored.split_first()? else {
            return None;
        };
        let (&count, words) = stored.as_chunks().0.split_first()?;
        let words: &[[u8; 4]; RECORD_WORDS] = words.try_into().ok()?;
        Some((
            Self {
                words: words.map(u32::from_le_bytes),
            },
            u32::from_le_bytes(count),
        ))
    }
}

/// How many seconds to wait before starting after `streak` crashes in a row. The first few
/// restart at once, for a device someone relies on; a device that cannot get past its start-up
/// then tries less and less often, but never stops, since what crashes it may pass.
pub fn hold_seconds(streak: u32) -> u32 {
    match streak {
        0..=3 => 0,
        4 => 10,
        5 => 60,
        _ => 300,
    }
}

/// Decides when the watchdog may be fed: each time every part has been heard from since it last
/// was, unless a radio operation has gone on too long.
pub struct Pulse {
    /// The parts heard from since the watchdog was last fed, a bit each.
    heard: u32,
    radio_since: Option<u32>,
}

/// Parts last heard from within this of each other stopped together: at rest they report about
/// four times a second.
const TOGETHER_MS: u32 = 1_000;

/// A radio operation waits for the I2C bus and sends for half a second at the most.
const RADIO_STUCK_MS: u32 = 10_000;

impl Pulse {
    pub const fn new() -> Self {
        Self {
            heard: 0,
            radio_since: None,
        }
    }

    /// Notes that `part` was heard from at `now`. Returns whether to feed the watchdog.
    pub fn heard(&mut self, part: Part, now: u32) -> bool {
        self.heard |= 1 << part as u32;
        let radio_stuck = self
            .radio_since
            .is_some_and(|since| now.wrapping_sub(since) >= RADIO_STUCK_MS);
        if self.heard != (1 << PARTS) - 1 || radio_stuck {
            return false;
        }
        self.heard = 0;
        true
    }

    /// Notes when the radio operation under way started, or that there is none.
    pub fn radio(&mut self, started: Option<u32>) {
        self.radio_since = started;
    }
}

impl Default for Pulse {
    fn default() -> Self {
        Self::new()
    }
}
