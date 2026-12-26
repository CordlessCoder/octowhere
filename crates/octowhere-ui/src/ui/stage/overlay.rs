//! What lies over the faces, the drawer and the toasts, and the member face, which is a list as
//! they are.

use embedded_graphics::{prelude::Point, primitives::Rectangle};

use super::{
    Stage, Update,
    cut::From,
    routing::{Route, mirrored},
};
use crate::chrome::{self, Color};
use crate::ui::{
    drawer::{self, Child, Drawer},
    events,
    gesture::{GestureEvent, Micros},
    group::{
        Flow,
        layout::{Backdrop, Face, List, rect},
        view::{GroupView, Name, Request},
    },
    members::{self, Caller, NoHeading, Tap},
    motion::{self, notice},
    power_off,
    rest::Rest,
    screens::{Gnss, Screen},
    second::{Effects, Page},
};

/// The top of the word over the arc while anyone calls for help, and the black behind it.
const HELP_TOP: i32 = 441;
const HELP_GROUND: Rectangle = rect(208, 437, 258, 455);

/// How long a toast shows while nothing touches the screen.
pub(super) const TOAST_FOR: Micros = 5_000_000;

/// How long a toast shows before a touch counts for it: a finger sooner was already on its way to
/// what lay there before.
const TOAST_SEEN: Micros = 333_000;

/// A toast telling of an event, and when it showed. A toast that woke the screen keeps how it
/// rested, to rest that way again when it times out untouched.
#[derive(Clone, Copy, Debug)]
pub(super) struct Toast {
    pub(super) event: events::Id,
    pub(super) since: Micros,
    pub(super) woke: Option<power_off::Prior>,
}

/// What the member face is built from besides the time, which its list's due time covers.
#[derive(PartialEq)]
pub(super) struct MembersFrom {
    pub(super) group: Option<GroupView>,
    pub(super) gnss: Gnss,
    pub(super) heading: Option<u16>,
    pub(super) without: Option<NoHeading>,
    pub(super) radio: bool,
    pub(super) removed_by: Option<Name>,
    pub(super) caller: Option<Caller>,
    pub(super) selected: Option<[u8; 8]>,
}

/// An empty list on the heap, built outside the step so its frame never holds one.
#[inline(never)]
pub(super) fn new_list() -> alloc::boxed::Box<List> {
    alloc::boxed::Box::default()
}

impl Stage {
    /// Tells the user of the event a reading made, if it made one, by ear and by a toast.
    pub(super) fn tell(&mut self, event: Option<events::Id>, now: Micros, update: &mut Update) {
        if let Some(id) = event {
            self.ring_event(id, now, update);
            self.announce(id, now, update);
        }
    }

    /// Shows event `id`: a toast over whatever shows, which wakes a resting screen.
    /// A finger already down keeps the screen as it is until it lifts, and the slide that calls
    /// for help and the page that powers off keep it until they close. Nothing shows during the
    /// start-up or the power-off, or over the drawer, whose list shows the event itself, unless a message is
    /// being written there. A member's call for help shows over the drawer too, and ends a
    /// power-off not yet confirmed.
    pub(super) fn announce(&mut self, id: events::Id, now: Micros, update: &mut Update) {
        if self.startup.is_some() {
            return;
        }
        let calls = self.events.get(id).is_some_and(|event| event.calls());
        let asked = match &self.power_off {
            Some(power_off) if power_off.confirmed().is_some() => return,
            Some(_) if !calls => {
                self.held_toast = Some(id);
                return;
            }
            Some(power_off) => Some(power_off.prior()),
            None => None,
        };
        if self.drawer.is_some() && !self.writing() && !calls {
            return;
        }
        if self.in_contact() || self.help.as_ref().is_some_and(|help| !help.called()) {
            self.held_toast = Some(id);
            return;
        }
        if asked.is_some() {
            self.power_off = None;
            self.forget_drawn();
        }
        let woke = (self.rest != Rest::Awake).then_some(power_off::Prior {
            rest: self.rest,
            level: self.shown_level,
            at: now,
        });
        // A toast already up keeps the rest it woke the screen from.
        let asked = asked.filter(|prior| prior.rest != Rest::Awake);
        let woke = self.toast.and_then(|toast| toast.woke).or(asked).or(woke);
        // Over whatever the screen rested on, without the entry a wake by the user runs.
        self.enter(Rest::Awake, now, update);
        self.toast = Some(Toast {
            event: id,
            since: now,
            woke,
        });
        // The page the call came over stays long enough to answer from.
        if let Some(help) = &mut self.help {
            help.touched(now);
        }
    }

