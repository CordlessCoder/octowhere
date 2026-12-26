//! The drawer an upward drag on a face opens, from the 2026-10-04 hand-off: Events and Messages,
//! two roots side by side, and the screens each opens. Each root keeps its place in its list,
//! and the drawer returns to the face it opened over when it closes. It builds a [`List`] from
//! its state and the events each step; the stage draws it.

pub mod messages;
pub mod parts;
pub mod removals;
mod rows;
mod scroll;

pub use messages::{Coverage, Mail};
pub use rows::{TOAST, TOAST_COMPACT, age, age_due, aged, toast, toast_color};

use embedded_graphics::{
    prelude::{Point, Size},
    primitives::Rectangle,
};
use heapless::Vec;

use self::{
    parts::{FOOTER, FOOTER_HIGH, PAIR, TOP_HIT},
    scroll::{Row, Scroll},
};
use super::{
    backdrop::{Backdrop, Pattern},
    control::{self, Control, Controls},
    events::{self, Event, Events, Id, Kind},
    gesture::{Drag, GestureEvent, Micros},
    group::{
        keyboard::{Keyboard, Outcome},
        layout::{Arc, Face, List, format, rect},
        view::{MeshView, MessagesView, RemovalStage, RemovalView, Text, Thread},
    },
    motion::wipe::Slab,
    pager::Pager,
    screens::Gnss,
    slide::Slide,
};
use crate::{
    board,
    chrome::{self, Color, FontdueRenderer},
};

const WIDTH: i32 = board::LCD_WIDTH as i32;
/// Where the drawer's lists show their rows, but a conversation's whose member has gone.
const VIEWPORT: Rectangle = rect(0, 122, WIDTH, 409);
const VIEWPORT_HEIGHT: i32 = 287;
/// The management page's two choices.
const MARK_ALL_READ: Rectangle = rect(82, 135, 384, 229);
const CLEAR_READ: Rectangle = rect(82, 255, 384, 349);
/// How long an unread message's row must show whole for it to count as read.
const READ_AFTER: Micros = 1_000_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Root {
    Events,
    Messages,
}

impl Root {
    /// Both, from the left.
    const ALL: [Self; 2] = [Self::Events, Self::Messages];

    /// The roots at rest on this one.
    fn shown(self) -> Pager {
        let page = Self::ALL.iter().position(|&root| root == self);
        Pager::row(page.unwrap_or(0), Self::ALL.len(), WIDTH)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Child {
    /// An event's detail, by its id, which may go away while it shows.
    Event(Id),
    /// MARK ALL READ and CLEAR READ HISTORY.
    Manage,
    /// One conversation.
    Thread(Thread),
    /// SEND TO: the group or one member.
    Recipients,
    /// The ready messages to a recipient, or a message to type.
    Phrases(Thread),
    /// The draft, on the keyboard.
    Draft,
    /// The draft, read through before it is sent.
    Review,
    /// A removal's request in full, by its event.
    Details(Id),
    /// Declining a removal.
    Decline(Declining),
    /// Two removals that compete, by their events, the winner first, and the one selected.
    Rivals { ids: [Id; 2], selected: usize },
}

impl Child {
    /// How far in it is: a tap that leads from one child to another of a higher level goes on, and
    /// any other goes back. A root's is 0.
    #[must_use]
    pub fn level(self) -> u8 {
        match self {
            Self::Manage | Self::Thread(_) | Self::Recipients | Self::Rivals { .. } => 1,
            Self::Event(_) | Self::Phrases(_) => 2,
            Self::Details(_) | Self::Decline(_) | Self::Draft => 3,
            Self::Review => 4,
        }
    }
}

/// Declining a removal, by its event: the slide, and whether the removal had switched when the
/// confirmation was last shown, which sets what it says declining costs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Declining {
    pub id: Id,
    slide: Slide,
    switched: bool,
}

impl Declining {
    fn new(id: Id, removal: &RemovalView) -> Self {
        Self {
            id,
            slide: Slide::default(),
            switched: switched(removal),
        }
    }

    /// Follows `removal` as it is now. One that switched under the confirmation costs more to
    /// decline, so the slide starts again with that said.
    fn follow(&mut self, removal: &RemovalView) {
        if self.switched != switched(removal) {
            *self = Self::new(self.id, removal);
        }
    }
}

/// A message being written, and to whom. It outlives the drawer, until it is sent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Draft {
    pub to: Thread,
    pub keyboard: Keyboard,
    /// The newest message here when it was begun, past which a newer one may change it.
    since: u32,
}

