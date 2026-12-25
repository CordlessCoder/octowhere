//! The start-up sequence: a self-test that shows each part boot brings up as it answers, then
//! either the identity and the logo card, which hand over to the clock face, or the fault
//! screen. Section 2 of `context/design/specs/DISPLAY-AND-MOTION-SPEC.md` is its design.
//!
//! The self-test runs on the stage's clock in ms, like the faces. The identity, the card and the
//! fault screen are timed in frames at 30 fps, counted from the clock rather than from frames
//! drawn, so a late frame shows the step due at its own time.

use core::fmt::Write as _;

use embedded_graphics::{
    draw_target::DrawTarget,
    prelude::{Point, Size},
    primitives::Rectangle,
};

use super::{
    clock::ClockView,
    ease::{Ease, SETTLE},
    gesture::Micros,
    icon::{self, Glyph, Tile},
    identity,
    motion::{self, STEP, notice::Inverted},
    screens, text,
};
use crate::chrome::{
    self, Color, CoverageTarget, DISPLAY, FontdueRenderer, Knockout, MONO, MONO_BOLD, MONO_HEAVY,
    OnBackground, Window,
};

/// How many parts the self-test waits for.
pub const PARTS: usize = 7;

/// A part the self-test waits for, in the order its cells run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum Part {
    Power,
    Clock,
    Touch,
    Motion,
    Magnet,
    Gnss,
    Radio,
}

impl Part {
    pub const ALL: [Self; PARTS] = [
        Self::Power,
        Self::Clock,
        Self::Touch,
        Self::Motion,
        Self::Magnet,
        Self::Gnss,
        Self::Radio,
    ];

    #[must_use]
    pub fn index(self) -> usize {
        self as usize
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Power => "POWER",
            Self::Clock => "CLOCK",
            Self::Touch => "TOUCH",
            Self::Motion => "MOTION",
            Self::Magnet => "MAGNET",
            Self::Gnss => "GNSS",
            Self::Radio => "RADIO",
        }
    }

    /// The part's self-test glyph.
    #[must_use]
    pub fn glyph(self) -> &'static Glyph {
        match self {
            Self::Power => &[0b01110, 0b11111, 0b10001, 0b11111, 0b11111],
            Self::Clock => &[0b11111, 0b10001, 0b10101, 0b10001, 0b11111],
            Self::Touch => &[0b00100, 0b00100, 0b11011, 0b00100, 0b00100],
            Self::Motion => &[0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
            Self::Magnet => &[0b11011, 0b11011, 0b11011, 0b11111, 0b01110],
            Self::Gnss => &GNSS,
            Self::Radio => &[0b00100, 0b01010, 0b10001, 0b00100, 0b00100],
        }
    }
}

/// What a replay from the device page plays: the identity and the card, or a demonstration of
/// one part failing, from the self-test through the fault screen.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Replay {
    Good,
    Failing(Part),
}

impl Replay {
    pub const ALL: [Self; PARTS + 1] = [
        Self::Good,
        Self::Failing(Part::Power),
        Self::Failing(Part::Clock),
        Self::Failing(Part::Touch),
        Self::Failing(Part::Motion),
        Self::Failing(Part::Magnet),
        Self::Failing(Part::Gnss),
        Self::Failing(Part::Radio),
    ];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Good => "GOOD",
            Self::Failing(Part::Power) => "POWER FAIL",
            Self::Failing(Part::Clock) => "CLOCK FAIL",
            Self::Failing(Part::Touch) => "TOUCH FAIL",
            Self::Failing(Part::Motion) => "MOTION FAIL",
            Self::Failing(Part::Magnet) => "MAGNET FAIL",
            Self::Failing(Part::Gnss) => "GNSS FAIL",
            Self::Failing(Part::Radio) => "RADIO FAIL",
        }
    }

    /// The failing part's self-test glyph. A good start-up has the mark instead, which is not
    /// a 5 × 5 glyph: [`draw_mark_icon`] draws it.
    #[must_use]
    pub fn glyph(self) -> Option<&'static Glyph> {
        match self {
            Self::Good => None,
            Self::Failing(part) => Some(part.glyph()),
        }
    }
}

/// How a part's bring-up ended. Passing claims only that the part answered its driver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum Outcome {
    Answered,
    /// Nothing came back by the part's deadline, or the bus carried no reply.
    NoReply,
    /// The part replied, but not as its driver expects.
    BadReply,
}

impl Outcome {
    fn reason(self) -> &'static str {
        match self {
            Self::Answered => "",
            Self::NoReply => "NO REPLY BY DEADLINE",
            Self::BadReply => "REPLY NOT AS EXPECTED",
        }
    }
}

/// A part's bring-up, as boot reports it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum Report {
    /// Its check began. Only the radio's shows, as the list scrolls to it.
    Started(Part),
    Decided(Part, Outcome),
}

/// The panel is dark for the first frame, so that nothing left in its memory shows.
const DARK: Micros = STEP;
/// The steps the self-test opens in, from the dark, unless a part has been decided.
const OPENING: u8 = 3;
/// The steps a passed row is lit in, before it shows as it is.
const LIT: u8 = 3;
const ROW_LIT: Micros = LIT as Micros * STEP;
/// How long the finished self-test holds before what follows it. A good one is lit again for the
/// last [`FLASH`] of it, on the way to the identity.
const PASS_HOLD: Micros = 200_000;
const FLASH: Micros = 2 * STEP;
const FAIL_HOLD: Micros = 300_000;
/// Frames are counted at 30 fps, from the end of the self-test's hold.
const FRAMES_PER_SECOND: Micros = 30;
/// The identity's frames, then the card's to the clock's.
const CARD_FROM: u32 = identity::FRAMES;
const CLOCK_FROM: u32 = CARD_FROM + identity::CARD_FRAMES;
const FAULT_FRAMES: u32 = 120;
/// The damaged exit that follows the fault screen's hold, unless a touch skips it.
const EXIT_FRAMES: u32 = 18;
/// When each part reports in a demonstration, from its start, in cell order. The radio's
/// check starts as GNSS's ends.
const DEMO_REPORTS: [Micros; PARTS] = [
    150_000, 250_000, 500_000, 600_000, 750_000, 1_300_000, 1_302_000,
];
const DEMO_RADIO_STARTS: Micros = 1_300_000;
/// How long the radio's row shows its result before the list goes back to a failed POWER.
const RADIO_SHOWN: Micros = 200_000;

/// The whole sequence, from the first frame after power-on.
#[derive(Clone, Debug, Default)]
pub struct Startup {
    began: Option<Micros>,
    outcomes: [Option<(Outcome, Micros)>; PARTS],
    /// When the radio's check began, which scrolls the list to it.
    radio_started: Option<Micros>,
    /// A touch cut the identity, the card or the fault screen short.
    skipped: bool,
    /// Set on a replay, which starts the identity here and shows no self-test or fault screen.
    identity_from: Option<Micros>,
    /// A demonstration: its outcomes are scripted, not reported, and it says so.
    demo: bool,
    title: identity::TitleSlot,
}

/// Where the sequence is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    SelfTest,
    /// The identity and then the card, by frame.
    Identity(u32),
    /// The fault screen, by frame, then its exit.
    Fault(u32),
    /// Over. The clock face shows next: settled if a touch skipped the identity, otherwise
    /// running its entry, and typing its time in after the card.
    Done {
        entry: bool,
        after_card: bool,
    },
}

/// What one cell of the self-test shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cell {
    Waiting,
    /// Lit, by its step, and as it is from [`LIT`].
    Answered(u8),
    Failed,
}

/// What a frame of the sequence draws. Two equal views draw the same pixels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum View {
    /// The cells, how far the list has scrolled up, in pixels, and the step it opens in while
    /// it does.
    SelfTest {
        cells: [Cell; PARTS],
        scroll: i32,
        opening: Option<u8>,
    },
    Identity(u32),
    /// The card, by its own frame.
    Card(u32),
    Fault(u32),
}

impl Startup {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes a report. Only the first of each kind for a part counts.
    pub fn report(&mut self, report: Report, now: Micros) {
        match report {
            Report::Started(Part::Radio) => {
                self.radio_started.get_or_insert(now);
            }
            Report::Started(_) => {}
            Report::Decided(part, outcome) => {
                let slot = &mut self.outcomes[part.index()];
                if slot.is_none() {
                    *slot = Some((outcome, now));
                }
            }
        }
    }

    /// The identity and the card again from `now`, after a boot that left `self` finished. The
    /// identity's count is this boot's, whether or not every part answered.
    #[must_use]
    pub fn replay(&self, now: Micros) -> Self {
        Self {
            began: Some(now.saturating_sub(DARK)),
            outcomes: self.outcomes,
            radio_started: None,
            skipped: false,
            identity_from: Some(now),
            demo: false,
            title: identity::TitleSlot::default(),
        }
    }