    /// Shows a toast held for a finger once it lifts, and ends one that has shown long enough,
    /// resting the screen again as it was. A touch beside it ends it, keeping the screen awake,
    /// and so does a drag that starts on it. A touch that comes as it does was meant for what
    /// lay there before, so it neither ends nor opens it.
    pub(super) fn step_toast(&mut self, event: &GestureEvent, now: Micros, update: &mut Update) {
        if !self.in_contact()
            && let Some(id) = self.held_toast.take()
        {
            self.announce(id, now, update);
        }
        // A call for help shows until it is touched, whatever came over it or rested the screen.
        if self.toast.is_none()
            && !self.in_contact()
            && let Some(id) = self.events.unseen_call()
        {
            self.announce(id, now, update);
        }
        if let GestureEvent::Down(point) = event {
            self.on_toast = false;
            let Some(toast) = self.toast else {
                return;
            };
            if now < toast.since.max(self.entry_from) + TOAST_SEEN {
                return;
            }
            self.on_toast = self.toast_area().contains(*point);
            // The next key would end it unread.
            if !self.on_toast && !self.typing() {
                self.end_toast();
            }
            return;
        }
        if self.on_toast && matches!(event, GestureEvent::DragStart(_)) {
            self.end_toast();
        }
        let Some(toast) = self.toast else {
            return;
        };
        let touched = self.on_toast && self.in_contact();
        if now >= toast.since + TOAST_FOR && !self.stays(&toast) && !touched {
            self.toast = None;
            if toast.woke.is_none() {
                self.toast_left = Some((toast.event, now));
            }
            if let Some(prior) = toast.woke {
                self.rest_again(prior, now, update);
                self.step_always_on(now);
            }
        }
    }

    /// Ends the toast by a touch, which a call for help it told of counts as seen by.
    fn end_toast(&mut self) {
        if let Some(toast) = self.toast.take()
            && self.stays(&toast)
        {
            self.events.read(toast.event);
        }
    }

    /// Keeps a toast that shows for when what opens over it has closed. A call for help is told
    /// of again by itself.
    pub(super) fn hold_toast(&mut self) {
        if let Some(toast) = self.toast.take() {
            self.held_toast = Some(toast.event);
        }
        self.on_toast = false;
    }

    /// Draws the step of a toast going that shows at `now`, if one has timed out and is not a
    /// fault's. A touch or another toast ends it.
    fn toast_leaves(&mut self, list: &mut List, now: Micros) -> bool {
        let left = self.toast_left.take().filter(|_| !self.in_contact());
        let Some((id, since)) = left else {
            return false;
        };
        let (Some(event), Some(step)) = (
            self.events.get(id),
            notice::leaves(motion::steps(since, now)),
        ) else {
            return false;
        };
        let color = drawer::toast_color(&event, &self.drawer_context(now));
        if color == chrome::RED {
            return false;
        }
        notice::arrive(list, self.toast_area(), color, step);
        self.toast_left = left;
        true
    }

    /// Whether `toast` shows until it is touched: a call for help does.
    pub(super) fn stays(&self, toast: &Toast) -> bool {
        self.events
            .get(toast.event)
            .is_some_and(|event| event.calls())
    }

    /// Whether the toast is the compact one, clear of what a hand is busy with: the keys, the
    /// drawer's rows, or this device's own call for help.
    fn compact(&self) -> bool {
        self.typing() || self.drawer.is_some() || self.help.is_some()
    }

    /// Where the toast shows: lower on the faces, or compact at the top.
    pub(super) fn toast_area(&self) -> embedded_graphics::primitives::Rectangle {
        if self.compact() {
            drawer::TOAST_COMPACT
        } else {
            drawer::TOAST
        }
    }

    pub(super) fn typing(&self) -> bool {
        self.writing() || matches!(&self.page, Some((Page::Group(flow), _)) if flow.typing())
    }

    /// Whether the drawer is where a message is chosen, typed or reviewed.
    fn writing(&self) -> bool {
        self.drawer.as_ref().is_some_and(Drawer::writing)
    }

