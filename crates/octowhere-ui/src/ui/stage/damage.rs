//! The pixels a step changed.

use super::{
    Drawn, Sides, Stage,
    lists::Lists,
    surface::{Crossing, Surface},
};
use crate::ui::{
    clock_screen, compass_screen,
    panel::{self, Cell},
    screens::{PeripheralState, Screen},
    second::Page,
};

impl Stage {
    /// Works out what the step changed, from what each settled screen showed before.
    pub(super) fn track_damage(&mut self, full: bool) {
        let crossing = self.crossing();
        let by_page = |crossing: &Crossing| [crossing.from, crossing.to].contains(&Surface::Page);
        let pages = crossing.as_ref().is_some_and(by_page);
        if core::mem::replace(&mut self.crossed_page, pages) || pages {
            self.changed.make_full();
        }
        let drawn = match (crossing, self.surface()) {
            // A group screen draws from its list on either side of the slab.
            (Some(_), _) if pages => self.group_list.list().map(|_| Drawn::Group),
            (Some(crossing), _) => Some(Drawn::Crossing(
                crossing,
                Sides {
                    peripherals: self.peripherals,
                    accents: self.accents,
                    clock_accents: self.clock_accents,
                },
            )),
            (None, Surface::Drawer | Surface::DrawerRoot(_)) => Some(Drawn::Drawer),
            (None, Surface::Page) => self.page.as_ref().map(|(page, _)| match page {
                Page::Group(_) => Drawn::Group,
                page => Drawn::Page(page.clone(), self.page_accents, self.peripherals),
            }),
            // It keeps its own damage.
            (None, Surface::Help) => None,
            (None, Surface::Panel(page)) => Some(Drawn::Panel((self.peripherals, page))),
            (None, Surface::Face(Screen::Compass)) => {
                Some(Drawn::Compass(self.peripherals.compass, self.accents))
            }
            (None, Surface::Face(Screen::Clock)) => Some(Drawn::Clock((
                self.peripherals.clock,
                self.peripherals.battery,
                self.clock_accents,
            ))),
            (None, Surface::Face(Screen::Members)) => {
                self.members_list.list().map(|_| Drawn::Members)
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
            (Some(Drawn::Group), Some(Drawn::Group)) => {
                self.group_list.damage(&self.renderer, &mut self.changed);
            }
            (Some(Drawn::Drawer), Some(Drawn::Drawer)) => {
                self.drawer_list.damage(&self.renderer, &mut self.changed);
            }
            (Some(Drawn::Members), Some(Drawn::Members)) => {
                self.members_list.damage(&self.renderer, &mut self.changed);
            }
            (Some(Drawn::Crossing(was, before)), Some(Drawn::Crossing(is, after))) => {
                let lists = [&self.members_list, &self.drawer_list, &self.drawer_next];
                if (was.from, was.to) == (is.from, is.to)
                    && before == *after
                    && lists.into_iter().all(Lists::stands)
                {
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
    }

    /// The open panel's damage: a cell whose reading changed.
    fn panel_damage(
        &mut self,
        before: &(PeripheralState, usize),
        after: &(PeripheralState, usize),
    ) {
        if before.1 != after.1 {
            self.changed.make_full();
            return;
        }
        for cell in Cell::ALL {
            if cell.page() == after.1 as i32 && panel::cell_changed(cell, &before.0, &after.0) {
                let scroll = after.1 as i32 * panel::PAGE_WIDTH;
                self.changed.add(panel::cell_damage(cell, scroll));
            }
        }
    }
}
