//! The lists that screens are built into again at every step.

use alloc::boxed::Box;

use crate::{
    chrome::{Color, Dirty, FontdueRenderer},
    ui::{gesture::Micros, group::layout::List},
};

/// What a screen draws after a step. A list is kilobytes, so it stays on the heap, and is made
/// only while the screen shows.
#[derive(Default)]
pub(super) struct Lists(Option<Box<List>>);

/// An empty list on the heap, built outside the step so its frame never holds one.
#[inline(never)]
pub(super) fn new_list() -> Box<List> {
    Box::default()
}

impl Lists {
    /// The list to build again, emptied, which [`show`](Self::show) then takes.
    pub(super) fn blank(&mut self) -> Box<List> {
        let mut list = self.0.take().unwrap_or_else(new_list);
        list.clear();
        list
    }

    /// Takes `list`, built again, and marks what differs from what it showed: everything, if the
    /// screen came with it.
    pub(super) fn show(
        &mut self,
        mut list: Box<List>,
        font: &FontdueRenderer<'static, Color>,
        damage: &mut Dirty,
    ) {
        list.damage(font, damage);
        self.0 = Some(list);
    }

    /// Frees the list of a screen that no longer shows.
    pub(super) fn hide(&mut self) {
        self.0 = None;
    }

    pub(super) fn list(&self) -> Option<&List> {
        self.0.as_deref()
    }

    /// When what shows next changes on its own.
    pub(super) fn due(&self) -> Option<Micros> {
        self.0.as_ref()?.due()
    }
}