    /// A demonstration of `failing` not answering, from a self-test that starts at `now`. The
    /// parts report on a fixed schedule.
    #[must_use]
    pub fn demo(failing: Part, now: Micros) -> Self {
        Self {
            began: Some(now.saturating_sub(DARK)),
            outcomes: core::array::from_fn(|i| {
                let outcome = if i == failing.index() {
                    Outcome::NoReply
                } else {
                    Outcome::Answered
                };
                Some((outcome, now + DEMO_REPORTS[i]))
            }),
            radio_started: Some(now + DEMO_RADIO_STARTS),
            skipped: false,
            identity_from: None,
            demo: true,
            title: identity::TitleSlot::default(),
        }
    }

    /// Lets the identity's title go, for a sequence that is over but kept.
    pub fn forget_title(&self) {
        self.title.forget();
    }

    /// Whether this is the boot itself, rather than a replay or a demonstration.
    #[must_use]
    pub fn is_boot(&self) -> bool {
        self.identity_from.is_none() && !self.demo
    }

    /// Starts the sequence's clock, on the first frame.
    pub fn begin(&mut self, now: Micros) {
        self.began.get_or_insert(now);
    }

    /// A touch skips the identity, the card and the fault screen. The self-test ignores it.
    pub fn touch(&mut self, now: Micros) {
        if !matches!(self.phase(now), Phase::SelfTest) {
            self.skipped = true;
        }
    }

    fn failed(&self) -> impl Iterator<Item = (Part, Outcome)> + '_ {
        Part::ALL
            .into_iter()
            .filter_map(|part| match self.outcomes[part.index()] {
                Some((outcome, _)) if outcome != Outcome::Answered => Some((part, outcome)),
                _ => None,
            })
    }

    pub(super) fn answered(&self) -> usize {
        self.outcomes
            .iter()
            .flatten()
            .filter(|(outcome, _)| *outcome == Outcome::Answered)
            .count()
    }

    /// When the identity or the fault screen starts: once every cell has been decided, the last
    /// row has settled, and the hold is over.
    fn frames_from(&self) -> Option<Micros> {
        if self.identity_from.is_some() {
            return self.identity_from;
        }
        let mut built = 0;
        for outcome in &self.outcomes {
            built = built.max(landed((*outcome)?));
        }
        built = built.max(self.scroll_settles().unwrap_or(0));
        let hold = if self.failed().next().is_some() {
            FAIL_HOLD
        } else {
            PASS_HOLD
        };
        Some(built + hold)
    }

    /// When the list starts down to the radio: as its check starts, or as it ends if no start
    /// was reported.
    fn reveal_from(&self) -> Option<Micros> {
        let decided = self.outcomes[Part::Radio.index()].map(|(_, at)| at);
        match (self.radio_started, decided) {
            (Some(started), Some(decided)) => Some(started.min(decided)),
            (started, decided) => started.or(decided),
        }
    }

    /// When the list starts back up to a failed POWER, which the radio's row pushes out of
    /// view: once the radio has decided and shown its result.
    fn return_from(&self) -> Option<Micros> {
        let reveal = self.reveal_from()?;
        let (power, at) = self.outcomes[Part::Power.index()]?;
        let radio = self.outcomes[Part::Radio.index()]?;
        (power != Outcome::Answered)
            .then(|| (reveal + SETTLE).max(landed(radio)).max(at) + RADIO_SHOWN)
    }

    /// How far the list has scrolled up at `now`, in pixels.
    fn scroll(&self, now: Micros) -> f32 {
        let Some(reveal) = self.reveal_from().filter(|&reveal| now >= reveal) else {
            return 0.0;
        };
        match self.return_from().filter(|&back| now >= back) {
            Some(back) => Ease::new(ROW_PITCH as f32, 0, back).at(now).0,
            None => Ease::new(0.0, ROW_PITCH, reveal).at(now).0,
        }
    }

    /// When the list comes to rest for the last time.
    fn scroll_settles(&self) -> Option<Micros> {
        self.return_from()
            .or(self.reveal_from())
            .map(|from| from + SETTLE)
    }

    fn scrolling(&self, now: Micros) -> bool {
        [self.reveal_from(), self.return_from()]
            .into_iter()
            .flatten()
            .any(|from| (from..from + SETTLE).contains(&now))
    }

    #[must_use]
    pub fn phase(&self, now: Micros) -> Phase {
        let failed = self.identity_from.is_none() && self.failed().next().is_some();
        let Some(from) = self.frames_from().filter(|&from| now >= from) else {
            return Phase::SelfTest;
        };
        let frame = ((now - from) * FRAMES_PER_SECOND / 1_000_000) as u32;
        match (failed, self.skipped) {
            (true, true) => Phase::Done {
                entry: true,
                after_card: false,
            },
            (false, true) => Phase::Done {
                entry: false,
                after_card: false,
            },
            (true, false) if frame >= FAULT_FRAMES + EXIT_FRAMES => Phase::Done {
                entry: true,
                after_card: false,
            },
            (true, false) => Phase::Fault(frame),
            (false, false) if frame >= CLOCK_FROM => Phase::Done {
                entry: true,
                after_card: true,
            },
            (false, false) => Phase::Identity(frame),
        }
    }

    #[must_use]
    pub fn view(&self, now: Micros) -> Option<View> {
        Some(match self.phase(now) {
            Phase::SelfTest => {
                let leaves = self.flash_from().is_some_and(|from| now >= from);
                let cells = core::array::from_fn(|i| match self.outcomes[i] {
                    None => Cell::Waiting,
                    Some((_, at)) if at > now => Cell::Waiting,
                    Some((Outcome::Answered, _)) if leaves => Cell::Answered(0),
                    Some((Outcome::Answered, at)) => {
                        Cell::Answered(motion::steps(at, now).min(LIT.into()) as u8)
                    }
                    Some(_) => Cell::Failed,
                });
                View::SelfTest {
                    opening: self
                        .opening(now)
                        .filter(|_| cells.iter().all(|&cell| cell == Cell::Waiting)),
                    cells,
                    scroll: libm::roundf(self.scroll(now)) as i32,
                }
            }
            Phase::Identity(frame) if frame < CARD_FROM => View::Identity(frame),
            Phase::Identity(frame) => View::Card(frame - CARD_FROM),
            Phase::Fault(frame) => View::Fault(frame),
            Phase::Done { .. } => return None,
        })
    }

    /// When a good self-test is lit again, on its way out.
    fn flash_from(&self) -> Option<Micros> {
        self.failed()
            .next()
            .is_none()
            .then(|| self.frames_from())?
            .map(|from| from - FLASH)
    }

    /// The step the self-test opens in at `now`, while it does.
    fn opening(&self, now: Micros) -> Option<u8> {
        let from = self.began? + DARK;
        let step = motion::steps(from, now);
        (step < OPENING.into()).then_some(step as u8)
    }

    /// The panel's brightness now, given its stored `level`.
    #[must_use]
    pub fn brightness(&self, now: Micros, level: u8) -> u8 {
        match self.began {
            Some(began) if now >= began + DARK => level,
            _ => 0,
        }
    }

    /// When the sequence next changes on its own, if nothing else arrives first.
    #[must_use]
    pub fn next_change(&self, now: Micros) -> Option<Micros> {
        let opens = self
            .began
            .is_none_or(|began| now < began + DARK + Micros::from(OPENING) * STEP);
        let next = match self.phase(now) {
            Phase::SelfTest if self.scrolling(now) => Some(now),
            Phase::SelfTest => {
                let rows = self.outcomes.iter().flatten().filter_map(|&(outcome, at)| {
                    if at > now {
                        return Some(at);
                    }
                    let step = at + (Micros::from(motion::steps(at, now)) + 1) * STEP;
                    (outcome == Outcome::Answered && step <= landed((outcome, at))).then_some(step)
                });
                let scroll = [self.reveal_from(), self.return_from()]
                    .into_iter()
                    .flatten()
                    .filter(|&from| from > now);
                let flash = self.flash_from().filter(|&from| from > now);
                rows.chain(scroll)
                    .chain(flash)
                    .chain(self.frames_from())
                    .min()
            }
            Phase::Identity(_) | Phase::Fault(_) => {
                let from = self.frames_from()?;
                let frame = (now - from) * FRAMES_PER_SECOND / 1_000_000;
                Some(from + ((frame + 1) * 1_000_000).div_ceil(FRAMES_PER_SECOND))
            }
            Phase::Done { .. } => None,
        };
        if opens { Some(now) } else { next }
    }
}

/// When a decided cell is finished: a passed one once it is no longer lit.
fn landed((outcome, at): (Outcome, Micros)) -> Micros {
    if outcome == Outcome::Answered {
        at + ROW_LIT
    } else {
        at
    }
}