/// What a tap on one of the drawer's buttons does.
#[derive(Clone, Copy)]
enum Act {
    /// Back to the root.
    Root,
    Show(Child),
    Out(Exit),
    /// Writes to a conversation.
    Write(Thread),
    /// Drops the ready message under review, for the others.
    Unpick,
    /// Sends the message under review, from the button here.
    Send(Rectangle),
    MarkAllRead,
    ClearRead,
    Dismiss(Id),
}

/// What a gesture asks of the stage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Exit {
    Stay,
    Close,
    /// A downward pull that began at the top of a root's list: the stage takes the drag on, to
    /// close the drawer with it.
    Pull,
    /// A message's sender: the member with this device, on the member face.
    Find([u8; 8]),
    /// VIEW GROUP: the group's members, over the faces.
    Members,
    /// SEND: the draft goes to the mesh, once.
    Send {
        to: Thread,
        text: Text,
        /// Where SEND is.
        from: Rectangle,
    },
    /// A decline confirmed: of the removal with this new key.
    Keep {
        key: [u8; 8],
    },
    /// LEAVE GROUP: the group's own confirmation of leaving.
    Leave,
}

/// What a drag in progress moves.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Grab {
    None,
    /// The slab between the roots.
    Roots,
    /// A root's list, from its offset then.
    Scroll(i32),
    Ignore,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drawer {
    /// Which root shows, Events and then Messages, and the slab between them.
    roots: Pager,
    scroll: [Scroll; 2],
    child: Option<Child>,
    child_scroll: Scroll,
    /// A conversation just opened, to scroll to its oldest unread message.
    seeks_unread: bool,
    grab: Grab,
    draft: Option<Draft>,
    /// What REVIEW took from the draft, to send.
    reviewing: Option<Text>,
    /// REVIEW shows a ready message, so going back from it leads to them.
    phrase: bool,
    /// The unread rows, and lines of rows too tall to show whole, that show whole, and since
    /// when.
    reading: Vec<(messages::Showing, Micros), { messages::SHOWING }>,
}

/// What the drawer's screens show.
pub struct Context<'a> {
    pub events: &'a Events,
    pub gnss: &'a Gnss,
    pub mesh: &'a MeshView,
    pub messages: Option<&'a MessagesView>,
    pub now: Micros,
    pub font: &'a FontdueRenderer<'static, Color>,
}

impl Context<'_> {
    /// This device's id in its group.
    #[must_use]
    pub fn own(&self) -> u8 {
        self.mesh.group.as_ref().map_or(0, |group| group.own)
    }

    #[must_use]
    pub fn show(&self) -> removals::Show<'_> {
        removals::Show {
            own: self.own(),
            now: self.now,
            font: self.font,
        }
    }

    #[must_use]
    pub fn mail(&self) -> Mail<'_> {
        Mail {
            messages: self.messages,
            group: self.mesh.group.as_ref(),
            radio: self.mesh.radio,
            font: self.font,
        }
    }
}

/// The events in their rows.
fn event_rows(events: &Events) -> impl Iterator<Item = Row<Event>> {
    scroll::rows(events.ordered(), rows::height)
}

impl Default for Drawer {
    fn default() -> Self {
        Self::new()
    }
}

impl Drawer {
    /// Open on Events, at the top of its list.
    #[must_use]
    pub fn new() -> Self {
        Self {
            roots: Root::Events.shown(),
            scroll: [Scroll::default(); 2],
            child: None,
            child_scroll: Scroll::default(),
            seeks_unread: false,
            grab: Grab::None,
            draft: None,
            reviewing: None,
            phrase: false,
            reading: Vec::new(),
        }
    }

    /// Open on what an event shows, as tapping its toast does: its detail, for messages their
    /// conversation, on the Messages root, and for one of two competing removals both.
    #[must_use]
    pub fn at_event(id: Id, events: &Events) -> Self {
        match events.get(id).map(|event| event.kind) {
            Some(Kind::Messages { thread, .. } | Kind::Delivery { thread, .. }) => {
                Self::at_thread(thread)
            }
            _ => Self {
                child: Some(match events.rivals_of(id) {
                    Some((ids, selected)) => Child::Rivals { ids, selected },
                    None => Child::Event(id),
                }),
                ..Self::new()
            },
        }
    }

    /// Open on a conversation, over the Messages root.
    #[must_use]
    fn at_thread(thread: Thread) -> Self {
        Self {
            roots: Root::Messages.shown(),
            child: Some(Child::Thread(thread)),
            seeks_unread: true,
            ..Self::new()
        }
    }

    /// Takes up a draft kept from before the drawer last closed.
    pub fn keep_draft(&mut self, draft: Option<Draft>) {
        self.draft = draft;
    }

