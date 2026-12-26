//! The Events drawer, its toasts and the unread arc, driven through the stage by the readings
//! and gestures that reach them on the device, and drawn as the frame loop draws them.

mod common;

use common::{Buffers, differing, unannounced};
use embedded_graphics::prelude::Point;
use octowhere_ui::{
    chrome::FB,
    ui::{
        drawer::{Child, Root},
        events::{Cause, Crash, Gnss, Kind},
        rest::{self, AlwaysOn, Rest, Timeout},
        screens::{Gnss as Reading, GnssHealth, PeripheralState, Screen},
        settings::Page,
        stage::{Input, Sensors, Stage, Update},
        startup::{Outcome, Part},
    },
};
use octowhere_ui_script::Driver;

const SECOND: u64 = 1_000_000;

fn start_with(timeout: Timeout, always_on: AlwaysOn) -> Driver<'static> {
    let mut driver = Driver::on(Screen::Clock);
    driver.stage = Stage::new(PeripheralState {
        timeout,
        always_on,
        ..PeripheralState::default()
    });
    driver.stage.show(Screen::Clock);
    driver.wait(600_000);
    driver
}

fn start() -> Driver<'static> {
    start_with(Timeout::Never, AlwaysOn::Off)
}

/// The receiver's health, as the GNSS task reports it.
fn health(driver: &mut Driver, recovering: bool, failed_resets: u8) -> Update {
    driver.sensors(Sensors {
        gnss: Reading {
            health: GnssHealth {
                recovering,
                failed_resets,
                ..GnssHealth::default()
            },
            ..Reading::default()
        },
        ..Sensors::default()
    })
}

fn open_drawer(driver: &mut Driver) {
    driver.swipe(Point::new(233, 430), Point::new(233, 120), 250_000);
    driver.settle();
    driver.wait(300_000);
}

fn tap(driver: &mut Driver, x: i32, y: i32) {
    driver.tap(Point::new(x, y));
    driver.wait(300_000);
}

fn child(driver: &Driver) -> Option<Child> {
    driver.stage.drawer().and_then(|drawer| drawer.child())
}

#[test]
fn a_restart_after_a_crash_is_told_of_once_the_clock_has_built() {
    let crash = Crash {
        cause: Cause::Panic(1),
        ran: 7_990,
        count: 2,
    };
    let mut driver = Driver::starting();
    driver.stage.restarted_from(crash);
    for part in Part::ALL {
        driver.boot(part, Outcome::Answered);
    }
    while driver.stage.starting_up() {
        assert_eq!(driver.stage.toast(), None);
        driver.step(Input::default());
    }
    assert_eq!(driver.stage.toast(), None, "the clock builds first");
    let mut sounds = 0;
    let until = driver.now() + SECOND;
    while driver.now() < until {
        sounds += u32::from(driver.step(Input::default()).sound.is_some());
    }
    assert_eq!(sounds, 0, "the start-up has rung");
    let id = driver.stage.toast().expect("the restart is told");
    assert_eq!(
        driver.stage.events().get(id).unwrap().kind,
        Kind::Restarted(crash)
    );
    tap(&mut driver, 233, 360);
    assert_eq!(child(&driver), Some(Child::Event(id)));
    // DISMISS.
    tap(&mut driver, 233, 426);
    assert_eq!(driver.stage.events().len(), 0);
}

#[test]
fn an_incident_shows_a_toast_whose_tap_opens_its_detail() {
    let mut driver = start();
    health(&mut driver, true, 0);
    let id = driver.stage.toast().expect("the incident is told");
    assert_eq!(driver.stage.events().unread(), 1);
    driver.wait(SECOND / 2);
    tap(&mut driver, 233, 360);
    assert_eq!(child(&driver), Some(Child::Event(id)));
    assert_eq!(driver.stage.events().unread(), 0, "opening it read it");
    // Active, it cannot be dismissed.
    tap(&mut driver, 233, 391);
    assert!(driver.stage.events().get(id).is_some());
}

