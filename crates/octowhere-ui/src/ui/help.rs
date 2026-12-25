//! What holding the power key opens: a slide that calls the whole group for help, with a way on
//! to powering off, and while this device's own call is open, who has it and the slide that
//! calls it off.

use embedded_graphics::primitives::Rectangle;

use super::{
    drawer::{
        self,
        parts::{self, PAIR},
        removals,
    },
    gesture::{GestureEvent, Micros},
    group::{
        layout::{Align, Backdrop, Face, Line, List, format, line, rect, upper},
        view::{
            At, Carriage, GroupView, MemberView, MeshView, MessageKind, MessageView, MessagesView,
            Position,
        },
        whereabouts,
    },
    members,
    power_off::{self, Prior},
    screens::Gnss,
    second,
    slide::{Slide, Track},
};
use crate::chrome::{self, Color, FontdueRenderer};

/// Left untouched this long, the page closes itself while no call is open, and while one is.
pub const TIMEOUT: Micros = power_off::TIMEOUT;
pub const CALLED_TIMEOUT: Micros = 60_000_000;
/// How long the mesh has to take up what was asked of it before the page says it did not.
const TAKEN_UP: Micros = 3_000_000;

/// The slide that calls, where the power-off's is.
pub const TRACK: Rectangle = rect(82, 212, 384, 276);
const SLIDE: Track = Track {
    grab: rect(40, 180, 180, 308),
    travel: 242,
};
/// The buttons under an open call, narrower where the display is.
const OPEN_PAIR: [Rectangle; 2] = [rect(119, 410, 229, 442), rect(237, 410, 347, 442)];
const FULL: u8 = u8::MAX;
/// The members an open call lists: how many, the first one's top and the pitch.
const NEAREST: usize = 3;
const ROW_TOP: i32 = 156;
const ROW_PITCH: i32 = 52;

/// What the page asked of the mesh.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Asked {
    Call,
    Over,
}

/// What a step of the page decided.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Answer {
    Stay,
    Cancel,
    Call,
    CallOff,
    FullBrightness,
    PowerOff,
}

/// What the page is drawn from.
pub struct Context<'a> {
    pub mesh: &'a MeshView,
    pub messages: Option<&'a MessagesView>,
    pub gnss: &'a Gnss,
    pub brightness: u8,
    pub breath: u8,
    pub now: Micros,
    pub font: &'a FontdueRenderer<'static, Color>,
}

impl Context<'_> {
    /// This device's own call, while one is open.
    fn call(&self) -> Option<&MessageView> {
        own_call(self.messages?, self.mesh.group.as_ref()?.own)
    }

    /// The other members.
    fn others(&self) -> impl Iterator<Item = (u8, &MemberView)> {
        self.mesh
            .group
            .iter()
            .flat_map(|group: &GroupView| group.members().filter(move |&(id, _)| id != group.own))
    }

    /// Why nobody could be called, and what to do about it.
    fn unable(&self) -> Option<(&'static str, Color, &'static str)> {
        if !self.mesh.radio {
            Some(("NO RADIO", chrome::RED, "This device cannot call anyone."))
        } else if self.mesh.group.is_none() {
            Some(("NO GROUP", chrome::GRAY, "Pair with someone first."))
        } else if self.others().next().is_none() {
            Some(("NO OTHER MEMBERS", chrome::GRAY, "Pair with someone first."))
        } else {
            None
        }
    }
}

