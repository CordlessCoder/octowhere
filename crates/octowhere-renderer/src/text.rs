//! Text, rasterized from its outlines as it is drawn.

use core::cell::RefCell;

use alloc::{rc::Rc, vec::Vec};
use embedded_graphics::{
    prelude::{PixelColor, Point, Size},
    primitives::Rectangle,
};
use fontdue::{BakedFont, FontRepr as _};

use crate::{RgbColorExt, target::CoverageTarget};

pub struct FontdueRendererCtx {
    canvas: fontdue::raster::Raster<'static>,
    /// A row of coverage doubled or turned.
    line: Vec<u8>,
    /// The most cells a raster may take.
    cells: usize,
}

/// Checks, in a debug build, that the glyph or shape just rasterized, `width` by `height` pixels,
/// fitted a raster of `cells`.
pub fn fits(cells: usize, width: usize, height: usize) {
    debug_assert!(
        width * height + 3 <= cells,
        "a {width}x{height} glyph outgrew a raster of {cells} cells",
    );
}

/// Rasterizes one upright glyph and blends it with its top-left pixel at `corner`.
fn blend_glyph<D: CoverageTarget>(
    ctx: &mut FontdueRendererCtx,
    font: &BakedFont,
    index: u16,
    px: f32,
    corner: Point,
    color: D::Color,
    target: &mut D,
) {
    let (metrics, bitmap) = font.rasterize_indexed(&mut ctx.canvas, index, px);
    fits(ctx.cells, metrics.width, metrics.height);
    for (y, x, span) in bitmap.rows() {
        target.blend_row(corner.x + x as i32, corner.y + y as i32, span, color);
    }
}

/// Grows `coverage`, `width` bytes a row, by a pixel into its neighbours: a plus shape, or with
/// `square` a 3 × 3 square, each byte taking the most of those around it. Alternating the two
/// keeps an outline's width close to even across angles, where the square alone thickens
/// diagonals and the plus alone thins them. Only the interior is worked out, so the outermost
/// pixels must stay zero: the caller pads the coverage by one more pixel than it grows it.
fn dilate(coverage: &mut [u8], width: usize, square: bool, scratch: &mut Vec<u8>) {
    let max3 = |three: &[u8]| three[0].max(three[1]).max(three[2]);
    scratch.clear();
    scratch.extend_from_slice(coverage);
    let rows = scratch.chunks_exact(width);
    let out = coverage.chunks_exact_mut(width).skip(1);
    if square {
        // Three across into `scratch`, then three of those down.
        for (source, across) in coverage
            .chunks_exact(width)
            .zip(scratch.chunks_exact_mut(width))
        {
            for (out, three) in across[1..width - 1].iter_mut().zip(source.windows(3)) {
                *out = max3(three);
            }
        }
        let rows = scratch.chunks_exact(width);
        let out = coverage.chunks_exact_mut(width).skip(1);
        for ((out, up), (middle, down)) in out
            .zip(rows.clone())
            .zip(rows.clone().skip(1).zip(rows.skip(2)))
        {
            for (((out, &up), &middle), &down) in out[1..width - 1]
                .iter_mut()
                .zip(&up[1..])
                .zip(&middle[1..])
                .zip(&down[1..])
            {
                *out = up.max(middle).max(down);
            }
        }
    } else {
        for ((out, up), (middle, down)) in out
            .zip(rows.clone())
            .zip(rows.clone().skip(1).zip(rows.skip(2)))
        {
            for (((out, &up), three), &down) in out[1..width - 1]
                .iter_mut()
                .zip(&up[1..])
                .zip(middle.windows(3))
                .zip(&down[1..])
            {
                *out = max3(three).max(up).max(down);
            }
        }
    }
}

/// The farthest a glyph's ink box reaches from `origin`, given its pen at `pen` relative to it, y
/// down, plus a pixel for the edges' coverage.
fn glyph_reach(pen: (f32, f32), metrics: &fontdue::Metrics) -> f32 {
    if metrics.width == 0 || metrics.height == 0 {
        return 0.0;
    }
    let (left, right) = (
        pen.0 + metrics.xmin as f32,
        pen.0 + (metrics.xmin + metrics.width as i32) as f32,
    );
    let (top, bottom) = (
        pen.1 - (metrics.ymin + metrics.height as i32) as f32,
        pen.1 - metrics.ymin as f32,
    );
    let far = |a: f32, b: f32| a.abs().max(b.abs());
    octowhere_trig::hypot(far(left, right), far(top, bottom)) + 1.5
}

impl FontdueRendererCtx {
    /// For glyphs and shapes that fit a raster of `cells`, which debug builds check.
    #[inline]
    #[must_use]
    pub fn new(cells: usize) -> Self {
        Self {
            canvas: fontdue::raster::Raster::empty(),
            line: Vec::new(),
            cells,
        }
    }

