//! Antialiased strokes for the 2026-10-04 screens' symbols and rims: straight segments with
//! round ends, and arcs of a circle. Each pixel takes the most coverage any part of one stroke
//! gives it, so joints are not drawn twice.
//!
//! The board has no fast square root or division, and the member face draws all of its grid and
//! ring through here at each degree it turns. So each row first works out which columns a stroke
//! can cover, from its edges, and only those are measured. `tests::plain` measures every pixel
//! instead, and the tests hold the two to the same bytes.

use core::ops::Range;

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};

use crate::chrome::{Color, CoverageTarget};

/// Positions and widths in quarter pixels, so that a stroke can be scaled without rounding it to
/// whole pixels.
pub const QUARTER: f32 = 4.0;

/// The widest stroke a row of coverage is kept for.
const ROW: usize = crate::board::LCD_WIDTH as usize;

/// How much wider than its coverage a stroke's columns are taken, in pixels across it, for the
/// rounding in where its edges cross a row.
const SLACK: f32 = 0.01;

/// The longest run, in pixels, that is drawn without asking first whether it shows: the target
/// clips it for about what asking costs.
const SHORT: i32 = 8;

/// A path of straight segments through `points`, in quarter pixels, `width` quarter pixels wide.
/// A list's paths hold at most six points, and this takes up to nine.
pub fn draw_path<D: CoverageTarget<Color = Color>>(
    points: &[(i16, i16)],
    width: u8,
    color: Color,
    target: &mut D,
) {
    let full = f32::from(width) / QUARTER / 2.0 + 0.5;
    let Some(bounds) = path_bounds(points, width) else {
        return;
    };
    if !target.visible(&bounds) {
        return;
    }
    let area = Area::new(bounds, target);
    let mut row = [0u8; ROW];
    if let &[a, b] = points {
        // A line alone has one run a row, and the member face's grid has thousands of them.
        let segment = Segment::new(pixels(a), pixels(b), full);
        for y in area.rows() {
            let run = segment.columns(y).and_then(|run| area.clip(run));
            let Some(run) = run.filter(|run| shows(target, run, y)) else {
                continue;
            };
            let cells = &mut row[..run.len()];
            segment.cover((run.start, y), full, cells, |cell, level| *cell = level);
            target.blend_row(run.start, y, cells, color);
        }
        return;
    }
    // Filled in place, where collecting builds a second one on the stack.
    let mut segments: heapless::Vec<Segment, 8> = heapless::Vec::new();
    segments.extend(
        points
            .windows(2)
            .map(|pair| Segment::new(pixels(pair[0]), pixels(pair[1]), full)),
    );
    for y in area.rows() {
        let columns = |segment: &Segment| segment.columns(y).and_then(|run| area.clip(run));
        let Some(run) = hull(segments.iter().filter_map(columns)) else {
            continue;
        };
        if !shows(target, &run, y) {
            continue;
        }
        let cells = &mut row[..run.len()];
        cells.fill(0);
        for segment in &segments {
            let Some(columns) = columns(segment) else {
                continue;
            };
            let from = (columns.start - run.start) as usize;
            let cells = &mut cells[from..from + columns.len()];
            segment.cover((columns.start, y), full, cells, |cell, level| {
                *cell = level.max(*cell);
            });
        }
        target.blend_row(run.start, y, cells, color);
    }
}

/// A segment from `a`, `length` long in the unit direction `u`, with the pixels that may lie
/// within its reach.
struct Segment {
    a: (f32, f32),
    u: (f32, f32),
    length: f32,
    /// The rows and columns of the box around it, its reach included.
    rows: Range<i32>,
    columns: Range<i32>,
    /// The band within reach of its line: where its middle crosses the first row's centre, how
    /// far that moves for each row down, and half the width a row cuts from the band. In
    /// [`FINE`] parts of a pixel.
    middle: i32,
    slope: i32,
    half: i32,
}