#[test]
fn routine_resets_update_the_incident_without_another_toast() {
    let mut driver = start();
    health(&mut driver, true, 0);
    driver.wait(6 * SECOND);
    assert_eq!(driver.stage.toast(), None, "the toast timed out");
    health(&mut driver, true, 1);
    assert_eq!(driver.stage.toast(), None);
    health(&mut driver, true, 3);
    let id = driver.stage.toast().expect("the fault is told");
    assert_eq!(
        driver.stage.events().get(id).map(|event| event.kind),
        Some(Kind::Gnss(Gnss::Fault { failed: 3 }))
    );
    assert_eq!(driver.stage.events().len(), 1);
}

#[test]
fn an_untouched_toast_rests_the_screen_again() {
    let mut driver = start_with(Timeout::Seconds15, AlwaysOn::Dim);
    driver.wait(25 * SECOND);
    assert_eq!(driver.stage.rest(), Rest::AlwaysOn);
    health(&mut driver, true, 0);
    assert_eq!(driver.stage.rest(), Rest::Awake);
    assert!(driver.stage.toast().is_some());
    driver.wait(5 * SECOND + 100_000);
    assert_eq!(driver.stage.toast(), None);
    assert_eq!(driver.stage.rest(), Rest::AlwaysOn);
    assert_eq!(driver.stage.events().unread(), 1, "a timeout reads nothing");
}

#[test]
fn a_toast_from_off_lights_the_panel_once_it_is_on() {
    let mut driver = start_with(Timeout::Seconds15, AlwaysOn::Off);
    driver.wait(25 * SECOND);
    assert_eq!(driver.stage.rest(), Rest::Off);
    let woken = driver.now();
    let update = health(&mut driver, true, 0);
    assert_eq!(update.display_on, Some(true));
    let mut levels: Vec<u8> = update.brightness.into_iter().collect();
    while driver.now() < woken + rest::PANEL_WAKE {
        levels.extend(driver.step(Input::default()).brightness);
    }
    assert!(
        levels.iter().all(|&level| level == 0),
        "the level came up on a panel still asleep: {levels:?}"
    );
    while driver.stage.is_changing() {
        levels.extend(driver.step(Input::default()).brightness);
    }
    assert_eq!(levels.last(), Some(&120));
}

#[test]
fn a_toast_over_a_dim_wakes_to_the_level_being_edited() {
    let mut driver = start_with(Timeout::Seconds15, AlwaysOn::Off);
    driver.swipe(Point::new(233, 80), Point::new(233, 420), 250_000);
    driver.settle();
    driver.wait(500_000);
    tap(&mut driver, 150, 190);
    assert!(matches!(driver.stage.page(), Some(Page::Brightness(_))));
    driver.swipe(Point::new(150, 280), Point::new(420, 280), 300_000);
    driver.wait(16 * SECOND);
    assert!(matches!(driver.stage.rest(), Rest::Dimmed { .. }));
    let mut levels: Vec<u8> = health(&mut driver, true, 0)
        .brightness
        .into_iter()
        .collect();
    while driver.stage.is_changing() {
        levels.extend(driver.step(Input::default()).brightness);
    }
    assert_eq!(levels.last(), Some(&255), "{levels:?}");
    assert_eq!(driver.stage.peripherals().brightness, 120);
}

#[test]
fn a_toast_waits_for_a_finger_to_lift() {
    let mut driver = start();
    driver.touch(Some(Point::new(100, 233)));
    health(&mut driver, true, 0);
    assert_eq!(driver.stage.toast(), None);
    driver.lift();
    driver.wait(50_000);
    assert!(driver.stage.toast().is_some());
}

#[test]
fn an_upward_drag_opens_events_and_a_pull_from_the_top_closes_it() {
    let mut driver = start();
    open_drawer(&mut driver);
    let drawer = driver.stage.drawer().expect("the drawer is open");
    assert_eq!(drawer.root(), Root::Events);
    driver.swipe(Point::new(233, 200), Point::new(233, 420), 250_000);
    driver.settle();
    driver.wait(300_000);
    assert!(driver.stage.drawer().is_none());
}

