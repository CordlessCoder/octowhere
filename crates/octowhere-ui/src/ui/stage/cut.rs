//! The short sequences of cuts that take the whole panel for a moment. The screen a cut leads to
//! is in place under it from its first step, so ending one early, as any new contact does, shows
//! that screen at once.

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};

use super::{
    Stage,
    surface::{Surface, WHOLE},
};
use crate::{
    chrome::{self, Color, CoverageTarget, Window},
    ui::{
        always_on,
        clock_screen::{self, Mode},
        compass_screen,
        drawer::{self, parts, removals},
        events,
        gesture::Micros,
        group::{self, view::Request},
        help,
        motion::{
            self, build,
            notice::{self, Inverted},
            paired, rouse, scan,
            wipe::{self, Slab},
        },
        rest::Rest,
        screens::{self, Screen},
        second::{self, Effects, Page, Store},
    },
};

/// The rows a pairing's result has its heading in, and how bright its outline is.
const RESULT_HEADING: core::ops::Range<i32> = 170..230;
const OUTLINE_LEVEL: u8 = 101;
/// How many rows about a finger light first where a tap goes on to another screen.
const TAPPED: i32 = 48;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    /// The clock face building in.
    Build,
    /// The clock face taking over from the always-on face, which the screen woke from.
    Rouse,
    /// The always-on face giving way to the compass, whose ring closes after it.
    RouseCompass,
    /// The member face, behind the ring that opens over it.
    Scan,
    /// A screen opening from what was tapped, in its colour.
    Open { from: From, color: Color },
    /// The row in `row` of `list` flickering as the screen it opened gives way to the list.
    Back { row: Rectangle, list: Surface },
    /// What showed giving way to the always-on face, by its own way in, backwards.
    Rest { from: Surface },
    /// A pairing's code, before it shows.
    Code,
    /// A pairing's tick, and then its result.
    Paired,
}

/// What a tap opened a screen from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum From {
    /// The notice of an event, which opens the drawer.
    Notice(events::Id),
    /// A row of the settings panel.
    Row(Rectangle),
    /// A button on a face.
    Button(Rectangle),
    /// What was slid or pressed to send or to give up something. What it leads to shows already.
    Done(Rectangle),
}

impl From {
    fn area(self) -> Rectangle {
        match self {
            Self::Notice(_) => drawer::TOAST,
            Self::Row(area) | Self::Button(area) | Self::Done(area) => area,
        }
    }
}

/// How long an opening takes to cover the panel and give way to the screen.
pub(super) const OPENING: Micros = notice::OPENED as Micros * motion::STEP;

/// A sequence running, and when it began or begins.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cut {
    pub(super) kind: Kind,
    pub(super) since: Micros,
    /// The step the last frame drew, once one has.
    pub(super) drawn: Option<u32>,
}

impl Cut {
    fn new(kind: Kind, since: Micros) -> Self {
        Self {
            kind,
            since,
            drawn: None,
        }
    }

    fn steps(&self) -> u32 {
        match self.kind {
            Kind::Build => build::WHOLE,
            Kind::Rouse => rouse::WHOLE,
            Kind::RouseCompass => rouse::TURNED,
            Kind::Scan => scan::DONE,
            Kind::Open { .. } => notice::OPENED,
            Kind::Back { .. } => notice::BACK,
            Kind::Rest { from } => match from {
                Surface::Face(Screen::Clock) => rouse::BAND + 1,
                Surface::Face(Screen::Compass) => rouse::UNTURNED,
                Surface::Face(Screen::Members) => scan::DONE,
                _ => wipe::LAND_STEPS,
            },
            Kind::Code => notice::LANDED,
            Kind::Paired => paired::DONE,
        }
    }
}

impl Stage {
    /// Whether the clock has a time that moves on: not one that is stopped or cannot be read.
    fn clock_runs(&self) -> bool {
        let clock = &self.peripherals.clock;
        !matches!(
            Mode::of(&clock.clock(), &clock.zone()),
            Mode::NoData | Mode::Stopped
        )
    }