/// The parts of a pixel a segment's band is worked out in, so that a row's columns take a few
/// integer steps. Over the panel's rows the slope's rounding adds up to under half of [`SLACK`].
const FINE: f32 = 65_536.0;
const FINE_BITS: u32 = 16;

impl Segment {
    fn new(a: (f32, f32), b: (f32, f32), reach: f32) -> Self {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = distance(dx, dy);
        let u = if length > 0.0 {
            (dx / length, dy / length)
        } else {
            (0.0, 0.0)
        };
        let reach = reach + SLACK;
        let rows = centres(a.1.min(b.1) - reach, a.1.max(b.1) + reach);
        // A segment too near level cuts no row in less than its own length.
        let (middle, slope, half) = if u.1.abs() > 1e-3 {
            let slope = u.0 / u.1;
            let middle = a.0 + (rows.start as f32 + 0.5 - a.1) * slope;
            (middle, slope, reach / u.1.abs())
        } else {
            (0.0, 0.0, 8_192.0)
        };
        Self {
            a,
            u,
            length,
            columns: centres(a.0.min(b.0) - reach, a.0.max(b.0) + reach),
            rows,
            middle: (middle * FINE) as i32,
            slope: (slope * FINE) as i32,
            half: (half * FINE) as i32,
        }
    }

    /// The columns whose centres may lie within reach of the segment on row `y`.
    fn columns(&self, y: i32) -> Option<Range<i32>> {
        if !self.rows.contains(&y) {
            return None;
        }
        let middle = self.middle + self.slope * (y - self.rows.start);
        // The first centre at or past the band's left edge, and past the last before its right.
        const CENTRE: i32 = 1 << (FINE_BITS - 1);
        let start = (middle - self.half + CENTRE - 1) >> FINE_BITS;
        let end = (middle + self.half + CENTRE) >> FINE_BITS;
        Some(start.max(self.columns.start)..end.min(self.columns.end))
    }

    /// Gives `put` the segment's coverage in each of `cells`, the row `y` from column `x`: `full`
    /// on its line, falling by one each pixel away from it.
    #[inline(always)]
    fn cover(&self, (x, y): (i32, i32), full: f32, cells: &mut [u8], put: impl Fn(&mut u8, u8)) {
        let first = x as f32 + 0.5 - self.a.0;
        let py = y as f32 + 0.5 - self.a.1;
        let beside = |px: f32| {
            let along = px * self.u.0 + py * self.u.1;
            along > 0.0 && along < self.length
        };
        let mut px = first;
        // Between two pixels beside the segment every pixel is, and needs no root.
        if beside(first) && beside(first + (cells.len() as i32 - 1) as f32) {
            let across = py * self.u.0;
            for cell in cells {
                put(cell, level(full - (px * self.u.1 - across).abs()));
                px += 1.0;
            }
        } else {
            for cell in cells {
                put(cell, level(full - self.distance(px, py)));
                px += 1.0;
            }
        }
    }

    /// The distance from the point `(px, py)` from `a`: across the segment where it lies beside
    /// it, and to the nearer end past it.
    fn distance(&self, px: f32, py: f32) -> f32 {
        let along = px * self.u.0 + py * self.u.1;
        if along <= 0.0 {
            distance(px, py)
        } else if along >= self.length {
            distance(px - self.u.0 * self.length, py - self.u.1 * self.length)
        } else {
            (px * self.u.1 - py * self.u.0).abs()
        }
    }
}