pub(super) const CENTER: Point = Point::new(233, 233);
pub(super) const GNSS: Glyph = [0b00100, 0b01010, 0b10101, 0b01010, 0b00100];

/// Everything the sequence shows that is not its own: the time, and the version.
pub struct Context<'a> {
    pub clock: &'a ClockView,
    pub firmware: &'a str,
}

pub fn draw<D>(
    view: View,
    startup: &Startup,
    context: &Context<'_>,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error>
where
    D: CoverageTarget<Color = Color>,
{
    match view {
        View::SelfTest {
            cells,
            scroll,
            opening,
        } => {
            let mut version = heapless::String::<32>::new();
            let _ = if startup.demo {
                write!(version, "DEMO, NOT A HARDWARE TEST")
            } else {
                write!(version, "VERSION {}", context.firmware)
            };
            if let Some(step) = opening
                && step + 1 < OPENING
            {
                return draw_opening(step, target);
            }
            draw_self_test(&cells, scroll, &version, font, target)
        }
        View::Identity(frame) => identity::draw_identity(
            frame,
            startup.answered(),
            context,
            font,
            &startup.title,
            target,
        ),
        View::Card(frame) => identity::draw_card(frame, &startup.title, target),
        View::Fault(frame) if frame < FAULT_FRAMES => {
            draw_fault(frame, startup, context.firmware, font, true, target)
        }
        View::Fault(frame) => draw_exit(
            frame - FAULT_FRAMES,
            startup,
            context.firmware,
            font,
            target,
        ),
    }
}

// The self-test: seven rows, one a part, each with its index, glyph, name and state, in a list
// that shows six. It scrolls a row as the radio's check starts, and back for a failed POWER.

const TITLE: &str = "SELF TEST";
const TITLE_TOP: i32 = 30;
/// Where the title's ink goes.
const TITLE_BAR: Rectangle = Rectangle::new(Point::new(155, 30), Size::new(156, 20));
const COUNTER_TOP: i32 = 70;
/// How much of a row's right end holds its state.
const STATE_WIDTH: u32 = 56;
/// The list's top rule, which is also its first row's, and its bottom rule.
const ROW_TOP: i32 = 89;
const LAST_RULE: i32 = 359;
const ROW_PITCH: i32 = 45;
/// The list's fixed rules, as narrow as the rows at either end, as the glass is there.
const NARROW: (i32, i32) = (82, 384);
/// Half a row's width across the list's middle four places, and how much narrower it is for
/// each row's height its middle lies beyond them.
const WIDE_HALF: f32 = 171.0;
const NARROWING: f32 = 20.0;
/// The middles of the first and last of those four places.
const MIDDLE: (f32, f32) = (156.5, 291.5);
const VERSION_TOP: i32 = 380;

/// Where the list's rows show, between its rules.
pub const LIST: Rectangle = Rectangle::new(
    Point::new(0, ROW_TOP),
    Size::new(466, (LAST_RULE - ROW_TOP + 1) as u32),
);

fn row_top(index: usize, scroll: i32) -> i32 {
    ROW_TOP + ROW_PITCH * index as i32 - scroll
}

/// A row's columns, from where its middle is now.
fn row_columns(index: usize, scroll: i32) -> (i32, i32) {
    let middle = row_top(index, scroll) as f32 + ROW_PITCH as f32 / 2.0;
    let beyond = ((MIDDLE.0 - middle).max(middle - MIDDLE.1) / ROW_PITCH as f32).max(0.0);
    let half = WIDE_HALF - NARROWING * beyond;
    let centre = CENTER.x as f32;
    (
        libm::roundf(centre - half) as i32,
        libm::roundf(centre + half) as i32,
    )
}

fn row_tile(index: usize, scroll: i32) -> Tile {
    Tile {
        corner: Point::new(
            row_columns(index, scroll).0 + 38,
            row_top(index, scroll) + 6,
        ),
        module: 5,
        padding: 4,
    }
}

/// Everything in one row below its rule, as far as the list shows it.
#[must_use]
pub fn cell_bounds(index: usize, scroll: i32) -> Rectangle {
    let (left, right) = row_columns(index, scroll);
    let top = row_top(index, scroll);
    Rectangle::with_corners(
        Point::new(left, top + 1),
        Point::new(right - 1, top + ROW_PITCH - 1),
    )
    .intersection(&LIST)
}

fn counter(cells: &[Cell; PARTS]) -> heapless::String<16> {
    let decided = cells.iter().filter(|cell| **cell != Cell::Waiting).count();
    let mut text = heapless::String::new();
    let _ = write!(text, "DECIDED  {decided}/{PARTS}");
    text
}

fn small(
    font: &FontdueRenderer<'static, Color>,
    color: Color,
    size: u32,
    index: usize,
) -> FontdueRenderer<'static, Color> {
    text::style(font, color, size, index)
}

/// Draws `text` with its ink centred on the panel's middle column and its ink top on `top`.
fn centred<D: CoverageTarget<Color = Color>>(
    style: &FontdueRenderer<'static, Color>,
    text: &str,
    top: i32,
    target: &mut D,
) -> Result<(), D::Error> {
    let pen = Point::new(
        text::pen_x_for_ink_centre(style, text, CENTER.x as f32),
        text::baseline_for_ink_top(style, text, top),
    );
    style.draw_on_baseline(text, pen, target)
}