    /// Builds the clock face in from `from`, whole under it. Returns false, and leaves the face
    /// to show at once, for a clock that is stopped or cannot be read.
    pub(super) fn build_clock(&mut self, from: Micros, now: Micros) -> bool {
        if self.screen != Screen::Clock || !self.clock_runs() {
            return false;
        }
        self.settle_clock(now);
        let kind = match self.roused {
            Some(_) => Kind::Rouse,
            None => Kind::Build,
        };
        self.cut = Some(Cut::new(kind, from));
        true
    }

    /// Shows the drawer, open under it, from the notice of `event`. From a compact notice, over a
    /// drawer already open, only the last steps run.
    pub(super) fn open_from_notice(
        &mut self,
        event: events::Id,
        color: Color,
        compact: bool,
        now: Micros,
    ) {
        let skipped = if compact { notice::COVERED } else { 0 };
        let since = now.saturating_sub(Micros::from(skipped) * motion::STEP);
        self.cut = Some(Cut::new(
            Kind::Open {
                from: From::Notice(event),
                color,
            },
            since,
        ));
    }

    /// Shows a page of the panel, open under it, from what was tapped to open it.
    pub(super) fn open_page(&mut self, page: Page, from: From, now: Micros) {
        self.page = Some((page, now + OPENING));
        self.opened_row = match from {
            From::Row(row) => Some(row),
            _ => None,
        };
        let color = wipe::SETTINGS;
        self.cut = Some(Cut::new(Kind::Open { from, color }, now));
    }

    /// Leads from the always-on face to the compass, if the screen woke from it. A fault shows at
    /// once.
    pub(super) fn ring_compass(&mut self, now: Micros) {
        use compass_screen::Mode;
        if self.roused.is_some()
            && !matches!(
                Mode::of(&self.peripherals.compass),
                Mode::NoData | Mode::Interference(_)
            )
        {
            self.cut = Some(Cut::new(Kind::RouseCompass, now));
            // The ring waits for the compass to show.
            self.entry_from = now + Micros::from(rouse::TURNED) * motion::STEP;
        }
    }

    /// Builds the member face in from `from`.
    pub(super) fn scan_members(&mut self, from: Micros) {
        self.cut = Some(Cut::new(Kind::Scan, from));
    }

    /// Floods the panel from a slide that gave something up for good, or from SEND, before it
    /// shows what came of it.
    pub(super) fn flood_from(&mut self, effects: &Effects, now: Micros) {
        let (area, color) = match (&effects.mesh, effects.store) {
            (Some(Request::Send { .. }), _) => (parts::PAIR[1], chrome::VIOLET),
            (Some(Request::Remove { .. } | Request::Keep { .. }), _) => {
                (removals::TRACK, chrome::ORANGE)
            }
            (Some(Request::Leave), _) => (group::ACTION, chrome::ORANGE),
            (Some(Request::Help), _) => (help::TRACK, chrome::ORANGE),
            (Some(Request::HelpOver), _) => (removals::TRACK, chrome::ORANGE),
            (_, Some(Store::Clear)) => (second::CLEAR_ROWS, chrome::ORANGE),
            _ => return,
        };
        self.flood_over(area, color, now);
    }

    /// Floods the panel from `area`, whose screen has given way already to the one that shows
    /// after.
    fn flood_over(&mut self, area: Rectangle, color: Color, now: Micros) {
        let from = From::Done(area);
        // What was touched is gone, so its colour is about it from the first.
        let since = now.saturating_sub(motion::STEP);
        self.cut = Some(Cut::new(Kind::Open { from, color }, since));
    }

    /// Floods the panel from the rows about `point`, whose tap went on to the screen under it.
    pub(super) fn flood_tap(&mut self, point: Point, color: Color, now: Micros) {
        let area = Rectangle::new(
            Point::new(0, point.y - TAPPED / 2),
            Size::new(WHOLE.size.width, TAPPED as u32),
        );
        self.flood_over(area, color, now);
    }

    /// Goes back from a page to the panel, whose row flickers if one opened the page.
    pub(super) fn back_to_panel(&mut self, now: Micros) {
        self.page = None;
        let list = Surface::Panel(self.grid.page());
        self.cut = self
            .opened_row
            .take()
            .map(|row| Cut::new(Kind::Back { row, list }, now));
    }

    /// Goes back to the drawer's list, whose `row` flickers.
    pub(super) fn back_to_row(&mut self, row: Rectangle, now: Micros) {
        let list = Surface::Drawer;
        self.cut = Some(Cut::new(Kind::Back { row, list }, now));
    }