/// Member `own`'s call for help in `messages`, while it is open.
#[must_use]
pub fn own_call(messages: &MessagesView, own: u8) -> Option<&MessageView> {
    messages.calls().rfind(|call| call.from == own)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Showing {
    /// The slide that calls, and whether a call just asked for was not taken up.
    Ready {
        failed: bool,
    },
    Called,
    Over,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Help {
    slide: Slide,
    asked: Option<(Asked, Micros)>,
    /// The last touch, or when the page came fully into view, whichever is later.
    since: Micros,
    called: bool,
    prior: Prior,
}

impl Help {
    /// Opens over a screen that showed as `prior`, fully in view from `shown`.
    #[must_use]
    pub fn new(shown: Micros, prior: Prior) -> Self {
        Self {
            slide: Slide::default(),
            asked: None,
            since: shown,
            called: false,
            prior,
        }
    }

    #[must_use]
    pub fn prior(&self) -> Prior {
        self.prior
    }

    /// Whether the page shows this device's open call, as of the last step.
    #[must_use]
    pub fn called(&self) -> bool {
        self.called
    }

    /// Restarts the time left before the page closes itself.
    pub fn touched(&mut self, now: Micros) {
        self.since = self.since.max(now);
    }

    /// When the page closes itself.
    #[must_use]
    pub fn deadline(&self) -> Micros {
        self.since + if self.called { CALLED_TIMEOUT } else { TIMEOUT }
    }

    /// Goes back to the slide that calls, from the word that help is over.
    pub fn again(&mut self) {
        if self.asked.is_some_and(|(asked, _)| asked == Asked::Over) {
            self.asked = None;
        }
    }

    fn showing(&self, context: &Context) -> Showing {
        let open = context.call().is_some();
        let waited = |at: Micros| context.now >= at + TAKEN_UP;
        match self.asked {
            Some((Asked::Over, at)) if !(open && waited(at)) => Showing::Over,
            Some((Asked::Call, at)) if !open => {
                if waited(at) {
                    Showing::Ready { failed: true }
                } else {
                    Showing::Called
                }
            }
            _ if open => Showing::Called,
            _ => Showing::Ready { failed: false },
        }
    }

    /// Moves on to now, and returns whether the slide still moves.
    pub fn step(&mut self, context: &Context) -> bool {
        let called = self.showing(context) == Showing::Called;
        if core::mem::replace(&mut self.called, called) != called {
            self.slide = Slide::default();
        }
        self.slide.step(context.now)
    }

    pub fn handle(&mut self, event: &GestureEvent, context: &Context) -> Answer {
        let now = context.now;
        let showing = self.showing(context);
        let (track, asks) = match showing {
            Showing::Ready { .. } => (&SLIDE, Asked::Call),
            Showing::Called => (&removals::SLIDE, Asked::Over),
            Showing::Over => (&SLIDE, Asked::Over),
        };
        let takes = match showing {
            Showing::Ready { .. } => context.unable().is_none(),
            Showing::Called => context.call().is_some(),
            Showing::Over => false,
        };
        if takes && self.slide.handle(event, now, track) {
            self.slide = Slide::default();
            self.asked = Some((asks, now));
            return match asks {
                Asked::Call => Answer::Call,
                Asked::Over => Answer::CallOff,
            };
        }
        let GestureEvent::Tap(point) = *event else {
            return Answer::Stay;
        };
        let [bright, off] = if showing == Showing::Called {
            OPEN_PAIR
        } else {
            PAIR
        };
        if second::in_top_cap(point) {
            Answer::Cancel
        } else if parts::pressed(bright, point) && context.brightness < FULL {
            Answer::FullBrightness
        } else if parts::pressed(off, point) {
            Answer::PowerOff
        } else {
            Answer::Stay
        }
    }

    pub fn view(&self, list: &mut List, context: &Context) {
        list.set_backdrop(Backdrop::Breathing(context.breath));
        parts::back(list);
        parts::title(list, "HELP", context.font);
        let showing = self.showing(context);
        let pair = match showing {
            Showing::Ready { failed } => {
                self.ready(list, failed, context);
                PAIR
            }
            Showing::Called => {
                self.open(list, context);
                OPEN_PAIR
            }
            Showing::Over => {
                over(list, context);
                PAIR
            }
        };
        let dim = context.brightness < FULL;
        let bright = if showing == Showing::Called {
            "BRIGHTEST"
        } else {
            "FULL BRIGHTNESS"
        };
        parts::button(list, pair[0], bright, dim);
        parts::button(list, pair[1], "POWER OFF", true);
    }

    fn ready(&self, list: &mut List, failed: bool, context: &Context) {
        parts::meta(list, "CLOSES BY ITSELF / 10 S");
        if let Some((state, color, line)) = context.unable() {
            list.text(centred(state, 222, Face::Heavy, 29, color));
            list.text(centred(line, 272, Face::Sans, 18, chrome::WHITE));
            return;
        }
        list.text(centred(
            "SLIDE TO CALL FOR HELP",
            168,
            Face::Heavy,
            20,
            chrome::ORANGE,
        ));
        let travel = self.slide.travel(context.now, &SLIDE);
        parts::slide(list, TRACK, travel);
        if failed {
            list.text(centred(
                "Not sent. Slide again.",
                296,
                Face::Sans,
                18,
                chrome::ORANGE,
            ));
            return;
        }
        if context.mesh.removals.removed_by.is_some() {
            // Those who took up the group's new key do not hear this device any more.
            for (content, top) in [
                ("You were removed from the group.", 292),
                ("Others may not get your call.", 318),
            ] {
                list.text(centred(content, top, Face::Sans, 18, chrome::ORANGE));
            }
            return;
        }
        let others = context.others().count();
        let told = if others == 1 {
            format(format_args!("Tells the other member,"))
        } else {
            format(format_args!("Tells all {others} other members,"))
        };
        list.text(centred(&told, 292, Face::Sans, 18, chrome::WHITE));
        let (position, color) = position(list, context);
        list.text(centred(&position, 318, Face::Sans, 18, color));
    }

    /// This device's open call: how far it got, the members most likely to come, and the slide
    /// that calls it off.
    fn open(&self, list: &mut List, context: &Context) {
        let call = context.call();
        let others = context.others().count();
        let reached = call.map_or(0, |call| call.reached);
        let has = |id: u8| reached & 1 << id != 0;
        let count = context.others().filter(|&(id, _)| has(id)).count();
        let (status, color) = match call.map(|call| call.carriage) {
            None | Some(Carriage::Queued) => (line("WAITING TO SEND"), chrome::ORANGE),
            Some(_) if count > 0 => (
                format(format_args!("REACHED {count} OF {others} DEVICES")),
                chrome::WHITE,
            ),
            Some(_) => (line("SENT, NOBODY HAS CONFIRMED"), chrome::ORANGE),
        };
        let now = context.now;
        if let Some(call) = call {
            let elapsed = (now as At - call.at).max(0) as Micros;
            list.changes_at(now + drawer::age_due(elapsed));
            let age = drawer::age(elapsed);
            parts::meta(list, &format(format_args!("CALLED {age} AGO")));
        } else {
            parts::meta(list, "CALLING");
        }
        list.text(centred(&status, 122, Face::Heavy, 16, color));
        for (row, near) in nearest(context, reached).iter().enumerate() {
            let top = ROW_TOP + ROW_PITCH * row as i32;
            let name = parts::fitted(
                &super::text::style(context.font, chrome::WHITE, 21, Face::Heavy.index()),
                &upper(near.member.name.as_str()),
                180.0,
            );
            list.text(parts::text(&name, 70, top, Face::Heavy, 21, chrome::WHITE));
            let fresh = near
                .position
                .is_some_and(|elapsed| elapsed < members::RECENT);
            let (away, face, size, color) = match &near.away {
                Some(away) if fresh => (away.clone(), Face::Heavy, 21, chrome::WHITE),
                Some(away) => (away.clone(), Face::Heavy, 21, chrome::GRAY),
                None if members::placeable(near.member) => {
                    (line("NO OWN FIX"), Face::Mono, 12, chrome::GRAY)
                }
                None => (line("NO POSITION"), Face::Mono, 12, chrome::GRAY),
            };
            let right = |content: &str, top, face, size, color| {
                parts::text(content, 396, top, face, size, color).align(Align::Right)
            };
            list.text(right(&away, top, face, size, color));
            let (has, color) = if has(near.id) {
                ("HAS YOUR CALL", chrome::WHITE)
            } else {
                ("NOT CONFIRMED", chrome::GRAY)
            };
            list.text(parts::text(has, 70, top + 25, Face::Mono, 11, color));
            let mut aged = |elapsed: Micros| {
                list.changes_at(now + drawer::age_due(elapsed));
                drawer::age(elapsed)
            };
            let heard = near.news.map(&mut aged);
            // A distance to where a member no longer is says when they were there.
            let position = near.position.filter(|_| near.away.is_some() && !fresh);
            let position = position.map(&mut aged);
            if fresh && let Some(elapsed) = near.position {
                list.changes_at(now + members::RECENT - elapsed);
            }
            let heard = match (heard, position) {
                (Some(heard), Some(position)) => {
                    format(format_args!("HEARD {heard} / POSITION {position}"))
                }
                (Some(heard), None) => format(format_args!("HEARD {heard} AGO")),
                (None, _) => line("NEVER HEARD"),
            };
            list.text(right(&heard, top + 25, Face::Mono, 11, chrome::GRAY));
        }
        let travel = self.slide.travel(now, &removals::SLIDE);
        removals::slide(list, "SLIDE WHEN HELP IS OVER", travel);
    }
}

/// What the call says of where this device is, for the line that promises it.
fn position(list: &mut List, context: &Context) -> (Line, Color) {
    match (context.gnss.fix, context.gnss.health.last_fix) {
        (true, _) => (line("with your position."), chrome::WHITE),
        (false, Some(at)) if context.gnss.position.is_some() => {
            let elapsed = context.now.saturating_sub(at);
            list.changes_at(context.now + drawer::age_due(elapsed));
            (
                format(format_args!(
                    "with your position of {} ago.",
                    drawer::age(elapsed)
                )),
                chrome::ORANGE,
            )
        }
        _ => (line("WITHOUT A POSITION."), chrome::ORANGE),
    }
}

fn over(list: &mut List, context: &Context) {
    parts::meta(list, "CALLED OFF");
    list.text(centred("HELP IS OVER", 190, Face::Heavy, 29, chrome::WHITE));
    // The words are on their way as any message is.
    let sent = context
        .messages
        .and_then(|messages| {
            let own = context.mesh.group.as_ref()?.own;
            messages
                .iter()
                .rfind(|each| each.from == own && each.kind == MessageKind::HelpOver)
        })
        .is_some_and(|over| over.carriage != Carriage::Queued);
    let told = if sent {
        "The others have been sent word."
    } else {
        "Waiting to tell the others."
    };
    list.text(centred(told, 246, Face::Sans, 18, chrome::WHITE));
    list.text(centred(
        "Hold the key to call again.",
        272,
        Face::Sans,
        18,
        chrome::GRAY,
    ));
}

struct Near<'a> {
    id: u8,
    member: &'a MemberView,
    /// How far it is and which way, from this device's fix.
    away: Option<Line>,
    /// How old the position that gives is.
    position: Option<Micros>,
    /// How long ago there was news of it.
    news: Option<Micros>,
}

/// The members most likely to come: those whose devices have the call first, then those whose
/// positions are recent, and the nearest first among each.
fn nearest<'a>(context: &'a Context, reached: u32) -> heapless::Vec<Near<'a>, NEAREST> {
    let mut near: heapless::Vec<(Near, (bool, bool, f32)), NEAREST> = heapless::Vec::new();
    let elapsed = |at: At| (context.now as At - at).max(0) as Micros;
    let own = context.gnss.position.filter(|_| context.gnss.fix);
    for (id, member) in context.others() {
        let position = match member.position {
            Position::At(at) => Some(elapsed(at)),
            Position::Never | Position::Unknown => None,
        };
        let metres = own
            .zip(member.coordinates)
            .filter(|_| members::placeable(member))
            .map(|(own, theirs)| members::bearing_distance(own, theirs).1);
        let key = (
            reached & 1 << id == 0,
            position.is_none_or(|elapsed| elapsed >= members::RECENT),
            metres.unwrap_or(f32::INFINITY),
        );
        let each = Near {
            id,
            member,
            away: metres.and_then(|_| whereabouts(member, context.gnss)),
            position,
            news: members::last_news(member).map(elapsed),
        };
        let at = near
            .iter()
            .position(|(_, held)| key < *held)
            .unwrap_or(near.len());
        if near.is_full() && at < near.len() {
            near.pop();
        }
        // Past the last place when full, which leaves it out.
        _ = near.insert(at, (each, key));
    }
    near.into_iter().map(|(near, _)| near).collect()
}

fn centred(
    content: &str,
    top: i32,
    face: Face,
    size: u8,
    color: Color,
) -> super::group::layout::Text {
    parts::centred(content, parts::CENTRE, top, face, size, color)
}