    /// Opens the drawer at the toast's event when a tap lands on the toast.
    pub(super) fn toast_tapped(&mut self, event: &GestureEvent, now: Micros) -> bool {
        let (Some(toast), GestureEvent::Tap(point)) = (self.toast, event) else {
            return false;
        };
        if !self.on_toast || !self.toast_area().contains(*point) {
            return false;
        }
        self.toast = None;
        self.events.read(toast.event);
        let compact = self.compact();
        let mut drawer = Drawer::at_event(toast.event, &self.events);
        let draft = match &mut self.drawer {
            Some(open) => open.take_draft(),
            None => self.kept_draft.take(),
        };
        drawer.keep_draft(draft);
        self.drawer = Some(drawer);
        let color = self
            .events
            .get(toast.event)
            .map(|event| drawer::toast_color(&event, &self.drawer_context(now)));
        match color {
            Some(color) if color != chrome::RED => {
                self.drawer_sheet.set(true);
                self.open_from_notice(toast.event, color, compact, now);
            }
            _ => self.drawer_sheet.go(true, now),
        }
        true
    }

    /// Sends a gesture to the drawer, or to its travel while a drag moves it.
    pub(super) fn route_drawer(
        &mut self,
        event: &GestureEvent,
        now: Micros,
        effects: &mut Effects,
    ) {
        if self.route == Some(Route::Drawer) {
            match *event {
                GestureEvent::DragMove(drag) => self.drawer_sheet.drag(&mirrored(&drag)),
                GestureEvent::DragEnd(drag) => {
                    self.route = None;
                    self.drawer_sheet.release(&mirrored(&drag), now);
                }
                _ => {}
            }
            return;
        }
        if !self.drawer_sheet.is_open() {
            if matches!(event, GestureEvent::Down(_)) {
                self.drawer_sheet.finish();
            }
            return;
        }
        let Some(drawer) = &mut self.drawer else {
            return;
        };
        let mail = drawer::Mail {
            messages: self.messages.as_deref(),
            group: self.mesh.group.as_ref(),
            radio: self.mesh.radio,
            font: &self.renderer,
        };
        let before = drawer.child();
        let exit = drawer.handle(event, &mut self.events, &mail, now);
        if let GestureEvent::Tap(point) = *event {
            let after = drawer.child();
            let row = before
                .filter(|_| after.is_none())
                .and_then(|child| drawer.row_of(child, &self.events, &mail));
            if after.map_or(0, Child::level) > before.map_or(0, Child::level) {
                let color = match after {
                    Some(Child::Event(id)) => self
                        .events
                        .get(id)
                        .map(|event| drawer::toast_color(&event, &self.drawer_context(now))),
                    _ => None,
                };
                let color = color.unwrap_or(chrome::VIOLET);
                // A fault shows at once.
                if color != chrome::RED {
                    self.flood_tap(point, color, now);
                }
            } else if let Some(row) = row {
                self.back_to_row(row, now);
            }
        }
        match exit {
            drawer::Exit::Stay => {}
            drawer::Exit::Close => self.drawer_sheet.go(false, now),
            drawer::Exit::Pull => {
                if let GestureEvent::DragStart(drag) = event {
                    self.route = Some(Route::Drawer);
                    self.drawer_sheet.grab(&mirrored(drag));
                }
            }
            drawer::Exit::Find(device) => {
                self.leave_page(effects);
                self.sheet.set(false);
                self.find(device);
                self.drawer_sheet.go(false, now);
            }
            drawer::Exit::Members => self.open_group(Flow::members(), now, effects),
            drawer::Exit::Leave => self.open_group(Flow::leave(), now, effects),
            drawer::Exit::Send { to, text } => effects.mesh = Some(Request::Send { to, text }),
            drawer::Exit::Keep { key } => effects.mesh = Some(Request::Keep { key }),
        }
    }

    /// Shuts the drawer at once.
    pub(super) fn close_drawer(&mut self) {
        if let Some(mut drawer) = self.drawer.take() {
            self.kept_draft = drawer.take_draft();
            self.drawer_list = None;
            self.drawer_sheet.set(false);
            self.changed.make_full();
        }
    }

