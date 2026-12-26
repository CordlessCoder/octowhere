//! The interface's motion, as the stage shows it: which changes cut, how long they take, that a
//! fault is never held up, and that drawing only each step's damage leaves what drawing whole
//! would.

mod common;

use common::{Buffers, differing};
use embedded_graphics::prelude::Point;
use octowhere_ui::{
    board::{LCD_HEIGHT, LCD_WIDTH},
    chrome::{self, Color, FB},
    tz::DATABASE,
    ui::{
        clock::{ClockState, DateTime, ZoneMode, ZoneState},
        compass::{CompassSensor, CompassView},
        drawer::{Child, Root, TOAST},
        gesture::Micros,
        group::view::{Carriage, MessagesView, Request},
        motion::{STEP, build, notice, ring, rouse, scan, wipe},
        panel::Cell,
        power_off,
        rest::{self, AlwaysOn, Rest, Timeout},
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
    settled_with(screen, AlwaysOn::Dim)
}

/// The same, resting as `always_on` has it.
fn settled_with(screen: Screen, always_on: AlwaysOn) -> Driver<'static> {
    let mut driver = Driver::new();
    driver.stage = Stage::new(PeripheralState {
        timeout: Timeout::Never,
        always_on,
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
    driver.observe(move |stage, _, _| {
        let mut whole = FB::boxed();
        stage.draw(&mut *whole);
        let wrong = differing(buffers.draw(stage, stage.changed()), &whole);
        assert_eq!(wrong, 0, "step {steps}: {wrong} pixels differ");
        steps += 1;
    });
}

/// How many pixels show in `color`.
fn coloured(driver: &Driver, color: Color) -> usize {
    let mut fb = FB::boxed();
    driver.stage.draw(&mut *fb);
    let rows = 0..i32::from(LCD_HEIGHT);
    rows.flat_map(|y| (0..i32::from(LCD_WIDTH)).map(move |x| Point::new(x, y)))
        .filter(|&point| fb.pixel(point) == Some(color))
        .count()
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
    let mut driver = settled_with(Screen::Clock, AlwaysOn::Off);
    driver.key(Key::Short);
    assert_eq!(driver.stage.rest(), Rest::Off);
    driver.wait(SECOND);
    check_damage(&mut driver);
    driver.key(Key::Short);
    driver.wait(rest::PANEL_WAKE + BARS_UP);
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
    for (always_on, into) in [
        (AlwaysOn::Off, rest::PANEL_WAKE + BARS_UP),
        (AlwaysOn::Dim, STEP),
    ] {
        let mut driver = settled_with(Screen::Clock, always_on);
        driver.key(Key::Short);
        driver.wait(SECOND);
        driver.key(Key::Short);
        driver.wait(into);
        assert_ne!(pixel(&driver, 20, 233), chrome::LIME, "{always_on:?}");
        driver.touch(Some(Point::new(400, 233)));
        assert_eq!(pixel(&driver, 20, 233), chrome::LIME, "the face shows");
        driver.touch(Some(Point::new(200, 233)));
        driver.lift();
        driver.settle();
        assert_eq!(driver.stage.screen(), Screen::Compass);
    }
}

/// From the always-on face the digits hold still to the pixel while the band closes about them,
/// lit in full from the first cut.
#[test]
fn the_always_on_digits_stay_where_they_are_as_the_clock_wakes() {
    // On the first digit of the hours and the last of the minutes.
    let (hours, minutes) = (Point::new(110, 130), Point::new(200, 222));
    let mut driver = settled_on(Screen::Clock);
    check_damage(&mut driver);
    driver.key(Key::Short);
    driver.wait(SECOND);
    let shift = driver.stage.shift();
    let at = |driver: &Driver, point: Point| pixel(driver, point.x, point.y);
    assert_eq!(at(&driver, hours), chrome::WHITE);
    assert_eq!(at(&driver, minutes), chrome::WHITE);
    let update = driver.key(Key::Short);
    assert_eq!(
        update.brightness,
        Some(driver.stage.peripherals().brightness)
    );
    for step in 0..=rouse::WHOLE {
        assert_eq!(at(&driver, hours), chrome::WHITE, "step {step}");
        let knocked_out = at(&driver, minutes) == chrome::BLACK;
        assert!(knocked_out || at(&driver, minutes) == chrome::WHITE);
        assert!(knocked_out || step < rouse::BAND, "step {step}");
        driver.wait(STEP);
    }
    assert!(changes_for(&mut driver) <= 2 * FRAME);
    assert_eq!(driver.stage.shift(), shift);
}

/// The clock's band breaks up into the always-on face's blocks about digits that hold still.
#[test]
fn the_clock_breaks_up_into_the_always_on_face() {
    let digit = Point::new(110, 130);
    let mut driver = settled_on(Screen::Clock);
    check_damage(&mut driver);
    let level = driver.stage.shown_level();
    driver.key(Key::Short);
    assert_eq!(driver.stage.rest(), Rest::AlwaysOn);
    assert_eq!(pixel(&driver, 300, 250), chrome::LIME);
    let mut lit = Vec::new();
    for _ in 0..=rouse::BAND {
        assert_eq!(pixel(&driver, digit.x, digit.y), chrome::WHITE);
        assert_eq!(driver.stage.shown_level(), level);
        lit.push(coloured(&driver, chrome::LIME));
        driver.wait(STEP);
    }
    assert!(lit.windows(2).all(|pair| pair[1] < pair[0]), "{lit:?}");
    assert_eq!(coloured(&driver, chrome::LIME), 0);
    assert_eq!(driver.stage.shown_level(), rest::dim_level(level));
    assert!(changes_for(&mut driver) <= 2 * FRAME);
}

/// Every other screen leaves in its own colour, and none by way of the clock's band: the compass
/// by its ring and slab, the members behind their ring, and the settings and the drawer behind the
/// slab that brought them.
#[test]
fn every_other_screen_goes_to_rest_its_own_way() {
    type Open = fn(&mut Driver);
    let still: Open = |_| {};
    let page: Open = |driver| {
        open_settings(driver);
        driver.tap(Cell::Brightness.bounds(0).center());
        driver.settle();
    };
    let steps = |count: u32| Micros::from(count) * STEP;
    for (name, screen, open, color, takes) in [
        (
            "compass",
            Screen::Compass,
            still,
            chrome::WHITE,
            steps(rouse::UNTURNED),
        ),
        (
            "members",
            Screen::Members,
            still,
            chrome::PURPLE,
            steps(scan::DONE),
        ),
        (
            "settings",
            Screen::Compass,
            open_settings,
            wipe::SETTINGS,
            steps(wipe::LAND_STEPS),
        ),
        (
            "a page",
            Screen::Clock,
            page,
            wipe::SETTINGS,
            steps(wipe::LAND_STEPS),
        ),
        (
            "events",
            Screen::Clock,
            open_events,
            wipe::DRAWER,
            steps(wipe::LAND_STEPS),
        ),
    ] {
        let mut driver = settled_on(screen);
        open(&mut driver);
        driver.wait(SECOND);
        check_damage(&mut driver);
        driver.key(Key::Short);
        assert_eq!(driver.stage.rest(), Rest::AlwaysOn, "{name}");
        let (from, mut most) = (driver.now(), 0);
        while driver.stage.is_changing() {
            assert_eq!(coloured(&driver, chrome::LIME), 0, "{name}");
            most = most.max(coloured(&driver, color));
            driver.step(Input::default());
        }
        assert!(most > 9_000, "{name}: {most}");
        assert_eq!(pixel(&driver, 110, 130), chrome::WHITE, "{name}: the time");
        let took = driver.now() - from;
        assert!(
            (takes..=takes + 2 * FRAME).contains(&took),
            "{name}: {took}"
        );
    }
}

/// From a compass still calibrating, no ring closes that the calibration has not filled, and
/// from one with a fault, or from the help page, the always-on face shows at once.
#[test]
fn rest_claims_no_calibration_and_holds_up_no_fault() {
    let mut driver = settled_on(Screen::Compass);
    driver.motion(compass(None, 50));
    driver.wait(SECOND);
    check_damage(&mut driver);
    driver.key(Key::Short);
    assert_eq!(coloured(&driver, chrome::WHITE), 0, "its ring");
    assert!(coloured(&driver, chrome::ORANGE) > 5_000, "its slab");
    driver.wait(SECOND);

    let mut driver = settled_on(Screen::Compass);
    driver.motion(Motion {
        compass: CompassView::default(),
    });
    driver.wait(SECOND);
    driver.key(Key::Short);
    assert!(changes_for(&mut driver) <= 2 * FRAME, "no data");

    let mut driver = settled_on(Screen::Compass);
    driver.key(Key::Long);
    driver.wait(SECOND);
    driver.key(Key::Short);
    assert!(changes_for(&mut driver) <= 2 * FRAME, "help");
}

/// A wake on the way to the always-on face goes ahead, and a clock that cannot be trusted goes
/// there at once.
#[test]
fn nothing_waits_for_the_way_to_the_always_on_face() {
    let mut driver = settled_on(Screen::Clock);
    check_damage(&mut driver);
    driver.key(Key::Short);
    driver.wait(STEP);
    driver.key(Key::Short);
    assert_eq!(driver.stage.rest(), Rest::Awake);
    driver.wait(SECOND);

    driver.sensors(sensors(true, 0));
    driver.wait(SECOND);
    driver.key(Key::Short);
    assert!(changes_for(&mut driver) <= 2 * FRAME);
}

#[test]
fn a_clock_that_cannot_be_trusted_shows_at_once() {
    let mut driver = settled_on(Screen::Clock);
    driver.key(Key::Short);
    driver.wait(SECOND);
    driver.key(Key::Short);
    driver.wait(STEP);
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

fn open_settings(driver: &mut Driver) {
    driver.swipe(Point::new(233, 80), Point::new(233, 420), 250_000);
    driver.settle();
}

fn open_events(driver: &mut Driver) {
    driver.swipe(Point::new(233, 430), Point::new(233, 120), 250_000);
    driver.settle();
}

/// The settings come down from the top behind a slab of their colour and go back up behind one
/// of the face's; the drawer comes up in white. Each takes the five cuts of a page change.
#[test]
fn a_slab_brings_the_settings_and_the_drawer() {
    let land = Micros::from(wipe::LAND_STEPS) * STEP;
    for (from, to, color, back) in [
        (80, 420, wipe::SETTINGS, chrome::LIME),
        (420, 80, wipe::DRAWER, chrome::LIME),
    ] {
        let mut driver = settled_on(Screen::Clock);
        check_damage(&mut driver);
        let middle = (from + to) / 2;
        for y in [from, (from + middle) / 2, middle, middle] {
            driver.touch(Some(Point::new(233, y)));
        }
        let edge = (from - to).signum();
        let start = if from < to { 0 } else { 465 };
        let slab = start - edge * ((middle - from).abs() - 60);
        assert_eq!(pixel(&driver, 15, slab), color);
        driver.lift();
        let took = changes_for(&mut driver);
        assert!((land - FRAME..=land + 2 * FRAME).contains(&took), "{took}");
        for y in [to, (to + middle) / 2, middle, middle] {
            driver.touch(Some(Point::new(233, y)));
        }
        let end = 465 - start;
        let slab = end + edge * ((middle - from).abs() - 60);
        assert_eq!(pixel(&driver, 15, slab), back);
        driver.lift();
        driver.settle();
        assert_eq!(driver.stage.panel_offset(), 0);
        assert!(driver.stage.drawer().is_none());
        driver.wait(200_000);
    }
}

#[test]
fn slabs_change_the_pages_of_the_settings_and_of_the_drawer() {
    let (right, left) = (Point::new(400, 250), Point::new(80, 250));
    let mut driver = settled_on(Screen::Clock);
    check_damage(&mut driver);
    open_settings(&mut driver);
    driver.touch(Some(right));
    driver.touch(Some(Point::new(300, 250)));
    driver.touch(Some(Point::new(250, 250)));
    assert_eq!(pixel(&driver, 380, 200), wipe::SETTINGS);
    assert_eq!(driver.stage.panel_scroll(), 0);
    driver.lift();
    driver.settle();
    assert!(driver.stage.panel_scroll() > 0);
    driver.swipe(left, right, 200_000);
    driver.settle();
    assert_eq!(driver.stage.panel_scroll(), 0);
    driver.swipe(Point::new(233, 420), Point::new(233, 80), 200_000);
    driver.settle();

    open_events(&mut driver);
    driver.swipe(right, left, 200_000);
    assert_eq!(driver.stage.drawer().unwrap().root(), Root::Events);
    driver.settle();
    assert_eq!(driver.stage.drawer().unwrap().root(), Root::Messages);
    driver.swipe(left, right, 200_000);
    driver.settle();
    assert_eq!(driver.stage.drawer().unwrap().root(), Root::Events);
}

/// A tapped row takes the panel before its screen shows, and flickers as the screen goes back.
#[test]
fn a_row_opens_its_screen_and_flickers_on_the_way_back() {
    let mut driver = settled_on(Screen::Clock);
    check_damage(&mut driver);
    open_settings(&mut driver);
    let row = Cell::Brightness.bounds(0);
    let corner = row.top_left + Point::new(20, 60);
    driver.tap(row.center());
    assert!(driver.stage.page().is_some(), "the screen is in place");
    let seen = |driver: &Driver| pixel(driver, corner.x, corner.y);
    assert_eq!(seen(&driver), wipe::SETTINGS);
    driver.wait(3 * STEP);
    assert_eq!(pixel(&driver, 233, 460), wipe::SETTINGS);
    driver.wait(3 * STEP);
    assert_ne!(pixel(&driver, 233, 460), wipe::SETTINGS);
    driver.wait(SECOND / 2);

    driver.tap(Point::new(120, 120));
    assert!(driver.stage.page().is_none());
    assert_eq!(seen(&driver), wipe::SETTINGS);
    let took = changes_for(&mut driver);
    let back = Micros::from(notice::BACK) * STEP;
    assert!(took <= back + 2 * FRAME, "{took}");
    assert_eq!(seen(&driver), chrome::BLACK);
}

/// In the drawer too, a tap that goes on floods the panel, and the row it was on flickers on the
/// way back.
#[test]
fn a_conversation_opens_from_its_row_and_flickers_on_the_way_back() {
    let mut driver = settled_on(Screen::Clock);
    let now = driver.now();
    driver.mesh.as_mut().unwrap().conversations(now);
    check_damage(&mut driver);
    open_events(&mut driver);
    driver.swipe(Point::new(380, 250), Point::new(80, 250), 250_000);
    driver.settle();
    let child = |driver: &Driver| driver.stage.drawer().and_then(|drawer| drawer.child());
    let row = Point::new(233, 165);
    driver.tap(row);
    assert!(matches!(child(&driver), Some(Child::Thread(_))));
    assert_eq!(
        pixel(&driver, 20, row.y),
        chrome::VIOLET,
        "about the finger"
    );
    driver.wait(2 * STEP);
    assert_eq!(pixel(&driver, 233, 460), chrome::VIOLET, "all of it");
    assert!(changes_for(&mut driver) <= 3 * STEP);

    driver.tap(Point::new(233, 25));
    assert_eq!(child(&driver), None);
    assert_eq!(pixel(&driver, 30, row.y), chrome::VIOLET, "the row");
    assert_eq!(pixel(&driver, 30, row.y + 90), chrome::BLACK, "the next");
    let back = Micros::from(notice::BACK) * STEP;
    assert!(changes_for(&mut driver) <= back + 2 * FRAME);
}

/// The group screens open like the settings do, and the code to compare lands before it shows.
#[test]
fn a_pairing_opens_its_screens_and_lands_its_code() {
    let mut driver = settled_on(Screen::Clock);
    check_damage(&mut driver);
    open_settings(&mut driver);
    driver.swipe(Point::new(380, 250), Point::new(80, 250), 250_000);
    driver.settle();
    let open = |driver: &mut Driver, x, y| {
        driver.tap(Point::new(x, y));
        assert_eq!(pixel(driver, 20, y), wipe::SETTINGS, "({x}, {y})");
        driver.settle();
    };
    driver.tap(Cell::Group.bounds(466).center());
    driver.settle();
    open(&mut driver, 307, 353);
    // BACK shows what it leads to at once.
    driver.tap(Point::new(120, 115));
    assert!(changes_for(&mut driver) <= 2 * FRAME);
    open(&mut driver, 307, 353);
    open(&mut driver, 156, 353);
    open(&mut driver, 233, 353);
    driver.wait(3 * SECOND);
    driver.tap(Point::new(233, 230));
    let code = |driver: &Driver| driver.stage.group_text().any(|text| text == "482 731");
    while !code(&driver) {
        driver.step(Input::default());
    }
    assert_eq!(pixel(&driver, 20, 214), chrome::WHITE, "guides");
    assert_eq!(pixel(&driver, 100, 250), chrome::BLACK);
    driver.wait(STEP);
    assert_eq!(pixel(&driver, 20, 250), chrome::WHITE, "a bar");
    driver.wait(3 * STEP);
    assert_eq!(pixel(&driver, 233, 110), chrome::BLACK);
    assert!(!driver.stage.is_changing(), "the code shows");
    driver.wait(2 * SECOND);
}

/// A touch as a screen opens goes to that screen.
#[test]
fn a_touch_ends_an_opening_and_counts() {
    let mut driver = settled_on(Screen::Clock);
    open_settings(&mut driver);
    driver.tap(Cell::Brightness.bounds(0).center());
    let level = driver.stage.peripherals().brightness;
    let update = driver.touch(Some(Point::new(120, 120)));
    assert_eq!(update.brightness, None);
    assert_ne!(pixel(&driver, 233, 460), wipe::SETTINGS);
    driver.lift();
    assert!(driver.stage.page().is_none(), "CANCEL was taken");
    assert_eq!(driver.stage.peripherals().brightness, level);
}

#[test]
fn a_wake_builds_every_face_in() {
    let faces = [Screen::Members, Screen::Compass];
    for (screen, always_on) in faces
        .into_iter()
        .flat_map(|screen| [(screen, AlwaysOn::Off), (screen, AlwaysOn::Dim)])
    {
        let mut driver = settled_with(screen, always_on);
        check_damage(&mut driver);
        driver.key(Key::Short);
        driver.wait(SECOND);
        driver.key(Key::Short);
        assert_eq!(driver.stage.screen(), screen);
        if always_on == AlwaysOn::Off {
            assert_ne!(pixel(&driver, 110, 130), chrome::WHITE);
            driver.wait(rest::PANEL_WAKE);
        } else {
            // The time still shows about the first of it.
            assert_eq!(pixel(&driver, 110, 130), chrome::WHITE);
            if screen == Screen::Compass {
                assert!(ringed(&driver, chrome::WHITE) < 50, "no ring yet");
                driver.wait(Micros::from(rouse::TURNED) * STEP);
            }
        }
        if screen == Screen::Members {
            assert_eq!(pixel(&driver, 233, 200), chrome::PURPLE);
            driver.wait(Micros::from(scan::DONE) * STEP);
            assert_ne!(pixel(&driver, 233, 5), chrome::PURPLE);
        } else {
            assert!(ringed(&driver, chrome::WHITE) > 300);
            driver.wait(Micros::from(ring::CLOSED) * STEP);
            assert_eq!(driver.stage.accents().closing, None);
        }
        driver.wait(SECOND);
        assert!(!driver.stage.is_changing(), "{screen:?}");
    }
}

/// The slide's colour takes the panel and shuts, and the board powers off only once it is dark.
#[test]
fn powering_off_shuts_the_panel_before_the_power_goes() {
    let mut driver = settled_on(Screen::Clock);
    check_damage(&mut driver);
    driver.ask_power_off();
    driver.swipe(Point::new(113, 258), Point::new(400, 258), 300_000);
    let confirmed = driver.stage.power_off().unwrap().confirmed().unwrap();
    assert_eq!(pixel(&driver, 5, 233), chrome::ORANGE);
    let mut lit = Vec::new();
    loop {
        let update = driver.step(Input::default());
        lit.push(
            (0..466)
                .filter(|&y| pixel(&driver, 233, y) != chrome::BLACK)
                .count(),
        );
        if update.power_off {
            assert_eq!(
                (update.brightness, update.display_on),
                (Some(0), Some(false))
            );
            break;
        }
        assert_eq!(update.brightness, None);
    }
    assert!(driver.now() >= confirmed + power_off::SHUT);
    assert_eq!(lit.last(), Some(&0));
    assert!(lit.contains(&120) && lit.contains(&4), "{lit:?}");
}

/// A notice that has had its time goes in three cuts, and a touch takes it away at once.
#[test]
fn a_notice_leaves_as_it_came() {
    let mut driver = settled_on(Screen::Clock);
    check_damage(&mut driver);
    message(&mut driver);
    while driver.stage.toast().is_some() {
        driver.step(Input::default());
    }
    let edge = TOAST.top_left + Point::new(20, 0);
    assert_eq!(pixel(&driver, edge.x, edge.y), chrome::VIOLET);
    driver.wait(3 * STEP);
    assert_ne!(pixel(&driver, edge.x, edge.y), chrome::VIOLET);
    assert!(!driver.stage.is_changing());
}

/// A notice on its way out as the power key rests the screen goes at once, rather than standing on
/// the always-on face.
#[test]
fn a_leaving_notice_does_not_stay_on_the_always_on_face() {
    let mut driver = settled_on(Screen::Clock);
    message(&mut driver);
    while driver.stage.toast().is_some() {
        driver.step(Input::default());
    }
    driver.key(Key::Short);
    driver.settle();
    assert_eq!(driver.stage.rest(), Rest::AlwaysOn);
    let edge = TOAST.top_left + Point::new(20, 0);
    assert_eq!(pixel(&driver, edge.x, edge.y), chrome::BLACK);
}

/// The step that closes the help page or the power-off confirmation over a group screen draws
/// that screen, not black.
#[test]
fn a_group_screen_shows_as_soon_as_what_lay_over_it_closes() {
    let over: [fn(&mut Driver); 2] = [
        |driver| _ = driver.key(Key::Long),
        |driver| driver.ask_power_off(),
    ];
    for open in over {
        let mut driver = settled_on(Screen::Clock);
        open_settings(&mut driver);
        driver.swipe(Point::new(380, 250), Point::new(80, 250), 250_000);
        driver.settle();
        driver.tap(Cell::Group.bounds(466).center());
        driver.settle();
        let picture = |driver: &Driver| {
            let mut fb = FB::boxed();
            driver.stage.draw(&mut *fb);
            fb
        };
        let before = picture(&driver);
        open(&mut driver);
        driver.wait(SECOND / 2);
        assert!(differing(&picture(&driver), &before) > 0);
        driver.cover();
        assert!(driver.stage.help().is_none() && driver.stage.power_off().is_none());
        assert_eq!(differing(&picture(&driver), &before), 0);
    }
}

/// Leaving the group takes the panel in the slide's colour, and what came of it shows under it.
#[test]
fn a_slide_that_gives_something_up_floods_the_panel() {
    let mut driver = settled_on(Screen::Clock);
    check_damage(&mut driver);
    open_settings(&mut driver);
    driver.swipe(Point::new(400, 250), Point::new(80, 250), 200_000);
    driver.settle();
    for (x, y) in [(233, 190), (233, 247), (310, 353), (233, 353)] {
        driver.tap(Point::new(x, y));
        driver.wait(SECOND / 2);
    }
    let updates = driver.swipe(Point::new(149, 353), Point::new(330, 353), 300_000);
    assert!(
        updates
            .iter()
            .any(|update| update.mesh == Some(Request::Leave))
    );
    let track = Point::new(60, 353);
    assert_eq!(pixel(&driver, track.x, track.y), chrome::ORANGE);
    assert_eq!(pixel(&driver, 233, 100), chrome::BLACK);
    driver.wait(2 * STEP);
    assert_eq!(pixel(&driver, 233, 5), chrome::ORANGE);
    driver.wait(4 * STEP);
    assert_ne!(pixel(&driver, 233, 5), chrome::ORANGE);
    driver.wait(SECOND);
    assert!(driver.stage.mesh().group.is_none());
}
