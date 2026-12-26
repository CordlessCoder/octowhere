//! Calling the group for help from the power key, and what a call shows everyone, driven through
//! the stage as on the device.

mod common;

use common::{Buffers, differing, sleeps_between_changes};
use embedded_graphics::prelude::Point;
use octowhere_sound::Cue;
use octowhere_ui::{
    chrome::{Dirty, FB},
    ui::{
        drawer::{Child, TOAST_COMPACT},
        events::{CallState, Kind},
        group::view::{Carriage, GroupView, MessageKind, MessagesView, Request, Thread},
        help,
        rest::{Rest, Timeout},
        screens::{Gnss, GnssHealth, PeripheralState, Screen},
        stage::{Input, Key, Sensors, Stage, Update},
    },
};
use octowhere_ui_script::{
    Driver, POWER_OFF,
    sim::{self, Arrival, Sim},
};

const SECOND: u64 = 1_000_000;

fn start(group: Option<GroupView>) -> Driver<'static> {
    start_resting(group, Timeout::Seconds15)
}

fn start_resting(group: Option<GroupView>, timeout: Timeout) -> Driver<'static> {
    let mut driver = Driver::on(Screen::Clock);
    driver.stage = Stage::new(PeripheralState {
        timeout,
        brightness: 120,
        ..PeripheralState::default()
    });
    driver.stage.use_messages(Box::leak(MessagesView::boxed()));
    driver.stage.show(Screen::Clock);
    driver.wait(600_000);
    driver.mesh = Some(Sim::new(group));
    driver.wait(100_000);
    driver
}

/// In a group of four.
fn grouped() -> Driver<'static> {
    start(Some(sim::group(4, 700_000)))
}

fn mesh<'a>(driver: &'a mut Driver<'_>) -> &'a mut Sim {
    driver.mesh.as_mut().expect("a simulated mesh")
}

fn shows(driver: &Driver, text: &str) -> bool {
    driver.stage.help_text().any(|each| each == text)
}

fn slide_to_call(driver: &mut Driver) -> Vec<Update> {
    driver.swipe(Point::new(110, 244), Point::new(370, 244), 300_000)
}

fn slide_to_call_off(driver: &mut Driver) -> Vec<Update> {
    driver.swipe(Point::new(110, 372), Point::new(370, 372), 300_000)
}

/// The GNSS receiver stops answering for good, which a toast tells of with its age.
fn lose_gnss(driver: &mut Driver) {
    driver.sensors(Sensors {
        gnss: Gnss {
            health: GnssHealth {
                recovering: true,
                failed_resets: 3,
                ..GnssHealth::default()
            },
            ..Gnss::default()
        },
        ..Sensors::default()
    });
    driver.wait(50_000);
}

fn drawn(driver: &Driver) -> Box<FB> {
    let mut fb = FB::boxed();
    driver.stage.draw(&mut *fb);
    fb
}

/// Every request the updates carried, but reading a message.
fn asked(updates: &[Update]) -> Vec<Request> {
    updates.iter().filter_map(|update| update.mesh).collect()
}

/// A long press and one slide call for help, also from a dark screen, and nothing less does.
#[test]
fn a_long_press_and_a_slide_call_for_help() {
    let mut driver = grouped();
    driver.key(Key::Short);
    assert_eq!(driver.stage.rest(), Rest::Off);
    driver.key(Key::Long);
    driver.wait(500_000);
    assert!(shows(&driver, "SLIDE TO CALL FOR HELP"));
    assert!(shows(&driver, "Tells all 3 other members,"));
    let short = driver.swipe(Point::new(110, 244), Point::new(300, 244), 300_000);
    assert_eq!(asked(&short), []);
    driver.tap(Point::new(110, 244));
    driver.wait(500_000);
    assert!(shows(&driver, "SLIDE TO CALL FOR HELP"));

    let updates = slide_to_call(&mut driver);
    assert_eq!(asked(&updates), [Request::Help]);
    let sounds: Vec<_> = updates.iter().filter_map(|update| update.sound).collect();
    assert_eq!(sounds.len(), 1);
    assert_eq!(sounds[0].cue, Cue::HelpCalled);
    driver.wait(500_000);
    assert!(shows(&driver, "WAITING TO SEND"));
    driver.wait(3 * SECOND);
    assert!(shows(&driver, "SENT, NOBODY HAS CONFIRMED"));
    driver.wait(8 * SECOND);
    assert!(shows(&driver, "REACHED 1 OF 3 DEVICES"));
}

