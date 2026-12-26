//! The member face, driven through the stage by the readings, mesh views and gestures that reach
//! it on the device, and drawn as the frame loop draws it.

mod common;

use common::{Buffers, differing};
use embedded_graphics::prelude::Point;
use octowhere_ui::{
    chrome::FB,
    ui::{
        clock::{ClockState, DateTime},
        compass::CompassView,
        group::view::{GroupView, IDS, MemberView, MeshView, Name, Position},
        members,
        rest::{AlwaysOn, Rest, Timeout},
        screens::{Gnss, GnssHealth, PeripheralState, Screen},
        settings::Page,
        stage::{Input, Key, Motion, Sensors, Stage},
    },
};
use octowhere_ui_script::{Driver, FRAME};

const SECOND: u64 = 1_000_000;
const DUBLIN: (i32, i32) = (533_498_000, -62_603_000);
/// Members 1 to 4: bearing, distance and position age in seconds.
const PLACED: [(f64, f64, u64); 4] = [
    (25.0, 420.0, 11),
    (120.0, 1_200.0, 120),
    (217.0, 780.0, 300),
    (285.0, 2_350.0, 1_080),
];

/// The point `metres` from `from` at `bearing` degrees true.
fn at(from: (i32, i32), bearing: f64, metres: f64) -> (i32, i32) {
    let (phi1, lambda1) = (
        (f64::from(from.0) * 1e-7).to_radians(),
        (f64::from(from.1) * 1e-7).to_radians(),
    );
    let (d, theta) = (metres / 6_371_008.8, bearing.to_radians());
    let phi2 = (phi1.sin() * d.cos() + phi1.cos() * d.sin() * theta.cos()).asin();
    let lambda2 =
        lambda1 + (theta.sin() * d.sin() * phi1.cos()).atan2(d.cos() - phi1.sin() * phi2.sin());
    (
        (phi2.to_degrees() * 1e7).round() as i32,
        (lambda2.to_degrees() * 1e7).round() as i32,
    )
}

fn member(now: u64) -> MemberView {
    MemberView {
        name: Name::new(b"Ridge").unwrap(),
        mac: [0x48, 0xa1, 0xb2, 0xc3, 0x8c, 0x91],
        device: [0x9c, 0x2a, 0x7f, 0x10, 0, 0, 0, 1],
        joined: Some(0),
        heard: Some(now as i64 - 11 * SECOND as i64),
        position: Position::Never,
        coordinates: None,
    }
}

/// A group of eight, this device first, with `placed` members of [`PLACED`] placed at `now`.
fn group(placed: &[(f64, f64, u64)], now: u64) -> GroupView {
    let mut members = [None; IDS as usize];
    for (id, slot) in members.iter_mut().enumerate().take(8) {
        *slot = Some(MemberView {
            device: [0x9c, 0x2a, 0x7f, 0x10, 0, 0, 0, id as u8],
            ..member(now)
        });
    }
    for (id, &(bearing, metres, age)) in placed.iter().enumerate() {
        members[id + 1] = members[id + 1].map(|member| MemberView {
            position: Position::At(now as i64 - (age * SECOND) as i64),
            coordinates: Some(at(DUBLIN, bearing, metres)),
            ..member
        });
    }
    GroupView { own: 0, members }
}

fn sensors(now: u64, fix: bool) -> Sensors {
    Sensors {
        clock: ClockState {
            utc: Some(
                DateTime {
                    year: 2026,
                    month: 10,
                    day: 4,
                    hour: 12,
                    minute: 0,
                    second: 0,
                }
                .to_unix(),
            ),
            set_from_gnss: true,
            stopped: false,
        },
        gnss: Gnss {
            fix,
            position: Some(DUBLIN),
            hdop_milli: Some(1_100),
            health: GnssHealth {
                last_response: Some(now),
                last_fix: Some(now - 8 * SECOND),
                ..GnssHealth::default()
            },
            ..Gnss::default()
        },
        ..Sensors::default()
    }
}

fn compass(heading: Option<u16>) -> CompassView {
    CompassView {
        live: true,
        calibration_percent: 100,
        heading_decidegrees: heading,
        pitch_deg: 2,
        roll_deg: -3,
        disturbed: false,
        stopped: None,
    }
}

