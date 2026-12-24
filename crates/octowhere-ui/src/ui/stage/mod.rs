//! The UI between input and drawing: which screen shows, what touch does to it, and when it has
//! to be redrawn. The frame loop feeds it readings and draws it, and acts on the effects it
//! returns. It never touches a device, so the host drives it the same way.

mod cut;
mod damage;
mod entry;
mod opening;
mod overlay;
mod resting;
mod routing;
mod sound;

use embedded_graphics::prelude::Point;
use octowhere_sound::{Cue, Sound};

use super::{
    always_on,
    charging::Charge,
    clock::{ClockState, ZoneState},
    clock_screen,
    compass::CompassView,
    compass_screen::{Accents, DialFootprint},
    drawer::{self, Drawer},
    events::{self, Events},
    gesture::{GestureEvent, GestureTracker, Micros, SILENT_LIFT},
    group::{
        self,
        layout::List,
        view::{MeshView, MessagesView, Request},
    },
    identity, members,
    pager::{Pager, Wipe},
    panel,
    power_off::{self, PowerOff},
    rest::{self, Fade, Rest},
    scatter,
    screens::{self, Battery, Gnss, PeripheralState, Radio, Screen},
    second::{self, Effects, Page},
    sheet::Sheet,
    shift::Shift,
    startup::{self, Report, Startup},
};

pub use super::second::Store;
use crate::{
    board,
    chrome::{self, Color, CoverageTarget, Dirty, FontdueRenderer, FontdueRendererCtx},
};

use self::{
    cut::Cut,
    entry::{ClockSettled, CompassSettled},
    overlay::{MembersFrom, TOAST_FOR, Toast, new_list},
    routing::{Grid, Route},
};

/// What the motion task publishes each sample.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Motion {
    pub compass: CompassView,
}

/// The parts of the sensor task's snapshot the screens show.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Sensors {
    pub clock: ClockState,
    pub zone: ZoneState,
    pub battery: Option<Battery>,
    pub gnss: Gnss,
}

/// One read of the touch controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Touch {
    /// Up to two contacts in panel coordinates; none when nothing touches.
    Contacts([Option<Point>; 2]),
    /// The finger lifted, last found at this point.
    Lifted(Point),
    /// A gesture the controller recognised, while [`Stage::watches_for_wake`] has it report
    /// nothing else.
    Gesture(TouchGesture),
    /// The controller recognised a hand covering the screen.
    Cover,
}

/// The gestures the touch controller recognises itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TouchGesture {
    Tap,
    SwipeLeft,
    SwipeRight,
    SwipeUp,
    SwipeDown,
}

/// A short or long press of the power key or the BOOT key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    Short,
    Long,
}

const MINUTE: Micros = 60_000_000;

/// Everything that arrived since the last step.
#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub now: Micros,
    /// A fresh touch reading. `None` when the touch controller was not read this step; the
    /// last reading then stands.
    pub touch: Option<Touch>,
    pub motion: Option<Motion>,
    pub sensors: Option<Sensors>,
    /// A part boot brought up, or gave up on, while the start-up sequence shows.
    pub boot: Option<Report>,
    /// A press of the power key. The start-up sequence ignores it.
    pub key: Option<Key>,
    /// A press of the BOOT key. The start-up sequence ignores it.
    pub boot_key: Option<Key>,
}

/// What the frame loop owes after a step. [`Stage::changed`] holds the pixels it changed.
#[derive(Debug, Default)]
pub struct Update {
    /// The compass's calibration should restart.
    pub recalibrate: bool,
    /// A screen that needs fast motion samples shows, or is sliding in.
    pub samples_fast: bool,
    /// Set the display to this level now, without storing it.
    pub brightness: Option<u8>,
    /// Store this setting. The stage already shows it.
    pub store: Option<Store>,
    /// Switch the display on before this frame goes out, or off, after setting any level, once
    /// it has.
    pub display_on: Option<bool>,
    /// Power the board off. It comes once, with the display dark and switching off.
    pub power_off: bool,
    /// Ask the mesh this.
    pub mesh: Option<Request>,
    /// Play this, over any sound still playing.
    pub sound: Option<Sound>,
}

/// What the settled screen showed after a step, for the next step's damage. The screens settle
/// under exclusive conditions, so at most one has a snapshot.
enum Drawn {
    Compass(CompassView, Accents),
    Clock(clock_screen::Face),
    Panel((PeripheralState, i32, panel::Accents)),
    Page(Page, second::Accents, PeripheralState),
    /// The group screens' drawing, which is compared item by item.
    Group(alloc::boxed::Box<List>),
    /// The drawer's, open and at rest, which compares the drawer's lists of this step and the
    /// last.
    Drawer,
    /// The member face's, settled, which compares its lists of this step and the last.
    Members,
    /// A page change's: where the slab is, and what the pages on either side show.
    Wipe(Wipe, WipeSides),
}

/// What the pages on either side of the slab are drawn from, but for the member face's list.
#[derive(Clone, Copy, PartialEq)]
struct WipeSides {
    left: Screen,
    peripherals: PeripheralState,
    accents: Accents,
    clock_accents: clock_screen::Accents,
}