    /// Leads from what showed to the always-on face, which shows already. Returns when it is
    /// done, or `None` where it shows at once: for a clock that is stopped or cannot be read, and
    /// from a compass with a fault.
    pub(super) fn settle_to_rest(&mut self, from: Surface, now: Micros) -> Option<Micros> {
        use compass_screen::Mode as Compass;
        if !self.clock_runs() {
            return None;
        }
        let skipped = match (from, Compass::of(&self.peripherals.compass)) {
            (Surface::Face(Screen::Compass), Compass::NoData | Compass::Interference(_)) => {
                return None;
            }
            // The calibration's ring is not whole, and does not claim to be.
            (Surface::Face(Screen::Compass), Compass::Calibrating(_)) => rouse::UNRINGED,
            _ => 0,
        };
        let since = now.saturating_sub(Micros::from(skipped) * motion::STEP);
        let cut = Cut::new(Kind::Rest { from }, since);
        self.cut = Some(cut);
        Some(since + Micros::from(cut.steps()) * motion::STEP)
    }

    /// Lands a pairing's code as it comes to be compared, where it shows.
    pub(super) fn land_code(&mut self, now: Micros) {
        let comparing = self
            .mesh
            .pairing
            .as_ref()
            .filter(|pairing| matches!(pairing.phase, group::view::Phase::Compare { .. }))
            .map(|pairing| pairing.session);
        if core::mem::replace(&mut self.code_landed, comparing) != comparing
            && self.shows_code()
            && self.rest == Rest::Awake
            && self.modal.is_none()
        {
            self.cut = Some(Cut::new(Kind::Code, now));
        }
    }

    fn shows_code(&self) -> bool {
        matches!(&self.page, Some((Page::Group(flow), _)) if flow.shows_code(&self.mesh))
    }

    /// Shows the tick for a pairing that has just ended well, where its result shows.
    pub(super) fn mark_paired(&mut self, now: Micros) {
        if self.rest == Rest::Awake && self.modal.is_none() && self.shows_paired() {
            self.cut = Some(Cut::new(Kind::Paired, now));
        }
    }

    fn shows_paired(&self) -> bool {
        matches!(&self.page, Some((Page::Group(flow), _)) if flow.shows_paired(&self.mesh))
    }

    /// Ends a tick for a new contact, which does nothing else: what it lands on is not showing
    /// yet.
    pub(super) fn skip_paired(&mut self) {
        if self.cut.is_some_and(|cut| cut.kind == Kind::Paired) {
            self.end_cut();
            self.swallowed = true;
        }
    }

    /// The event whose notice is opening, and whether that notice still shows.
    pub(super) fn opening(&self, now: Micros) -> Option<(events::Id, bool)> {
        match self.cut? {
            Cut {
                kind:
                    Kind::Open {
                        from: From::Notice(event),
                        ..
                    },
                since,
                ..
            } => Some((event, motion::steps(since, now) == 0)),
            _ => None,
        }
    }

    /// The screen a tap opened another over, or is about to, while an opening still shows it with
    /// the other in place under it.
    pub(super) fn opened_over(&self) -> Option<Surface> {
        let cut = self
            .cut
            .filter(|cut| cut.drawn.is_none_or(|step| step < notice::COVERED))?;
        match cut.kind {
            Kind::Open { from, .. } => match from {
                From::Notice(_) => Some(Surface::Drawer),
                From::Row(_) => Some(Surface::Panel(self.grid.page())),
                From::Button(_) => Some(Surface::Face(self.screen)),
                From::Done(_) => None,
            },
            _ => None,
        }
    }

    /// Whether a notice is opening and its colour has not covered the screen it came over.
    pub(super) fn opens_over(&self) -> bool {
        self.cut.is_some_and(|cut| {
            matches!(
                cut.kind,
                Kind::Open {
                    from: From::Notice(_),
                    ..
                }
            ) && cut.drawn.is_none_or(|step| step < notice::COVERED)
        })
    }

    /// Ends the sequence running, if one is, on the screen it leads to.
    pub(super) fn end_cut(&mut self) {
        self.roused = None;
        if self.cut.take().is_some_and(|cut| cut.drawn.is_some()) {
            self.changed.make_full();
        }
    }