/// The member face with `group` and a fix, facing 47° magnetic.
fn start(group: impl FnOnce(u64) -> Option<GroupView>) -> Driver<'static> {
    start_with(AlwaysOn::Off, group)
}

/// The same, resting as `always_on` has it.
fn start_with(
    always_on: AlwaysOn,
    group: impl FnOnce(u64) -> Option<GroupView>,
) -> Driver<'static> {
    let mut driver = Driver::on(Screen::Members);
    driver.stage = Stage::new(PeripheralState {
        timeout: Timeout::Never,
        always_on,
        ..PeripheralState::default()
    });
    driver.stage.show(Screen::Members);
    driver.wait(30 * SECOND);
    let now = driver.now();
    driver.stage.set_mesh(MeshView {
        radio: true,
        group: group(now),
        ..MeshView::default()
    });
    driver.sensors(sensors(now, true));
    driver.motion(Motion {
        compass: compass(Some(470)),
    });
    driver.wait(50_000);
    driver
}

fn shows(driver: &Driver, text: &str) -> bool {
    driver.stage.members_text().any(|shown| shown == text)
}

#[test]
fn the_member_face_follows_the_compass_in_the_ring() {
    let mut driver = start(|now| Some(group(&PLACED, now)));
    driver.stage.show(Screen::Compass);
    driver.swipe(Point::new(400, 233), Point::new(80, 233), 250_000);
    driver.settle();
    assert_eq!(driver.stage.screen(), Screen::Members);
    driver.swipe(Point::new(400, 233), Point::new(80, 233), 250_000);
    driver.settle();
    assert_eq!(driver.stage.screen(), Screen::Clock);
}

#[test]
fn the_heading_is_turned_to_true_north() {
    let mut driver = start(|now| Some(group(&PLACED, now)));
    let declination = members::declination(
        &sensors(driver.now(), true).gnss,
        &sensors(driver.now(), true).clock,
    )
    .expect("the model holds in Dublin in 2026");
    let heading = (47.0 + declination).round() as i32;
    assert!(
        shows(&driver, &format!("{heading:03}° TRUE / FORWARD")),
        "{:?}",
        driver.stage.members_text().collect::<Vec<_>>()
    );
    let uncalibrated = CompassView {
        calibration_percent: 54,
        ..compass(None)
    };
    for (compass, why) in [
        (
            CompassView {
                disturbed: true,
                ..compass(Some(470))
            },
            "TRY AWAY FROM METAL",
        ),
        (compass(None), "HOLD LEVEL"),
        (uncalibrated, "TURN ALL WAYS 054%"),
        (CompassView::default(), "COMPASS FAULT"),
    ] {
        driver.motion(Motion { compass });
        driver.wait(50_000);
        assert!(shows(&driver, why), "{why}");
        assert!(shows(&driver, "NO DIRECTION / NORTH UP"), "{why}");
        assert!(!shows(&driver, "MEMBERS"), "{why}");
    }
    driver.motion(Motion {
        compass: compass(Some(470)),
    });
    driver.wait(50_000);
    assert!(shows(&driver, "MEMBERS"));
}

/// With nobody on the ring there is no direction to miss, so the title stays.
#[test]
fn without_a_heading_an_empty_ring_keeps_its_title() {
    let mut driver = start(|now| Some(group(&[], now)));
    driver.motion(Motion {
        compass: compass(None),
    });
    driver.wait(50_000);
    assert!(shows(&driver, "MEMBERS"));
    assert!(shows(&driver, "NORTH UP / HOLD LEVEL"));
}

#[test]
fn a_tap_in_the_middle_steps_through_every_placed_member() {
    let mut driver = start(|now| Some(group(&PLACED, now)));
    assert_eq!(
        driver.stage.member(),
        Some(1),
        "the freshest position first"
    );
    let mut seen = Vec::new();
    for _ in 0..PLACED.len() {
        driver.tap(Point::new(233, 233));
        driver.wait(50_000);
        seen.extend(driver.stage.member());
    }
    assert_eq!(seen, [2, 3, 4, 1]);
    // A tap on the rim does nothing.
    driver.tap(Point::new(233, 30));
    driver.wait(50_000);
    assert_eq!(driver.stage.member(), Some(1));
}

