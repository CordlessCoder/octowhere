//! The short sequences of cuts that take the whole panel for a moment. The screen a cut leads to
//! is in place under it from its first step, so ending one early, as any new contact does, shows
//! that screen at once.

use super::{Drawn, Stage};
use crate::{
    chrome::{self, Color, CoverageTarget},
    ui::{
        clock_screen::{self, Mode},
        drawer, events,
        gesture::Micros,
        group,
        motion::{self, build, notice, paired},
        rest::Rest,
        screens::{self, Screen},
        second::Page,
    },
};

/// The rows a pairing's result has its heading in, and how bright its outline is.
const RESULT_HEADING: core::ops::Range<i32> = 170..230;
const OUTLINE_LEVEL: u8 = 101;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    /// The clock face building in.
    Build,
    /// The drawer opening from the notice of an event, in the notice's colour.
    Open { event: events::Id, color: Color },
    /// A pairing's tick, and then its result.
    Paired,
}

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
            Kind::Open { .. } => notice::OPENED,
            Kind::Paired => paired::DONE,
        }
    }
}

impl Stage {
    /// Builds the clock face in from `from`, whole under it. Returns false, and leaves the face
    /// to show at once, for a clock that is stopped or cannot be read.
    pub(super) fn build_clock(&mut self, from: Micros, now: Micros) -> bool {
        let clock = &self.peripherals.clock;
        if self.screen != Screen::Clock
            || matches!(
                Mode::of(&clock.clock(), &clock.zone()),
                Mode::NoData | Mode::Stopped
            )
        {
            return false;
        }
        self.settle_clock(now);
        self.cut = Some(Cut::new(Kind::Build, from));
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
        self.cut = Some(Cut::new(Kind::Open { event, color }, since));
    }

    /// Shows the tick for a pairing that has just ended well, where its result shows.
    pub(super) fn mark_paired(&mut self, now: Micros) {
        if self.rest == Rest::Awake && self.power_off.is_none() && self.shows_paired() {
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
                kind: Kind::Open { event, .. },
                since,
                ..
            } => Some((event, motion::steps(since, now) == 0)),
            _ => None,
        }
    }

    /// Whether a notice is opening and its colour has not covered the screen it came over.
    pub(super) fn opens_over(&self) -> bool {
        self.cut.is_some_and(|cut| {
            matches!(cut.kind, Kind::Open { .. })
                && cut.drawn.is_none_or(|step| step < notice::COVERED)
        })
    }

    /// Ends the sequence running, if one is, on the screen it leads to.
    pub(super) fn end_cut(&mut self) {
        if self.cut.take().is_some_and(|cut| cut.drawn.is_some()) {
            self.changed.make_full();
        }
    }

    /// Whether what the sequence running leads to is still what shows.
    fn cut_holds(&self, kind: Kind) -> bool {
        match kind {
            Kind::Build => {
                let clock = &self.peripherals.clock;
                self.screen == Screen::Clock
                    && self.faces_show()
                    && self.sheet.is_closed()
                    && self.drawer.is_none()
                    && self.toast.is_none()
                    && !matches!(
                        Mode::of(&clock.clock(), &clock.zone()),
                        Mode::NoData | Mode::Stopped
                    )
            }
            Kind::Open { .. } => self.drawer.is_some() && self.drawer_sheet.is_open(),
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
    }

    /// Draws the step of the sequence running, if one is. Returns whether it did.
    pub(super) fn draw_cut<D>(&self, target: &mut D) -> bool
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
            return false;
        };
        match kind {
            Kind::Build => {
                clock_screen::draw_building(
                    &self.peripherals.clock,
                    self.peripherals.battery,
                    self.clock_accents,
                    step,
                    &self.renderer,
                    target,
                )
                .expect("drawing the clock building in failed");
                if step >= build::BIG {
                    self.draw_overlay(target);
                }
            }
            Kind::Paired => match &self.drawn {
                _ if step < paired::RESULT => {
                    paired::draw(step, &group::DONE, target).expect("drawing the tick failed")
                }
                Some(Drawn::Group(list)) => {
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
                _ => {}
            },
            Kind::Open { color, .. } => {
                if step < notice::COVERED {
                    self.draw_under(target);
                }
                if step == 0 {
                    self.draw_overlay(target);
                }
                if let (notice::INVERTED, Some(list)) = (step, &self.drawer_list) {
                    let inverted = &mut notice::Inverted::new(target, color);
                    screens::clear(inverted).expect("clearing the panel failed");
                    list.draw(&self.renderer, inverted)
                        .expect("drawing the drawer failed");
                } else if let Some(area) = notice::flood(step, drawer::TOAST) {
                    target
                        .fill_solid(&area, color)
                        .expect("covering the panel failed");
                }
            }
        }
        true
    }
}