    /// The draft, to keep while the drawer is closed.
    pub fn take_draft(&mut self) -> Option<Draft> {
        self.draft.take()
    }

    /// The root that shows, or that a slab is leaving.
    #[must_use]
    pub fn root(&self) -> Root {
        Root::ALL[self.roots.page()]
    }

    /// The root a slab is bringing, and the slab.
    #[must_use]
    pub fn crossing(&self) -> Option<(Root, Slab)> {
        let wipe = self.roots.view().wipe?;
        Some((Root::ALL[wipe.to], wipe.slab))
    }

    #[must_use]
    pub fn child(&self) -> Option<Child> {
        self.child
    }

    /// Whether a message is being chosen, typed or reviewed.
    #[must_use]
    pub fn writing(&self) -> bool {
        matches!(
            self.child,
            Some(Child::Phrases(_) | Child::Draft | Child::Review)
        )
    }

    #[must_use]
    pub fn is_moving(&self) -> bool {
        self.roots.is_moving()
    }

    /// Acts on a gesture, and returns what the stage should do.
    pub fn handle(
        &mut self,
        event: &GestureEvent,
        events: &mut Events,
        mail: &Mail,
        now: Micros,
    ) -> Exit {
        let exit = match self.child {
            Some(Child::Draft) => return self.handle_draft(event, events, mail),
            Some(Child::Decline(declining)) => {
                self.handle_decline(declining, event, events, mail, now)
            }
            Some(child) => {
                self.scroll_child(child, event, mail);
                None
            }
            None => self.drag_root(event, events, mail, now),
        };
        if let Some(exit) = exit {
            return exit;
        }
        let GestureEvent::Tap(point) = *event else {
            return Exit::Stay;
        };
        match control::hit(self.controls(events, mail, now), point) {
            Some(act) => self.act(act, events),
            None => self.tap_row(point, events, mail),
        }
    }

    /// Follows a drag over a root, and returns what the stage should do, if it takes the drag on.
    fn drag_root(
        &mut self,
        event: &GestureEvent,
        events: &Events,
        mail: &Mail,
        now: Micros,
    ) -> Option<Exit> {
        let root = self.roots.page();
        match *event {
            GestureEvent::Down(_) => self.roots.handle(event, now),
            GestureEvent::DragStart(drag) => {
                let offset = drag.offset();
                self.grab = if offset.x.abs() > offset.y.abs() {
                    self.roots.handle(event, now);
                    Grab::Roots
                } else if offset.y > 0 && self.scroll[root].offset == 0 {
                    self.grab = Grab::Ignore;
                    return Some(Exit::Pull);
                } else if VIEWPORT.contains(drag.start) {
                    Grab::Scroll(self.scroll[root].offset)
                } else {
                    Grab::Ignore
                };
                self.follow(&drag, events, mail);
            }
            GestureEvent::DragMove(drag) => {
                if self.grab == Grab::Roots {
                    self.roots.handle(event, now);
                }
                self.follow(&drag, events, mail);
            }
            GestureEvent::DragEnd(drag) => {
                if self.grab == Grab::Roots {
                    self.roots.handle(event, now);
                }
                self.follow(&drag, events, mail);
                self.grab = Grab::None;
            }
            GestureEvent::Tap(_) | GestureEvent::None => {}
        }
        None
    }

    /// Opens or selects the row a tap at `point` falls on.
    fn tap_row(&mut self, point: Point, events: &mut Events, mail: &Mail) -> Exit {
        let offset = self.child_scroll.offset;
        match self.child {
            None if self.root() == Root::Events => {
                if let Some(event) =
                    scroll::at(event_rows(events), VIEWPORT, self.scroll[0].offset, point)
                {
                    events.read(event.id);
                    self.open(&Self::at_event(event.id, events));
                }
            }
            None => {
                let rows = messages::inbox_rows(mail);
                if let Some(row) = scroll::at(rows, VIEWPORT, self.scroll[1].offset, point) {
                    self.open_child(Child::Thread(row.thread));
                }
            }
            Some(Child::Rivals { ids, .. }) => {
                if let Some(selected) = removals::rival_at(point.y) {
                    self.child = Some(Child::Rivals { ids, selected });
                }
            }
            Some(Child::Thread(thread)) => {
                if let Some(device) = messages::sender_at(point, thread, offset, mail) {
                    return Exit::Find(device);
                }
            }
            Some(Child::Phrases(to)) => {
                if let Some(phrase) = scroll::at(messages::phrase_rows(), VIEWPORT, offset, point) {
                    let text = phrase.and_then(|phrase| Text::new(phrase.as_bytes()));
                    self.begin(to, text, mail);
                }
            }
            Some(Child::Recipients) => {
                if let Some(to) = scroll::at(messages::picker_rows(mail), VIEWPORT, offset, point) {
                    self.write(to);
                }
            }
            Some(_) => {}
        }
        Exit::Stay
    }

