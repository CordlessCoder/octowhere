//! A framebuffer of any size, holding pixels in the panel's byte order.

use alloc::boxed::Box;
use core::marker::PhantomData;

use embedded_graphics::{
    pixelcolor::{
        Gray8, Rgb565, Rgb888,
        raw::{RawU16, ToBytes},
    },
    prelude::*,
    primitives::Rectangle,
};

use crate::{
    RgbColorExt,
    target::{CoverageTarget, clip_row},
};

/// A colour type a framebuffer can store, as big-endian bytes.
pub trait PixelFormat: ToBytes + PixelColor + RgbColorExt
where
    Self::Bytes: AsRef<[u8]>,
{
    const BYTES_PER_PIXEL: usize;
}

impl PixelFormat for Rgb888 {
    const BYTES_PER_PIXEL: usize = 3;
}

impl PixelFormat for Rgb565 {
    const BYTES_PER_PIXEL: usize = 2;
}

impl PixelFormat for Gray8 {
    const BYTES_PER_PIXEL: usize = 1;
}

/// The most `fill_buf_repeat` copies at once. Each copy reads from the start of `buf`, so a small
/// source stays in cache while a large destination, such as a PSRAM framebuffer, is written.
const REPEAT_BLOCK: usize = 256;

/// Writes `data` into `buf` `n` times over and returns the part written.
#[inline]
pub fn fill_buf_repeat<'b>(buf: &'b mut [u8], data: &[u8], n: usize) -> &'b mut [u8] {
    let bytes = data.len() * n;
    let buf = &mut buf[..bytes];
    if bytes == 0 {
        return buf;
    }
    buf[..data.len()].copy_from_slice(data);
    // Whole copies of `data`, so every copy lands in phase.
    let block = REPEAT_BLOCK.max(data.len()) / data.len() * data.len();
    let mut filled = data.len();
    while filled < bytes {
        let len = filled.min(block).min(bytes - filled);
        buf.copy_within(..len, filled);
        filled += len;
    }
    buf
}

#[repr(align(64))]
#[repr(C)]
#[derive(Clone)]
pub struct Framebuffer<const N: usize, const WIDTH: usize, const HEIGHT: usize, C: PixelFormat>
where
    <C as embedded_graphics::pixelcolor::raw::ToBytes>::Bytes: core::convert::AsRef<[u8]>,
{
    buf: [u8; N],
    color: PhantomData<C>,
}

/// Uses word stores for the aligned middle to fill 2-byte pixels faster.
fn fill_pairs(bytes: &mut [u8], pixel: [u8; 2]) {
    // SAFETY: every bit pattern is a valid `u32`, so viewing aligned bytes as words is sound.
    let (head, words, tail) = unsafe { bytes.align_to_mut::<u32>() };
    // `word` repeats the slice's bytes as they fall from the end of the head, so the head matches
    // its last bytes and the tail its first.
    let lead = if head.len() % 2 == 0 {
        pixel
    } else {
        [pixel[1], pixel[0]]
    };
    let word = [lead[0], lead[1], lead[0], lead[1]];
    head.copy_from_slice(&word[4 - head.len()..]);
    words.fill(u32::from_ne_bytes(word));
    tail.copy_from_slice(&word[..tail.len()]);
}

/// Calculates the required buffer size.
///
/// This function is a workaround for current limitations in Rust const generics.
/// It can be used to calculate the `N` parameter based on the size and color type of the framebuffer.
pub const fn buffer_size<C: PixelFormat>(width: usize, height: usize) -> usize
where
    <C as embedded_graphics::pixelcolor::raw::ToBytes>::Bytes: core::convert::AsRef<[u8]>,
{
    width * height * C::BYTES_PER_PIXEL
}

impl<const N: usize, const WIDTH: usize, const HEIGHT: usize, C: PixelFormat>
    Framebuffer<N, WIDTH, HEIGHT, C>