/// The key opens an open call rather than another, and a slide calls it off.
#[test]
fn an_open_call_comes_back_on_the_key_and_a_slide_calls_it_off() {
    let mut driver = grouped();
    driver.key(Key::Long);
    slide_to_call(&mut driver);
    driver.wait(12 * SECOND);
    driver.tap(Point::new(233, 25));
    driver.wait(200_000);
    assert!(driver.stage.help().is_none());
    driver.key(Key::Long);
    driver.wait(200_000);
    assert!(shows(&driver, "SLIDE WHEN HELP IS OVER"));
    // The slide that calls does nothing here.
    assert_eq!(asked(&slide_to_call(&mut driver)), []);
    assert_eq!(asked(&slide_to_call_off(&mut driver)), [Request::HelpOver]);
    driver.wait(500_000);
    assert!(shows(&driver, "HELP IS OVER"));
    assert!(shows(&driver, "Waiting to tell the others."));
    driver.wait(3 * SECOND);
    assert!(shows(&driver, "The others have been sent word."));
    driver.key(Key::Long);
    driver.wait(100_000);
    assert!(shows(&driver, "SLIDE TO CALL FOR HELP"));
}

/// A mesh that does not take a call up is not shown as though it had.
#[test]
fn a_call_that_was_not_taken_up_says_so() {
    let mut driver = grouped();
    driver.key(Key::Long);
    slide_to_call(&mut driver);
    mesh(&mut driver).change_messages(MessagesView::clear);
    driver.wait(4 * SECOND);
    assert!(shows(&driver, "Not sent. Slide again."));
    assert_eq!(asked(&slide_to_call(&mut driver)), [Request::Help]);
}

#[test]
fn nobody_can_be_called_without_a_radio_or_others() {
    let mut alone = sim::group(4, 700_000);
    for member in alone.members.iter_mut().skip(1) {
        *member = None;
    }
    let mut radio = grouped();
    mesh(&mut radio).view_mut().radio = false;
    for (mut driver, says) in [
        (radio, "NO RADIO"),
        (start(None), "NO GROUP"),
        (start(Some(alone)), "NO OTHER MEMBERS"),
    ] {
        driver.wait(100_000);
        driver.key(Key::Long);
        driver.wait(200_000);
        assert!(shows(&driver, says), "{says}");
        assert_eq!(asked(&slide_to_call(&mut driver)), [], "{says}");
        // Powering off is still there.
        driver.tap(octowhere_ui_script::POWER_OFF);
        driver.wait(100_000);
        assert!(driver.stage.power_off().is_some(), "{says}");
    }
}

#[test]
fn the_page_closes_by_itself_and_full_brightness_is_kept() {
    let mut driver = grouped();
    driver.key(Key::Long);
    let updates = driver.tap(Point::new(160, 391));
    let stored = updates.iter().any(|update| update.store.is_some());
    assert!(stored && driver.stage.shown_level() == u8::MAX);
    driver.wait(help::TIMEOUT + 100_000);
    assert!(driver.stage.help().is_none());
    assert_eq!(driver.stage.peripherals().brightness, u8::MAX);
}

