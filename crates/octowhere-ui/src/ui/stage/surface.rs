//! What can fill the panel, and the slab that crosses from one of them to another: between the
//! faces, to the settings panel and the drawer and back, and between the pages of either.

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};

use super::{Drawn, Stage};
use crate::{
    board,
    chrome::{self, Color, CoverageTarget, Window},
    ui::{
        always_on,
        drawer::Root,
        motion::wipe::{self, Slab},
        panel,
        rest::Rest,
        screens::{self, Screen},
        second::Page,
    },
};

pub(super) const WHOLE: Rectangle = Rectangle::new(
    Point::zero(),
    Size::new(board::LCD_WIDTH as u32, board::LCD_HEIGHT as u32),
);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Surface {
    Face(Screen),
    /// One of the settings panel's two pages.
    Panel(usize),
    /// The screen the panel opened.
    Page,
    /// The drawer, on what it shows at rest or on the root a slab brings.
    Drawer,
    DrawerRoot(Root),
    /// What the power key's long press opens, over all of them.
    Help,
}

impl Surface {
    /// The colour of the slab that brings it.
    pub(super) fn color(self) -> Color {
        match self {
            Self::Face(screen) => wipe::color(screen),
            Self::Panel(_) | Self::Page => wipe::SETTINGS,
            Self::Drawer | Self::DrawerRoot(_) => wipe::DRAWER,
            Self::Help => chrome::ORANGE,
        }
    }
}

/// A slab on its way from one surface to another.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Crossing {
    pub(super) from: Surface,
    pub(super) to: Surface,
    pub(super) slab: Slab,
}

impl Stage {
    /// What the drawer lies over, or would.
    fn under_drawer(&self) -> Surface {
        if self.page.is_some() {
            Surface::Page
        } else if self.sheet.was_open() {
            Surface::Panel(self.grid.page())
        } else {
            Surface::Face(self.screen)
        }
    }

    /// What shows, or what a slab is leaving. A notice opening still shows what it came over
    /// until its colour covers it.
    pub(super) fn surface(&self) -> Surface {
        if self.help.is_some() {
            Surface::Help
        } else if self.drawer.is_some() && self.drawer_sheet.was_open() && !self.opens_over() {
            Surface::Drawer
        } else {
            self.under_drawer()
        }
    }

    /// The slab crossing the panel, if one is.
    pub(super) fn crossing(&self) -> Option<Crossing> {
        if self.help.is_some() {
            return None;
        }
        let from = self.surface();
        let (to, slab) = if let Some(drawer) = &self.drawer {
            if let Some(slab) = self.drawer_sheet.slab() {
                let to = if self.drawer_sheet.was_open() {
                    self.under_drawer()
                } else {
                    Surface::Drawer
                };
                // The drawer comes from the bottom edge, where the panel comes from the top.
                (to, slab.reversed())
            } else {
                let (root, slab) = drawer.crossing()?;
                (Surface::DrawerRoot(root), slab)
            }
        } else if self.page.is_some() {
            return None;
        } else if let Some(slab) = self.sheet.slab() {
            let to = if self.sheet.was_open() {
                Surface::Face(self.screen)
            } else {
                Surface::Panel(self.grid.page())
            };
            (to, slab)
        } else if self.sheet.was_open() {
            let wipe = self.grid.view().wipe?;
            (Surface::Panel(wipe.to), wipe.slab)
        } else {
            let wipe = self.pager.view().wipe?;
            (Surface::Face(Screen::ALL[wipe.to]), wipe.slab)
        };
        Some(Crossing { from, to, slab })
    }

    /// Draws what shows, on both sides of the slab while one crosses, with the toast and the
    /// unread arc over all but the drawer.
    pub(super) fn draw_surfaces<D>(&self, target: &mut D)
    where
        D: CoverageTarget<Color = Color>,
        D::Error: core::fmt::Debug,
    {
        if let (Rest::AlwaysOn, Some(view)) = (self.rest, &self.drawn_always_on) {
            self.draw_always_on(view, WHOLE, target);
            return;
        }
        let Some(crossing) = self.crossing() else {
            self.draw_surface(self.surface(), WHOLE, target);
            return;
        };
        let [left, right] = crossing.slab.sides();
        self.draw_surface(crossing.from, left, target);
        self.draw_surface(crossing.to, right, target);
        crossing
            .slab
            .draw(crossing.to.color(), target)
            .expect("drawing a slab failed");
    }