/// Two fixes a few metres apart give no bearing worth following, so the face says to look around.
#[test]
fn a_member_within_fifteen_metres_is_close() {
    let close = |metres: f64, age: u64| {
        let driver = start(|now| Some(group(&[(40.0, metres, age)], now)));
        shows(&driver, "CLOSE / LOOK AROUND")
    };
    assert!(close(9.0, 5));
    assert!(close(14.0, 5));
    assert!(!close(16.0, 5));
    // An old position is not where they are, however near it is.
    assert!(!close(9.0, 6 * 60));
}

#[test]
fn every_member_of_a_crowded_ring_can_be_selected() {
    let crowded = |now| {
        let mut group = group(&[], now);
        for id in 1..IDS {
            let bearing = if id < 12 {
                40.0 + f64::from(id)
            } else {
                f64::from(id) * 137.5 % 360.0
            };
            group.members[usize::from(id)] = Some(MemberView {
                device: [0x9c, 0x2a, 0x7f, 0x10, 0, 0, 0, id],
                position: Position::At(now as i64 - i64::from(id) * SECOND as i64),
                coordinates: Some(at(DUBLIN, bearing, 100.0 * f64::from(id))),
                ..member(now)
            });
        }
        Some(group)
    };
    let mut driver = start(crowded);
    let labels = driver
        .stage
        .members_text()
        .filter(|text| text.contains(" / ") && text.len() <= 12)
        .count();
    assert!(labels < 31, "neighbours share a node");
    let mut seen = std::collections::BTreeSet::new();
    for _ in 1..IDS {
        // The selected member is always the one its node is labelled with.
        let selected = driver.stage.member().unwrap();
        assert!(
            driver
                .stage
                .members_text()
                .any(|text| text.starts_with(&format!("{selected:02} "))),
        );
        seen.insert(selected);
        driver.tap(Point::new(233, 233));
        driver.wait(50_000);
    }
    assert_eq!(seen.len(), usize::from(IDS) - 1);
}

#[test]
fn an_expired_position_is_not_placed_but_for_the_selected_member() {
    let mut driver = start(|now| Some(group(&PLACED, now)));
    let labelled = |driver: &Driver, id: u8| {
        driver
            .stage
            .members_text()
            .any(|text| text.starts_with(&format!("{id:02} /")))
    };
    assert!(labelled(&driver, 4));
    let left = members::EXPIRES - 1_080 * SECOND;
    driver.wait(left + SECOND);
    assert!(!labelled(&driver, 4));
    // The member followed stays, as where it was last known to be, until a tap.
    driver.wait(1_100 * SECOND);
    assert_eq!(driver.stage.member(), Some(1));
    assert!(shows(&driver, "LAST KNOWN"));
    assert!(shows(&driver, "01H 08M AGO"));
    assert!(!labelled(&driver, 2));
    driver.tap(Point::new(233, 233));
    driver.wait(50_000);
    assert_eq!(driver.stage.member(), Some(2));
    assert!(!labelled(&driver, 1), "only the member followed is kept");
}

/// Once every position has aged out, the newest still shows, as where its member was last known
/// to be.
#[test]
fn the_newest_position_shows_however_old() {
    let mut driver = start(|_| None);
    driver.wait(9_000 * SECOND);
    let now = driver.now();
    let old = [(25.0, 420.0, 9_000), (120.0, 1_200.0, 7_200)];
    driver
        .stage
        .update_mesh(|mesh| mesh.group = Some(group(&old, now)));
    driver.sensors(sensors(now, true));
    driver.wait(50_000);
    assert_eq!(driver.stage.member(), Some(2));
    assert!(shows(&driver, "LAST KNOWN"));
}

/// The sky has nothing to do with a receiver that does not answer.
#[test]
fn a_silent_receiver_is_not_sent_to_open_sky() {
    let mut driver = start(|now| Some(group(&PLACED, now)));
    let mut silent = sensors(driver.now(), false);
    silent.gnss.health.recovering = true;
    driver.sensors(silent);
    driver.wait(50_000);
    assert!(shows(&driver, "GNSS RECEIVER NOT ANSWERING"));
    assert!(
        !driver
            .stage
            .members_text()
            .any(|text| text.starts_with("MOVE TO OPEN SKY"))
    );
}

