//! Heading and tilt from the magnetometer and accelerometer.
//!
//! Vectors are in the screen's frame: x toward the right edge, y toward the top edge, z out of the
//! glass. The accelerometer reads the reaction to gravity, so at rest it points up.

use octowhere_trig as trig;

use crate::vector::length;
#[cfg(test)]
use crate::vector::{cross, heading_deg, normalize};

pub type Vec3 = [f32; 3];

/// A signed axis permutation into the screen frame: screen axis `i` is `sign * sensor[axis]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisMap(pub [(usize, f32); 3]);

impl AxisMap {
    #[must_use]
    pub fn apply(self, v: Vec3) -> Vec3 {
        core::array::from_fn(|i| {
            let (axis, sign) = self.0[i];
            sign * v[axis]
        })
    }
}

/// Spread each axis must cover before the hard-iron offset is trusted. Earth's field is about
/// 50 µT, so turning the board through every orientation spreads each axis by about 100 µT.
const CALIBRATION_SPREAD_UT: f32 = 40.0;

/// How far the corrected field's strength may stray from the calibration's before the reading
/// counts as disturbed.
const DISTURBANCE_FRACTION: f32 = 0.35;
/// Once calibrated, how far it may stray and still join the fit. Tighter than
/// [`DISTURBANCE_FRACTION`], so a field weakened by something nearby is neither flagged nor
/// learned.
const FIT_ADMIT_FRACTION: f32 = 0.15;
/// Once the screen shows interference, the field must come back within this fraction for
/// [`INTERFERENCE_LEAVE_US`] before it stops. Looser than [`DISTURBANCE_FRACTION`], so a field
/// hovering at the threshold keeps showing interference rather than flickering.
const INTERFERENCE_CLEAR_FRACTION: f32 = 0.30;
/// How long, in µs, the field must stay disturbed without a break before the screen shows it.
const INTERFERENCE_ENTER_US: u64 = 200_000;
/// How long, in µs, it must stay clear without a break before the screen stops showing it.
const INTERFERENCE_LEAVE_US: u64 = 1_000_000;
/// The heading goes when the screen stands within 11.5° of vertical, whichever edge is up, since
/// the dial lies in the screen's plane and no longer matches the ground's: this is the vertical
/// part of the screen's normal there.
const UPRIGHT_ENTER: f32 = 0.2;
/// Once gone, it comes back only when the screen is 15° from vertical.
const UPRIGHT_CLEAR: f32 = 0.258_819;

/// A sample joins the sphere fit only this far, in µT, from the last one that did, so a board held
/// still does not outweigh every other direction.
const FIT_SPACING_UT: f32 = 3.0;
/// Samples the sphere fit needs before it replaces the midpoint of each axis's range.
const FIT_MIN_SAMPLES: u32 = 12;
/// Once calibrated, each spaced sample weighs the ones before it down by `1 - 1 / FIT_MEMORY`, so
/// the fit follows an offset that drifts.
const FIT_MEMORY: f64 = 300.0;
/// The forgetting never takes the fit below this many samples' worth of what the completed
/// calibration knew, held at the current estimate. Without it, a board kept level forgets the
/// offset along the axis it no longer turns through.
const FIT_FLOOR: f64 = 20.0;

/// A candidate fit, started by a sample the fit does not admit, replaces the calibration once it
/// covers as much as a calibration does and its samples lie within this RMS distance, in µT, of
/// its sphere.
/// A magnet passing by does not form a sphere; a changed offset of the board's own turns with the
/// board and does.
const CANDIDATE_RESIDUAL_UT: f32 = 2.0;
/// And its radius is within this fraction of the calibration's, as Earth's field has not changed.
const CANDIDATE_RADIUS_FRACTION: f32 = 0.15;
/// A candidate is dropped after this many spaced samples in a row that the fit admitted, or once it
/// covers enough but is not a sphere.
const CANDIDATE_QUIET_SAMPLES: u32 = 40;

/// Spaced samples in a row that must fit a stored calibration before it is used.
const RESUME_SAMPLES: u32 = 8;
/// Two of their axes must range over this much, in µT, about 40° of turn on a table: a board
/// that has not turned fits spheres with centres anywhere on the way round it.
const RESUME_SPREAD_UT: f32 = 12.0;
/// How far from the stored sphere they may lie, as a fraction of its radius. An offset that
/// moved by this much along the horizontal field's normal turns the heading about 12°.
const RESUME_FRACTION: f32 = 0.10;
/// Spaced samples off the stored sphere before it is given up.
const RESUME_MISSES: u32 = 12;
/// How far, in µT, the offset moves before it is worth storing again.
const STORE_MOVED_UT: f32 = 3.0;

/// A calibration kept across a restart: the offset and the field's strength.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StoredCalibration {
    pub offset: Vec3,
    pub radius: f32,
}

impl StoredCalibration {
    /// In tenths of a µT, little-endian: the offset's axes, then the strength.
    #[must_use]
    pub fn encode(&self) -> [u8; 8] {
        let [x, y, z] = self.offset;
        let mut bytes = [0; 8];
        for (bytes, value) in bytes
            .as_chunks_mut()
            .0
            .iter_mut()
            .zip([x, y, z, self.radius])
        {
            *bytes = (libm::roundf(value * 10.0) as i16).to_le_bytes();
        }
        bytes
    }

    /// `None` where the strength is no strength Earth's field has.
    #[must_use]
    pub fn decode(bytes: [u8; 8]) -> Option<Self> {
        let value =
            |i: usize| f32::from(i16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]])) / 10.0;
        let radius = value(3);
        (15.0..=100.0).contains(&radius).then_some(Self {
            offset: [value(0), value(1), value(2)],
            radius,
        })
    }

    /// Whether `now` differs from it by enough to store.
    #[must_use]
    pub fn moved(&self, now: &Self) -> bool {
        let step: Vec3 = core::array::from_fn(|axis| now.offset[axis] - self.offset[axis]);
        length(step) >= STORE_MOVED_UT || (now.radius - self.radius).abs() >= STORE_MOVED_UT
    }
}

/// A stored calibration being checked against fresh samples before it is used, since the board
/// may have changed since: a magnet in a new case, or another battery.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Resuming {
    stored: StoredCalibration,
    last: Option<Vec3>,
    min: Vec3,
    max: Vec3,
    agreed: u32,
    missed: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Verdict {
    Unsure,
    Holds,
    Changed,
}