    /// Draws every glyph into `buffer` from now on. With room for [`new`](Self::new)'s `cells`,
    /// it never grows.
    pub fn use_raster(&mut self, buffer: Vec<f32>) {
        self.canvas = fontdue::raster::Raster::from_buf(buffer, 0, 0);
    }
    #[inline]
    #[must_use]
    pub fn new_rc(cells: usize) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self::new(cells)))
    }
}

#[derive(Clone)]
pub struct FontdueRenderer<'f, C> {
    /// Text color.
    pub text_color: C,
    pub font_size: u32,
    pub font_index: usize,
    pub ctx: Rc<RefCell<FontdueRendererCtx>>,
    pub fonts: &'f [&'f BakedFont],
}
impl<'f, C: PixelColor> FontdueRenderer<'f, C> {
    #[must_use]
    pub fn new(
        ctx: Rc<RefCell<FontdueRendererCtx>>,
        font_size: u32,
        text_color: C,
        fonts: &'f [&'f BakedFont],
    ) -> Self {
        Self {
            text_color,
            ctx,
            font_size,
            font_index: 0,
            fonts,
        }
    }
}

impl<C: PixelColor + RgbColorExt> FontdueRenderer<'_, C> {
    /// Where [`draw_rotated`](Self::draw_rotated) starts each glyph's pen, relative to `center`
    /// and before turning, with the glyph's metrics.
    fn rotated_pens<'s>(
        &'s self,
        text: &'s str,
    ) -> Option<impl Iterator<Item = (u16, (f32, f32), fontdue::Metrics)> + 's> {
        let line = self.fonts[self.font_index].measure(text, self.font_size as f32);
        if line.height == 0 {
            return None;
        }
        // Pen-relative and y down: back half the advance, and down to the middle of the ink.
        let middle = (2 * line.ymin + line.height as i32) as f32 / 2.0;
        Some(self.pens(text).map(move |(index, offset, metrics)| {
            (index, (offset - line.advance / 2.0, middle), metrics)
        }))
    }

    /// How far from `center` the ink of [`draw_rotated`](Self::draw_rotated) can reach at any
    /// angle, counting pixels its edges touch.
    #[must_use]
    pub fn rotated_reach(&self, text: &str) -> f32 {
        self.rotated_pens(text).map_or(0.0, |pens| {
            pens.map(|(_, pen, metrics)| glyph_reach(pen, &metrics))
                .fold(0.0, f32::max)
        })
    }

    /// Draws `text` centred on `center`, turned clockwise by the angle with this cosine and sine.
    pub fn draw_rotated<D: CoverageTarget<Color = C>>(
        &self,
        text: &str,
        center: Point,
        cos: f32,
        sin: f32,
        target: &mut D,
    ) -> Result<(), D::Error> {
        let font = self.fonts[self.font_index];
        let px = self.font_size as f32;
        let transform = fontdue::Transform::rotation(cos, sin);
        let Some(pens) = self.rotated_pens(text) else {
            return Ok(());
        };
        let ctx = &mut *self.ctx.borrow_mut();
        for (index, start, metrics) in pens {
            let (dx, dy) = transform.apply(start.0, start.1);
            let pen = (center.x as f32 + dx, center.y as f32 + dy);
            // The glyph turns about its pen, so it stays within its unturned reach of it.
            let reach = libm::ceilf(glyph_reach((0.0, 0.0), &metrics)) as i32;
            let around = Point::new(libm::floorf(pen.0) as i32, libm::floorf(pen.1) as i32);
            if !target.visible(&Rectangle::with_center(
                around,
                Size::new_equal(2 * reach as u32 + 2),
            )) {
                continue;
            }
            let (metrics, bitmap) =
                font.rasterize_indexed_transformed(&mut ctx.canvas, index, px, transform, pen);
            fits(ctx.cells, metrics.width, metrics.height);
            for (y, x, span) in bitmap.rows() {
                let (x, y) = (metrics.x + x as i32, metrics.y + y as i32);
                target.blend_row(x, y, span, self.text_color);
            }
        }
        Ok(())
    }

    fn placed<'s>(&'s self, text: &'s str) -> impl Iterator<Item = fontdue::PlacedGlyph> + 's {
        fontdue::PenOffsets::new(self.fonts[self.font_index], text, self.font_size as f32).placed()
    }

    /// Each glyph of `text` with its pen's distance from the first along the baseline, and its
    /// metrics.
    pub fn pens<'s>(
        &'s self,
        text: &'s str,
    ) -> impl Iterator<Item = (u16, f32, fontdue::Metrics)> + 's {
        self.placed(text)
            .map(|glyph| (glyph.index, glyph.offset, glyph.metrics))
    }

    /// Draws `text` a quarter turn clockwise, reading down, with the first glyph's pen at `pen`.
    /// Letter tops face right, so the baseline is the column's left edge.
    pub fn draw_turned<D: CoverageTarget<Color = C>>(
        &self,
        text: &str,
        pen: (f32, f32),
        target: &mut D,
    ) -> Result<(), D::Error> {
        let font = self.fonts[self.font_index];
        let px = self.font_size as f32;
        let transform = fontdue::Transform::rotation(0.0, 1.0);
        let ctx = &mut *self.ctx.borrow_mut();
        for (index, offset, metrics) in self.pens(text) {
            if metrics.width == 0 || metrics.height == 0 {
                continue;
            }
            let pen = (pen.0, pen.1 + offset);
            // The upright bitmap box turned, a pixel wider each way for the pen's fraction.
            let turned = Rectangle::new(
                Point::new(
                    libm::floorf(pen.0) as i32 + metrics.ymin - 1,
                    libm::floorf(pen.1) as i32 + metrics.xmin - 1,
                ),
                Size::new(metrics.height as u32 + 2, metrics.width as u32 + 2),
            );
            if !target.visible(&turned) {
                continue;
            }
            let (metrics, bitmap) =
                font.rasterize_indexed_transformed(&mut ctx.canvas, index, px, transform, pen);
            fits(ctx.cells, metrics.width, metrics.height);
            for (y, x, span) in bitmap.rows() {
                let (x, y) = (metrics.x + x as i32, metrics.y + y as i32);
                target.blend_row(x, y, span, self.text_color);
            }
        }
        Ok(())
    }

    /// Lends the glyph raster and a scratch buffer to a drawing that rasterizes shapes of its own.
    /// Text drawn through this renderer from inside `work` panics.
    pub fn with_raster<R>(
        &self,
        work: impl FnOnce(&mut fontdue::raster::Raster<'static>, &mut Vec<u8>) -> R,
    ) -> R {
        let ctx = &mut *self.ctx.borrow_mut();
        work(&mut ctx.canvas, &mut ctx.line)
    }

    /// Draws `text` at twice this renderer's size with its pen at `origin` on the baseline. Each
    /// glyph is rasterized at this size and each pixel drawn as a 2 × 2 block, which takes a quarter
    /// of the raster that the full size would.
    pub fn draw_doubled_on_baseline<D: CoverageTarget<Color = C>>(
        &self,
        text: &str,
        origin: Point,
        target: &mut D,
    ) -> Result<(), D::Error> {
        let px = self.font_size as f32;
        let font = self.fonts[self.font_index];
        let color = self.text_color;
        let ctx = &mut *self.ctx.borrow_mut();
        let FontdueRendererCtx {
            canvas,
            line,
            cells,
        } = ctx;
        for (index, corner, metrics) in self.glyphs_on_baseline(text, Point::zero()) {
            let corner = origin + corner * 2;
            let size = Size::new(2 * metrics.width as u32, 2 * metrics.height as u32);
            if size.width == 0 || size.height == 0 || !target.visible(&Rectangle::new(corner, size))
            {
                continue;
            }
            let (metrics, bitmap) = font.rasterize_indexed(canvas, index, px);
            fits(*cells, metrics.width, metrics.height);
            for (y, x, span) in bitmap.rows() {
                line.clear();
                line.extend(span.iter().flat_map(|&coverage| [coverage, coverage]));
                let (x, y) = (corner.x + 2 * x as i32, corner.y + 2 * y as i32);
                target.blend_row(x, y, line, color);
                target.blend_row(x, y + 1, line, color);
            }
        }
        Ok(())
    }

    /// How far the pen moves across `text`.
    #[must_use]
    pub fn advance(&self, text: &str) -> f32 {
        self.fonts[self.font_index].advance(text, self.font_size as f32)
    }

    /// Each glyph's top-left corner and metrics, for `text` whose pen starts at `origin` on the
    /// baseline.
    fn glyphs_on_baseline<'s>(
        &'s self,
        text: &'s str,
        origin: Point,
    ) -> impl Iterator<Item = (u16, Point, fontdue::Metrics)> + 's {
        self.placed(text).map(move |glyph| {
            let metrics = glyph.metrics;
            let corner = Point::new(
                origin.x + glyph.left(),
                origin.y - metrics.ymin - metrics.height as i32,
            );
            (glyph.index, corner, metrics)
        })
    }

    /// The ink bounds [`draw_on_baseline`](Self::draw_on_baseline) would cover, or an empty box at
    /// the panel's corner without any.
    #[must_use]
    pub fn baseline_bounds(&self, text: &str, origin: Point) -> Rectangle {
        let line = self.fonts[self.font_index].measure(text, self.font_size as f32);
        if line.width == 0 {
            return Rectangle::zero();
        }
        Rectangle::new(
            origin + Point::new(line.xmin, -line.ymin - line.height as i32),
            Size::new(line.width as u32, line.height as u32),
        )
    }

    /// Draws `text` with its pen starting at `origin` on the baseline, and blends its edges over
    /// whatever is already drawn.
    pub fn draw_on_baseline<D: CoverageTarget<Color = C>>(
        &self,
        text: &str,
        origin: Point,
        target: &mut D,
    ) -> Result<(), D::Error> {
        let px = self.font_size as f32;
        let font = self.fonts[self.font_index];
        let ctx = &mut *self.ctx.borrow_mut();
        for (index, corner, metrics) in self.glyphs_on_baseline(text, origin) {
            let size = Size::new(metrics.width as u32, metrics.height as u32);
            if size.width == 0 || size.height == 0 || !target.visible(&Rectangle::new(corner, size))
            {
                continue;
            }
            let color = self.text_color;
            blend_glyph(ctx, font, index, px, corner, color, target);
        }
        Ok(())
    }

    /// Draws the outline of `text`, its pen at `origin` on the baseline: a ring `radius` px wide
    /// just outside each glyph's edge, in the text colour, leaving the glyph's inside alone. Text
    /// drawn over it in another colour gives a halo. The ring is the glyph's coverage grown by
    /// `radius` less the coverage itself, so it keeps the glyph's antialiasing, but its width is
    /// whole pixels, and a counter or gap narrower than twice `radius` fills in. Each glyph's ring
    /// is its own, so where glyphs sit closer than `radius`, a ring crosses its neighbour.
    pub fn draw_outline_on_baseline<D: CoverageTarget<Color = C>>(
        &self,
        text: &str,
        origin: Point,
        radius: u8,
        target: &mut D,
    ) -> Result<(), D::Error> {
        self.draw_ring_on_baseline(text, origin, radius, false, target)
    }

    /// Draws `text` hollow, its pen at `origin` on the baseline: a ring `width` px wide just
    /// inside each glyph's edge, so the letters keep the ink box they have filled. The ring is
    /// the coverage less the coverage shrunk by `width`, and a stroke narrower than twice `width`
    /// stays solid.
    pub fn draw_hollow_on_baseline<D: CoverageTarget<Color = C>>(
        &self,
        text: &str,
        origin: Point,
        width: u8,
        target: &mut D,
    ) -> Result<(), D::Error> {
        self.draw_ring_on_baseline(text, origin, width, true, target)
    }

    fn draw_ring_on_baseline<D: CoverageTarget<Color = C>>(
        &self,
        text: &str,
        origin: Point,
        radius: u8,
        inside: bool,
        target: &mut D,
    ) -> Result<(), D::Error> {
        let px = self.font_size as f32;
        let font = self.fonts[self.font_index];
        // One pixel more than the ring, which the dilation leaves as it is.
        let r = usize::from(radius) + 1;
        let ctx = &mut *self.ctx.borrow_mut();
        let (mut glyph, mut grown, mut scratch) = (Vec::new(), Vec::new(), Vec::new());
        for (index, corner, metrics) in self.glyphs_on_baseline(text, origin) {
            let corner = corner - Point::new_equal(r as i32);
            let (width, height) = (metrics.width + 2 * r, metrics.height + 2 * r);
            let size = Size::new(width as u32, height as u32);
            if metrics.width == 0
                || metrics.height == 0
                || !target.visible(&Rectangle::new(corner, size))
            {
                continue;
            }
            let (metrics, bitmap) = font.rasterize_indexed(&mut ctx.canvas, index, px);
            fits(ctx.cells, metrics.width, metrics.height);
            glyph.clear();
            glyph.resize(width * height, 0);
            for (y, x, span) in bitmap.rows() {
                let at = (y + r) * width + x + r;
                glyph[at..at + span.len()].copy_from_slice(span);
            }
            // Inside, the ring is what growing the space around the glyph takes from it.
            grown.clear();
            grown.extend(glyph.iter().map(|&v| if inside { u8::MAX - v } else { v }));
            for pass in 0..usize::from(radius) {
                dilate(&mut grown, width, pass % 2 == 1, &mut scratch);
            }
            for (y, (ring, glyph)) in grown
                .chunks_exact_mut(width)
                .zip(glyph.chunks_exact(width))
                .enumerate()
            {
                for (ring, &glyph) in ring.iter_mut().zip(glyph) {
                    *ring = if inside {
                        glyph.saturating_sub(u8::MAX - *ring)
                    } else {
                        ring.saturating_sub(glyph)
                    };
                }
                target.blend_row(corner.x, corner.y + y as i32, ring, self.text_color);
            }
        }
        Ok(())
    }
}
