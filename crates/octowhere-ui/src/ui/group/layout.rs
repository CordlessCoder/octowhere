//! A settled screen as a list of what it draws: a backdrop, then text placed by its ink, boxes and
//! arcs over it. A screen builds its list from its state each step. The list damages what differs
//! from the one it held the step before, of which it keeps a hash and a box an item.

use core::{
    fmt::Write as _,
    hash::{BuildHasher as _, Hash},
};

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};
use heapless::{String, Vec};
use octowhere_motion::trig;

use super::super::{
    backdrop::{self, Pattern},
    gesture::Micros,
    icon::Glyph,
    members, stroke,
    text::{self, style},
};
use crate::chrome::{
    self, Color, CoverageTarget, DISPLAY, Dirty, FontdueRenderer, MONO, MONO_BOLD, MONO_HEAVY,
    OnBackground, SANS, Window,
};

/// The most characters a list's text holds.
pub const LINE: usize = 48;
pub type Line = String<LINE>;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Face {
    /// Saira Expanded: titles.
    Title,
    /// Martian Mono Regular: names, addresses, keys and small captions.
    Mono,
    /// Martian Mono Bold: values and buttons.
    Bold,
    /// Martian Mono ExtraBold: status headings, ids and numbers.
    Heavy,
    /// Hanken Grotesk Light: explanations.
    Sans,
}