impl Resuming {
    const fn new(stored: StoredCalibration) -> Self {
        Self {
            stored,
            last: None,
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
            agreed: 0,
            missed: 0,
        }
    }

    fn check(&mut self, field: Vec3) -> Verdict {
        let from = |origin: Vec3| length(core::array::from_fn(|axis| field[axis] - origin[axis]));
        if self.last.is_some_and(|last| from(last) < FIT_SPACING_UT) {
            return Verdict::Unsure;
        }
        self.last = Some(field);
        let StoredCalibration { offset, radius } = self.stored;
        if (from(offset) - radius).abs() > RESUME_FRACTION * radius {
            let missed = self.missed + 1;
            *self = Self {
                last: self.last,
                missed,
                ..Self::new(self.stored)
            };
            return if missed >= RESUME_MISSES {
                Verdict::Changed
            } else {
                Verdict::Unsure
            };
        }
        self.agreed += 1;
        for ((min, max), value) in self.min.iter_mut().zip(&mut self.max).zip(field) {
            *min = min.min(value);
            *max = max.max(value);
        }
        let turned = (0..3)
            .filter(|&axis| self.max[axis] - self.min[axis] >= RESUME_SPREAD_UT)
            .count();
        if self.agreed >= RESUME_SAMPLES && turned >= 2 {
            Verdict::Holds
        } else {
            Verdict::Unsure
        }
    }
}

/// A hard-iron offset: the field of the board itself, which turns with the board. Earth's field
/// then lies on a sphere around it, and the offset is that sphere's centre, fitted by least
/// squares. Coverage, for calibration progress, is the range each axis has reached.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HardIron {
    min: Vec3,
    max: Vec3,
    last: Option<Vec3>,
    samples: u32,
    /// The first fitted sample. The fit works relative to it, which keeps it well conditioned
    /// however far the offset is from zero; `p` and `c` below are relative to it.
    origin: Vec3,
    /// Normal equations of `|p|² = 2p·c + k` over the fitted samples: the upper triangle of
    /// `AᵀA` row by row, then `Aᵀb`, with rows `a = [2x, 2y, 2z, 1]` and `b = |p|²`. `f64`, as
    /// the fourth-power sums lose too much in `f32` within a minute.
    normal: [f64; 10],
    rhs: [f64; 4],
    /// `Σb²` and the samples' total weight, for the residual.
    b_squared: f64,
    weight: f64,
    /// Set by [`track`](Self::track): the mean `AᵀA` per sample of the completed calibration,
    /// which the forgetting keeps [`FIT_FLOOR`] samples of.
    floor: Option<[f64; 10]>,
    /// The latest well-posed solution `[c, k]`, kept when a later one is not.
    solution: Option<[f64; 4]>,
}

impl Default for HardIron {
    fn default() -> Self {
        Self::new()
    }
}

