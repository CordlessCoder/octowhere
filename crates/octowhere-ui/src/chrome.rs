//! The renderer as octowhere's screens use it: the panel's size, the fonts and the palette.

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};
use fontdue::BakedFont;
use octowhere_renderer::{Framebuffer, RowSpans, color_from_hex, framebuffer::buffer_size};

pub use octowhere_renderer::{
    Clip, CoverageTarget, FontdueRenderer, FontdueRendererCtx, OnBackground, Part, RgbColorExt,
    Window, color_from_rgb, fits,
};

use crate::board::{LCD_HEIGHT, LCD_WIDTH};

// Rgb888 is higher quality, Rgb565 cuts the size of the framebuffer by a third.
// Gray8 is 3x smaller than Rgb888... but I'm not sure we love monochrome.
pub type Color = embedded_graphics::pixelcolor::Rgb565;

pub const DISPLAY_SIZE: Size = Size::new(LCD_WIDTH as u32, LCD_HEIGHT as u32);
pub const DISPLAY_BBOX: Rectangle = Rectangle::new(Point::new_equal(0), DISPLAY_SIZE);
/// The round glass's radius, and the panel's middle.
pub const GLASS: i32 = LCD_WIDTH as i32 / 2;
pub const CENTER: Point = Point::new_equal(GLASS);
// The compass turns half its dial's damage about the middle for the rest.
const _: () = assert!(LCD_WIDTH == LCD_HEIGHT && LCD_WIDTH.is_multiple_of(2));

pub type FB = Framebuffer<
    { buffer_size::<Color>(LCD_WIDTH as usize, LCD_HEIGHT as usize) },
    { LCD_WIDTH as usize },
    { LCD_HEIGHT as usize },
    Color,
>;
pub type Knockout<'a, T> =
    octowhere_renderer::Knockout<'a, T, { LCD_WIDTH as usize }, { LCD_HEIGHT as usize }>;
pub type Recording = octowhere_renderer::Recording<{ LCD_WIDTH as usize }, { LCD_HEIGHT as usize }>;
/// Spans kept per band of damage. The turning dial puts marks on both sides of most rows, and a
/// letter or the slab can sit between them.
pub const DAMAGE_SPANS: usize = 4;
/// What starting another flush region costs, in pixels sent. A flush rectangle grows over a
/// neighbouring span while that wastes no more than this.
pub const FLUSH_OVERHEAD: u32 = 128;
pub type Dirty = RowSpans<
    { LCD_WIDTH as usize },
    { LCD_HEIGHT as usize },
    { LCD_HEIGHT as usize / 2 },
    DAMAGE_SPANS,
>;

// `scale` is the size in px per em the outlines are flattened for; larger text shows the facets.
// At 24 the compass readout matches a much finer flattening. Raising it costs rasterization time
// on every glyph drawn.
fontdue_macros::fontdue_font_from_file!(
    DISPLAY_FONT,
    "../../../assets/fonts/SairaExpanded-SemiBold.ttf",
    scale: 24.0,
    chars: " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~"
);

fontdue_macros::fontdue_font_from_file!(
    MONO_FONT,
    "../../../assets/fonts/MartianMono-Regular.ttf",
    scale: 24.0,
    chars: " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~\u{a9}\u{b0}"
);

fontdue_macros::fontdue_font_from_file!(
    MONO_BOLD_FONT,
    "../../../assets/fonts/MartianMono-Bold.ttf",
    scale: 24.0,
    chars: " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~\u{b0}"
);

// The large readings and the labels the design sets in it take capitals, digits and their
// punctuation; members' names, set in capitals, take the rest of printable ASCII.
fontdue_macros::fontdue_font_from_file!(
    MONO_HEAVY_FONT,
    "../../../assets/fonts/MartianMono-ExtraBold.ttf",
    scale: 24.0,
    chars: " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`{|}~"
);

fontdue_macros::fontdue_font_from_file!(
    SANS_FONT,
    "../../../assets/fonts/HankenGrotesk-Light.ttf",
    scale: 24.0,
    chars: " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~"
);

// Only the identity's title is set in it.
fontdue_macros::fontdue_font_from_file!(
    MARATYPE_FONT,
    "../../../assets/Maratype.otf",
    scale: 24.0,
    chars: "CEHORTW"
);

