//! The pixels a step changed.

use super::{Drawn, Stage, WipeSides};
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
        drawer_before: Option<alloc::boxed::Box<List>>,
        members_before: Option<alloc::boxed::Box<List>>,
    ) {
        let view = self.pager.view();
        let faces_settled = self.page.is_none()
            && self.sheet.is_closed()
            && self.drawer.is_none()
            && view.wipe.is_none();
        let faces_only = self.page.is_none() && self.sheet.is_closed() && self.drawer.is_none();
        // A notice opening over the group screens still shows them, from their list.
        let group_under = self.opens_over() && group_list.is_some();
        let drawer_open = !group_under
            && self.drawer_sheet.is_open()
            && self
                .drawer
                .as_ref()
                .is_some_and(|drawer| !drawer.is_moving());
        let drawn = if drawer_open && self.drawer_list.is_some() {
            Some(Drawn::Drawer)
        } else if self.drawer.is_some() && !group_under {
            None
        } else if faces_settled && self.screen == Screen::Compass {
            Some(Drawn::Compass(self.peripherals.compass, self.accents))
        } else if faces_settled && self.screen == Screen::Clock {
            Some(Drawn::Clock((
                self.peripherals.clock,
                self.peripherals.battery,
                self.clock_accents,
            )))
        } else if faces_settled && self.screen == Screen::Members && self.members_list.is_some() {
            Some(Drawn::Members)
        } else if let (true, Some(wipe)) = (faces_only, view.wipe) {
            Some(Drawn::Wipe(
                wipe,
                WipeSides {
                    left: self.screen,
                    peripherals: self.peripherals,
                    accents: self.accents,
                    clock_accents: self.clock_accents,
                },
            ))
        } else if let Some(list) = group_list {
            Some(Drawn::Group(list))
        } else if let Some((page, _)) = &self.page {
            Some(Drawn::Page(
                page.clone(),
                self.page_accents,
                self.peripherals,
            ))
        } else if self.sheet.is_open() {
            Some(Drawn::Panel((
                self.peripherals,
                self.grid.scroll,
                self.panel_accents,
            )))
        } else {
            None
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
            (Some(Drawn::Wipe(was, before)), Some(Drawn::Wipe(is, after))) => {
                let members = match (&members_before, &self.members_list) {
                    (Some(before), Some(after)) => **before == **after,
                    (None, Some(_)) => self.members_kept,
                    (None, None) => true,
                    (Some(_), None) => false,
                };
                if was.to == is.to && before == *after && members {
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

    /// The open panel's damage: the grid while it scrolls, a cell whose reading changed, or
    /// everything while its accents move.
    pub(super) fn panel_damage(
        &mut self,
        before: &(PeripheralState, i32, panel::Accents),
        after: &(PeripheralState, i32, panel::Accents),
    ) {
        if (panel::Accents {
            breath: after.2.breath,
            ..before.2
        }) != after.2
        {
            self.changed.make_full();
            return;
        }
        if before.2.breath != after.2.breath {
            panel::scatter_damage(&before.2, &after.2, &mut self.changed);
        }
        if before.1 != after.1 {
            self.changed.make_full();
            return;
        }
        for cell in Cell::ALL {
            if panel::in_view(cell.page(), after.1)
                && panel::cell_changed(cell, &before.0, &after.0)
            {
                self.changed.add(panel::cell_damage(cell, after.1));
            }
        }
    }
}
