//! The scripted mesh answers as the node does.

use octowhere_ui::ui::group::view::{Carriage, Refused, Request, Text, Thread};
use octowhere_ui_script::sim::{Sim, group};

const START: u64 = 1_000_000_000;
const SECOND: u64 = 1_000_000;

fn sim() -> Sim {
    Sim::new(Some(group(3, START)))
}

#[test]
fn every_message_of_a_burst_goes() {
    let mut sim = sim();
    let device = (sim.view().group.as_ref().unwrap())
        .member(1)
        .unwrap()
        .device;
    let text = Text::new(b"hi").unwrap();
    for each in 0..8 {
        let to = Thread::Member(1, device);
        sim.request(Request::Send { to, text }, START + each * SECOND / 10);
    }
    for second in 0..600 {
        sim.step(START + second * SECOND);
    }
    let sent = sim.messages().iter().filter(|message| message.from == 0);
    assert!(sent.clone().count() >= 8);
    assert!({ sent }.all(|message| message.carriage != Carriage::Queued));
}

#[test]
fn leaving_forgets_the_messages() {
    let mut sim = sim();
    let text = Text::new(b"hi").unwrap();
    let to = Thread::Group;
    sim.request(Request::Send { to, text }, START);
    sim.request(Request::Leave, START + SECOND);
    assert_eq!(sim.messages().iter().count(), 0);
}

#[test]
fn a_device_in_a_group_cannot_join_another() {
    let mut sim = sim();
    sim.request(Request::Join, START);
    assert!(sim.view().pairing.is_none());
    let refusal = sim.view().refusal.unwrap();
    assert_eq!(refusal.refused, Refused::InGroup);
}