    /// The buttons of what shows.
    fn controls(&self, events: &Events, mail: &Mail, now: Micros) -> Controls<Act> {
        let Some(child) = self.child else {
            return root_controls(self.root(), mail);
        };
        let up = match child {
            Child::Review if self.phrase => Act::Unpick,
            Child::Review => Act::Show(Child::Draft),
            Child::Phrases(to) => after_writing(to, mail),
            Child::Details(id) | Child::Decline(Declining { id, .. }) => {
                Act::Show(Child::Event(id))
            }
            _ => Act::Root,
        };
        let back = parts::back(up);
        let footer = |label, act| parts::button(label, FOOTER, act);
        match child {
            Child::Event(id) => events
                .get(id)
                .map_or_else(Controls::new, |event| event_controls(&event, mail, now)),
            Child::Manage => [
                back,
                choice(
                    "MARK ALL READ\nEvents only. Messages stay unread.",
                    MARK_ALL_READ,
                    Act::MarkAllRead,
                )
                .when(events.can_mark_all_read()),
                choice(
                    "CLEAR READ HISTORY\nKeep active faults and unread events.",
                    CLEAR_READ,
                    Act::ClearRead,
                )
                .when(events.can_clear_read()),
                footer("BACK TO EVENTS", up),
            ]
            .into(),
            Child::Thread(thread) => [
                back,
                parts::action("WRITE", FOOTER, Act::Write(thread)).when(mail.writable(thread)),
            ]
            .into(),
            Child::Recipients | Child::Phrases(_) => [back, footer("BACK", up)].into(),
            Child::Review => [
                back,
                parts::button("EDIT", PAIR[0], Act::Show(Child::Draft)),
                parts::action("SEND", PAIR[1], Act::Send(PAIR[1])).when(
                    self.draft
                        .as_ref()
                        .is_some_and(|draft| mail.writable(draft.to)),
                ),
            ]
            .into(),
            Child::Details(_) => [back].into(),
            Child::Decline(_) => [back, footer("CANCEL", up)].into(),
            Child::Rivals { ids, selected } => {
                let selected = Act::Show(Child::Event(ids[selected]));
                [back, footer("VIEW REQUEST", selected)].into()
            }
            // The keyboard has its own.
            Child::Draft => Controls::new(),
        }
    }

    fn act(&mut self, act: Act, events: &mut Events) -> Exit {
        match act {
            Act::Root => self.child = None,
            Act::Show(child) => self.open_child(child),
            Act::Out(exit) => return exit,
            Act::Write(to) => self.write(to),
            Act::Unpick => {
                if let Some(draft) = self.draft.take() {
                    self.open_child(Child::Phrases(draft.to));
                }
            }
            Act::Send(from) => {
                if let (Some(text), Some(draft)) = (self.reviewing.take(), self.draft.take()) {
                    // Sent once: the draft and the review go with it.
                    let to = draft.to;
                    self.open_child(Child::Thread(to));
                    // It shows at the top.
                    self.seeks_unread = false;
                    return Exit::Send { to, text, from };
                }
            }
            Act::MarkAllRead => {
                events.mark_all_read();
                self.child = None;
            }
            Act::ClearRead => {
                events.clear_read();
                self.child = None;
            }
            Act::Dismiss(id) => {
                if events.dismiss(id) {
                    self.child = None;
                }
            }
        }
        Exit::Stay
    }

    fn follow(&mut self, drag: &Drag, events: &Events, mail: &Mail) {
        let root = self.roots.page();
        if let Grab::Scroll(from) = self.grab {
            let content = if root == 0 {
                scroll::height(event_rows(events))
            } else {
                scroll::height(messages::inbox_rows(mail))
            };
            self.scroll[root].follow(drag, from, (content - VIEWPORT_HEIGHT).max(0));
        }
    }

    /// Shows `child`, at the top of its list.
    fn open_child(&mut self, child: Child) {
        self.child = Some(child);
        self.child_scroll = Scroll::default();
        self.seeks_unread = matches!(child, Child::Thread(_));
        self.reading.clear();
    }

    /// Shows what `drawer`, a drawer opened at an event, shows.
    fn open(&mut self, drawer: &Self) {
        self.roots = drawer.roots;
        if let Some(child) = drawer.child {
            self.open_child(child);
        }
    }

