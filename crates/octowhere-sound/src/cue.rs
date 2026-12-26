//! What there is to tell by ear, and how loud.

use crate::player::{Note, note};

// The pitches. A speaker this small gives almost nothing below about 700 Hz, so none goes under
// that.
const G5: f32 = 783.99;
const A5: f32 = 880.0;
const B5: f32 = 987.77;
const C6: f32 = 1046.5;
const D6: f32 = 1174.66;
const E6: f32 = 1318.51;
const F6: f32 = 1396.91;
const G6: f32 = 1567.98;
const A6: f32 = 1760.0;
const B6: f32 = 1975.53;
const D7: f32 = 2349.32;

const START_UP: &[Note] = &[
    note(0, D6, 500, 0.7),
    note(130, A6, 500, 0.7),
    note(260, D7, 700, 0.8),
];
const GROUP_MESSAGE: &[Note] = &[note(0, D6, 260, 0.9), note(110, A6, 420, 0.9)];
const PRIVATE_MESSAGE: &[Note] = &[
    note(0, B6, 160, 0.8),
    note(90, B6, 160, 0.8),
    note(210, E6, 480, 1.0),
];
const NOTICE: &[Note] = &[note(0, E6, 380, 0.9), note(220, C6, 520, 0.9)];
const PAIRING_FAILED: &[Note] = &[
    note(0, E6, 220, 0.8),
    note(140, C6, 220, 0.8),
    note(280, A5, 460, 1.0),
];
const PAIRED: &[Note] = &[
    note(0, G5, 300, 0.7),
    note(90, C6, 300, 0.7),
    note(180, E6, 300, 0.7),
    note(270, G6, 640, 0.9),
];
/// F to B, a tritone, which only the sounds of something wrong use.
const WARNING: &[Note] = &[
    note(0, F6, 150, 1.0),
    note(150, B5, 150, 1.0),
    note(400, F6, 150, 1.0),
    note(550, B5, 150, 1.0),
    note(800, F6, 150, 1.0),
    note(950, B5, 300, 1.0),
];
const START_UP_FAULT: &[Note] = &[
    note(0, D6, 300, 0.8),
    note(160, F6, 200, 1.0),
    note(360, B5, 600, 1.0),
];
const POWER_OFF: &[Note] = &[note(0, A6, 120, 0.8), note(80, D6, 200, 0.9)];

/// A sound, by what it tells. Later ones matter more: of two at once, the later plays.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum Cue {
    /// The board started and every part answered.
    StartUp,
    /// A message to the whole group.
    GroupMessage,
    /// A message to this device alone.
    PrivateMessage,
    /// The group is changing: a member's removal was asked for, or took effect.
    Notice,
    /// A member's call for help is over.
    HelpOver,
    PairingFailed,
    Paired,
    /// Something needs the wearer: a part stopped working, or this device was removed.
    Warning,
    /// This device's own call for help went to the mesh.
    HelpCalled,
    /// The board started with a part missing.
    StartUpFault,
    /// A member calls for help.
    Help,
    PowerOff,
}

