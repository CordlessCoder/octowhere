//! What the stage tells by ear, and how loud.

use embedded_graphics::prelude::Point;
use octowhere_sound::{Cue, Volume};
use octowhere_ui::ui::{
    drawer::Child,
    group::view::{Carriage, End, MessagesView, Phase, Thread},
    panel,
    rest::{Rest, Timeout},
    screens::{Gnss, GnssHealth, PeripheralState, Screen},
    settings::{Choices, Page},
    stage::{Input, Key, Sensors, Stage, Store, Update},
    startup::{Outcome, Part},
};
use octowhere_ui_script::{
    Driver,
    sim::{self, Arrival, Sim},
};

const SECOND: u64 = 1_000_000;

fn start_at(volume: Volume) -> Driver<'static> {
    let mut driver = Driver::on(Screen::Clock);
    driver.stage = Stage::new(PeripheralState {
        timeout: Timeout::Never,
        volume,
        ..PeripheralState::default()
    });
    driver.stage.use_messages(Box::leak(MessagesView::boxed()));
    driver.stage.show(Screen::Clock);
    driver.wait(600_000);
    let now = driver.now();
    driver.mesh = Some(Sim::new(Some(sim::group(4, now))));
    driver.wait(100_000);
    driver
}

fn start() -> Driver<'static> {
    start_at(Volume::Medium)
}

fn rung(updates: &[Update]) -> Vec<Cue> {
    let sounds = updates.iter().filter_map(|update| update.sound);
    sounds.map(|sound| sound.cue).collect()
}

/// What rings while `duration` passes.
fn listen(driver: &mut Driver, duration: u64) -> Vec<Cue> {
    let until = driver.now() + duration;
    let mut updates = Vec::new();
    while driver.now() < until {
        updates.push(driver.step(Input::default()));
    }
    rung(&updates)
}

fn mesh<'a>(driver: &'a mut Driver<'_>) -> &'a mut Sim {
    driver.mesh.as_mut().expect("a simulated mesh")
}

/// Member `from` writes to the group, or to this device alone if `private`.
fn arrive(driver: &mut Driver, from: u8, private: bool, recovered: bool) {
    let now = driver.now();
    let own = driver.stage.mesh().group.as_ref().expect("a group").own;
    mesh(driver).arrive(
        Arrival {
            from,
            to: private.then_some(own),
            text: "Where are you?",
            ago: 0,
            carriage: Carriage::Received,
            unread: !recovered,
        },
        now,
    );
}

fn tap(driver: &mut Driver, x: i32, y: i32) -> Vec<Update> {
    let updates = driver.tap(Point::new(x, y));
    driver.wait(300_000);
    updates
}

fn receiver(driver: &mut Driver, recovering: bool, failed_resets: u8) -> Option<Cue> {
    let update = driver.sensors(Sensors {
        gnss: Gnss {
            health: GnssHealth {
                recovering,
                failed_resets,
                ..GnssHealth::default()
            },
            ..Gnss::default()
        },
        ..Sensors::default()
    });
    update.sound.map(|sound| sound.cue)
}

#[test]
fn a_private_message_sounds_unlike_one_to_the_group() {
    let mut driver = start();
    arrive(&mut driver, 1, false, false);
    assert_eq!(listen(&mut driver, 100_000), [Cue::GroupMessage]);
    driver.wait(4 * SECOND);
    arrive(&mut driver, 1, true, false);
    assert_eq!(listen(&mut driver, 100_000), [Cue::PrivateMessage]);
}

#[test]
fn a_run_of_messages_rings_once_but_a_private_one_among_them_is_heard() {
    let mut driver = start();
    let mut heard = Vec::new();
    for from in [1, 2, 3] {
        arrive(&mut driver, from, false, false);
        heard.extend(listen(&mut driver, 500_000));
    }
    assert_eq!(heard, [Cue::GroupMessage]);
    arrive(&mut driver, 1, true, false);
    assert_eq!(listen(&mut driver, 100_000), [Cue::PrivateMessage]);
    driver.wait(4 * SECOND);
    arrive(&mut driver, 1, false, false);
    assert_eq!(listen(&mut driver, 100_000), [Cue::GroupMessage]);
}

#[test]
fn a_message_rings_unless_its_conversation_is_on_the_screen() {
    let mut driver = start();
    arrive(&mut driver, 1, true, false);
    driver.wait(500_000);
    // The toast opens the conversation.
    tap(&mut driver, 233, 360);
    driver.wait(4 * SECOND);
    let drawer = driver.stage.drawer().expect("the drawer is open");
    assert!(matches!(
        drawer.child(),
        Some(Child::Thread(Thread::Member(1, _)))
    ));
    arrive(&mut driver, 1, true, false);
    assert_eq!(listen(&mut driver, 4 * SECOND), []);
    // Another conversation's rings, though the drawer keeps its toast from showing.
    arrive(&mut driver, 2, false, false);
    assert_eq!(listen(&mut driver, 100_000), [Cue::GroupMessage]);
    assert_eq!(driver.stage.toast(), None);
    // As does the open one's once the screen is off.
    driver.wait(4 * SECOND);
    driver.key(Key::Short);
    driver.wait(SECOND);
    assert_eq!(driver.stage.rest(), Rest::Off);
    arrive(&mut driver, 1, true, false);
    assert_eq!(listen(&mut driver, 100_000), [Cue::PrivateMessage]);
}

#[test]
fn a_message_from_before_a_restart_is_silent() {
    let mut driver = start();
    arrive(&mut driver, 1, true, true);
    assert_eq!(listen(&mut driver, SECOND), []);
}