    /// Whether what the sequence running leads to is still what shows.
    fn cut_holds(&self, kind: Kind) -> bool {
        match kind {
            Kind::Build | Kind::Rouse => {
                self.screen == Screen::Clock
                    && self.faces_show()
                    && self.sheet.is_closed()
                    && self.drawer.is_none()
                    && self.toast.is_none()
                    && self.clock_runs()
            }
            Kind::Open {
                from: From::Notice(_),
                ..
            } => self.drawer.is_some() && self.drawer_sheet.is_open(),
            Kind::Open {
                from: From::Done(_),
                ..
            } => true,
            Kind::Open { .. } => self.page.is_some() && self.drawer.is_none(),
            Kind::RouseCompass | Kind::Scan => {
                let screen = match kind {
                    Kind::Scan => Screen::Members,
                    _ => Screen::Compass,
                };
                self.screen == screen && self.faces_show() && self.sheet.is_closed()
            }
            Kind::Back { list, .. } => self.surface() == list && self.crossing().is_none(),
            Kind::Rest { .. } => self.rest == Rest::AlwaysOn && self.drawn_always_on.is_some(),
            Kind::Code => self.shows_code() && self.drawer.is_none(),
            Kind::Paired => self.shows_paired() && self.drawer.is_none(),
        }
    }

    /// Moves the sequence running on to `now`. A step of it redraws the whole panel, as does
    /// anything that changes under it.
    pub(super) fn step_cut(&mut self, now: Micros) {
        let Some(cut) = self.cut else {
            return;
        };
        let step = motion::steps(cut.since, now);
        if step >= cut.steps() || !self.cut_holds(cut.kind) {
            self.end_cut();
            return;
        }
        if cut.drawn != Some(step) || !self.changed.is_empty() {
            self.changed.make_full();
        }
        self.cut = Some(Cut {
            drawn: Some(step),
            ..cut
        });
        self.fading = true;
        if let Kind::Rest { from } = cut.kind {
            self.show_resting(from, step, now);
        }
    }

    /// Draws the step of the sequence running, if one is, or returns `None`.
    pub(super) fn draw_cut<D>(&self, target: &mut D) -> Option<()>
    where
        D: CoverageTarget<Color = Color>,
        D::Error: core::fmt::Debug,
    {
        let Some(Cut {
            kind,
            drawn: Some(step),
            ..
        }) = self.cut
        else {
            return None;
        };
        match kind {
            Kind::Build => {
                self.draw_building(step, target)?;
                if step >= build::BIG {
                    self.draw_overlay(target);
                }
            }
            Kind::Paired => match self.list(Surface::Page) {
                _ if step < paired::RESULT => {
                    paired::draw(step, &group::DONE, target).expect("drawing the tick failed")
                }
                Some(list) => {
                    let (hollow, whole) = paired::result(step);
                    let color = if hollow {
                        chrome::shade(chrome::LIME, OUTLINE_LEVEL)
                    } else {
                        chrome::LIME
                    };
                    screens::clear(target).expect("clearing the panel failed");
                    list.draw_heading(
                        RESULT_HEADING,
                        (color, hollow),
                        whole,
                        &self.renderer,
                        target,
                    )
                    .expect("drawing the result failed");
                }
                None => {}
            },
            Kind::Open { from, color } => {
                let under = match from {
                    From::Notice(_) => Some(self.surface()),
                    From::Row(_) => Some(Surface::Panel(self.grid.page())),
                    From::Button(_) => Some(Surface::Face(self.screen)),
                    From::Done(_) => None,
                };
                match under {
                    Some(under) if step < notice::COVERED => {
                        self.draw_surface(under, WHOLE, target);
                        if step == 0 && !matches!(from, From::Notice(_)) {
                            let inverted = &mut Inverted::new(target, color);
                            self.draw_surface(under, from.area(), inverted);
                        }
                    }
                    _ => screens::clear(target).expect("clearing the panel failed"),
                }
                if step == notice::INVERTED {
                    self.draw_surface(self.surface(), WHOLE, &mut Inverted::new(target, color));
                } else if let Some(area) = notice::flood(step, from.area()) {
                    target
                        .fill_solid(&area, color)
                        .expect("covering the panel failed");
                }
            }
            Kind::Rouse | Kind::RouseCompass => {
                let before = self.roused.as_ref()?;
                if let Kind::RouseCompass = kind {
                    compass_screen::draw_rousing(
                        before,
                        &self.peripherals.compass,
                        step,
                        &self.renderer,
                        target,
                    )
                } else if step >= rouse::BIG {
                    self.draw_building(build::BIG + step - rouse::BIG, target)?;
                    Ok(())
                } else {
                    clock_screen::draw_rousing(
                        before,
                        &self.peripherals.clock,
                        step,
                        &self.renderer,
                        target,
                    )
                }
                .expect("drawing the wake from the always-on face failed");
                if step >= rouse::BIG {
                    self.draw_overlay(target);
                }
            }
            Kind::Scan => {
                if step < scan::INSIDE {
                    match &self.roused {
                        Some(before) => always_on::draw(before, &self.renderer, target)
                            .and_then(|()| scan::clear_inside(step, target)),
                        None => screens::clear(target),
                    }
                    .expect("clearing the panel failed");
                } else {
                    self.draw_surface(self.surface(), WHOLE, target);
                }
                scan::draw(step, target).expect("drawing the ring failed");
            }
            Kind::Back { row, list } => {
                self.draw_surface(list, WHOLE, target);
                if notice::flickers(step) {
                    let inverted = &mut Inverted::new(target, wipe::SETTINGS);
                    self.draw_surface(list, row, inverted);
                }
            }
            Kind::Rest { from } => {
                let after = self.drawn_always_on.as_ref()?;
                self.draw_resting(from, after, step, target)?;
            }
            Kind::Code => {
                screens::clear(target)
                    .and_then(|()| notice::land(step, group::CODE_SLAB, chrome::WHITE, target))
                    .expect("drawing the code landing failed");
            }
        }
        Some(())
    }