/// A member's call wakes the screen, rings over anything, and its notice stays until touched,
/// also through a rest.
#[test]
fn a_members_call_stays_until_it_is_touched() {
    let mut driver = grouped();
    driver.key(Key::Short);
    let now = driver.now();
    mesh(&mut driver).call(2, true, 0, now);
    let updates: Vec<_> = (0..20).map(|_| driver.step(Input::default())).collect();
    let cues: Vec<_> = updates.iter().filter_map(|update| update.sound).collect();
    assert_eq!(cues.iter().map(|s| s.cue).collect::<Vec<_>>(), [Cue::Help]);
    let toast = driver.stage.toast().expect("a notice");
    driver.wait(8 * SECOND);
    assert_eq!(driver.stage.toast(), Some(toast));
    // The screen still rests, and wakes to the notice.
    driver.wait(20 * SECOND);
    assert_eq!(
        (driver.stage.rest(), driver.stage.toast()),
        (Rest::Off, None)
    );
    driver.key(Key::Short);
    driver.wait(500_000);
    assert_eq!(driver.stage.toast(), Some(toast));
    // Another notice does not end it.
    let now = driver.now();
    mesh(&mut driver).arrive(
        Arrival {
            from: 1,
            to: None,
            text: "Where are you?",
            ago: 0,
            carriage: Carriage::Received,
            unread: true,
        },
        now,
    );
    driver.wait(SECOND);
    assert_ne!(driver.stage.toast(), Some(toast));
    driver.wait(5 * SECOND);
    assert_eq!(driver.stage.toast(), Some(toast));
    driver.tap(Point::new(233, 100));
    driver.wait(SECOND);
    assert_eq!(driver.stage.toast(), None);
    let event = driver.stage.events().get(toast).expect("it stays an event");
    assert!(event.calls() && !event.unread);
}

/// From the notice, one tap shows the caller on the member face, and one answers.
#[test]
fn a_call_leads_to_its_caller_and_to_an_answer() {
    let mut driver = grouped();
    let now = driver.now();
    let device = mesh(&mut driver)
        .view()
        .group
        .unwrap()
        .member(2)
        .unwrap()
        .device;
    mesh(&mut driver).call(2, true, 0, now);
    driver.wait(SECOND);
    let event = driver.stage.toast().expect("a notice");
    driver.tap(Point::new(233, 360));
    driver.wait(SECOND);
    let child = |driver: &Driver| driver.stage.drawer().and_then(|drawer| drawer.child());
    assert_eq!(child(&driver), Some(Child::Event(event)));
    driver.tap(Point::new(306, 391));
    driver.wait(300_000);
    assert_eq!(
        child(&driver),
        Some(Child::Phrases(Thread::Member(2, device)))
    );
    driver.tap(Point::new(233, 25));
    driver.settle();
    driver.wait(SECOND);
    // Back to the event, by its row at the top of the list.
    driver.cover();
    driver.settle();
    driver.swipe(Point::new(233, 430), Point::new(233, 120), 250_000);
    driver.settle();
    driver.tap(Point::new(233, 200));
    driver.wait(300_000);
    driver.tap(Point::new(160, 391));
    driver.settle();
    assert_eq!(driver.stage.screen(), Screen::Members);
    assert_eq!(driver.stage.member(), Some(2));
}

/// A caller whose position is not known is not looked for on the member face, which would show
/// somebody else, but can still be answered.
#[test]
fn a_caller_without_a_position_is_not_looked_for() {
    let mut driver = grouped();
    let now = driver.now();
    mesh(&mut driver).call(3, true, 0, now);
    driver.wait(SECOND);
    driver.tap(Point::new(233, 360));
    driver.wait(SECOND);
    let screen = driver.stage.screen();
    driver.tap(Point::new(160, 391));
    driver.settle();
    assert!(driver.stage.drawer().is_some());
    assert_eq!(driver.stage.screen(), screen);
    driver.tap(Point::new(306, 391));
    driver.wait(300_000);
    let child = driver.stage.drawer().and_then(|drawer| drawer.child());
    assert!(matches!(child, Some(Child::Phrases(Thread::Member(3, _)))));
}

/// Gives the device a position, from a fix it has now or no longer has.
fn place(driver: &mut Driver, fix: bool) {
    driver.sensors(Sensors {
        gnss: Gnss {
            fix,
            position: Some((533_498_000, -62_603_000)),
            ..Gnss::default()
        },
        ..Sensors::default()
    });
}