where
    <C as embedded_graphics::pixelcolor::raw::ToBytes>::Bytes: core::convert::AsRef<[u8]>,
{
    const BUFFER_SIZE: usize = buffer_size::<C>(WIDTH, HEIGHT);

    /// Static assertion that N is correct.
    // MSRV: remove N when constant generic expressions are stabilized
    const CHECK_N: () = assert!(
        N == Self::BUFFER_SIZE,
        "Invalid N: it must be equal to the output of buffer_size for the given width and height"
    );

    /// A black framebuffer, for a static. Anywhere else it is built on the stack.
    #[expect(
        clippy::new_without_default,
        reason = "a default would be built on the stack"
    )]
    #[must_use]
    pub const fn new() -> Self {
        let _: () = Self::CHECK_N;
        Self {
            buf: [0; N],
            color: PhantomData,
        }
    }

    #[cfg(feature = "allocator-api")]
    #[must_use]
    pub fn alloc<A: core::alloc::Allocator>(alloc: A) -> Box<Self, A> {
        let _: () = Self::CHECK_N;
        // SAFETY: the fields are a byte array and a marker, so all zeroes is a valid value.
        unsafe { Box::new_zeroed_in(alloc).assume_init() }
    }

    /// A black framebuffer on the global heap.
    #[must_use]
    pub fn boxed() -> Box<Self> {
        let _: () = Self::CHECK_N;
        // SAFETY: the fields are a byte array and a marker, so all zeroes is a valid value.
        unsafe { Box::new_zeroed().assume_init() }
    }

    /// Set a single pixel
    ///
    /// PERF: no panic for speed?
    #[inline]
    fn set_pixel(&mut self, x: usize, y: usize, color: C) {
        if x < WIDTH && y < HEIGHT {
            let idx = y * WIDTH + x;
            unsafe {
                self.buf
                    .get_unchecked_mut(idx * C::BYTES_PER_PIXEL..)
                    .get_unchecked_mut(..C::BYTES_PER_PIXEL)
                    .copy_from_slice(color.to_be_bytes().as_ref());
            }
        }
    }

    /// Fill a rectangular region.
    fn fill_rect(&mut self, x: usize, y: usize, w: usize, h: usize, raw: &[u8]) {
        let x_end = (x + w).min(WIDTH);
        let y_end = (y + h).min(HEIGHT);
        for row in y..y_end {
            let start = row * WIDTH + x;
            let end = row * WIDTH + x_end;
            let bytes = &mut self.buf[start * raw.len()..end * raw.len()];
            if let &[first, second] = raw {
                fill_pairs(bytes, [first, second]);
            } else {
                fill_buf_repeat(bytes, raw, end - start);
            }
        }
    }

    /// Get raw buffer for direct access.
    pub fn buffer(&self) -> &[u8] {
        &self.buf
    }

    /// Get mutable raw buffer for direct access (snapshot restore).
    pub fn buffer_mut(&mut self) -> &mut [u8] {
        &mut self.buf
    }
}

impl<const N: usize, const WIDTH: usize, const HEIGHT: usize, C: PixelFormat> OriginDimensions
    for Framebuffer<N, WIDTH, HEIGHT, C>
where
    <C as embedded_graphics::pixelcolor::raw::ToBytes>::Bytes: core::convert::AsRef<[u8]>,
{
    fn size(&self) -> Size {
        Size::new(WIDTH as u32, HEIGHT as u32)
    }
}

impl<const N: usize, const WIDTH: usize, const HEIGHT: usize, C: PixelFormat> DrawTarget
    for Framebuffer<N, WIDTH, HEIGHT, C>
where
    <C as embedded_graphics::pixelcolor::raw::ToBytes>::Bytes: core::convert::AsRef<[u8]>,
{
    type Color = C;
    type Error = core::convert::Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        for Pixel(coord, color) in pixels.into_iter() {
            self.set_pixel(coord.x as usize, coord.y as usize, color);
        }
        Ok(())
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Self::Color) -> Result<(), Self::Error> {
        let area = area.intersection(&Rectangle::new(
            Point::zero(),
            Size::new(WIDTH as u32, HEIGHT as u32),
        ));
        if area.size.width == 0 || area.size.height == 0 {
            return Ok(());
        }
        self.fill_rect(
            area.top_left.x as usize,
            area.top_left.y as usize,
            area.size.width as usize,
            area.size.height as usize,
            color.to_be_bytes().as_ref(),
        );
        Ok(())
    }
}

impl<const N: usize, const WIDTH: usize, const HEIGHT: usize> CoverageTarget
    for Framebuffer<N, WIDTH, HEIGHT, Rgb565>
{
    fn blend_row(&mut self, x: i32, y: i32, coverage: &[u8], color: Rgb565) {
        self.blend_row_with(x, y, coverage, color, |pixel, covered| {
            let under = Rgb565::from(RawU16::new(u16::from_be_bytes([pixel[0], pixel[1]])));
            under.lerp(&color, covered)
        });
    }

    fn blend_row_over(
        &mut self,
        x: i32,
        y: i32,
        coverage: &[u8],
        color: Rgb565,
        background: Rgb565,
    ) {
        self.blend_row_with(x, y, coverage, color, |_, covered| {
            background.lerp(&color, covered)
        });
    }

    // PERF: storing uniform runs as words, two pixels a word, or eight bytes of coverage at a
    // time all measured slower in the fault screen's frame than this, though faster alone.
    fn paint_row(&mut self, x: i32, y: i32, coverage: &[u8], color: Rgb565, background: Rgb565) {
        let raw = |color: Rgb565| RawU16::from(color).into_inner().to_be_bytes();
        let (full, empty) = (raw(color), raw(background));
        let Some((pixels, coverage)) = self.row(x, y, coverage) else {
            return;
        };
        for (pixel, &covered) in pixels.iter_mut().zip(coverage) {
            *pixel = match covered {
                0 => empty,
                u8::MAX => full,
                _ => raw(background.lerp(&color, covered)),
            };
        }
    }
}