pub struct Stage {
    screen: Screen,
    raw_touch: [Option<Point>; 2],
    /// When a report last found a finger.
    touched_at: Micros,
    gesture: GestureTracker,
    pager: Pager,
    peripherals: PeripheralState,
    renderer: FontdueRenderer<'static, Color>,
    /// When the last cover report arrived, while the hand that sent it may still be there.
    covered_at: Option<Micros>,
    /// The compass page, while it has settled into view.
    compass_settled: Option<CompassSettled>,
    /// When the heading gave way to HOLD LEVEL, while nothing else has shown since.
    level_since: Option<Micros>,
    accents: Accents,
    fading: bool,
    /// The clock's battery gauge is moving for charging, which needs steps that nothing else
    /// asks for, and never ends while charging.
    gauge_moving: bool,
    charge: Charge,
    /// The resting screens' scatter breath, held while the screen is not awake, when it next
    /// changes, and whether a resting screen shows it, which needs a step at each change that
    /// nothing else asks for.
    breath: u8,
    breath_due: Micros,
    breathing: bool,
    drawn: Option<Drawn>,
    /// A group screen's list from before the last, which the next step fills again. A list is
    /// several kilobytes, so the stack never holds one.
    spare_list: Option<alloc::boxed::Box<List>>,
    /// The pixels the last step changed. Boxed so the frame loop's stack never holds it.
    changed: alloc::boxed::Box<Dirty>,
    dial_footprint: DialFootprint,
    /// When the clock page last settled into view, and what its accents re-reveal on.
    clock_settled: Option<ClockSettled>,
    clock_accents: clock_screen::Accents,
    /// How far the settings panel has come down over the faces.
    sheet: Sheet,
    route: Option<Route>,
    grid: Grid,
    /// When the panel last settled open, while it stays open.
    panel_settled: Option<Micros>,
    panel_accents: panel::Accents,
    /// A screen the panel opened, and when.
    page: Option<(Page, Micros)>,
    /// What the firmware last published of the mesh, which the group screens show.
    mesh: alloc::boxed::Box<MeshView>,
    /// When the group screen showing next changes on its own.
    group_due: Option<Micros>,
    page_accents: second::Accents,
    /// The start-up sequence, until it hands over to the clock face.
    startup: Option<Startup>,
    /// What the sequence showed after the last step.
    startup_view: Option<startup::View>,
    /// What the group screens keep between visits.
    group_memory: group::Memory,
    identity_marks: identity::IdentityMarks,
    /// The brightness the sequence last asked for.
    startup_level: Option<u8>,
    /// When the sequence next changes on its own.
    startup_due: Option<Micros>,
    /// A contact that skipped the sequence, which the faces ignore until it lifts.
    swallowed: bool,
    /// When the last tap came while the screen rested, waiting for the second of a double tap.
    rest_tap: Option<Micros>,
    /// The clock face's time and date type in as its next entry starts.
    clock_types_in: bool,
    /// Whether the clock face's next entry is the start-up's handover, which builds the battery
    /// gauge in rather than raising it.
    clock_builds_gauge: bool,
    /// The start-up once it has finished, which a replay counts its parts from.
    last_boot: Option<Startup>,
    rest: Rest,
    /// When the timeout timer last restarted, and the heading then.
    active_since: Micros,
    heading_anchor: Option<u16>,
    /// The level the display shows while awake, which the dim and the always-on face are taken
    /// from.
    level: u8,
    /// The level last sent to the display.
    shown_level: u8,
    /// A change of level under way.
    fade: Option<Fade>,
    /// No entry starts before this, so one does not run on a panel still waking.
    entry_from: Micros,
    /// What the always-on face showed after the last step, while it shows.
    drawn_always_on: Option<always_on::View>,
    /// The battery the always-on face shows, taken again only when it redraws for a minute, and
    /// the stage's minute when it was, for a face whose time stands still.
    shown_battery: (Option<Battery>, Micros),
    /// The power-off confirmation, over whatever showed when the key opened it.
    power_off: Option<PowerOff>,
    /// [`Update::power_off`] has gone out.
    powered_off: bool,
    /// Where the pixel shift has the picture, and the stage's minute at the last step and the
    /// page the pager last settled on, which the shift moves on.
    shift: Shift,
    minute: Micros,
    settled_page: usize,
    /// What happened at run time, which the drawer lists and the unread arc tells of.
    events: Events,
    /// The drawer an upward drag on a face opens, and its travel up over them.
    drawer: Option<Drawer>,
    drawer_sheet: Sheet,
    /// What the drawer drew at the last step, while it shows.
    drawer_list: Option<alloc::boxed::Box<List>>,
    /// A list to build the drawer into next. Lists are kilobytes, so they are swapped rather than
    /// copied.
    drawer_spare: Option<alloc::boxed::Box<List>>,
    /// A sequence of cuts taking the whole panel, while one runs.
    cut: Option<Cut>,
    toast: Option<Toast>,
    /// An event to tell of once the finger that was down when it came lifts.
    held_toast: Option<events::Id>,
    /// What lies over the screen after the last step: the toast, and the colour of the unread arc.
    overlay: Option<(alloc::boxed::Box<List>, Option<Color>)>,
    overlay_spare: Option<alloc::boxed::Box<List>>,
    /// What the member face drew at the last step, while it shows, and a list to build it into
    /// next.
    members_list: Option<alloc::boxed::Box<List>>,
    members_spare: Option<alloc::boxed::Box<List>>,
    /// What `members_list` was built from, kilobytes for the group, and whether the last step
    /// kept it rather than building it again.
    members_from: Option<alloc::boxed::Box<MembersFrom>>,
    members_kept: bool,
    /// The member the face shows selected, by its device.
    member: Option<[u8; 8]>,
    /// What of each message too tall to show whole has been read, line by line, which closing
    /// the drawer keeps.
    coverage: drawer::Coverage,
    /// The declination where the device last had a fix, and the true heading the member face
    /// turns by.
    declination: Option<f32>,
    true_heading: Option<u16>,
    /// The messages this device can read, in memory the firmware lends: tens of kilobytes.
    /// `None` until it does, which leaves the Messages root empty.
    messages: Option<&'static mut MessagesView>,
    /// The messages changed since the events last followed them.
    messages_changed: bool,
    /// A draft kept while the drawer is closed.
    kept_draft: Option<drawer::Draft>,
    /// The last sound, and when it rang.
    rung: Option<(Cue, Micros)>,
    /// The last pairing whose end rang, and whether the start-up showing has.
    pairing_rung: u32,
    startup_rung: bool,
    /// When what the DEVICE page says of the radio next changes on its own, while it shows.
    radio_due: Option<Micros>,
}

