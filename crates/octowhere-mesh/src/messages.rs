//! Messages between members: text to one member or to the whole group, acknowledgements, and
//! what a removal sends. Every node holds every message for the horizon and passes on what a
//! neighbour lacks (`context/LORA-PROTOCOL.md`, "Messages").

use bytemuck::Zeroable;
use hkdf::Hkdf;
use sha2::{Digest, Sha256};

use crate::identity::{Identity, SIGNATURE_LEN, dh_public, verify};
use crate::members::{Mismatches, PUBLIC_LEN};
use crate::seal::{self, Inauthentic, Key, SIV_LEN};
use crate::{AHEAD_S, IDS, Ids};

/// How long every node holds a message, from its timestamp.
pub const HORIZON_S: u32 = 24 * 60 * 60;
/// The most messages a store holds.
pub const CAPACITY: usize = 256;
pub const TEXT_MAX: usize = 160;
/// A body's most bytes: its kind, the longest text, and a private message's seal.
pub const BODY_MAX: usize = 1 + TEXT_MAX + SIV_LEN;
/// A message record's body before the message's own: origin, destination, sequence number,
/// previous, timestamp.
pub const FIXED_LEN: usize = 1 + 1 + 4 + 4 + 4;
/// The most a summary says of one origin's gaps.
const HOLES_MAX: usize = 8;
/// The sequence numbers a node reserves in flash at a time.
pub const BLOCK: u32 = 64;

const TO_GROUP: u8 = 0x80;
/// A key message, which nodes keep past the horizon while they keep the old key.
const KEY_MESSAGE: u8 = 0x40;
/// What a key message's signature covers, before the record it signs.
const KEY_DOMAIN: &[u8] = b"octowhere key";
/// What follows a key message's seal: its generation, in the clear, and its remover's signature.
pub const KEY_TAIL: usize = 2 + SIGNATURE_LEN;
const ID_MASK: u8 = 0x1f;

/// What a body holds, in its first byte; sealed with the rest in a private message.
pub mod kind {
    pub const TEXT: u8 = 1;
    /// The sequence number of a private message the sender delivered.
    pub const ACK: u8 = 2;
    /// A new group key: see `rekey`.
    pub const KEY: u8 = 3;
    /// The destination was removed from the group.
    pub const REMOVED: u8 = 4;
    /// A call for help to the whole group. Each member's device acknowledges it.
    pub const HELP: u8 = 5;
    /// The end of the sender's calls for help before it, to the whole group.
    pub const HELP_OVER: u8 = 6;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum To {
    Group,
    /// One member, privately.
    Member(u8),
}

/// A message as every node holds it. A private message's body stays sealed for its
/// destination.
#[derive(Clone, Copy, PartialEq, Eq, Zeroable)]
#[repr(C)]
pub struct Message {
    /// Never 0, which marks an empty place in a store. The seal binds it and `origin`, so
    /// neither changes after sealing.
    pub(crate) seq: u32,
    /// The origin's sequence number before this one, 0 for none known.
    pub(crate) prev: u32,
    /// Timebase seconds the origin sent it at.
    pub(crate) stamp: u32,
    pub(crate) origin: u8,
    dest: u8,
    len: u8,
    body: [u8; BODY_MAX],
}

impl core::fmt::Debug for Message {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Message")
            .field("origin", &self.origin)
            .field("to", &self.to())
            .field("seq", &self.seq)
            .field("prev", &self.prev)
            .field("stamp", &self.stamp)
            .field("body", &self.body())
            .finish()
    }
}

#[cfg(feature = "defmt")]
impl defmt::Format for Message {
    fn format(&self, f: defmt::Formatter) {
        defmt::write!(
            f,
            "{}/{} to {} len={}",
            self.origin,
            self.seq,
            self.to(),
            self.len
        );
    }
}

impl core::fmt::Display for Message {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(
            f,
            "{}/{} to {:?} len={}",
            self.origin,
            self.seq,
            self.to(),
            self.len
        )
    }
}

/// What a node knows of a message by: its origin and sequence number.
pub type MessageId = (u8, u32);

impl Message {
    #[must_use]
    pub fn seq(&self) -> u32 {
        self.seq
    }

    #[must_use]
    pub fn prev(&self) -> u32 {
        self.prev
    }

    #[must_use]
    pub fn stamp(&self) -> u32 {
        self.stamp
    }

    #[must_use]
    pub fn origin(&self) -> u8 {
        self.origin
    }
}

impl Message {
    /// A message to the whole group, `body` its kind and what it holds. `None` when the body is
    /// too long or `seq` is 0.
    #[must_use]
    pub fn to_group(origin: u8, seq: u32, prev: u32, stamp: u32, body: &[u8]) -> Option<Self> {
        Self::new(origin, TO_GROUP, seq, prev, stamp, body)
    }

    /// A private message to `dest`, `plain` its kind and what it holds, sealed under the key
    /// the two members share.
    #[must_use]
    pub fn private(
        origin: u8,
        dest: u8,
        seq: u32,
        prev: u32,
        stamp: u32,
        plain: &[u8],
        key: &Key,
    ) -> Option<Self> {
        Self::sealed(origin, dest, false, seq, prev, stamp, plain, key)
    }