fn counter_style(font: &FontdueRenderer<'static, Color>) -> FontdueRenderer<'static, Color> {
    small(font, chrome::GRAY, 13, MONO)
}

/// Where the counter's ink can land, whatever it counts.
#[must_use]
pub fn counter_bounds(font: &FontdueRenderer<'static, Color>, cells: &[Cell; PARTS]) -> Rectangle {
    let style = counter_style(font);
    let text = counter(cells);
    let pen = Point::new(
        text::pen_x_for_ink_centre(&style, &text, CENTER.x as f32),
        text::baseline_for_ink_top(&style, &text, COUNTER_TOP),
    );
    style.baseline_bounds(&text, pen)
}

/// The self-test opening, before its last step: the list's rules from edge to edge, two and then
/// all of them, with a bar where the title goes.
fn draw_opening<D: DrawTarget<Color = Color>>(step: u8, target: &mut D) -> Result<(), D::Error> {
    screens::clear(target)?;
    let every = if step == 0 {
        LAST_RULE - ROW_TOP
    } else {
        ROW_PITCH
    };
    for y in (ROW_TOP..=LAST_RULE).step_by(every as usize) {
        target.fill_solid(
            &Rectangle::new(Point::new(0, y), Size::new(LIST.size.width, 1)),
            chrome::GRAY,
        )?;
    }
    if step > 0 {
        target.fill_solid(&TITLE_BAR, chrome::WHITE)?;
    }
    Ok(())
}

/// How much of a row is lit at `step`: all of it, its right half, and then its state.
fn lit(step: u8, row: Rectangle) -> Rectangle {
    let width = row.size.width;
    let lit = match step {
        0 => width,
        1 => width / 2,
        2 => STATE_WIDTH,
        _ => 0,
    };
    Rectangle::new(
        row.top_left + Point::new((width - lit) as i32, 0),
        Size::new(lit, row.size.height),
    )
}

fn draw_self_test<D: CoverageTarget<Color = Color>>(
    cells: &[Cell; PARTS],
    scroll: i32,
    version: &str,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    screens::clear(target)?;
    let field = &mut OnBackground::new(&mut *target, chrome::BLACK);
    centred(
        &small(font, chrome::WHITE, 27, DISPLAY),
        TITLE,
        TITLE_TOP,
        field,
    )?;
    centred(&counter_style(font), &counter(cells), COUNTER_TOP, field)?;
    for (i, &cell) in cells.iter().enumerate() {
        let (left, right) = row_columns(i, scroll);
        let top = row_top(i, scroll);
        if top > LAST_RULE || top + ROW_PITCH <= ROW_TOP {
            continue;
        }
        let list = &mut Window::new(&mut *field, Point::zero(), LIST);
        list.fill_solid(
            &Rectangle::with_corners(Point::new(left, top), Point::new(right - 1, top)),
            chrome::GRAY,
        )?;
        draw_row(i, cell, scroll, font, list)?;
    }
    let (left, right) = NARROW;
    for rule in [ROW_TOP, LAST_RULE] {
        field.fill_solid(
            &Rectangle::with_corners(Point::new(left, rule), Point::new(right - 1, rule)),
            chrome::GRAY,
        )?;
    }
    centred(
        &small(font, chrome::GRAY, 13, MONO),
        version,
        VERSION_TOP,
        field,
    )?;
    // What is lit of a row is it again, the other way about.
    for (i, &cell) in cells.iter().enumerate() {
        let Cell::Answered(step) = cell else {
            continue;
        };
        let area = lit(step, cell_bounds(i, scroll));
        if area.is_zero_sized() {
            continue;
        }
        let ground = &mut OnBackground::new(&mut *target, chrome::LIME);
        let row = &mut Window::new(ground, Point::zero(), area);
        row.fill_solid(&area, chrome::LIME)?;
        draw_row(i, cell, scroll, font, &mut Inverted::new(row, chrome::LIME))?;
    }
    Ok(())
}

/// Draws what row `index` holds, below its rule.
fn draw_row<D: CoverageTarget<Color = Color>>(
    index: usize,
    cell: Cell,
    scroll: i32,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    if !target.visible(&cell_bounds(index, scroll)) {
        return Ok(());
    }
    let part = Part::ALL[index];
    let (left, right) = row_columns(index, scroll);
    let top = row_top(index, scroll);
    let index_style = small(font, chrome::GRAY, 13, MONO);
    let mut number = heapless::String::<2>::new();
    let _ = write!(number, "{:02}", index + 1);
    let pen = Point::new(
        text::pen_x_for_ink_left(&index_style, &number, left + 9),
        text::baseline_for_ink_top(&index_style, &number, top + 14),
    );
    index_style.draw_on_baseline(&number, pen, target)?;
    let tile = row_tile(index, scroll);
    let (status, color) = match cell {
        Cell::Waiting => {
            tile.draw(part.glyph(), chrome::GRAY, 0, target)?;
            ("--", chrome::GRAY)
        }
        Cell::Answered(_) => {
            tile.draw(part.glyph(), chrome::WHITE, 5, target)?;
            ("OK", chrome::WHITE)
        }
        Cell::Failed => {
            tile.draw(&icon::NO_DATA, chrome::RED, 5, target)?;
            target.fill_solid(
                &Rectangle::new(Point::new(left, top + 4), Size::new(4, 36)),
                chrome::RED,
            )?;
            ("FAIL", chrome::RED)
        }
    };
    let name_style = small(font, color, 18, MONO_HEAVY);
    let name = part.name();
    // Its visible ink starts at (left + 82, top + 12); the ink box takes in a faint column and
    // row before it.
    let pen = Point::new(
        text::pen_x_for_ink_left(&name_style, name, left + 81),
        text::baseline_for_ink_top(&name_style, name, top + 11),
    );
    name_style.draw_on_baseline(name, pen, target)?;
    let status_style = small(font, color, 16, MONO_BOLD);
    let pen = Point::new(
        text::pen_x_for_ink_right(&status_style, status, right - 13),
        text::baseline_for_ink_middle(&status_style, status, (top + 23) as f32),
    );
    status_style.draw_on_baseline(status, pen, target)
}

// Shared by the identity and the fault screen.

/// Fills the set modules of `rows`, `columns` wide with the leftmost the highest bit, as
/// squares of `module` from `corner`.
pub(super) fn modules<D: DrawTarget<Color = Color>>(
    rows: &[u8],
    columns: i32,
    corner: Point,
    module: i32,
    color: Color,
    target: &mut D,
) -> Result<(), D::Error> {
    for (row, bits) in rows.iter().enumerate() {
        for column in (0..columns).filter(|column| bits & (1 << (columns - 1 - column)) != 0) {
            let at = corner + Point::new(column * module, row as i32 * module);
            target.fill_solid(&Rectangle::new(at, Size::new_equal(module as u32)), color)?;
        }
    }
    Ok(())
}

/// The version's bars, each character's four low bits least first: 2 px for a one, 1 px for a
/// zero, 2 px apart. Each is its column from the first bar's and its width.
pub(super) fn bars(version: &str) -> impl Iterator<Item = (i32, u32)> + '_ {
    version
        .bytes()
        .flat_map(|byte| (0..4).map(move |bit| if byte & (1 << bit) != 0 { 2 } else { 1 }))
        .scan(0, |at, width| {
            let bar = (*at, width);
            *at += width as i32 + 2;
            Some(bar)
        })
}

/// How far the version's bars reach, with the space after the last.
pub(super) fn bars_advance(version: &str) -> i32 {
    bars(version).map(|(_, width)| width as i32 + 2).sum()
}

/// Draws the version as bars from `left`. Returns the column past the last bar.
pub(super) fn barcode<D: DrawTarget<Color = Color>>(
    version: &str,
    left: i32,
    top: i32,
    height: u32,
    color: Color,
    target: &mut D,
) -> Result<i32, D::Error> {
    for (at, width) in bars(version) {
        target.fill_solid(
            &Rectangle::new(Point::new(left + at, top), Size::new(width, height)),
            color,
        )?;
    }
    Ok(left + bars_advance(version) - 2)
}

/// Stripes at 45°, rising to the right, `width` px of every `pitch` along each row of `area`,
/// shifted left by `shift`.
pub(super) fn hatch<D: DrawTarget<Color = Color>>(
    area: Rectangle,
    pitch: i32,
    width: i32,
    shift: i32,
    color: Color,
    target: &mut D,
) -> Result<(), D::Error> {
    let Some(bottom_right) = area.bottom_right() else {
        return Ok(());
    };
    for y in area.top_left.y..=bottom_right.y {
        let mut x = area.top_left.x;
        while x <= bottom_right.x {
            let phase = (x + y + shift).rem_euclid(pitch);
            let run = if phase < width {
                width - phase
            } else {
                pitch - phase
            };
            let end = (x + run).min(bottom_right.x + 1);
            if phase < width {
                target.fill_solid(
                    &Rectangle::new(Point::new(x, y), Size::new((end - x) as u32, 1)),
                    color,
                )?;
            }
            x = end;
        }
    }
    Ok(())
}

/// Pixel digits, three modules wide, and a dash for a time the clock cannot vouch for.
pub(super) const PIXEL_DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b010, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];
pub(super) const PIXEL_DASH: [u8; 5] = [0b000, 0b000, 0b111, 0b000, 0b000];

/// The UTC hours and minutes as four digits, while the clock has a time it trusts.
pub(super) fn utc_digits(clock: &ClockView) -> Option<[u8; 4]> {
    let state = clock.clock();
    let utc = state.utc.filter(|_| !state.stopped)?;
    let minutes = utc.div_euclid(60);
    let (hours, minutes) = (
        minutes.div_euclid(60).rem_euclid(24) as u8,
        minutes.rem_euclid(60) as u8,
    );
    Some([hours / 10, hours % 10, minutes / 10, minutes % 10])
}

// The mark, which the replay screen's icon draws.

/// The mark as the logo card drew it before the pin: 42 px modules, the icons' frame rule's
/// 11 px strokes, top-left at 128. The hatch is sized against it.
pub(super) const CARD_MARK: Mark = Mark {
    origin: (128.0, 128.0),
    module: 42.0,
    stroke: 11.0,
};
/// The hatch at `CARD_MARK`'s size: inset 5 px inside the tile's outline, 5 px stripes on a 12 px
/// pitch, all measured across the stripes. They scale with the mark.
const HATCH_INSET: f32 = 5.0;
const HATCH_STRIPE: f32 = 5.0;
const HATCH_PITCH: f32 = 12.0;

/// The OCTOWHERE mark on the icons' 5 × 5 grid: a tile's outline over modules 1–4, a corner
/// bracket in each corner module, and a line along the outer edge of each middle module.
#[derive(Clone, Copy, Debug)]
pub(super) struct Mark {
    /// The top-left corner, and the sizes, in continuous pixels.
    pub(super) origin: (f32, f32),
    pub(super) module: f32,
    pub(super) stroke: f32,
}

impl Mark {
    /// Half-open spans `[x0, x1) × [y0, y1)` from the origin, for the tile's outline, then
    /// for the corners and edge lines.
    fn tile(self) -> [(f32, f32, f32, f32); 4] {
        let (m, s) = (self.module, self.stroke);
        let (a, b) = (m, 4.0 * m);
        [
            (a, a, b, a + s),
            (a, b - s, b, b),
            (a, a + s, a + s, b - s),
            (b - s, a + s, b, b - s),
        ]
    }

    fn surround(self) -> [(f32, f32, f32, f32); 12] {
        let (m, s) = (self.module, self.stroke);
        let far = 5.0 * m;
        [
            (0.0, 0.0, m, s),
            (0.0, 0.0, s, m),
            (4.0 * m, 0.0, far, s),
            (far - s, 0.0, far, m),
            (0.0, far - s, m, far),
            (0.0, 4.0 * m, s, far),
            (4.0 * m, far - s, far, far),
            (far - s, 4.0 * m, far, far),
            (2.0 * m, 0.0, 3.0 * m, s),
            (2.0 * m, far - s, 3.0 * m, far),
            (0.0, 2.0 * m, s, 3.0 * m),
            (far - s, 2.0 * m, far, 3.0 * m),
        ]
    }