impl Stage {
    /// A stage that opens on the start-up sequence, for boot to report each part to.
    #[must_use]
    pub fn starting(peripherals: PeripheralState) -> Self {
        Self {
            startup: Some(Startup::new()),
            ..Self::new(peripherals)
        }
    }

    #[must_use]
    pub fn new(peripherals: PeripheralState) -> Self {
        // A level read back from the flash keeps the floor the editor keeps.
        let peripherals = PeripheralState {
            brightness: peripherals.brightness.max(second::FLOOR_LEVEL),
            ..peripherals
        };
        Self {
            screen: Screen::ALL[0],
            raw_touch: [None; 2],
            touched_at: 0,
            gesture: GestureTracker::default(),
            pager: Pager::new(0, Screen::ALL.len(), board::LCD_WIDTH as i32),
            renderer: FontdueRenderer::new(
                FontdueRendererCtx::new_rc(),
                20,
                chrome::WHITE,
                chrome::FONTS,
            ),
            covered_at: None,
            compass_settled: None,
            level_since: None,
            accents: Accents::FULL,
            fading: false,
            gauge_moving: false,
            charge: Charge::default(),
            breath: u8::MAX,
            breath_due: 0,
            breathing: false,
            drawn: None,
            spare_list: None,
            changed: alloc::boxed::Box::new(Dirty::new()),
            dial_footprint: DialFootprint::default(),
            clock_settled: None,
            clock_accents: clock_screen::Accents::FULL,
            sheet: Sheet::new(board::LCD_HEIGHT as i32),
            route: None,
            grid: Grid::default(),
            panel_settled: None,
            panel_accents: panel::Accents::HIDDEN,
            page: None,
            mesh: alloc::boxed::Box::default(),
            group_due: None,
            page_accents: second::Accents::FULL,
            startup: None,
            startup_view: None,
            group_memory: group::Memory::default(),
            identity_marks: identity::IdentityMarks::default(),
            startup_level: None,
            startup_due: None,
            swallowed: false,
            rest_tap: None,
            clock_types_in: false,
            clock_builds_gauge: false,
            last_boot: None,
            rest: Rest::Awake,
            active_since: 0,
            heading_anchor: None,
            level: peripherals.brightness,
            shown_level: peripherals.brightness,
            fade: None,
            entry_from: 0,
            drawn_always_on: None,
            shown_battery: (None, 0),
            power_off: None,
            powered_off: false,
            shift: Shift::default(),
            minute: 0,
            settled_page: 0,
            events: Events::default(),
            drawer: None,
            drawer_sheet: Sheet::new(board::LCD_HEIGHT as i32),
            drawer_list: None,
            drawer_spare: None,
            cut: None,
            toast: None,
            held_toast: None,
            overlay: None,
            overlay_spare: None,
            members_list: None,
            members_spare: None,
            members_from: None,
            members_kept: false,
            member: None,
            coverage: drawer::Coverage::default(),
            declination: None,
            true_heading: None,
            messages: None,
            messages_changed: false,
            kept_draft: None,
            rung: None,
            pairing_rung: 0,
            startup_rung: false,
            radio_due: None,
            peripherals,
        }
    }

    /// What happened at run time.
    #[must_use]
    pub fn events(&self) -> &Events {
        &self.events
    }

    /// The drawer, while it shows or moves.
    #[must_use]
    pub fn drawer(&self) -> Option<&Drawer> {
        self.drawer.as_ref()
    }

    /// The event a toast tells of, while one shows.
    #[must_use]
    pub fn toast(&self) -> Option<events::Id> {
        self.toast.map(|toast| toast.event)
    }

    /// How far the picture is moved on the panel against burn-in. The display moves it; touch
    /// arrives where the panel was touched, and the stage takes this off. The start-up, and a
    /// replay of it, show unmoved.
    #[must_use]
    pub fn shift(&self) -> Point {
        if self.startup.is_some() {
            Point::zero()
        } else {
            self.shift.offset()
        }
    }

    /// Where the picture is in pixel shift's round. The start-up shows unmoved whatever it says.
    #[must_use]
    pub fn shift_state(&self) -> Shift {
        self.shift
    }

    /// Holds the picture at `shift::POSITIONS[index]`, or with `None` lets the stage move it
    /// again, for a simulator to look at one position. The display must flush in full after a
    /// change, as it does whenever the offset changes.
    pub fn pin_shift(&mut self, index: Option<usize>, now: Micros) {
        self.shift.pin(index, now);
    }

    /// Takes what the firmware has published of the mesh.
    pub fn set_mesh(&mut self, mesh: MeshView) {
        self.update_mesh(|view| *view = mesh);
    }

