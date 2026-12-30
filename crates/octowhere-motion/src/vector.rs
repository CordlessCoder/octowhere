//! The vector arithmetic the compass and the fusion share.

use octowhere_trig as trig;

use crate::compass::Vec3;

/// The least the top edge's level part, a fraction of it, may be to have a heading.
const LEAST_LEVEL: f32 = 0.2;

pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn length(v: Vec3) -> f32 {
    trig::sqrt(dot(v, v))
}

/// `None` when `v` is too short to have a direction.
pub fn normalize(v: Vec3) -> Option<Vec3> {
    let length = length(v);
    (length > 1e-6).then(|| v.map(|c| c / length))
}

/// Degrees clockwise from north, in `0.0..360.0`, to a unit vector with these parts to the east
/// and north. `None` when it points too nearly straight up or down to have a heading.
pub fn heading_deg(east: f32, north: f32) -> Option<f32> {
    (trig::sqrt(east * east + north * north) > LEAST_LEVEL).then(|| {
        let degrees = libm::atan2f(east, north).to_degrees();
        if degrees < 0.0 {
            degrees + 360.0
        } else {
            degrees
        }
    })
}