#[test]
fn a_long_name_is_cut_with_an_ellipsis() {
    let mut driver = start(|now| {
        let mut group = group(&PLACED, now);
        for member in group.members.iter_mut().flatten() {
            member.name = Name::new(b"WWWWWWWWWWWWWWWW").unwrap();
        }
        Some(group)
    });
    driver.wait(50_000);
    assert!(
        driver
            .stage
            .members_text()
            .any(|text| text.starts_with("WW") && text.ends_with("..."))
    );
}

#[test]
fn the_status_counts_the_others_heard_lately() {
    // Members 1 and 2 have recent positions; the rest were last heard as `member` has it.
    let quiet = |now: u64| {
        let mut group = group(&PLACED, now);
        for member in group.members.iter_mut().flatten() {
            member.heard = None;
        }
        group
    };
    let driver = start(|now| Some(quiet(now)));
    assert!(shows(&driver, "2 OF 7 HEARD / 5 MIN"));
    let driver = start(|now| {
        let mut group = quiet(now);
        for member in group.members.iter_mut().flatten() {
            member.heard = Some(now as i64 - 60 * SECOND as i64);
        }
        Some(group)
    });
    assert!(shows(&driver, "ALL 7 HEARD / 5 MIN"));
}

#[test]
fn a_dead_radio_shows_on_the_face() {
    let mut driver = start(|now| Some(group(&PLACED, now)));
    driver.stage.update_mesh(|mesh| mesh.radio = false);
    driver.wait(50_000);
    assert!(shows(&driver, "NO RADIO / NOTHING IS SENT"));
}

#[test]
fn without_a_fix_the_face_gives_coordinates_instead_of_distances() {
    let mut driver = start(|now| Some(group(&PLACED, now)));
    driver.sensors(sensors(driver.now(), false));
    driver.wait(50_000);
    assert!(shows(&driver, "NO OWN FIX"));
    assert!(!shows(&driver, "METRES"));
    assert!(shows(&driver, "POSITION 11S OLD"));
}

#[test]
fn with_no_positions_view_members_opens_the_list() {
    let mut driver = start(|now| Some(group(&[], now)));
    assert!(shows(&driver, "NO POSITIONS"));
    driver.tap(Point::new(233, 347));
    driver.wait(300_000);
    assert!(matches!(driver.stage.page(), Some(Page::Group(_))));
    assert!(driver.stage.group_text().any(|text| text == "MEMBERS"));
}

#[test]
fn all_members_opens_the_list_with_and_without_a_fix() {
    for (fix, button) in [(true, Point::new(233, 382)), (false, Point::new(233, 404))] {
        let mut driver = start(|now| Some(group(&PLACED, now)));
        let now = driver.now();
        driver.sensors(sensors(now, fix));
        driver.wait(50_000);
        let selected = driver.stage.member();
        driver.tap(button);
        driver.wait(300_000);
        assert!(driver.stage.group_text().any(|text| text == "MEMBERS"));
        assert_eq!(driver.stage.member(), selected);
        // BACK leads where it came from.
        driver.tap(Point::new(130, 140));
        driver.settle();
        assert!(driver.stage.page().is_none());
        assert_eq!(driver.stage.panel_offset(), 0);
        assert_eq!(driver.stage.screen(), Screen::Members);
    }
}

#[test]
fn without_a_group_view_group_opens_the_group_screen() {
    let mut driver = start(|_| None);
    assert!(shows(&driver, "NO GROUP"));
    driver.tap(Point::new(233, 347));
    driver.wait(300_000);
    assert!(matches!(driver.stage.page(), Some(Page::Group(_))));
}

#[test]
fn the_member_face_samples_motion_fast() {
    let mut driver = start(|now| Some(group(&PLACED, now)));
    assert!(driver.wait(50_000).samples_fast);
    driver.stage.show(Screen::Clock);
    assert!(!driver.wait(50_000).samples_fast);
}