/// The polygon through `points`, in quarter pixels, filled. It takes up to eight points.
pub fn fill_polygon<D: CoverageTarget<Color = Color>>(
    points: &[(i16, i16)],
    color: Color,
    target: &mut D,
) {
    let Some(bounds) = path_bounds(points, 0) else {
        return;
    };
    if !target.visible(&bounds) {
        return;
    }
    let area = Area::new(bounds, target);
    // Half a pixel from every edge a pixel is all in or all out.
    let mut edges: heapless::Vec<_, 8> = heapless::Vec::new();
    edges.extend(
        points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(&a, &b)| {
                let (a, b) = (pixels(a), pixels(b));
                (a, b, Segment::new(a, b, 0.5))
            }),
    );
    let mut row = [0u8; ROW];
    for y in area.rows() {
        let centre = y as f32 + 0.5;
        // Each edge near the row: the columns near it, and where the row crosses it, if it does.
        let near: heapless::Vec<_, 8> = edges
            .iter()
            .filter_map(|(a, b, segment)| {
                let crossing = if (a.1 > centre) != (b.1 > centre) {
                    Some(a.0 + (centre - a.1) / (b.1 - a.1) * (b.0 - a.0))
                } else {
                    None
                };
                Some((a, b, segment.columns(y)?, crossing))
            })
            .collect();
        let run = hull(near.iter().map(|(_, _, columns, _)| columns.clone()));
        let Some(run) = run.and_then(|run| area.clip(run)) else {
            continue;
        };
        if !shows(target, &run, y) {
            continue;
        }
        let cells = &mut row[..run.len()];
        for (cell, column) in cells.iter_mut().zip(run.clone()) {
            let x = column as f32 + 0.5;
            let mut inside = false;
            let mut nearest = f32::MAX;
            for (a, b, columns, crossing) in &near {
                inside ^= crossing.is_some_and(|crossing| x < crossing);
                if columns.contains(&column) {
                    nearest = nearest.min(to_segment((x, centre), **a, **b));
                }
            }
            *cell = level(if inside { nearest } else { -nearest } + 0.5);
        }
        target.blend_row(run.start, y, cells, color);
    }
}

/// The pixels [`draw_path`] may touch.
#[must_use]
pub fn path_bounds(points: &[(i16, i16)], width: u8) -> Option<Rectangle> {
    let reach = i32::from(width) / 8 + 2;
    let xs = points.iter().map(|&(x, _)| i32::from(x) / 4);
    let ys = points.iter().map(|&(_, y)| i32::from(y) / 4);
    let (left, right) = (xs.clone().min()?, xs.max()?);
    let (top, bottom) = (ys.clone().min()?, ys.max()?);
    Some(Rectangle::new(
        Point::new(left - reach, top - reach),
        Size::new(
            (right - left + 2 * reach + 1) as u32,
            (bottom - top + 2 * reach + 1) as u32,
        ),
    ))
}

