//! Calls for help in groups of many devices, on links that lose packets, with members switched
//! off, and while a removal switches the group's key.

use octowhere_node::{
    Command,
    view::{MessageKind, Text},
};
use octowhere_sim::{Config, Link, Sim, alone};

/// `count` nodes of one group whose links each lose `loss` of their packets, ten minutes on: all
/// in reach of each other, or in a line.
fn group(count: u8, seed: u64, line: bool, loss: f64) -> Sim {
    let mut sim = Sim::new(seed);
    sim.add_group(count, |_| Config::default());
    let link = Link {
        loss,
        ..Link::default()
    };
    if line {
        sim.link_line(link);
    } else {
        sim.link_all(link);
    }
    sim.run_for(10 * 60);
    sim
}

/// Whether `node` shows the call `caller` made as open.
fn hears(sim: &Sim, node: usize, caller: usize) -> bool {
    (sim.messages(node).calls()).any(|call| usize::from(call.from) == caller)
}

/// The members `caller`'s device shows its open call as having reached.
fn reached(sim: &Sim, caller: usize) -> u32 {
    (sim.messages(caller).calls())
        .rfind(|call| usize::from(call.from) == caller)
        .map_or(0, |call| call.reached)
}

/// Runs until every one of `members` shows `caller`'s call, and it shows that each has it.
fn all_have_it(sim: &mut Sim, caller: usize, members: core::ops::Range<usize>, seconds: u64) {
    let since = sim.now_s();
    let done = sim.run_while_not(seconds, |sim| {
        let has = reached(sim, caller);
        (members.clone())
            .filter(|&node| node != caller)
            .all(|node| has & 1 << node != 0 && hears(sim, node, caller))
    });
    assert!(
        done,
        "after {:.0} s, {:#x} have it",
        sim.now_s() - since,
        reached(sim, caller)
    );
}

#[test]
fn a_call_reaches_a_full_group_over_links_that_lose_packets() {
    let mut sim = group(32, 1, false, 0.2);
    sim.command(0, Command::Help);
    assert!(
        sim.run_while_not(5, |sim| (1..32).all(|node| hears(sim, node, 0))),
        "every device in reach has it within seconds"
    );
    all_have_it(&mut sim, 0, 0..32, 5 * 60);
}

#[test]
fn a_call_reaches_the_end_of_a_long_line_that_loses_packets() {
    let mut sim = group(12, 2, true, 0.2);
    sim.command(0, Command::Help);
    all_have_it(&mut sim, 0, 0..12, 15 * 60);
}

#[test]
fn members_switched_off_have_the_call_once_they_are_on_again() {
    let mut sim = group(16, 3, false, 0.1);
    for node in 10..16 {
        sim.power_off(node);
    }
    sim.command(0, Command::Help);
    all_have_it(&mut sim, 0, 0..10, 5 * 60);
    sim.run_for(30 * 60);
    for node in 10..16 {
        sim.restart(node);
    }
    all_have_it(&mut sim, 0, 0..16, 5 * 60);

    sim.power_off(15);
    sim.command(0, Command::HelpOver);
    sim.run_for(10 * 60);
    sim.restart(15);
    let over = sim.run_while_not(10 * 60, |sim| (0..16).all(|node| !hears(sim, node, 0)));
    assert!(over, "a device off when help was over learns that it is");
}

/// The call is made just before, at and just after the switch to the key without the member
/// removed, by an end of the line. Every member that stays has it.
#[test]
fn a_call_made_as_a_removal_switches_reaches_everyone_who_stays() {
    let removing = || {
        let sim = group(8, 1, true, 0.0);
        sim.command(1, Command::Remove(7));
        sim
    };
    let mut sim = removing();
    let switched = |sim: &Sim| sim.key(1).is_some_and(|(_, generation)| generation == 1);
    assert!(sim.run_while_not(60 * 60, switched), "it switches");
    let switch = sim.now_us();
    for (caller, seconds) in [(0, -2), (6, 0), (0, 3)] {
        let mut sim = removing();
        sim.run_to(switch.saturating_add_signed(seconds * 1_000_000));
        sim.command(caller, Command::Help);
        all_have_it(&mut sim, caller, 0..7, 10 * 60);
        assert!((0..7).all(|node| sim.key(node).is_some_and(|(_, generation)| generation == 1)));
    }
}