/// Drawing only each step's damage, in two buffers as the frame loop does, must leave the panel
/// as drawing whole would: entering the face, turning, ages ticking, a selection, a new
/// position, losing and regaining the fix, and losing the heading.
#[test]
fn the_member_faces_damage_redraws_what_changed() {
    let mut driver = start(|now| Some(group(&PLACED[..3], now)));
    driver.stage.show(Screen::Compass);
    driver.wait(SECOND);
    let mut buffers = Buffers::new();
    let mut steps = 0;
    driver.observe(move |stage, _, _| {
        let mut whole = FB::boxed();
        stage.draw(&mut *whole);
        let partial = buffers.draw(stage, stage.changed());
        let wrong = differing(partial, &whole);
        assert_eq!(wrong, 0, "step {steps}: {wrong} pixels differ");
        steps += 1;
    });
    driver.swipe(Point::new(400, 233), Point::new(80, 233), 250_000);
    driver.settle();
    driver.wait(SECOND);
    driver.motion_over(2 * SECOND, |t| Motion {
        compass: compass(Some((470.0 + 900.0 * t) as u16)),
    });
    driver.wait(3 * SECOND);
    driver.tap(Point::new(233, 233));
    driver.wait(SECOND);
    let now = driver.now();
    driver.stage.set_mesh(MeshView {
        group: Some(group(&PLACED, now)),
        ..MeshView::default()
    });
    driver.wait(SECOND);
    driver.sensors(sensors(driver.now(), false));
    driver.wait(SECOND);
    driver.tap(Point::new(233, 300));
    driver.wait(SECOND);
    driver.sensors(sensors(driver.now(), true));
    driver.wait(SECOND);
    driver.motion(Motion {
        compass: CompassView {
            disturbed: true,
            ..compass(Some(470))
        },
    });
    driver.wait(SECOND);
    driver.swipe(Point::new(233, 430), Point::new(233, 120), 250_000);
    driver.settle();
    driver.wait(SECOND);
    driver.motion(Motion {
        compass: compass(Some(1470)),
    });
    driver.wait(SECOND);
    driver.swipe(Point::new(233, 200), Point::new(233, 420), 250_000);
    driver.settle();
    driver.wait(SECOND);
}

/// The open drawer covers the face, which is not built under it, and is built at the heading it
/// turned to meanwhile as the drawer closes.
#[test]
fn the_open_drawer_leaves_the_face_unbuilt_until_it_closes() {
    let mut driver = start(|now| Some(group(&PLACED, now)));
    driver.swipe(Point::new(233, 430), Point::new(233, 120), 250_000);
    driver.settle();
    driver.wait(300_000);
    assert!(driver.stage.drawer().is_some());
    assert_eq!(driver.stage.members_text().count(), 0);
    driver.motion(Motion {
        compass: compass(Some(1470)),
    });
    driver.wait(SECOND);
    assert_eq!(driver.stage.members_text().count(), 0);
    driver.swipe(Point::new(233, 200), Point::new(233, 420), 250_000);
    driver.settle();
    driver.wait(300_000);
    assert!(driver.stage.drawer().is_none());
    let declination = members::declination(
        &sensors(driver.now(), true).gnss,
        &sensors(driver.now(), true).clock,
    )
    .expect("the model holds in Dublin in 2026");
    let heading = (147.0 + declination).round() as i32;
    assert!(
        shows(&driver, &format!("{heading:03}° TRUE / FORWARD")),
        "{:?}",
        driver.stage.members_text().collect::<Vec<_>>()
    );
}

#[test]
fn an_age_ticking_redraws_only_what_shows_it() {
    let mut driver = start(|now| Some(group(&PLACED, now)));
    driver.wait(SECOND);
    let mut partial = 0;
    for _ in 0..90 {
        driver.wait(16_667);
        let changed = driver.stage.changed();
        if !changed.is_empty() {
            assert!(!changed.is_full(), "an age's tick damages its text alone");
            assert!(changed.pixels() < 466 * 466 / 10, "{}", changed.pixels());
            partial += 1;
        }
    }
    assert!(partial > 0, "the ages ticked");
}

