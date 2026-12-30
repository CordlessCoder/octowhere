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
use octowhere_trig as trig;

use super::{
    backdrop::{self, Backdrop},
    gesture::Micros,
    icon::{Glyph, Tile},
    reveal::{Reveal, draw_revealed, revealed_bounds},
    shift, smooth, startup, stroke,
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
    /// The pen's whole travel centred on `x`, so that no figure moves the others.
    Travel,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Vertical {
    /// Ink starts on `y`.
    Top,
    /// A capital's ink would start on `y`, so a name sits on one baseline whatever its letters.
    Cap,
    /// Ink centred on `y`.
    Middle,
    /// The baseline is on `y`.
    Baseline,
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
    /// The colour under the text, which its edges blend with, or `None` to blend with whatever is
    /// there.
    pub on: Option<Color>,
    pub reveal: Reveal,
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
            on: Some(chrome::BLACK),
            reveal: Reveal::WHOLE,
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
        self.on = Some(on);
        self
    }

    /// Over more than one colour.
    #[must_use]
    pub fn over(mut self) -> Self {
        self.on = None;
        self
    }

    #[must_use]
    pub fn reveal(mut self, reveal: Reveal) -> Self {
        self.reveal = reveal;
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
            Align::Travel => libm::roundf(x as f32 - style.advance(&self.text) / 2.0) as i32,
        };
        let baseline = match self.vertical {
            Vertical::Top => text::baseline_for_ink_top(style, &self.text, y),
            Vertical::Cap => y + text::cap(style),
            Vertical::Middle => text::baseline_for_ink_middle(style, &self.text, y as f32),
            Vertical::Baseline => y,
        };
        Point::new(x, baseline)
    }

    /// Everything it covers, at any stage of its reveal.
    #[must_use]
    pub fn bounds(&self, font: &FontdueRenderer<'static, Color>) -> Rectangle {
        let style = self.style(font);
        let pen = self.pen(&style);
        if self.reveal == Reveal::WHOLE {
            style.baseline_bounds(&self.text, pen).offset(1)
        } else {
            revealed_bounds(&style, &self.text, pen)
        }
    }

    pub fn draw<D: CoverageTarget<Color = Color>>(
        &self,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        let style = self.style(font);
        let pen = self.pen(&style);
        match self.on {
            Some(on) => {
                let target = &mut OnBackground::new(target, on);
                draw_revealed(&style, &self.text, pen, self.reveal, target)
            }
            None => draw_revealed(&style, &self.text, pen, self.reveal, target),
        }
    }
}

/// A line of runs in Mono or Mono Bold, centred by its pen's travel as one, its capitals' tops on
/// `top`.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Tokens {
    pub text: Line,
    /// Where each run ends in `text`, and whether it is Bold.
    pub runs: Vec<(u8, bool), 6>,
    pub size: u8,
    pub color: Color,
    pub top: i16,
    pub reveal: Reveal,
}

impl Tokens {
    #[must_use]
    pub fn new(runs: &[(&str, bool)], size: u8, color: Color, top: i32) -> Self {
        let mut tokens = Self {
            text: Line::new(),
            runs: Vec::new(),
            size,
            color,
            top: top as i16,
            reveal: Reveal::WHOLE,
        };
        for &(text, bold) in runs {
            _ = tokens.text.push_str(text);
            _ = tokens.runs.push((tokens.text.len() as u8, bold));
        }
        tokens
    }