    /// A key message to `dest`: the key in `plain`, sealed as a private message is, then the
    /// key's `generation` in the clear, and the signature of `me`, the remover, over the record
    /// up to it. Relays check the signature against the origin's record; the generation tells
    /// them which removal it is for.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn key(
        origin: u8,
        dest: u8,
        seq: u32,
        prev: u32,
        stamp: u32,
        generation: u16,
        plain: &[u8],
        key: &Key,
        me: &Identity,
    ) -> Option<Self> {
        let mut message = Self::sealed(origin, dest, true, seq, prev, stamp, plain, key)?;
        let sealed = usize::from(message.len);
        if sealed + KEY_TAIL > BODY_MAX {
            return None;
        }
        message.body[sealed..sealed + 2].copy_from_slice(&generation.to_be_bytes());
        message.len = (sealed + 2) as u8;
        let (signed, len) = message.key_signed();
        let signature = me.sign(&[&signed[..len]]);
        message.body[sealed + 2..sealed + KEY_TAIL].copy_from_slice(&signature);
        message.len = (sealed + KEY_TAIL) as u8;
        Some(message)
    }

    /// A key message's generation, which it carries in the clear.
    #[must_use]
    pub fn generation(&self) -> Option<u16> {
        let tail = self.key_tail()?;
        Some(u16::from_be_bytes([self.body[tail], self.body[tail + 1]]))
    }

    /// Whether a key message carries the signature of the member whose public key is `public`,
    /// which must be its origin's.
    #[must_use]
    pub fn verify_key(&self, public: &[u8; PUBLIC_LEN]) -> bool {
        let Some(tail) = self.key_tail() else {
            return false;
        };
        let signature: [u8; SIGNATURE_LEN] = self.body[tail + 2..tail + KEY_TAIL]
            .try_into()
            .expect("the tail's signature");
        let mut unsigned = *self;
        unsigned.len = (tail + 2) as u8;
        let (signed, len) = unsigned.key_signed();
        verify(public, &[&signed[..len]], &signature)
    }

    /// Where a key message's tail starts: the end of its seal.
    fn key_tail(&self) -> Option<usize> {
        let tail = usize::from(self.len).checked_sub(KEY_TAIL)?;
        (self.is_key() && tail >= SIV_LEN).then_some(tail)
    }

    /// What a key message's signature covers: the record as it stands, before the signature.
    fn key_signed(&self) -> ([u8; KEY_DOMAIN.len() + FIXED_LEN + BODY_MAX], usize) {
        let mut out = [0; KEY_DOMAIN.len() + FIXED_LEN + BODY_MAX];
        out[..KEY_DOMAIN.len()].copy_from_slice(KEY_DOMAIN);
        let len = self.encode(&mut out[KEY_DOMAIN.len()..]);
        (out, KEY_DOMAIN.len() + len)
    }

    /// `plain` sealed for `dest`, bound to the record's origin, destination, key message's mark
    /// and number.
    #[allow(clippy::too_many_arguments)]
    fn sealed(
        origin: u8,
        dest: u8,
        key_message: bool,
        seq: u32,
        prev: u32,
        stamp: u32,
        plain: &[u8],
        key: &Key,
    ) -> Option<Self> {
        if dest >= IDS || plain.len() + SIV_LEN > BODY_MAX {
            return None;
        }
        let dest = dest | if key_message { KEY_MESSAGE } else { 0 };
        let mut message = Self::new(origin, dest, seq, prev, stamp, &[])?;
        message.body[SIV_LEN..SIV_LEN + plain.len()].copy_from_slice(plain);
        let associated = message.associated();
        message.len = seal::seal_bound(key, &associated, &mut message.body, plain.len()) as u8;
        Some(message)
    }

    fn new(origin: u8, dest: u8, seq: u32, prev: u32, stamp: u32, body: &[u8]) -> Option<Self> {
        if origin >= IDS || seq == 0 || body.len() > BODY_MAX {
            return None;
        }
        let mut message = Self::zeroed();
        message.seq = seq;
        message.prev = prev;
        message.stamp = stamp;
        message.origin = origin;
        message.dest = dest;
        message.len = body.len() as u8;
        message.body[..body.len()].copy_from_slice(body);
        Some(message)
    }

    #[must_use]
    pub fn to(&self) -> To {
        if self.dest & TO_GROUP != 0 {
            To::Group
        } else {
            To::Member(self.dest & ID_MASK)
        }
    }

    /// Whether it carries a new group key, which nodes keep while they keep the old key.
    #[must_use]
    pub fn is_key(&self) -> bool {
        self.dest & KEY_MESSAGE != 0
    }

    #[must_use]
    pub fn name(&self) -> MessageId {
        (self.origin, self.seq)
    }

    /// The body as carried: a group message's kind and contents, or a private one's seal.
    #[must_use]
    pub fn body(&self) -> &[u8] {
        &self.body[..usize::from(self.len)]
    }

    /// Opens a private message under the key its two members share, returning its kind and
    /// contents in `out`.
    pub fn open<'a>(
        &self,
        key: &Key,
        out: &'a mut [u8; BODY_MAX],
    ) -> Result<&'a [u8], Inauthentic> {
        let len = if self.is_key() {
            self.key_tail().ok_or(Inauthentic)?
        } else {
            usize::from(self.len)
        };
        out[..len].copy_from_slice(&self.body[..len]);
        seal::open_bound(key, &self.associated(), &mut out[..len])
    }

    /// What a private message's seal binds it to: its origin, destination and sequence number.
    fn associated(&self) -> [u8; 6] {
        let seq = self.seq.to_be_bytes();
        [self.origin, self.dest, seq[0], seq[1], seq[2], seq[3]]
    }

    /// The bytes its record takes in a packet, its type and length included.
    #[must_use]
    pub fn record_len(&self) -> usize {
        2 + FIXED_LEN + usize::from(self.len)
    }

    /// Writes the record's body and returns its length.
    pub fn encode(&self, out: &mut [u8]) -> usize {
        out[0] = self.origin;
        out[1] = self.dest;
        out[2..6].copy_from_slice(&self.seq.to_be_bytes());
        out[6..10].copy_from_slice(&self.prev.to_be_bytes());
        out[10..14].copy_from_slice(&self.stamp.to_be_bytes());
        out[FIXED_LEN..FIXED_LEN + usize::from(self.len)].copy_from_slice(self.body());
        FIXED_LEN + usize::from(self.len)
    }

    #[must_use]
    pub fn decode(record: &[u8]) -> Option<Self> {
        let fixed = record.get(..FIXED_LEN)?;
        let word =
            |at: usize| u32::from_be_bytes(fixed[at..at + 4].try_into().expect("four bytes"));
        Self::new(
            fixed[0],
            fixed[1] & (TO_GROUP | KEY_MESSAGE | ID_MASK),
            word(2),
            word(6),
            word(10),
            &record[FIXED_LEN..],
        )
    }

    /// The order a store keeps and sends messages in: oldest first, then by origin and number.
    fn order(&self) -> (u32, u8, u32) {
        (self.stamp, self.origin, self.seq)
    }

    fn is_past(&self, now: u32) -> bool {
        self.stamp.saturating_add(HORIZON_S) <= now
    }
}