/// A sample that leaves the held heading where it is changes nothing the member face shows. A
/// heading at rest lies within half a degree of the whole degree shown, so a quarter of a degree
/// either way always stays held, and a degree and a quarter always moves it.
#[test]
fn the_member_face_asks_only_for_motion_that_moves_its_heading() {
    let mut driver = start(|now| Some(group(&PLACED, now)));
    let needs =
        |driver: &Driver, compass: CompassView| driver.stage.needs_motion(&Motion { compass });
    assert!(!needs(&driver, compass(Some(470))));
    assert!(
        !needs(&driver, compass(Some(472))),
        "a wobble within the hold"
    );
    assert!(
        !needs(
            &driver,
            CompassView {
                pitch_deg: 9,
                roll_deg: 4,
                ..compass(Some(468))
            }
        ),
        "a tilt the face does not show"
    );
    assert!(needs(&driver, compass(Some(490))), "a turn of two degrees");
    assert!(
        needs(
            &driver,
            CompassView {
                disturbed: true,
                ..compass(Some(470))
            }
        ),
        "a heading it stops trusting"
    );

    // The compass face and the panel show every change.
    driver.stage.show(Screen::Compass);
    driver.wait(SECOND);
    assert!(needs(&driver, compass(Some(471))));
    driver.stage.show(Screen::Clock);
    driver.wait(SECOND);
    assert!(!needs(&driver, compass(Some(472))));
    driver.swipe(Point::new(233, 80), Point::new(233, 420), 250_000);
    driver.settle();
    assert!(needs(&driver, compass(Some(476))));
}

/// Turning the device about calibrates the compass without a touch or a heading, and the screen
/// that asks for it stays on until it is done.
#[test]
fn calibrating_counts_as_use() {
    let mut driver = start(|now| Some(group(&PLACED, now)));
    driver.stage = Stage::new(PeripheralState {
        timeout: Timeout::Seconds15,
        ..PeripheralState::default()
    });
    driver.stage.show(Screen::Compass);
    let calibrating = |calibration_percent| Motion {
        compass: CompassView {
            calibration_percent,
            ..compass(None)
        },
    };
    driver.tap(Point::new(233, 233));
    for percent in 0..40 {
        driver.motion(calibrating(percent));
        driver.wait(SECOND);
        assert_eq!(driver.stage.rest(), Rest::Awake, "{percent}");
    }
    driver.wait(20 * SECOND);
    assert_ne!(driver.stage.rest(), Rest::Awake);
}

/// Where the heading is withheld, a turn far enough to count as use is still asked for, so the
/// screen's timeout restarts as it would.
#[test]
fn a_turn_counts_as_use_while_the_heading_is_withheld() {
    let mut driver = start(|now| Some(group(&PLACED, now)));
    let disturbed = |heading| Motion {
        compass: CompassView {
            disturbed: true,
            ..compass(Some(heading))
        },
    };
    driver.motion(disturbed(470));
    driver.wait(SECOND);
    assert!(!driver.stage.needs_motion(&disturbed(520)));
    assert!(driver.stage.needs_motion(&disturbed(580)));
}

/// Stepping only for the samples the stage asks for, and handing it the rest with the sensor
/// task's next wake, shows what stepping for every sample shows each time it steps.
#[test]
fn the_member_face_shows_the_same_stepped_only_for_the_motion_it_asks_for() {
    let mut every = start(|now| Some(group(&PLACED, now))).stage;
    let mut asked = start(|now| Some(group(&PLACED, now))).stage;
    let from = start(|now| Some(group(&PLACED, now))).now();
    // Still, wobbling within the hold, then turning 10° over a second, then still again.
    let heading = |sample: u64| -> u16 {
        let wobble = [0, 3, -4, 6, -2, 5][sample as usize % 6];
        let turned = sample.saturating_sub(50).min(50) * 2;
        (470 + turned as i32 + wobble) as u16
    };
    let mut stepped = 0;
    let (mut whole_every, mut whole_asked) = (FB::boxed(), FB::boxed());
    for sample in 1..=150 {
        let now = from + sample * 20_000;
        let motion = Motion {
            compass: CompassView {
                pitch_deg: (sample % 7) as i8,
                ..compass(Some(heading(sample)))
            },
        };
        let wake = |stage: &mut Stage, motion| {
            stage.step(Input {
                now,
                motion,
                ..Input::default()
            });
        };
        wake(&mut every, Some(motion));
        // The sensor task wakes the frame loop every 250 ms, and that step takes the sample.
        let tick = now % 250_000 < 20_000;
        if !tick && !asked.needs_motion(&motion) {
            continue;
        }
        wake(&mut asked, Some(motion));
        stepped += 1;
        every.draw(&mut *whole_every);
        asked.draw(&mut *whole_asked);
        let wrong = differing(&whole_every, &whole_asked);
        assert_eq!(wrong, 0, "sample {sample}: {wrong} pixels differ");
    }
    assert!(
        (10..60).contains(&stepped),
        "stepped for {stepped} of 150 samples"
    );
}

