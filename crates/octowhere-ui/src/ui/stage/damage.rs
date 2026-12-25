//! The pixels a step changed.

use super::{
    Drawn, Sides, Stage,
    surface::{Crossing, Surface},
};
use crate::ui::{
    clock_screen, compass_screen,
    group::layout::List,
    panel::{self, Cell},
    screens::{PeripheralState, Screen},
};

impl Stage {
    /// Works out what the step changed, from what each settled screen showed before. A group
    /// screen passes the list it draws this step, and the drawer the list it drew the step
    /// before.
    pub(super) fn track_damage(
        &mut self,
        full: bool,
        group_list: Option<alloc::boxed::Box<List>>,
        (drawer_before, next_before): (
            Option<alloc::boxed::Box<List>>,
            Option<alloc::boxed::Box<List>>,
        ),
        members_before: Option<alloc::boxed::Box<List>>,
    ) {
        let crossing = self.crossing();
        let by_page = |crossing: &Crossing| [crossing.from, crossing.to].contains(&Surface::Page);
        let pages = crossing.as_ref().is_some_and(by_page);
        if core::mem::replace(&mut self.crossed_page, pages) || pages {
            self.changed.make_full();
        }
        let drawn = match (crossing, self.surface()) {
            // A group screen draws from its list on either side of the slab.
            (Some(_), _) if pages => group_list.map(Drawn::Group),
            (Some(crossing), _) => Some(Drawn::Crossing(
                crossing,
                Sides {
                    peripherals: self.peripherals,
                    accents: self.accents,
                    clock_accents: self.clock_accents,
                },
            )),
            (None, Surface::Drawer | Surface::DrawerRoot(_)) => Some(Drawn::Drawer),
            (None, Surface::Page) => match (group_list, &self.page) {
                (Some(list), _) => Some(Drawn::Group(list)),
                (None, Some((page, _))) => Some(Drawn::Page(
                    page.clone(),
                    self.page_accents,
                    self.peripherals,
                )),
                (None, None) => None,
            },
            // It keeps its own damage.
            (None, Surface::Help) => None,
            (None, Surface::Panel(page)) => {
                Some(Drawn::Panel((self.peripherals, page, self.breath)))
            }
            (None, Surface::Face(Screen::Compass)) => {
                Some(Drawn::Compass(self.peripherals.compass, self.accents))
            }
            (None, Surface::Face(Screen::Clock)) => Some(Drawn::Clock((
                self.peripherals.clock,
                self.peripherals.battery,
                self.clock_accents,
            ))),
            (None, Surface::Face(Screen::Members)) => {
                self.members_list.is_some().then_some(Drawn::Members)
            }
        };
        match (self.drawn.take(), &drawn) {
            (Some(Drawn::Compass(view, accents)), Some(Drawn::Compass(now, now_accents))) => {
                compass_screen::damage(
                    (&view, accents),
                    (now, *now_accents),
                    &self.renderer,
                    &mut self.dial_footprint,
                    &mut self.changed,
                );
            }
            (Some(Drawn::Clock(before)), Some(Drawn::Clock(after))) => {
                clock_screen::damage(&before, after, &self.renderer, &mut self.changed);
            }
            (Some(Drawn::Panel(before)), Some(Drawn::Panel(after))) => {
                self.panel_damage(&before, after);
            }
            (Some(Drawn::Group(before)), Some(Drawn::Group(after))) => {
                after.damage(&before, &self.renderer, &mut self.changed);
                self.spare_list = Some(before);
            }
            (Some(Drawn::Drawer), Some(Drawn::Drawer)) => {
                match (&drawer_before, &self.drawer_list) {
                    (Some(before), Some(after)) => {
                        after.damage(before, &self.renderer, &mut self.changed);
                    }
                    _ => self.changed.make_full(),
                }
            }
            (Some(Drawn::Members), Some(Drawn::Members)) => {
                match (&members_before, &self.members_list) {
                    (Some(before), Some(after)) => {
                        after.damage(before, &self.renderer, &mut self.changed);
                    }
                    (None, Some(_)) if self.members_kept => {}
                    _ => self.changed.make_full(),
                }
            }
            (Some(Drawn::Crossing(was, before)), Some(Drawn::Crossing(is, after))) => {
                let members = match (&members_before, &self.members_list) {
                    (Some(before), Some(after)) => **before == **after,
                    (None, Some(_)) => self.members_kept,
                    (None, None) => true,
                    (Some(_), None) => false,
                };
                let drawer = drawer_before == self.drawer_list && next_before == self.drawer_next;
                if (was.from, was.to) == (is.from, is.to) && before == *after && members && drawer {
                    is.slab.damage(was.slab, &mut self.changed);
                } else {
                    self.changed.make_full();
                }
            }
            (
                Some(Drawn::Page(page, accents, state)),
                Some(Drawn::Page(now, now_accents, now_state)),
            ) => {
                if (&page, accents, state) != (now, *now_accents, *now_state) {
                    match now
                        .scroll_damage(&page)
                        .filter(|_| (accents, state) == (*now_accents, *now_state))
                    {
                        Some(lines) => lines.iter().for_each(|&line| self.changed.add(line)),
                        None => self.changed.make_full(),
                    }
                }
            }
            (_, Some(_)) => self.changed.make_full(),
            (_, None) if full || self.drawer.is_some() => self.changed.make_full(),
            (_, None) => {}
        }
        self.drawn = drawn;
        self.drawer_spare = drawer_before;
        if members_before.is_some() {
            self.members_spare = members_before;
        }
    }

    /// The open panel's damage: the scatter as it breathes, and a cell whose reading changed.
    fn panel_damage(
        &mut self,
        before: &(PeripheralState, usize, u8),
        after: &(PeripheralState, usize, u8),
    ) {
        if before.1 != after.1 {
            self.changed.make_full();
            return;
        }
        if before.2 != after.2 {
            panel::scatter_damage(before.2, after.2, &mut self.changed);
        }
        for cell in Cell::ALL {
            if cell.page() == after.1 as i32 && panel::cell_changed(cell, &before.0, &after.0) {
                let scroll = after.1 as i32 * panel::PAGE_WIDTH;
                self.changed.add(panel::cell_damage(cell, scroll));
            }
        }
    }
}