impl Face {
    #[must_use]
    pub fn index(self) -> usize {
        match self {
            Self::Title => DISPLAY,
            Self::Mono => MONO,
            Self::Bold => MONO_BOLD,
            Self::Heavy => MONO_HEAVY,
            Self::Sans => SANS,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Align {
    /// Ink starts on `x`.
    Left,
    /// Ink centred on `x`.
    Centre,
    /// Ink ends on `x`.
    Right,
    /// The pen starts on `x`, so that a caret can be placed between characters.
    Pen,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Vertical {
    /// Ink starts on `y`.
    Top,
    /// A capital's ink would start on `y`, so a name sits on one baseline whatever its letters.
    Cap,
    /// Ink centred on `y`.
    Middle,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Text {
    pub text: Line,
    pub face: Face,
    pub size: u8,
    pub color: Color,
    pub x: i16,
    pub y: i16,
    pub align: Align,
    pub vertical: Vertical,
    /// The colour under the text, which its edges blend with.
    pub on: Color,
}

impl Text {
    /// Centred by its ink, over black, until told otherwise.
    #[must_use]
    pub fn new(text: &str, face: Face, size: u8, color: Color) -> Self {
        Self {
            text: line(text),
            face,
            size,
            color,
            x: 0,
            y: 0,
            align: Align::Centre,
            vertical: Vertical::Top,
            on: chrome::BLACK,
        }
    }

    #[must_use]
    pub fn at(mut self, x: i32, y: i32) -> Self {
        (self.x, self.y) = (x as i16, y as i16);
        self
    }

    #[must_use]
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    #[must_use]
    pub fn vertical(mut self, vertical: Vertical) -> Self {
        self.vertical = vertical;
        self
    }

    #[must_use]
    pub fn on(mut self, on: Color) -> Self {
        self.on = on;
        self
    }

    pub fn style(&self, font: &FontdueRenderer<'static, Color>) -> FontdueRenderer<'static, Color> {
        style(font, self.color, u32::from(self.size), self.face.index())
    }

    pub fn pen(&self, style: &FontdueRenderer<'static, Color>) -> Point {
        let (x, y) = (i32::from(self.x), i32::from(self.y));
        let x = match self.align {
            Align::Left => text::pen_x_for_ink_left(style, &self.text, x),
            Align::Centre => text::pen_x_for_ink_centre(style, &self.text, x as f32),
            Align::Right => text::pen_x_for_ink_right(style, &self.text, x),
            Align::Pen => x,
        };
        let baseline = match self.vertical {
            Vertical::Top => text::baseline_for_ink_top(style, &self.text, y),
            Vertical::Cap => y + text::cap(style),
            Vertical::Middle => text::baseline_for_ink_middle(style, &self.text, y as f32),
        };
        Point::new(x, baseline)
    }

    pub fn draw<D: CoverageTarget<Color = Color>>(
        &self,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        let style = self.style(font);
        let pen = self.pen(&style);
        style.draw_on_baseline(&self.text, pen, &mut OnBackground::new(target, self.on))
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum Shape {
    Text(Text),
    Fill(Rectangle, Color),
    /// A one-pixel outline in the first colour around a fill in the second.
    Boxed(Rectangle, Color, Color),
    /// The status glyph in its frame, in a colour.
    Glyph(Glyph, Color),
    Path(Path),
    /// The polygon through a path's points, filled; its width is unused.
    Polygon(Path),
    Arc(Arc),
    Turned(Turned),
}

/// Text centred on `center` and turned clockwise by `angle` tenths of a degree, as the member
/// face's labels are turned along its ring.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Turned {
    pub text: Line,
    pub face: Face,
    pub size: u8,
    pub color: Color,
    pub center: Point,
    pub angle: i16,
}

impl Turned {
    fn style(&self, font: &FontdueRenderer<'static, Color>) -> FontdueRenderer<'static, Color> {
        style(font, self.color, u32::from(self.size), self.face.index())
    }
}

/// Straight segments through `points`, in quarter pixels, `width` quarter pixels wide.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Path {
    pub points: Vec<(i16, i16), 6>,
    pub width: u8,
    pub color: Color,
}

/// An arc about `center`, `radius` quarter pixels to the middle of its `width`, over `span`
/// tenths of a degree clockwise from the right.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Arc {
    pub center: Point,
    pub radius: u16,
    pub width: u8,
    pub span: (i16, i16),
    pub color: Color,
}

/// What a list draws under its items.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Backdrop {
    /// A pattern beside the screen's middle, which keeps off it by itself.
    Beside(Pattern),
    /// A pattern clear of every text's ink by 2 px, for a screen that fills the glass.
    Behind(Pattern),
    /// The halftone's chevrons breathing at a level, clear of every text's ink by 2 px.
    Chevrons(u8),
    /// The member face's grid, turned this many degrees anticlockwise so that it keeps to
    /// true north.
    Grid(u16),
    /// Nothing: the items lie over whatever was drawn before them.
    None,
}

impl Default for Backdrop {
    /// The group's, since most lists are its screens.
    fn default() -> Self {
        Self::Beside(Pattern::Links)
    }
}

impl Backdrop {
    /// Whether it keeps clear of `shape`.
    fn avoids(self, shape: &Shape) -> bool {
        matches!(self, Self::Behind(_) | Self::Chevrons(_)) && matches!(shape, Shape::Text(_))
    }
}

/// How far a backdrop keeps from what it avoids.
const INK_CLEAR: u32 = 2;
/// The most boxes a backdrop keeps clear of.
const CLEARS: usize = 48;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Item {
    pub shape: Shape,
    /// Drawn only inside this.
    pub clip: Option<Rectangle>,
}

/// The status glyph's frame, and where its modules start.
const GLYPH: Rectangle = Rectangle::new(Point::new(342, 96), Size::new_equal(42));
const GLYPH_MODULE: i32 = 6;

const ITEMS: usize = 128;

/// One screen's drawing, and what of it shows on the panel.
#[derive(Debug, Default)]
pub struct List {
    items: Vec<Item, ITEMS>,
    clip: Option<Rectangle>,
    backdrop: Backdrop,
    /// When the screen next changes on its own: a countdown or an age reaching its next value.
    due: Option<Micros>,
    /// What [`damage`](Self::damage) last took the list to show.
    shown: Backdrop,
    marks: alloc::vec::Vec<Mark>,
    /// The marks before those, kept for their room.
    before: alloc::vec::Vec<Mark>,
}

/// What a list keeps of an item once drawn: a hash of it, and the box it covers.
#[derive(Clone, Copy, Debug)]
struct Mark {
    /// Its lowest bit says whether the backdrop keeps clear of the box.
    hash: u64,
    area: [i16; 4],
}

const _: () = assert!(size_of::<Mark>() == 16);

impl Mark {
    fn hash(item: &Item, avoided: bool) -> u64 {
        let hash = foldhash::fast::FixedState::with_seed(0).hash_one(item);
        hash & !1 | u64::from(avoided)
    }

    fn new(hash: u64, area: Rectangle) -> Self {
        let (at, size) = (area.top_left, area.size);
        Self {
            hash,
            area: [
                at.x as i16,
                at.y as i16,
                size.width as i16,
                size.height as i16,
            ],
        }
    }

    fn area(self) -> Rectangle {
        let [x, y, width, height] = self.area;
        Rectangle::new(
            Point::new(x.into(), y.into()),
            Size::new(width as u32, height as u32),
        )
    }

    fn avoided(self) -> bool {
        self.hash & 1 != 0
    }
}

/// The boxes among `marks` that `backdrop` keeps clear of, grown by the gap it keeps.
fn clears(marks: &[Mark]) -> Vec<Rectangle, CLEARS> {
    marks
        .iter()
        .filter(|mark| mark.avoided())
        .map(|mark| mark.area().offset(INK_CLEAR as i32))
        .take(CLEARS)
        .collect()
}

impl List {
    /// Empties the list to be built again. What it showed stays, for the damage.
    pub fn clear(&mut self) {
        self.items.clear();
        self.clip = None;
        self.due = None;
        self.backdrop = Backdrop::default();
    }

    pub fn set_backdrop(&mut self, backdrop: Backdrop) {
        self.backdrop = backdrop;
    }

    /// Whether the two hold the same, whatever either showed before.
    #[cfg(debug_assertions)]
    pub(in crate::ui) fn builds_as(&self, other: &Self) -> bool {
        self.items == other.items && self.backdrop == other.backdrop && self.due == other.due
    }

    /// The boxes the backdrop keeps clear of.
    pub(in crate::ui) fn clears(&self) -> Vec<Rectangle, CLEARS> {
        clears(&self.marks)
    }

    /// The texts in it, for tests and tools to read.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.items.iter().filter_map(|item| match &item.shape {
            Shape::Text(text) => Some(text.text.as_str()),
            Shape::Turned(turned) => Some(turned.text.as_str()),
            _ => None,
        })
    }

    #[must_use]
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    #[must_use]
    pub fn due(&self) -> Option<Micros> {
        self.due
    }

    /// Notes that the screen changes on its own at `at`.
    pub fn changes_at(&mut self, at: Micros) {
        self.due = Some(self.due.map_or(at, |due| due.min(at)));
    }

    /// Clips what is added from here to `clip`, or with `None` stops clipping.
    pub fn clip(&mut self, clip: Option<Rectangle>) {
        self.clip = clip;
    }

    pub fn push(&mut self, shape: Shape) {
        let pushed = self.items.push(Item {
            shape,
            clip: self.clip,
        });
        debug_assert!(pushed.is_ok(), "a screen drew more than {ITEMS} items");
    }

    pub fn fill(&mut self, rect: Rectangle, color: Color) {
        self.push(Shape::Fill(rect, color));
    }

    /// An outlined box over black.
    pub fn outline(&mut self, rect: Rectangle, color: Color) {
        self.push(Shape::Boxed(rect, color, chrome::BLACK));
    }

    pub fn boxed(&mut self, rect: Rectangle, outline: Color, fill: Color) {
        self.push(Shape::Boxed(rect, outline, fill));
    }

    pub fn glyph(&mut self, glyph: Glyph, color: Color) {
        self.push(Shape::Glyph(glyph, color));
    }

    /// Straight segments through `points`, in quarter pixels, `width` quarter pixels wide.
    pub fn path(&mut self, points: &[(i16, i16)], width: u8, color: Color) {
        self.push(Shape::Path(Path {
            points: points.iter().copied().take(6).collect(),
            width,
            color,
        }));
    }

    /// The polygon through `points`, in quarter pixels, filled.
    pub fn polygon(&mut self, points: &[(i16, i16)], color: Color) {
        self.push(Shape::Polygon(Path {
            points: points.iter().copied().take(6).collect(),
            width: 0,
            color,
        }));
    }

    pub fn arc(&mut self, arc: Arc) {
        self.push(Shape::Arc(arc));
    }

    /// Text whose ink is centred on column `x` and starts on row `top`, over black.
    pub fn centred(&mut self, text: &str, x: i32, top: i32, face: Face, size: u8, color: Color) {
        self.push(Shape::Text(Text::new(text, face, size, color).at(x, top)));
    }

    /// Text whose ink starts at column `x` and row `top`, over black.
    pub fn left(&mut self, text: &str, x: i32, top: i32, face: Face, size: u8, color: Color) {
        self.push(Shape::Text(
            Text::new(text, face, size, color)
                .at(x, top)
                .align(Align::Left),
        ));
    }

    pub fn text(&mut self, text: Text) {
        self.push(Shape::Text(text));
    }

    /// Keeps the first `count` items.
    pub fn truncate(&mut self, count: usize) {
        self.items.truncate(count);
    }

    /// Fills the first item, a box, with `ground`, and draws everything on it in black.
    pub fn knock_out(&mut self, ground: Color) {
        for (index, item) in self.items.iter_mut().enumerate() {
            match &mut item.shape {
                Shape::Text(text) => (text.color, text.on) = (chrome::BLACK, ground),
                Shape::Boxed(_, outline, fill) => {
                    *outline = if index == 0 { ground } else { chrome::BLACK };
                    *fill = ground;
                }
                Shape::Fill(_, color) | Shape::Glyph(_, color) => *color = chrome::BLACK,
                Shape::Path(path) | Shape::Polygon(path) => path.color = chrome::BLACK,
                Shape::Arc(arc) => arc.color = chrome::BLACK,
                Shape::Turned(turned) => turned.color = chrome::BLACK,
            }
        }
    }

    /// Draws the list. [`damage`](Self::damage) must have run since it was built.
    pub fn draw<D: CoverageTarget<Color = Color>>(
        &self,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        debug_assert_eq!(self.items.len(), self.marks.len());
        match self.backdrop {
            Backdrop::Beside(pattern) => backdrop::draw(pattern, target)?,
            Backdrop::Behind(pattern) => {
                backdrop::draw(pattern, target)?;
                for clear in self.clears() {
                    target.fill_solid(&clear, chrome::BLACK)?;
                }
            }
            Backdrop::Chevrons(breath) => {
                backdrop::draw_chevrons(breath, &self.clears(), target)?;
            }
            Backdrop::Grid(turn) => members::draw_grid(turn, target)?,
            Backdrop::None => {}
        }
        for (item, mark) in self.items.iter().zip(&self.marks) {
            if !target.visible(&mark.area()) {
                continue;
            }
            match item.clip {
                Some(clip) => draw_shape(
                    &item.shape,
                    font,
                    &mut Window::new(&mut *target, Point::zero(), clip),
                )?,
                None => draw_shape(&item.shape, font, target)?,
            }
        }
        Ok(())
    }

    /// Draws the list with its heading, the largest text in `rows`, in `color`, hollow or solid,
    /// and unless `whole` with nothing below that heading.
    pub fn draw_heading<D: CoverageTarget<Color = Color>>(
        &self,
        rows: core::ops::Range<i32>,
        (color, hollow): (Color, bool),
        whole: bool,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        let heading = self
            .items
            .iter()
            .filter_map(|item| match &item.shape {
                Shape::Text(text) if rows.contains(&i32::from(text.y)) => Some(text),
                _ => None,
            })
            .max_by_key(|text| text.size);
        let Some(heading) = heading else {
            return self.draw(font, target);
        };
        let mut style = heading.style(font);
        let pen = heading.pen(&style);
        let ink = style.baseline_bounds(&heading.text, pen);
        let bottom = ink.top_left.y + ink.size.height as i32;
        for (item, mark) in self.items.iter().zip(&self.marks) {
            let below = mark.area().top_left.y >= bottom;
            let is_heading = matches!(&item.shape, Shape::Text(text) if text == heading);
            if is_heading || (below && !whole) {
                continue;
            }
            draw_shape(&item.shape, font, target)?;
        }
        style.text_color = color;
        if hollow {
            style.draw_hollow_on_baseline(&heading.text, pen, 1, target)
        } else {
            style.draw_on_baseline(&heading.text, pen, target)
        }
    }

    /// Marks in `damage` what differs from what the list showed at the last call: each item gone,
    /// new, or drawn in another order, and what the backdrop changes. Only a new item is laid out.
    pub fn damage(&mut self, font: &FontdueRenderer<'static, Color>, damage: &mut Dirty) {
        core::mem::swap(&mut self.marks, &mut self.before);
        self.marks.clear();
        let backdrop = self.backdrop;
        let shown = core::mem::replace(&mut self.shown, backdrop);
        // The pattern behind shows again where a text leaves it, past the text's own box.
        let gap = if matches!(backdrop, Backdrop::Behind(_)) {
            INK_CLEAR as i32
        } else {
            0
        };
        let mut add = |mark: Mark| {
            damage.add(mark.area().offset(if mark.avoided() { gap } else { 0 }));
        };
        // Items keep their order from step to step, so each is looked for past the last found:
        // one found out of its order is damaged as new.
        let mut before = &self.before[..];
        for item in &self.items {
            let hash = Mark::hash(item, backdrop.avoids(&item.shape));
            let mark = match before.iter().position(|mark| mark.hash == hash) {
                Some(at) => {
                    before[..at].iter().copied().for_each(&mut add);
                    let mark = before[at];
                    before = &before[at + 1..];
                    mark
                }
                None => {
                    let mark = Mark::new(hash, bounds(item, font));
                    add(mark);
                    mark
                }
            };
            self.marks.push(mark);
        }
        before.iter().copied().for_each(&mut add);
        self.damage_backdrop(shown, damage);
    }

    /// Marks what the backdrop changes. It is on its own to keep its boxes off the stack while
    /// text is laid out.
    #[inline(never)]
    fn damage_backdrop(&self, shown: Backdrop, damage: &mut Dirty) {
        match (shown, self.backdrop) {
            (Backdrop::Chevrons(was), Backdrop::Chevrons(is)) => {
                let (old, new) = (clears(&self.before), clears(&self.marks));
                let (before, after) = ((was, &old[..]), (is, &new[..]));
                if before != after {
                    backdrop::chevron_damage(before, after, damage);
                }
            }
            (was, is) if was == is => {}
            _ => damage.make_full(),
        }
    }
}

pub fn line(text: &str) -> Line {
    let mut line = Line::new();
    for c in text.chars() {
        if line.push(c).is_err() {
            break;
        }
    }
    line
}

/// `text` in capitals, as the faces without lower case set it.
#[must_use]
pub fn upper(text: &str) -> Line {
    let mut line = Line::new();
    for c in text.chars() {
        if line.push(c.to_ascii_uppercase()).is_err() {
            break;
        }
    }
    line
}

/// Formats into a [`Line`], cut off at its length.
#[must_use]
pub fn format(args: core::fmt::Arguments<'_>) -> Line {
    /// Takes what fits of each piece: a `Line` refuses a whole piece that does not fit.
    struct Cut(Line);
    impl core::fmt::Write for Cut {
        fn write_str(&mut self, text: &str) -> core::fmt::Result {
            for c in text.chars() {
                if self.0.push(c).is_err() {
                    break;
                }
            }
            Ok(())
        }
    }
    let mut cut = Cut(Line::new());
    _ = cut.write_fmt(args);
    cut.0
}

fn bounds(item: &Item, font: &FontdueRenderer<'static, Color>) -> Rectangle {
    let area = match &item.shape {
        Shape::Text(text) => {
            let style = text.style(font);
            style
                .baseline_bounds(&text.text, text.pen(&style))
                .offset(1)
        }
        Shape::Fill(rect, _) | Shape::Boxed(rect, ..) => *rect,
        Shape::Glyph(..) => GLYPH,
        Shape::Path(path) | Shape::Polygon(path) => {
            stroke::path_bounds(&path.points, path.width).unwrap_or(Rectangle::zero())
        }
        Shape::Arc(arc) => stroke::arc_bounds(arc.center, arc.radius, arc.width, arc.span),
        Shape::Turned(turned) => {
            let reach = libm::ceilf(turned.style(font).rotated_reach(&turned.text)) as u32;
            Rectangle::with_center(turned.center, Size::new_equal(2 * reach + 3))
        }
    };
    match item.clip {
        Some(clip) => area.intersection(&clip),
        None => area,
    }
}

fn draw_shape<D: CoverageTarget<Color = Color>>(
    shape: &Shape,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    match shape {
        Shape::Text(text) => text.draw(font, target),
        Shape::Fill(rect, color) => target.fill_solid(rect, *color),
        Shape::Boxed(rect, outline, fill) => draw_box(*rect, *outline, *fill, target),
        Shape::Glyph(glyph, color) => {
            draw_box(GLYPH, *color, chrome::BLACK, target)?;
            let corner = GLYPH.top_left + Point::new_equal(GLYPH_MODULE);
            for (row, bits) in glyph.iter().enumerate() {
                for column in (0..5).filter(|column| bits & (0b10000 >> column) != 0) {
                    let module = Rectangle::new(
                        corner + Point::new(column * GLYPH_MODULE, row as i32 * GLYPH_MODULE),
                        Size::new_equal(GLYPH_MODULE as u32),
                    );
                    target.fill_solid(&module, *color)?;
                }
            }
            Ok(())
        }
        Shape::Path(path) => {
            stroke::draw_path(&path.points, path.width, path.color, target);
            Ok(())
        }
        Shape::Polygon(path) => {
            stroke::fill_polygon(&path.points, path.color, target);
            Ok(())
        }
        Shape::Arc(arc) => {
            stroke::draw_arc(
                arc.center, arc.radius, arc.width, arc.span, arc.color, target,
            );
            Ok(())
        }
        Shape::Turned(turned) => {
            let (sin, cos) = trig::sin_cos((f32::from(turned.angle) / 10.0).to_radians());
            turned
                .style(font)
                .draw_rotated(&turned.text, turned.center, cos, sin, target)
        }
    }
}

fn draw_box<D: CoverageTarget<Color = Color>>(
    rect: Rectangle,
    outline: Color,
    fill: Color,
    target: &mut D,
) -> Result<(), D::Error> {
    if outline == fill {
        return target.fill_solid(&rect, fill);
    }
    target.fill_solid(&rect, outline)?;
    target.fill_solid(&rect.offset(-1), fill)
}

/// A rectangle from its corners, the far one excluded, as the design gives them.
#[must_use]
pub const fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> Rectangle {
    Rectangle::new(
        Point::new(x0, y0),
        Size::new((x1 - x0) as u32, (y1 - y0) as u32),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    use embedded_graphics::prelude::PointsIter as _;

    fn font() -> FontdueRenderer<'static, Color> {
        FontdueRenderer::new(
            chrome::FontdueRendererCtx::new_rc(),
            20,
            chrome::WHITE,
            chrome::FONTS,
        )
    }

    fn texts(list: &mut List, tops: &[i32]) {
        for &top in tops {
            list.left("KESTREL", 100, top, Face::Mono, 22, chrome::WHITE);
        }
    }

    /// A list built with a text at each of `tops`, and drawn.
    fn built(tops: &[i32]) -> List {
        let mut list = List::default();
        rebuild(&mut list, tops);
        list
    }

    /// Builds `list` again with a text at each of `tops`, and returns what that changed.
    fn rebuild(list: &mut List, tops: &[i32]) -> Dirty {
        list.clear();
        list.set_backdrop(Backdrop::Behind(Pattern::Log));
        texts(list, tops);
        damage(list)
    }

    fn damage(list: &mut List) -> Dirty {
        let mut damage = Dirty::new();
        list.damage(&font(), &mut damage);
        damage
    }

    /// Whether `damage` holds every pixel of `area`.
    fn holds(damage: &Dirty, area: Rectangle) -> bool {
        area.points().all(|point| damage.contains(point))
    }

    #[test]
    fn a_list_keeps_clear_of_the_texts_it_holds_now() {
        let mut list = built(&[100]);
        let first = list.clears();
        list.clear();
        damage(&mut list);
        assert!(list.clears().is_empty());
        rebuild(&mut list, &[300]);
        assert_ne!(list.clears(), first);
        assert_eq!(list.clears(), built(&[300]).clears());

        rebuild(&mut list, &[300, 200]);
        assert_eq!(list.clears(), built(&[300, 200]).clears());
    }

    #[test]
    fn a_list_keeps_each_item_s_bounds() {
        let font = font();
        let mut list = built(&[100, 200]);
        list.fill(
            Rectangle::new(Point::new(40, 150), Size::new(30, 8)),
            chrome::WHITE,
        );
        texts(&mut list, &[300]);
        damage(&mut list);
        let each: std::vec::Vec<_> = list.items.iter().map(|item| bounds(item, &font)).collect();
        let kept: std::vec::Vec<_> = list.marks.iter().map(|mark| mark.area()).collect();
        assert_eq!(kept, each);
    }

    #[test]
    fn only_a_text_that_moves_is_damaged_where_it_was_and_is() {
        let mut list = built(&[100, 200]);
        let (stays, was) = (list.marks[0].area(), list.marks[1].area());
        let changed = rebuild(&mut list, &[100, 300]);
        let is = list.marks[1].area();
        assert!(holds(&changed, was) && holds(&changed, is));
        assert!(!changed.contains(stays.center()));
        assert!(rebuild(&mut list, &[100, 300]).is_empty());
    }

    #[test]
    fn a_pattern_is_damaged_past_a_text_that_leaves_it() {
        let mut list = built(&[100, 300]);
        let clear = list.clears()[1];
        assert!(holds(&rebuild(&mut list, &[100]), clear));
    }

    #[test]
    fn items_drawn_in_another_order_or_once_less_are_damaged() {
        let (under, over) = (rect(100, 100, 140, 140), rect(120, 120, 160, 160));
        let fill = |list: &mut List, fills: &[(Rectangle, Color)]| {
            list.clear();
            for &(area, color) in fills {
                list.fill(area, color);
            }
            damage(list)
        };
        let (white, gray) = ((under, chrome::WHITE), (over, chrome::GRAY));
        for (before, after, changed) in [
            (&[white, gray][..], &[gray, white][..], Point::new(130, 130)),
            (&[gray, white, gray], &[gray, white], Point::new(130, 130)),
            (&[white, gray], &[gray], Point::new(110, 110)),
            (&[gray], &[white, gray], Point::new(110, 110)),
        ] {
            let mut list = List::default();
            fill(&mut list, before);
            let damage = fill(&mut list, after);
            assert!(!damage.is_full());
            assert!(damage.contains(changed), "{before:?} to {after:?}");
        }
    }
}