#[test]
fn the_chevron_closes_and_a_sideways_swipe_pages_to_messages() {
    let mut driver = start();
    open_drawer(&mut driver);
    driver.swipe(Point::new(380, 260), Point::new(80, 260), 300_000);
    driver.wait(400_000);
    assert_eq!(
        driver.stage.drawer().map(|drawer| drawer.root()),
        Some(Root::Messages)
    );
    driver.swipe(Point::new(80, 260), Point::new(380, 260), 300_000);
    driver.wait(400_000);
    assert_eq!(
        driver.stage.drawer().map(|drawer| drawer.root()),
        Some(Root::Events)
    );
    tap(&mut driver, 233, 26);
    driver.settle();
    driver.wait(300_000);
    assert!(driver.stage.drawer().is_none());
}

#[test]
fn a_resolved_incident_dismisses_and_the_list_empties() {
    let mut driver = start();
    health(&mut driver, true, 3);
    health(&mut driver, false, 0);
    driver.wait(6 * SECOND);
    open_drawer(&mut driver);
    tap(&mut driver, 233, 170);
    assert!(matches!(child(&driver), Some(Child::Event(_))));
    tap(&mut driver, 233, 426);
    assert_eq!(child(&driver), None, "back on Events");
    assert!(driver.stage.events().is_empty());
}

#[test]
fn an_unresolved_fault_is_kept_by_clearing_and_dismissing() {
    let mut driver = start();
    health(&mut driver, true, 3);
    driver.wait(6 * SECOND);
    open_drawer(&mut driver);
    // Opening it reads it, and its DISMISS waits.
    tap(&mut driver, 233, 170);
    tap(&mut driver, 233, 391);
    tap(&mut driver, 233, 26);
    assert_eq!(driver.stage.events().unread(), 0);
    tap(&mut driver, 233, 426);
    tap(&mut driver, 233, 300);
    assert_eq!(driver.stage.events().len(), 1);
    assert_eq!(child(&driver), Some(Child::Manage), "nothing to clear");
    health(&mut driver, false, 0);
    tap(&mut driver, 233, 426);
    tap(&mut driver, 233, 170);
    tap(&mut driver, 233, 426);
    assert!(driver.stage.events().is_empty());
}

/// Drawing only each step's damage, in two buffers as the frame loop does, must leave the panel
/// as drawing whole would, through toasts, the arc, and the drawer's opening, scrolling, pages
/// and closing.
#[test]
fn the_drawers_damage_redraws_what_changed() {
    let mut driver = start();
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
    health(&mut driver, true, 0);
    driver.wait(2 * SECOND);
    health(&mut driver, true, 3);
    driver.wait(6 * SECOND);
    open_drawer(&mut driver);
    driver.swipe(Point::new(233, 380), Point::new(233, 200), 400_000);
    driver.wait(1_200_000);
    tap(&mut driver, 233, 170);
    driver.wait(1_100_000);
    tap(&mut driver, 233, 26);
    driver.swipe(Point::new(380, 260), Point::new(80, 260), 300_000);
    driver.wait(400_000);
    driver.swipe(Point::new(80, 260), Point::new(380, 260), 300_000);
    driver.wait(400_000);
    driver.swipe(Point::new(233, 200), Point::new(233, 420), 250_000);
    driver.settle();
    driver.wait(SECOND);
    health(&mut driver, false, 0);
    driver.wait(6 * SECOND);
}

#[test]
fn a_receivers_detail_says_when_either_of_its_ages_changes() {
    let mut driver = start();
    driver.wait(100 * SECOND);
    let now = driver.now();
    driver.sensors(Sensors {
        gnss: Reading {
            health: GnssHealth {
                recovering: true,
                last_response: Some(now - 5 * SECOND),
                last_fix: Some(now - 35 * SECOND),
                ..GnssHealth::default()
            },
            ..Reading::default()
        },
        ..Sensors::default()
    });
    driver.wait(SECOND);
    tap(&mut driver, 233, 360);
    assert!(matches!(child(&driver), Some(Child::Event(_))));
    // Both count minutes from the first on, half a minute apart.
    assert_eq!(unannounced(&mut driver, 200 * SECOND), []);
}