/// A distance to a caller says how old it is, and nothing is measured from a fix that has gone.
#[test]
fn a_callers_distance_says_when_it_was() {
    let mut driver = start_resting(Some(sim::group(4, 700_000)), Timeout::Never);
    place(&mut driver, true);
    let now = driver.now();
    mesh(&mut driver).call(2, true, 0, now);
    driver.wait(SECOND);
    driver.tap(Point::new(233, 360));
    driver.wait(SECOND);
    let line = |driver: &Driver, end: &str| {
        let mut text = driver.stage.drawer_text();
        text.any(|line| line.contains(" from here") && line.ends_with(end))
    };
    assert!(line(&driver, "from here, 2 min ago."));
    driver.wait(60 * SECOND);
    assert!(line(&driver, "from here, 3 min ago."));
    driver.wait(3_600 * SECOND);
    assert!(line(&driver, "from here, 1 h ago."));
    place(&mut driver, false);
    driver.wait(SECOND);
    assert!(!line(&driver, ""));
}

/// The caller's list measures only from a fix, says when an old position was, and puts the
/// members whose devices have the call first.
#[test]
fn the_caller_sees_who_has_the_call_and_how_old_their_positions_are() {
    let mut driver = grouped();
    place(&mut driver, true);
    driver.key(Key::Long);
    slide_to_call(&mut driver);
    driver.wait(SECOND);
    let old = |driver: &Driver| {
        let mut text = driver.stage.help_text();
        text.any(|line| line.starts_with("HEARD") && line.contains(" / POSITION "))
    };
    let names = |driver: &Driver| -> Vec<String> {
        let names = driver.stage.help_text().filter(|text| {
            ["NORTH-1", "RIDGE", "RIVER"]
                .iter()
                .any(|name| text.starts_with(name))
        });
        names.map(String::from).collect()
    };
    assert!(old(&driver));
    // One position is recent, one is 40 minutes old, and one was never known.
    assert!(names(&driver)[0].starts_with("RIDGE"));
    assert_eq!(names(&driver)[2], "RIVER");
    mesh(&mut driver).change_messages(|messages| {
        let call = messages.calls().next_back().unwrap().id;
        messages.get_mut(call).unwrap().reached = 1 << 3;
    });
    driver.wait(100_000);
    assert_eq!(names(&driver)[0], "RIVER");
    place(&mut driver, false);
    driver.wait(100_000);
    assert!(shows(&driver, "NO OWN FIX") && !old(&driver));
}

/// A removed device can still call, but is not told that everyone gets it.
#[test]
fn a_removed_device_is_told_that_its_call_may_not_arrive() {
    let mut driver = grouped();
    let now = driver.now();
    mesh(&mut driver).removed_by(2, now);
    driver.key(Key::Long);
    driver.wait(200_000);
    assert!(shows(&driver, "Others may not get your call."));
    assert!(!shows(&driver, "Tells all 3 other members,"));
    assert_eq!(asked(&slide_to_call(&mut driver)), [Request::Help]);
}

/// The member face's word that someone calls leads to them, and to the page of one's own call.
#[test]
fn the_member_face_leads_to_who_calls() {
    let mut driver = grouped();
    place(&mut driver, true);
    driver.stage.show(Screen::Members);
    driver.wait(200_000);
    let status = Point::new(233, 136);
    let says = |driver: &Driver, line: &str| {
        let mut text = driver.stage.members_text();
        text.any(|text| text == line)
    };
    for (id, line) in [(1, "HELP / NORTH-1  >"), (3, "HELP / RIVER")] {
        let now = driver.now();
        mesh(&mut driver).call(id, true, 0, now);
        driver.wait(SECOND);
        driver.tap(Point::new(233, 40));
        driver.wait(100_000);
        assert!(says(&driver, line), "{line}");
        if id == 1 {
            driver.tap(Point::new(233, 200));
            driver.wait(100_000);
            driver.tap(status);
            driver.wait(100_000);
            assert_eq!(driver.stage.member(), Some(1));
        }
    }
    driver.key(Key::Long);
    slide_to_call(&mut driver);
    driver.wait(SECOND);
    driver.tap(Point::new(233, 25));
    driver.wait(200_000);
    assert!(says(&driver, "YOU CALLED FOR HELP  >"));
    driver.tap(status);
    driver.wait(200_000);
    assert!(driver.stage.help().is_some_and(help::Help::called));
}