/// The arc of the circle about `center`, `radius` quarter pixels to the middle of its `width`,
/// from `from` to `to` tenths of a degree clockwise from the right.
///
/// The centre is a pixel's corner, so a pixel's distance from it is also that of its mirror
/// images left, right, above and below, and one quarter's coverage serves all four.
pub fn draw_arc<D: CoverageTarget<Color = Color>>(
    center: Point,
    radius: u16,
    width: u8,
    (from, to): (i16, i16),
    color: Color,
    target: &mut D,
) {
    let bounds = arc_bounds(center, radius, width, (from, to));
    if !target.visible(&bounds) {
        return;
    }
    let area = Area::new(bounds, target);
    let radius = f32::from(radius) / QUARTER;
    let full = f32::from(width) / QUARTER / 2.0 + 0.5;
    let (inner, outer) = ((radius - full).max(0.0), radius + full);
    let sweep = Sweep::new((from, to), inner);
    let widest = (area.right - center.x).max(center.x - area.left);
    // Rows `k` below and above the centre, from the nearest to it that the arc's box holds.
    let first = (area.top - center.y).max(center.y - area.bottom).max(0);
    let last = (area.bottom - center.y).max(center.y - area.top);
    let mut row = [0u8; ROW];
    for k in first..last {
        let dy = k as f32 + 0.5;
        if dy >= outer {
            break;
        }
        let far = libm::sqrtf(outer * outer - dy * dy);
        let near = if dy < inner {
            libm::sqrtf(inner * inner - dy * dy)
        } else {
            0.0
        };
        let columns = centres(near - SLACK, far + SLACK);
        let columns = columns.start.max(0)..columns.end.min(widest).min(ROW as i32);
        if columns.is_empty() {
            continue;
        }
        let ends = (columns.start as f32 + 0.5, columns.end as f32 - 0.5);
        // The run right of the centre and its mirror left of it, on the row below the centre and
        // the row above.
        let place = |side: f32, y: i32, dy: f32| {
            if (area.top..area.bottom).contains(&y) {
                sweep.place((side * ends.0, dy), (side * ends.1, dy))
            } else {
                Place::Outside
            }
        };
        let rows = [(center.y + k, dy), (center.y - 1 - k, -dy)];
        let sides = [1.0, -1.0].map(|side| rows.map(|(y, dy)| place(side, y, dy)));
        let start = |right: bool| {
            if right {
                center.x + columns.start
            } else {
                center.x - columns.end
            }
        };
        let radial = |dx: f32| {
            let distance = distance(dx, dy);
            (full - (distance - radius).abs(), distance)
        };
        let cells = &mut row[..columns.len()];
        if sides.as_flattened().contains(&Place::Within) {
            let mut dx = ends.0;
            for cell in cells.iter_mut() {
                *cell = level(radial(dx).0);
                dx += 1.0;
            }
            for (places, right) in sides.iter().zip([true, false]) {
                if !right {
                    cells.reverse();
                }
                for (&place, (y, _)) in places.iter().zip(rows) {
                    if place == Place::Within {
                        target.blend_row(start(right), y, cells, color);
                    }
                }
            }
        }
        // The runs an end of the arc falls in.
        for (places, right) in sides.iter().zip([true, false]) {
            for (&place, (y, dy)) in places.iter().zip(rows) {
                if place != Place::Across {
                    continue;
                }
                let mut dx = (start(right) - center.x) as f32 + 0.5;
                for cell in cells.iter_mut() {
                    let (cover, distance) = radial(dx);
                    *cell = if cover > 0.0 {
                        level(cover.min(1.0) * sweep.cover((dx, dy), distance))
                    } else {
                        0
                    };
                    dx += 1.0;
                }
                target.blend_row(start(right), y, cells, color);
            }
        }
    }
}

/// Where pixels lie against an arc's two ends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Place {
    /// All a pixel or more inside both ends.
    Within,
    /// All a pixel or more past them.
    Outside,
    /// Neither, so each pixel's angle decides.
    Across,
}

/// The angles an arc sweeps, about its centre.
struct Sweep {
    /// The middle of it and half its extent, in radians.
    middle: f32,
    half: f32,
    /// The directions of its two ends.
    from: (f32, f32),
    to: (f32, f32),
    /// More than half a turn, so that being past one end does not put a pixel outside.
    wide: bool,
    /// So far past a whole turn that it has no ends.
    whole: bool,
}

impl Sweep {
    /// The sweep between two angles in tenths of a degree, of an arc no nearer its centre than
    /// `inner` pixels.
    fn new((from, to): (i16, i16), inner: f32) -> Self {
        use core::f32::consts::PI;
        let (start, end) = (
            f32::from(from).to_radians() / 10.0,
            f32::from(to).to_radians() / 10.0,
        );
        let (middle, half) = ((start + end) / 2.0, (end - start) / 2.0);
        let direction = |angle: f32| {
            let (sin, cos) = libm::sincosf(angle);
            (cos, sin)
        };
        let whole = (half - PI) * inner >= 0.5 + SLACK;
        let (from, to) = if whole {
            ((1.0, 0.0), (1.0, 0.0))
        } else if half >= PI {
            // Its ends pass each other, and only a pixel opposite its middle is near them.
            let seam = direction(middle + PI);
            (seam, seam)
        } else {
            (direction(start), direction(end))
        };
        Self {
            middle,
            half,
            from,
            to,
            wide: half > PI / 2.0,
            whole,
        }
    }

