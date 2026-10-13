use crate::reference_position::{
    Position, STORE_DISTANCE_E7, STORE_INTERVAL_MICROS, STORED_MAX, Tracker,
};

const SECOND: u64 = 1_000_000;
const STEP: i32 = STORE_DISTANCE_E7 as i32;

fn at(latitude: i32, longitude: i32) -> Position {
    Position {
        latitude,
        longitude,
        altitude: Some(42_000),
    }
}

#[test]
fn the_first_fix_is_stored_when_nothing_is() {
    let mut tracker = Tracker::new(None);
    assert_eq!(tracker.reference(), None);
    assert_eq!(tracker.fix(at(1, 2), 0), Some(at(1, 2)));
    assert_eq!(tracker.power_off(), None);
}

#[test]
fn a_fix_under_a_kilometre_from_the_stored_one_is_not_stored() {
    let stored = at(533_498_000, -62_603_000);
    let mut tracker = Tracker::new(Some(stored));
    assert_eq!(tracker.reference(), Some(stored));
    let near = at(stored.latitude + STEP - 1, stored.longitude - STEP + 1);
    assert_eq!(tracker.fix(near, 0), None);
    assert_eq!(tracker.reference(), Some(near));
    assert_eq!(tracker.power_off(), None);
}

#[test]
fn a_kilometre_on_either_axis_is_stored() {
    let stored = at(0, 0);
    let mut tracker = Tracker::new(Some(stored));
    assert_eq!(tracker.fix(at(STEP, 0), 0), Some(at(STEP, 0)));

    let mut tracker = Tracker::new(Some(stored));
    assert_eq!(tracker.fix(at(0, -STEP), 0), Some(at(0, -STEP)));
}

#[test]
fn a_move_inside_the_interval_waits_and_the_latest_fix_is_stored() {
    let mut tracker = Tracker::new(None);
    assert!(tracker.fix(at(0, 0), 10 * SECOND).is_some());
    let mut stored = Vec::new();
    for (minute, latitude) in (1..=5).zip((1..).map(|step| step * STEP)) {
        let now = 10 * SECOND + minute * 60 * SECOND;
        stored.extend(tracker.fix(at(latitude, 0), now));
    }
    assert_eq!(stored, [at(5 * STEP, 0)]);
    assert_eq!(
        tracker.fix(at(9 * STEP, 0), 10 * SECOND + STORE_INTERVAL_MICROS * 2 - 1),
        None
    );
}

#[test]
fn powering_off_stores_a_move_the_interval_held_back_once() {
    let mut tracker = Tracker::new(None);
    assert!(tracker.fix(at(0, 0), 0).is_some());
    assert_eq!(tracker.fix(at(3 * STEP, 0), 60 * SECOND), None);
    assert_eq!(tracker.power_off(), Some(at(3 * STEP, 0)));
    assert_eq!(tracker.power_off(), None);
}

#[test]
fn powering_off_without_a_fix_stores_nothing() {
    assert_eq!(Tracker::new(Some(at(0, 0))).power_off(), None);
    assert_eq!(Tracker::new(None).power_off(), None);
}

#[test]
fn a_position_reads_back_as_it_was_stored() {
    for position in [
        at(-900_000_000, 1_800_000_000),
        Position {
            altitude: None,
            ..at(533_498_000, -62_603_000)
        },
    ] {
        let mut bytes = [0; STORED_MAX];
        let len = position.encode(&mut bytes);
        assert_eq!(Position::decode(&bytes[..len]), Some(position));
    }
}

#[test]
fn a_stored_value_of_another_length_or_off_the_globe_is_not_read() {
    let mut bytes = [0; STORED_MAX];
    at(0, 0).encode(&mut bytes);
    assert_eq!(Position::decode(&bytes[..11]), None);
    assert_eq!(Position::decode(&[]), None);
    at(900_000_001, 0).encode(&mut bytes);
    assert_eq!(Position::decode(&bytes), None);
    at(0, -1_800_000_001).encode(&mut bytes);
    assert_eq!(Position::decode(&bytes), None);
}
