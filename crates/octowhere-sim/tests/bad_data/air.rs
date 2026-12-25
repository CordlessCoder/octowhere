//! A member that sends whatever it likes, and packets damaged on the way.

use std::{cell::RefCell, rc::Rc};

use crate::{
    random::{Random, runs},
    screens::Screens,
};
use octowhere_mesh::{
    IDS,
    identity::SIGNATURE_LEN,
    members::{Gone, Member, Name, RECORD_MAX_LEN, Slot},
    messages::{self, Message, kind},
    packet::{Builder, Header, MAX_PACKET, MAX_PLAIN, Source, Timebase, record},
    pair::Identity,
    rekey::{NewKey, OnKey, key_fingerprint},
    schedule::{ROUND_US, round_at},
    seal::{self, Key, SIV_LEN},
};
use octowhere_node::{Command, view::Text};
use octowhere_sim::{Config, Link, Sim, UTC0_S, grouped};

/// The id of the member that sends what it likes, a radio with no node behind it.
const FAULTY: u8 = 2;

/// Two nodes of a group of three, the first with its screens, and the third member's radio.
struct Stand {
    sim: Rc<RefCell<Sim>>,
    screens: Screens,
    radio: usize,
    channel: (u32, u8),
    faulty: Identity,
    seq: u32,
    random: Random,
}

impl Stand {
    fn new(seed: u64) -> Self {
        let mut sim = Sim::new(seed);
        sim.record(true);
        let mut starts = grouped(3, UTC0_S as u32 - 3_600);
        let faulty = starts.pop().expect("the third member").me;
        for start in starts {
            sim.add(start, Config::default());
        }
        let radio = sim.add_radio();
        sim.link_all(Link::default());
        let met = sim.run_while_not(60 * 60, |sim| {
            sim.count(0, "heard id=1 ") >= 1 && sim.count(1, "heard id=0 ") >= 1
        });
        assert!(met, "the nodes met");
        let channel = sim.recorded().last().expect("the nodes sent").channel;
        let sim = Rc::new(RefCell::new(sim));
        let screens = Screens::new(&sim, 0);
        Self {
            sim,
            screens,
            radio,
            channel,
            faulty,
            seq: 0,
            random: Random::new(seed),
        }
    }

    fn key(&self) -> Option<(Key, u16)> {
        self.sim.borrow().key(0)
    }

    fn utc(&self) -> u32 {
        (self.sim.borrow().utc_us() / 1_000_000) as u32
    }

    /// Sends `records` in a packet under the group's key.
    fn send(&mut self, records: &[u8]) {
        let Some((key, _)) = self.key() else {
            return;
        };
        let near = self.utc();
        let random = &mut self.random;
        let odd = random.one_in(8);
        let root = random.below(IDS as usize) as u8;
        let header = Header {
            sender: if odd { root } else { FAULTY },
            timebase: Timebase {
                source: random.pick(&[Source::Gps, Source::Node(root), Source::Boot(root)]),
                hops: random.below(32) as u8,
            },
            base: if odd { random.word(near) } else { near },
        };
        let mut packet = [0; MAX_PACKET];
        let header_len = Builder::new(&mut packet[SIV_LEN..], &header).finish();
        let len = records.len().min(MAX_PLAIN - header_len);
        let at = SIV_LEN + header_len;
        packet[at..at + len].copy_from_slice(&records[..len]);
        let sealed = seal::seal(&key, &mut packet, header_len + len);
        self.transmit(&packet[..sealed]);
    }

    fn transmit(&self, bytes: &[u8]) {
        (self.sim.borrow()).transmit(self.radio, bytes, self.channel);
    }