    fn fill<D: DrawTarget<Color = Color>>(
        self,
        span: (f32, f32, f32, f32),
        color: Color,
        target: &mut D,
    ) -> Result<(), D::Error> {
        let at = |v: f32, o: f32| libm::roundf(o + v) as i32;
        let (x0, y0) = (at(span.0, self.origin.0), at(span.1, self.origin.1));
        let (x1, y1) = (at(span.2, self.origin.0), at(span.3, self.origin.1));
        if x1 > x0 && y1 > y0 {
            let area = Rectangle::new(
                Point::new(x0, y0),
                Size::new((x1 - x0) as u32, (y1 - y0) as u32),
            );
            target.fill_solid(&area, color)?;
        }
        Ok(())
    }

    /// Draws the tile, the rest of the mark if `whole`, and the hatch inside the tile if
    /// `hatched`, scaling the hatch with the mark from its size on the card.
    pub(super) fn draw<D: DrawTarget<Color = Color>>(
        self,
        whole: bool,
        hatched: bool,
        color: Color,
        target: &mut D,
    ) -> Result<(), D::Error> {
        for span in self.tile() {
            self.fill(span, color, target)?;
        }
        if whole {
            for span in self.surround() {
                self.fill(span, color, target)?;
            }
        }
        if hatched {
            let scale = self.module / CARD_MARK.module;
            let inset = self.module + self.stroke + HATCH_INSET * scale;
            let from = |o: f32| libm::roundf(o + inset) as i32;
            let to = |o: f32| libm::roundf(o + 5.0 * self.module - inset) as i32;
            let (pitch, stripe) = (HATCH_PITCH * scale, HATCH_STRIPE * scale);
            // Lit where the distance across the stripes, from the panel's centre, falls in the
            // first `stripe` of each `pitch`. Along a row that distance grows by 1/√2 a pixel,
            // so each stripe's run is worked out from where it starts and ends.
            let root2 = core::f32::consts::SQRT_2;
            for y in from(self.origin.1)..to(self.origin.1) {
                let (start, end) = (from(self.origin.0), to(self.origin.0));
                let k = (y - CENTER.x - CENTER.y + 1) as f32;
                let mut n = libm::floorf((start as f32 + k) / root2 / pitch);
                loop {
                    let first = (libm::ceilf(n * pitch * root2 - k) as i32).max(start);
                    let last = (libm::ceilf((n * pitch + stripe) * root2 - k) as i32).min(end);
                    if first >= end {
                        break;
                    }
                    if last > first {
                        let run = Rectangle::new(
                            Point::new(first, y),
                            Size::new((last - first) as u32, 1),
                        );
                        target.fill_solid(&run, color)?;
                    }
                    n += 1.0;
                }
            }
        }
        Ok(())
    }
}

/// Draws the mark filling the square `bounds`, as an icon: strokes by the icons' frame rule and
/// the hatch inside the tile.
pub fn draw_mark_icon<D: DrawTarget<Color = Color>>(
    bounds: Rectangle,
    color: Color,
    target: &mut D,
) -> Result<(), D::Error> {
    let module = bounds.size.width as f32 / 5.0;
    let stroke = libm::roundf((module + 2.0) / 4.0).max(2.0);
    let origin = (bounds.top_left.x as f32, bounds.top_left.y as f32);
    Mark {
        origin,
        module,
        stroke,
    }
    .draw(true, true, color, target)
}

// The fault screen.

const DASH_ROWS: [i32; 4] = [86, 150, 366, 430];
const DASH: Size = Size::new(9, 2);
const DASH_PITCH: i32 = 46;
const DASH_FROM: i32 = 20;
const PART_CENTRES: [Point; 4] = [
    Point::new(110, 118),
    Point::new(356, 118),
    Point::new(110, 348),
    Point::new(356, 348),
];
const PART_MODULE: i32 = 9;
const BAND_ROWS: core::ops::Range<i32> = 198..318;
const STRIP_ROWS: core::ops::Range<i32> = 234..282;
const NAME_PX: u32 = 200;
/// The giant name is centred on this row's middle.
const NAME_MIDDLE: f32 = 258.0;
/// How far right of centred the giant name's ink starts, and how fast it moves left, in px a
/// frame.
const NAME_START: i32 = 60;
const NAME_SPEED: i32 = 1;
/// The ticker's size and baseline, which centres the ink of every letter and `_` in the strip,
/// whatever its line holds, how fast it moves left in px a frame, and how many frames each of
/// its two lines shows before the other.
const TICKER_PX: u32 = 34;
const TICKER_BASELINE: i32 = 267;
const TICKER_SPEED: i32 = 4;
const TICKER_TURN: u32 = 36;
const FAULT_HATCH: Rectangle = Rectangle::new(Point::new(290, 164), Size::new(29, 27));
/// The hatch's stripes and gaps along a row. It stands still.
const FAULT_HATCH_STRIPE: i32 = 6;
const MICRO_LEFT: i32 = 162;
/// The micro lines' ink tops above the band: the count and the first failure beside the hatch,
/// or with more than one failure, the count and the first two, with how many more at `MORE_LEFT`
/// on the last line.
const ABOVE_TOPS: [i32; 2] = [164, 178];
const SUMMARY_TOPS: [i32; 3] = [162, 175, 188];
const MORE_LEFT: i32 = 298;
const REASON_TOP: i32 = 328;
const FAULT_BARCODE_TOP: i32 = 345;
const FAULT_VERSION_GAP: i32 = 8;

/// Draws `text` with its ink left edge on `left` and its ink top on `top`.
fn at_ink<D: CoverageTarget<Color = Color>>(
    style: &FontdueRenderer<'static, Color>,
    text: &str,
    left: i32,
    top: i32,
    target: &mut D,
) -> Result<(), D::Error> {
    let pen = Point::new(
        text::pen_x_for_ink_left(style, text, left),
        text::baseline_for_ink_top(style, text, top),
    );
    style.draw_on_baseline(text, pen, target)
}