impl HardIron {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
            last: None,
            samples: 0,
            origin: [0.0; 3],
            normal: [0.0; 10],
            rhs: [0.0; 4],
            b_squared: 0.0,
            weight: 0.0,
            floor: None,
            solution: None,
        }
    }

    /// The fit `stored` was, worth [`FIT_FLOOR`] samples spread evenly over its sphere, which
    /// new samples then move.
    fn known(stored: &StoredCalibration) -> Self {
        let StoredCalibration { offset, radius } = *stored;
        let squared = f64::from(radius) * f64::from(radius);
        // The mean of `aᵀa` over a sphere about the origin.
        let mut floor = [0.0; 10];
        for diagonal in [0, 4, 7] {
            floor[diagonal] = 4.0 * squared / 3.0;
        }
        floor[9] = 1.0;
        Self {
            min: offset.map(|centre| centre - radius),
            max: offset.map(|centre| centre + radius),
            last: Some([offset[0], offset[1], offset[2] + radius]),
            samples: FIT_MIN_SAMPLES,
            origin: offset,
            normal: floor.map(|value| value * FIT_FLOOR),
            rhs: [0.0, 0.0, 0.0, squared * FIT_FLOOR],
            b_squared: squared * squared * FIT_FLOOR,
            weight: FIT_FLOOR,
            floor: Some(floor),
            solution: Some([0.0, 0.0, 0.0, squared]),
        }
    }

    /// Adds `field` to the fit, unless it is too close to the last sample that joined. Returns
    /// whether it joined.
    pub fn update(&mut self, field: Vec3) -> bool {
        for ((min, max), value) in self.min.iter_mut().zip(&mut self.max).zip(field) {
            *min = min.min(value);
            *max = max.max(value);
        }
        if let Some(last) = self.last {
            let step: Vec3 = core::array::from_fn(|axis| field[axis] - last[axis]);
            if length(step) < FIT_SPACING_UT {
                return false;
            }
        }
        if self.last.is_none() {
            self.origin = field;
        }
        self.last = Some(field);
        if let (Some(floor), Some(solution)) = (self.floor, self.solution) {
            self.forget(&floor, solution);
        }
        let [x, y, z]: [f64; 3] =
            core::array::from_fn(|axis| f64::from(field[axis] - self.origin[axis]));
        let row = [2.0 * x, 2.0 * y, 2.0 * z, 1.0];
        let b = x * x + y * y + z * z;
        let mut index = 0;
        for i in 0..4 {
            for j in i..4 {
                self.normal[index] += row[i] * row[j];
                index += 1;
            }
            self.rhs[i] += row[i] * b;
        }
        self.b_squared += b * b;
        self.weight += 1.0;
        self.samples += 1;
        if self.samples >= FIT_MIN_SAMPLES
            && let Some(solution) = self.solve()
        {
            self.solution = Some(solution);
        }
        true
    }

    /// Weighs the fit down by one sample's forgetting, and adds that share of the floor back as
    /// a prior centred on `solution`.
    fn forget(&mut self, floor: &[f64; 10], solution: [f64; 4]) {
        let keep = 1.0 - 1.0 / FIT_MEMORY;
        let prior = (1.0 - keep) * FIT_FLOOR;
        let floor_matrix = unpack(floor);
        for (normal, floor) in self.normal.iter_mut().zip(floor) {
            *normal = keep * *normal + prior * floor;
        }
        for (rhs, floor_row) in self.rhs.iter_mut().zip(floor_matrix) {
            let pull: f64 = floor_row.iter().zip(solution).map(|(f, s)| f * s).sum();
            *rhs = keep * *rhs + prior * pull;
        }
        // The prior is not a sample, so it stays out of the residual.
        self.b_squared *= keep;
        self.weight *= keep;
    }

    /// Starts forgetting old samples, keeping [`FIT_FLOOR`] samples' worth of what the fit knows
    /// now. Does nothing before there is a fit.
    fn track(&mut self) {
        if self.floor.is_none() && self.solution.is_some() && self.weight > 0.0 {
            self.floor = Some(self.normal.map(|value| value / self.weight));
        }
    }

    #[must_use]
    fn is_tracking(&self) -> bool {
        self.floor.is_some()
    }

    /// Solves the normal equations by Gaussian elimination with partial pivoting. `None` when
    /// they are singular, as they are while every sample lies in one plane, or the sphere has no
    /// real radius.
    fn solve(&self) -> Option<[f64; 4]> {
        let mut m = [[0.0f64; 5]; 4];
        for (row, (normal, rhs)) in m.iter_mut().zip(unpack(&self.normal).iter().zip(self.rhs)) {
            row[..4].copy_from_slice(normal);
            row[4] = rhs;
        }
        let scale = m[0][0].max(m[1][1]).max(m[2][2]);
        for column in 0..4 {
            let pivot =
                (column..4).max_by(|&a, &b| m[a][column].abs().total_cmp(&m[b][column].abs()))?;
            if m[pivot][column].abs() <= scale * 1e-9 {
                return None;
            }
            m.swap(column, pivot);
            for row in 0..4 {
                if row != column {
                    let factor = m[row][column] / m[column][column];
                    for k in column..5 {
                        m[row][k] -= factor * m[column][k];
                    }
                }
            }
        }
        let solution: [f64; 4] = core::array::from_fn(|i| m[i][4] / m[i][i]);
        (radius_squared(solution) > 0.0).then_some(solution)
    }

    fn fit(&self) -> Option<(Vec3, f32)> {
        self.solution.map(|solution| {
            (
                core::array::from_fn(|axis| solution[axis] as f32 + self.origin[axis]),
                libm::sqrt(radius_squared(solution)) as f32,
            )
        })
    }

    /// The fitted centre, or before there is a fit, the midpoint of each axis's range.
    #[must_use]
    pub fn offset(&self) -> Vec3 {
        if let Some((centre, _)) = self.fit() {
            return centre;
        }
        core::array::from_fn(|axis| {
            if self.min[axis] <= self.max[axis] {
                (self.min[axis] + self.max[axis]) / 2.0
            } else {
                0.0
            }
        })
    }

    /// The strength of the field the calibration saw: the fitted radius, or before there is a fit,
    /// the mean of the half-ranges.
    #[must_use]
    pub fn radius(&self) -> f32 {
        if let Some((_, radius)) = self.fit() {
            return radius;
        }
        (0..3)
            .map(|axis| (self.max[axis] - self.min[axis]).max(0.0) / 2.0)
            .sum::<f32>()
            / 3.0
    }

    /// The RMS distance, in µT, of the fitted samples from the sphere. Meaningful only until
    /// the fit starts tracking, as the floor does not count as samples.
    #[must_use]
    pub fn residual(&self) -> Option<f32> {
        let solution = self.solution?;
        let normal = unpack(&self.normal);
        let fitted: f64 = (0..4)
            .map(|i| {
                solution[i]
                    * (normal[i]
                        .iter()
                        .zip(solution)
                        .map(|(n, s)| n * s)
                        .sum::<f64>()
                        - 2.0 * self.rhs[i])
            })
            .sum();
        // Σ(b - a·x)², where each term is (|p - c|² - r²)², about (2r·distance)².
        let squares = (self.b_squared + fitted).max(0.0) / self.weight;
        Some((libm::sqrt(squares) / (2.0 * libm::sqrt(radius_squared(solution)))) as f32)
    }

    /// Whether `field`, already corrected by [`offset`](Self::offset), is too strong or too weak
    /// to be the field the calibration saw. A magnet or steel nearby does that, and turns the
    /// heading with it.
    #[must_use]
    pub fn disturbed(&self, field: Vec3) -> bool {
        self.strays(field, DISTURBANCE_FRACTION)
    }

    fn strays(&self, field: Vec3, fraction: f32) -> bool {
        let radius = self.radius();
        (length(field) - radius).abs() > fraction * radius
    }

    /// The least-covered axis's range as a fraction of the spread a calibration needs, up to 1.
    #[must_use]
    pub fn progress(&self) -> f32 {
        (0..3)
            .map(|axis| (self.max[axis] - self.min[axis]).max(0.0) / CALIBRATION_SPREAD_UT)
            .fold(1.0_f32, f32::min)
    }
}

fn unpack(packed: &[f64; 10]) -> [[f64; 4]; 4] {
    let mut matrix = [[0.0; 4]; 4];
    let mut index = 0;
    for i in 0..4 {
        for j in i..4 {
            matrix[i][j] = packed[index];
            matrix[j][i] = packed[index];
            index += 1;
        }
    }
    matrix
}

fn radius_squared(solution: [f64; 4]) -> f64 {
    solution[3] + solution[..3].iter().map(|c| c * c).sum::<f64>()
}

/// The hard-iron calibration the compass uses, which follows a changing environment. Samples
/// near the fitted sphere go to a fit that slowly forgets. The rest start a candidate fit,
/// which takes over if it forms a sphere of Earth's field, and is dropped otherwise once the
/// disturbance passes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Calibration {
    main: HardIron,
    candidate: Option<HardIron>,
    /// Spaced candidate samples since the last one the fit did not admit.
    quiet: u32,
    /// The calibration stored before a restart, until fresh samples settle whether it holds.
    resuming: Option<Resuming>,
}

/// What [`Calibration::update`] did with a sample, for the log.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum CalibrationEvent {
    None,
    Calibrated,
    /// The stored calibration fits fresh samples, and is used.
    Resumed,
    /// It does not, and is dropped.
    StoredDropped,
    CandidateStarted,
    CandidateDropped,
    CandidateTaken,
}

