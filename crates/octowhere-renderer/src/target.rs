//! Where drawings land: what a target owes an antialiased drawing, and the views over one that
//! move, clip and paint it.

use embedded_graphics::{
    Pixel,
    prelude::{Dimensions, DrawTarget, Point, Size, Transform},
    primitives::Rectangle,
};

use crate::dirty::RowSpans;

/// A draw target that takes antialiased coverage a row at a time and blends it over what it
/// already holds, so edges come out right over any background.
pub trait CoverageTarget: DrawTarget {
    /// Blends `color` into row `y` from column `x` onward, one coverage byte per pixel: 0 leaves
    /// the pixel, 255 replaces it, and anything between mixes with it. Pixels outside the target
    /// are skipped.
    fn blend_row(&mut self, x: i32, y: i32, coverage: &[u8], color: Self::Color);

    /// Whether anything drawn in `area` can land. A drawing may skip work it knows is outside;
    /// it must still clip, since this is only a hint.
    fn visible(&self, area: &Rectangle) -> bool {
        !area.intersection(&self.bounding_box()).is_zero_sized()
    }

    fn blend_pixel(&mut self, point: Point, coverage: u8, color: Self::Color) {
        self.blend_row(point.x, point.y, &[coverage], color);
    }

    /// As [`blend_row`](Self::blend_row), for a caller that knows every pixel it touches is
    /// `background`. A target can then mix without reading its pixels back.
    fn blend_row_over(
        &mut self,
        x: i32,
        y: i32,
        coverage: &[u8],
        color: Self::Color,
        background: Self::Color,
    ) {
        let _ = background;
        self.blend_row(x, y, coverage, color);
    }

    /// Replaces every pixel of the row: `color` mixed over `background` by its coverage, so 0
    /// writes `background`. It writes each pixel once where filling and then blending writes twice.
    fn paint_row(
        &mut self,
        x: i32,
        y: i32,
        coverage: &[u8],
        color: Self::Color,
        background: Self::Color,
    ) {
        let _ = self.fill_solid(
            &Rectangle::new(Point::new(x, y), Size::new(coverage.len() as u32, 1)),
            background,
        );
        self.blend_row_over(x, y, coverage, color, background);
    }
}

/// A coverage target whose pixels under anything drawn through it are all `background`, so
/// partly covered pixels are mixed with that colour instead of read back. Nothing checks the
/// promise: drawn over anything else, edges come out mixed with the wrong colour.
pub struct OnBackground<'a, T: CoverageTarget> {
    parent: &'a mut T,
    background: T::Color,
}

impl<'a, T: CoverageTarget> OnBackground<'a, T> {
    pub fn new(parent: &'a mut T, background: T::Color) -> Self {
        Self { parent, background }
    }
}

impl<T: CoverageTarget> Dimensions for OnBackground<'_, T> {
    fn bounding_box(&self) -> Rectangle {
        self.parent.bounding_box()
    }
}

impl<T: CoverageTarget> DrawTarget for OnBackground<'_, T> {
    type Color = T::Color;
    type Error = T::Error;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        self.parent.draw_iter(pixels)
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Self::Color) -> Result<(), Self::Error> {
        self.parent.fill_solid(area, color)
    }
}

impl<T: CoverageTarget> CoverageTarget for OnBackground<'_, T> {
    fn visible(&self, area: &Rectangle) -> bool {
        self.parent.visible(area)
    }

    #[inline]
    fn blend_row(&mut self, x: i32, y: i32, coverage: &[u8], color: Self::Color) {
        self.parent
            .blend_row_over(x, y, coverage, color, self.background);
    }

    #[inline]
    fn blend_row_over(
        &mut self,
        x: i32,
        y: i32,
        coverage: &[u8],
        color: Self::Color,
        background: Self::Color,
    ) {
        self.parent
            .blend_row_over(x, y, coverage, color, background);
    }

    #[inline]
    fn paint_row(
        &mut self,
        x: i32,
        y: i32,
        coverage: &[u8],
        color: Self::Color,
        background: Self::Color,
    ) {
        self.parent.paint_row(x, y, coverage, color, background);
    }
}

/// The part of a row of `coverage` starting at column `x` that lies in `columns`, and the column
/// it starts at.
#[inline(always)]
pub(crate) fn clip_row(
    x: i32,
    coverage: &[u8],
    columns: core::ops::Range<i32>,
) -> Option<(i32, &[u8])> {
    let start = x.max(columns.start);
    let end = x.saturating_add(coverage.len() as i32).min(columns.end);
    (start < end).then(|| (start, &coverage[(start - x) as usize..(end - x) as usize]))
}

/// A view of `parent` shifted by `offset` and clipped to `clip`, which is in the parent's
/// coordinates. It shifts and clips each row once rather than each pixel, which is why it stands
/// in for embedded-graphics' `translated` and `clipped`.
pub struct Window<'a, T> {
    parent: &'a mut T,
    offset: Point,
    clip: Rectangle,
}

