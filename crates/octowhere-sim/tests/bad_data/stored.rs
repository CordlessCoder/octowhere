//! Records read back from the flash damaged, cut short, missing, or older than the others.

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use octowhere_mesh::{
    IDS,
    members::{Group, Name, RECORD_MAX_LEN, STORED_HEADER_LEN, Slot, decode_stored_header},
    pair::Identity,
    rekey::{self, Rekey},
};
use octowhere_node::{Command, KeptRow, Start, notes, notes::Notes, view::Text};
use octowhere_sim::{Config, Link, Sim, UTC0_S, grouped};

use crate::{
    random::{Random, runs},
    screens::Screens,
};

const MAC: [u8; 6] = [0x02, 0, 0, 0, 0, 0];

/// A node's records by key, as the firmware's settings store writes them, less the byte that
/// says their layout.
type Rows = BTreeMap<String, Vec<u8>>;

fn save(start: &Start) -> Rows {
    let mut rows = Rows::new();
    let mut put = |key: &str, value: &[u8]| rows.insert(key.to_owned(), value.to_vec());
    put("identity", &start.me.seed());
    put("name", start.me.name.as_bytes());
    if let Some(sequence) = start.sequence {
        put("sequence", &sequence.to_le_bytes());
    }
    if let Some(group) = &start.group {
        let mut header = [0; STORED_HEADER_LEN];
        group.encode_stored_header(&mut header);
        put("group", &header);
        for id in 0..IDS {
            if let Some(slot) = group.slot(id) {
                let mut record = [0; RECORD_MAX_LEN];
                let len = slot.encode(id, &mut record);
                put(&format!("group.member.{id:02}"), &record[..len]);
            }
        }
    }
    if let Some(rekey) = &start.rekey {
        let mut out = [0; rekey::STORED_MAX];
        let len = rekey.encode(&mut out);
        put("group.rekey", &out[..len]);
    }
    for (id, row) in start.kept.iter().enumerate() {
        if let Some(row) = row {
            put(&format!("group.kept.{id:02}"), row);
        }
    }
    if let Some(notes) = &start.notes {
        let mut out = [0; notes::STORED_MAX];
        let len = notes.encode(&mut out);
        put("group.notes", &out[..len]);
    }
    rows
}

/// Reads the records as the firmware's settings store does.
fn load(rows: &Rows) -> Start {
    let get = |key: &str| rows.get(key).map(Vec::as_slice);
    let seed = get("identity").and_then(|seed| seed.try_into().ok());
    let name = get("name").and_then(Name::new);
    let group = get("group").and_then(|header| {
        let mut slots = [None; IDS as usize];
        for id in 0..IDS {
            slots[usize::from(id)] = get(&format!("group.member.{id:02}"))
                .and_then(Slot::decode)
                .and_then(|(at, slot)| (at == id).then_some(slot));
        }
        let (key, own, generation) = decode_stored_header(header)?;
        Group::restore(key, generation, own, slots).map(Box::new)
    });
    let me = Identity::new(
        seed.unwrap_or([99; 32]),
        MAC,
        name.unwrap_or_else(|| Name::from_mac(&MAC)),
    );
    // The firmware starts in the group even so, though it can no longer sign its record there.
    let group = group.filter(|group| group.me().public == me.public());
    let in_group = group.is_some();
    let of_group = |key: &str| get(key).filter(|_| in_group);
    Start {
        me,
        group,
        sequence: get("sequence").and_then(|end| Some(u32::from_le_bytes(end.try_into().ok()?))),
        rekey: of_group("group.rekey").and_then(|bytes| Rekey::decode(bytes).map(Box::new)),
        kept: std::array::from_fn(|id| {
            of_group(&format!("group.kept.{id:02}"))
                .and_then(|row| KeptRow::from_slice(row).ok())
                .map(Box::new)
        }),
        notes: of_group("group.notes").and_then(|bytes| Notes::decode(bytes).map(Box::new)),
    }
}

fn text() -> Command {
    Command::Send {
        to: None,
        text: Text::new(b"Meet at the gate").expect("it is ASCII"),
    }
}

/// Four nodes that have removed a member, one of them away since before, and node 0's records at
/// several times on the way.
fn removed(seed: u64) -> (Sim, Vec<Rows>) {
    let mut sim = Sim::new(seed);
    for start in grouped(4, UTC0_S as u32 - 3_600) {
        sim.add(start, Config::default());
    }
    sim.link_all(Link::default());
    let mut rows = vec![save(&sim.stored(0))];
    sim.command(1, text());
    sim.command(1, Command::Phantom);
    sim.run_for(10 * 60);
    rows.push(save(&sim.stored(0)));
    sim.power_off(3);
    sim.command((seed % 3) as usize, Command::Remove(4));
    for _ in 0..4 {
        sim.run_for(5 * 60);
        rows.push(save(&sim.stored(0)));
    }
    sim.command(2, Command::Remove(1));
    sim.command(2, text());
    sim.run_for(60);
    rows.push(save(&sim.stored(0)));
    (sim, rows)
}

#[test]
fn records_read_back_as_they_were_stored() {
    let (_, rows) = removed(1);
    for rows in rows {
        assert_eq!(save(&load(&rows)), rows);
    }
}

#[test]
fn no_stored_record_stops_a_node_or_its_screens() {
    runs(4, |seed| {
        let mut random = Random::new(seed);
        let (mut sim, all) = removed(seed);
        let mut rows = all[random.below(all.len())].clone();
        let other = &all[random.below(all.len())];
        let keys: Vec<String> = rows.keys().chain(other.keys()).cloned().collect();
        for _ in 0..=random.below(3) {
            let key = &keys[random.below(keys.len())];
            match (random.below(8), rows.get_mut(key), other.get(key)) {
                (0, Some(_), _) => drop(rows.remove(key)),
                (1, _, Some(value)) => drop(rows.insert(key.clone(), value.clone())),
                (_, Some(value), _) => random.damage(value),
                _ => {}
            }
        }
        sim.restart_from(0, load(&rows));
        sim.restart(3);
        let sim = Rc::new(RefCell::new(sim));
        let mut screens = Screens::new(&sim, 0);
        for minute in 0..40_u64 {
            let now = sim.borrow().now_us();
            screens.run_to(now + 60_000_000);
            if minute % 5 == 0 {
                let command = match random.below(8) {
                    0 => Command::Remove(random.below(5) as u8),
                    1 => Command::Keep(random.below(5) as u8),
                    2 => Command::Rename(Name::new(b"Renamed").expect("a name")),
                    3 => Command::Phantom,
                    4 => Command::Help,
                    5 => Command::HelpOver,
                    _ => text(),
                };
                let node = if random.one_in(3) { 1 } else { 0 };
                sim.borrow().command(node, command);
                screens.touch(&mut random);
                screens.read_messages(&mut random);
            }
            if random.one_in(20) {
                sim.borrow_mut().restart(0);
            }
        }
    });
}