/// The fonts a `FontdueRenderer` indexes with `font_index`.
pub static FONTS: &[&BakedFont] = &[
    &DISPLAY_FONT,
    &MONO_FONT,
    &MONO_BOLD_FONT,
    &MONO_HEAVY_FONT,
    &MARATYPE_FONT,
    &SANS_FONT,
];
/// Indices into [`FONTS`].
pub const DISPLAY: usize = 0;
pub const MONO: usize = 1;
pub const MONO_BOLD: usize = 2;
pub const MONO_HEAVY: usize = 3;
pub const MARATYPE: usize = 4;
pub const SANS: usize = 5;

// Values come from the reference board; see context/palette-reference.md.
// BLACK is the exception and stays pure. The doctrine asks for a dark neutral field, but an
// unlit pixel on this AMOLED is a contrast step no near-black reaches.
pub const LIME: Color = color_from_hex("#c0fe04");
pub const RED: Color = color_from_hex("#f24723");
pub const ORANGE: Color = color_from_hex("#f1710d");
pub const PURPLE: Color = color_from_hex("#5500e4");
pub const BLUE: Color = color_from_hex("#409de4");
pub const VIOLET: Color = color_from_hex("#b32be5");
pub const GRAY: Color = color_from_hex("#888e98");
pub const WHITE: Color = color_from_hex("#d2d3d6");
pub const BLACK: Color = color_from_hex("#000000");
/// The intro cinematic's opening blue, not a board swatch: the start-up's BOOT and the grid
/// behind it only (owner, 2026-09-26).
pub const DEEP_BLUE: Color = color_from_hex("#000df6");
/// The fault screen's ticker inks, on its red screen only (owner, 2026-09-27): the failed
/// parts' names in the cinematic's fault blue, not a board swatch, and the fault in the board's
/// yellow.
pub const FAULT_BLUE: Color = color_from_hex("#001dff");
pub const FAULT_YELLOW: Color = color_from_hex("#ecdb0b");
/// The compass field's blue noise, from the design's `compass_noise.py`, darkest first: 8-bit
/// channels, since the field dims them before they become colours (2026-09-30 update).
pub const COMPASS_NOISE: [(u8, u8, u8); 6] = [
    (4, 11, 29),
    (6, 19, 49),
    (9, 31, 72),
    (15, 47, 103),
    (25, 66, 140),
    (37, 88, 170),
];
/// The 2026-10-04 screens' structural rules, scroll tracks and progress tracks, and their
/// controls that cannot be used yet: no status meaning (2026-10-04 hand-off).
pub const TRACK: Color = color_from_hex("#30343a");
pub const DISABLED: Color = color_from_hex("#444952");
/// The member face's grid, its lines and the marks where they cross: structure that keeps to
/// true north, with no status meaning and no scale (2026-10-04 hand-off).
pub const GRID_LINE: Color = color_from_hex("#0c1521");
pub const GRID_MARK: Color = color_from_hex("#4b628b");
/// The halftone's purples, darkest first: sparse marks take the dark ones and dense marks the
/// bright (2026-09-30 update). The purple backdrops take them too.
pub const HALFTONE: [Color; 3] = [
    color_from_hex("#180a36"),
    color_from_hex("#250c54"),
    color_from_hex("#371374"),
];
/// `ORANGE` as dim as the halftone's purples, darkest first, for the patterns behind what gives
/// something up and behind help: attention, at the level of a texture.
pub const HAZARD: [Color; 3] = [
    color_from_hex("#190c01"),
    color_from_hex("#2a1402"),
    color_from_hex("#401e03"),
];

/// `color` dimmed toward black, `level` of 255 of the way from it. The designs' dim marks and
/// fields are tokens seen this way, not colours of their own.
#[must_use]
pub fn shade(color: Color, level: u8) -> Color {
    BLACK.lerp(&color, level)
}

/// The cells of the largest glyph raster any screen draws, the start-up's fault screens' doubled
/// text. A raster this large, made before the heap fills, never has to grow: growing needs the old
/// and the new block at once, in one of the heap's two regions, which the start-up's other
/// buffers can leave without room.
pub const RASTER_CELLS: usize = 8_859;

/// A buffer for [`FontdueRendererCtx::use_raster`], which the firmware makes first thing at boot.
#[must_use]
pub fn raster_buffer() -> alloc::vec::Vec<f32> {
    alloc::vec::Vec::with_capacity(RASTER_CELLS)
}

/// The smallest rectangle around both, leaving out one with no area.
#[must_use]
pub fn union(a: Rectangle, b: Rectangle) -> Rectangle {
    match (a.bottom_right(), b.bottom_right()) {
        (Some(a_end), Some(b_end)) => Rectangle::with_corners(
            a.top_left.component_min(b.top_left),
            a_end.component_max(b_end),
        ),
        (None, _) => b,
        (_, None) => a,
    }
}