impl<'a, T: DrawTarget> Window<'a, T> {
    pub fn new(parent: &'a mut T, offset: Point, clip: Rectangle) -> Self {
        let clip = clip.intersection(&parent.bounding_box());
        Self {
            parent,
            offset,
            clip,
        }
    }
}

impl<T: DrawTarget> Dimensions for Window<'_, T> {
    fn bounding_box(&self) -> Rectangle {
        self.clip.translate(-self.offset)
    }
}

impl<T: DrawTarget> DrawTarget for Window<'_, T> {
    type Color = T::Color;
    type Error = T::Error;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        let (offset, clip) = (self.offset, self.clip);
        self.parent.draw_iter(
            pixels
                .into_iter()
                .map(|Pixel(point, color)| Pixel(point + offset, color))
                .filter(|Pixel(point, _)| clip.contains(*point)),
        )
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Self::Color) -> Result<(), Self::Error> {
        let area = area.translate(self.offset).intersection(&self.clip);
        if area.is_zero_sized() {
            return Ok(());
        }
        self.parent.fill_solid(&area, color)
    }
}

impl<T: CoverageTarget> Window<'_, T> {
    /// Shifts a row into the parent's coordinates and clips it: the parent's start column and the
    /// part of `coverage` that is visible.
    #[inline]
    fn clip_row<'c>(&self, x: i32, y: i32, coverage: &'c [u8]) -> Option<(i32, i32, &'c [u8])> {
        let (x, y) = (x + self.offset.x, y + self.offset.y);
        let top = self.clip.top_left;
        if y < top.y || y >= top.y + self.clip.size.height as i32 {
            return None;
        }
        let columns = top.x..top.x + self.clip.size.width as i32;
        clip_row(x, coverage, columns).map(|(start, coverage)| (start, y, coverage))
    }
}

impl<T: CoverageTarget> CoverageTarget for Window<'_, T> {
    fn visible(&self, area: &Rectangle) -> bool {
        let area = area.translate(self.offset).intersection(&self.clip);
        !area.is_zero_sized() && self.parent.visible(&area)
    }

    #[inline]
    fn blend_row_over(
        &mut self,
        x: i32,
        y: i32,
        coverage: &[u8],
        color: Self::Color,
        background: Self::Color,
    ) {
        if let Some((x, y, coverage)) = self.clip_row(x, y, coverage) {
            self.parent
                .blend_row_over(x, y, coverage, color, background);
        }
    }

    #[inline]
    fn blend_row(&mut self, x: i32, y: i32, coverage: &[u8], color: Self::Color) {
        if let Some((x, y, coverage)) = self.clip_row(x, y, coverage) {
            self.parent.blend_row(x, y, coverage, color);
        }
    }

    #[inline]
    fn paint_row(
        &mut self,
        x: i32,
        y: i32,
        coverage: &[u8],
        color: Self::Color,
        background: Self::Color,
    ) {
        if let Some((x, y, coverage)) = self.clip_row(x, y, coverage) {
            self.parent.paint_row(x, y, coverage, color, background);
        }
    }
}

/// A view of `parent` that draws only where `damage` marks.
pub struct Clip<'a, T, const WIDTH: usize, const HEIGHT: usize, const BANDS: usize, const K: usize>
{
    parent: &'a mut T,
    damage: &'a RowSpans<WIDTH, HEIGHT, BANDS, K>,
    bounds: Rectangle,
}

impl<'a, T: DrawTarget, const WIDTH: usize, const HEIGHT: usize, const BANDS: usize, const K: usize>
    Clip<'a, T, WIDTH, HEIGHT, BANDS, K>
{
    pub fn new(parent: &'a mut T, damage: &'a RowSpans<WIDTH, HEIGHT, BANDS, K>) -> Self {
        let bounds = damage.bounding_box().intersection(&parent.bounding_box());
        Self {
            parent,
            damage,
            bounds,
        }
    }
}

impl<T: DrawTarget, const WIDTH: usize, const HEIGHT: usize, const BANDS: usize, const K: usize>
    Dimensions for Clip<'_, T, WIDTH, HEIGHT, BANDS, K>
{
    fn bounding_box(&self) -> Rectangle {
        self.bounds
    }
}

impl<T: DrawTarget, const WIDTH: usize, const HEIGHT: usize, const BANDS: usize, const K: usize>
    DrawTarget for Clip<'_, T, WIDTH, HEIGHT, BANDS, K>
{
    type Color = T::Color;
    type Error = T::Error;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        let damage = self.damage;
        self.parent.draw_iter(
            pixels
                .into_iter()
                .filter(|Pixel(point, _)| damage.contains(*point)),
        )
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Self::Color) -> Result<(), Self::Error> {
        let parent = &mut *self.parent;
        let mut result = Ok(());
        self.damage
            .for_each_rect(&area.intersection(&self.bounds), |part| {
                if result.is_ok() {
                    result = parent.fill_solid(&part, color);
                }
            });
        result
    }
}