impl Calibration {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            main: HardIron::new(),
            candidate: None,
            quiet: 0,
            resuming: None,
        }
    }

    /// Starts from the calibration `stored`, which is used once fresh samples bear it out. A
    /// new one is worked out meanwhile, should they not.
    #[must_use]
    pub const fn resume(stored: StoredCalibration) -> Self {
        Self {
            resuming: Some(Resuming::new(stored)),
            ..Self::new()
        }
    }

    /// The calibration to store, once there is a fit.
    #[must_use]
    pub fn stored(&self) -> Option<StoredCalibration> {
        self.main.is_tracking().then(|| StoredCalibration {
            offset: self.main.offset(),
            radius: self.main.radius(),
        })
    }

    /// Adds a raw sample, in screen axes.
    pub fn update(&mut self, field: Vec3) -> CalibrationEvent {
        if !self.main.is_tracking() {
            self.main.update(field);
            if self.main.progress() >= 1.0 {
                self.main.track();
            }
            if self.main.is_tracking() {
                self.resuming = None;
                return CalibrationEvent::Calibrated;
            }
            let Some(resuming) = &mut self.resuming else {
                return CalibrationEvent::None;
            };
            return match resuming.check(field) {
                Verdict::Unsure => CalibrationEvent::None,
                Verdict::Holds => {
                    self.main = HardIron::known(&resuming.stored);
                    self.resuming = None;
                    CalibrationEvent::Resumed
                }
                Verdict::Changed => {
                    self.resuming = None;
                    CalibrationEvent::StoredDropped
                }
            };
        }
        let offset = self.main.offset();
        let disturbed = self.main.strays(
            core::array::from_fn(|axis| field[axis] - offset[axis]),
            FIT_ADMIT_FRACTION,
        );
        if !disturbed {
            self.main.update(field);
        }
        let mut event = CalibrationEvent::None;
        let candidate = match (&mut self.candidate, disturbed) {
            (Some(candidate), _) => candidate,
            (None, true) => {
                self.quiet = 0;
                event = CalibrationEvent::CandidateStarted;
                self.candidate.insert(HardIron::new())
            }
            (None, false) => return event,
        };
        if !candidate.update(field) {
            return event;
        }
        self.quiet = if disturbed { 0 } else { self.quiet + 1 };
        // `None` until the candidate has a fit.
        let spherical = candidate
            .residual()
            .map(|residual| residual <= CANDIDATE_RESIDUAL_UT);
        let formed = candidate.progress() >= 1.0;
        if formed
            && spherical == Some(true)
            && (candidate.radius() - self.main.radius()).abs()
                <= CANDIDATE_RADIUS_FRACTION * self.main.radius()
        {
            let mut taken = *candidate;
            taken.track();
            self.main = taken;
            self.candidate = None;
            CalibrationEvent::CandidateTaken
        } else if self.quiet >= CANDIDATE_QUIET_SAMPLES || (formed && spherical == Some(false)) {
            // Not a sphere, though it covers enough: it holds samples from before a change
            // settled, such as a magnet being brought up. The next sample the fit does not admit
            // starts afresh.
            self.candidate = None;
            CalibrationEvent::CandidateDropped
        } else {
            event
        }
    }

    #[must_use]
    pub fn offset(&self) -> Vec3 {
        self.main.offset()
    }

    #[must_use]
    pub fn radius(&self) -> f32 {
        self.main.radius()
    }

    #[must_use]
    pub fn progress(&self) -> f32 {
        self.main.progress()
    }

    #[must_use]
    pub fn disturbed(&self, field: Vec3) -> bool {
        self.main.disturbed(field)
    }

    /// Whether `field`'s strength is more than `fraction` off the calibration's.
    #[must_use]
    fn strays(&self, field: Vec3, fraction: f32) -> bool {
        self.main.strays(field, fraction)
    }

    #[must_use]
    pub fn candidate(&self) -> Option<&HardIron> {
        self.candidate.as_ref()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attitude {
    /// Degrees clockwise from magnetic north to the top edge, in `0.0..360.0`. `None` when the
    /// top edge points too nearly straight up or down to have one.
    pub heading_deg: Option<f32>,
    /// How far the top edge is raised above level.
    pub pitch_deg: f32,
    /// How far the right edge is raised above level.
    pub roll_deg: f32,
}

/// Tilt-compensated heading and tilt. `None` when either vector is too short to have a
/// direction, or the field lies along gravity.
#[cfg(test)]
fn attitude(accel: Vec3, field: Vec3) -> Option<Attitude> {
    let down = normalize([-accel[0], -accel[1], -accel[2]])?;
    let east = normalize(cross(down, field))?;
    let north = cross(east, down);
    // The top edge's components along east and north; their length is the cosine of the pitch.
    let heading_deg = heading_deg(east[1], north[1]);
    Some(Attitude {
        heading_deg,
        pitch_deg: trig::asin((-down[1]).clamp(-1.0, 1.0)).to_degrees(),
        roll_deg: trig::asin((-down[0]).clamp(-1.0, 1.0)).to_degrees(),
    })
}

/// What the compass screen draws, in whole units so the UI state keeps `Eq`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct CompassView {
    /// Both sensors produced a sample.
    pub live: bool,
    /// Calibration progress, 0 to 100. The heading is withheld below 100.
    pub calibration_percent: u8,
    /// Tenths of a degree clockwise from magnetic north.
    pub heading_decidegrees: Option<u16>,
    pub pitch_deg: i8,
    pub roll_deg: i8,
    /// The field's strength does not match the calibration's, so the heading is unreliable.
    pub disturbed: bool,
    /// The sensor that stopped giving samples, which leaves the view not live.
    pub stopped: Option<CompassSensor>,
}

/// A sensor the compass is made from.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum CompassSensor {
    /// The accelerometer and gyro, which every reading of the compass needs.
    Motion,
    Magnetometer,
}

/// How long a sensor may give no sample before it counts as stopped: several of the slowest
/// periods the compass samples at.
pub const STOPPED_AFTER_US: u64 = 2_000_000;

/// When each of the compass's sensors last gave a sample, or when the wait for one began.
#[derive(Clone, Copy, Debug)]
pub struct LastSamples {
    motion_us: u64,
    magnetometer_us: u64,
}