impl<const N: usize, const WIDTH: usize, const HEIGHT: usize>
    Framebuffer<N, WIDTH, HEIGHT, Rgb565>
{
    /// The pixels a row of `coverage` from (`x`, `y`) on reaches, and the coverage of each.
    #[inline(always)]
    fn row<'c>(
        &mut self,
        x: i32,
        y: i32,
        coverage: &'c [u8],
    ) -> Option<(&mut [[u8; 2]], &'c [u8])> {
        if !(0..HEIGHT as i32).contains(&y) {
            return None;
        }
        let (start, coverage) = clip_row(x, coverage, 0..WIDTH as i32)?;
        let from = y as usize * WIDTH + start as usize;
        let pixels = &mut self.buffer_mut()[from * 2..(from + coverage.len()) * 2];
        Some((pixels.as_chunks_mut().0, coverage))
    }

    /// Skips uncovered pixels, stores `color` over fully covered ones, and stores what `mix`
    /// returns for the rest, given the pixel's bytes.
    #[inline(always)]
    fn blend_row_with(
        &mut self,
        x: i32,
        y: i32,
        coverage: &[u8],
        color: Rgb565,
        mix: impl Fn(&[u8], u8) -> Rgb565,
    ) {
        let full = RawU16::from(color).into_inner().to_be_bytes();
        let Some((pixels, coverage)) = self.row(x, y, coverage) else {
            return;
        };
        for (pixel, &covered) in pixels.iter_mut().zip(coverage) {
            match covered {
                0 => {}
                u8::MAX => *pixel = full,
                _ => *pixel = RawU16::from(mix(pixel, covered)).into_inner().to_be_bytes(),
            }
        }
    }

    /// The colour stored at `point`, or `None` outside the panel.
    #[must_use]
    pub fn pixel(&self, point: Point) -> Option<Rgb565> {
        let (width, height) = (WIDTH as i32, HEIGHT as i32);
        if !(0..width).contains(&point.x) || !(0..height).contains(&point.y) {
            return None;
        }
        let at = ((point.y * width + point.x) * 2) as usize;
        let bytes = [self.buffer()[at], self.buffer()[at + 1]];
        Some(Rgb565::from(RawU16::new(u16::from_be_bytes(bytes))))
    }
}

#[cfg(test)]
mod tests {
    use super::{fill_buf_repeat, fill_pairs};

    #[test]
    fn fill_pairs_preserves_pixel_phase_at_every_alignment() {
        let pixel = [0x12, 0x34];
        for prefix in 0..4 {
            for len in 0..40 {
                let mut storage = [0xa5; 44];
                let bytes = &mut storage[prefix..prefix + len];
                fill_pairs(bytes, pixel);

                for (index, byte) in bytes.iter().enumerate() {
                    assert_eq!(*byte, pixel[index % 2], "prefix={prefix}, len={len}");
                }
                assert!(storage[..prefix].iter().all(|&byte| byte == 0xa5));
                assert!(storage[prefix + len..].iter().all(|&byte| byte == 0xa5));
            }
        }
    }

    #[test]
    fn fill_buf_repeat_writes_only_the_repeats_into_a_longer_buffer() {
        for data in [&[7u8][..], &[1, 2], &[1, 2, 3], &[9, 8, 7, 6, 5]] {
            for n in [0, 1, 15, 16, 70, 300] {
                let mut buf = [0u8; 2048];
                let bytes = data.len() * n;
                let written = fill_buf_repeat(&mut buf, data, n);
                assert_eq!(written.len(), bytes, "data={data:?}, n={n}");
                for (index, byte) in buf[..bytes].iter().enumerate() {
                    assert_eq!(*byte, data[index % data.len()], "data={data:?}, n={n}");
                }
                assert!(
                    buf[bytes..].iter().all(|&byte| byte == 0),
                    "data={data:?}, n={n}"
                );
            }
        }
    }
}