impl<T: CoverageTarget, const WIDTH: usize, const HEIGHT: usize, const BANDS: usize, const K: usize>
    CoverageTarget for Clip<'_, T, WIDTH, HEIGHT, BANDS, K>
{
    fn visible(&self, area: &Rectangle) -> bool {
        self.damage.intersects(area) && self.parent.visible(area)
    }

    #[inline]
    fn blend_row(&mut self, x: i32, y: i32, coverage: &[u8], color: Self::Color) {
        let parent = &mut *self.parent;
        self.damage
            .for_each_part(x, y, coverage.len(), |start, from, to| {
                parent.blend_row(start, y, &coverage[from..to], color);
            });
    }

    #[inline]
    fn blend_row_over(
        &mut self,
        x: i32,
        y: i32,
        coverage: &[u8],
        color: Self::Color,
        background: Self::Color,
    ) {
        let parent = &mut *self.parent;
        self.damage
            .for_each_part(x, y, coverage.len(), |start, from, to| {
                parent.blend_row_over(start, y, &coverage[from..to], color, background);
            });
    }

    #[inline]
    fn paint_row(
        &mut self,
        x: i32,
        y: i32,
        coverage: &[u8],
        color: Self::Color,
        background: Self::Color,
    ) {
        let parent = &mut *self.parent;
        self.damage
            .for_each_part(x, y, coverage.len(), |start, from, to| {
                parent.paint_row(start, y, &coverage[from..to], color, background);
            });
    }
}

/// A view of `parent` that paints text over a solid `background` across a run of rows, writing
/// each pixel once where filling and then blending writes twice. Each row a glyph sends is
/// painted as it arrives, with the background before it that no glyph has reached; where it
/// reaches back over pixels already painted, it is blended over them. [`finish`](Self::finish)
/// fills the rest of the rows. Text drawn left to right reaches back only where a glyph overlaps
/// the one before. `WIDTH` and `HEIGHT` are the panel's.
pub struct Knockout<'a, T: DrawTarget, const WIDTH: usize, const HEIGHT: usize> {
    parent: &'a mut T,
    rows: core::ops::Range<i32>,
    /// Rows inside `rows` left untouched, for something drawn over them afterwards.
    skip: core::ops::Range<i32>,
    background: T::Color,
    /// Per row of the panel, the column up to which it has been painted.
    painted: [u16; HEIGHT],
}

impl<'a, T: CoverageTarget, const WIDTH: usize, const HEIGHT: usize>
    Knockout<'a, T, WIDTH, HEIGHT>
{
    pub fn new(
        parent: &'a mut T,
        rows: core::ops::Range<i32>,
        skip: core::ops::Range<i32>,
        background: T::Color,
    ) -> Self {
        Self {
            parent,
            rows: rows.start.max(0)..rows.end.min(HEIGHT as i32),
            skip,
            background,
            painted: [0; HEIGHT],
        }
    }

    /// Fills what no glyph reached.
    pub fn finish(self) {
        let width = WIDTH as i32;
        for y in self.rows.clone() {
            let painted = i32::from(self.painted[y as usize]);
            if painted < width && !self.skip.contains(&y) {
                let rest = Rectangle::new(
                    Point::new(painted, y),
                    Size::new((width - painted) as u32, 1),
                );
                let _ = self.parent.fill_solid(&rest, self.background);
            }
        }
    }
}

impl<T: DrawTarget, const WIDTH: usize, const HEIGHT: usize> Dimensions
    for Knockout<'_, T, WIDTH, HEIGHT>
{
    fn bounding_box(&self) -> Rectangle {
        self.parent.bounding_box()
    }
}

impl<T: DrawTarget, const WIDTH: usize, const HEIGHT: usize> DrawTarget
    for Knockout<'_, T, WIDTH, HEIGHT>
{
    type Color = T::Color;
    type Error = T::Error;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        self.parent.draw_iter(pixels)
    }
}

impl<T: CoverageTarget, const WIDTH: usize, const HEIGHT: usize> CoverageTarget
    for Knockout<'_, T, WIDTH, HEIGHT>
{
    fn visible(&self, area: &Rectangle) -> bool {
        self.parent.visible(area)
    }

    fn blend_row(&mut self, x: i32, y: i32, coverage: &[u8], color: Self::Color) {
        if !self.rows.contains(&y) || self.skip.contains(&y) {
            return;
        }
        let Some((start, coverage)) = clip_row(x, coverage, 0..WIDTH as i32) else {
            return;
        };
        let end = start + coverage.len() as i32;
        let painted = &mut self.painted[y as usize];
        let from = i32::from(*painted);
        if from < start {
            let gap = Rectangle::new(Point::new(from, y), Size::new((start - from) as u32, 1));
            let _ = self.parent.fill_solid(&gap, self.background);
        }
        let (over, fresh) = coverage.split_at((from.clamp(start, end) - start) as usize);
        if !over.is_empty() {
            self.parent.blend_row(start, y, over, color);
        }
        if !fresh.is_empty() {
            self.parent
                .paint_row(end - fresh.len() as i32, y, fresh, color, self.background);
        }
        *painted = (*painted).max(end as u16);
    }
}