#[test]
fn only_a_receiver_that_stays_down_rings() {
    let mut driver = start();
    assert_eq!(receiver(&mut driver, true, 0), None);
    assert_eq!(receiver(&mut driver, true, 2), None);
    assert_eq!(receiver(&mut driver, true, 3), Some(Cue::Warning));
    driver.wait(4 * SECOND);
    assert_eq!(receiver(&mut driver, true, 4), None);
    assert_eq!(receiver(&mut driver, false, 0), None);
}

#[test]
fn a_removal_is_a_notice_and_this_devices_own_a_warning() {
    let mut driver = start();
    let now = driver.now();
    mesh(&mut driver).request_removal(2, 1, 60 * SECOND, now);
    assert_eq!(listen(&mut driver, 200_000), [Cue::Notice]);
    let now = driver.now();
    mesh(&mut driver).removed_by(2, now);
    assert_eq!(listen(&mut driver, 200_000), [Cue::Warning]);
}

/// Has the mesh say the pairing asked for last is at `phase`.
fn pairing_at(driver: &mut Driver, phase: Phase) -> Vec<Cue> {
    let pairing = driver
        .mesh
        .as_mut()
        .and_then(|mesh| mesh.view_mut().pairing.as_mut());
    pairing.expect("a pairing").phase = phase;
    mesh(driver).hold();
    listen(driver, 4 * SECOND)
}

#[test]
fn a_pairing_rings_once_as_it_ends_unless_cancelled_here() {
    for (end, expected) in [
        (End::TimedOut, &[Cue::PairingFailed][..]),
        (End::Cancelled, &[]),
    ] {
        let mut driver = start();
        open_cell(&mut driver, panel::Cell::Group);
        tap(&mut driver, 307, 353);
        tap(&mut driver, 156, 353);
        tap(&mut driver, 233, 353);
        assert_eq!(pairing_at(&mut driver, Phase::Ended(end)), expected);
    }
}

#[test]
fn starting_up_rings_once_as_the_self_test_ends() {
    for (failed, expected) in [(None, Cue::StartUp), (Some(Part::Gnss), Cue::StartUpFault)] {
        let mut driver = Driver::starting();
        let mut updates = Vec::new();
        for part in Part::ALL {
            let outcome = if Some(part) == failed {
                Outcome::NoReply
            } else {
                Outcome::Answered
            };
            updates.push(driver.boot(part, outcome));
        }
        let mut heard = rung(&updates);
        heard.extend(listen(&mut driver, 7 * SECOND));
        assert!(!driver.stage.starting_up());
        assert_eq!(heard, [expected]);
    }
}

#[test]
fn confirming_the_power_off_rings_and_nothing_rings_after() {
    let mut driver = start();
    driver.ask_power_off();
    driver.wait(500_000);
    arrive(&mut driver, 1, true, false);
    assert_eq!(listen(&mut driver, 100_000), []);
    let updates = driver.swipe(Point::new(113, 257), Point::new(400, 257), 300_000);
    assert_eq!(rung(&updates), [Cue::PowerOff]);
}

/// Opens the settings panel, and `cell` on its second page.
fn open_cell(driver: &mut Driver, cell: panel::Cell) {
    driver.swipe(Point::new(233, 80), Point::new(233, 420), 250_000);
    driver.settle();
    driver.wait(600_000);
    driver.swipe(Point::new(380, 250), Point::new(80, 250), 300_000);
    driver.settle();
    let middle = cell.bounds().center();
    tap(driver, middle.x, middle.y);
}

fn open_sound(driver: &mut Driver) {
    open_cell(driver, panel::Cell::Device);
    assert!(matches!(driver.stage.page(), Some(Page::Device(_))));
    for _ in 0..2 {
        driver.swipe(Point::new(233, 440), Point::new(233, 80), 300_000);
    }
    tap(driver, 233, 240);
    assert!(matches!(driver.stage.page(), Some(Page::Choose(list)) if list.of == Choices::Sound));
}

#[test]
fn choosing_a_volume_plays_it_and_off_leaves_only_a_members_call_for_help() {
    let mut driver = start();
    open_sound(&mut driver);
    let keep = |driver: &mut Driver| {
        let updates = tap(driver, 233, 242);
        assert!(matches!(driver.stage.page(), Some(Page::Device(_))));
        let sound = updates.iter().find_map(|update| update.sound);
        let store = updates.iter().find_map(|update| update.store);
        (store, sound.map(|sound| sound.volume))
    };
    // The one already set is heard, and not stored again.
    assert_eq!(keep(&mut driver), (None, Some(Volume::Medium)));
    tap(&mut driver, 233, 240);
    driver.swipe(Point::new(233, 330), Point::new(233, 280), 300_000);
    let high = Some(Volume::High);
    assert_eq!(keep(&mut driver), (high.map(Store::Sound), high));
    tap(&mut driver, 233, 240);
    driver.swipe(Point::new(233, 200), Point::new(233, 400), 300_000);
    assert_eq!(keep(&mut driver), (Some(Store::Sound(Volume::Off)), None));
    arrive(&mut driver, 1, true, false);
    assert_eq!(listen(&mut driver, SECOND), []);
    assert_eq!(receiver(&mut driver, true, 3), None);

    // Someone may be hurt, so a member's call rings all the same, but not its end.
    let now = driver.now();
    mesh(&mut driver).call(1, true, 0, now);
    assert_eq!(listen(&mut driver, SECOND), [Cue::Help]);
    let now = driver.now();
    mesh(&mut driver).call(1, false, 0, now);
    assert_eq!(listen(&mut driver, SECOND), []);

    // This device's own call stays silent.
    driver.key(Key::Long);
    driver.wait(SECOND);
    let updates = driver.swipe(Point::new(110, 244), Point::new(370, 244), 300_000);
    assert!(updates.iter().any(|update| update.mesh.is_some()));
    assert_eq!(rung(&updates), []);
}