    /// Where the pixels from `a` to `b` on one row lie, given from the centre.
    fn place(&self, a: (f32, f32), b: (f32, f32)) -> Place {
        if self.whole {
            return Place::Within;
        }
        // How far clockwise of the first end's line, and anticlockwise of the last end's. Each is
        // linear along the row, so between two pixels past a line every pixel is.
        let after = [a, b].map(|p| self.from.0 * p.1 - self.from.1 * p.0);
        let before = [a, b].map(|p| self.to.1 * p.0 - self.to.0 * p.1);
        let inside = |far: [f32; 2]| far[0] > 1.0 && far[1] > 1.0;
        let outside = |far: [f32; 2]| far[0] < -1.0 && far[1] < -1.0;
        let (within, out) = if self.wide {
            (
                inside(after) || inside(before),
                outside(after) && outside(before),
            )
        } else {
            (
                inside(after) && inside(before),
                outside(after) || outside(before),
            )
        };
        if within {
            Place::Within
        } else if out {
            Place::Outside
        } else {
            Place::Across
        }
    }

    /// How much of the pixel at `p` from the centre, `distance` from it, lies between the ends.
    fn cover(&self, p: (f32, f32), distance: f32) -> f32 {
        match self.place(p, p) {
            Place::Within => return 1.0,
            Place::Outside => return 0.0,
            Place::Across => {}
        }
        // The angle from the arc's middle, so that the arc may cross the right without a seam.
        let mut angle = libm::atan2f(p.1, p.0) - self.middle;
        while angle > core::f32::consts::PI {
            angle -= core::f32::consts::TAU;
        }
        while angle < -core::f32::consts::PI {
            angle += core::f32::consts::TAU;
        }
        ((self.half - angle.abs()) * distance + 0.5).clamp(0.0, 1.0)
    }
}

/// The pixels [`draw_arc`] may touch.
#[must_use]
pub fn arc_bounds(center: Point, radius: u16, width: u8, (from, to): (i16, i16)) -> Rectangle {
    let outer = (f32::from(radius) + f32::from(width) / 2.0) / QUARTER + 1.0;
    let inner = ((f32::from(radius) - f32::from(width) / 2.0) / QUARTER - 1.0).max(0.0);
    let mut corners = [(f32::MAX, f32::MAX), (f32::MIN, f32::MIN)];
    let mut take = |(cos, sin): (f32, f32), reach: f32| {
        let (x, y) = (cos * reach, sin * reach);
        corners[0] = (corners[0].0.min(x), corners[0].1.min(y));
        corners[1] = (corners[1].0.max(x), corners[1].1.max(y));
    };
    for end in [from, to] {
        let (sin, cos) = libm::sincosf((f32::from(end) / 10.0).to_radians());
        take((cos, sin), outer);
        take((cos, sin), inner);
    }
    // Between its ends an arc reaches farthest where it crosses an axis.
    let (from, to) = (i32::from(from), i32::from(to));
    for quarter in from.div_euclid(900) + 1..=to.div_euclid(900) {
        let axis = match quarter.rem_euclid(4) {
            0 => (1.0, 0.0),
            1 => (0.0, 1.0),
            2 => (-1.0, 0.0),
            _ => (0.0, -1.0),
        };
        take(axis, outer);
    }
    let left = floor(corners[0].0) - 1;
    let top = floor(corners[0].1) - 1;
    let right = ceil(corners[1].0) + 1;
    let bottom = ceil(corners[1].1) + 1;
    Rectangle::new(
        center + Point::new(left, top),
        Size::new((right - left) as u32, (bottom - top) as u32),
    )
}