    fn style(
        &self,
        font: &FontdueRenderer<'static, Color>,
        bold: bool,
    ) -> FontdueRenderer<'static, Color> {
        let face = if bold { Face::Bold } else { Face::Mono };
        style(font, self.color, u32::from(self.size), face.index())
    }

    /// Each run, where it starts in the line, and whether it is Bold.
    fn each(&self) -> impl Iterator<Item = (&str, usize, bool)> + '_ {
        let mut start = 0;
        self.runs.iter().map(move |&(end, bold)| {
            let from = core::mem::replace(&mut start, usize::from(end));
            (&self.text[from..start], from, bold)
        })
    }

    #[must_use]
    pub fn width(&self, font: &FontdueRenderer<'static, Color>) -> f32 {
        self.each()
            .map(|(run, _, bold)| self.style(font, bold).advance(run))
            .sum()
    }

    /// Each run, how much of it shows, its style and its pen.
    fn placed<'t>(
        &'t self,
        font: &'t FontdueRenderer<'static, Color>,
    ) -> impl Iterator<Item = (&'t str, Reveal, FontdueRenderer<'static, Color>, Point)> + 't {
        let baseline = i32::from(self.top) + text::cap(&self.style(font, false));
        let mut x = chrome::CENTER.x as f32 - self.width(font) / 2.0;
        self.each().map(move |(run, from, bold)| {
            let style = self.style(font, bold);
            let pen = Point::new(libm::roundf(x) as i32, baseline);
            x += style.advance(run);
            (run, self.reveal.part(from, run.len()), style, pen)
        })
    }

    #[must_use]
    pub fn bounds(&self, font: &FontdueRenderer<'static, Color>) -> Rectangle {
        self.placed(font)
            .map(|(run, _, style, pen)| revealed_bounds(&style, run, pen))
            .fold(Rectangle::zero(), chrome::union)
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum Shape {
    Text(Text),
    Tokens(Tokens),
    Fill(Rectangle, Color),
    /// These rows of the glass, edge to edge.
    Across(i16, i16, Color),
    /// An outline in the first colour, this many pixels wide, around a fill in the second.
    Boxed(Rectangle, u8, Color, Color),
    /// A row of an icon's modules from its left end, each this wide: bit 4 the leftmost.
    Modules(Point, u8, u8, Color),
    /// Stripes at 45° across a box.
    Hatch(Rectangle, Color),
    /// The device's mark as an icon, filling a square.
    Mark(Rectangle, Color),
    /// Nothing: a box that a scatter behind the list keeps off.
    Space(Rectangle),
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

/// The most boxes a backdrop keeps clear of.
const CLEARS: usize = 48;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Item {
    pub shape: Shape,
    /// Drawn only inside this.
    pub clip: Option<Rectangle>,
}

/// Where the status glyph sits, in a frame one pixel wide.
const GLYPH: Tile = Tile {
    corner: Point::new(342, 96),
    module: 6,
    padding: 6,
};
/// The glass's edge, and past it by the pixel shift's reach so that what goes across meets the
/// edge shifted.
const ACROSS: f32 = (chrome::GLASS + shift::REACH) as f32;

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
        .map(|mark| mark.area().offset(backdrop::GAP))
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

    /// The largest box an item paints solid, which a clear before the list can leave.
    #[must_use]
    pub fn painted(&self) -> Option<Rectangle> {
        let solid = |(item, mark): (&Item, &Mark)| match item.shape {
            Shape::Fill(..) | Shape::Boxed(..) => Some(mark.area()),
            Shape::Across(top, bottom, _) if item.clip.is_none() => Some(smooth::disc_solid(
                top.into()..bottom.into(),
                chrome::CENTER,
                ACROSS,
            )),
            _ => None,
        };
        let items = self.items.iter().zip(&self.marks);
        items
            .filter_map(solid)
            .max_by_key(|area| area.size.width * area.size.height)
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
        self.framed(rect, 1, color);
    }

    /// A box over black, its outline `width` pixels wide.
    pub fn framed(&mut self, rect: Rectangle, width: u8, color: Color) {
        self.push(Shape::Boxed(rect, width, color, chrome::BLACK));
    }

    pub fn boxed(&mut self, rect: Rectangle, outline: Color, fill: Color) {
        self.push(Shape::Boxed(rect, 1, outline, fill));
    }

    /// The status glyph in its frame.
    pub fn glyph(&mut self, glyph: Glyph, color: Color) {
        self.outline(GLYPH.bounds(), color);
        self.modules(GLYPH, &glyph, color, 5);
    }

    /// An icon in its frame, with the first `rows` rows of its modules.
    pub fn tile(&mut self, tile: Tile, glyph: &Glyph, color: Color, rows: u8) {
        self.framed(tile.bounds(), tile.frame() as u8, color);
        self.modules(tile, glyph, color, rows);
    }

    fn modules(&mut self, tile: Tile, glyph: &Glyph, color: Color, rows: u8) {
        for (row, &bits) in (0..rows).zip(glyph) {
            let corner = tile.rows(row, row + 1).top_left;
            self.push(Shape::Modules(corner, tile.module as u8, bits, color));
        }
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

    /// `text` with an item for each character, so that a change damages only the characters it
    /// changes. While it reveals it is one item: its block ends where the whole text's pens do.
    pub fn glyphs(&mut self, text: &Text, font: &FontdueRenderer<'static, Color>) {
        if text.reveal.glyphs() < text.text.len() {
            return self.text(text.clone());
        }
        let style = text.style(font);
        let pen = text.pen(&style);
        for (c, (_, offset, _)) in text.text.chars().zip(style.pens(&text.text)) {
            let mut glyph = Line::new();
            _ = glyph.push(c);
            if c != ' ' {
                self.text(Text {
                    text: glyph,
                    align: Align::Pen,
                    vertical: Vertical::Baseline,
                    reveal: Reveal::WHOLE,
                    x: (pen.x + libm::roundf(offset) as i32) as i16,
                    y: pen.y as i16,
                    ..*text
                });
            }
        }
    }

    /// Keeps the first `count` items.
    pub fn truncate(&mut self, count: usize) {
        self.items.truncate(count);
    }

    /// Fills the first item, a box, with `ground`, and draws everything on it in black.
    pub fn knock_out(&mut self, ground: Color) {
        for (index, item) in self.items.iter_mut().enumerate() {
            match &mut item.shape {
                Shape::Text(text) => (text.color, text.on) = (chrome::BLACK, Some(ground)),
                Shape::Tokens(tokens) => tokens.color = chrome::BLACK,
                Shape::Boxed(_, _, outline, fill) => {
                    *outline = if index == 0 { ground } else { chrome::BLACK };
                    *fill = ground;
                }
                Shape::Fill(_, color)
                | Shape::Across(.., color)
                | Shape::Modules(.., color)
                | Shape::Hatch(_, color)
                | Shape::Mark(_, color) => {
                    *color = chrome::BLACK;
                }
                Shape::Space(_) => {}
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
        self.backdrop.draw(&self.clears(), font, target)?;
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
        // First, since a box costs nothing to add to damage that is full.
        let shown = self.show_backdrop(damage);
        let gap = backdrop.uncovers();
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
        self.damage_backdrop(shown, font, damage);
    }

    /// Puts `backdrop` behind the same items, and marks in `damage` what that changes.
    pub fn change_backdrop(
        &mut self,
        backdrop: Backdrop,
        font: &FontdueRenderer<'static, Color>,
        damage: &mut Dirty,
    ) {
        self.backdrop = backdrop;
        let shown = self.show_backdrop(damage);
        let clears = clears(&self.marks);
        Backdrop::damage((shown, &clears), (backdrop, &clears), font, damage);
    }

    /// Takes the backdrop as shown, and returns the one that was, all the panel marked if the new
    /// one replaces it.
    fn show_backdrop(&mut self, damage: &mut Dirty) -> Backdrop {
        let shown = core::mem::replace(&mut self.shown, self.backdrop);
        if self.backdrop.replaces(shown) {
            damage.make_full();
        }
        shown
    }

    /// Marks what the backdrop changes. It is on its own to keep its boxes off the stack while
    /// text is laid out.
    #[inline(never)]
    fn damage_backdrop(
        &self,
        shown: Backdrop,
        font: &FontdueRenderer<'static, Color>,
        damage: &mut Dirty,
    ) {
        let (before, after) = (clears(&self.before), clears(&self.marks));
        Backdrop::damage((shown, &before), (self.backdrop, &after), font, damage);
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
        Shape::Text(text) => text.bounds(font),
        Shape::Tokens(tokens) => tokens.bounds(font),
        Shape::Fill(rect, _)
        | Shape::Boxed(rect, ..)
        | Shape::Hatch(rect, _)
        | Shape::Mark(rect, _)
        | Shape::Space(rect) => *rect,
        Shape::Across(top, bottom, _) => rect(
            0,
            i32::from(*top),
            chrome::DISPLAY_SIZE.width as i32,
            i32::from(*bottom),
        ),
        Shape::Modules(corner, module, ..) => {
            let module = u32::from(*module);
            Rectangle::new(*corner, Size::new(5 * module, module))
        }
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
        Shape::Tokens(tokens) => {
            let target = &mut OnBackground::new(target, chrome::BLACK);
            for (run, reveal, style, pen) in tokens.placed(font) {
                draw_revealed(&style, run, pen, reveal, target)?;
            }
            Ok(())
        }
        Shape::Fill(rect, color) => target.fill_solid(rect, *color),
        Shape::Across(top, bottom, color) => {
            draw_across((*top).into()..(*bottom).into(), *color, target)
        }
        Shape::Boxed(rect, width, outline, fill) => {
            if outline == fill {
                return target.fill_solid(rect, *fill);
            }
            target.fill_solid(rect, *outline)?;
            target.fill_solid(&rect.offset(-i32::from(*width)), *fill)
        }
        Shape::Modules(corner, module, bits, color) => {
            let module = i32::from(*module);
            for column in (0..5).filter(|column| bits & (0b10000 >> column) != 0) {
                let corner = *corner + Point::new(column * module, 0);
                let area = Rectangle::new(corner, Size::new_equal(module as u32));
                target.fill_solid(&area, *color)?;
            }
            Ok(())
        }
        Shape::Hatch(rect, color) => {
            draw_hatch(*rect, *color, target);
            Ok(())
        }
        Shape::Mark(bounds, color) => startup::draw_mark_icon(*bounds, *color, target),
        Shape::Space(_) => Ok(()),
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

/// Stripes 15 px of every 35 along a row, each a pixel further left a row down. Their edges run
/// through pixels' corners, and so halve the pixels they cross.
fn draw_hatch<D: CoverageTarget<Color = Color>>(area: Rectangle, color: Color, target: &mut D) {
    let mut coverage = [0; chrome::DISPLAY_SIZE.width as usize];
    for row in 0..area.size.height as usize {
        let cells = &mut coverage[..area.size.width as usize];
        for (column, cover) in cells.iter_mut().enumerate() {
            *cover = match (column + row + 27) % 35 {
                ..14 => 255,
                14 | 34 => 128,
                _ => 0,
            };
        }
        target.blend_row(area.top_left.x, area.top_left.y + row as i32, cells, color);
    }
}

/// Fills `rows` of the glass, edge to edge.
pub fn draw_across<D: CoverageTarget<Color = Color>>(
    rows: core::ops::Range<i32>,
    color: Color,
    target: &mut D,
) -> Result<(), D::Error> {
    smooth::disc_rows(target, rows, chrome::CENTER, ACROSS, color)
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
    use crate::ui::backdrop::Pattern;

    use embedded_graphics::prelude::PointsIter as _;

    fn font() -> FontdueRenderer<'static, Color> {
        FontdueRenderer::new(
            chrome::FontdueRendererCtx::new_rc(chrome::RASTER_CELLS),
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
    fn a_text_that_stays_past_one_that_goes_keeps_its_own_box() {
        let mut list = built(&[100, 200, 300]);
        let stay = [list.marks[1].area(), list.marks[2].area()];
        let changed = rebuild(&mut list, &[200, 300]);
        assert!(!changed.contains(stay[0].center()) && !changed.contains(stay[1].center()));
        assert_eq!([list.marks[0].area(), list.marks[1].area()], stay);
        assert!(rebuild(&mut list, &[200, 300]).is_empty());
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