    /// Shows the Messages root with a message to write to `to` over it.
    pub fn write_to(&mut self, to: Thread) {
        self.roots = Root::Messages.shown();
        self.write(to);
    }

    /// Writes to `to`: on with the draft kept, if it goes there and says anything, or else from
    /// the ready messages.
    fn write(&mut self, to: Thread) {
        let kept = self
            .draft
            .as_ref()
            .is_some_and(|draft| draft.to == to && !draft.keyboard.is_empty());
        self.open_child(if kept {
            Child::Draft
        } else {
            Child::Phrases(to)
        });
    }

    /// Begins a message to `to` with `text`: nothing, to type it, or a ready one, to review.
    fn begin(&mut self, to: Thread, text: Option<Text>, mail: &Mail) {
        self.draft = Some(Draft {
            to,
            keyboard: text.map_or_else(Keyboard::message, |text| Keyboard::editing(&text)),
            since: messages::newest_received(to, mail),
        });
        self.reviewing = text;
        self.phrase = text.is_some();
        self.open_child(if text.is_some() {
            Child::Review
        } else {
            Child::Draft
        });
    }

    /// Where the row that `child` opened from shows whole in its root's list, if it does.
    #[must_use]
    pub fn row_of(&self, child: Child, events: &Events, mail: &Mail) -> Option<Rectangle> {
        let (top, height) = match (child, self.root()) {
            (Child::Event(id), Root::Events) => event_rows(events)
                .find(|(event, ..)| event.id == id)
                .map(|(_, top, height)| (top - self.scroll[0].offset, height)),
            (Child::Thread(thread), Root::Messages) => messages::inbox_rows(mail)
                .find(|(row, ..)| row.thread == thread)
                .map(|(_, top, height)| (top - self.scroll[1].offset, height)),
            _ => None,
        }?;
        let row = Rectangle::new(
            VIEWPORT.top_left + Point::new(0, top),
            Size::new(VIEWPORT.size.width, height as u32),
        );
        (row.intersection(&VIEWPORT) == row).then_some(row)
    }

    /// How far `child`'s list scrolls at most, for one that scrolls.
    fn most(&self, child: Child, mail: &Mail) -> Option<i32> {
        let (content, height) = match child {
            Child::Thread(thread) => (
                scroll::height(messages::thread_rows(thread, mail)),
                messages::viewport(thread, mail).size.height as i32,
            ),
            Child::Recipients => (scroll::height(messages::picker_rows(mail)), VIEWPORT_HEIGHT),
            Child::Phrases(_) => (scroll::height(messages::phrase_rows()), VIEWPORT_HEIGHT),
            Child::Review => (messages::review_scroll(self.reviewing?.as_str(), mail), 0),
            _ => return None,
        };
        Some((content - height).max(0))
    }

    /// Follows a drag up and down `child`'s list.
    fn scroll_child(&mut self, child: Child, event: &GestureEvent, mail: &Mail) {
        if let Some(most) = self.most(child, mail) {
            match *event {
                GestureEvent::DragStart(drag) => {
                    self.grab = if drag.offset().y.abs() >= drag.offset().x.abs() {
                        Grab::Scroll(self.child_scroll.offset)
                    } else {
                        Grab::Ignore
                    };
                }
                GestureEvent::DragMove(drag) | GestureEvent::DragEnd(drag) => {
                    if let Grab::Scroll(from) = self.grab {
                        self.child_scroll.follow(&drag, from, most);
                    }
                    if matches!(event, GestureEvent::DragEnd(_)) {
                        self.grab = Grab::None;
                    }
                }
                _ => {}
            }
        }
    }

    /// The decline's slide, revalidated against the removal as it is now, so that a slide begun
    /// before the switch cannot finish one after it.
    fn handle_decline(
        &mut self,
        mut declining: Declining,
        event: &GestureEvent,
        events: &Events,
        mail: &Mail,
        now: Micros,
    ) -> Option<Exit> {
        let id = declining.id;
        let own = mail.own();
        let Some(removal) = self::declining(events, id, own, now) else {
            self.open_child(Child::Event(id));
            return Some(Exit::Stay);
        };
        declining.follow(&removal);
        let confirmed = declining.slide.handle(event, now, &removals::SLIDE);
        self.child = Some(Child::Decline(declining));
        if confirmed {
            self.open_child(Child::Event(id));
            return Some(Exit::Keep { key: removal.key });
        }
        None
    }

