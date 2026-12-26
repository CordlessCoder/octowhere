//! What a step shows, as lists, and the pixels it changed.

use alloc::boxed::Box;

use super::{
    Stage,
    surface::{Crossing, Surface},
};
use crate::ui::{
    clock_screen, compass_screen, gesture::Micros, group::layout::List, motion::wipe::Slab, panel,
    screens::Screen, second::Page,
};

/// A surface and its list.
pub(super) struct Shown {
    pub(super) surface: Surface,
    pub(super) list: Box<List>,
}

/// What the display showed after a step: a surface, and what a slab or an opening brings over it.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Showing {
    pub(super) front: Surface,
    back: Option<Surface>,
    slab: Option<Slab>,
}

/// An empty list on the heap, built outside the step so its frame never holds one.
#[inline(never)]
pub(super) fn new_list() -> Box<List> {
    Box::default()
}

impl Stage {
    /// The list of `surface`, while it shows.
    pub(super) fn list(&self, surface: Surface) -> Option<&List> {
        [&self.front, &self.back]
            .into_iter()
            .flatten()
            .find(|shown| shown.surface == surface)
            .map(|shown| &*shown.list)
    }

    /// Builds the lists of what shows this step, and marks what changed since the last.
    pub(super) fn show_surfaces(&mut self, now: Micros) {
        let crossing = self.crossing();
        let front = self.surface();
        let back = match crossing {
            Some(Crossing { to, .. }) => Some(to),
            None => self.opened_over(),
        };
        // A surface keeps its list as it goes from one side of a slab to all of the display.
        let at = |shown: &Option<Shown>| shown.as_ref().map(|shown| shown.surface);
        if at(&self.front) != Some(front)
            && (at(&self.back) == Some(front) || (back.is_some() && at(&self.front) == back))
        {
            core::mem::swap(&mut self.front, &mut self.back);
        }
        let shown = self.front.take();
        self.front = Some(self.build(shown, front, now));
        // Lists are kilobytes, so there is a second only while two surfaces show.
        let shown = self.back.take();
        self.back = back.map(|surface| self.build(shown, surface, now));
        if self.list(Surface::Face(Screen::Members)).is_none() {
            self.members_from = None;
        }

        let slab = crossing.map(|crossing| crossing.slab);
        match self.showing.replace(Showing { front, back, slab }) {
            Some(was) if (was.front, was.back) == (front, back) => match (was.slab, slab) {
                (Some(was), Some(slab)) => slab.damage(was, &mut self.changed),
                (None, None) => {}
                _ => self.changed.make_full(),
            },
            _ => self.changed.make_full(),
        }
    }

    /// Builds `surface` in the list of `shown`, and marks what differs from what that held.
    fn build(&mut self, shown: Option<Shown>, surface: Surface, now: Micros) -> Shown {
        let kept = shown.as_ref().map(|shown| shown.surface) == Some(surface);
        let mut list = shown.map_or_else(new_list, |shown| shown.list);
        if surface == Surface::Face(Screen::Members) && kept && self.members_unchanged(&list, now) {
            #[cfg(debug_assertions)]
            self.check_kept_members(&list, now);
        } else {
            list.clear();
            self.view(surface, &mut list, now);
            list.damage(&self.renderer, &mut self.changed);
        }
        Shown { surface, list }
    }

    /// Builds what `surface` shows into `list`, apart from its damage to keep each off the other's
    /// stack.
    #[inline(never)]
    fn view(&mut self, surface: Surface, list: &mut List, now: Micros) {
        match surface {
            Surface::Face(Screen::Clock) => clock_screen::view(
                &self.peripherals.clock,
                self.peripherals.battery,
                self.clock_accents,
                &self.renderer,
                list,
            ),
            Surface::Face(Screen::Compass) => compass_screen::view(
                &self.peripherals.compass,
                self.accents,
                &self.renderer,
                list,
            ),
            Surface::Face(Screen::Members) => self.build_members(list, now),
            Surface::Page => match &self.page {
                Some((Page::Group(flow), _)) => flow.view(
                    list,
                    &self.mesh,
                    &self.peripherals.gnss,
                    &self.group_memory,
                    now,
                    &self.renderer,
                ),
                Some((page, _)) => page.view(&self.peripherals, self.page_accents, list),
                None => {}
            },
            Surface::Drawer => {
                if let Some(drawer) = &self.drawer {
                    drawer.view(list, &self.drawer_context(now));
                }
            }
            Surface::DrawerRoot(root) => {
                if let Some(drawer) = &self.drawer {
                    drawer.view_root(root, list, &self.drawer_context(now));
                }
            }
            Surface::Help => {
                if let Some(help) = self.help() {
                    help.view(list, &self.help_context(now));
                }
            }
            Surface::PowerOff => {
                if let Some(power_off) = self.power_off() {
                    power_off.view(list);
                }
            }
            Surface::Panel(page) => panel::view(&self.peripherals, page, list),
        }
    }

    /// Follows the readings the compass or the panel shows as `step` of its way to the always-on
    /// face leaves it. What else rests stays as it was.
    pub(super) fn show_resting(&mut self, surface: Surface, step: u32, now: Micros) {
        match surface {
            Surface::Face(Screen::Compass) => self.accents = compass_screen::resting(step),
            Surface::Panel(_) => {}
            _ => return,
        }
        let shown = self.front.take();
        self.front = Some(self.build(shown, surface, now));
    }
}
