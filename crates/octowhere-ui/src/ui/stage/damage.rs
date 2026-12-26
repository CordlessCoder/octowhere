//! What a step shows, as lists, and the pixels it changed.

use alloc::boxed::Box;
use core::hash::BuildHasher as _;

use super::{
    Stage,
    surface::{Crossing, Surface},
};
use crate::ui::{
    clock_screen,
    compass::CompassView,
    compass_screen,
    gesture::Micros,
    list::List,
    motion::wipe::Slab,
    panel,
    screens::{PeripheralState, Screen},
    settings::Page,
};

/// A surface and its list.
pub(super) struct Shown {
    pub(super) surface: Surface,
    pub(super) list: Box<List>,
    /// A hash of what the list was built from but the time, which its due time covers. `None` for
    /// a surface built again every step.
    from: Option<u64>,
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
        // Before the lists', which cost nothing to add to damage that is full.
        let slab = crossing.map(|crossing| crossing.slab);
        match self.showing.replace(Showing { front, back, slab }) {
            Some(was) if (was.front, was.back) == (front, back) => match (was.slab, slab) {
                (Some(was), Some(slab)) => slab.damage(was, &mut self.changed),
                (None, None) => {}
                _ => self.changed.make_full(),
            },
            _ => self.changed.make_full(),
        }

        let shown = self.front.take();
        self.front = Some(self.build(shown, front, now));
        // Lists are kilobytes, so there is a second only while two surfaces show.
        let shown = self.back.take();
        self.back = back.map(|surface| self.build(shown, surface, now));
    }

    /// Builds `surface` in the list of `shown`, and marks what differs from what that held. A list
    /// that would come out the same is kept.
    fn build(&mut self, shown: Option<Shown>, surface: Surface, now: Micros) -> Shown {
        let from = self.built_from(surface);
        let mut list = match shown {
            Some(mut shown)
                if shown.surface == surface
                    && from.is_some()
                    && shown.from == from
                    && shown.list.due().is_none_or(|due| now < due) =>
            {
                if surface == Surface::Face(Screen::Clock) {
                    let backdrop =
                        clock_screen::backdrop(&self.peripherals.clock, self.clock_accents);
                    shown
                        .list
                        .change_backdrop(backdrop, &self.renderer, &mut self.changed);
                }
                #[cfg(debug_assertions)]
                self.check_kept(&shown, now);
                return shown;
            }
            Some(shown) => shown.list,
            None => new_list(),
        };
        list.clear();
        self.view(surface, &mut list, now);
        list.damage(&self.renderer, &mut self.changed);
        // Building the member face chooses the member it shows.
        let from = self.built_from(surface);
        Shown {
            surface,
            list,
            from,
        }
    }

    /// A hash of all but the time that a surface which often stands still is built from.
    fn built_from(&self, surface: Surface) -> Option<u64> {
        let state = &self.peripherals;
        let hasher = foldhash::fast::FixedState::with_seed(0);
        match surface {
            Surface::Face(Screen::Clock) => {
                // The breath changes the backdrop alone.
                let accents = clock_screen::Accents {
                    breath: 0,
                    ..self.clock_accents
                };
                Some(hasher.hash_one((&state.clock, state.battery, accents)))
            }
            Surface::Face(Screen::Compass) => Some(hasher.hash_one((&state.compass, self.accents))),
            Surface::Face(Screen::Members) => Some(hasher.hash_one(self.members_context(0))),
            Surface::Panel(_) => {
                let members = self.mesh.group.as_ref().map(|group| group.count());
                // Where the compass points changes many times a second, and it shows none of it.
                let compass = CompassView {
                    live: state.compass.live,
                    calibration_percent: state.compass.calibration_percent,
                    ..CompassView::default()
                };
                let state = PeripheralState { compass, ..*state };
                Some(hasher.hash_one((state, members, self.mesh.name)))
            }
            _ => None,
        }
    }

    /// Builds the list it kept again, and checks it came out the same. The one kept may be due
    /// sooner: news dated after the step it was built in counted as of that step.
    #[cfg(debug_assertions)]
    fn check_kept(&mut self, kept: &Shown, now: Micros) {
        let mut list = new_list();
        let member = self.member;
        self.view(kept.surface, &mut list, now);
        if let Some(due) = kept.list.due() {
            list.changes_at(due);
        }
        debug_assert!(
            kept.list.builds_as(&list) && member == self.member,
            "{:?} changed while what it is built from did not",
            kept.surface
        );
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
                Some((page, _)) => {
                    page.view(&self.peripherals, &self.mesh, self.page_accents, now, list)
                }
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
                    power_off.view(now, list);
                }
            }
            Surface::Panel(page) => panel::view(&self.peripherals, &self.mesh, page, list),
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
