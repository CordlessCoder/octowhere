//! A screen's buttons, each stated once: the screen draws its table of them, and looks a tap up
//! in it.

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};

use super::{
    drawer::parts::{self, TOP_HIT},
    group::layout::List,
};

/// Draws a button over an area, with its label, as it looks while it can be used or cannot.
type Look = fn(&mut List, Rectangle, &str, bool);

/// The least height a tap presses a button over.
const TOUCH_HEIGHT: u32 = 40;

pub struct Control<A> {
    label: &'static str,
    area: Rectangle,
    touch: Rectangle,
    look: Look,
    /// What a tap on it does, or `None` while it cannot be used.
    act: Option<A>,
}

impl<A> Control<A> {
    pub fn new(label: &'static str, area: Rectangle, look: Look, act: A) -> Self {
        Self {
            label,
            area,
            touch: touch(area),
            look,
            act: Some(act),
        }
    }

    /// The arrow at the top that goes back.
    pub fn back(act: A) -> Self {
        Self::new("", TOP_HIT, |list, _, _, _| parts::back(list), act).touched(TOP_HIT)
    }

    /// Takes taps over `touch` in place of about where it is drawn.
    #[must_use]
    pub fn touched(self, touch: Rectangle) -> Self {
        Self { touch, ..self }
    }

    /// Can be used only while `usable`.
    #[must_use]
    pub fn when(self, usable: bool) -> Self {
        Self {
            act: self.act.filter(|_| usable),
            ..self
        }
    }
}

/// Where a tap presses a button drawn over `area`.
#[must_use]
pub fn touch(area: Rectangle) -> Rectangle {
    let grow = TOUCH_HEIGHT.saturating_sub(area.size.height);
    Rectangle::new(
        area.top_left - Point::new(0, grow as i32 / 2),
        area.size + Size::new(0, grow),
    )
}

pub fn draw<A>(controls: impl IntoIterator<Item = Control<A>>, list: &mut List) {
    for control in controls {
        (control.look)(list, control.area, control.label, control.act.is_some());
    }
}

/// What a tap at `point` does. One that cannot be used leaves the tap to what is under it.
pub fn hit<A>(controls: impl IntoIterator<Item = Control<A>>, point: Point) -> Option<A> {
    controls
        .into_iter()
        .find(|control| control.act.is_some() && control.touch.contains(point))?
        .act
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{drawer::parts::FOOTER, group::layout::rect};

    #[test]
    fn a_control_takes_taps_over_forty_pixels() {
        let pressed = |area, point| touch(area).contains(point);
        // FOOTER is drawn from 410 to 442.
        assert!(pressed(FOOTER, Point::new(233, 406)));
        assert!(pressed(FOOTER, Point::new(233, 445)));
        assert!(!pressed(FOOTER, Point::new(233, 405)));
        assert!(!pressed(FOOTER, Point::new(233, 446)));
        assert!(!pressed(FOOTER, Point::new(144, 420)));
        // A control taller than that takes taps where it is drawn.
        let tall = rect(82, 135, 384, 229);
        assert!(!pressed(tall, Point::new(233, 134)));
        assert!(pressed(tall, Point::new(233, 228)));
    }

    #[test]
    fn a_control_that_cannot_be_used_leaves_the_tap_to_what_is_under_it() {
        let table = |usable| {
            [
                Control::new("WRITE", FOOTER, parts::action, 'w').when(usable),
                Control::new("", rect(0, 122, 466, 440), parts::button, 'r'),
            ]
        };
        let point = Point::new(233, 420);
        assert_eq!(hit(table(true), point), Some('w'));
        assert_eq!(hit(table(false), point), Some('r'));
    }
}