/// The latest timebase second a block of sequence numbers starts from, 2100-01-01: past it, a
/// clock is taken to be wrong.
pub const LATEST_S: u32 = 4_102_444_800;

/// Whether `text` can be a message's text: 1 to [`TEXT_MAX`] printable ASCII characters.
#[must_use]
pub fn is_text(text: &[u8]) -> bool {
    (1..=TEXT_MAX).contains(&text.len()) && text.iter().all(|&c| (0x20..0x7f).contains(&c))
}

/// The key two members' private messages are sealed under: 256 bits of HKDF-SHA256 over the
/// shared secret of the X25519 keys their identities give, bound to both identities' public
/// keys. `None` for a public key that is no identity's, or a shared secret that is not
/// contributory.
#[must_use]
pub fn pairwise(me: &Identity, theirs: &[u8; PUBLIC_LEN]) -> Option<Key> {
    let shared = me.dh().diffie_hellman(&dh_public(theirs)?);
    if !shared.was_contributory() {
        return None;
    }
    let mine = me.public();
    let (low, high) = if mine <= *theirs {
        (mine, *theirs)
    } else {
        (*theirs, mine)
    };
    let mut key = [0; 32];
    Hkdf::<Sha256>::new(None, shared.as_bytes())
        .expand_multi_info(&[b"octowhere private", &low, &high], &mut key)
        .expect("32 bytes is a valid length");
    Some(Key::new(key))
}

/// The pairwise keys worked out so far, by id, each with the public key it was worked out for.
pub struct Pairwise {
    keys: [Option<([u8; PUBLIC_LEN], Key)>; IDS as usize],
}

impl Default for Pairwise {
    fn default() -> Self {
        Self {
            keys: [const { None }; IDS as usize],
        }
    }
}

impl Pairwise {
    /// The key shared with the member `id`, whose public key is `theirs`.
    pub fn key(&mut self, me: &Identity, id: u8, theirs: &[u8; PUBLIC_LEN]) -> Option<&Key> {
        let held = self.keys.get_mut(usize::from(id))?;
        if held.as_ref().is_none_or(|(public, _)| public != theirs) {
            *held = Some((*theirs, pairwise(me, theirs)?));
        }
        held.as_ref().map(|(_, key)| key)
    }
}

/// What [`Store::insert`] did with a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum Insert {
    New,
    Known,
    /// Past the horizon.
    Old,
    /// Stamped too far ahead of this node's clock.
    Ahead,
    /// The store is full of newer messages.
    Full,
}

/// Every message a node holds, with those it is to send. All zeroes is an empty store, so it
/// can be made in place on any heap.
#[derive(Zeroable)]
#[repr(C)]
pub struct Store {
    messages: [Message; CAPACITY],
    /// The places holding a message to be sent, as bits.
    unsent: [u32; CAPACITY / 32],
    /// The places holding a message this node has yet to take, as bits.
    unread: [u32; CAPACITY / 32],
    /// The places holding a message a packet of this node's own carried, as bits.
    went: [u32; CAPACITY / 32],
    /// The exclusive or of each message's hash.
    digest: u32,
}

/// 32 bits of SHA-256 over a message's origin and sequence number.
fn hash((origin, seq): MessageId) -> u32 {
    let seq = seq.to_be_bytes();
    let hash: [u8; 32] = Sha256::digest([origin, seq[0], seq[1], seq[2], seq[3]]).into();
    u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]])
}

impl Store {
    fn place(&self, (origin, seq): MessageId) -> Option<usize> {
        self.messages
            .iter()
            .position(|held| held.seq == seq && held.origin == origin)
    }

    #[must_use]
    pub fn get(&self, name: MessageId) -> Option<&Message> {
        self.place(name).map(|at| &self.messages[at])
    }

    pub fn iter(&self) -> impl Iterator<Item = &Message> {
        self.messages.iter().filter(|held| held.seq != 0)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.iter().count()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.digest == 0 && self.iter().next().is_none()
    }

    /// 32 bits that two nodes holding the same messages agree on; 0 for none.
    #[must_use]
    pub fn digest(&self) -> u32 {
        self.digest
    }