#[test]
fn a_call_ends_when_its_caller_says_so_and_only_then_can_be_dismissed() {
    let mut driver = grouped();
    let now = driver.now();
    mesh(&mut driver).call(2, true, 0, now);
    driver.wait(SECOND);
    let id = driver.stage.toast().expect("a notice");
    let state = |driver: &Driver| match driver.stage.events().get(id).map(|event| event.kind) {
        Some(Kind::Help(call)) => Some(call.state),
        _ => None,
    };
    assert_eq!(state(&driver), Some(CallState::Open));
    assert!(driver.stage.events().get(id).unwrap().protected().is_some());
    let now = driver.now();
    mesh(&mut driver).call(2, false, 0, now);
    driver.wait(SECOND);
    assert_eq!(state(&driver), Some(CallState::Over));
    assert!(driver.stage.events().get(id).unwrap().protected().is_none());
    // A call that only aged away was never called off.
    let now = driver.now();
    mesh(&mut driver).call(1, true, 0, now);
    driver.wait(SECOND);
    let id = driver.stage.toast().expect("another notice");
    mesh(&mut driver)
        .change_messages(|messages| messages.retain(|each| each.kind != MessageKind::Help));
    driver.wait(SECOND);
    let kind = driver.stage.events().get(id).map(|event| event.kind);
    assert!(matches!(kind, Some(Kind::Help(call)) if call.state == CallState::Lapsed));
}

/// A call can come before its caller's record. Learning whose device called neither tells of it
/// again nor ends it.
#[test]
fn a_call_whose_caller_is_known_only_later_stays_one_event() {
    let mut driver = grouped();
    let now = driver.now();
    let group = mesh(&mut driver).view().group.unwrap();
    let member = *group.member(2).unwrap();
    let message = mesh(&mut driver).call(2, true, 0, now);
    let peer = |driver: &mut Driver, device, name| {
        mesh(driver).change_messages(|messages| {
            messages.get_mut(message).unwrap().set_peer(device, name);
        });
    };
    peer(&mut driver, [0; 8], member.name);
    driver.wait(SECOND);
    let id = driver.stage.toast().expect("a notice");
    let told = driver.stage.events().get(id).unwrap().at;
    peer(&mut driver, member.device, member.name);
    driver.wait(SECOND);
    let calls = (driver.stage.events().ordered()).filter(|event| event.calls());
    assert_eq!(calls.count(), 1);
    let event = driver.stage.events().get(id).unwrap();
    assert_eq!(event.at, told);
    assert!(matches!(event.kind, Kind::Help(call)
        if call.state == CallState::Open && call.device == member.device));
    let now = driver.now();
    mesh(&mut driver).call(2, false, 0, now);
    driver.wait(SECOND);
    let kind = driver.stage.events().get(id).map(|event| event.kind);
    assert!(matches!(kind, Some(Kind::Help(call)) if call.state == CallState::Over));
}

/// The caller sees an answer as it comes, over the page that calls it off. One that comes while
/// the page asks whether to call waits until it has been answered.
#[test]
fn an_answer_shows_over_an_open_call_and_waits_behind_the_slide_that_calls() {
    let mut driver = grouped();
    driver.key(Key::Long);
    driver.wait(200_000);
    answer(&mut driver);
    assert!(driver.stage.help().is_some() && driver.stage.toast().is_none());
    slide_to_call(&mut driver);
    driver.wait(SECOND);
    assert!(driver.stage.help().is_some_and(help::Help::called));
    assert!(driver.stage.toast().is_some());
    driver.wait(6 * SECOND);
    assert!(driver.stage.toast().is_none());
    answer(&mut driver);
    assert!(driver.stage.help().is_some_and(help::Help::called));
    assert!(driver.stage.toast().is_some());
    driver.wait(SECOND / 2);
    driver.tap(TOAST_COMPACT.center());
    driver.settle();
    assert!(driver.stage.help().is_none());
    let child = driver.stage.drawer().and_then(|drawer| drawer.child());
    assert!(matches!(child, Some(Child::Thread(Thread::Member(1, _)))));
}

