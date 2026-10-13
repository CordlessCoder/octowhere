//! The last GNSS fix, kept in the settings store for the GNSS module to start from once it has
//! lost its own position, and which fixes to store. It has no board dependency, and
//! `host-tests` tests it.

/// A fix as stored, in the receiver's units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Position {
    /// Degrees × 10⁷.
    pub latitude: i32,
    pub longitude: i32,
    /// Millimetres, when the fix gave a height.
    pub altitude: Option<i32>,
}

/// The longest stored value: the latitude, longitude and altitude, little-endian.
pub const STORED_MAX: usize = 12;

impl Position {
    /// Writes the position as stored and returns its length. One without a height stops after
    /// the longitude.
    pub fn encode(&self, out: &mut [u8; STORED_MAX]) -> usize {
        out[..4].copy_from_slice(&self.latitude.to_le_bytes());
        out[4..8].copy_from_slice(&self.longitude.to_le_bytes());
        match self.altitude {
            Some(altitude) => {
                out[8..].copy_from_slice(&altitude.to_le_bytes());
                12
            }
            None => 8,
        }
    }

    /// Reads a stored position, or `None` for a value of another length or off the globe.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let field = |at: usize| Some(i32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        let altitude = match bytes.len() {
            8 => None,
            12 => Some(field(8)?),
            _ => return None,
        };
        let (latitude, longitude) = (field(0)?, field(4)?);
        (latitude.unsigned_abs() <= 900_000_000 && longitude.unsigned_abs() <= 1_800_000_000)
            .then_some(Self {
                latitude,
                longitude,
                altitude,
            })
    }

    fn far_from(&self, other: &Self) -> bool {
        self.latitude.abs_diff(other.latitude) >= STORE_DISTANCE_E7
            || self.longitude.abs_diff(other.longitude) >= STORE_DISTANCE_E7
    }
}

/// A fix this far from the stored one on either axis, in 1e-7 degrees, is stored in its place:
/// about a kilometre, well inside the 30 km the module asks a reference position to be within.
pub const STORE_DISTANCE_E7: u32 = 100_000;
/// The least time between two stores while running, in microseconds (owner, 2026-10-13). Each
/// holds the display through a flash write.
pub const STORE_INTERVAL_MICROS: u64 = 5 * 60 * 1_000_000;

/// The RMS errors the module is told the position has, chosen rather than measured. A running
/// device's stored fix lags it by under [`STORE_DISTANCE_E7`] on either axis, about 1.6 km
/// across the diagonal, unless the interval held a store back; nothing bounds a move made while
/// it is off.
pub const HORIZONTAL_ERROR_M: u32 = 2_000;
/// The fix's height above sea level may move a few hundred metres with the device, and differs
/// from the ellipsoid's by up to about 100 m, which the module may take instead.
pub const VERTICAL_ERROR_M: u32 = 500;
/// A position without a height is sent at sea level, with an error that covers any land.
pub const UNKNOWN_HEIGHT_ERROR_M: u32 = 9_000;

/// Decides which fixes to store: one [`STORE_DISTANCE_E7`] from the stored position, at most
/// once every [`STORE_INTERVAL_MICROS`], and at power-off the latest if the interval held it
/// back.
#[derive(Clone, Debug)]
pub struct Tracker {
    /// What the store holds, or will once the write queued is saved.
    stored: Option<Position>,
    /// When this run last stored a fix, on the local timer in microseconds.
    stored_at: Option<u64>,
    latest: Option<Position>,
}

impl Tracker {
    pub const fn new(stored: Option<Position>) -> Self {
        Self {
            stored,
            stored_at: None,
            latest: None,
        }
    }

    /// The position to give the module: this run's latest fix, or the stored one before it.
    pub fn reference(&self) -> Option<Position> {
        self.latest.or(self.stored)
    }

    /// Takes a fix at `now` on the local timer, in microseconds, and returns it if it is to be
    /// stored.
    pub fn fix(&mut self, position: Position, now: u64) -> Option<Position> {
        self.latest = Some(position);
        let due = self
            .stored_at
            .is_none_or(|at| now.saturating_sub(at) >= STORE_INTERVAL_MICROS);
        if !due || !self.moved() {
            return None;
        }
        self.stored = Some(position);
        self.stored_at = Some(now);
        Some(position)
    }

    /// The fix to store as the device powers off, which the interval does not hold back.
    pub fn power_off(&mut self) -> Option<Position> {
        if !self.moved() {
            return None;
        }
        self.stored = self.latest;
        self.latest
    }

    fn moved(&self) -> bool {
        match (self.latest, self.stored) {
            (Some(latest), Some(stored)) => latest.far_from(&stored),
            (latest, None) => latest.is_some(),
            (None, Some(_)) => false,
        }
    }
}
