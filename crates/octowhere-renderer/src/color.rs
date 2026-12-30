use embedded_graphics::{
    pixelcolor::{Gray8, Rgb565, Rgb888},
    prelude::{GrayColor, RgbColor},
};

/// Each channel scaled to the format's depth and rounded down, in integers, for a drawing
/// that calls this as it draws.
#[must_use]
pub const fn color_from_rgb(r: u8, g: u8, b: u8) -> Rgb565 {
    const fn scale(c: u8, max: u8) -> u8 {
        (c as u16 * max as u16 / 255) as u8
    }
    Rgb565::new(
        scale(r, Rgb565::MAX_R),
        scale(g, Rgb565::MAX_G),
        scale(b, Rgb565::MAX_B),
    )
}

const fn unhex(hex: u8) -> u8 {
    match hex {
        b'0'..=b'9' => hex - b'0',
        b'a'..=b'f' => hex - (b'a' - 10),
        b'A'..=b'F' => hex - (b'A' - 10),
        _ => panic!("Not a valid hex digit"),
    }
}

/// A colour written as `#rrggbb`.
#[must_use]
pub const fn color_from_hex(hex: &str) -> Rgb565 {
    let hex = hex.as_bytes();
    assert!(matches!(hex[0], b'#'), "Hex color must start with a #");
    match hex.len() {
        7 => color_from_rgb(
            unhex(hex[1]) * 16 + unhex(hex[2]),
            unhex(hex[3]) * 16 + unhex(hex[4]),
            unhex(hex[5]) * 16 + unhex(hex[6]),
        ),
        _ => unreachable!(),
    }
}

#[inline]
const fn lerp_u8(a: u8, b: u8, factor: u8) -> u8 {
    // `>> 8` with a +255 bias stands in for `/ 255`: it matches the floor division or exceeds it
    // by one, and factors 0 and 255 return `a` and `b` exactly.
    ((a as u16 * (u8::MAX - factor) as u16 + b as u16 * factor as u16 + u8::MAX as u16) >> 8) as u8
}

pub trait RgbColorExt {
    fn lerp(&self, other: &Self, factor: u8) -> Self;
}

impl RgbColorExt for Rgb888 {
    #[inline]
    fn lerp(&self, other: &Self, factor: u8) -> Self {
        let r = lerp_u8(self.r(), other.r(), factor);
        let g = lerp_u8(self.g(), other.g(), factor);
        let b = lerp_u8(self.b(), other.b(), factor);
        Self::new(r, g, b)
    }
}
impl RgbColorExt for Rgb565 {
    #[inline]
    fn lerp(&self, other: &Self, factor: u8) -> Self {
        let r = lerp_u8(self.r(), other.r(), factor);
        let g = lerp_u8(self.g(), other.g(), factor);
        let b = lerp_u8(self.b(), other.b(), factor);
        Self::new(r, g, b)
    }
}
impl RgbColorExt for Gray8 {
    #[inline]
    fn lerp(&self, other: &Self, factor: u8) -> Self {
        let luma = lerp_u8(self.luma(), other.luma(), factor);
        Self::new(luma)
    }
}