/// Draws the fault screen's `frame`, over its red field already painted outside the band unless
/// `field` asks for it.
fn draw_fault<D: CoverageTarget<Color = Color>>(
    frame: u32,
    startup: &Startup,
    version: &str,
    font: &FontdueRenderer<'static, Color>,
    field: bool,
    target: &mut D,
) -> Result<(), D::Error> {
    let Some((first, outcome)) = startup.failed().next() else {
        return Ok(());
    };
    let frame = frame as i32;
    // The field, band and strip run to the glass's edge, and the corners past it are never seen.
    // The band paints its own rows, black with the text knocked out of it.
    for rows in [0..BAND_ROWS.start, BAND_ROWS.end..466]
        .into_iter()
        .filter(|_| field)
    {
        let area = Rectangle::new(Point::new(0, rows.start), Size::new(466, rows.len() as u32));
        screens::clear_to(
            &mut Window::new(&mut *target, Point::zero(), area),
            chrome::RED,
        )?;
    }
    for y in DASH_ROWS {
        for x in (DASH_FROM..466).step_by(DASH_PITCH as usize) {
            target.fill_solid(&Rectangle::new(Point::new(x, y), DASH), chrome::BLACK)?;
        }
    }
    for centre in PART_CENTRES {
        let half = 5 * PART_MODULE / 2;
        modules(
            first.glyph(),
            5,
            centre - Point::new_equal(half),
            PART_MODULE,
            chrome::BLACK,
            target,
        )?;
        for top in [centre.y - 38, centre.y + 30] {
            target.fill_solid(
                &Rectangle::new(Point::new(centre.x - 32, top), Size::new(64, 8)),
                chrome::BLACK,
            )?;
        }
    }

    {
        let mut band = Knockout::new(&mut *target, BAND_ROWS, STRIP_ROWS, chrome::BLACK);
        // Drawn doubled from half its size, with its ink measured at that size.
        let style = small(font, chrome::RED, NAME_PX / 2, DISPLAY);
        let name = first.name();
        let ink = style.baseline_bounds(name, Point::zero());
        let x = (CENTER.x + NAME_START - NAME_SPEED * frame) as f32;
        let pen = Point::new(
            libm::roundf(x - ink.size.width as f32) as i32 - 2 * ink.top_left.x,
            libm::roundf(NAME_MIDDLE - ink.size.height as f32) as i32 - 2 * ink.top_left.y,
        );
        style.draw_doubled_on_baseline(name, pen, &mut band)?;
        band.finish();
    }
    {
        // Two lines take turns, both moving all the while: the failed parts' names in blue and
        // the fault in yellow.
        let mut line = heapless::String::<48>::new();
        let color = if (frame as u32 / TICKER_TURN).is_multiple_of(2) {
            for (part, _) in startup.failed() {
                let _ = write!(line, "{}_", part.name());
            }
            chrome::FAULT_BLUE
        } else {
            let _ = line.push_str("FAULT_");
            chrome::FAULT_YELLOW
        };
        let mut strip = Knockout::new(&mut *target, STRIP_ROWS, 0..0, chrome::BLACK);
        let style = small(font, color, TICKER_PX, DISPLAY);
        let baseline = TICKER_BASELINE;
        let period = libm::roundf(style.advance(&line)) as i32;
        let mut pen = (-TICKER_SPEED * frame).rem_euclid(period) - period;
        while pen < 466 {
            style.draw_on_baseline(&line, Point::new(pen, baseline), &mut strip)?;
            pen += period;
        }
        strip.finish();
    }

    let field = &mut OnBackground::new(&mut *target, chrome::RED);
    let bold = small(font, chrome::BLACK, 12, MONO_BOLD);
    let regular = small(font, chrome::BLACK, 12, MONO);
    let mut count = heapless::String::<24>::new();
    let _ = write!(count, "SELF TEST {}/{PARTS} OK", startup.answered());
    let failures = startup.failed().count();
    let tops: &[i32] = if failures > 1 {
        &SUMMARY_TOPS
    } else {
        &ABOVE_TOPS
    };
    at_ink(&bold, &count, MICRO_LEFT, tops[0], field)?;
    for ((part, _), &top) in startup.failed().zip(&tops[1..]) {
        let mut failure = heapless::String::<24>::new();
        let _ = write!(failure, "{:02} {} FAIL", part.index() + 1, part.name());
        at_ink(&regular, &failure, MICRO_LEFT, top, field)?;
    }
    if failures > 2 {
        let mut more = heapless::String::<4>::new();
        let _ = write!(more, "+{}", failures - 2);
        at_ink(&regular, &more, MORE_LEFT, SUMMARY_TOPS[2], field)?;
    }
    if failures == 1 {
        hatch(
            FAULT_HATCH,
            2 * FAULT_HATCH_STRIPE,
            FAULT_HATCH_STRIPE,
            0,
            chrome::BLACK,
            field,
        )?;
    }
    let reason = if startup.demo {
        "DEMO, NOT A FAULT"
    } else {
        outcome.reason()
    };
    at_ink(&regular, reason, MICRO_LEFT, REASON_TOP, field)?;
    let end = barcode(
        version,
        MICRO_LEFT,
        FAULT_BARCODE_TOP,
        12,
        chrome::BLACK,
        field,
    )?;
    at_ink(
        &bold,
        version,
        end + FAULT_VERSION_GAP,
        FAULT_BARCODE_TOP,
        field,
    )
}

// The fault screen's exit: the screen, still running, as one red surface that runs past the
// glass, most of which drops out in two frames before what is left lifts away.

/// The exit's first two frames drop the surface below these rows; the second also drops all of
/// it above `CAP_END` but `FRAGMENTS`.
const DROPS: [i32; 2] = [408, 338];
const CAP_END: i32 = 171;
/// Blocks bitten out of the dropped edge: their columns, and how far above the edge they reach.
const BITES: [(core::ops::Range<i32>, i32); 4] =
    [(0..64, 8), (104..160, 20), (224..288, 36), (352..416, 24)];
const FRAGMENTS: [Rectangle; 3] = [
    Rectangle::new(Point::new(40, 92), Size::new(57, 67)),
    Rectangle::new(Point::new(176, 102), Size::new(105, 55)),
    Rectangle::new(Point::new(344, 100), Size::new(71, 59)),
];
/// The glass's radius, which the surface is clipped to.
const GLASS: i32 = 233;
/// How far what is left lifts by the exit's end, easing in from its third frame.
const LIFT: f32 = 340.0;

/// The surface's columns that are left in its row `y`, `exit` frames into the exit.
fn left_of(exit: u32, y: i32) -> heapless::Vec<core::ops::Range<i32>, 8> {
    let mut spans = heapless::Vec::new();
    if exit == 0 {
        _ = spans.push(0..466);
        return spans;
    }
    let edge = DROPS[(exit as usize - 1).min(1)];
    let top = if exit == 1 { 0 } else { CAP_END };
    let mut push = |span: core::ops::Range<i32>| match spans.last_mut() {
        Some(last) if last.end == span.start => last.end = span.end,
        _ if span.is_empty() => {}
        _ => _ = spans.push(span),
    };
    if (top..edge).contains(&y) {
        let mut x = 0;
        for (columns, rise) in BITES {
            push(x..columns.start);
            if y < edge - rise {
                push(columns.clone());
            }
            x = columns.end;
        }
        push(x..466);
    }
    if exit >= 2 {
        for fragment in FRAGMENTS
            .iter()
            .filter(|fragment| fragment.rows().contains(&y))
        {
            push(fragment.columns());
        }
    }
    spans
}

/// The columns of row `y` on the glass, for rows on the panel.
fn glass(y: i32) -> core::ops::Range<i32> {
    /// Each row's first column on the glass: the pixel centres within `GLASS` of the middle.
    const LEFT: [u16; 466] = {
        let mut left = [0; 466];
        let mut y = 0;
        while y < 466 {
            // Twice the half-width, squared, from the row's middle.
            let across = 4 * GLASS * GLASS - (2 * y + 1 - 466) * (2 * y + 1 - 466);
            let root = across.cast_unsigned().isqrt();
            let ceiling = (root + (root * root != across.cast_unsigned()) as u32) as i32;
            left[y as usize] = ((466 - ceiling) / 2) as u16;
            y += 1;
        }
        left
    };
    let left = i32::from(LEFT[y as usize]);
    left..466 - left
}

fn lift(exit: u32) -> i32 {
    let u = (exit.saturating_sub(2) as f32 / 15.0).min(1.0);
    libm::roundf(LIFT * u * u) as i32
}

/// The surface, `exit` frames into the exit: what is drawn at a row lands `lift` rows higher,
/// on the columns left of it, and nowhere else.
struct Damaged<'a, T> {
    parent: &'a mut T,
    exit: u32,
    lift: i32,
}

impl<T: CoverageTarget<Color = Color>> Damaged<'_, T> {
    /// Calls `f` with each part of `columns` left in the surface's row `y`, and the parent's row
    /// it lands on.
    fn each(
        &mut self,
        y: i32,
        columns: core::ops::Range<i32>,
        mut f: impl FnMut(&mut T, core::ops::Range<i32>, i32),
    ) {
        let row = y - self.lift;
        if !(0..466).contains(&row) {
            return;
        }
        // Only the glass shows the surface.
        let glass = glass(row);
        for span in left_of(self.exit, y) {
            let (start, end) = (
                span.start.max(columns.start).max(glass.start),
                span.end.min(columns.end).min(glass.end),
            );
            if start < end {
                f(self.parent, start..end, row);
            }
        }
    }
}

impl<T: CoverageTarget<Color = Color>> embedded_graphics::geometry::Dimensions for Damaged<'_, T> {
    fn bounding_box(&self) -> Rectangle {
        Rectangle::new(Point::zero(), Size::new(466, 466))
    }
}

impl<T: CoverageTarget<Color = Color>> DrawTarget for Damaged<'_, T> {
    type Color = Color;
    type Error = T::Error;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = embedded_graphics::Pixel<Color>>,
    {
        for embedded_graphics::Pixel(point, color) in pixels {
            self.each(point.y, point.x..point.x + 1, |parent, _, row| {
                _ = parent.fill_solid(
                    &Rectangle::new(Point::new(point.x, row), Size::new(1, 1)),
                    color,
                );
            });
        }
        Ok(())
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Color) -> Result<(), Self::Error> {
        for y in area.rows() {
            self.each(y, area.columns(), |parent, span, row| {
                _ = parent.fill_solid(
                    &Rectangle::new(Point::new(span.start, row), Size::new(span.len() as u32, 1)),
                    color,
                );
            });
        }
        Ok(())
    }
}

impl<T: CoverageTarget<Color = Color>> CoverageTarget for Damaged<'_, T> {
    fn blend_row(&mut self, x: i32, y: i32, coverage: &[u8], color: Color) {
        self.each(y, x..x + coverage.len() as i32, |parent, span, row| {
            parent.blend_row(
                span.start,
                row,
                &coverage[(span.start - x) as usize..(span.end - x) as usize],
                color,
            );
        });
    }

    fn blend_row_over(&mut self, x: i32, y: i32, coverage: &[u8], color: Color, background: Color) {
        self.each(y, x..x + coverage.len() as i32, |parent, span, row| {
            let coverage = &coverage[(span.start - x) as usize..(span.end - x) as usize];
            parent.blend_row_over(span.start, row, coverage, color, background);
        });
    }

    fn paint_row(&mut self, x: i32, y: i32, coverage: &[u8], color: Color, background: Color) {
        self.each(y, x..x + coverage.len() as i32, |parent, span, row| {
            let coverage = &coverage[(span.start - x) as usize..(span.end - x) as usize];
            parent.paint_row(span.start, row, coverage, color, background);
        });
    }
}

