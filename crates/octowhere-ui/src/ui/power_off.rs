//! The confirmation the power key's long press opens, and what shows while the board powers
//! off.

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};

use super::{
    backdrop,
    gesture::{GestureEvent, Micros},
    icon::Glyph,
    motion::{self, shut},
    rest::Rest,
    second::{self, Rail, Slide},
    smooth,
    text::{self, style},
};
use crate::chrome::{self, Color, CoverageTarget, FontdueRenderer, MONO, OnBackground};

/// Left untouched this long, the confirmation cancels itself.
pub const TIMEOUT: Micros = 10_000_000;
/// How long the panel takes to shut once the slide confirms.
pub const SHUT: Micros = shut::DURATION;

const CENTER_X: f32 = 233.0;
const POWER: Glyph = [0b00100, 0b00100, 0b10001, 0b10001, 0b01110];
const RAIL: Rail = Rail {
    handle: Rectangle::new(Point::new(83, 225), Size::new(60, 64)),
    travel: 240,
    // From under the action line to over the help, and past the handle either side.
    grab: Rectangle::new(Point::new(40, 180), Size::new(140, 138)),
};
/// The slide's rows, all a drag redraws.
pub const SLIDER: Rectangle = Rectangle::new(Point::new(83, 225), Size::new(300, 64));
const GUIDE: Rectangle = Rectangle::new(Point::new(83, 256), Size::new(300, 3));
const HELP: [(&str, i32); 2] = [
    ("RELEASE IN TARGET TO CONFIRM", 323),
    ("HOLD KEY TO WAKE", 346),
];

/// What the backdrop keeps clear of: the texts, the button, the icon and the slide, each by at
/// least 2 px.
const CLEAR: [Rectangle; 9] = [
    Rectangle::new(Point::new(140, 27), Size::new(186, 27)),
    Rectangle::new(Point::new(170, 63), Size::new(126, 20)),
    Rectangle::new(Point::new(81, 94), Size::new(104, 48)),
    Rectangle::new(Point::new(328, 90), Size::new(40, 40)),
    Rectangle::new(Point::new(89, 162), Size::new(156, 15)),
    Rectangle::new(Point::new(81, 223), Size::new(304, 68)),
    Rectangle::new(Point::new(121, 321), Size::new(224, 17)),
    Rectangle::new(Point::new(168, 344), Size::new(130, 17)),
    Rectangle::new(Point::new(155, 395), Size::new(156, 20)),
];

/// How the screen showed when the key opened the confirmation, to go back to on a cancel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Prior {
    pub rest: Rest,
    /// The display's level then.
    pub level: u8,
    /// When the key opened it, so that a dim or darkening resumes with the time it had left.
    pub at: Micros,
}

/// What a step of the confirmation decided.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Answer {
    Stay,
    Cancel,
    Confirm,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PowerOff {
    slide: Slide,
    /// The last touch, or when the confirmation came fully into view, whichever is later.
    since: Micros,
    /// When the slide confirmed it, and the step of its shutting drawn.
    confirmed: Option<(Micros, u32)>,
    prior: Prior,
}

impl PowerOff {
    /// Opens over a screen that showed as `prior`, fully in view from `shown`.
    #[must_use]
    pub fn new(shown: Micros, prior: Prior) -> Self {
        Self {
            slide: Slide::default(),
            since: shown,
            confirmed: None,
            prior,
        }
    }

    /// Handles a gesture. Once confirmed, nothing more is taken.
    pub fn handle(&mut self, event: &GestureEvent, now: Micros) -> Answer {
        if self.confirmed.is_some() {
            return Answer::Stay;
        }
        if self.slide.handle(&RAIL, event) {
            self.slide.arrive(&RAIL);
            self.confirmed = Some((now, 0));
            return Answer::Confirm;
        }
        match *event {
            GestureEvent::Tap(point) if second::in_top_cap(point) => Answer::Cancel,
            _ => Answer::Stay,
        }
    }

    /// Restarts the time left before the confirmation cancels itself.
    pub fn touched(&mut self, now: Micros) {
        self.since = self.since.max(now);
    }

    /// When the confirmation cancels itself, while it has not been confirmed.
    #[must_use]
    pub fn deadline(&self) -> Option<Micros> {
        self.confirmed.is_none().then_some(self.since + TIMEOUT)
    }

    /// When the slide confirmed it.
    #[must_use]
    pub fn confirmed(&self) -> Option<Micros> {
        self.confirmed.map(|(at, _)| at)
    }

    /// Moves the shutting on to `now`, once confirmed, and returns whether its picture changed.
    pub fn step(&mut self, now: Micros) -> bool {
        let Some((at, step)) = &mut self.confirmed else {
            return false;
        };
        let is = motion::steps(*at, now);
        core::mem::replace(step, is) != is
    }