fn answer(driver: &mut Driver) {
    answer_comes(driver);
    driver.wait(300_000);
}

fn answer_comes(driver: &mut Driver) {
    let now = driver.now();
    mesh(driver).arrive(
        Arrival {
            from: 1,
            to: Some(0),
            text: "On my way",
            ago: 0,
            carriage: Carriage::Received,
            unread: true,
        },
        now,
    );
}

fn call(driver: &mut Driver, from: u8) -> Vec<Cue> {
    let now = driver.now();
    mesh(driver).call(from, true, 0, now);
    let updates: Vec<_> = (0..20).map(|_| driver.step(Input::default())).collect();
    let cues = updates.iter().filter_map(|update| update.sound);
    cues.map(|sound| sound.cue).collect()
}

/// A member's call shows over the drawer, whose list may be scrolled elsewhere, and its notice
/// leads from there to the call.
#[test]
fn a_call_shows_over_the_drawer() {
    let mut driver = grouped();
    driver.swipe(Point::new(233, 430), Point::new(233, 120), 250_000);
    driver.settle();
    assert!(driver.stage.drawer().is_some());
    assert_eq!(call(&mut driver, 2), [Cue::Help]);
    let event = driver.stage.toast().expect("a notice");
    driver.tap(TOAST_COMPACT.center());
    driver.wait(SECOND);
    let child = driver.stage.drawer().and_then(|drawer| drawer.child());
    assert_eq!(child, Some(Child::Event(event)));
}

/// A toast's age counts on, but not once the screen has gone dark over it.
#[test]
fn a_dark_screen_sleeps_after_a_toast_nobody_touched() {
    let mut driver = grouped();
    let now = driver.now();
    mesh(&mut driver).call(2, true, 0, now);
    driver.wait(40 * SECOND);
    assert_eq!(driver.stage.rest(), Rest::Off);
    sleeps_between_changes(&mut driver, 5 * SECOND, "timed out");

    driver.key(Key::Short);
    driver.wait(SECOND);
    assert_eq!(driver.stage.rest(), Rest::Awake);
    lose_gnss(&mut driver);
    assert!(driver.stage.toast().is_some());
    driver.key(Key::Short);
    driver.wait(SECOND);
    assert_eq!(driver.stage.rest(), Rest::Off);
    sleeps_between_changes(&mut driver, 5 * SECOND, "rested by the key");
}

/// The page of a call under way shows toasts, which POWER OFF takes away with it.
#[test]
fn power_off_from_an_open_call_takes_its_toast_away() {
    let mut driver = grouped();
    driver.key(Key::Long);
    driver.wait(500_000);
    slide_to_call(&mut driver);
    driver.wait(3 * SECOND);
    lose_gnss(&mut driver);
    assert!(driver.stage.toast().is_some());
    // Too soon after the toast to be meant for it, so the touch does not end it.
    driver.tap(Point::new(292, 426));
    assert!(driver.stage.power_off().is_some());
    assert_eq!(driver.stage.toast_text().count(), 0);
}

/// Once the call is over its page shows no toasts, so one that came under the finger waits for the
/// page to close.
#[test]
fn a_toast_that_comes_as_a_call_is_called_off_waits_for_the_page_to_close() {
    let mut driver = grouped();
    driver.key(Key::Long);
    driver.wait(500_000);
    slide_to_call(&mut driver);
    driver.wait(3 * SECOND);
    for x in (110..=370).step_by(20) {
        driver.touch(Some(Point::new(x, 372)));
    }
    answer_comes(&mut driver);
    driver.touch(Some(Point::new(370, 372)));
    driver.stroke(&[]);
    driver.wait(500_000);
    assert!(driver.stage.help().is_some_and(|help| !help.called()));
    sleeps_between_changes(&mut driver, 7 * SECOND, "with the call over");
    driver.cover();
    driver.wait(500_000);
    assert!(driver.stage.toast().is_some());
}

