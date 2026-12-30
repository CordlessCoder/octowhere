//! Panels unlike octowhere's: wide and tall ones, three at once, with one framebuffer each.

use std::sync::Mutex;

use embedded_graphics::{pixelcolor::Rgb565, prelude::*, primitives::Rectangle};
use octowhere_renderer::{
    Clip, CoverageTarget, FontdueRenderer, FontdueRendererCtx, Framebuffer, Knockout, Recording,
    RowSpans, fontdue::BakedFont, framebuffer::buffer_size,
};

const WIDTH: usize = 428;
const HEIGHT: usize = 142;
const BYTES: usize = buffer_size::<Rgb565>(WIDTH, HEIGHT);
type Frame = Framebuffer<BYTES, WIDTH, HEIGHT, Rgb565>;
type Damage = RowSpans<WIDTH, HEIGHT, { HEIGHT / 2 }, 4>;

fontdue_macros::fontdue_font_from_file!(
    FONT,
    "../../../assets/fonts/MartianMono-Bold.ttf",
    scale: 24.0,
    chars: " %0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"
);
static FONTS: &[&BakedFont] = &[&FONT];

fn assert_all<const N: usize, const W: usize, const H: usize>(
    fb: &Framebuffer<N, W, H, Rgb565>,
    color: Rgb565,
    what: &str,
) {
    for y in 0..H as i32 {
        for x in 0..W as i32 {
            assert_eq!(
                fb.pixel(Point::new(x, y)),
                Some(color),
                "{what} at {x}, {y}"
            );
        }
    }
    assert_eq!(fb.pixel(Point::new(W as i32, 0)), None);
    assert_eq!(fb.pixel(Point::new(0, H as i32)), None);
}

/// Draws past every edge through each view that holds the panel's size.
fn reaches_every_edge<const N: usize, const W: usize, const H: usize, const BANDS: usize>() {
    let mut fb = Framebuffer::<N, W, H, Rgb565>::boxed();
    let past = |target: &mut dyn FnMut(i32, i32, &[u8])| {
        let row = vec![u8::MAX; W + 6];
        for y in -2..H as i32 + 2 {
            target(-3, y, &row);
        }
    };

    past(&mut |x, y, row| fb.blend_row(x, y, row, Rgb565::RED));
    assert_all(&fb, Rgb565::RED, "blended");

    let damage = RowSpans::<W, H, BANDS, 2>::new_full();
    let mut clip = Clip::new(&mut *fb, &damage);
    past(&mut |x, y, row| clip.blend_row(x, y, row, Rgb565::GREEN));
    assert_all(&fb, Rgb565::GREEN, "clipped");

    Knockout::<_, W, H>::new(&mut *fb, -2..H as i32 + 2, 0..0, Rgb565::BLUE).finish();
    assert_all(&fb, Rgb565::BLUE, "knocked out");

    let mut text = Knockout::<_, W, H>::new(&mut *fb, 0..H as i32, 0..0, Rgb565::BLACK);
    past(&mut |x, y, row| text.blend_row(x, y, row, Rgb565::YELLOW));
    text.finish();
    assert_all(&fb, Rgb565::YELLOW, "drawn through the knockout");

    let mut recording = Recording::<W, H>::with_capacity(0);
    past(&mut |x, y, row| recording.blend_row(x, y, row, Rgb565::WHITE));
    let part = recording.part();
    recording.draw(&part, 0..W as i32, Rgb565::WHITE, &mut *fb);
    assert_all(&fb, Rgb565::WHITE, "recorded");
}

#[test]
fn a_wide_panel_is_drawn_to_its_edges() {
    reaches_every_edge::<BYTES, WIDTH, HEIGHT, { HEIGHT / 2 }>();
}

#[test]
fn a_tall_panel_is_drawn_to_its_edges() {
    reaches_every_edge::<BYTES, HEIGHT, WIDTH, { WIDTH / 2 }>();
}

/// What one panel shows: a word and where its pen starts.
type Shown = (&'static str, Point);

fn draw<D: CoverageTarget<Color = Rgb565>>(
    font: &FontdueRenderer<'static, Rgb565>,
    (word, pen): Shown,
    target: &mut D,
) {
    let _ = target.fill_solid(&target.bounding_box(), Rgb565::BLACK);
    let _ = font.draw_on_baseline(word, pen, target);
}

/// Each panel repaints only a step's damage in its one framebuffer and is sent only that, and
/// must then show what drawing the step whole gives.
#[test]
fn one_framebuffer_a_panel_keeps_three_panels_current() {
    static FRAMES: Mutex<[Frame; 3]> = Mutex::new([const { Frame::new() }; 3]);
    let steps: [[Shown; 3]; 4] = [
        [
            ("TRAVEL", Point::new(10, 60)),
            ("82%", Point::new(300, 40)),
            ("", Point::zero()),
        ],
        [
            ("TRAVEL", Point::new(14, 62)),
            ("81%", Point::new(300, 40)),
            ("DESK", Point::new(-8, 141)),
        ],
        [
            ("LINK", Point::new(330, 90)),
            ("81%", Point::new(300, 40)),
            ("LAPTOP", Point::new(-8, 141)),
        ],
        [
            ("", Point::zero()),
            ("8%", Point::new(300, 40)),
            ("LAPTOP", Point::new(-8, 20)),
        ],
    ];

    let font = FontdueRenderer::new(FontdueRendererCtx::new_rc(4_000), 48, Rgb565::WHITE, FONTS);
    let mut frames = FRAMES.lock().unwrap();
    let mut panels = [(); 3].map(|()| Frame::boxed());
    let mut shown = [("", Point::zero()); 3];
    for (step, words) in steps.into_iter().enumerate() {
        for (index, word) in words.into_iter().enumerate() {
            let mut damage = Damage::new();
            let before = core::mem::replace(&mut shown[index], word);
            if before != word {
                damage.add(font.baseline_bounds(before.0, before.1));
                damage.add(font.baseline_bounds(word.0, word.1));
            }
            let frame = &mut frames[index];
            draw(&font, word, &mut Clip::new(frame, &damage));
            for region in damage.rectangles(128) {
                send(frame, &mut panels[index], region);
            }

            let mut whole = Frame::boxed();
            draw(&font, word, &mut *whole);
            assert!(
                panels[index].buffer() == whole.buffer(),
                "step {step}, panel {index}"
            );
        }
    }
}

fn send(from: &Frame, to: &mut Frame, region: Rectangle) {
    let (left, top) = (region.top_left.x as usize, region.top_left.y as usize);
    for y in top..top + region.size.height as usize {
        let start = (y * WIDTH + left) * 2;
        let row = start..start + region.size.width as usize * 2;
        to.buffer_mut()[row.clone()].copy_from_slice(&from.buffer()[row]);
    }
}