    fn handle_draft(&mut self, event: &GestureEvent, events: &mut Events, mail: &Mail) -> Exit {
        let Some(draft) = &mut self.draft else {
            self.child = None;
            return Exit::Stay;
        };
        match draft.keyboard.handle(event, mail.font) {
            Outcome::Cancel => {
                let back = after_writing(draft.to, mail);
                return self.act(back, events);
            }
            Outcome::Review(text) => {
                self.reviewing = Some(text);
                self.phrase = false;
                self.open_child(Child::Review);
            }
            Outcome::Stay | Outcome::Save(_) | Outcome::Unchanged => {}
        }
        Exit::Stay
    }

    /// Settles the roots, follows the events' and messages' changes, and says whether anything
    /// still moves.
    pub fn step(&mut self, events: &Events, mail: &Mail, now: Micros) -> bool {
        // A conversation keeps the message at the top of its list in place as newer ones come, but
        // at its top shows them.
        if let Some(Child::Thread(thread)) = self.child {
            let height = messages::viewport(thread, mail).size.height as i32;
            if core::mem::take(&mut self.seeks_unread) {
                self.child_scroll.offset = messages::unread_scroll(thread, height, mail);
            }
            self.child_scroll.settle(height, || {
                messages::thread_rows(thread, mail)
                    .map(|(message, top, height)| (message.id, top, height))
            });
            if self.child_scroll.offset == 0 {
                self.child_scroll.anchor = None;
            }
        } else if let Some(most) = self.child.and_then(|child| self.most(child, mail)) {
            self.child_scroll.offset = self.child_scroll.offset.min(most);
        }
        let inbox = scroll::height(messages::inbox_rows(mail));
        self.scroll[1].offset = self.scroll[1]
            .offset
            .clamp(0, (inbox - VIEWPORT_HEIGHT).max(0));
        self.roots.step(now);
        let own = mail.own();
        let mut slides = false;
        match self.child {
            Some(Child::Event(id) | Child::Details(id)) if events.get(id).is_none() => {
                self.child = None;
            }
            Some(Child::Rivals { ids, .. }) if ids.iter().any(|&id| events.get(id).is_none()) => {
                self.child = None;
            }
            Some(Child::Decline(mut declining)) => {
                match self::declining(events, declining.id, own, now) {
                    Some(removal) => {
                        declining.follow(&removal);
                        slides = declining.slide.step(now);
                        self.child = Some(Child::Decline(declining));
                    }
                    None => self.open_child(Child::Event(declining.id)),
                }
            }
            _ => {}
        }
        // The row at the top of the list keeps its place as rows above it come and go.
        let rows: Vec<Row<Id>, { events::CAPACITY }> = event_rows(events)
            .map(|(event, top, height)| (event.id, top, height))
            .collect();
        self.scroll[0].settle(VIEWPORT_HEIGHT, || rows.iter().copied());
        self.roots.is_moving() || slides
    }

    /// The unread message of the conversation showing that has now been read, if one has: its
    /// whole row shown for a second, or for a row too tall to show whole, every line of its body
    /// shown whole for a second, at any time this session, which `coverage` keeps. Only while
    /// the conversation shows in the `foreground`, with nothing over it and the screen awake; a
    /// row or line that stops showing starts its second again.
    pub fn read(
        &mut self,
        mail: &Mail,
        coverage: &mut Coverage,
        foreground: bool,
        now: Micros,
    ) -> Option<u32> {
        let thread = match self.child {
            Some(Child::Thread(thread)) if foreground => thread,
            _ => {
                self.reading.clear();
                return None;
            }
        };
        let shown = messages::showing(thread, self.child_scroll.offset, mail);
        self.reading.retain(|(held, _)| shown.contains(held));
        for showing in shown {
            let covered = match showing {
                messages::Showing::Line { id, bytes } => coverage.covers(id, bytes),
                messages::Showing::Row(_) => false,
            };
            if !covered && !self.reading.iter().any(|&(held, _)| held == showing) {
                // Full, it is not timed, and stays unread.
                _ = self.reading.push((showing, now));
            }
        }
        let mut i = 0;
        while let Some(&(showing, since)) = self.reading.get(i) {
            if now.saturating_sub(since) < READ_AFTER {
                i += 1;
                continue;
            }
            self.reading.remove(i);
            match showing {
                messages::Showing::Row(id) => return Some(id),
                messages::Showing::Line { id, bytes } => {
                    let whole = coverage.cover(id, bytes)
                        && mail
                            .messages
                            .and_then(|messages| messages.get(id))
                            .is_some_and(|message| coverage.whole(id, message.text()));
                    if whole {
                        return Some(id);
                    }
                }
            }
        }
        None
    }