    /// Appends a record of any kind, its fields at random but mostly in their form.
    fn put_any(&mut self, out: &mut Vec<u8>) {
        let near = self.utc();
        let random = &mut self.random;
        let id = if random.one_in(3) {
            random.byte()
        } else {
            FAULTY
        };
        let (kind, mut body) = match random.below(9) {
            0 => (random.byte(), random.bytes(80)),
            1 => (
                random.pick(&[
                    record::NEIGHBOURS,
                    record::MEMBERS,
                    record::REQUEST,
                    record::MESSAGES,
                ]),
                random.word(near).to_le_bytes().to_vec(),
            ),
            2 => (record::POSITIONS, random.bytes(60)),
            3 => (record::SUMMARY, random.bytes(100)),
            4 => {
                let member = self.member(id, near);
                let mut body = [0; RECORD_MAX_LEN];
                let len = member.encode(id, &mut body);
                (record::MEMBER, body[..len].to_vec())
            }
            5 => {
                let mut gone = Gone::unsigned(self.faulty.public(), random.word(near));
                gone.sign(id, &self.faulty);
                let mut body = [0; RECORD_MAX_LEN];
                let len = Slot::Gone(gone).encode(id, &mut body);
                (record::GONE, body[..len].to_vec())
            }
            6 => {
                let Some((key, generation)) = self.key() else {
                    return;
                };
                let generation = generation.wrapping_add(self.random.below(3) as u16);
                let mut body = [0; octowhere_mesh::rekey::ON_KEY_LEN];
                OnKey::new(id, generation, &key, &self.faulty).encode(&mut body);
                (record::ON_KEY, body.to_vec())
            }
            _ => {
                let Some(message) = self.message(near) else {
                    return;
                };
                let mut body = [0; MAX_PACKET];
                let len = message.encode(&mut body);
                (record::MESSAGE, body[..len].to_vec())
            }
        };
        if self.random.one_in(10) {
            self.random.damage(&mut body);
        }
        body.truncate(255);
        out.extend([kind, body.len() as u8]);
        out.extend(body);
    }

    fn member(&mut self, id: u8, near: u32) -> Member {
        let random = &mut self.random;
        let name: Vec<u8> = (0..=random.below(16))
            .map(|_| b' ' + random.below(95) as u8)
            .collect();
        let mut member = Member {
            public: self.faulty.public(),
            joined: random.word(near),
            changed: random.word(near),
            mac: self.faulty.mac,
            name: Name::new(&name).unwrap_or(self.faulty.name),
            signature: [0; SIGNATURE_LEN],
        };
        member.sign(id, &self.faulty);
        member
    }

    /// A message from the faulty member, to the group or to a node.
    fn message(&mut self, near: u32) -> Option<Message> {
        let random = &mut self.random;
        let prev = self.seq;
        self.seq += 1 + u32::from(random.one_in(4));
        let (seq, prev) = if random.one_in(12) {
            (random.word(self.seq), random.word(prev))
        } else {
            (self.seq, prev)
        };
        let stamp = if random.one_in(6) {
            random.word(near)
        } else {
            near
        };
        let mut body = vec![random.pick(&[
            kind::TEXT,
            kind::TEXT,
            kind::ACK,
            kind::KEY,
            kind::REMOVED,
            kind::HELP,
            kind::HELP_OVER,
            99,
        ])];
        match body[0] {
            kind::TEXT if random.one_in(2) => {
                let characters = ['A', ' ', 'é', '€', '😀', '\n', '\0', '\u{202E}'];
                let mut text = String::new();
                while text.len() < 150 && !random.one_in(60) {
                    text.push(random.pick(&characters));
                }
                body.extend(text.as_bytes());
            }
            kind::ACK => body.extend(random.word(near % 64).to_be_bytes()),
            kind::KEY => {}
            _ => body.extend(random.bytes(messages::TEXT_MAX)),
        }
        if random.one_in(3) && body[0] != kind::KEY {
            return Message::to_group(FAULTY, seq, prev, stamp, &body);
        }
        let dest = random.below(2) as u8;
        let (theirs, group_key, generation) = {
            let sim = self.sim.borrow();
            let (key, generation) = sim.key(0)?;
            let theirs = grouped(3, 0).swap_remove(usize::from(dest)).me.public();
            (theirs, key, generation)
        };
        let key = messages::pairwise(&self.faulty, &theirs)?;
        if body[0] != kind::KEY {
            return Message::private(FAULTY, dest, seq, prev, stamp, &body, &key);
        }
        let random = &mut self.random;
        let round = near / 45;
        let generation = generation.wrapping_add(random.below(3) as u16);
        let removed = random.below(4) as u8;
        let new = NewKey {
            key: Key::new(random.array()),
            generation,
            switch: random.word(round + 20),
            removed,
            fingerprint: random.array(),
            follows: key_fingerprint(&group_key),
        };
        let mut plain = new.encode().to_vec();
        if random.one_in(4) {
            random.damage(&mut plain);
            plain.truncate(messages::TEXT_MAX);
        }
        Message::key(
            FAULTY,
            dest,
            seq,
            prev,
            stamp,
            generation,
            &plain,
            &key,
            &self.faulty,
        )
    }