impl Cue {
    pub const ALL: [Self; 12] = [
        Self::StartUp,
        Self::GroupMessage,
        Self::PrivateMessage,
        Self::Notice,
        Self::HelpOver,
        Self::PairingFailed,
        Self::Paired,
        Self::Warning,
        Self::HelpCalled,
        Self::StartUpFault,
        Self::Help,
        Self::PowerOff,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::StartUp => "start-up",
            Self::GroupMessage => "group-message",
            Self::PrivateMessage => "private-message",
            Self::Notice => "notice",
            Self::HelpOver => "help-over",
            Self::PairingFailed => "pairing-failed",
            Self::Paired => "paired",
            Self::Warning => "warning",
            Self::HelpCalled => "help-called",
            Self::Help => "help",
            Self::StartUpFault => "start-up-fault",
            Self::PowerOff => "power-off",
        }
    }

    /// The notes, in the order they start.
    pub(crate) fn notes(self) -> &'static [Note] {
        match self {
            Self::StartUp => START_UP,
            Self::GroupMessage => GROUP_MESSAGE,
            Self::PrivateMessage => PRIVATE_MESSAGE,
            // The help cues borrow others until their own are designed.
            Self::Notice | Self::HelpCalled => NOTICE,
            Self::PairingFailed => PAIRING_FAILED,
            Self::Paired | Self::HelpOver => PAIRED,
            Self::Warning | Self::Help => WARNING,
            Self::StartUpFault => START_UP_FAULT,
            Self::PowerOff => POWER_OFF,
        }
    }

    /// How long it plays.
    #[must_use]
    pub fn millis(self) -> u32 {
        self.notes()
            .iter()
            .map(|note| note.start_ms + note.ms)
            .max()
            .unwrap_or(0)
    }
}

/// A cue to play, and how loud.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct Sound {
    pub cue: Cue,
    pub volume: Volume,
}

/// How loud the device's sounds are.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum Volume {
    Off,
    Low,
    #[default]
    Medium,
    High,
}

impl Volume {
    pub const ALL: [Self; 4] = [Self::Off, Self::Low, Self::Medium, Self::High];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::Low => "LOW",
            Self::Medium => "MEDIUM",
            Self::High => "HIGH",
        }
    }

    /// The gain over the samples as they are, or `None` for silence. Chosen without hearing the
    /// board's speaker.
    #[must_use]
    pub fn decibels(self) -> Option<i8> {
        match self {
            Self::Off => None,
            Self::Low => Some(-18),
            Self::Medium => Some(-9),
            Self::High => Some(0),
        }
    }

    /// The volume `cue` plays at, or `None` for silence. A member's call for help rings at OFF too,
    /// as loud as the default, since someone may be hurt.
    #[must_use]
    pub fn of(self, cue: Cue) -> Option<Self> {
        match (self, cue) {
            (Self::Off, Cue::Help) => Some(Self::default()),
            (Self::Off, _) => None,
            (volume, _) => Some(volume),
        }
    }

    /// What the settings store keeps.
    #[must_use]
    pub fn byte(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub fn from_byte(byte: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|volume| volume.byte() == byte)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_volume_comes_back_from_its_byte() {
        for volume in Volume::ALL {
            assert_eq!(Volume::from_byte(volume.byte()), Some(volume));
        }
        assert_eq!(Volume::from_byte(4), None);
    }

    #[test]
    fn a_louder_choice_has_more_gain_and_none_amplifies() {
        let gains = Volume::ALL.map(Volume::decibels);
        assert!(gains.is_sorted());
        assert!(gains.iter().flatten().all(|&gain| gain <= 0));
    }

    #[test]
    fn off_silences_every_cue_but_a_members_call_for_help() {
        for cue in Cue::ALL {
            let heard = Volume::Off.of(cue).and_then(Volume::decibels);
            assert_eq!(heard.is_some(), cue == Cue::Help, "{cue:?}");
            assert_eq!(Volume::Low.of(cue), Some(Volume::Low));
        }
        assert_eq!(Volume::Off.of(Cue::Help), Some(Volume::Medium));
    }

    #[test]
    fn a_warning_wins_over_a_message() {
        assert!(Cue::Help > Cue::Warning);
        assert!(Cue::Warning > Cue::PrivateMessage);
        assert!(Cue::PrivateMessage > Cue::GroupMessage);
        assert!(Cue::ALL.is_sorted());
    }

    #[test]
    fn notes_are_in_order_and_high_enough_for_the_speaker() {
        for cue in Cue::ALL {
            assert!(cue.notes().is_sorted_by_key(|note| note.start_ms));
            assert!(cue.notes().iter().all(|note| note.hz >= 700.0));
            assert!(cue.millis() <= 1_300, "{cue:?}");
        }
    }
}
