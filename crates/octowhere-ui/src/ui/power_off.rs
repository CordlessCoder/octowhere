//! The confirmation the power key's long press opens, and what shows while the board powers
//! off.

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};

use super::{
    backdrop::Backdrop,
    gesture::{GestureEvent, Micros},
    icon::Glyph,
    list::{Face, List, rect},
    motion::{self, shut},
    settings,
    slide::{Slide, Track},
};
use crate::chrome::{self, CENTER};

/// Left untouched this long, the confirmation cancels itself.
pub const TIMEOUT: Micros = 10_000_000;
/// How long the panel takes to shut once the slide confirms.
pub const SHUT: Micros = shut::DURATION;

const POWER: Glyph = [0b00100, 0b00100, 0b10001, 0b10001, 0b01110];
const SLIDE: Track = Track {
    // From under the action line to over the help, and past the handle either side.
    grab: rect(40, 180, 180, 318),
    travel: 240,
};
const HANDLE: i32 = 60;
/// The slide's box, which its colour takes the panel from.
pub const SLIDER: Rectangle = Rectangle::new(Point::new(83, 225), Size::new(300, 64));
const GUIDE: Rectangle = Rectangle::new(Point::new(83, 256), Size::new(300, 3));
const HELP: [(&str, i32); 2] = [
    ("RELEASE IN TARGET TO CONFIRM", 323),
    ("HOLD KEY TO WAKE", 346),
];

/// What the backdrop keeps clear of: the texts, the button, the icon and the slide, each by at
/// least 2 px.
pub const CLEAR: [Rectangle; 9] = [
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

/// What a step of the confirmation decided.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Answer {
    Stay,
    Cancel,
    Confirm,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PowerOff {
    slide: Slide,
    /// When the slide confirmed it, and the step of its shutting drawn.
    confirmed: Option<(Micros, u32)>,
}

impl PowerOff {
    /// Handles a gesture. Once confirmed, nothing more is taken.
    pub fn handle(&mut self, event: &GestureEvent, now: Micros) -> Answer {
        if self.confirmed.is_some() {
            return Answer::Stay;
        }
        if self.slide.handle(event, now, &SLIDE) {
            self.confirmed = Some((now, 0));
            return Answer::Confirm;
        }
        match *event {
            GestureEvent::Tap(point) if settings::in_top_cap(point) => Answer::Cancel,
            _ => Answer::Stay,
        }
    }

    /// When the slide confirmed it.
    #[must_use]
    pub fn confirmed(&self) -> Option<Micros> {
        self.confirmed.map(|(at, _)| at)
    }

    /// Whether a handle let go short still goes back at `now`.
    pub fn slides(&mut self, now: Micros) -> bool {
        self.slide.step(now)
    }

    /// Moves the shutting on to `now`, once confirmed, and returns whether its picture changed.
    pub fn step(&mut self, now: Micros) -> bool {
        let Some((at, step)) = &mut self.confirmed else {
            return false;
        };
        let is = motion::steps(*at, now);
        core::mem::replace(step, is) != is
    }

    /// The step of its shutting to draw, once confirmed.
    #[must_use]
    pub fn shutting(&self) -> Option<u32> {
        self.confirmed.map(|(_, step)| step)
    }

    /// Builds the confirmation, which shows until it is confirmed.
    pub fn view(&self, now: Micros, list: &mut List) {
        list.set_backdrop(Backdrop::PowerOff);
        settings::view_heading("POWER OFF", "SYSTEM / POWER", list);
        list.tile(settings::ICON, &POWER, chrome::ORANGE, 5);
        settings::view_button("CANCEL", list);
        list.left(
            "SLIDE TO POWER OFF",
            91,
            164,
            Face::Mono,
            14,
            chrome::ORANGE,
        );
        view_slider(list, self.slide.travel(now, &SLIDE));
        for (line, top) in HELP {
            list.centred(line, CENTER.x, top, Face::Mono, 13, chrome::GRAY);
        }
        settings::view_footer("AUTO CANCEL / 10 S", settings::Accents::FULL, list);
    }
}

/// The guide, the target, and the orange track to the handle carried `travel`, with its arrow.
fn view_slider(list: &mut List, travel: i32) {
    list.fill(SLIDER, chrome::BLACK);
    list.fill(GUIDE, chrome::shade(chrome::GRAY, 145));
    let Point { x: left, y: top } = SLIDER.top_left;
    let track = |from, to| rect(left + from, top, left + to, top + 64);
    list.outline(track(SLIDE.travel, SLIDE.travel + HANDLE), chrome::ORANGE);
    list.fill(track(0, travel + HANDLE), chrome::ORANGE);
    let (x, y) = (track(travel, travel + HANDLE).center().x, 257);
    list.fill(rect(x - 19, y - 4, x + 11, y + 4), chrome::BLACK);
    let quarters = |x: i32, y: i32| (4 * x as i16, 4 * y as i16);
    list.polygon(
        &[
            quarters(x + 9, y - 14),
            quarters(x + 23, y),
            quarters(x + 9, y + 14),
        ],
        chrome::BLACK,
    );
}

#[cfg(test)]
mod tests {
    use embedded_graphics::prelude::PointsIter as _;

    use super::*;
    use crate::chrome::{DISPLAY_BBOX, Dirty, FB, FONTS, FontdueRenderer, FontdueRendererCtx};

    #[test]
    fn the_backdrop_keeps_clear_of_all_but_the_rules() {
        let font = FontdueRenderer::new(
            FontdueRendererCtx::new_rc(chrome::RASTER_CELLS),
            20,
            chrome::WHITE,
            FONTS,
        );
        let mut list = List::default();
        PowerOff::default().view(0, &mut list);
        list.damage(&font, &mut Dirty::new());
        list.set_backdrop(Backdrop::None);
        let mut fb = FB::boxed();
        list.draw(&font, &mut *fb).unwrap();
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