    /// A packet of any sort: records in their form, noise under the key, a recorded one
    /// damaged under the key or outside it, or noise.
    fn send_any(&mut self) {
        match self.random.below(10) {
            0 => {
                let noise = self.random.bytes(MAX_PLAIN);
                self.send(&noise);
            }
            1 => {
                let noise = self.random.bytes(MAX_PACKET);
                self.transmit(&noise);
            }
            2 | 3 => {
                let recorded = self.sim.borrow().take_recorded();
                let Some(sent) = recorded.last() else {
                    return;
                };
                let mut bytes = sent.bytes.clone();
                let opened = self
                    .key()
                    .and_then(|(key, _)| Some((seal::open(&key, &mut bytes).ok()?.to_vec(), key)));
                let mut packet = sent.bytes.clone();
                match opened {
                    Some((mut plain, key)) if self.random.one_in(2) => {
                        self.random.damage(&mut plain);
                        plain.truncate(MAX_PLAIN);
                        packet = vec![0; SIV_LEN + plain.len()];
                        packet[SIV_LEN..].copy_from_slice(&plain);
                        seal::seal(&key, &mut packet, plain.len());
                    }
                    _ => self.random.damage(&mut packet),
                }
                packet.truncate(MAX_PACKET);
                self.transmit(&packet);
            }
            _ => {
                let mut records = Vec::new();
                for _ in 0..=self.random.below(4) {
                    self.put_any(&mut records);
                }
                self.send(&records);
            }
        }
    }

    /// Something either node's user does.
    fn command_any(&mut self) {
        let random = &mut self.random;
        let command = match random.below(8) {
            0 => Command::Help,
            1 => Command::HelpOver,
            2 => Command::Keep(random.below(4) as u8),
            3 => Command::Remove(FAULTY),
            4 => Command::Phantom,
            5 => Command::Rename(Name::new(b"Renamed").expect("a name")),
            _ => Command::Send {
                to: random.pick(&[None, Some(0), Some(1), Some(FAULTY)]),
                text: Text::new(b"Meet at the gate").expect("it fits"),
            },
        };
        self.sim.borrow().command(random.below(2), command);
    }
}

#[test]
fn nothing_a_member_sends_stops_a_node_or_its_screens() {
    runs(6, |seed| {
        let mut stand = Stand::new(seed);
        for _ in 0..12 {
            let round = round_at(stand.sim.borrow().utc_us()) + 1;
            let start = (round * ROUND_US - UTC0_S * 1_000_000) as u64;
            stand.screens.run_to(start);
            for _ in 0..10 {
                stand.send_any();
            }
            if stand.random.one_in(3) {
                stand.command_any();
            }
            for _ in 0..4 {
                stand.screens.touch(&mut stand.random);
            }
            stand.screens.read_messages(&mut stand.random);
            if stand.random.one_in(8) {
                let node = stand.random.below(2);
                stand.sim.borrow_mut().restart(node);
            }
        }
        let sim = stand.sim.borrow();
        let heard = sim.count(0, "heard id=2 ");
        assert!(heard >= 10, "node 0 took {heard} of the packets");
    });
}