/// Two members and a device just added by the first, `after` seconds after both are done.
fn just_paired(after: u64) -> Sim {
    let mut sim = group(2, 3, false, 0.0);
    let joining = sim.add(alone(2), Config::default());
    sim.link_all(Link::default());
    sim.command(0, Command::Add);
    sim.command(joining, Command::Join);
    assert!(sim.run_while_not(300, |sim| sim.count(0, "[PAIR] found 0") >= 1));
    sim.command(0, Command::Choose(0));
    assert!(sim.run_while_not(300, |sim| {
        [0, joining].map(|node| sim.count(node, "[PAIR] code")) == [1, 1]
    }));
    sim.command(0, Command::Accept);
    sim.command(joining, Command::Accept);
    assert!(sim.run_while_not(300, |sim| {
        sim.count(0, "Done(Added") == 1 && sim.count(joining, "Done(Joined") == 1
    }));
    sim.run_for(after);
    sim
}

#[test]
fn a_call_just_after_a_pairing_goes_out() {
    for (caller, after) in [0, 2]
        .into_iter()
        .flat_map(|node| [0, 1, 3, 4].map(|s| (node, s)))
    {
        let mut sim = just_paired(after);
        sim.command(caller, Command::Help);
        // The caller's page says the call was not sent if it has not been taken up in 3 s.
        sim.run_for(2);
        assert!(hears(&sim, caller, caller), "{caller} at {after} s");
        all_have_it(&mut sim, caller, 0..3, 120);
    }
}

#[test]
fn another_device_can_be_added_just_after_a_pairing() {
    let mut sim = just_paired(0);
    sim.command(0, Command::Add);
    sim.run_for(2);
    assert_eq!(sim.count(0, "[PAIR] Add Searching"), 2);
}

/// Without a timebase messages wait, and a call must not be turned away behind them.
#[test]
fn a_call_goes_out_past_a_full_outbox() {
    let mut sim = Sim::new(3);
    sim.add_group(2, |_| Config::default());
    sim.link_all(Link::default());
    sim.set_rtc(0, None);
    sim.run_for(1);
    for each in b'a'..=b'j' {
        let text = Text::new(&[each]).unwrap();
        sim.command(0, Command::Send { to: None, text });
    }
    sim.command(0, Command::Help);
    all_have_it(&mut sim, 0, 0..2, 300);
}

/// Only a device's latest word on whether it needs help matters, so one still waiting makes room
/// for the next.
#[test]
fn calling_again_past_a_full_outbox_leaves_the_call_open() {
    let mut sim = Sim::new(3);
    sim.add_group(2, |_| Config::default());
    sim.link_all(Link::default());
    sim.set_rtc(0, None);
    sim.run_for(1);
    for each in b'a'..=b'j' {
        let text = Text::new(&[each]).unwrap();
        sim.command(0, Command::Send { to: None, text });
    }
    for _ in 0..3 {
        sim.command(0, Command::Help);
        sim.command(0, Command::HelpOver);
    }
    sim.command(0, Command::Help);
    all_have_it(&mut sim, 0, 0..2, 300);
    let calls = |node| {
        sim.messages(node)
            .iter()
            .filter(|m| m.kind != MessageKind::Text)
            .count()
    };
    assert_eq!(
        [calls(0), calls(1)],
        [1, 1],
        "the ones before never went out"
    );
}

/// While no message can be numbered, acknowledgements wait too, but not in a call's place.
#[test]
fn acknowledgements_leave_a_call_its_room() {
    let mut sim = Sim::new(5);
    sim.add_group(2, |_| Config::default());
    sim.link_all(Link::default());
    sim.fail_writes(1, true);
    sim.run_for(120);
    for each in b'a'..=b'g' {
        let text = Text::new(&[each]).unwrap();
        sim.command(1, Command::Send { to: None, text });
    }
    for each in b'a'..=b'd' {
        let text = Text::new(&[each]).unwrap();
        sim.command(0, Command::Send { to: Some(1), text });
        sim.run_for(30);
    }
    assert!(sim.count(1, "is not acknowledged yet") >= 1);
    sim.command(1, Command::Help);
    sim.run_for(1);
    assert!(hears(&sim, 1, 1));
    sim.fail_writes(1, false);
    all_have_it(&mut sim, 1, 0..2, 600);
}
