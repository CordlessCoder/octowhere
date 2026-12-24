//! The interface's motion, as the stage shows it: which changes cut, how long they take, that a
//! fault is never held up, and that drawing only each step's damage leaves what drawing whole
//! would.

mod common;

use common::{Buffers, differing};
use embedded_graphics::prelude::Point;
use octowhere_ui::{
    chrome::{self, Color, FB},
    tz::DATABASE,
    ui::{
        clock::{ClockState, DateTime, ZoneMode, ZoneState},
        compass::{CompassSensor, CompassView},
        drawer::{Child, TOAST},
        gesture::Micros,
        group::view::{Carriage, MessagesView},
        motion::{STEP, build, notice, ring},
        rest::{AlwaysOn, Rest, Timeout},
        screens::{Battery, Gnss, GnssHealth, PeripheralState, Screen},
        stage::{Input, Key, Motion, Sensors, Stage},
    },
};
use octowhere_ui_script::{
    Driver, FRAME,
    sim::{self, Arrival, Sim},
};

const SECOND: Micros = 1_000_000;

fn sensors(stopped: bool, failed_resets: u8) -> Sensors {
    let utc = DateTime {
        year: 2026,
        month: 9,
        day: 24,
        hour: 12,
        minute: 7,
        second: 42,
    };
    Sensors {
        clock: ClockState {
            utc: Some(utc.to_unix()),
            set_from_gnss: true,
            stopped,
        },
        zone: ZoneState {
            mode: ZoneMode::Automatic,
            zone: DATABASE.find("Europe/Dublin").map(|zone| zone.id),
        },
        battery: Some(Battery {
            present: true,
            percent: 87,
            millivolts: 4020,
            charging: false,
            usb: false,
        }),
        gnss: Gnss {
            fix: true,
            health: GnssHealth {
                recovering: failed_resets > 0,
                failed_resets,
                ..GnssHealth::default()
            },
            ..Gnss::default()
        },
    }
}

fn compass(heading: Option<u16>, percent: u8) -> Motion {
    Motion {
        compass: CompassView {
            live: true,
            calibration_percent: percent,
            heading_decidegrees: heading,
            ..CompassView::default()
        },
    }
}

/// Settled on `screen`, in a group with a conversation to come.
fn settled_on(screen: Screen) -> Driver<'static> {
    let mut driver = Driver::new();
    driver.stage = Stage::new(PeripheralState {
        timeout: Timeout::Never,
        always_on: AlwaysOn::Dim,
        ..PeripheralState::default()
    });
    driver.stage.use_messages(Box::leak(MessagesView::boxed()));
    driver.stage.show(screen);
    driver.mesh = Some(Sim::new(Some(sim::group(4, 0))));
    driver.sensors(sensors(false, 0));
    driver.motion(compass(Some(470), 100));
    driver.wait(SECOND);
    driver
}

/// Checks from now on that redrawing only what each step marked leaves both buffers as a full
/// redraw would.
fn check_damage(driver: &mut Driver) {
    let mut buffers = Buffers::new();
    let mut steps = 0;
    driver.observe(move |stage, _| {
        let mut whole = FB::boxed();
        stage.draw(&mut *whole);
        let wrong = differing(buffers.draw(stage, stage.changed()), &whole);
        assert_eq!(wrong, 0, "step {steps}: {wrong} pixels differ");
        steps += 1;
    });
}

fn pixel(driver: &Driver, x: i32, y: i32) -> Color {
    let mut fb = FB::boxed();
    driver.stage.draw(&mut *fb);
    fb.pixel(Point::new(x, y)).unwrap()
}

/// How long the stage goes on changing, a step at a time.
fn changes_for(driver: &mut Driver) -> Micros {
    let from = driver.now();
    driver.settle();
    driver.now() - from
}

fn message(driver: &mut Driver) {
    let now = driver.now();
    driver.mesh.as_mut().unwrap().arrive(
        Arrival {
            from: 1,
            to: Some(0),
            text: "Where are you?",
            ago: 0,
            carriage: Carriage::Received,
            unread: true,
        },
        now,
    );
    driver.step(Input::default());
}

/// The bars stand full height on their fourth step.
const BARS_UP: Micros = 4 * STEP;

#[test]
fn a_wake_builds_the_clock_in_and_a_page_change_does_not() {
    let mut driver = settled_on(Screen::Clock);
    driver.key(Key::Short);
    assert_eq!(driver.stage.rest(), Rest::AlwaysOn);
    driver.wait(SECOND);
    check_damage(&mut driver);
    driver.key(Key::Short);
    driver.wait(BARS_UP);
    assert_eq!(pixel(&driver, 233, 40), chrome::PURPLE);
    let whole = Micros::from(build::WHOLE) * STEP;
    let took = BARS_UP + changes_for(&mut driver);
    assert!(took <= whole + 2 * FRAME, "{took}");
    assert_eq!(pixel(&driver, 20, 233), chrome::LIME);

    for (from, to) in [(400, 60), (60, 400)] {
        driver.swipe(Point::new(from, 233), Point::new(to, 233), 100_000);
        while driver.stage.is_changing() {
            driver.step(Input::default());
        }
        assert!(!driver.stage.is_changing());
    }
    assert_eq!(driver.stage.screen(), Screen::Clock);
}

