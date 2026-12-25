//! Frames damaged, repeated or made up while two devices pair.

use octowhere_node::{
    Command,
    view::{Done, Phase, Role},
};
use octowhere_sim::{Config, Link, Sim, alone};

use crate::random::{Random, runs};

/// What both users do about the pairing as it stands: choose the other device, and accept its
/// code.
fn use_both(sim: &Sim) {
    for node in 0..2 {
        let Some(pairing) = sim.view(node).and_then(|view| view.pairing) else {
            continue;
        };
        match (pairing.role, pairing.phase) {
            (Role::Add, Phase::Found) => {
                sim.command(node, Command::ChooseMac([0x02, 0, 0, 0, 0, 1]));
            }
            (_, Phase::Compare { .. }) => sim.command(node, Command::Accept),
            _ => {}
        }
    }
}

fn phase(sim: &Sim, node: usize) -> Option<Phase> {
    Some(sim.view(node)?.pairing?.phase)
}

fn start(sim: &mut Sim) {
    for node in 0..2 {
        sim.command(node, Command::Cancel);
    }
    sim.run_for(15);
    sim.command(0, Command::Add);
    sim.command(1, Command::Join);
}

/// A frame of any sort: one heard, whole or damaged, or its kind and length with noise in it.
fn frame(random: &mut Random, heard: &[Vec<u8>]) -> Vec<u8> {
    let mut frame = match random.below(3) {
        0 | 1 if !heard.is_empty() => heard[random.below(heard.len())].clone(),
        _ => {
            let mut frame = random.bytes(255);
            frame.resize(random.pick(&[2, 26, 40, 104, 100, 255]), 0);
            frame[0] = octowhere_mesh::pair::VERSION;
            frame[1] = random.below(7) as u8;
            frame
        }
    };
    if !random.one_in(4) {
        random.damage(&mut frame);
    }
    frame.truncate(255);
    frame
}

#[test]
fn no_frame_stops_a_device_pairing() {
    runs(40, |seed| {
        let mut random = Random::new(seed);
        let mut sim = Sim::new(seed);
        for n in 0..2 {
            sim.add(alone(n), Config::default());
        }
        let radio = sim.add_radio();
        sim.link_all(Link::default());
        sim.record(true);
        start(&mut sim);
        let mut heard = Vec::new();
        let mut channel = None;
        for _ in 0..200 {
            sim.run_for(random.below(2) as u64);
            use_both(&sim);
            for sent in sim.take_recorded() {
                if sent.sender != radio {
                    channel = Some(sent.channel);
                    heard.push(sent.bytes);
                }
            }
            if let Some(channel) = channel
                && random.one_in(3)
            {
                sim.transmit(radio, &frame(&mut random, &heard), channel);
            }
        }
        // Left alone, they pair, whatever the frames did to the pairing before.
        sim.run_for(5);
        if sim.key(0).is_some() && sim.key(0) == sim.key(1) {
            return;
        }
        if sim.key(1).is_some() {
            sim.command(1, Command::Leave);
        }
        start(&mut sim);
        let paired = sim.run_while_not(4 * 60, |sim| {
            use_both(sim);
            matches!(phase(sim, 1), Some(Phase::Done(Done::Joined { .. })))
                && matches!(phase(sim, 0), Some(Phase::Done(Done::Added { .. })))
        });
        assert!(paired, "{:?} {:?}", phase(&sim, 0), phase(&sim, 1));
    });
}
