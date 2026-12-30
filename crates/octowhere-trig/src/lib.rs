//! Trigonometry and square roots on the FPU. libm takes the first in `f64`, which the board has to
//! emulate, and the second in integers, so `clippy.toml` refuses both.

#![cfg_attr(not(test), no_std)]

use core::f32::consts::FRAC_2_PI;

/// A quarter turn in two parts. The first has few enough bits that its product with a count of up
/// to 128 is exact.
const QUARTER: f32 = f32::from_bits(0x3FC9_0F80);
const QUARTER_REST: f32 = (core::f64::consts::FRAC_PI_2 - QUARTER as f64) as f32;

/// The sine and cosine of an angle in radians, to 1.2e-7 within 32 turns of 0.
#[must_use]
#[expect(
    clippy::excessive_precision,
    reason = "libm's coefficients, as it has them"
)]
pub fn sin_cos(radians: f32) -> (f32, f32) {
    let quarters = (radians * FRAC_2_PI + 0.5_f32.copysign(radians)) as i32;
    let count = quarters as f32;
    let x = (radians - count * QUARTER) - count * QUARTER_REST;
    let z = x * x;
    let sin = -0.166_666_666_416_265_24
        + z * (0.008_333_329_385_889_463
            + z * (-0.000_198_393_348_360_966_32 + z * 0.000_002_718_311_493_989_822));
    let cos = -0.499_999_997_251_031
        + z * (0.041_666_623_323_739_06
            + z * (-0.001_388_676_377_460_993 + z * 0.000_024_390_448_796_277_41));
    let (sin, cos) = (x + x * z * sin, 1.0 + z * cos);
    match quarters & 3 {
        0 => (sin, cos),
        1 => (cos, -sin),
        2 => (-sin, -cos),
        _ => (-cos, sin),
    }
}

#[must_use]
pub fn sin(radians: f32) -> f32 {
    sin_cos(radians).0
}

#[must_use]
pub fn cos(radians: f32) -> f32 {
    sin_cos(radians).1
}

/// The square root of `x`, rounded correctly.
#[must_use]
pub fn sqrt(x: f32) -> f32 {
    #[cfg(target_arch = "xtensa")]
    {
        #[link(name = "gcc")]
        unsafe extern "C" {
            /// On the FPU.
            safe fn __ieee754_sqrtf(x: f32) -> f32;
        }
        __ieee754_sqrtf(x)
    }
    #[cfg(all(target_arch = "arm", target_abi = "eabihf"))]
    {
        let root;
        // SAFETY: it reads one register and writes the other, and the hard-float ABI means there
        // is an FPU.
        unsafe {
            core::arch::asm!(
                "vsqrt.f32 {root}, {x}",
                root = lateout(sreg) root,
                x = in(sreg) x,
                options(pure, nomem, nostack),
            );
        }
        root
    }
    #[cfg(not(any(
        target_arch = "xtensa",
        all(target_arch = "arm", target_abi = "eabihf")
    )))]
    #[expect(clippy::disallowed_methods, reason = "the host's")]
    libm::sqrtf(x)
}

/// The angle in radians whose sine is `x`, which is within `-1.0..=1.0`.
#[must_use]
pub fn asin(x: f32) -> f32 {
    libm::atan2f(x, sqrt((1.0 - x) * (1.0 + x)))
}

/// The length of `(x, y)`, whose square must fit an `f32`.
#[must_use]
pub fn hypot(x: f32, y: f32) -> f32 {
    sqrt(x * x + y * y)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The most `ours` is off `exact` at 400,001 points of `-reach..=reach`.
    fn worst(reach: f32, ours: fn(f32) -> f32, exact: fn(f64) -> f64) -> f64 {
        (-200_000..=200_000)
            .map(|step| step as f32 / 200_000.0 * reach)
            .map(|x| (f64::from(ours(x)) - exact(f64::from(x))).abs())
            .fold(0.0, f64::max)
    }

    #[test]
    fn each_function_is_as_near_as_it_says() {
        let turns = 32.0 * core::f32::consts::TAU;
        for reach in [1.0, 7.0, turns] {
            let (sin, cos) = (worst(reach, sin, f64::sin), worst(reach, cos, f64::cos));
            assert!(sin < 1.2e-7 && cos < 1.2e-7, "{sin:e} {cos:e} to {reach}");
        }
        let asin = worst(1.0, asin, f64::asin);
        assert!(asin < 2.5e-7, "{asin:e}");
    }

    #[test]
    fn right_angles_land_on_the_axes() {
        assert_eq!(sin_cos(0.0), (0.0, 1.0));
        for (degrees, axis) in [
            (90.0, (1.0, 0.0)),
            (-180.0, (0.0, -1.0)),
            (270.0, (-1.0, 0.0)),
        ] {
            let (sin, cos) = sin_cos(f32::to_radians(degrees));
            assert!(
                (sin - axis.0).abs() < 2e-7 && (cos - axis.1).abs() < 2e-7,
                "{degrees}"
            );
        }
    }
}
