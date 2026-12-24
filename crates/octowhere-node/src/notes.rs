//! What the screens need of a group after a restart that the mesh does not bring back: how far
//! each member's messages were read, and that another member removed this device.

use heapless::Vec;
use octowhere_mesh::{IDS, members::NAME_LEN};

use crate::view::Name;

const DEVICES: usize = IDS as usize;
const MARK_LEN: usize = 8 + 4;
/// The longest a [`Notes`] is stored.
pub const STORED_MAX: usize = 4 + 1 + 4 + 1 + NAME_LEN + DEVICES * MARK_LEN;
/// Stored in the place of the remover's id while no one has removed this device.
const NOBODY: u8 = u8::MAX;

/// Another member removed this device: who, its name, and the UTC second this device was told,
/// 0 if it knew none.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RemovedBy {
    pub by: u8,
    pub name: Name,
    pub utc: u32,
}

/// Kept with the group, and forgotten with it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Notes {
    /// The timebase second this device first had a timebase at in the group. A message stamped
    /// before it, from a device none was read of, is taken for one read.
    since: Option<u32>,
    pub removed: Option<RemovedBy>,
    /// The sequence number each device's messages are read up to, by its fingerprint.
    marks: Vec<([u8; 8], u32), DEVICES>,
}

impl Notes {
    /// Notes the first second with a timebase, and says whether it was the first.
    pub fn start(&mut self, second: u32) -> bool {
        let first = self.since.is_none();
        self.since.get_or_insert(second);
        first
    }

    /// Whether message `seq` of the device `device`, stamped `stamp`, is still to be read after a
    /// restart.
    #[must_use]
    pub fn is_new(&self, device: [u8; 8], seq: u32, stamp: u32) -> bool {
        match self.marks.iter().find(|(held, _)| *held == device) {
            Some(&(_, read)) => seq > read,
            None => self.since.is_some_and(|since| stamp > since),
        }
    }

    /// Notes that `device`'s messages are read up to `seq`, and says whether that is news.
    pub fn read(&mut self, device: [u8; 8], seq: u32) -> bool {
        if let Some((_, read)) = self.marks.iter_mut().find(|(held, _)| *held == device) {
            let news = seq > *read;
            *read = seq.max(*read);
            return news;
        }
        if self.marks.is_full() {
            // As many devices as the group holds have come since the first, so it is gone.
            self.marks.remove(0);
        }
        self.marks.push((device, seq)).is_ok()
    }

    /// Writes the notes to store, and returns their length.
    pub fn encode(&self, out: &mut [u8; STORED_MAX]) -> usize {
        let mut len = 0;
        let mut put = |bytes: &[u8]| {
            out[len..len + bytes.len()].copy_from_slice(bytes);
            len += bytes.len();
        };
        put(&self.since.unwrap_or(0).to_le_bytes());
        match &self.removed {
            Some(removed) => {
                let name = removed.name.as_bytes();
                put(&[removed.by]);
                put(&removed.utc.to_le_bytes());
                put(&[name.len() as u8]);
                put(name);
            }
            None => put(&[NOBODY]),
        }
        for (device, read) in &self.marks {
            put(device);
            put(&read.to_le_bytes());
        }
        len
    }

    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (since, rest) = bytes.split_first_chunk::<4>()?;
        let (&by, mut rest) = rest.split_first()?;
        let mut removed = None;
        if by != NOBODY {
            let (utc, after) = rest.split_first_chunk::<4>()?;
            let (&len, after) = after.split_first()?;
            let (name, after) = after.split_at_checked(usize::from(len))?;
            removed = Some(RemovedBy {
                by,
                name: Name::new(name)?,
                utc: u32::from_le_bytes(*utc),
            });
            rest = after;
        }
        let (marks, []) = rest.as_chunks::<MARK_LEN>() else {
            return None;
        };
        let mut notes = Self {
            since: Some(u32::from_le_bytes(*since)).filter(|&since| since != 0),
            removed,
            marks: Vec::new(),
        };
        for mark in marks {
            let (device, read) = mark.split_first_chunk::<8>()?;
            let read = u32::from_le_bytes(read.try_into().ok()?);
            notes.marks.push((*device, read)).ok()?;
        }
        Some(notes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANA: [u8; 8] = [1; 8];
    const BEN: [u8; 8] = [2; 8];

    #[test]
    fn a_message_past_what_was_read_is_new() {
        let mut notes = Notes::default();
        assert!(!notes.is_new(ANA, 1, 500), "in no group yet");
        assert!(notes.start(100));
        assert!(!notes.start(200), "a restart keeps the first");
        assert!(!notes.is_new(ANA, 1, 90), "sent before this device joined");
        assert!(notes.is_new(ANA, 1, 150), "the first from a device");
        assert!(notes.read(ANA, 5));
        assert!(!notes.read(ANA, 4), "reading an older one changes nothing");
        assert!(!notes.is_new(ANA, 5, 150));
        assert!(notes.is_new(ANA, 6, 150));
        assert!(notes.is_new(BEN, 1, 150), "each device has its own");
    }

    #[test]
    fn the_notes_come_back_as_stored() {
        let mut notes = Notes::default();
        let mut bytes = [0; STORED_MAX];
        let back = |notes: &Notes, bytes: &mut [u8; STORED_MAX]| {
            let len = notes.encode(bytes);
            Notes::decode(&bytes[..len])
        };
        assert_eq!(back(&notes, &mut bytes).as_ref(), Some(&notes));
        notes.start(100);
        for device in 0..40 {
            notes.read([device; 8], u32::from(device) + 1);
        }
        notes.removed = Some(RemovedBy {
            by: 31,
            name: Name::new(&[b'W'; NAME_LEN]).unwrap(),
            utc: 7,
        });
        let len = notes.encode(&mut bytes);
        assert_eq!(len, STORED_MAX);
        assert_eq!(back(&notes, &mut bytes).as_ref(), Some(&notes));
        assert!(!notes.is_new([39; 8], 40, 0), "the latest devices are kept");
        assert_eq!(Notes::decode(&bytes[..len - 1]), None);
    }
}