/// The part of a stroke's box that its target holds, no wider than a row of coverage.
struct Area {
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

impl Area {
    fn new<D: CoverageTarget>(bounds: Rectangle, target: &D) -> Self {
        let held = bounds.intersection(&target.bounding_box());
        let (left, top) = (held.top_left.x, held.top_left.y);
        Self {
            left,
            right: left + held.size.width.min(ROW as u32) as i32,
            top,
            bottom: top + held.size.height as i32,
        }
    }

    fn rows(&self) -> Range<i32> {
        self.top..self.bottom
    }

    /// The columns of `run` it holds, if any.
    fn clip(&self, run: Range<i32>) -> Option<Range<i32>> {
        let run = run.start.max(self.left)..run.end.min(self.right);
        (!run.is_empty()).then_some(run)
    }
}

/// The least run that holds every one of `runs`.
fn hull(runs: impl Iterator<Item = Range<i32>>) -> Option<Range<i32>> {
    runs.reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))
}

/// Whether any of the columns `run` of row `y` may show, asked only of a run long enough for the
/// answer to be worth it.
fn shows<D: CoverageTarget>(target: &D, run: &Range<i32>, y: i32) -> bool {
    let width = run.end - run.start;
    width <= SHORT
        || target.visible(&Rectangle::new(
            Point::new(run.start, y),
            Size::new(width as u32, 1),
        ))
}

/// The columns whose centres lie from `left` to `right`.
fn centres(left: f32, right: f32) -> Range<i32> {
    ceil(left - 0.5)..floor(right - 0.5) + 1
}

/// A point in pixels, from quarter pixels.
fn pixels((x, y): (i16, i16)) -> (f32, f32) {
    (f32::from(x) / QUARTER, f32::from(y) / QUARTER)
}

/// `coverage`, held to `0.0..=1.0`, as a byte: what libm's `roundf` gives, in one conversion.
fn level(coverage: f32) -> u8 {
    // Short of a half by the least that keeps a value just under one from being carried up. The
    // conversion holds what falls outside a byte to its ends.
    const HALF: f32 = 0.5 - 0.25 * f32::EPSILON;
    (coverage * 255.0 + HALF) as u8
}

/// `value` rounded down, for coordinates. libm's `floorf` works on the bits.
fn floor(value: f32) -> i32 {
    let whole = value as i32;
    whole - i32::from(whole as f32 > value)
}

/// `value` rounded up, as [`floor`].
fn ceil(value: f32) -> i32 {
    -floor(-value)
}

/// The distance from `p` to the segment from `a` to `b`.
fn to_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let t = if length == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length).clamp(0.0, 1.0)
    };
    distance(p.0 - (a.0 + t * dx), p.1 - (a.1 + t * dy))
}

/// The length of `(x, y)`. libm's `hypotf` works in `f64`, which this core emulates.
fn distance(x: f32, y: f32) -> f32 {
    libm::sqrtf(x * x + y * y)
}

#[cfg(test)]
mod tests {
    use embedded_graphics::prelude::PointsIter;

    use super::*;
    use crate::chrome::{self, FB};

    /// Each stroke with every pixel of its box measured, as the reference for the bytes.
    mod plain {
        use super::*;

        fn fill(bounds: Rectangle, fb: &mut FB, coverage: impl Fn(f32, f32) -> f32) {
            for point in bounds.intersection(&chrome::DISPLAY_BBOX).points() {
                let cover = coverage(point.x as f32 + 0.5, point.y as f32 + 0.5);
                let level = libm::roundf(cover.clamp(0.0, 1.0) * 255.0) as u8;
                fb.blend_pixel(point, level, chrome::WHITE);
            }
        }

        pub fn path(points: &[(i16, i16)], width: u8, fb: &mut FB) {
            let full = f32::from(width) / QUARTER / 2.0 + 0.5;
            let segments: alloc::vec::Vec<_> = points
                .windows(2)
                .map(|pair| Segment::new(pixels(pair[0]), pixels(pair[1]), full))
                .collect();
            fill(path_bounds(points, width).unwrap(), fb, |x, y| {
                segments
                    .iter()
                    .map(|segment| full - segment.distance(x - segment.a.0, y - segment.a.1))
                    .fold(0.0, f32::max)
            });
        }