    /// Draws the part of the always-on face in `area`, with the unread arc over it.
    pub(super) fn draw_always_on<D>(&self, view: &always_on::View, area: Rectangle, target: &mut D)
    where
        D: CoverageTarget<Color = Color>,
        D::Error: core::fmt::Debug,
    {
        let target = &mut Window::new(target, Point::zero(), area);
        always_on::draw(view, &self.renderer, target).expect("drawing the always-on face failed");
        self.draw_overlay(target);
    }

    /// Draws the part of `surface` in `area`, with what lies over it.
    pub(super) fn draw_surface<D>(&self, surface: Surface, area: Rectangle, target: &mut D)
    where
        D: CoverageTarget<Color = Color>,
        D::Error: core::fmt::Debug,
    {
        let target = &mut Window::new(target, Point::zero(), area);
        if !target.visible(&area) {
            return;
        }
        if !matches!(surface, Surface::Face(_)) {
            screens::clear(target).expect("clearing the panel failed");
        }
        match surface {
            Surface::Face(screen) => screens::render(
                screen,
                &screens::State {
                    peripherals: self.peripherals,
                    compass_accents: self.accents,
                    clock_accents: self.clock_accents,
                },
                self.members_list.as_deref(),
                &self.renderer,
                target,
            ),
            Surface::Panel(page) => panel::draw(
                &self.peripherals,
                page as i32 * panel::PAGE_WIDTH,
                self.breath,
                &self.renderer,
                target,
            ),
            Surface::Page => match (&self.page, &self.drawn) {
                (Some((Page::Group(_), _)), Some(Drawn::Group(list))) => {
                    list.draw(&self.renderer, target)
                }
                (Some((Page::Group(_), _)) | None, _) => Ok(()),
                (Some((page, _)), _) => {
                    page.draw(&self.peripherals, self.page_accents, &self.renderer, target)
                }
            },
            Surface::Drawer => self
                .drawer_list
                .as_ref()
                .map_or(Ok(()), |list| list.draw(&self.renderer, target)),
            Surface::Help => self
                .help_list
                .as_ref()
                .map_or(Ok(()), |list| list.draw(&self.renderer, target)),
            Surface::DrawerRoot(_) => self
                .drawer_next
                .as_ref()
                .map_or(Ok(()), |list| list.draw(&self.renderer, target)),
        }
        .expect("drawing a screen failed");
        self.draw_overlay_over(surface, target);
    }

    /// Draws the toast, and the unread arc on anything but the drawer.
    fn draw_overlay_over<D>(&self, surface: Surface, target: &mut D)
    where
        D: CoverageTarget<Color = Color>,
        D::Error: core::fmt::Debug,
    {
        if surface == Surface::Help {
            return;
        }
        let drawer = matches!(surface, Surface::Drawer | Surface::DrawerRoot(_));
        if let Some((list, arc)) = &self.overlay {
            list.draw(&self.renderer, target)
                .expect("drawing the toast failed");
            if let (Some(color), false) = (*arc, drawer) {
                let arc = crate::ui::drawer::UNREAD_ARC;
                crate::ui::stroke::draw_arc(
                    arc.center, arc.radius, arc.width, arc.span, color, target,
                );
            }
        }
    }

    /// Draws the toast and the unread arc over what shows.
    pub(super) fn draw_overlay<D>(&self, target: &mut D)
    where
        D: CoverageTarget<Color = Color>,
        D::Error: core::fmt::Debug,
    {
        self.draw_overlay_over(
            self.surface(),
            &mut Window::new(target, Point::zero(), WHOLE),
        );
    }
}