    /// Lets `write` change the mesh's view where the stage keeps it, and returns what it
    /// returns.
    pub fn update_mesh<R>(&mut self, write: impl FnOnce(&mut MeshView) -> R) -> R {
        let result = write(&mut self.mesh);
        self.peripherals.members = self.mesh.group.as_ref().map(|group| group.count() as u8);
        self.peripherals.name = self.mesh.name;
        result
    }

    #[must_use]
    pub fn mesh(&self) -> &MeshView {
        &self.mesh
    }

    /// Keeps the messages in `messages` from now on, which the firmware makes where there is
    /// room for them.
    pub fn use_messages(&mut self, messages: &'static mut MessagesView) {
        self.messages = Some(messages);
        self.messages_changed = true;
    }

    /// Lets `write` change the messages where the stage keeps them; it returns whether it did.
    /// Nothing happens without [`use_messages`](Self::use_messages).
    pub fn update_messages(&mut self, write: impl FnOnce(&mut MessagesView) -> bool) {
        if let Some(messages) = self.messages.as_deref_mut() {
            self.messages_changed |= write(messages);
        }
    }

    #[must_use]
    pub fn messages(&self) -> Option<&MessagesView> {
        self.messages.as_deref()
    }

    /// Hands back the memory [`use_messages`](Self::use_messages) lent, for a stage that
    /// replaces this one.
    pub fn take_messages(&mut self) -> Option<&'static mut MessagesView> {
        self.messages.take()
    }

    /// Draws every glyph into `buffer` from now on: one [`chrome::raster_buffer`] made before the
    /// heap fills, so that it never has to grow.
    pub fn use_raster(&mut self, buffer: alloc::vec::Vec<f32>) {
        self.renderer.ctx.borrow_mut().use_raster(buffer);
    }

    /// Whether the start-up sequence still shows.
    #[must_use]
    pub fn starting_up(&self) -> bool {
        self.startup.is_some()
    }

    /// When the stage next changes on its own, if nothing arrives first and it is not
    /// [animating](Self::is_animating), which wants a step as soon as possible.
    #[must_use]
    pub fn next_change(&self) -> Option<Micros> {
        let rest = match self.rest {
            Rest::Awake if self.startup.is_none() => self
                .peripherals
                .timeout
                .duration()
                .map(|timeout| self.active_since + timeout),
            Rest::Dimmed { since } => Some(since + rest::DIM_HOLD),
            Rest::Darkening { since } => Some(since + rest::OFF_FADE),
            _ => None,
        };
        let power_off = self
            .power_off
            .as_ref()
            .and_then(|power_off| match power_off.confirmed() {
                Some(confirmed) => (!self.powered_off).then_some(confirmed + power_off::FADE),
                None => power_off.deadline(),
            });
        let silent_lift = self.raw_touch[0].map(|_| self.touched_at + SILENT_LIFT);
        let page = self.page.as_ref().and_then(|(page, _)| page.next_change());
        let radio = self.radio_due.filter(|_| self.page.is_some());
        let group = self.page.as_ref().and(self.group_due);
        let toast = self.toast.map(|toast| toast.since + TOAST_FOR);
        let drawer = self
            .drawer_list
            .as_ref()
            .and_then(|list| list.due())
            .into_iter()
            .chain(self.drawer.as_ref().and_then(Drawer::read_due))
            .min();
        let overlay = self.overlay.as_ref().and_then(|(list, _)| list.due());
        let members = self.members_list.as_ref().and_then(|list| list.due());
        [
            self.breathing.then_some(self.breath_due),
            self.startup_due,
            rest,
            power_off,
            self.gesture.lift_due(),
            silent_lift,
            page,
            radio,
            group,
            toast,
            drawer,
            overlay,
            members,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// The power-off confirmation, while it shows.
    #[must_use]
    pub fn power_off(&self) -> Option<&PowerOff> {
        self.power_off.as_ref()
    }

    /// Where the screen is on its way to rest.
    #[must_use]
    pub fn rest(&self) -> Rest {
        self.rest
    }

    /// The level last sent to the display.
    #[must_use]
    pub fn shown_level(&self) -> u8 {
        self.shown_level
    }

    /// Jumps to `screen` as though the pager had come to rest on it, with the panel closed.
    pub fn show(&mut self, screen: Screen) {
        self.sheet.set(false);
        self.page = None;
        self.panel_settled = None;
        self.face(screen);
    }

    /// Puts `screen` under the panel, to show when the panel next moves off it.
    fn face(&mut self, screen: Screen) {
        let page = Screen::ALL
            .iter()
            .position(|&each| each == screen)
            .expect("every screen is in the ring");
        self.pager = Pager::new(page, Screen::ALL.len(), board::LCD_WIDTH as i32);
        self.screen = screen;
        self.compass_settled = None;
        self.level_since = None;
        self.clock_settled = None;
        // An open panel or page keeps its snapshot: the face changes under it.
        if matches!(
            self.drawn,
            Some(Drawn::Compass(..) | Drawn::Clock(_) | Drawn::Members)
        ) {
            self.drawn = None;
        }
    }

    /// How far the panel has come down over the faces: 0 closed, the panel's height open.
    #[must_use]
    pub fn panel_offset(&self) -> i32 {
        self.sheet.offset()
    }

    /// The grid's sideways scroll: 0 with the first two columns in view.
    #[must_use]
    pub fn panel_scroll(&self) -> i32 {
        self.grid.scroll
    }

    /// How far the panel's accents have come in.
    #[must_use]
    pub fn panel_accents(&self) -> panel::Accents {
        self.panel_accents
    }

    /// The screen the panel opened, if one shows.
    #[must_use]
    pub fn page(&self) -> Option<&Page> {
        self.page.as_ref().map(|(page, _)| page)
    }

    /// The text a group screen showed at the last step, for tests and tools to read.
    pub fn group_text(&self) -> impl Iterator<Item = &str> {
        let items = match &self.drawn {
            Some(Drawn::Group(list)) => list.items(),
            _ => &[],
        };
        items.iter().filter_map(|item| match &item.shape {
            group::layout::Shape::Text(text) => Some(text.text.as_str()),
            _ => None,
        })
    }

    /// The text the drawer showed at the last step, for tests and tools to read.
    pub fn drawer_text(&self) -> impl Iterator<Item = &str> {
        let items = self
            .drawer_list
            .as_ref()
            .map_or(&[][..], |list| list.items());
        items.iter().filter_map(|item| match &item.shape {
            group::layout::Shape::Text(text) => Some(text.text.as_str()),
            _ => None,
        })
    }

    /// The text the member face showed at the last step, its rim labels among it, for tests
    /// and tools to read.
    pub fn members_text(&self) -> impl Iterator<Item = &str> {
        let items = self
            .members_list
            .as_ref()
            .map_or(&[][..], |list| list.items());
        items.iter().filter_map(|item| match &item.shape {
            group::layout::Shape::Text(text) => Some(text.text.as_str()),
            group::layout::Shape::Turned(turned) => Some(turned.text.as_str()),
            _ => None,
        })
    }

    /// The id of the member the member face shows selected.
    #[must_use]
    pub fn member(&self) -> Option<u8> {
        let device = self.member?;
        let (id, _) = self
            .mesh
            .group
            .as_ref()?
            .members()
            .find(|(_, member)| member.device == device)?;
        Some(id)
    }

    /// How far a face has moved down off the display.
    fn face_offset(&self) -> i32 {
        if self.page.is_some() {
            return self.sheet.height();
        }
        self.sheet.offset()
    }

    /// Whether the drawer is open and at rest, when it is all that draws.
    fn drawer_covers(&self) -> bool {
        self.drawer.is_some() && self.drawer_sheet.is_open() && !self.opens_over()
    }

    /// Whether the faces show: nothing the panel opened, nor the panel or the drawer open over
    /// them.
    fn faces_show(&self) -> bool {
        self.page.is_none() && !self.sheet.is_open() && !self.drawer_covers()
    }

    /// The pixels the last [`step`](Self::step) changed.
    #[must_use]
    pub fn changed(&self) -> &Dirty {
        &self.changed
    }

    #[must_use]
    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// How far the compass page's accents have come in.
    #[must_use]
    pub fn accents(&self) -> Accents {
        self.accents
    }

    /// How far the clock face's accents have come in.
    #[must_use]
    pub fn clock_accents(&self) -> clock_screen::Accents {
        self.clock_accents
    }

    #[must_use]
    pub fn peripherals(&self) -> &PeripheralState {
        &self.peripherals
    }

    /// Where the last touch reading put the first finger, if one was down.
    #[must_use]
    pub fn contact(&self) -> Option<Point> {
        self.raw_touch[0]
    }

    /// The screen rests on the always-on face or dark, and wakes only on a double tap, so the
    /// touch controller should report only the gestures it recognises. The contacts it would
    /// report otherwise do nothing here.
    #[must_use]
    pub fn watches_for_wake(&self) -> bool {
        matches!(self.rest, Rest::AlwaysOn | Rest::Off)
    }

    /// A finger is down, or the gesture tracker has not yet seen it lift. Touch should be read
    /// again soon even without an interrupt.
    #[must_use]
    pub fn in_contact(&self) -> bool {
        self.raw_touch[0].is_some() || self.gesture.in_contact()
    }

    /// Whether a step with `motion` would show or restart anything: any change of it while the
    /// compass, the panel or a page shows, and otherwise only one that moves the member face's
    /// held heading, or turns the heading far enough to count as use. The frame loop keeps a
    /// sample this turns down for the next step, whatever wakes it.
    #[must_use]
    pub fn needs_motion(&self, motion: &Motion) -> bool {
        let compass = &motion.compass;
        if *compass == self.peripherals.compass {
            return false;
        }
        if self.screen == Screen::Compass
            || self.wipes_to(Screen::Compass)
            || self.page.is_some()
            || !self.sheet.is_closed()
        {
            return true;
        }
        let held = members::hold(
            self.true_heading,
            members::true_heading(compass, self.declination),
        );
        // As `heading_moved` takes it, where a first heading sets the anchor.
        let turned = self.screen == Screen::Members
            && self.faces_show()
            && match (self.heading_anchor, compass.heading_decidegrees) {
                (Some(anchor), Some(heading)) => {
                    rest::heading_apart(anchor, heading) > rest::HEADING_RESTART
                }
                (None, Some(_)) => true,
                _ => false,
            };
        let without =
            |compass| members::no_heading(compass, self.declination, &self.peripherals.gnss);
        held != self.true_heading
            || without(compass) != without(&self.peripherals.compass)
            || turned
    }

    /// A page change or a fade is under way, so the next step should come without waiting for
    /// input.
    #[must_use]
    pub fn is_animating(&self) -> bool {
        self.is_changing() || self.gauge_moving
    }

    /// As [`is_animating`](Self::is_animating), but for the charging gauge, which never stops
    /// while charging.
    #[must_use]
    pub fn is_changing(&self) -> bool {
        self.pager.is_moving()
            || self.sheet.is_moving()
            || self.drawer_sheet.is_moving()
            || self.drawer.as_ref().is_some_and(Drawer::is_moving)
            || self.grid.snap.is_some()
            || self.fading
            || self.fade.is_some()
    }

    pub fn step(&mut self, input: Input) -> Update {
        let update = self.advance(input);
        if let Some(level) = update.brightness {
            self.shown_level = level;
        }
        update
    }

    fn advance(&mut self, input: Input) -> Update {
        let Input {
            now,
            touch,
            motion,
            sensors,
            boot,
            key,
            boot_key,
        } = input;
        let offset = self.shift();
        let touch = touch.map(|touch| match touch {
            Touch::Contacts(contacts) => Touch::Contacts(contacts.map(|p| p.map(|p| p - offset))),
            Touch::Lifted(point) => Touch::Lifted(point - offset),
            other => other,
        });
        self.changed.clear();
        self.fading = false;
        self.gauge_moving = false;
        self.breathing = false;
        // A page change holds the scatter still, so that only what the slab crosses is redrawn.
        if self.rest == Rest::Awake && !self.pager.is_moving() {
            self.breath = scatter::breath(now);
            self.breath_due = scatter::next_breath(now);
        }
        let mut update = Update::default();
        // Set where a change needs the whole panel redrawn. The settled screens work out their
        // own damage instead.
        let mut full = false;

        if let Some(motion) = motion {
            self.peripherals.compass = motion.compass;
            full |= self.screen == Screen::Compass;
        }
        if let Some(sensors) = sensors {
            self.peripherals.clock = self.peripherals.clock.read(sensors.clock, sensors.zone);
            self.peripherals.battery = sensors.battery;
            self.charge.read(sensors.battery, now);
            self.peripherals.gnss = sensors.gnss;
            self.declination = members::declination(&sensors.gnss, &self.peripherals.clock.clock());
            full |= self.screen == Screen::Clock;
            if let Some(id) = self.events.battery(sensors.battery, now) {
                self.ring_event(id, now, &mut update);
                self.announce(id, now, &mut update);
            }
            if let Some(id) = self.events.gnss(&sensors.gnss.health, now) {
                self.ring_event(id, now, &mut update);
                self.announce(id, now, &mut update);
            }
        }
        if core::mem::take(&mut self.messages_changed)
            && let Some(messages) = self.messages.as_deref()
            && let Some(id) = self.events.messages(
                messages,
                self.mesh.group.as_ref().map(|group| group.own),
                now,
            )
        {
            self.ring_event(id, now, &mut update);
            self.announce(id, now, &mut update);
        }
        if let Some(id) = self.events.removals(
            &self.mesh.removals,
            self.mesh.group.as_ref().map(|group| group.own),
            now,
        ) {
            self.ring_event(id, now, &mut update);
            self.announce(id, now, &mut update);
        }
        if let Some(id) = self.events.members(&self.mesh, now) {
            self.ring_event(id, now, &mut update);
            self.announce(id, now, &mut update);
        }
        self.ring_pairing(now, &mut update);

        // A finger that has gone quiet stands in for the lift report the controller never sent.
        let touch = touch.or_else(|| {
            (self.raw_touch[0].is_some() && now.saturating_sub(self.touched_at) >= SILENT_LIFT)
                .then_some(Touch::Contacts([None; 2]))
        });
        let was_down = self.raw_touch[0].is_some();
        if let Some(touch) = touch {
            self.raw_touch = match touch {
                Touch::Contacts(contacts) => contacts,
                Touch::Lifted(_) | Touch::Gesture(_) | Touch::Cover => [None; 2],
            };
            if self.raw_touch[0].is_some() {
                self.touched_at = now;
            }
        }
        // The timer does not run during the start-up; it restarts when the clock face takes over.
        if self.startup.is_some() {
            self.restart(now);
            if self.step_startup(now, boot, touch.is_some(), &mut update) {
                return update;
            }
        }
        if let Some(key) = key {
            self.press(key, now, &mut update);
        }
        if let Some(key) = boot_key {
            self.press_boot(key);
        }
        if self.power_off.is_some() {
            self.step_power_off(now, touch, &mut update);
            self.drawer.iter_mut().for_each(Drawer::pause_reading);
            return update;
        }
        let contact = touch.is_some() && self.raw_touch[0].is_some();
        let mut touch = touch;
        if self.step_rest(now, contact, &mut touch, &mut update) {
            self.drawer.iter_mut().for_each(Drawer::pause_reading);
            return update;
        }
        self.step_fade(now, &mut update);
        if self.raw_touch[0].is_none() {
            self.swallowed = false;
        }

        let previous = (
            self.pager.view(),
            self.sheet.offset(),
            self.grid.scroll,
            self.page.is_some(),
            self.drawer_sheet.offset(),
        );
        if contact && !was_down {
            self.skip_paired();
        }
        let event = self.gesture(touch, now);
        if matches!(event, GestureEvent::Down(_)) {
            // A sequence never holds up what the user does next.
            self.end_cut();
        }
        let mut effects = Effects::default();
        self.step_toast(&event, now, &mut update);
        if self.toast_tapped(&event, now) {
            // The tap opened the drawer at its event, and does nothing else.
        } else if self.drawer.is_some() {
            self.route_drawer(&event, now, &mut effects);
        } else {
            self.route_event(&event, now, &mut effects, &mut update);
        }
        if let Some((Page::Group(flow), _)) = &mut self.page {
            let (exit, moving) = flow.step(&self.mesh, now, &mut effects.mesh);
            self.fading |= moving;
            self.group_exit(exit, now);
        }

        if let Some(touch) = touch
            && self.new_cover(touch, now)
        {
            self.go_home(now, &mut effects);
        }
        self.apply(effects, &mut update);

        self.pager.step(now);
        self.drawer_sheet.step(now);
        if let Some(drawer) = &mut self.drawer {
            let mail = drawer::Mail {
                messages: self.messages.as_deref(),
                group: self.mesh.group.as_ref(),
                radio: self.mesh.radio,
                font: &self.renderer,
            };
            drawer.step(&self.events, &mail, now);
            if let Some(messages) = self.messages.as_deref() {
                self.coverage
                    .retain(|id| messages.get(id).is_some_and(|message| message.unread));
            }
            let foreground = self.rest == Rest::Awake
                && self.drawer_sheet.is_open()
                && self.power_off.is_none()
                && self.startup.is_none();
            if let Some(id) = drawer.read(&mail, &mut self.coverage, foreground, now) {
                if update.mesh.is_none() {
                    update.mesh = Some(Request::Read(id));
                }
                // Shown read at once; the mesh's next view says the same.
                if let Some(message) = self
                    .messages
                    .as_deref_mut()
                    .and_then(|messages| messages.get_mut(id))
                {
                    message.unread = false;
                    self.messages_changed = true;
                }
            }
            if self.drawer_sheet.is_closed() {
                self.kept_draft = drawer.take_draft();
                self.drawer = None;
                self.drawer_list = None;
            }
        }
        let (was_open, was_closed) = (self.sheet.is_open(), self.sheet.is_closed());
        self.sheet.step(now);
        self.grid.step(now);
        self.follow_radio(now);
        if let Some((page, _)) = &mut self.page {
            self.fading |= page.step(now, &self.peripherals, &self.renderer);
        }
        // A panel that springs back without closing keeps its entry: the accents it faded on the
        // way out come back with its offset.
        if self.sheet.is_open() && self.panel_settled.is_none() {
            self.panel_settled = Some(now);
        }
        if self.sheet.is_open() && !was_open {
            // The face under the panel starts its entry again when the panel leaves it.
            self.compass_settled = None;
            self.clock_settled = None;
        }
        if self.sheet.is_closed() {
            self.panel_settled = None;
        }
        // The shift moves where the whole picture changes anyway: a new page settling, the
        // panel settling open or shut, and failing those a minute's change once it is due.
        let page = self.pager.view().page;
        let settled = !self.pager.is_moving() && page != self.settled_page;
        if !self.pager.is_moving() {
            self.settled_page = page;
        }
        let panel = (self.sheet.is_open() && !was_open) || (self.sheet.is_closed() && !was_closed);
        let minute = now / MINUTE;
        if settled || panel || (minute != self.minute && self.shift.is_due(now)) {
            self.shift.advance(now);
        }
        self.minute = minute;

        let view = self.pager.view();
        let left = core::mem::replace(&mut self.screen, Screen::ALL[view.page]);
        if left != self.screen {
            self.arrive(self.screen, now);
        }
        let face_shows = self.faces_show();
        let samples_fast = |screen: Screen| matches!(screen, Screen::Compass | Screen::Members);
        update.samples_fast = face_shows
            && (samples_fast(self.screen)
                || view
                    .wipe
                    .is_some_and(|wipe| samples_fast(Screen::ALL[wipe.to])));

        let accents = self.compass_accents(now);
        if accents != self.accents {
            self.accents = accents;
            full = true;
        }
        let clock_accents = self.advance_clock_accents(now);
        if clock_accents != self.clock_accents {
            self.clock_accents = clock_accents;
            full = true;
        }
        self.panel_accents = self.advance_panel_accents(now);
        self.page_accents = self
            .page
            .as_ref()
            .map_or(second::Accents::FULL, |(_, opened)| {
                second::Accents::at(*opened, now)
            });
        self.fading |= self.page_accents != second::Accents::FULL;

        let current = (
            view,
            self.sheet.offset(),
            self.grid.scroll,
            self.page.is_some(),
            self.drawer_sheet.offset(),
        );
        let grid_only = current.2 != previous.2
            && (current.0, current.1, current.3, current.4)
                == (previous.0, previous.1, previous.3, previous.4);
        full |= current != previous && !grid_only;
        let group_list = match &self.page {
            Some((Page::Group(flow), _)) => {
                let mut list = self.spare_list.take().unwrap_or_else(new_list);
                flow.view(
                    &mut list,
                    &self.mesh,
                    &self.peripherals.gnss,
                    &self.group_memory,
                    now,
                    &self.renderer,
                );
                Some(list)
            }
            _ => None,
        };
        self.group_due = group_list.as_ref().and_then(|list| list.due());
        let drawer_before = self.build_drawer(now);
        let members_before = self.build_members(now);
        self.track_damage(full, group_list, drawer_before, members_before);
        if self.members_list.is_none() {
            // Lists are kilobytes; a hidden face keeps none.
            self.members_spare = None;
            self.members_from = None;
        }
        self.track_overlay(now);
        self.step_cut(now);

        let moved = current != previous
            || self.pager.is_moving()
            || self.sheet.is_moving()
            || self.drawer_sheet.is_moving()
            || self.grid.snap.is_some();
        let cover = touch == Some(Touch::Cover);
        // A pairing holds the screen awake until it ends.
        let pairing =
            matches!(&self.page, Some((Page::Group(flow), _)) if flow.holds_awake(&self.mesh));
        if contact || cover || moved || pairing || self.heading_moved(face_shows) {
            self.restart(now);
        }
        if let (Rest::Awake, Some(timeout)) = (self.rest, self.peripherals.timeout.duration())
            && now.saturating_sub(self.active_since) >= timeout
        {
            self.enter(Rest::Dimmed { since: now }, now, &mut update);
        }
        update
    }

    /// Works out what the DEVICE page says of the radio, while it shows.
    fn follow_radio(&mut self, now: Micros) {
        self.radio_due = None;
        if !matches!(self.page, Some((Page::Device(_), _))) {
            return;
        }
        let heard = self.mesh.group.as_ref().map(|group| {
            group
                .members()
                .filter(|&(id, _)| id != group.own)
                .filter_map(|(_, member)| member.heard)
                .max()
        });
        self.peripherals.radio = match heard {
            _ if !self.mesh.radio => Radio::Fault,
            None => Radio::NoGroup,
            Some(None) => Radio::Unheard,
            Some(Some(at)) => {
                let elapsed = (now as i64 - at).max(0) as Micros;
                self.radio_due = Some(now + drawer::age_due(elapsed));
                Radio::Heard((elapsed / 1_000_000) as u32)
            }
        };
    }

    /// Draws the current state into `target`.
    pub fn draw<D>(&self, target: &mut D)
    where
        D: CoverageTarget<Color = Color>,
        D::Error: core::fmt::Debug,
    {
        if let (Some(startup), Some(view)) = (&self.startup, self.startup_view) {
            let context = startup::Context {
                clock: &self.peripherals.clock,
                firmware: self.peripherals.firmware,
            };
            startup::draw(view, startup, &context, &self.renderer, target)
                .expect("drawing the start-up failed");
            return;
        }
        if let Some(power_off) = &self.power_off {
            screens::clear(target).expect("clearing the panel failed");
            power_off
                .draw(&self.renderer, target)
                .expect("drawing the power-off confirmation failed");
            return;
        }
        if self.draw_cut(target) {
            return;
        }
        if self.drawer_covers()
            && let Some(list) = &self.drawer_list
        {
            screens::clear(target).expect("clearing the panel failed");
            list.draw(&self.renderer, target)
                .expect("drawing the drawer failed");
            if let Some((toast, _)) = &self.overlay {
                toast
                    .draw(&self.renderer, target)
                    .expect("drawing the toast failed");
            }
            return;
        }
        self.draw_under(target);
        if let (Some(_), Some(list)) = (&self.drawer, &self.drawer_list) {
            // The drawer's surface, part way up over what it covers.
            let height = board::LCD_HEIGHT as i32;
            let top = height - self.drawer_sheet.offset();
            let surface = embedded_graphics::primitives::Rectangle::new(
                Point::new(0, top),
                embedded_graphics::prelude::Size::new(
                    u32::from(board::LCD_WIDTH),
                    (height - top) as u32,
                ),
            );
            target
                .fill_solid(&surface, chrome::BLACK)
                .expect("clearing under the drawer failed");
            list.draw(
                &self.renderer,
                &mut chrome::Window::new(&mut *target, Point::new(0, top), surface),
            )
            .expect("drawing the drawer failed");
        }
        self.draw_overlay(target);
    }

    /// Draws the toast and the unread arc over what shows.
    fn draw_overlay<D>(&self, target: &mut D)
    where
        D: CoverageTarget<Color = Color>,
        D::Error: core::fmt::Debug,
    {
        if let Some((list, arc)) = &self.overlay {
            list.draw(&self.renderer, target)
                .expect("drawing the toast failed");
            if let Some(color) = *arc {
                let arc = drawer::UNREAD_ARC;
                crate::ui::stroke::draw_arc(
                    arc.center, arc.radius, arc.width, arc.span, color, target,
                );
            }
        }
    }

    /// Draws what the drawer and the toast lie over: the always-on face, a screen the panel
    /// opened, or the faces and the panel.
    fn draw_under<D>(&self, target: &mut D)
    where
        D: CoverageTarget<Color = Color>,
        D::Error: core::fmt::Debug,
    {
        if let (Rest::AlwaysOn, Some(view)) = (self.rest, &self.drawn_always_on) {
            always_on::draw(view, &self.renderer, target)
                .expect("drawing the always-on face failed");
            return;
        }
        if let Some((page, _)) = &self.page {
            screens::clear(target).expect("clearing the panel failed");
            match (page, &self.drawn) {
                (Page::Group(_), Some(Drawn::Group(list))) => list.draw(&self.renderer, target),
                (Page::Group(_), _) => Ok(()),
                _ => page.draw(&self.peripherals, self.page_accents, &self.renderer, target),
            }
            .expect("drawing a screen failed");
            return;
        }
        let view = self.pager.view();
        screens::render(
            screens::State {
                screen: self.screen,
                peripherals: self.peripherals,
                wipe: view.wipe.map(|wipe| (Screen::ALL[wipe.to], wipe.slab)),
                compass_accents: self.accents,
                clock_accents: self.clock_accents,
                sheet: self.sheet.offset(),
                panel_scroll: self.grid.scroll,
                panel_accents: self.panel_accents,
            },
            self.members_list.as_deref(),
            &self.renderer,
            target,
        )
        .expect("drawing a screen failed")
    }
}