        pub fn polygon(points: &[(i16, i16)], fb: &mut FB) {
            let edges = || points.iter().zip(points.iter().cycle().skip(1));
            fill(path_bounds(points, 0).unwrap(), fb, |x, y| {
                let mut inside = false;
                let mut nearest = f32::MAX;
                for (&a, &b) in edges() {
                    let (a, b) = (pixels(a), pixels(b));
                    if (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0) {
                        inside = !inside;
                    }
                    nearest = nearest.min(to_segment((x, y), a, b));
                }
                if inside { nearest + 0.5 } else { 0.5 - nearest }
            });
        }

        pub fn arc(center: Point, radius: u16, width: u8, (from, to): (i16, i16), fb: &mut FB) {
            use core::f32::consts::{PI, TAU};
            let full = f32::from(width) / QUARTER / 2.0 + 0.5;
            let radius = f32::from(radius) / QUARTER;
            let radians = |tenths: i16| f32::from(tenths).to_radians() / 10.0;
            let (from, to) = (radians(from), radians(to));
            let middle = (from + to) / 2.0;
            fill(chrome::DISPLAY_BBOX, fb, |x, y| {
                let (dx, dy) = (x - center.x as f32, y - center.y as f32);
                let distance = distance(dx, dy);
                let mut angle = libm::atan2f(dy, dx) - middle;
                while angle > PI {
                    angle -= TAU;
                }
                while angle < -PI {
                    angle += TAU;
                }
                let along = ((to - from) / 2.0 - angle.abs()) * distance + 0.5;
                (full - (distance - radius).abs()).clamp(0.0, 1.0) * along.clamp(0.0, 1.0)
            });
        }
    }

    /// A repeatable stream of numbers in `0..below`.
    struct Numbers(u32);