impl LastSamples {
    #[must_use]
    pub const fn new(now_us: u64) -> Self {
        Self {
            motion_us: now_us,
            magnetometer_us: now_us,
        }
    }

    pub fn motion(&mut self, now_us: u64) {
        self.motion_us = now_us;
    }

    pub fn magnetometer(&mut self, now_us: u64) {
        self.magnetometer_us = now_us;
    }

    /// The sensor that has stopped, the motion sensor before the magnetometer.
    #[must_use]
    pub fn stopped(&self, now_us: u64) -> Option<CompassSensor> {
        let stopped = |last: u64| now_us.saturating_sub(last) >= STOPPED_AFTER_US;
        if stopped(self.motion_us) {
            Some(CompassSensor::Motion)
        } else if stopped(self.magnetometer_us) {
            Some(CompassSensor::Magnetometer)
        } else {
            None
        }
    }
}

/// What the screen has shown of the two conditions that would otherwise flicker: interference,
/// held on both edges, and the heading withheld with the screen near vertical, with
/// hysteresis. The fusion still stops trusting a disturbed field on the reading it strays.
#[derive(Clone, Copy, Debug, Default)]
pub struct Holds {
    interference: bool,
    /// When the field started reading against what `interference` shows, while it still does.
    contrary_since: Option<u64>,
    upright: bool,
}

impl Holds {
    fn update(
        &mut self,
        now_us: u64,
        attitude: &Attitude,
        field: Option<Vec3>,
        calibration: &Calibration,
    ) {
        if calibration.progress() < 1.0 {
            self.interference = false;
            self.contrary_since = None;
        } else if let Some(field) = field {
            let contrary = if self.interference {
                !calibration.strays(field, INTERFERENCE_CLEAR_FRACTION)
            } else {
                calibration.strays(field, DISTURBANCE_FRACTION)
            };
            if contrary {
                let since = *self.contrary_since.get_or_insert(now_us);
                let hold = if self.interference {
                    INTERFERENCE_LEAVE_US
                } else {
                    INTERFERENCE_ENTER_US
                };
                if now_us.saturating_sub(since) >= hold {
                    self.interference = !self.interference;
                    self.contrary_since = None;
                }
            } else {
                self.contrary_since = None;
            }
        }
        // Gravity's parts along x and y are the sines of the roll and pitch.
        let (roll, pitch) = (
            trig::sin(attitude.roll_deg.to_radians()),
            trig::sin(attitude.pitch_deg.to_radians()),
        );
        let normal = trig::sqrt((1.0 - roll * roll - pitch * pitch).max(0.0));
        self.upright = if self.upright {
            normal <= UPRIGHT_CLEAR
        } else {
            normal < UPRIGHT_ENTER || attitude.heading_deg.is_none()
        };
    }
}

impl CompassView {
    /// The view while `sensor` gives no samples: no reading, rather than the last one held.
    #[must_use]
    pub fn without(sensor: CompassSensor) -> Self {
        Self {
            stopped: Some(sensor),
            ..Self::default()
        }
    }