    /// Takes a message heard or made here, at `now`, the timebase second its round started at.
    /// A new one is to be sent.
    pub fn insert(&mut self, message: Message, now: u32) -> Insert {
        if message.is_past(now) {
            return Insert::Old;
        }
        if message.stamp > now.saturating_add(AHEAD_S) {
            return Insert::Ahead;
        }
        if self.place(message.name()).is_some() {
            return Insert::Known;
        }
        let at = match self.messages.iter().position(|held| held.seq == 0) {
            Some(free) => free,
            None => {
                let (oldest, held) = self
                    .messages
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, held)| held.order())
                    .expect("a full store holds messages");
                if message.order() <= held.order() {
                    return Insert::Full;
                }
                self.remove(oldest);
                oldest
            }
        };
        self.messages[at] = message;
        self.digest ^= hash(message.name());
        self.unsent[at / 32] |= 1 << (at % 32);
        Insert::New
    }

    fn remove(&mut self, at: usize) {
        self.digest ^= hash(self.messages[at].name());
        self.messages[at] = Message::zeroed();
        self.unsent[at / 32] &= !(1 << (at % 32));
        self.unread[at / 32] &= !(1 << (at % 32));
        self.went[at / 32] &= !(1 << (at % 32));
    }

    /// Drops the messages past the horizon at `now`, the timebase second a round started at,
    /// and passes each to `keep` first, which a removal's key messages need.
    pub fn expire(&mut self, now: u32, mut keep: impl FnMut(&Message)) {
        for at in 0..CAPACITY {
            let held = &self.messages[at];
            if held.seq != 0 && held.is_past(now) {
                keep(held);
                self.remove(at);
            }
        }
    }

    /// Drops the messages stamped at `since` or later, as declining a removal after its switch
    /// does. Returns how many.
    pub fn forget_since(&mut self, since: u32) -> usize {
        let mut forgotten = 0;
        for at in 0..CAPACITY {
            let held = &self.messages[at];
            if held.seq != 0 && held.stamp >= since {
                self.remove(at);
                forgotten += 1;
            }
        }
        forgotten
    }

    /// Marks a message held as one this node has yet to take, to try again.
    pub fn mark_unread(&mut self, name: MessageId) {
        if let Some(at) = self.place(name) {
            self.unread[at / 32] |= 1 << (at % 32);
        }
    }

    /// Counts a message as taken.
    pub fn read(&mut self, name: MessageId) {
        if let Some(at) = self.place(name) {
            self.unread[at / 32] &= !(1 << (at % 32));
        }
    }

    /// The first message marked unread from place `from` on, with its place.
    #[must_use]
    pub fn unread_from(&self, from: usize) -> Option<(usize, &Message)> {
        (from..CAPACITY)
            .find(|&at| self.unread[at / 32] & 1 << (at % 32) != 0)
            .map(|at| (at, &self.messages[at]))
    }

    /// Marks a message held to be sent.
    pub fn mark(&mut self, name: MessageId) {
        if let Some(at) = self.place(name) {
            self.unsent[at / 32] |= 1 << (at % 32);
        }
    }

    /// Counts a message as sent: a packet that reached this node's neighbours carried it.
    pub fn sent(&mut self, name: MessageId) {
        if let Some(at) = self.place(name) {
            self.unsent[at / 32] &= !(1 << (at % 32));
        }
    }

    /// Counts a message as sent by a packet of this node's own, after which it goes again only
    /// behind those this node never sent. A removal's switch is timed on each key message
    /// leaving the remover once.
    pub fn carried(&mut self, name: MessageId) {
        if let Some(at) = self.place(name) {
            self.unsent[at / 32] &= !(1 << (at % 32));
            self.went[at / 32] |= 1 << (at % 32);
        }
    }

    #[must_use]
    pub fn has_unsent(&self) -> bool {
        self.unsent.iter().any(|&word| word != 0)
    }

    /// The message to be sent that comes after `after` in sending order: those this node never
    /// sent before those it sends again, each oldest first.
    #[must_use]
    pub fn next_unsent(&self, after: Option<&Message>) -> Option<&Message> {
        let after = after.map(|after| {
            self.place(after.name())
                .map_or((false, after.order()), |at| self.send_order(at))
        });
        (0..CAPACITY)
            .filter(|&at| self.unsent[at / 32] & 1 << (at % 32) != 0)
            .map(|at| (self.send_order(at), at))
            .filter(|&(order, _)| after.is_none_or(|after| order > after))
            .min_by_key(|&(order, _)| order)
            .map(|(_, at)| &self.messages[at])
    }

    fn send_order(&self, at: usize) -> (bool, (u32, u8, u32)) {
        (
            self.went[at / 32] & 1 << (at % 32) != 0,
            self.messages[at].order(),
        )
    }

    /// The smallest sequence number from `origin` above `above`, with its message.
    fn next_from(&self, origin: u8, above: u32) -> Option<&Message> {
        self.iter()
            .filter(|held| held.origin == origin && held.seq > above)
            .min_by_key(|held| held.seq)
    }

    /// Writes a summary of what the store holds into `out`, as much as fits, and returns its
    /// length and the origin the next summary starts from. It holds the origins it covers as a
    /// set, then for each covered origin with messages, the origin, its oldest and newest
    /// sequence numbers, and the gaps between them, each as the number held before it and the
    /// last missing. The gap before a message that names no number before it, the first after
    /// its origin restarted, runs up to that message. A covered origin with no entry has nothing here. It starts from origin
    /// `first`, so that summaries too short for every origin take turns.
    pub fn summary(&self, out: &mut [u8], first: u8) -> (usize, u8) {
        if out.len() < 4 {
            return (0, first);
        }
        let mut covered = Ids::EMPTY;
        let mut len = 4;
        let mut next = first;
        for origin in (0..IDS).map(|at| (first + at) % IDS) {
            next = origin;
            let Some(first) = self.next_from(origin, 0) else {
                covered.insert(origin);
                continue;
            };
            let start = len;
            if len + 10 > out.len() {
                break;
            }
            out[len] = origin;
            out[len + 1..len + 5].copy_from_slice(&first.seq.to_be_bytes());
            len += 10;
            let (mut newest, mut holes) = (first.seq, 0);
            while let Some(next) = self.next_from(origin, newest) {
                // The first message after its origin restarted names no number before it, so
                // whatever the origin sent before it may be missing.
                let before = match next.prev {
                    0 => next.seq - 1,
                    prev => prev,
                };
                if before > newest && holes < HOLES_MAX && len + 8 <= out.len() {
                    out[len..len + 4].copy_from_slice(&newest.to_be_bytes());
                    out[len + 4..len + 8].copy_from_slice(&before.to_be_bytes());
                    len += 8;
                    holes += 1;
                }
                newest = next.seq;
            }
            out[start + 5..start + 9].copy_from_slice(&newest.to_be_bytes());
            out[start + 9] = holes as u8;
            covered.insert(origin);
        }
        out[..4].copy_from_slice(&covered.bits().to_le_bytes());
        // A summary that covered every origin starts the next from the same one.
        if covered == Ids::ALL {
            next = first;
        }
        (len, next)
    }

    /// Whether a neighbour's summary shows it holds the newest message from an origin that this
    /// store lacks.
    #[must_use]
    pub fn behind(&self, summary: &[u8]) -> bool {
        let mut rest = summary.get(4..).unwrap_or_default();
        while let Some(&origin) = rest.first() {
            let Some(&holes) = rest.get(9) else {
                return false;
            };
            let newest = u32::from_be_bytes(rest[5..9].try_into().expect("four bytes"));
            if self.get((origin, newest)).is_none() {
                return true;
            }
            rest = rest.get(10 + 8 * usize::from(holes)..).unwrap_or_default();
        }
        false
    }

    /// Marks to be sent every message a neighbour's summary shows it lacks.
    pub fn answer(&mut self, summary: &[u8]) {
        let Some(covered) = summary.get(..4) else {
            return;
        };
        let covered = Ids::from_bits(u32::from_le_bytes(covered.try_into().expect("four bytes")));
        let mut entries: [Option<&[u8]>; IDS as usize] = [None; IDS as usize];
        let mut rest = &summary[4..];
        while let Some(&origin) = rest.first() {
            let Some(&holes) = rest.get(9) else { break };
            let len = 10 + 8 * usize::from(holes);
            let Some(entry) = rest.get(..len) else { break };
            if let Some(slot) = entries.get_mut(usize::from(origin)) {
                *slot = Some(entry);
            }
            rest = &rest[len..];
        }
        for at in 0..CAPACITY {
            let held = &self.messages[at];
            if held.seq == 0 || !covered.contains(held.origin) {
                continue;
            }
            if lacks(entries[usize::from(held.origin)], held.seq) {
                self.unsent[at / 32] |= 1 << (at % 32);
            }
        }
    }
}