    impl Numbers {
        fn next(&mut self, below: i32) -> i16 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((u64::from(self.0) * below as u64) >> 32) as i16
        }
    }

    #[track_caller]
    fn same(drawn: &FB, plain: &FB, what: &dyn core::fmt::Debug) {
        let differing = chrome::DISPLAY_BBOX
            .points()
            .find(|&point| drawn.pixel(point) != plain.pixel(point));
        assert_eq!(differing, None, "{what:?}");
    }

    #[test]
    fn a_path_has_the_coverage_of_every_pixel_measured() {
        let mut numbers = Numbers(1);
        for round in 0..400 {
            // Alone or joined, across the panel and past its edges, level, upright and near both.
            let mut points = [(0, 0); 6];
            let (spread, count) = (if round % 2 == 0 { 2_000 } else { 120 }, 2 + round % 5);
            for point in &mut points {
                *point = (
                    numbers.next(spread) + 400 - spread as i16 / 16,
                    numbers.next(spread) - 60,
                );
            }
            match round % 7 {
                0 => points[1] = (points[1].0, points[0].1 + numbers.next(9) - 4),
                1 => points[1] = (points[0].0 + numbers.next(9) - 4, points[1].1),
                2 => points[1] = points[0],
                _ => {}
            }
            let (points, width) = (&points[..count], 1 + numbers.next(16) as u8);
            let (mut drawn, mut plain) = (FB::boxed(), FB::boxed());
            draw_path(points, width, chrome::WHITE, &mut *drawn);
            plain::path(points, width, &mut plain);
            same(&drawn, &plain, &(points, width));
        }
    }

    #[test]
    fn a_polygon_has_the_coverage_of_every_pixel_measured() {
        let mut numbers = Numbers(2);
        for round in 0..300 {
            let spread = if round % 2 == 0 { 1_900 } else { 130 };
            let points: [_; 5] =
                core::array::from_fn(|_| (numbers.next(spread) + 20, numbers.next(spread) - 20));
            let points = &points[..3 + round % 3];
            let (mut drawn, mut plain) = (FB::boxed(), FB::boxed());
            fill_polygon(points, chrome::WHITE, &mut *drawn);
            plain::polygon(points, &mut plain);
            same(&drawn, &plain, &points);
        }
    }

    #[test]
    fn an_arc_has_the_coverage_of_every_pixel_measured() {
        let mut numbers = Numbers(3);
        for round in 0..300 {
            let radius = 20 + numbers.next(930) as u16;
            let width = 1 + numbers.next(if round % 4 == 0 { 120 } else { 14 }) as u8;
            let width = width.min((radius / 2) as u8);
            let from = numbers.next(3_600) - 1_800;
            // Slivers, any arc, half turns, and whole ones with their ends meeting or past.
            let extent = match round % 6 {
                0 => numbers.next(30),
                1 => 1_800 + numbers.next(5) - 2,
                2 => 3_590 + numbers.next(40),
                _ => numbers.next(3_600),
            };
            let center = if round % 5 == 0 {
                Point::new(numbers.next(466).into(), numbers.next(466).into())
            } else {
                Point::new(233, 233)
            };
            let span = (from, from + extent);
            let (mut drawn, mut plain) = (FB::boxed(), FB::boxed());
            draw_arc(center, radius, width, span, chrome::WHITE, &mut *drawn);
            plain::arc(center, radius, width, span, &mut plain);
            same(&drawn, &plain, &(center, radius, width, span));
        }
    }

    fn lit(fb: &FB, x: i32, y: i32) -> bool {
        fb.pixel(Point::new(x, y)) != Some(chrome::BLACK)
    }

    #[test]
    fn a_path_covers_its_segment_and_nothing_far_from_it() {
        let mut fb = FB::boxed();
        let q = |v: i16| v * 4;
        draw_path(
            &[(q(10), q(10)), (q(30), q(10))],
            4,
            chrome::WHITE,
            &mut *fb,
        );
        assert!(lit(&fb, 20, 10));
        assert!(!lit(&fb, 20, 14));
        assert!(!lit(&fb, 40, 10));
    }

    #[test]
    fn the_unread_arc_lies_across_the_bottom() {
        let mut fb = FB::boxed();
        draw_arc(
            Point::new(233, 233),
            230 * 4,
            12,
            (800, 1000),
            chrome::WHITE,
            &mut *fb,
        );
        assert!(lit(&fb, 233, 463));
        assert!(!lit(&fb, 233, 455));
        assert!(!lit(&fb, 300, 455));
        let bounds = arc_bounds(Point::new(233, 233), 230 * 4, 12, (800, 1000));
        assert!(bounds.contains(Point::new(193, 459)));
        assert!(bounds.contains(Point::new(273, 459)));
    }

    #[test]
    fn a_polygon_fills_its_inside_and_keeps_its_notch() {
        let mut fb = FB::boxed();
        let q = |x: i16, y: i16| (x * 4, y * 4);
        // The member face's heading arrow.
        fill_polygon(
            &[q(233, 214), q(225, 247), q(233, 242), q(241, 247)],
            chrome::WHITE,
            &mut *fb,
        );
        assert!(lit(&fb, 232, 230));
        assert!(lit(&fb, 227, 244));
        assert!(!lit(&fb, 232, 245), "the notch stays open");
        assert!(!lit(&fb, 222, 230));
    }

    #[test]
    fn an_arc_may_cross_the_right() {
        let mut fb = FB::boxed();
        draw_arc(
            Point::new(233, 233),
            225 * 4,
            4,
            (-410, 410),
            chrome::WHITE,
            &mut *fb,
        );
        assert!(lit(&fb, 458, 233));
        assert!(!lit(&fb, 233, 8));
    }
}
