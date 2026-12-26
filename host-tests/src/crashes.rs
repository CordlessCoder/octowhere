use crate::crash::{
    Cause, Ended, MESSAGE, Memory, Part, Pulse, Record, Stopped, TRACE, hold_seconds,
};

const BUILD: u32 = 0x1234_5678;
const MINUTE: u32 = 60_000;

fn panicked(memory: &Memory, uptime_ms: u32) {
    memory.panicked(1, uptime_ms, [0x4200_1234].into_iter(), format_args!("why"));
}

/// Starts a run with no wait before it.
fn start(memory: &Memory, ended: Ended, build: u32) -> (Option<Record>, u32) {
    let found = memory.start(ended);
    memory.run(build);
    found
}

fn message(record: &Record) -> String {
    record.message(&mut [0; MESSAGE]).to_owned()
}

#[test]
fn a_panic_is_found_at_the_next_start_and_only_there() {
    let memory = Memory::new();
    assert_eq!(start(&memory, Ended::Outside, BUILD), (None, 0));
    memory.utc(1_800_000_000);
    memory.panicked(
        1,
        42_000,
        [0x4200_1234, 0x4200_5678].into_iter(),
        format_args!("\n\nindex {} of {}", 7, 3),
    );

    let (record, streak) = start(&memory, Ended::Restart, 1);
    let record = record.unwrap();
    assert_eq!(streak, 1);
    assert_eq!(record.cause(), Cause::Panic(1));
    assert_eq!(record.build(), BUILD);
    assert_eq!(record.uptime_ms(), 42_000);
    assert_eq!(record.utc(), Some(1_800_000_000));
    assert_eq!(record.trace(), [0x4200_1234, 0x4200_5678]);
    assert_eq!(message(&record), "index 7 of 3");

    assert_eq!(start(&memory, Ended::Restart, 1), (None, 0));
}

#[test]
fn a_panic_before_the_start_is_kept() {
    let memory = Memory::new();
    panicked(&memory, 3);
    let (record, _) = start(&memory, Ended::Restart, BUILD);
    assert_eq!(message(&record.unwrap()), "why");
}

#[test]
fn a_long_message_and_trace_are_cut_short() {
    let memory = Memory::new();
    start(&memory, Ended::Outside, BUILD);
    // The cut falls inside a two-byte character.
    let text = format!("a{}", "é".repeat(MESSAGE));
    memory.panicked(0, 1, 0..100, format_args!("{text}"));
    let record = start(&memory, Ended::Restart, BUILD).0.unwrap();
    assert_eq!(record.trace().len(), TRACE);
    let message = message(&record);
    assert_eq!(message.len(), MESSAGE - 1);
    assert!(text.starts_with(&message));
}

#[test]
fn a_message_that_panics_leaves_what_came_before_it() {
    struct Panics;
    impl std::fmt::Display for Panics {
        fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            panic!("while formatting")
        }
    }
    let memory = Memory::new();
    start(&memory, Ended::Outside, BUILD);
    let formatted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        memory.panicked(0, 1, [1].into_iter(), format_args!("before {Panics}"));
    }));
    assert!(formatted.is_err());
    let record = start(&memory, Ended::Restart, BUILD).0.unwrap();
    assert_eq!(message(&record), "before ");
    assert_eq!(record.trace(), [1]);
}

#[test]
fn the_watchdog_leaves_when_each_part_was_last_heard() {
    let memory = Memory::new();
    start(&memory, Ended::Outside, BUILD);
    memory.heard(Part::Frames, 1_000);
    memory.heard(Part::Sensors, 9_000);
    memory.radio(Some(2_000));
    let (record, streak) = start(&memory, Ended::Watchdog, BUILD);
    let record = record.unwrap();
    assert_eq!(streak, 1);
    assert_eq!(record.cause(), Cause::Hang);
    assert_eq!(record.uptime_ms(), 9_000);
    assert_eq!(record.heard(Part::Frames), Some(1_000));
    assert_eq!(record.heard(Part::Display), None);
    assert_eq!(record.heard(Part::Sensors), Some(9_000));
    assert_eq!(record.radio(), Some(2_000));
}

/// What stopped, when the frames, the display and the sensors were last heard at `parts`.
fn stopped(parts: [u32; 3], radio: Option<u32>) -> Option<Stopped> {
    let memory = Memory::new();
    start(&memory, Ended::Outside, BUILD);
    for (part, at) in Part::ALL.into_iter().zip(parts) {
        memory.heard(part, at);
    }
    memory.radio(radio);
    let (record, _) = start(&memory, Ended::Watchdog, BUILD);
    record.unwrap().stopped()
}

