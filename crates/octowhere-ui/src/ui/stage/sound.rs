//! What the stage tells by ear. A sound follows the event rather than its toast, which does not
//! show over the drawer.

use octowhere_sound::{Cue, Sound};

use super::{Stage, Update};
use crate::ui::{
    drawer::Child,
    events::{self, CallState, Gnss, Kind},
    gesture::Micros,
    group::view::{End, Phase, Thread},
    power_off::PowerOff,
    rest::Rest,
    startup,
};

/// How long after a sound another is held back unless it matters more, so that a run of messages
/// rings once.
const QUIET: Micros = 3_000_000;

impl Stage {
    /// Plays `cue` at the volume set, unless one that matters as much rang just before.
    pub(super) fn ring(&mut self, cue: Cue, now: Micros, update: &mut Update) {
        let masked = self
            .rung
            .is_some_and(|(last, at)| cue <= last && now < at + QUIET);
        if masked {
            return;
        }
        let Some(volume) = self.peripherals.volume.of(cue) else {
            return;
        };
        self.rung = Some((cue, now));
        update.sound = Some(Sound { cue, volume });
    }

    /// Rings for event `id`, as [`announce`](Self::announce) shows it. A receiver being reset, or
    /// answering again, is not worth a sound, nor is a message in the conversation on the screen,
    /// nor a restart, which the start-up has just sounded.
    pub(super) fn ring_event(&mut self, id: events::Id, now: Micros, update: &mut Update) {
        // A call for help ends a power-off not yet confirmed, and nothing else rings over one.
        let calls = self.events.get(id).is_some_and(|event| event.calls());
        let off = |power_off: &PowerOff| !calls || power_off.confirmed().is_some();
        if self.startup.is_some() || self.power_off.as_ref().is_some_and(off) {
            return;
        }
        let cue = match self.events.get(id).map(|event| event.kind) {
            Some(Kind::Gnss(Gnss::Fault { .. }) | Kind::Removed { .. } | Kind::Battery { .. }) => {
                Cue::Warning
            }
            Some(Kind::Help(call)) => match call.state {
                CallState::Open => Cue::Help,
                CallState::Over => Cue::HelpOver,
                CallState::Lapsed => return,
            },
            Some(Kind::Removal(_) | Kind::Member { .. }) => Cue::Notice,
            Some(Kind::Messages { thread, .. }) if !self.reading(thread) => match thread {
                Thread::Group => Cue::GroupMessage,
                Thread::Member(..) => Cue::PrivateMessage,
            },
            Some(
                Kind::Gnss(_) | Kind::Messages { .. } | Kind::Delivery { .. } | Kind::Restarted(_),
            )
            | None => return,
        };
        self.ring(cue, now, update);
    }

    /// Whether the conversation `thread` is open on a lit screen.
    fn reading(&self, thread: Thread) -> bool {
        self.rest == Rest::Awake
            && self.drawer_covers()
            && self
                .drawer
                .as_ref()
                .is_some_and(|drawer| drawer.child() == Some(Child::Thread(thread)))
    }

    /// Rings once for a pairing that ended, but not for one the wearer cancelled here.
    pub(super) fn ring_pairing(&mut self, now: Micros, update: &mut Update) {
        let Some(pairing) = &self.mesh.pairing else {
            return;
        };
        if !pairing.phase.is_final() || pairing.session == self.pairing_rung {
            return;
        }
        self.pairing_rung = pairing.session;
        match pairing.phase {
            Phase::Ended(End::Cancelled) => {}
            Phase::Ended(_) => self.ring(Cue::PairingFailed, now, update),
            _ => {
                self.ring(Cue::Paired, now, update);
                self.mark_paired(now);
            }
        }
    }

    /// Rings once in a start-up, as the self-test gives way to the identity or the fault screen.
    pub(super) fn ring_startup(&mut self, phase: startup::Phase, now: Micros, update: &mut Update) {
        let cue = match phase {
            startup::Phase::SelfTest | startup::Phase::Done { .. } => {
                self.startup_rung = false;
                return;
            }
            startup::Phase::Identity(_) => Cue::StartUp,
            startup::Phase::Fault(_) => Cue::StartUpFault,
        };
        if !core::mem::replace(&mut self.startup_rung, true) {
            self.ring(cue, now, update);
        }
    }
}