/// The exit, `exit` frames in: the fault screen at its own frame, its text still moving, on a
/// surface that is red past the glass, less what has dropped out, lifted.
fn draw_exit<D: CoverageTarget<Color = Color>>(
    exit: u32,
    startup: &Startup,
    version: &str,
    font: &FontdueRenderer<'static, Color>,
    target: &mut D,
) -> Result<(), D::Error> {
    // Each pixel once: black where the surface has gone, and its red field where it is left,
    // but on the band, which paints its own rows.
    let lift = lift(exit);
    for row in 0..466 {
        let y = row + lift;
        let on_glass = glass(row);
        let mut x = on_glass.start;
        let spans = if (0..466).contains(&y) {
            left_of(exit, y)
        } else {
            heapless::Vec::new()
        };
        for span in spans
            .iter()
            .map(|span| span.start.max(on_glass.start)..span.end.min(on_glass.end))
        {
            if span.is_empty() {
                continue;
            }
            let at = |columns: core::ops::Range<i32>| {
                Rectangle::new(
                    Point::new(columns.start, row),
                    Size::new(columns.len() as u32, 1),
                )
            };
            target.fill_solid(&at(x..span.start.max(x)), chrome::BLACK)?;
            if !BAND_ROWS.contains(&y) {
                target.fill_solid(&at(span.clone()), chrome::RED)?;
            }
            x = span.end;
        }
        if x < on_glass.end {
            target.fill_solid(
                &Rectangle::new(Point::new(x, row), Size::new((on_glass.end - x) as u32, 1)),
                chrome::BLACK,
            )?;
        }
    }
    draw_fault(
        FAULT_FRAMES + exit,
        startup,
        version,
        font,
        false,
        &mut Damaged {
            parent: target,
            exit,
            lift,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passed_at(times: [Micros; PARTS]) -> Startup {
        let mut startup = Startup::new();
        startup.begin(0);
        for (part, at) in Part::ALL.into_iter().zip(times) {
            startup.report(Report::Decided(part, Outcome::Answered), at);
        }
        startup
    }

    fn scroll_at(startup: &Startup, now: Micros) -> i32 {
        match startup.view(now) {
            Some(View::SelfTest { scroll, .. }) => scroll,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_identity_starts_once_the_last_row_has_settled_and_the_hold_is_over() {
        let startup = passed_at([10_000, 20_000, 30_000, 40_000, 50_000, 1_000_000, 600_000]);
        let from = 1_000_000 + ROW_LIT + PASS_HOLD;
        assert_eq!(startup.phase(from - 1), Phase::SelfTest);
        assert_eq!(startup.phase(from), Phase::Identity(0));
        assert_eq!(startup.phase(from + 33_334), Phase::Identity(1));
        // 120 identity frames and 19 of the card.
        assert_eq!(startup.phase(from + 4_633_333), Phase::Identity(138));
        assert_eq!(
            startup.phase(from + 4_633_334),
            Phase::Done {
                entry: true,
                after_card: true
            }
        );
        assert_eq!(startup.view(from + 4_000_000), Some(View::Card(0)));
    }

    #[test]
    fn a_failure_holds_longer_and_shows_the_fault_screen_for_four_seconds() {
        let mut startup = passed_at([0; PARTS]);
        startup.outcomes[Part::Magnet.index()] = Some((Outcome::NoReply, 500_000));
        let from = 500_000 + FAIL_HOLD;
        assert_eq!(startup.phase(from - 1), Phase::SelfTest);
        assert_eq!(startup.phase(from), Phase::Fault(0));
        assert_eq!(startup.phase(from + 3_999_999), Phase::Fault(119));
        assert_eq!(startup.phase(from + 4_599_999), Phase::Fault(137));
        assert_eq!(
            startup.phase(from + 4_600_000),
            Phase::Done {
                entry: true,
                after_card: false
            }
        );
    }

    #[test]
    fn a_touch_skips_the_identity_but_not_the_self_test() {
        let mut startup = passed_at([0; PARTS]);
        startup.touch(0);
        assert_eq!(startup.phase(STEP), Phase::SelfTest);
        startup.touch(1_000_000);
        assert_eq!(
            startup.phase(1_000_000),
            Phase::Done {
                entry: false,
                after_card: false
            }
        );
    }

    #[test]
    fn the_first_frame_is_dark_and_the_rest_at_the_level() {
        let startup = passed_at([0; PARTS]);
        assert_eq!(
            [0, DARK - 1, DARK, 1_000_000].map(|now| startup.brightness(now, 200)),
            [0, 0, 200, 200]
        );
    }

    #[test]
    fn it_opens_in_cuts_unless_a_part_is_decided() {
        let mut startup = Startup::new();
        startup.begin(0);
        let opening = |startup: &Startup, now| match startup.view(now) {
            Some(View::SelfTest { opening, .. }) => opening,
            other => panic!("{other:?}"),
        };
        let at = |step| DARK + step * STEP;
        assert_eq!(
            [0, 1, 2, 3].map(|step| opening(&startup, at(step))),
            [Some(0), Some(1), Some(2), None]
        );
        startup.report(Report::Decided(Part::Power, Outcome::NoReply), at(1));
        assert_eq!(opening(&startup, at(1)), None);
    }

    #[test]
    fn a_good_self_test_is_lit_again_on_its_way_out_and_a_failed_one_is_not() {
        let mut startup = passed_at([0; PARTS]);
        let lit = |startup: &Startup, now| match startup.view(now) {
            Some(View::SelfTest { cells, .. }) => cells[0] == Cell::Answered(0),
            other => panic!("{other:?}"),
        };
        let until = startup.frames_from().unwrap();
        assert!(!lit(&startup, until - FLASH - 1));
        assert!(lit(&startup, until - FLASH) && lit(&startup, until - 1));
        assert_eq!(startup.next_change(until - FLASH - 1), Some(until - FLASH));
        startup.outcomes[Part::Magnet.index()] = Some((Outcome::NoReply, 0));
        let until = startup.frames_from().unwrap();
        assert!(!lit(&startup, until - 1));
    }

    #[test]
    fn frames_after_the_hold_are_due_at_thirty_a_second() {
        let startup = passed_at([0; PARTS]);
        let from = startup.frames_from().unwrap();
        assert_eq!(startup.next_change(from), Some(from + 33_334));
        assert_eq!(startup.next_change(from + 33_334), Some(from + 66_667));
        assert_eq!(startup.next_change(from + 66_667), Some(from + 100_000));
    }

    #[test]
    fn a_passed_row_is_lit_and_then_as_it_is() {
        let mut startup = Startup::new();
        startup.begin(0);
        startup.report(Report::Decided(Part::Touch, Outcome::Answered), 300_000);
        let cells = |now| match startup.view(now) {
            Some(View::SelfTest { cells, .. }) => cells[Part::Touch.index()],
            other => panic!("{other:?}"),
        };
        assert!(
            matches!(startup.view(300_000), Some(View::SelfTest { cells, .. }) if cells[0] == Cell::Waiting)
        );
        assert_eq!(
            [300_000, 333_332, 333_333, 500_000].map(cells),
            [0, 0, 1, LIT].map(Cell::Answered)
        );
        assert_eq!(startup.next_change(310_000), Some(333_333));
        assert_eq!(startup.next_change(420_000), None);
    }

    #[test]
    fn a_demonstration_reports_on_its_schedule_and_ends_on_the_fault_screen() {
        let demo = Startup::demo(Part::Magnet, 1_000_000);
        assert!(!demo.is_boot());
        let cells = |now| match demo.view(now) {
            Some(View::SelfTest { cells, .. }) => cells,
            other => panic!("{other:?}"),
        };
        assert_eq!(cells(1_100_000), [Cell::Waiting; PARTS]);
        assert_eq!(cells(1_800_000)[Part::Magnet.index()], Cell::Failed);
        assert_eq!(cells(1_800_000)[Part::Gnss.index()], Cell::Waiting);
        assert_eq!(demo.next_change(1_100_000), Some(1_150_000));
        // The radio's check starts as GNSS's ends, and the list settles last.
        assert_eq!(scroll_at(&demo, 2_299_999), 0);
        assert_eq!(scroll_at(&demo, 1_000_000 + 1_300_000 + SETTLE), ROW_PITCH);
        assert_eq!(
            demo.phase(1_000_000 + 1_300_000 + SETTLE + FAIL_HOLD),
            Phase::Fault(0)
        );
        assert_eq!(demo.brightness(1_000_000, 200), 200);
    }

    #[test]
    fn the_list_scrolls_to_the_radio_as_its_check_starts_by_the_clock() {
        let mut startup = passed_at([0, 0, 0, 0, 0, 700_000, 0]);
        startup.outcomes[Part::Radio.index()] = None;
        startup.report(Report::Started(Part::Radio), 700_000);
        assert_eq!(scroll_at(&startup, 699_999), 0);
        assert_eq!(startup.next_change(700_000), Some(700_000));
        assert_eq!(scroll_at(&startup, 700_000 + SETTLE / 2), 38);
        assert_eq!(scroll_at(&startup, 700_000 + SETTLE), ROW_PITCH);
        // The radio's result can arrive while it moves, and every decided part counts.
        startup.report(Report::Decided(Part::Radio, Outcome::Answered), 702_000);
        assert_eq!(scroll_at(&startup, 1_000_000), ROW_PITCH);
        assert!(
            matches!(startup.view(710_000), Some(View::SelfTest { cells, .. })
                if counter(&cells).as_str() == "DECIDED  7/7")
        );
        // GNSS's row settles before the list does.
        assert_eq!(startup.frames_from(), Some(700_000 + SETTLE + PASS_HOLD));
    }

    #[test]
    fn a_failed_power_brings_the_list_back_once_the_radio_has_shown() {
        let mut startup = passed_at([0, 0, 0, 0, 0, 700_000, 0]);
        startup.outcomes[Part::Power.index()] = Some((Outcome::NoReply, 50_000));
        startup.outcomes[Part::Radio.index()] = None;
        startup.report(Report::Started(Part::Radio), 700_000);
        startup.report(Report::Decided(Part::Radio, Outcome::Answered), 702_000);
        let back = 700_000 + SETTLE + RADIO_SHOWN;
        assert_eq!(scroll_at(&startup, back - 1), ROW_PITCH);
        let rests = back + SETTLE;
        assert_eq!(scroll_at(&startup, rests), 0);
        assert_eq!(startup.phase(rests + FAIL_HOLD - 1), Phase::SelfTest);
        assert_eq!(startup.phase(rests + FAIL_HOLD), Phase::Fault(0));
    }

    #[test]
    fn a_slow_radio_stays_in_view_until_it_decides() {
        let mut startup = passed_at([0, 0, 0, 0, 0, 700_000, 0]);
        startup.outcomes[Part::Power.index()] = Some((Outcome::NoReply, 50_000));
        startup.outcomes[Part::Radio.index()] = None;
        startup.report(Report::Started(Part::Radio), 700_000);
        assert_eq!(scroll_at(&startup, 3_000_000), ROW_PITCH);
        assert_eq!(startup.phase(3_000_000), Phase::SelfTest);
        startup.report(Report::Decided(Part::Radio, Outcome::NoReply), 3_000_000);
        assert_eq!(scroll_at(&startup, 3_199_999), ROW_PITCH);
        let rests = 3_200_000 + SETTLE;
        assert_eq!(scroll_at(&startup, rests), 0);
        assert_eq!(startup.phase(rests + FAIL_HOLD), Phase::Fault(0));
    }

    #[test]
    fn each_row_is_as_wide_as_where_its_middle_is() {
        let widths = |scroll| core::array::from_fn::<_, PARTS, _>(|i| row_columns(i, scroll));
        assert_eq!(
            widths(0),
            [
                (82, 384),
                (62, 404),
                (62, 404),
                (62, 404),
                (62, 404),
                (82, 384),
                (102, 364)
            ]
        );
        assert_eq!(widths(ROW_PITCH)[1], (82, 384));
        assert_eq!(widths(ROW_PITCH)[5], (62, 404));
        assert_eq!(widths(ROW_PITCH)[6], (82, 384));
        // Halfway, GNSS and the radio have each widened half their way.
        assert_eq!(widths(22)[5], (72, 394));
        assert_eq!(widths(22)[6], (92, 374));
    }

    /// The fault screen rasterizes its giant name a glyph at a time, at half size, and draws it
    /// doubled. The raster made at boot must hold the largest of those glyphs, since growing it
    /// there can fail.
    #[test]
    fn every_giant_glyph_fits_the_raster_reserved_at_boot() {
        let font = chrome::FONTS[DISPLAY];
        for c in Part::ALL.into_iter().flat_map(|part| part.name().chars()) {
            let metrics = font.metrics(c, (NAME_PX / 2) as f32);
            chrome::fits(metrics.width, metrics.height);
        }
    }

    /// Records which pixels a drawing sets.
    struct Lit(alloc::collections::BTreeSet<(i32, i32)>);

    impl embedded_graphics::geometry::OriginDimensions for Lit {
        fn size(&self) -> Size {
            Size::new(466, 466)
        }
    }

    impl DrawTarget for Lit {
        type Color = Color;
        type Error = core::convert::Infallible;
        fn draw_iter<I: IntoIterator<Item = embedded_graphics::Pixel<Color>>>(
            &mut self,
            pixels: I,
        ) -> Result<(), Self::Error> {
            self.0.extend(
                pixels
                    .into_iter()
                    .map(|embedded_graphics::Pixel(point, _)| (point.x, point.y)),
            );
            Ok(())
        }
    }

    #[test]
    fn the_ticker_centres_its_letters_and_underscores_in_the_strip() {
        let font = FontdueRenderer::new(
            chrome::FontdueRendererCtx::new_rc(),
            20,
            chrome::WHITE,
            chrome::FONTS,
        );
        let style = small(&font, chrome::WHITE, TICKER_PX, DISPLAY);
        let middle = (STRIP_ROWS.start + STRIP_ROWS.end) as f32 / 2.0;
        assert_eq!(
            TICKER_BASELINE,
            text::baseline_for_ink_middle(&style, "ABCDEFGHIJKLMNOPQRSTUVWXYZ_", middle)
        );
    }

    #[test]
    fn the_hatch_lights_the_pixels_the_stripe_test_does() {
        for mark in [
            CARD_MARK,
            Mark {
                origin: (100.0, 50.0),
                module: 13.0,
                stroke: 4.0,
            },
        ] {
            let mut drawn = Lit(alloc::collections::BTreeSet::new());
            mark.draw(false, true, chrome::LIME, &mut drawn).unwrap();
            let mut tile = Lit(alloc::collections::BTreeSet::new());
            mark.draw(false, false, chrome::LIME, &mut tile).unwrap();
            let scale = mark.module / CARD_MARK.module;
            let inset = mark.module + mark.stroke + HATCH_INSET * scale;
            let (pitch, stripe) = (HATCH_PITCH * scale, HATCH_STRIPE * scale);
            let span = |o: f32| {
                libm::roundf(o + inset) as i32..libm::roundf(o + 5.0 * mark.module - inset) as i32
            };
            let mut expected = tile.0.clone();
            for y in span(mark.origin.1) {
                for x in span(mark.origin.0) {
                    let across =
                        ((x - CENTER.x) + (y - CENTER.y) + 1) as f32 / core::f32::consts::SQRT_2;
                    if across - libm::floorf(across / pitch) * pitch < stripe {
                        expected.insert((x, y));
                    }
                }
            }
            let differ = drawn.0.symmetric_difference(&expected).count();
            assert!(
                differ <= expected.len() / 1000,
                "{differ} of {} differ",
                expected.len()
            );
        }
    }

    #[test]
    fn the_version_barcode_matches_the_design() {
        struct Columns(alloc::vec::Vec<i32>);
        impl embedded_graphics::geometry::OriginDimensions for Columns {
            fn size(&self) -> Size {
                Size::new(466, 466)
            }
        }
        impl DrawTarget for Columns {
            type Color = Color;
            type Error = core::convert::Infallible;
            fn draw_iter<I: IntoIterator<Item = embedded_graphics::Pixel<Color>>>(
                &mut self,
                pixels: I,
            ) -> Result<(), Self::Error> {
                for embedded_graphics::Pixel(point, _) in pixels {
                    if point.y == 0 && !self.0.contains(&point.x) {
                        self.0.push(point.x);
                    }
                }
                Ok(())
            }
        }
        let mut columns = Columns(alloc::vec::Vec::new());
        let end = barcode("0.1.0", 34, 0, 1, chrome::LIME, &mut columns).unwrap();
        assert_eq!(end, 99);
        let row: alloc::string::String = (34..99)
            .map(|x| if columns.0.contains(&x) { '#' } else { '.' })
            .collect();
        // The measured row of the design's identity.
        assert_eq!(
            row,
            "#..#..#..#..#..##..##..##..##..#..#..#..#..##..##..##..#..#..#..#"
        );
    }
}