    /// Starts every unread row's and line's second again, as anything over the drawer or the
    /// screen resting does.
    pub fn pause_reading(&mut self) {
        self.reading.clear();
    }

    /// When an unread message showing will count as read, if one is showing.
    #[must_use]
    pub fn read_due(&self) -> Option<Micros> {
        self.reading
            .iter()
            .map(|&(_, since)| since + READ_AFTER)
            .min()
    }

    /// Builds what shows into `list`.
    pub fn view(&self, list: &mut List, context: &Context) {
        if let Some(child) = &self.child {
            list.set_backdrop(Backdrop::Behind(match child {
                Child::Event(_) | Child::Manage | Child::Details(_) | Child::Rivals { .. } => {
                    Pattern::Log
                }
                Child::Decline(_) => Pattern::Hazard,
                Child::Thread(_)
                | Child::Phrases(_)
                | Child::Recipients
                | Child::Draft
                | Child::Review => Pattern::Rings,
            }));
        }
        let mail = context.mail();
        match self.child {
            Some(Child::Event(id)) => {
                if let Some(event) = context.events.get(id) {
                    rows::detail(list, &event, context);
                }
            }
            Some(Child::Manage) => {
                parts::title(list, "EVENTS", context.font);
                parts::meta(list, "MANAGE HISTORY");
            }
            Some(Child::Details(id)) => {
                if let Some(removal) = removal(context.events, id) {
                    removals::details(list, &removal, &context.show());
                }
            }
            Some(Child::Decline(declining)) => {
                if let Some(removal) = removal(context.events, declining.id) {
                    removals::confirm(list, &removal, &declining.slide, &context.show());
                }
            }
            Some(Child::Rivals { ids, selected }) => {
                if let [Some(winner), Some(rival)] = ids.map(|id| removal(context.events, id)) {
                    removals::rivals(list, [&winner, &rival], selected, &context.show());
                }
            }
            Some(Child::Thread(thread)) => {
                messages::conversation(list, thread, self.child_scroll.offset, &mail, context.now);
            }
            Some(Child::Phrases(to)) => {
                messages::phrases(list, to, self.child_scroll.offset, &mail)
            }
            Some(Child::Recipients) => messages::picker(list, self.child_scroll.offset, &mail),
            Some(Child::Draft) => {
                if let Some(draft) = &self.draft {
                    messages::draft_header(list, draft.to, &mail);
                    draft.keyboard.draw(context.font, list);
                }
            }
            Some(Child::Review) => {
                if let (Some(text), Some(draft)) = (self.reviewing, &self.draft) {
                    messages::review(
                        list,
                        draft.to,
                        text.as_str(),
                        self.child_scroll.offset,
                        draft.since,
                        &mail,
                    );
                }
            }
            None => return self.view_root(self.root(), list, context),
        }
        control::draw(self.controls(context.events, &mail, context.now), list);
    }

    /// Builds the drawer's `root` into `list`, on its own.
    pub fn view_root(&self, root: Root, list: &mut List, context: &Context) {
        list.set_backdrop(Backdrop::Behind(match root {
            Root::Events => Pattern::Log,
            Root::Messages => Pattern::Rings,
        }));
        match root {
            Root::Events => self.events_root(list, context),
            Root::Messages => {
                messages::inbox(list, self.scroll[1].offset, &context.mail(), context.now);
            }
        }
        control::draw(root_controls(root, &context.mail()), list);
    }

    fn events_root(&self, list: &mut List, context: &Context) {
        let events = context.events;
        parts::title(list, "EVENTS", context.font);
        let ongoing = events.ongoing();
        let counts = if ongoing > 0 {
            format(format_args!(
                "{ongoing:02} ONGOING / {:02} UNREAD / {:02} EVENTS",
                events.unread(),
                events.len()
            ))
        } else {
            format(format_args!(
                "{:02} UNREAD / {:02} EVENTS",
                events.unread(),
                events.len()
            ))
        };
        parts::meta(list, &counts);
        if events.is_empty() {
            empty(list, "NO EVENTS", "New events will appear here.");
        } else {
            scroll::show(
                list,
                VIEWPORT,
                self.scroll[0].offset,
                event_rows(events),
                |list, event, top, height| rows::row(list, &event, top, height, context),
            );
        }
    }
}

/// The buttons of `root`: closing the drawer, and one under its list.
fn root_controls(root: Root, mail: &Mail) -> Controls<Act> {
    let close = Act::Out(Exit::Close);
    match root {
        Root::Events => [
            Control::new("", TOP_HIT, |list, _, _, _| parts::root_top(list, 0), close),
            parts::button("OPTIONS", FOOTER, Act::Show(Child::Manage)),
        ],
        Root::Messages => [
            Control::new("", TOP_HIT, |list, _, _, _| parts::root_top(list, 1), close),
            parts::action("NEW MESSAGE", FOOTER, Act::Show(Child::Recipients))
                .when(mail.writable(Thread::Group)),
        ],
    }
    .into()
}

