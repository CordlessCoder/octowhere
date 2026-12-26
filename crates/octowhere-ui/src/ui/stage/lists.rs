//! The lists that screens are built into again at every step.

use alloc::boxed::Box;

use crate::{
    chrome::{Color, Dirty, FontdueRenderer},
    ui::{gesture::Micros, group::layout::List},
};

/// What a screen draws after a step, and what it drew after the one before, for the damage. Lists
/// are kilobytes, so the two stay on the heap and take turns.
#[derive(Default)]
pub(super) struct Lists {
    now: Option<Box<List>>,
    before: Option<Box<List>>,
}

/// An empty list on the heap, built outside the step so its frame never holds one.
#[inline(never)]
pub(super) fn new_list() -> Box<List> {
    Box::default()
}

impl Lists {
    /// An empty list to build the next one in, which [`show`](Self::show) then takes.
    pub(super) fn blank(&mut self) -> Box<List> {
        match self.before.take() {
            Some(mut list) => {
                list.clear();
                list
            }
            None => new_list(),
        }
    }

    /// Moves on a step, to `list`, or to `None` while the screen is hidden, which frees both lists
    /// in two.
    pub(super) fn show(&mut self, list: Option<Box<List>>) {
        self.before = core::mem::replace(&mut self.now, list);
    }

    pub(super) fn list(&self) -> Option<&List> {
        self.now.as_deref()
    }

    /// When what shows next changes on its own.
    pub(super) fn due(&self) -> Option<Micros> {
        self.now.as_ref()?.due()
    }

    /// Marks what the last step changed: everything, if the screen came or went with it.
    pub(super) fn damage(&self, font: &FontdueRenderer<'static, Color>, damage: &mut Dirty) {
        match (&self.before, &self.now) {
            (Some(before), Some(now)) => now.damage(before, font, damage),
            _ => damage.make_full(),
        }
    }
}