    #[must_use]
    pub fn prior(&self) -> Prior {
        self.prior
    }

    pub fn draw<D: CoverageTarget<Color = Color>>(
        &self,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        if let Some((_, step)) = self.confirmed {
            return shut::draw(step, SLIDER, font, target);
        }
        backdrop::draw_chevrons(u8::MAX, &CLEAR, target)?;
        self.draw_page(font, target)
    }

    /// The confirmation without its backdrop.
    fn draw_page<D: CoverageTarget<Color = Color>>(
        &self,
        font: &FontdueRenderer<'static, Color>,
        target: &mut D,
    ) -> Result<(), D::Error> {
        second::draw_heading("POWER OFF", "SYSTEM / POWER", font, target)?;
        second::ICON.draw(&POWER, chrome::ORANGE, 5, target)?;
        second::draw_button("CANCEL", second::BUTTON, false, font, target)?;
        let action = style(font, chrome::ORANGE, 14, MONO);
        let line = "SLIDE TO POWER OFF";
        let pen = Point::new(
            text::pen_x_for_ink_left(&action, line, 91),
            text::baseline_for_ink_top(&action, line, 164),
        );
        action.draw_on_baseline(
            line,
            pen,
            &mut OnBackground::new(&mut *target, chrome::BLACK),
        )?;
        self.draw_slider(target)?;
        let help = style(font, chrome::GRAY, 13, MONO);
        for (line, top) in HELP {
            let pen = Point::new(
                text::pen_x_for_ink_centre(&help, line, CENTER_X),
                text::baseline_for_ink_top(&help, line, top),
            );
            help.draw_on_baseline(
                line,
                pen,
                &mut OnBackground::new(&mut *target, chrome::BLACK),
            )?;
        }
        second::draw_footer("AUTO CANCEL / 10 S", second::Accents::FULL, font, target)
    }

    /// The guide, the target, and the orange track to the handle with its arrow.
    fn draw_slider<D: CoverageTarget<Color = Color>>(
        &self,
        target: &mut D,
    ) -> Result<(), D::Error> {
        target.fill_solid(&SLIDER, chrome::BLACK)?;
        target.fill_solid(&GUIDE, chrome::shade(chrome::GRAY, 145))?;
        let goal = RAIL.target();
        target.fill_solid(&goal, chrome::ORANGE)?;
        target.fill_solid(&goal.offset(-1), chrome::BLACK)?;
        let handle = RAIL.handle_at(self.slide.travel());
        let track = Rectangle::with_corners(
            RAIL.handle.top_left,
            handle.bottom_right().unwrap_or(handle.top_left),
        );
        target.fill_solid(&track, chrome::ORANGE)?;
        let (x, y) = (handle.center().x as f32, 257.0);
        let arrow = &mut OnBackground::new(&mut *target, chrome::ORANGE);
        smooth::rect(
            arrow,
            (x - 19.0, y - 4.0),
            (x + 11.0, y + 4.0),
            chrome::BLACK,
        )?;
        // The head narrows by a pixel a row either side of its middle, to a point 14 px on.
        for row in -14..14 {
            let off_middle = if row < 0 {
                -row as f32 - 0.5
            } else {
                row as f32 + 0.5
            };
            let top = y + row as f32;
            smooth::rect(
                arrow,
                (x + 9.0, top),
                (x + 23.0 - off_middle, top + 1.0),
                chrome::BLACK,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use embedded_graphics::prelude::PointsIter as _;

    use super::*;
    use crate::chrome::{DISPLAY_BBOX, FB, FONTS, FontdueRendererCtx};

    #[test]
    fn the_backdrop_keeps_clear_of_all_but_the_rules() {
        let page = PowerOff::new(
            0,
            Prior {
                rest: Rest::Awake,
                level: u8::MAX,
                at: 0,
            },
        );
        let font = FontdueRenderer::new(FontdueRendererCtx::new_rc(), 20, chrome::WHITE, FONTS);
        let mut fb = FB::boxed();
        page.draw_page(&font, &mut *fb).unwrap();
        // The rules cross the page from column 83 to 382.
        let ruled = |y| (83..383).all(|x| fb.pixel(Point::new(x, y)) != Some(chrome::BLACK));
        for point in DISPLAY_BBOX.points() {
            if fb.pixel(point) != Some(chrome::BLACK) && !ruled(point.y) {
                let kept = CLEAR.iter().any(|clear| clear.offset(-2).contains(point));
                assert!(kept, "{point:?} is drawn close to the backdrop");
            }
        }
    }
}