/// Whether a summary's entry for an origin shows its sender lacks `seq`.
fn lacks(entry: Option<&[u8]>, seq: u32) -> bool {
    let Some(entry) = entry else {
        return true;
    };
    let word = |at: usize| u32::from_be_bytes(entry[at..at + 4].try_into().expect("four bytes"));
    let (oldest, newest) = (word(1), word(5));
    if seq < oldest || seq > newest {
        return true;
    }
    (0..usize::from(entry[9])).any(|hole| {
        let at = 10 + 8 * hole;
        seq > word(at) && seq <= word(at + 4)
    })
}

/// Once no message new to a node has arrived for this long, a neighbour whose last packet that
/// brought one still held more is asked for the rest: a flood's messages come a relay's rest
/// apart, a few seconds.
pub const SETTLE_US: i64 = 10_000_000;

/// Which neighbours' messages differ from this node's, and whether a summary is to go out.
#[derive(Clone, Debug, Default)]
pub struct Summaries {
    mismatched: Mismatches,
    /// The neighbours whose last packet brought this node a message and left the stores
    /// differing: they held more than they gave.
    owed: Ids,
    pending: bool,
    /// The origin the next summary starts from.
    next: u8,
}

impl Summaries {
    /// Takes the messages digest a packet from `sender`, started at `at` on its timebase,
    /// carried, 0 for none, as an empty store has, and answers the summary it carried by marking
    /// what `store` holds and the sender lacks to send, where the two stores differ. `fed` says
    /// whether the packet brought this node a message new to it.
    pub fn answer(
        &mut self,
        store: &mut Store,
        sender: u8,
        theirs: u32,
        summary: Option<&[u8]>,
        (at, fed): (i64, bool),
    ) {
        let ours = store.digest();
        if theirs == ours {
            self.owed.remove(sender);
        } else if fed {
            self.owed.insert(sender);
        }
        if self.mismatched.count(sender, theirs == ours || fed, at) {
            self.pending = true;
        }
        if let Some(summary) = summary
            && theirs != ours
        {
            store.answer(summary);
            // No gap shows a lost message that was the last of its origin's so far.
            if store.behind(summary) {
                self.pending = true;
            }
        }
    }

    /// Makes a summary due: this node took a message whose origin's one before it, which it
    /// names, it does not hold.
    pub fn lacking(&mut self) {
        self.pending = true;
    }

    /// Takes it that no message new to this node has arrived for [`SETTLE_US`]: a summary is due
    /// if a neighbour still owes it. Returns whether one is.
    pub fn settled(&mut self) -> bool {
        if self.owed.is_empty() {
            return false;
        }
        self.owed = Ids::EMPTY;
        self.pending = true;
        true
    }

    #[must_use]
    pub fn pending(&self) -> bool {
        self.pending
    }

    /// The origin the next summary starts from.
    #[must_use]
    pub fn first(&self) -> u8 {
        self.next
    }

    /// Takes the summary as sent, and `next` as the origin the following one starts from.
    pub fn sent(&mut self, next: u8) {
        self.pending = false;
        self.next = next % IDS;
    }
}

/// This device's sequence numbers. Every number below the block end stored last may have
/// been used, so a restart starts above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sequence {
    next: u32,
    reserved: u32,
    last: u32,
}

impl Sequence {
    /// From the block end stored last, or none.
    #[must_use]
    pub fn new(stored: Option<u32>) -> Self {
        let start = stored.unwrap_or(1).max(1);
        Self {
            next: start,
            reserved: start,
            last: 0,
        }
    }

    /// The block to store before `count` more numbers can be taken, when the one held has fewer,
    /// at timebase second `now`: where it starts and the end to store. A new block starts no
    /// lower than `now`, so a device that takes a freed id starts above every number its last
    /// holder used, as long as that one sent fewer than one message a second. A clock set past
    /// [`LATEST_S`] counts as that, so that it cannot spend the numbers left.
    #[must_use]
    pub fn to_reserve(&self, count: u32, now: u32) -> Option<(u32, u32)> {
        if self.reserved - self.next >= count {
            return None;
        }
        // Numbers left in the block held are used first; a fresh block may start higher.
        let start = if self.next == self.reserved {
            self.next.max(now.min(LATEST_S))
        } else {
            self.next
        };
        let end = start.saturating_add(count.div_ceil(BLOCK).max(1) * BLOCK);
        Some((start, end))
    }

    /// Takes up the block [`Sequence::to_reserve`] gave, once its end is stored.
    pub fn reserved(&mut self, (start, end): (u32, u32)) {
        if end <= self.reserved {
            return;
        }
        if self.next == self.reserved {
            self.next = start.max(self.next);
        }
        self.reserved = end;
    }