    /// Draws `step` of the clock face building in.
    fn draw_building<D>(&self, step: u32, target: &mut D) -> Option<()>
    where
        D: CoverageTarget<Color = Color>,
        D::Error: core::fmt::Debug,
    {
        clock_screen::draw_building(
            (&self.peripherals.clock, self.clock_accents.icon_rows),
            self.list(Surface::Face(Screen::Clock))?,
            step,
            &self.renderer,
            target,
        )
        .expect("drawing the clock building in failed");
        Some(())
    }

    /// Draws `step` of the way from `from` to `after`, the always-on face.
    fn draw_resting<D>(
        &self,
        from: Surface,
        after: &always_on::View,
        step: u32,
        target: &mut D,
    ) -> Option<()>
    where
        D: CoverageTarget<Color = Color>,
        D::Error: core::fmt::Debug,
    {
        match from {
            Surface::Face(Screen::Clock) => clock_screen::draw_rousing(
                after,
                &self.peripherals.clock,
                rouse::BAND - step,
                &self.renderer,
                target,
            ),
            Surface::Face(Screen::Compass) => compass_screen::draw_resting(
                after,
                &self.peripherals.compass,
                self.list(from)?,
                step,
                &self.renderer,
                target,
            ),
            // Its ring closes over it.
            Surface::Face(Screen::Members) => {
                let step = scan::DONE - 1 - step;
                if step >= scan::INSIDE {
                    self.draw_surface(from, WHOLE, target);
                } else {
                    self.draw_always_on(after, WHOLE, target);
                    scan::clear_inside(step, target).expect("clearing the ring's inside failed");
                }
                scan::draw(step, target)
            }
            // The rest leave behind the slab that brought them.
            _ => {
                let slab = Slab::landing(from != Surface::Drawer, 0, step).upright();
                let [left, right] = slab.sides();
                match self.list(from) {
                    // It left with whatever lay over it.
                    Some(list) if from == Surface::Drawer => {
                        let target = &mut Window::new(&mut *target, Point::zero(), left);
                        screens::clear(target)
                            .and_then(|()| list.draw(&self.renderer, target))
                            .expect("drawing the drawer failed");
                    }
                    _ => self.draw_surface(from, left, target),
                }
                self.draw_always_on(after, right, target);
                slab.draw(from.color(), target)
            }
        }
        .expect("drawing the way to the always-on face failed");
        Some(())
    }
}
