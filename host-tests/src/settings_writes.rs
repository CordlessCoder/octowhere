use octowhere_sound::Volume;
use octowhere_ui::{
    tz::DATABASE,
    ui::{clock::ZoneId, rest::Timeout},
};

use crate::{
    reference_position::Position,
    settings_queue::{SettingsQueue, Write},
};

fn zone(name: &str) -> ZoneId {
    DATABASE.find(name).unwrap().id
}

fn drained(queue: &mut SettingsQueue) -> Vec<Write> {
    core::iter::from_fn(|| queue.pop()).collect()
}

#[test]
fn a_later_change_of_a_setting_replaces_the_one_waiting() {
    let mut queue = SettingsQueue::new();
    for level in 0..20 {
        queue.push(Write::Brightness(level));
    }
    queue.push(Write::Timeout(Timeout::default()));
    queue.push(Write::Sound(Volume::High));
    queue.push(Write::Sound(Volume::Off));
    assert_eq!(
        drained(&mut queue),
        [
            Write::Brightness(19),
            Write::Timeout(Timeout::default()),
            Write::Sound(Volume::Off)
        ]
    );
    assert!(queue.is_empty());
}

#[test]
fn a_clear_is_kept_and_goes_before_what_follows_it() {
    let mut queue = SettingsQueue::new();
    queue.push(Write::Brightness(80));
    queue.push(Write::ManualZone(zone("Europe/Dublin")));
    queue.push(Write::Clear);
    for level in 0..20 {
        queue.push(Write::Brightness(level));
    }
    assert_eq!(drained(&mut queue), [Write::Clear, Write::Brightness(19)]);
}

#[test]
fn a_clear_keeps_the_position_waiting_and_a_later_one_replaces_it() {
    let position = |latitude| Position {
        latitude,
        longitude: 0,
        altitude: None,
    };
    let mut queue = SettingsQueue::new();
    queue.push(Write::Position(position(1)));
    queue.push(Write::Brightness(80));
    queue.push(Write::Clear);
    assert_eq!(
        drained(&mut queue),
        [Write::Clear, Write::Position(position(1))]
    );
    queue.push(Write::Position(position(1)));
    queue.push(Write::Position(position(2)));
    assert_eq!(drained(&mut queue), [Write::Position(position(2))]);
}

#[test]
fn the_zone_mode_ends_as_it_was_last_chosen() {
    let dublin = zone("Europe/Dublin");
    let mut queue = SettingsQueue::new();
    queue.push(Write::ManualZone(dublin));
    queue.push(Write::Automatic);
    assert_eq!(
        drained(&mut queue),
        [Write::ManualZone(dublin), Write::Automatic]
    );
    queue.push(Write::Automatic);
    queue.push(Write::ManualZone(dublin));
    assert_eq!(drained(&mut queue), [Write::ManualZone(dublin)]);
}