/// Back from writing to `to`: to its conversation, or to the root without one.
fn after_writing(to: Thread, mail: &Mail) -> Act {
    match messages::thread_rows(to, mail).next() {
        Some(_) => Act::Show(Child::Thread(to)),
        None => Act::Root,
    }
}

/// The buttons of an event's detail.
fn event_controls(event: &Event, mail: &Mail, now: Micros) -> Controls<Act> {
    let id = event.id;
    let back = parts::back(Act::Root);
    let group = |area| parts::button("VIEW GROUP", area, Act::Out(Exit::Members));
    match event.kind {
        Kind::Removal(removal) if removals::declinable(&removal, mail.own(), now) => [
            back,
            if switched(&removal) {
                group(PAIR[0])
            } else {
                parts::button("DETAILS", PAIR[0], Act::Show(Child::Details(id)))
            },
            parts::consequential(
                "DECLINE",
                PAIR[1],
                Act::Show(Child::Decline(Declining::new(id, &removal))),
            ),
        ]
        .into(),
        Kind::Removal(_) => [back, group(FOOTER)].into(),
        Kind::Removed { .. } => [
            back,
            parts::button("CLOSE", PAIR[0], Act::Root),
            parts::consequential("LEAVE GROUP", PAIR[1], Act::Out(Exit::Leave)),
        ]
        .into(),
        Kind::Help(call) if event.calls() => {
            let to = Thread::Member(call.id, call.device);
            [
                back,
                parts::button("SHOW WHERE", PAIR[0], Act::Out(Exit::Find(call.device)))
                    .when(rows::findable(&call, mail)),
                parts::action("ANSWER", PAIR[1], Act::Write(to)).when(mail.writable(to)),
            ]
            .into()
        }
        _ => {
            let settled = event.protected().is_none();
            let area = if settled { FOOTER } else { FOOTER_HIGH };
            [
                back,
                parts::button("DISMISS", area, Act::Dismiss(id)).when(settled),
            ]
            .into()
        }
    }
}

/// The removal event `id` is of.
fn removal(events: &Events, id: Id) -> Option<RemovalView> {
    match events.get(id)?.kind {
        Kind::Removal(removal) => Some(removal),
        _ => None,
    }
}

/// The removal of event `id`, while member `own`'s device can decline it.
fn declining(events: &Events, id: Id, own: u8, now: Micros) -> Option<RemovalView> {
    removal(events, id).filter(|removal| removals::declinable(removal, own, now))
}

fn switched(removal: &RemovalView) -> bool {
    matches!(removal.stage, RemovalStage::Switched { .. })
}

/// The arc across the bottom of the faces while anything is unread.
pub const UNREAD_ARC: Arc = Arc {
    center: Point::new(parts::CENTRE, parts::CENTRE),
    radius: 230 * 4,
    width: 12,
    span: (800, 1000),
    color: chrome::WHITE,
};

/// A list with nothing in it: a hollow square, what is missing, and what comes next.
fn empty(list: &mut List, title: &str, line: &str) {
    list.outline(rect(219, 178, 247, 206), chrome::GRAY);
    list.fill(rect(230, 189, 236, 195), chrome::GRAY);
    list.text(parts::centred(
        title,
        parts::CENTRE,
        231,
        Face::Heavy,
        29,
        chrome::GRAY,
    ));
    list.text(parts::centred(
        line,
        parts::CENTRE,
        280,
        Face::Sans,
        18,
        chrome::GRAY,
    ));
}

/// One of the management page's two boxes: under the label's first line, what it leaves alone.
fn choice(label: &'static str, area: Rectangle, act: Act) -> Control<Act> {
    let look = |list: &mut List, area: Rectangle, label: &str, on| {
        let shown = |color| if on { color } else { chrome::DISABLED };
        let top = area.top_left.y;
        let (title, note) = label.split_once('\n').unwrap_or((label, ""));
        list.outline(area, shown(chrome::GRAY));
        list.text(parts::text(
            title,
            105,
            top + 21,
            Face::Heavy,
            21,
            shown(chrome::WHITE),
        ));
        list.text(parts::text(
            note,
            105,
            top + 62,
            Face::Sans,
            15,
            shown(chrome::GRAY),
        ));
    };
    Control::new(label, area, look, act)
}