/// What HELP lay over follows what happened meanwhile before it shows again.
#[test]
fn help_closes_onto_the_events_once_its_event_has_gone() {
    let mut driver = grouped();
    let now = driver.now();
    mesh(&mut driver).request_removal(1, 2, 480 * SECOND, now);
    driver.wait(700_000);
    driver.tap(Point::new(233, 360));
    driver.wait(1_500_000);
    assert!(driver.stage.drawer_text().any(|line| line == "DECLINE"));
    driver.key(Key::Long);
    driver.wait(300_000);
    mesh(&mut driver).view_mut().removals = Default::default();
    driver.wait(300_000);
    driver.cover();
    assert!(driver.stage.help().is_none());
    assert!(driver.stage.drawer_text().any(|line| line == "EVENTS"));
}

/// Closing what the power key opened brings the unread arc back with the screen under it.
#[test]
fn the_arc_is_back_as_the_power_keys_page_closes() {
    let opens: [fn(&mut Driver); 2] = [
        |driver| _ = driver.key(Key::Long),
        |driver| driver.ask_power_off(),
    ];
    for open in opens {
        let mut driver = grouped();
        answer(&mut driver);
        driver.wait(8 * SECOND);
        open(&mut driver);
        driver.wait(SECOND);
        driver.cover();
        assert!(driver.stage.help().is_none() && driver.stage.power_off().is_none());
        let closed = drawn(&driver);
        driver.step(Input::default());
        assert_eq!(differing(&closed, &drawn(&driver)), 0);
    }
}

/// A member's call takes the place of the page that asks whether to power off, though not from
/// under a finger on its slide. Another event waits for that page to close.
#[test]
fn a_call_ends_a_power_off_not_yet_confirmed() {
    let mut driver = grouped();
    driver.ask_power_off();
    driver.wait(500_000);
    answer(&mut driver);
    assert!(driver.stage.power_off().is_some() && driver.stage.toast().is_none());
    driver.touch(Some(Point::new(113, 257)));
    let now = driver.now();
    mesh(&mut driver).call(2, true, 0, now);
    let updates: Vec<_> = (0..30)
        .map(|_| driver.touch(Some(Point::new(113, 257))))
        .collect();
    let cues = updates.iter().filter_map(|update| update.sound);
    assert_eq!(cues.map(|sound| sound.cue).collect::<Vec<_>>(), [Cue::Help]);
    assert!(driver.stage.power_off().is_some());
    driver.touch(None);
    driver.wait(SECOND);
    assert!(driver.stage.power_off().is_none());
    let event = driver
        .stage
        .toast()
        .and_then(|id| driver.stage.events().get(id));
    assert!(event.is_some_and(|event| event.calls()));
}

/// A finger on the glass as the screen goes dark is forgotten with what it was on, so it neither
/// keeps the frame loop running nor holds back a call that comes later.
#[test]
fn a_call_wakes_a_screen_that_went_dark_under_a_finger() {
    const AT: Option<Point> = Some(Point::new(233, 300));
    let rests: [fn(&mut Driver); 3] = [
        // The key right after a tap.
        |driver| {
            driver.touch(AT);
            driver.touch(None);
            driver.key(Key::Short);
        },
        // The key with the finger down.
        |driver| {
            driver.touch(AT);
            driver.key(Key::Short);
            driver.touch(AT);
            driver.touch(None);
        },
        // A palm over HELP, opened from dark.
        |driver| {
            driver.key(Key::Short);
            driver.wait(2 * SECOND);
            driver.key(Key::Long);
            driver.wait(SECOND);
            driver.touch(AT);
            driver.cover();
        },
    ];
    for (way, rest) in rests.into_iter().enumerate() {
        let mut driver = grouped();
        rest(&mut driver);
        driver.wait(SECOND);
        assert_eq!(driver.stage.rest(), Rest::Off, "way {way}");
        assert!(!driver.stage.in_contact(), "way {way}");
        sleeps_between_changes(&mut driver, 5 * SECOND, &format!("way {way}"));
        let now = driver.now();
        mesh(&mut driver).call(2, true, 0, now);
        driver.wait(SECOND);
        assert_eq!(driver.stage.rest(), Rest::Awake, "way {way}");
        assert!(driver.stage.toast().is_some(), "way {way}");
    }
}