/// With everyone in one half of the horizon, the empty other half is no overlap: each member
/// with room keeps its own label, and no sector forms.
#[test]
fn members_in_one_half_of_the_horizon_keep_their_own_nodes() {
    for bearings in [[20.0, 60.0, 100.0, 140.0], [300.0, 340.0, 20.0, 70.0]] {
        let mut placed = PLACED;
        for (member, bearing) in placed.iter_mut().zip(bearings) {
            member.0 = bearing;
        }
        let driver = start(|now| Some(group(&placed, now)));
        let shown: Vec<_> = driver.stage.members_text().collect();
        assert!(
            !shown
                .iter()
                .any(|text| text.starts_with("SECTOR") || text.contains("PEERS")),
            "{bearings:?}: {shown:?}"
        );
    }
}

#[test]
fn a_cover_on_the_member_face_goes_to_the_clock() {
    let mut driver = start(|now| Some(group(&PLACED, now)));
    driver.cover();
    driver.settle();
    assert_eq!(driver.stage.screen(), Screen::Clock);
}

/// The mesh dates what it hears by its own reading of the clock, so a packet can come out later
/// than the step that first shows it.
#[test]
fn news_from_after_the_step_leaves_the_face_kept() {
    let mut driver = Driver::on(Screen::Members);
    driver.wait(SECOND);
    let now = driver.now();
    let mut members = [None; IDS as usize];
    members[0] = Some(member(now));
    members[1] = Some(MemberView {
        device: [1; 8],
        heard: Some((now + FRAME) as i64 + 400),
        ..member(now)
    });
    driver.stage.set_mesh(MeshView {
        radio: true,
        group: Some(GroupView { own: 0, members }),
        ..MeshView::default()
    });
    driver.wait(SECOND);
}

/// The first frame after a tap floods out from the button the face shows, wherever on it the tap
/// fell.
#[test]
fn a_button_floods_from_where_it_is_drawn() {
    let apart = [
        (&[][..], true, "NO POSITIONS", [330, 372]),
        (&PLACED[..], false, "NO OWN FIX", [410, 396]),
    ]
    .map(|(placed, fix, shown, taps)| {
        let flooded = taps.map(|y| {
            let mut driver = start(|now| Some(group(placed, now)));
            driver.sensors(sensors(driver.now(), fix));
            driver.wait(SECOND);
            assert!(shows(&driver, shown));
            driver.tap(Point::new(233, y));
            assert!(
                driver.stage.page().is_some(),
                "{shown}: a tap at row {y} opens the members"
            );
            let mut buffer = FB::boxed();
            driver.stage.draw(&mut *buffer);
            buffer
        });
        differing(&flooded[0], &flooded[1])
    });
    assert_eq!(apart, [0, 0]);
}

/// The frame loop sleeps until the next change, so one that has passed, on a face that no longer
/// steps, would keep it running for as long as the face is hidden.
#[test]
fn a_hidden_face_asks_for_no_step() {
    type Hide = fn(&mut Driver);
    let rest: Hide = |driver| _ = driver.key(Key::Short);
    let hides: [(&str, AlwaysOn, Hide); 4] = [
        ("the always-on face", AlwaysOn::Dim, rest),
        ("off", AlwaysOn::Off, rest),
        ("help", AlwaysOn::Off, |driver| _ = driver.key(Key::Long)),
        ("power off", AlwaysOn::Off, |driver| driver.ask_power_off()),
    ];
    for (over, always_on, hide) in hides {
        let mut driver = start_with(always_on, |now| Some(group(&PLACED, now)));
        driver.sensors(sensors(driver.now(), true));
        driver.wait(2 * SECOND);
        hide(&mut driver);
        driver.settle();
        for _ in 0..180 {
            driver.step(Input::default());
            let due = driver.stage.next_change();
            assert!(
                driver.stage.is_changing() || due.is_none_or(|due| due + 2 * FRAME > driver.now()),
                "under {over}, due {due:?} at {}",
                driver.now()
            );
        }
    }
}