#[test]
fn a_touch_ends_the_build_and_still_counts() {
    let mut driver = settled_on(Screen::Clock);
    driver.key(Key::Short);
    driver.wait(SECOND);
    driver.key(Key::Short);
    driver.wait(BARS_UP);
    driver.touch(Some(Point::new(400, 233)));
    assert_eq!(pixel(&driver, 20, 233), chrome::LIME, "the face shows");
    driver.touch(Some(Point::new(200, 233)));
    driver.lift();
    driver.settle();
    assert_eq!(driver.stage.screen(), Screen::Compass);
}

#[test]
fn a_clock_that_cannot_be_trusted_shows_at_once() {
    let mut driver = settled_on(Screen::Clock);
    driver.key(Key::Short);
    driver.wait(SECOND);
    driver.key(Key::Short);
    driver.wait(BARS_UP);
    driver.sensors(sensors(true, 0));
    assert_eq!(
        pixel(&driver, 20, 233),
        chrome::ORANGE,
        "it stops mid-build"
    );

    driver.key(Key::Short);
    driver.wait(SECOND);
    driver.key(Key::Short);
    assert_eq!(pixel(&driver, 20, 233), chrome::ORANGE, "it wakes stopped");
}

#[test]
fn a_message_flickers_in_and_opens_in_its_colour() {
    let mut driver = settled_on(Screen::Clock);
    check_damage(&mut driver);
    let (left, middle) = (TOAST.top_left.x + 4, TOAST.center());
    message(&mut driver);
    assert_eq!(
        pixel(&driver, 20, TOAST.top_left.y),
        chrome::VIOLET,
        "guides"
    );
    driver.wait(STEP);
    assert_eq!(pixel(&driver, left, middle.y), chrome::VIOLET, "solid");
    driver.wait(Micros::from(notice::ARRIVED) * STEP);
    assert_eq!(pixel(&driver, left, middle.y), chrome::BLACK, "the notice");
    assert!(!driver.stage.is_changing());

    driver.tap(middle);
    assert!(matches!(
        driver.stage.drawer().and_then(|drawer| drawer.child()),
        Some(Child::Thread(_))
    ));
    assert!(driver.stage.is_changing());
    driver.wait(Micros::from(notice::COVERED - 1) * STEP);
    assert_eq!(pixel(&driver, 233, 440), chrome::VIOLET);
    let took = changes_for(&mut driver);
    assert!(took <= 4 * STEP, "{took}");
    assert_eq!(pixel(&driver, 233, 440), chrome::BLACK, "the conversation");
}

#[test]
fn a_fault_shows_whole_at_once() {
    let mut driver = settled_on(Screen::Clock);
    driver.sensors(sensors(false, 3));
    assert!(driver.stage.toast().is_some());
    assert!(!driver.stage.is_changing());
    let edge = pixel(&driver, TOAST.top_left.x, TOAST.center().y);
    assert_eq!(edge, chrome::RED);
}

/// How many of the ring's blocks show, by the pixels of their colour out where the dial is.
fn ringed(driver: &Driver, color: Color) -> usize {
    let mut fb = FB::boxed();
    driver.stage.draw(&mut *fb);
    (0..360)
        .filter(|&degrees| {
            let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
            let at = Point::new((233.0 + 197.0 * sin) as i32, (233.0 - 197.0 * cos) as i32);
            fb.pixel(at) == Some(color)
        })
        .count()
}

#[test]
fn the_calibration_ring_follows_the_percentage_and_closes_into_the_dial() {
    let mut driver = settled_on(Screen::Compass);
    driver.motion(compass(None, 0));
    driver.wait(SECOND);
    check_damage(&mut driver);
    assert_eq!(ringed(&driver, chrome::ORANGE), 0);
    let mut shown = 0;
    for percent in [20, 50, 80, 99] {
        driver.motion(compass(None, percent));
        assert!(
            ringed(&driver, chrome::WHITE) > 0,
            "{percent}: it lands white"
        );
        driver.wait(3 * STEP);
        assert_eq!(ringed(&driver, chrome::WHITE), 0, "{percent}");
        let now = ringed(&driver, chrome::ORANGE);
        assert!(now > shown, "{percent}");
        shown = now;
        assert!(!driver.stage.is_changing(), "it waits for the next sample");
    }
    driver.motion(compass(Some(2120), 100));
    assert!(ringed(&driver, chrome::WHITE) > 300, "the whole ring");
    let took = changes_for(&mut driver);
    assert!(took <= Micros::from(ring::CLOSED + 1) * STEP, "{took}");
    assert_eq!(driver.stage.accents().dial, u8::MAX);
    assert_eq!(ringed(&driver, chrome::ORANGE), 0);
}

#[test]
fn a_compass_fault_ends_the_ring_at_once() {
    let mut driver = settled_on(Screen::Compass);
    driver.motion(compass(None, 99));
    driver.wait(SECOND);
    check_damage(&mut driver);
    driver.motion(compass(Some(2120), 100));
    let mut fault = compass(None, 100);
    fault.compass.live = false;
    fault.compass.stopped = Some(CompassSensor::Magnetometer);
    driver.motion(fault);
    assert_eq!(pixel(&driver, 233, 206), chrome::RED);
    assert_eq!(ringed(&driver, chrome::WHITE), 0);
    driver.settle();
}