/// A palm lands as a finger before it covers the screen.
#[test]
fn a_palm_that_closes_the_power_keys_page_taps_nothing_under_it() {
    let opens: [fn(&mut Driver); 2] = [
        |driver| _ = driver.key(Key::Long),
        |driver| driver.ask_power_off(),
    ];
    for open in opens {
        let mut driver = grouped();
        driver.swipe(Point::new(233, 80), Point::new(233, 420), 300_000);
        driver.settle();
        open(&mut driver);
        driver.wait(SECOND);
        driver.touch(Some(Point::new(233, 200)));
        driver.cover();
        driver.wait(SECOND);
        assert!(driver.stage.help().is_none() && driver.stage.power_off().is_none());
        assert!(driver.stage.panel_offset() > 0 && driver.stage.page().is_none());
    }
}

/// HELP's POWER OFF comes up where a finger already is.
#[test]
fn a_finger_down_as_help_opens_taps_nothing_on_it() {
    let mut driver = grouped();
    driver.touch(Some(POWER_OFF));
    driver.key(Key::Long);
    driver.lift();
    driver.wait(SECOND);
    assert!(driver.stage.help().is_some());
}

/// A touch that comes with a notice was meant for what it came over: it neither ends the notice
/// nor opens it. Later, a drag from the notice ends it and moves nothing under it.
#[test]
fn a_touch_already_on_its_way_does_not_take_a_notice() {
    let mut driver = grouped();
    let now = driver.now();
    mesh(&mut driver).call(2, true, 0, now);
    driver.wait(100_000);
    let toast = driver.stage.toast().expect("a notice");
    driver.tap(Point::new(233, 360));
    driver.wait(200_000);
    assert!(driver.stage.drawer().is_none());
    driver.tap(Point::new(233, 100));
    assert_eq!(driver.stage.toast(), None);
    let now = driver.now();
    mesh(&mut driver).call(3, true, 0, now);
    driver.wait(100_000);
    let other = driver.stage.toast().expect("another notice");
    assert_ne!(other, toast);
    driver.tap(Point::new(233, 100));
    assert_eq!(driver.stage.toast(), Some(other));
    driver.wait(SECOND / 2);
    let screen = driver.stage.screen();
    driver.swipe(Point::new(320, 360), Point::new(80, 360), 250_000);
    driver.settle();
    assert_eq!(driver.stage.toast(), None);
    assert_eq!(driver.stage.screen(), screen);
}

/// Each frame's damage covers what changed, on the page and on the faces around it.
#[test]
fn the_damage_covers_every_change() {
    let mut driver = grouped();
    let mut buffers = Buffers::new();
    for _ in 0..2 {
        buffers.draw(&driver.stage, &Dirty::new_full());
    }
    let mut check = |driver: &Driver, compare: bool, at: &str| {
        let partial = buffers.draw(&driver.stage, driver.stage.changed());
        if compare {
            let mut whole = FB::boxed();
            driver.stage.draw(&mut *whole);
            let wrong = differing(partial, &whole);
            assert_eq!(wrong, 0, "{at}: {wrong} pixels differ");
        }
    };
    driver.key(Key::Long);
    check(&driver, true, "opened");
    for x in (110..=370).step_by(26) {
        driver.touch(Some(Point::new(x, 244)));
        check(&driver, true, "sliding");
    }
    for frame in 0..13 * 60 {
        driver.touch(None);
        check(&driver, frame < 20 || frame % 40 == 0, "calling");
    }
    let now = driver.now();
    mesh(&mut driver).call(2, true, 0, now);
    for frame in 0..120 {
        driver.step(Input::default());
        check(&driver, frame % 10 == 0, "a call over the page");
    }
    driver.touch(Some(TOAST_COMPACT.center()));
    check(&driver, true, "touched");
    driver.touch(None);
    check(&driver, true, "tapped");
    for frame in 0..30 {
        driver.step(Input::default());
        check(&driver, frame % 2 == 0, "the call opening over the page");
    }
}