    /// The next number and the one before it, 0 for none this run, or `None` until a block is
    /// stored.
    pub fn take(&mut self) -> Option<(u32, u32)> {
        if self.next >= self.reserved {
            return None;
        }
        let (seq, prev) = (self.next, self.last);
        self.next += 1;
        self.last = seq;
        Some((seq, prev))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::boxed::Box;

    use super::*;
    use crate::members::MISMATCH_US;
    use crate::members::tests::key;
    use crate::members::tests::key as key_of;

    const NOW: u32 = 1_790_000_000;

    fn store() -> Box<Store> {
        Box::new(Store::zeroed())
    }

    fn text(origin: u8, seq: u32, prev: u32, stamp: u32) -> Message {
        Message::to_group(origin, seq, prev, stamp, &[kind::TEXT, b'h', b'i']).unwrap()
    }

    #[test]
    fn a_message_reads_back_as_it_was_written() {
        let key = Key::new([4; 32]);
        for message in [
            text(3, 7, 6, NOW),
            Message::private(2, 9, 70, 0, NOW, &[kind::TEXT; 48], &key).unwrap(),
            Message::key(2, 9, 71, 70, NOW, 4, &[kind::KEY; 48], &key, &key_of(2)).unwrap(),
        ] {
            let mut out = [0; FIXED_LEN + BODY_MAX];
            let len = message.encode(&mut out);
            assert_eq!(len + 2, message.record_len());
            assert_eq!(Message::decode(&out[..len]), Some(message));
        }
        let private = Message::private(2, 9, 70, 0, NOW, b"\x01secret", &key).unwrap();
        assert_eq!(private.to(), To::Member(9));
        assert!(!private.is_key());
        assert_eq!(private.generation(), None);
        assert!(!text(3, 7, 6, NOW).is_key());
        assert_eq!(text(3, 7, 6, NOW).to(), To::Group);
        assert!(
            Message::to_group(3, 0, 0, NOW, b"x").is_none(),
            "0 is no number"
        );
        assert!(Message::to_group(32, 1, 0, NOW, b"x").is_none());
    }

    #[test]
    fn a_key_message_carries_its_generation_and_its_removers_signature() {
        let (remover, dest) = (key(1), key(2));
        let shared = pairwise(&remover, &dest.public()).unwrap();
        let plain = [kind::KEY; 48];
        let message = Message::key(1, 2, 9, 8, NOW, 5, &plain, &shared, &remover).unwrap();
        assert!(message.is_key());
        assert_eq!(message.to(), To::Member(2));
        assert_eq!(message.generation(), Some(5));
        assert!(message.verify_key(&remover.public()));
        assert!(!message.verify_key(&dest.public()), "another member's key");
        let mut out = [0; BODY_MAX];
        assert_eq!(message.open(&shared, &mut out), Ok(&plain[..]));
        let mut moved = message;
        moved.stamp += 1;
        assert!(!moved.verify_key(&remover.public()), "bound to its record");
        let mut regenerated = message;
        let tail = usize::from(regenerated.len) - KEY_TAIL;
        regenerated.body[tail + 1] ^= 1;
        assert!(!regenerated.verify_key(&remover.public()));
        assert_eq!(
            regenerated.open(&shared, &mut out),
            Ok(&plain[..]),
            "the seal is apart"
        );
    }

    #[test]
    fn a_private_message_opens_only_for_its_pair_and_unaltered() {
        let (a, b, c) = (key(1), key(2), key(3));
        let public = |identity: &Identity| identity.public();
        let ab = pairwise(&a, &public(&b)).unwrap();
        assert!(
            pairwise(&b, &public(&a)).unwrap() == ab,
            "both ends work out the same key"
        );
        let message = Message::private(1, 2, 5, 4, NOW, b"\x01meet at the car", &ab).unwrap();
        let mut out = [0; BODY_MAX];
        assert_eq!(message.open(&ab, &mut out), Ok(&b"\x01meet at the car"[..]));
        let ac = pairwise(&a, &public(&c)).unwrap();
        assert_eq!(message.open(&ac, &mut out), Err(Inauthentic));
        let mut moved = message;
        moved.seq = 6;
        assert_eq!(
            moved.open(&ab, &mut out),
            Err(Inauthentic),
            "bound to its number"
        );
        let mut readdressed = message;
        readdressed.dest = 3;
        assert_eq!(readdressed.open(&ab, &mut out), Err(Inauthentic));
        assert!(pairwise(&a, &[0; 32]).is_none(), "not contributory");
    }

    #[test]
    fn text_is_printable_ascii_up_to_160() {
        assert!(is_text(b"Meet at the car park ~ 5 min"));
        assert!(is_text(&[b'a'; TEXT_MAX]));
        assert!(!is_text(&[b'a'; TEXT_MAX + 1]));
        assert!(!is_text(b""));
        assert!(!is_text("caf\u{e9}".as_bytes()));
        assert!(!is_text(b"line\nbreak"));
    }

    #[test]
    fn a_store_takes_each_message_once_within_the_horizon() {
        let mut s = store();
        assert_eq!(s.digest(), 0);
        assert_eq!(s.insert(text(1, 1, 0, NOW), NOW), Insert::New);
        assert_eq!(s.insert(text(1, 1, 0, NOW), NOW), Insert::Known);
        assert_eq!(s.insert(text(1, 2, 1, NOW - HORIZON_S), NOW), Insert::Old);
        assert_eq!(
            s.insert(text(1, 3, 2, NOW + AHEAD_S + 1), NOW),
            Insert::Ahead
        );
        assert_eq!(s.len(), 1);
        assert_ne!(s.digest(), 0);
        let mut kept = 0;
        s.expire(NOW + HORIZON_S - 1, |_| kept += 1);
        assert_eq!((s.len(), kept), (1, 0));
        s.expire(NOW + HORIZON_S, |_| kept += 1);
        assert_eq!((s.len(), kept), (0, 1));
        assert_eq!(s.digest(), 0);
    }

    #[test]
    fn stores_holding_the_same_messages_agree_whatever_the_order() {
        let (mut a, mut b) = (store(), store());
        for message in [
            text(1, 1, 0, NOW),
            text(2, 9, 0, NOW + 5),
            text(1, 2, 1, NOW + 9),
        ] {
            a.insert(message, NOW);
        }
        for message in [
            text(1, 2, 1, NOW + 9),
            text(1, 1, 0, NOW),
            text(2, 9, 0, NOW + 5),
        ] {
            b.insert(message, NOW);
        }
        assert_eq!(a.digest(), b.digest());
        b.insert(text(3, 1, 0, NOW), NOW);
        assert_ne!(a.digest(), b.digest());
    }

    #[test]
    fn a_full_store_keeps_the_newest() {
        let mut s = store();
        for seq in 1..=CAPACITY as u32 {
            assert_eq!(s.insert(text(1, seq, seq - 1, NOW + seq), NOW), Insert::New);
        }
        assert_eq!(s.insert(text(2, 1, 0, NOW), NOW), Insert::Full);
        assert_eq!(s.insert(text(2, 1, 0, NOW + 500), NOW), Insert::New);
        assert!(s.get((1, 1)).is_none(), "the oldest went");
        assert_eq!(s.len(), CAPACITY);
    }

    #[test]
    fn messages_go_out_oldest_first_and_once() {
        let mut s = store();
        s.insert(text(2, 1, 0, NOW + 9), NOW);
        s.insert(text(1, 1, 0, NOW), NOW);
        s.insert(text(1, 2, 1, NOW + 5), NOW);
        let first = *s.next_unsent(None).unwrap();
        assert_eq!(first.name(), (1, 1));
        let second = *s.next_unsent(Some(&first)).unwrap();
        assert_eq!(second.name(), (1, 2));
        s.sent(first.name());
        s.sent(second.name());
        assert_eq!(s.next_unsent(None).unwrap().name(), (2, 1));
        s.sent((2, 1));
        assert!(!s.has_unsent());
        s.mark((1, 2));
        assert_eq!(s.next_unsent(None).unwrap().name(), (1, 2));
    }

    #[test]
    fn a_message_sent_again_waits_behind_those_never_sent() {
        let mut s = store();
        s.insert(text(1, 1, 0, NOW), NOW);
        s.carried((1, 1));
        s.insert(text(1, 2, 1, NOW + 5), NOW);
        s.mark((1, 1));
        let first = *s.next_unsent(None).unwrap();
        assert_eq!(first.name(), (1, 2));
        assert_eq!(s.next_unsent(Some(&first)).unwrap().name(), (1, 1));
        s.sent((1, 2));
        s.mark((1, 2));
        assert_eq!(
            s.next_unsent(None).unwrap().name(),
            (1, 2),
            "a neighbour's packet that carried it is not this node's"
        );
    }

    /// Fills `a` with `held` from origin 4, numbered and chained as `chain` gives them, and has
    /// a store holding all of `chain` answer its summary.
    fn answered(chain: &[(u32, u32)], held: &[u32]) -> std::vec::Vec<u32> {
        let (mut a, mut b) = (store(), store());
        for &(seq, prev) in chain {
            b.insert(text(4, seq, prev, NOW + seq), NOW);
            if held.contains(&seq) {
                a.insert(text(4, seq, prev, NOW + seq), NOW);
            }
        }
        a.insert(text(7, 1, 0, NOW), NOW);
        b.insert(text(7, 1, 0, NOW), NOW);
        for &seq in chain.iter().map(|(seq, _)| seq) {
            b.sent((4, seq));
        }
        b.sent((7, 1));
        let mut summary = [0; 253];
        let (len, _) = a.summary(&mut summary, 0);
        b.answer(&summary[..len]);
        let mut sent = std::vec::Vec::new();
        let mut after = None;
        while let Some(next) = b.next_unsent(after.as_ref()) {
            sent.push(next.seq);
            after = Some(*next);
        }
        sent
    }

    #[test]
    fn a_summary_shows_a_store_behind_on_an_origin_s_newest() {
        let (mut ahead, mut behind) = (store(), store());
        for seq in 1..=3 {
            ahead.insert(text(4, seq, seq - 1, NOW + seq), NOW);
            if seq < 3 {
                behind.insert(text(4, seq, seq - 1, NOW + seq), NOW);
            }
        }
        let mut summary = [0; 253];
        let (len, _) = ahead.summary(&mut summary, 0);
        assert!(behind.behind(&summary[..len]));
        assert!(!ahead.behind(&summary[..len]));
        let (len, _) = behind.summary(&mut summary, 0);
        assert!(!ahead.behind(&summary[..len]), "ahead is not behind");
    }

    #[test]
    fn a_summary_brings_what_its_sender_lacks() {
        // Numbers skip at a restart: 3 follows nothing known, 70 follows 3.
        let chain = [
            (1, 0),
            (2, 1),
            (3, 2),
            (64, 0),
            (65, 64),
            (66, 65),
            (70, 66),
        ];
        assert_eq!(answered(&chain, &[1, 2, 3, 64, 65, 66, 70]), [0u32; 0]);
        assert_eq!(
            answered(&chain, &[2, 3, 64, 65, 66, 70]),
            [1],
            "before its oldest"
        );
        assert_eq!(
            answered(&chain, &[1, 2, 3, 64]),
            [65, 66, 70],
            "after its newest"
        );
        assert_eq!(
            answered(&chain, &[1, 2, 3, 64, 70]),
            [65, 66],
            "a gap the chain shows"
        );
        assert_eq!(
            answered(&chain, &[1, 2, 64, 65, 66, 70]),
            [3],
            "the last before a restart"
        );
        assert_eq!(answered(&chain, &[]), [1, 2, 3, 64, 65, 66, 70]);
    }

    #[test]
    fn summaries_too_short_for_every_origin_take_turns() {
        let mut a = store();
        for origin in 0..IDS {
            a.insert(text(origin, 1, 0, NOW), NOW);
        }
        let mut summary = [0; 60];
        let (len, next) = a.summary(&mut summary, 0);
        let covered = u32::from_le_bytes(summary[..4].try_into().unwrap());
        assert_eq!(covered, 0b11111, "five entries of ten bytes fit");
        assert_eq!((len, next), (54, 5));
        let mut b = store();
        b.insert(text(30, 1, 0, NOW), NOW);
        b.sent((30, 1));
        b.answer(&summary[..len]);
        assert!(!b.has_unsent(), "nothing is known of origin 30's");

        let (len, next) = a.summary(&mut summary, 29);
        let covered = u32::from_le_bytes(summary[..4].try_into().unwrap());
        assert_eq!(covered, 1 << 29 | 1 << 30 | 1 << 31 | 1 | 1 << 1);
        assert_eq!(next, 2, "it wraps round");
        b.answer(&summary[..len]);
        assert!(!b.has_unsent(), "a holds 30/1 too");

        let mut small = store();
        small.insert(text(3, 1, 0, NOW), NOW);
        let (_, next) = small.summary(&mut [0; 60], 7);
        assert_eq!(
            next, 7,
            "a summary of everything starts the next at the same origin"
        );
    }

    #[test]
    fn a_neighbour_differing_for_a_round_gets_a_summary() {
        let mut s = store();
        s.insert(text(1, 1, 0, NOW), NOW);
        let ours = s.digest();
        let mut summaries = Summaries::default();
        summaries.answer(&mut s, 3, ours, None, (0, false));
        summaries.answer(&mut s, 3, ours ^ 1, None, (MISMATCH_US - 1, false));
        assert!(!summaries.pending(), "within a round of agreeing");
        summaries.answer(&mut s, 3, ours ^ 1, None, (MISMATCH_US, true));
        summaries.answer(&mut s, 3, ours ^ 1, None, (2 * MISMATCH_US - 1, false));
        assert!(
            !summaries.pending(),
            "a packet that brought a message starts the count again"
        );
        summaries.answer(&mut s, 3, ours ^ 1, None, (2 * MISMATCH_US, false));
        assert!(
            summaries.pending(),
            "a round past the last that brought one"
        );
        summaries.sent(0);
        assert!(!summaries.pending());
    }

    #[test]
    fn a_summary_is_answered_only_where_stores_differ() {
        let mut s = store();
        s.insert(text(1, 1, 0, NOW), NOW);
        s.sent((1, 1));
        let ours = s.digest();
        let mut summaries = Summaries::default();
        let empty = [0xff, 0xff, 0xff, 0xff];
        summaries.answer(&mut s, 3, ours, Some(&empty), (0, false));
        assert!(!s.has_unsent());
        summaries.answer(&mut s, 3, 0, Some(&empty), (0, false));
        assert!(s.has_unsent());
    }

    #[test]
    fn sequence_numbers_wait_for_their_block_and_skip_it_at_a_restart() {
        let mut sequence = Sequence::new(None);
        assert_eq!(sequence.take(), None);
        assert_eq!(sequence.to_reserve(1, 0), Some((1, 1 + BLOCK)));
        sequence.reserved((1, 1 + BLOCK));
        assert_eq!(sequence.take(), Some((1, 0)));
        assert_eq!(sequence.take(), Some((2, 1)));
        assert_eq!(sequence.to_reserve(1, 0), None);
        assert_eq!(
            sequence.to_reserve(BLOCK, 0),
            Some((3, 3 + BLOCK)),
            "what the block holds is used first"
        );
        for _ in 3..=BLOCK {
            sequence.take().unwrap();
        }
        assert_eq!(sequence.take(), None);
        assert_eq!(sequence.to_reserve(1, 0), Some((1 + BLOCK, 1 + 2 * BLOCK)));

        let mut restarted = Sequence::new(Some(1 + BLOCK));
        assert_eq!(restarted.take(), None);
        let block = restarted.to_reserve(1, 0).unwrap();
        restarted.reserved(block);
        assert_eq!(restarted.take(), Some((1 + BLOCK, 0)));
    }

    #[test]
    fn a_fresh_block_starts_at_the_clock() {
        let now = 1_790_000_000;
        let mut sequence = Sequence::new(Some(65));
        let block = sequence.to_reserve(1, now).unwrap();
        assert_eq!(block, (now, now + BLOCK));
        sequence.reserved(block);
        assert_eq!(sequence.take(), Some((now, 0)));
        assert_eq!(sequence.take(), Some((now + 1, now)));
        // Thirty-one key messages want one block; seventy want two.
        let mut fresh = Sequence::new(None);
        assert_eq!(fresh.to_reserve(70, 0), Some((1, 1 + 2 * BLOCK)));
        fresh.reserved((1, 1 + 2 * BLOCK));
        assert!((0..70).all(|_| fresh.take().is_some()));
    }

    #[test]
    fn a_message_marked_unread_is_found_until_read_or_gone() {
        let mut held = store();
        held.insert(text(1, 5, 0, NOW), NOW);
        held.insert(text(2, 7, 0, NOW), NOW);
        held.mark_unread((2, 7));
        let (at, message) = held.unread_from(0).unwrap();
        assert_eq!(message.name(), (2, 7));
        assert!(held.unread_from(at + 1).is_none());
        held.read((2, 7));
        assert!(held.unread_from(0).is_none());
        held.mark_unread((1, 5));
        held.expire(NOW + HORIZON_S, |_| {});
        assert!(held.unread_from(0).is_none(), "past the horizon");
    }

    #[test]
    fn a_clock_far_ahead_leaves_numbers_to_take() {
        let mut sequence = Sequence::new(Some(65));
        let block = sequence.to_reserve(1, u32::MAX - 50).unwrap();
        assert_eq!(block, (LATEST_S, LATEST_S + BLOCK));
        sequence.reserved(block);
        assert!((0..BLOCK).all(|_| sequence.take().is_some()));
        let next = sequence.to_reserve(1, u32::MAX - 50).unwrap();
        assert_eq!(next, (LATEST_S + BLOCK, LATEST_S + 2 * BLOCK));
    }

    #[test]
    fn declining_a_removal_after_its_switch_forgets_the_messages_since() {
        let mut held = store();
        held.insert(text(1, 5, 0, NOW - 10), NOW);
        held.insert(text(2, 7, 0, NOW), NOW);
        assert_eq!(held.forget_since(NOW), 1);
        assert!(held.get((1, 5)).is_some());
        assert!(held.get((2, 7)).is_none());
        let mut before = store();
        before.insert(text(1, 5, 0, NOW - 10), NOW);
        assert_eq!(held.digest(), before.digest());
    }
}