    pub(super) fn drawer_context(&self, now: Micros) -> drawer::Context<'_> {
        drawer::Context {
            events: &self.events,
            gnss: &self.peripherals.gnss,
            mesh: &self.mesh,
            messages: self.messages.as_deref(),
            now,
            font: &self.renderer,
        }
    }

    /// Builds what the drawer shows this step, while it shows or moves, and returns what it
    /// showed the step before.
    pub(super) fn build_drawer(&mut self, now: Micros) -> Option<alloc::boxed::Box<List>> {
        let Some(drawer) = &self.drawer else {
            self.drawer_next = None;
            return self.drawer_list.take();
        };
        // The root a slab brings, on its own list while it does.
        self.drawer_next = drawer.crossing().map(|(root, _)| {
            let mut list = new_list();
            drawer.view_root(root, &mut list, &self.drawer_context(now));
            list
        });
        let mut list = self.drawer_spare.take().unwrap_or_else(new_list);
        list.clear();
        drawer.view(&mut list, &self.drawer_context(now));
        self.drawer_list.replace(list)
    }

    /// Builds the member face this step, while it shows on the faces, and returns what it drew
    /// the step before.
    pub(super) fn build_members(&mut self, now: Micros) -> Option<alloc::boxed::Box<List>> {
        let shows = self.page.is_none()
            && !self.sheet.is_open()
            && !self.drawer_covers()
            && (self.screen == Screen::Members || self.wipes_to(Screen::Members));
        self.true_heading = members::hold(
            self.true_heading,
            members::true_heading(&self.peripherals.compass, self.declination),
        );
        self.members_kept = false;
        if !shows {
            return self.members_list.take();
        }
        if self.members_unchanged(now) {
            self.members_kept = true;
            #[cfg(debug_assertions)]
            self.check_kept_members(now);
            return None;
        }
        let mut list = self.members_spare.take().unwrap_or_else(new_list);
        self.member = members::build(&self.members_context(now), &self.renderer, &mut list);
        let without = self.without_heading();
        let removed_by = self.mesh.removals.removed_by.map(|(_, name, _)| name);
        let caller = self.caller.clone();
        // The member the build chose draws the same face as the one it was asked for.
        match &mut self.members_from {
            Some(from) => {
                from.group = self.mesh.group;
                from.gnss = self.peripherals.gnss;
                from.heading = self.true_heading;
                from.without = without;
                from.radio = self.mesh.radio;
                from.removed_by = removed_by;
                from.caller.clone_from(&caller);
                from.selected = self.member;
            }
            None => {
                self.members_from = Some(alloc::boxed::Box::new(MembersFrom {
                    group: self.mesh.group,
                    gnss: self.peripherals.gnss,
                    heading: self.true_heading,
                    without,
                    radio: self.mesh.radio,
                    removed_by,
                    caller,
                    selected: self.member,
                }));
            }
        }
        self.members_list.replace(list)
    }

    /// Whether the member face would be built as it was last time: from the same group, fix,
    /// heading and selection, before any age it shows moves on.
    pub(super) fn members_unchanged(&self, now: Micros) -> bool {
        let (Some(list), Some(from)) = (&self.members_list, &self.members_from) else {
            return false;
        };
        list.due().is_none_or(|due| now < due)
            && from.group == self.mesh.group
            && from.gnss == self.peripherals.gnss
            && from.heading == self.true_heading
            && from.without == self.without_heading()
            && from.radio == self.mesh.radio
            && from.removed_by == self.mesh.removals.removed_by.map(|(_, name, _)| name)
            && from.caller == self.caller
            && from.selected == self.member
    }

    /// Builds the member face it kept again, and checks it came out the same. The one kept may
    /// be due sooner: news dated after the step it was built in counted as of that step.
    #[cfg(debug_assertions)]
    pub(super) fn check_kept_members(&mut self, now: Micros) {
        let mut list = self.members_spare.take().unwrap_or_else(new_list);
        let member = members::build(&self.members_context(now), &self.renderer, &mut list);
        if let Some(due) = self.members_list.as_ref().and_then(|kept| kept.due()) {
            list.changes_at(due);
        }
        debug_assert!(
            self.members_list.as_deref() == Some(&*list) && member == self.member,
            "the member face changed while what it is built from did not"
        );
        self.members_spare = Some(list);
    }

    /// Puts the member face up with the member with `device` selected.
    pub(super) fn find(&mut self, device: [u8; 8]) {
        self.face(Screen::Members);
        self.member = Some(device);
    }

    /// Why the member face has no heading, while it has none.
    fn without_heading(&self) -> Option<NoHeading> {
        members::no_heading(
            &self.peripherals.compass,
            self.declination,
            &self.peripherals.gnss,
        )
    }

    pub(super) fn members_context(&self, now: Micros) -> members::Context<'_> {
        members::Context {
            group: self.mesh.group.as_ref(),
            gnss: &self.peripherals.gnss,
            heading: self.true_heading,
            without: self.without_heading(),
            radio: self.mesh.radio,
            removed_by: self.mesh.removals.removed_by.map(|(_, name, _)| name),
            caller: self.caller.as_ref(),
            selected: self.member,
            now,
        }
    }

    /// Takes a tap on the member face: the next member, or the screen that lists them.
    pub(super) fn tap_members(&mut self, point: Point, now: Micros) {
        match members::tap(&self.members_context(now), point) {
            Some(Tap::Select(device)) => self.member = Some(device),
            Some(Tap::Help) => {
                let prior = power_off::Prior {
                    rest: self.rest,
                    level: self.shown_level,
                    at: now,
                };
                self.open_help(prior, now, now);
            }
            Some(Tap::Members) => {
                self.sheet.set(true);
                self.open_page(
                    Page::Group(Flow::all_members()),
                    From::Button(members::button(&self.members_context(now), point)),
                    now,
                );
            }
            Some(Tap::Group) => {
                self.sheet.set(true);
                self.open_page(
                    Page::Group(Flow::group()),
                    From::Button(members::button(&self.members_context(now), point)),
                    now,
                );
            }
            None => {}
        }
    }

    /// The colour of the arc along the bottom, while there is one: orange while anyone calls for
    /// help or a removal waits for the user's decision, white while anything is unread.
    pub(super) fn arc(&self) -> Option<Color> {
        if self.startup.is_some()
            || self.power_off.is_some()
            || self.help.is_some()
            || self.drawer_covers()
        {
            return None;
        }
        if self.caller.is_some() {
            return Some(chrome::ORANGE);
        }
        if self
            .events
            .undecided(self.mesh.group.as_ref().map(|group| group.own))
        {
            return Some(chrome::ORANGE);
        }
        let unread = self.events.unread() > 0
            || self
                .messages
                .as_deref()
                .is_some_and(|messages| messages.unread() > 0);
        unread.then_some(chrome::WHITE)
    }

    /// Works out what lies over the screen this step, the toast and the unread arc, and damages
    /// where that changed.
    pub(super) fn track_overlay(&mut self, now: Micros) {
        let covered = self.startup.is_some()
            || self.power_off.is_some()
            || self.help.as_ref().is_some_and(|help| !help.called())
            || (self.drawer_covers()
                && !self.writing()
                && !self.toast.is_some_and(|toast| self.stays(&toast)));
        let (before, arc_before) = match self.overlay.take() {
            Some((list, arc)) => (Some(list), arc),
            None => (None, None),
        };
        let mut list = self.overlay_spare.take().unwrap_or_else(new_list);
        list.clear();
        list.set_backdrop(Backdrop::None);
        let arc = self.arc();
        if !covered
            && let Some(toast) = self.toast
            && let Some(event) = self.events.get(toast.event)
        {
            let context = self.drawer_context(now);
            drawer::toast(&mut list, &event, &context, self.compact());
            let color = drawer::toast_color(&event, &context);
            // The panel may still be waking. A fault shows at once.
            let step = motion::steps(toast.since.max(self.entry_from), now);
            if step < notice::ARRIVED && color != chrome::RED {
                notice::arrive(&mut list, self.toast_area(), color, step);
                self.fading = true;
            }
        } else if let Some((event, true)) = self.opening(now)
            && let Some(event) = self.events.get(event)
        {
            drawer::toast(&mut list, &event, &self.drawer_context(now), false);
            list.knock_out(chrome::WHITE);
        } else if !covered && self.toast_leaves(&mut list, now) {
            self.fading = true;
        }
        // The arc's orange alone would not say why.
        let named = self.caller.is_some() && arc.is_some() && self.rest != Rest::Off;
        // The member face says it at its top, clear of the marks on its rim.
        let face = self.faces_show() && self.screen != Screen::Members;
        if named && (self.rest == Rest::AlwaysOn || face) {
            list.fill(HELP_GROUND, chrome::BLACK);
            list.text(drawer::parts::centred(
                "HELP",
                drawer::parts::CENTRE,
                HELP_TOP,
                Face::Heavy,
                14,
                chrome::ORANGE,
            ));
        }
        if arc_before != arc {
            self.changed.add(crate::ui::stroke::arc_bounds(
                drawer::UNREAD_ARC.center,
                drawer::UNREAD_ARC.radius,
                drawer::UNREAD_ARC.width,
                drawer::UNREAD_ARC.span,
            ));
        }
        // A toast that comes, goes or changes uncovers whatever lies under it.
        match &before {
            Some(before) => list.damage(before, &self.renderer, &mut self.changed),
            None if list.items().is_empty() => {}
            None => self.changed.make_full(),
        }
        self.overlay = Some((list, arc));
        self.overlay_spare = before;
    }
}