    /// The view of a reading at `now_us`, advancing `holds` by it. `field` is the latest
    /// calibrated field, which may be from an earlier reading.
    #[must_use]
    pub fn new(
        attitude: Option<Attitude>,
        field: Option<Vec3>,
        calibration: &Calibration,
        holds: &mut Holds,
        now_us: u64,
    ) -> Self {
        let calibration_percent = (calibration.progress() * 100.0) as u8;
        let Some(attitude) = attitude else {
            return Self {
                calibration_percent,
                ..Self::default()
            };
        };
        holds.update(now_us, &attitude, field, calibration);
        Self {
            live: true,
            calibration_percent,
            heading_decidegrees: attitude
                .heading_deg
                .filter(|_| calibration_percent >= 100 && !holds.upright)
                .map(|degrees| (libm::roundf(degrees * 10.0) as u16) % 3600),
            pitch_deg: libm::roundf(attitude.pitch_deg) as i8,
            roll_deg: libm::roundf(attitude.roll_deg) as i8,
            disturbed: calibration_percent >= 100 && holds.interference,
            stopped: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: f32 = 9.81;
    // A northern-hemisphere field: 18 µT north, 45 µT down.
    const LEVEL_NORTH: Vec3 = [0.0, 18.0, -45.0];

    fn heading(accel: Vec3, field: Vec3) -> f32 {
        attitude(accel, field).unwrap().heading_deg.unwrap()
    }

    fn close(a: f32, b: f32) -> bool {
        let difference = (a - b).rem_euclid(360.0);
        difference.min(360.0 - difference) < 0.01
    }

    #[test]
    fn a_sensor_that_goes_quiet_counts_as_stopped() {
        let mut last = LastSamples::new(0);
        assert_eq!(last.stopped(STOPPED_AFTER_US - 1), None);
        last.motion(STOPPED_AFTER_US - 1);
        assert_eq!(
            last.stopped(STOPPED_AFTER_US),
            Some(CompassSensor::Magnetometer)
        );
        last.magnetometer(STOPPED_AFTER_US);
        assert_eq!(last.stopped(STOPPED_AFTER_US), None);
        assert_eq!(
            last.stopped(3 * STOPPED_AFTER_US),
            Some(CompassSensor::Motion),
            "with both stopped, the one every reading needs"
        );
    }

    #[test]
    fn level_heading_follows_the_top_edge() {
        let up = [0.0, 0.0, G];
        assert!(close(heading(up, LEVEL_NORTH), 0.0));
        // Top edge east: north lies toward the left edge.
        assert!(close(heading(up, [-18.0, 0.0, -45.0]), 90.0));
        assert!(close(heading(up, [0.0, -18.0, -45.0]), 180.0));
        assert!(close(heading(up, [18.0, 0.0, -45.0]), 270.0));
    }

    #[test]
    fn tilt_does_not_move_the_heading() {
        // Facing north, top edge raised 30°: turn gravity and the field together about x.
        let (sin, cos) = trig::sin_cos(30f32.to_radians());
        let about_x = |v: Vec3| [v[0], cos * v[1] + sin * v[2], -sin * v[1] + cos * v[2]];
        let tilted = attitude(about_x([0.0, 0.0, G]), about_x(LEVEL_NORTH)).unwrap();
        assert!(close(tilted.heading_deg.unwrap(), 0.0));
        assert!((tilted.pitch_deg - 30.0).abs() < 0.01);
        assert!(tilted.roll_deg.abs() < 0.01);
    }

    #[test]
    fn roll_is_the_right_edge_raised() {
        let (sin, cos) = trig::sin_cos(20f32.to_radians());
        let tilted = attitude([sin * G, 0.0, cos * G], LEVEL_NORTH).unwrap();
        assert!((tilted.roll_deg - 20.0).abs() < 0.01);
    }

    #[test]
    fn upright_top_edge_has_no_heading() {
        let standing = attitude([0.0, G, 0.0], LEVEL_NORTH).unwrap();
        assert_eq!(standing.heading_deg, None);
        assert!((standing.pitch_deg - 90.0).abs() < 0.01);
    }

    #[test]
    fn hard_iron_offset_is_the_midpoint_until_there_is_a_fit() {
        let mut calibration = HardIron::new();
        assert_eq!(calibration.progress(), 0.0);
        calibration.update([10.0, -20.0, 5.0]);
        calibration.update([90.0, 40.0, 65.0]);
        assert_eq!(calibration.offset(), [50.0, 10.0, 35.0]);
        assert_eq!(calibration.progress(), 1.0);
    }

    /// Points on a sphere of radius 44 about `centre`, over part of it only: elevations from
    /// -20° to 70°, as a board turned mostly face up gives.
    fn partial_sphere(centre: Vec3) -> impl Iterator<Item = Vec3> {
        (0..10).flat_map(move |ring| {
            let elevation = (-20.0 + ring as f32 * 10.0).to_radians();
            (0..24).map(move |step| {
                let azimuth = (step as f32 * 15.0).to_radians();
                let (sin_e, cos_e) = trig::sin_cos(elevation);
                let (sin_a, cos_a) = trig::sin_cos(azimuth);
                [
                    centre[0] + 44.0 * cos_e * cos_a,
                    centre[1] + 44.0 * cos_e * sin_a,
                    centre[2] + 44.0 * sin_e,
                ]
            })
        })
    }

    #[test]
    fn the_sphere_fit_finds_the_centre_from_part_of_the_sphere() {
        let centre = [-2.0, 59.5, 4.0];
        let mut calibration = HardIron::new();
        partial_sphere(centre).for_each(|sample| {
            calibration.update(sample);
        });
        let offset = calibration.offset();
        for axis in 0..3 {
            assert!((offset[axis] - centre[axis]).abs() < 0.05, "{offset:?}");
        }
        assert!((calibration.radius() - 44.0).abs() < 0.05);
        // The midpoint of each range would put z well off: its lowest point is only -20°.
        let midpoint_z = centre[2]
            + 44.0 * (trig::sin(70f32.to_radians()) - trig::sin(20f32.to_radians())) / 2.0;
        assert!((midpoint_z - centre[2]).abs() > 10.0);
    }

    #[test]
    fn a_board_held_still_adds_one_sample() {
        let mut calibration = HardIron::new();
        for _ in 0..100 {
            calibration.update([1.0, 2.0, 3.0]);
        }
        assert_eq!(calibration.samples, 1);
    }

    #[test]
    fn heading_is_withheld_until_calibrated() {
        let level = attitude([0.0, 0.0, G], LEVEL_NORTH);
        let mut calibration = Calibration::new();
        calibration.update([0.0; 3]);
        calibration.update([20.0; 3]);
        let partial = CompassView::new(level, None, &calibration, &mut Holds::default(), 0);
        assert_eq!(partial.calibration_percent, 50);
        assert_eq!(partial.heading_decidegrees, None);
        calibration.update([40.0; 3]);
        assert_eq!(
            CompassView::new(level, None, &calibration, &mut Holds::default(), 0)
                .heading_decidegrees,
            Some(0)
        );
    }

    const STORED: StoredCalibration = StoredCalibration {
        offset: [-2.0, 59.5, 4.0],
        radius: 44.0,
    };

    /// A board level on a table turned through `degrees`, its offset `centre`.
    fn turned(calibration: &mut Calibration, centre: Vec3, degrees: u16) -> Vec<CalibrationEvent> {
        (0..degrees)
            .map(|step| {
                let (sin, cos) = trig::sin_cos(f32::from(step).to_radians());
                calibration.update([
                    centre[0] + 19.0 * cos,
                    centre[1] + 19.0 * sin,
                    centre[2] + 39.7,
                ])
            })
            .filter(|event| *event != CalibrationEvent::None)
            .collect()
    }

    #[test]
    fn a_stored_calibration_is_used_once_a_turn_bears_it_out() {
        let mut calibration = Calibration::resume(STORED);
        for _ in 0..200 {
            calibration.update([17.0, 59.5, 43.7]);
        }
        assert!(
            calibration.progress() < 1.0,
            "a board held still settles nothing"
        );
        assert_eq!(
            turned(&mut calibration, STORED.offset, 90),
            [CalibrationEvent::Resumed]
        );
        assert_eq!(calibration.progress(), 1.0);
        // More turning keeps it where it was.
        turned(&mut calibration, STORED.offset, 720);
        let now = calibration.stored().unwrap();
        assert!(!STORED.moved(&now), "{now:?}");
        assert!(!calibration.disturbed([19.0, 0.0, 39.7]));
    }

    #[test]
    fn a_stored_calibration_that_no_longer_fits_is_dropped() {
        let mut calibration = Calibration::resume(STORED);
        let events = turned(&mut calibration, [18.0, 40.0, 24.0], 360);
        assert_eq!(events, [CalibrationEvent::StoredDropped]);
        assert!(calibration.progress() < 1.0);
    }

    #[test]
    fn a_stored_calibration_reads_back_and_nonsense_does_not() {
        assert_eq!(StoredCalibration::decode(STORED.encode()), Some(STORED));
        assert_eq!(StoredCalibration::decode([0; 8]), None);
        assert_eq!(StoredCalibration::decode([0xff; 8]), None);
    }

    fn fully_calibrated() -> Calibration {
        let mut calibration = Calibration::new();
        for sample in [[0.0; 3], [20.0; 3], [40.0; 3]] {
            calibration.update(sample);
        }
        assert!(calibration.progress() >= 1.0);
        calibration
    }

    fn held(pitch_deg: f32, heading_deg: Option<f32>) -> Option<Attitude> {
        Some(Attitude {
            heading_deg,
            pitch_deg,
            roll_deg: 0.0,
        })
    }

    /// The screen tilted `tilt_deg` about its diagonal, raising the top right corner.
    fn on_a_corner(tilt_deg: f32) -> Option<Attitude> {
        let each = trig::asin(trig::sin(tilt_deg.to_radians()) * core::f32::consts::FRAC_1_SQRT_2)
            .to_degrees();
        Some(Attitude {
            heading_deg: Some(10.0),
            pitch_deg: each,
            roll_deg: each,
        })
    }

    fn rolled(roll_deg: f32) -> Option<Attitude> {
        Some(Attitude {
            heading_deg: Some(10.0),
            pitch_deg: 0.0,
            roll_deg,
        })
    }

    /// Feeds a field `strength` times the calibrated one every 20 ms over `from..to` ms, and
    /// returns whether the view showed interference after each.
    fn disturbed_over(
        holds: &mut Holds,
        calibration: &Calibration,
        strength: f32,
        from: u64,
        to: u64,
    ) -> Vec<bool> {
        let field = Some([calibration.radius() * strength, 0.0, 0.0]);
        (from..to)
            .step_by(20)
            .map(|ms| {
                CompassView::new(held(0.0, Some(10.0)), field, calibration, holds, ms * 1_000)
                    .disturbed
            })
            .collect()
    }

    #[test]
    fn interference_shows_after_it_has_held_and_clears_after_a_clean_second() {
        let calibration = fully_calibrated();
        let mut holds = Holds::default();
        let entering = disturbed_over(&mut holds, &calibration, 1.5, 0, 220);
        assert_eq!(
            entering.iter().position(|&shown| shown),
            Some(10),
            "{entering:?}"
        );
        // Between the two thresholds it stays.
        assert!(
            disturbed_over(&mut holds, &calibration, 1.32, 220, 3_000)
                .iter()
                .all(|&shown| shown)
        );
        let leaving = disturbed_over(&mut holds, &calibration, 1.1, 3_000, 4_100);
        assert_eq!(
            leaving.iter().position(|&shown| !shown),
            Some(50),
            "{leaving:?}"
        );
    }

    #[test]
    fn a_clean_reading_restarts_the_interference_hold() {
        let calibration = fully_calibrated();
        let mut holds = Holds::default();
        assert!(!disturbed_over(&mut holds, &calibration, 1.5, 0, 180).contains(&true));
        disturbed_over(&mut holds, &calibration, 1.0, 180, 200);
        let again = disturbed_over(&mut holds, &calibration, 1.5, 200, 420);
        assert_eq!(again.iter().position(|&shown| shown), Some(10), "{again:?}");
    }

    #[test]
    fn the_heading_comes_back_only_well_clear_of_vertical() {
        let calibration = fully_calibrated();
        let mut holds = Holds::default();
        let mut heading = |pitch: f32, heading: Option<f32>| {
            CompassView::new(held(pitch, heading), None, &calibration, &mut holds, 0)
                .heading_decidegrees
        };
        assert_eq!(heading(70.0, Some(10.0)), Some(100));
        assert_eq!(heading(80.0, None), None);
        assert_eq!(
            heading(77.0, Some(10.0)),
            None,
            "back within 15° of vertical"
        );
        assert_eq!(heading(74.0, Some(10.0)), Some(100));
    }

    #[test]
    fn a_screen_on_its_side_has_no_heading() {
        let calibration = fully_calibrated();
        let mut holds = Holds::default();
        let mut heading = |attitude| {
            CompassView::new(attitude, None, &calibration, &mut holds, 0).heading_decidegrees
        };
        assert_eq!(heading(rolled(70.0)), Some(100));
        assert_eq!(heading(rolled(-80.0)), None, "the left edge up");
        assert_eq!(heading(rolled(77.0)), None, "back within 15° of vertical");
        assert_eq!(heading(rolled(74.0)), Some(100));
        // Tilted about the diagonal, so a corner rises and neither edge alone is near vertical.
        assert_eq!(heading(on_a_corner(55.0)), Some(100));
        assert_eq!(heading(on_a_corner(82.0)), None, "a corner up");
    }

    #[test]
    fn a_field_far_from_the_calibrated_strength_is_disturbed() {
        let mut calibration = HardIron::new();
        calibration.update([-50.0; 3]);
        calibration.update([50.0; 3]);
        assert!(!calibration.disturbed([0.0, 30.0, -40.0]));
        assert!(calibration.disturbed([0.0, 120.0, -40.0]));
        assert!(calibration.disturbed([0.0, 10.0, 0.0]));
    }

    /// Deterministic noise.
    struct Noise(u32);

    impl Noise {
        /// A value in `-amplitude..amplitude`.
        fn next(&mut self, amplitude: f32) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((self.0 >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0) * amplitude
        }

        fn vector(&mut self, amplitude: f32) -> Vec3 {
            core::array::from_fn(|_| self.next(amplitude))
        }
    }

    const EARTH_UT: f32 = 44.0;
    const SITE_OFFSET: Vec3 = [2.1, 59.5, 4.0];

    fn distance(a: Vec3, b: Vec3) -> f32 {
        length(core::array::from_fn(|axis| a[axis] - b[axis]))
    }

    /// The `index`th of `count` directions spread evenly over a sphere, in a spiral from one pole
    /// to the other.
    fn direction(index: usize, count: usize) -> Vec3 {
        let z = 1.0 - 2.0 * (index as f32 + 0.5) / count as f32;
        let ring = trig::sqrt(1.0 - z * z);
        let (sin, cos) = trig::sin_cos(index as f32 * 2.399_963);
        [ring * cos, ring * sin, z]
    }

    /// A board turned through every orientation, with a hard-iron offset of `centre` and
    /// 0.5 µT of noise.
    fn tumble(centre: Vec3, count: usize, noise: &mut Noise) -> impl Iterator<Item = Vec3> + use<> {
        let noise: Vec<Vec3> = (0..count).map(|_| noise.vector(0.5)).collect();
        (0..count).map(move |index| {
            let direction = direction(index, count);
            core::array::from_fn(|axis| {
                centre[axis] + EARTH_UT * direction[axis] + noise[index][axis]
            })
        })
    }

    fn calibrated(noise: &mut Noise) -> Calibration {
        let mut calibration = Calibration::new();
        let events: Vec<_> = tumble(SITE_OFFSET, 200, noise)
            .map(|sample| calibration.update(sample))
            .collect();
        assert!(events.contains(&CalibrationEvent::Calibrated));
        assert!(distance(calibration.offset(), SITE_OFFSET) < 0.5);
        calibration
    }

    #[test]
    fn a_changed_offset_is_taken_from_the_candidate() {
        let mut noise = Noise(1);
        let mut calibration = calibrated(&mut noise);
        let moved = [
            SITE_OFFSET[0] + 15.0,
            SITE_OFFSET[1] - 10.0,
            SITE_OFFSET[2] + 12.0,
        ];
        let events: Vec<_> = tumble(moved, 300, &mut noise)
            .map(|sample| calibration.update(sample))
            .collect();
        assert!(
            events.contains(&CalibrationEvent::CandidateTaken),
            "{events:?}"
        );
        assert!(
            distance(calibration.offset(), moved) < 1.0,
            "{:?}",
            calibration.offset()
        );
        assert!((calibration.radius() - EARTH_UT).abs() < 1.0);
    }

    #[test]
    fn a_magnet_fixed_to_the_board_is_learned_after_it_settles() {
        let mut noise = Noise(6);
        let mut calibration = calibrated(&mut noise);
        let magnet = [300.0, -150.0, 600.0];
        let moved: Vec3 = core::array::from_fn(|axis| SITE_OFFSET[axis] + magnet[axis]);
        // Brought up to the board over 30 samples, then fixed to it.
        let approach: Vec<Vec3> = (1..=30)
            .map(|step| {
                let share = (step as f32 / 30.0).powi(3);
                core::array::from_fn(|axis| SITE_OFFSET[axis] + share * magnet[axis])
            })
            .collect();
        let samples: Vec<_> = approach
            .into_iter()
            .chain(tumble(moved, 300, &mut noise))
            .collect();
        let events: Vec<_> = samples
            .into_iter()
            .map(|sample| calibration.update(sample))
            .collect();
        assert!(
            events.contains(&CalibrationEvent::CandidateTaken),
            "{events:?}"
        );
        assert!(
            distance(calibration.offset(), moved) < 1.0,
            "{:?}",
            calibration.offset()
        );
    }

    #[test]
    fn a_passing_magnet_is_not_learned() {
        let mut noise = Noise(2);
        let mut calibration = calibrated(&mut noise);
        // A field that does not turn with the board, growing to 80 µT and fading again.
        let passing = tumble(SITE_OFFSET, 120, &mut noise)
            .enumerate()
            .map(|(index, sample)| {
                let strength = 80.0 * trig::sin(index as f32 / 120.0 * core::f32::consts::PI);
                [sample[0] + strength, sample[1] - 0.5 * strength, sample[2]]
            });
        let samples: Vec<_> = passing
            .chain(tumble(SITE_OFFSET, 200, &mut noise))
            .collect();
        let events: Vec<_> = samples
            .into_iter()
            .map(|sample| calibration.update(sample))
            .collect();
        assert!(events.contains(&CalibrationEvent::CandidateStarted));
        assert!(
            !events.contains(&CalibrationEvent::CandidateTaken),
            "{events:?}"
        );
        assert!(calibration.candidate().is_none());
        assert!(
            distance(calibration.offset(), SITE_OFFSET) < 0.5,
            "{:?}",
            calibration.offset()
        );
    }

    #[test]
    fn a_weakened_field_is_not_taken() {
        let mut noise = Noise(5);
        let mut calibration = calibrated(&mut noise);
        // Steel around the board: a clean sphere, but not of Earth's field.
        let events: Vec<_> = tumble(SITE_OFFSET, 300, &mut noise)
            .map(|sample| {
                calibration.update(core::array::from_fn(|axis| {
                    SITE_OFFSET[axis] + 0.6 * (sample[axis] - SITE_OFFSET[axis])
                }))
            })
            .collect();
        assert!(
            !events.contains(&CalibrationEvent::CandidateTaken),
            "{events:?}"
        );
        assert!((calibration.radius() - EARTH_UT).abs() < 0.5);
    }

    #[test]
    fn the_fit_follows_a_slow_drift() {
        let mut noise = Noise(3);
        let mut calibration = calibrated(&mut noise);
        let drift = [4.0, -3.0, 5.0];
        let at = |step: f32| -> Vec3 {
            core::array::from_fn(|axis| SITE_OFFSET[axis] + step * drift[axis])
        };
        for step in 1..=10 {
            for sample in tumble(at(step as f32 / 10.0), 100, &mut noise) {
                assert_eq!(calibration.update(sample), CalibrationEvent::None);
            }
        }
        for sample in tumble(at(1.0), 500, &mut noise) {
            calibration.update(sample);
        }
        assert!(
            distance(calibration.offset(), at(1.0)) < 0.5,
            "{:?}",
            calibration.offset()
        );
    }

    #[test]
    fn a_board_kept_level_keeps_its_offset() {
        let mut noise = Noise(4);
        let mut calibration = calibrated(&mut noise);
        // The site's field, 8.8 µT horizontal and 42.9 µT down, turned level with a few degrees
        // of wobble.
        for step in 0..5_000 {
            let (sin, cos) = trig::sin_cos(step as f32 * 0.5);
            let wobble = noise.vector(0.05);
            let earth = [
                8.8 * cos + 42.9 * wobble[0],
                8.8 * sin + 42.9 * wobble[1],
                -42.9,
            ];
            let jitter = noise.vector(0.5);
            calibration.update(core::array::from_fn(|axis| {
                SITE_OFFSET[axis] + earth[axis] + jitter[axis]
            }));
        }
        assert!(
            distance(calibration.offset(), SITE_OFFSET) < 1.0,
            "{:?}",
            calibration.offset()
        );
        assert!(
            (calibration.radius() - 43.8).abs() < 1.0,
            "{}",
            calibration.radius()
        );
    }

    #[test]
    fn axis_map_permutes_and_flips() {
        let map = AxisMap([(1, 1.0), (0, -1.0), (2, -1.0)]);
        assert_eq!(map.apply([1.0, 2.0, 3.0]), [2.0, -1.0, -3.0]);
    }
}