#[test]
fn a_hang_names_what_stopped_first() {
    // The frames wait for the display, so they stop just after it.
    assert_eq!(
        stopped([60_005, 60_000, 74_800], None),
        Some(Stopped::Part(Part::Display))
    );
    assert_eq!(
        stopped([74_900, 74_910, 60_000], Some(74_000)),
        Some(Stopped::Part(Part::Sensors))
    );
    assert_eq!(
        stopped([84_900, 84_910, 84_700], Some(60_000)),
        Some(Stopped::Radio)
    );
    // The sensors wait for a radio that holds the bus.
    assert_eq!(
        stopped([84_900, 84_910, 60_200], Some(60_000)),
        Some(Stopped::Radio)
    );
}

#[test]
fn a_hang_that_stopped_everything_at_once_names_nothing() {
    assert_eq!(stopped([60_000, 60_005, 59_800], Some(59_900)), None);
}

#[test]
fn a_hang_before_every_part_ran_was_in_the_start_up() {
    assert_eq!(stopped([9_000, 9_005, 0], None), Some(Stopped::StartUp));
}

#[test]
fn a_crash_outlives_a_reset_during_the_wait_after_it() {
    let memory = Memory::new();
    start(&memory, Ended::Outside, BUILD);
    panicked(&memory, 1_000);
    let (crash, streak) = memory.start(Ended::Restart);
    assert_eq!(streak, 1);
    // The button, before the run began.
    assert_eq!(start(&memory, Ended::Outside, BUILD), (crash, 0));
    assert_eq!(start(&memory, Ended::Outside, BUILD), (None, 0));

    memory.heard(Part::Frames, 2_000);
    let (hang, _) = memory.start(Ended::Watchdog);
    assert!(hang.is_some());
    assert_eq!(start(&memory, Ended::Outside, BUILD), (hang, 0));
}

#[test]
fn a_restart_without_a_crash_is_none() {
    let memory = Memory::new();
    start(&memory, Ended::Outside, BUILD);
    memory.heard(Part::Frames, 1_000);
    for ended in [Ended::Restart, Ended::Outside] {
        assert_eq!(start(&memory, ended, BUILD), (None, 0));
    }
    // Nor is one that never got as far as starting: the memory holds nothing of its own.
    assert_eq!(start(&Memory::new(), Ended::Watchdog, BUILD), (None, 0));
}

#[test]
fn crashes_in_a_row_count_until_a_long_run_or_a_reset() {
    let memory = Memory::new();
    start(&memory, Ended::Outside, BUILD);
    for streak in 1..=4 {
        panicked(&memory, MINUTE);
        assert_eq!(start(&memory, Ended::Restart, BUILD).1, streak);
    }
    memory.heard(Part::Frames, MINUTE);
    assert_eq!(start(&memory, Ended::Watchdog, BUILD).1, 5);

    panicked(&memory, 5 * MINUTE);
    assert_eq!(start(&memory, Ended::Restart, BUILD).1, 1);

    panicked(&memory, MINUTE);
    let (record, streak) = start(&memory, Ended::Outside, BUILD);
    assert!(record.is_some());
    assert_eq!(streak, 0);
}

#[test]
fn the_first_crashes_restart_at_once_and_later_ones_wait() {
    let holds: Vec<_> = (0..8).map(hold_seconds).collect();
    assert_eq!(holds, [0, 0, 0, 0, 10, 60, 300, 300]);
}

#[test]
fn a_stored_record_reads_back() {
    let memory = Memory::new();
    start(&memory, Ended::Outside, BUILD);
    panicked(&memory, MINUTE);
    let record = start(&memory, Ended::Restart, BUILD).0.unwrap();
    let mut stored = record.encode(7);
    assert_eq!(Record::decode(&stored), Some((record, 7)));
    assert_eq!(Record::decode(&stored[1..]), None);
    stored[0] += 1;
    assert_eq!(Record::decode(&stored), None);
}

/// A record from flash can hold anything.
#[test]
fn a_damaged_record_reads_without_a_panic() {
    let mut stored = [0xff; crate::crash::STORED_LEN];
    stored[0] = 1;
    let (record, _) = Record::decode(&stored).unwrap();
    assert_eq!(record.trace().len(), TRACE);
    assert_eq!(message(&record), "");
}

#[test]
fn the_watchdog_is_fed_once_every_part_is_heard_from() {
    let mut pulse = Pulse::new();
    assert!(!pulse.heard(Part::Frames, 0));
    assert!(!pulse.heard(Part::Frames, 10));
    assert!(!pulse.heard(Part::Sensors, 20));
    assert!(pulse.heard(Part::Display, 30));
    // Each is owed again.
    assert!(!pulse.heard(Part::Display, 40));
    assert!(!pulse.heard(Part::Sensors, 50));
    assert!(pulse.heard(Part::Frames, 60));
}

#[test]
fn a_radio_operation_that_does_not_end_starves_the_watchdog() {
    let mut pulse = Pulse::new();
    let all = |pulse: &mut Pulse, now| Part::ALL.map(|part| pulse.heard(part, now)).contains(&true);
    pulse.radio(Some(1_000));
    assert!(all(&mut pulse, 10_999));
    assert!(!all(&mut pulse, 11_000));
    pulse.radio(None);
    assert!(all(&mut pulse, 11_250));
}
