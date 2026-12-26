//! The messages screens, driven through the stage by the gestures and mesh views that reach them
//! on the device, and drawn as the frame loop draws them.

mod common;

use common::{Buffers, differing};
use embedded_graphics::prelude::Point;
use octowhere_ui::{
    chrome::FB,
    ui::{
        drawer::{Child, Root},
        events::Kind,
        group::{
            keyboard::{Mode, taps},
            view::{Carriage, MessagesView, Name, Thread},
        },
        rest::Timeout,
        screens::{PeripheralState, Screen},
        stage::Stage,
    },
};
use octowhere_ui_script::{
    Driver,
    sim::{self, Arrival, Sim},
};

const SECOND: u64 = 1_000_000;

/// The clock face, in a group of four, with the design's conversations if `conversations`.
fn start(conversations: bool) -> Driver<'static> {
    let mut driver = Driver::on(Screen::Clock);
    driver.stage = Stage::new(PeripheralState {
        timeout: Timeout::Never,
        ..PeripheralState::default()
    });
    driver.stage.use_messages(Box::leak(MessagesView::boxed()));
    driver.stage.show(Screen::Clock);
    driver.wait(600_000);
    let now = driver.now();
    let mut mesh = Sim::new(Some(sim::group(4, now)));
    if conversations {
        mesh.conversations(now);
    }
    driver.mesh = Some(mesh);
    driver.wait(100_000);
    driver
}

fn open_messages(driver: &mut Driver) {
    driver.swipe(Point::new(233, 430), Point::new(233, 120), 250_000);
    driver.settle();
    driver.wait(300_000);
    driver.swipe(Point::new(380, 260), Point::new(80, 260), 300_000);
    driver.wait(400_000);
}

fn tap(driver: &mut Driver, x: i32, y: i32) {
    driver.tap(Point::new(x, y));
    driver.wait(300_000);
}

fn child(driver: &Driver) -> Option<Child> {
    driver.stage.drawer().and_then(|drawer| drawer.child())
}

fn type_text(driver: &mut Driver, text: &str) {
    for point in taps(text, Mode::Lower) {
        driver.tap(point);
        driver.wait(20_000);
    }
}

/// From WRITE to the keyboard, past the ready messages.
fn type_message(driver: &mut Driver) {
    assert!(matches!(child(driver), Some(Child::Phrases(_))));
    tap(driver, 233, 155);
    assert_eq!(child(driver), Some(Child::Draft));
}

fn mesh<'d>(driver: &'d Driver) -> &'d Sim {
    driver.mesh.as_ref().expect("a scripted mesh")
}

/// The conversation with the member at `id`.
fn member(driver: &Driver, id: u8) -> Thread {
    let device = mesh(driver)
        .view()
        .group
        .as_ref()
        .and_then(|group| group.member(id))
        .map_or([0; 8], |member| member.device);
    Thread::Member(id, device)
}

fn own(driver: &Driver) -> u8 {
    mesh(driver)
        .view()
        .group
        .as_ref()
        .map_or(0, |group| group.own)
}

#[test]
fn the_inbox_lists_conversations_and_a_tap_opens_one() {
    let mut driver = start(true);
    open_messages(&mut driver);
    assert_eq!(
        driver.stage.drawer().map(|drawer| drawer.root()),
        Some(Root::Messages)
    );
    // The group's conversation is the newest.
    tap(&mut driver, 233, 170);
    assert_eq!(child(&driver), Some(Child::Thread(Thread::Group)));
    tap(&mut driver, 233, 26);
    assert_eq!(child(&driver), None);
    tap(&mut driver, 233, 265);
    assert_eq!(child(&driver), Some(Child::Thread(member(&driver, 1))));
}

#[test]
fn a_message_counts_as_read_once_it_has_shown_whole_for_a_second() {
    let mut driver = start(true);
    let unread = |driver: &Driver| mesh(driver).messages().unread();
    assert_eq!(unread(&driver), 2);
    open_messages(&mut driver);
    assert_eq!(unread(&driver), 2, "the inbox alone reads nothing");
    tap(&mut driver, 233, 170);
    driver.wait(500_000);
    assert_eq!(unread(&driver), 2, "not yet a second");
    driver.wait(SECOND);
    assert_eq!(unread(&driver), 1, "the group's unread message is read");
    let events = driver.stage.events();
    let group_event = events
        .ordered()
        .find(|event| {
            matches!(
                event.kind,
                Kind::Messages {
                    thread: Thread::Group,
                    ..
                }
            )
        })
        .expect("the group's messages have an event");
    assert!(!group_event.unread, "its event follows");
}

#[test]
fn an_arrival_tells_of_its_conversation_and_its_toast_opens_it() {
    let mut driver = start(false);
    let now = driver.now();
    let own = own(&driver);
    if let Some(mesh) = &mut driver.mesh {
        mesh.arrive(
            Arrival {
                from: 1,
                to: Some(own),
                text: "Where are you?",
                ago: 0,
                carriage: Carriage::Received,
                unread: true,
            },
            now,
        );
    }
    driver.wait(500_000);
    assert!(driver.stage.toast().is_some(), "a toast tells of it");
    tap(&mut driver, 233, 360);
    driver.wait(300_000);
    assert_eq!(child(&driver), Some(Child::Thread(member(&driver, 1))));
}

/// A message that took a while says when it was written: "on my way" may be an hour old.
#[test]
fn a_late_message_says_when_it_was_written() {
    let now = start(false).now();
    let toasts = [0, 1].map(|minutes| {
        let mut driver = start(false);
        let own = own(&driver);
        if let Some(mesh) = &mut driver.mesh {
            mesh.arrive(
                Arrival {
                    from: 1,
                    to: Some(own),
                    text: "On my way",
                    ago: minutes * 40 * 60 * SECOND,
                    carriage: Carriage::Received,
                    unread: true,
                },
                now,
            );
        }
        driver.wait(SECOND);
        driver
            .stage
            .toast_text()
            .map(String::from)
            .collect::<Vec<_>>()
    });
    let says = |toast: &[String], line: &str| toast.iter().any(|text| text == line);
    assert!(says(&toasts[0], "TAP TO OPEN CONVERSATION"), "{toasts:?}");
    assert!(
        says(&toasts[1], "WRITTEN 40M AGO / TAP TO OPEN"),
        "{toasts:?}"
    );
}

#[test]
fn a_recovered_message_is_neither_told_of_nor_unread() {
    let mut driver = start(false);
    let now = driver.now();
    if let Some(mesh) = &mut driver.mesh {
        mesh.arrive(
            Arrival {
                from: 2,
                to: None,
                text: "From before the restart.",
                ago: 30 * SECOND,
                carriage: Carriage::Received,
                unread: false,
            },
            now,
        );
    }
    driver.wait(100_000);
    assert_eq!(driver.stage.toast(), None);
    assert_eq!(driver.stage.events().unread(), 0);
}

#[test]
fn a_draft_is_reviewed_then_sent_once() {
    let mut driver = start(true);
    open_messages(&mut driver);
    tap(&mut driver, 233, 426);
    assert_eq!(child(&driver), Some(Child::Recipients));
    // RIDGE, the second row.
    tap(&mut driver, 233, 245);
    type_message(&mut driver);
    // REVIEW does nothing with an empty draft.
    tap(&mut driver, 333, 131);
    assert_eq!(child(&driver), Some(Child::Draft));
    type_text(&mut driver, "on my way");
    tap(&mut driver, 333, 131);
    assert_eq!(child(&driver), Some(Child::Review));
    // EDIT returns to the same draft.
    tap(&mut driver, 160, 391);
    assert_eq!(child(&driver), Some(Child::Draft));
    type_text(&mut driver, "!");
    tap(&mut driver, 333, 131);
    let before = mesh(&driver).messages().len();
    tap(&mut driver, 306, 391);
    tap(&mut driver, 306, 391);
    assert_eq!(child(&driver), Some(Child::Thread(member(&driver, 1))));
    let messages = mesh(&driver).messages();
    assert_eq!(messages.len(), before + 1, "sent once");
    let sent = *messages.iter().last().unwrap();
    assert_eq!((sent.text(), sent.to), ("on my way!", Some(1)));
    driver.wait(12 * SECOND);
    assert_eq!(
        mesh(&driver)
            .messages()
            .iter()
            .find(|message| message.id == sent.id)
            .map(|message| message.carriage),
        Some(Carriage::Delivered)
    );
}

#[test]
fn a_cancelled_draft_comes_back_to_the_same_conversation() {
    let mut driver = start(true);
    open_messages(&mut driver);
    tap(&mut driver, 233, 265);
    tap(&mut driver, 233, 426);
    type_message(&mut driver);
    type_text(&mut driver, "half a thought");
    tap(&mut driver, 133, 131);
    assert_eq!(child(&driver), Some(Child::Thread(member(&driver, 1))));
    // Closed and opened again, the draft is still there.
    driver.cover();
    driver.wait(SECOND);
    open_messages(&mut driver);
    tap(&mut driver, 233, 265);
    tap(&mut driver, 233, 426);
    tap(&mut driver, 333, 131);
    assert_eq!(child(&driver), Some(Child::Review));
}

#[test]
fn mark_all_read_leaves_messages_unread_and_the_arc_on() {
    let mut driver = start(true);
    driver.wait(6 * SECOND);
    driver.swipe(Point::new(233, 430), Point::new(233, 120), 250_000);
    driver.settle();
    driver.wait(300_000);
    tap(&mut driver, 233, 426);
    tap(&mut driver, 233, 180);
    assert_eq!(driver.stage.events().unread(), 0);
    assert_eq!(mesh(&driver).messages().unread(), 2);
}

/// Drawing only each step's damage, in two buffers as the frame loop does, must leave the panel
/// as drawing whole would, through the inbox, a conversation, a draft, its review and sending.
#[test]
fn the_messages_damage_redraws_what_changed() {
    let mut driver = start(true);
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
    open_messages(&mut driver);
    tap(&mut driver, 233, 265);
    driver.swipe(Point::new(233, 380), Point::new(233, 200), 400_000);
    driver.wait(2 * SECOND);
    tap(&mut driver, 233, 426);
    type_text(&mut driver, "On it.");
    tap(&mut driver, 333, 131);
    tap(&mut driver, 306, 391);
    driver.wait(12 * SECOND);
    tap(&mut driver, 233, 26);
    driver.wait(SECOND);
}

/// Member 1 wrote to this device and to the group, was removed, and a new device paired in at
/// the id it freed, as the lowest free id goes to the next device paired. The messages stay in
/// the store for a day. They once named their sender by the member now at its id, showing the
/// newcomer as their writer and sending a reply in that private conversation to it; now they
/// keep the removed device and its name, marked removed, and its conversation takes no reply.
#[test]
fn a_removed_members_messages_are_not_shown_as_a_newcomers() {
    let mut driver = start(false);
    let now = driver.now();
    let own = own(&driver);
    if let Some(mesh) = &mut driver.mesh {
        for to in [Some(own), None] {
            mesh.arrive(
                Arrival {
                    from: 1,
                    to,
                    text: "Meet at the gate.",
                    ago: 20 * 60 * SECOND,
                    carriage: Carriage::Received,
                    unread: false,
                },
                now,
            );
        }
        if let Some(group) = &mut mesh.view_mut().group
            && let Some(member) = &mut group.members[1]
        {
            member.name = Name::new(b"Newcomer").unwrap();
            member.device = [0xAB; 8];
            member.joined = Some(now as i64);
        }
    }
    driver.wait(100_000);
    open_messages(&mut driver);
    let mut shown = Vec::new();
    for row in [170, 265] {
        tap(&mut driver, 233, row);
        let texts: Vec<String> = driver.stage.drawer_text().map(str::to_owned).collect();
        assert!(
            texts.iter().any(|text| text.contains("gate")),
            "{:?} shows the message: {texts:?}",
            child(&driver)
        );
        let thread = child(&driver);
        if let Some(Child::Thread(Thread::Member(..))) = thread {
            tap(&mut driver, 233, 426);
            assert_eq!(
                child(&driver),
                thread,
                "WRITE takes no reply to a removed member"
            );
        }
        shown.push((thread, texts));
        tap(&mut driver, 233, 26);
    }
    assert!(
        shown
            .iter()
            .all(|(_, texts)| !texts.iter().any(|text| text.contains("NEWCOMER"))),
        "{shown:#?}"
    );
    let texts = |thread: fn(&Child) -> bool| {
        shown
            .iter()
            .find(|(child, _)| child.as_ref().is_some_and(thread))
            .map(|(_, texts)| texts.clone())
            .unwrap_or_default()
    };
    let group = texts(|child| matches!(child, Child::Thread(Thread::Group)));
    assert!(
        group.iter().any(|text| text == "NORTH-1 / REMOVED"),
        "{group:?}"
    );
    let private = texts(|child| matches!(child, Child::Thread(Thread::Member(..))));
    for line in ["PRIVATE", "NORTH-1", "Recipient is no longer a member."] {
        assert!(
            private.iter().any(|text| text == line),
            "{line}: {private:?}"
        );
    }
    assert!(
        private.iter().any(|text| text.starts_with("REMOVED / ")),
        "{private:?}"
    );
}

fn texts(driver: &Driver) -> Vec<String> {
    driver.stage.drawer_text().map(str::to_owned).collect()
}

fn fingerprint(thread: Thread) -> String {
    let Thread::Member(_, device) = thread else {
        return String::new();
    };
    device.iter().map(|byte| format!("{byte:02X}")).collect()
}

/// Gives the member at `id` a new name, or with `device`, hands its id to another device.
fn change_member(driver: &mut Driver, id: usize, name: &str, device: Option<[u8; 8]>) {
    if let Some(member) = driver
        .mesh
        .as_mut()
        .and_then(|mesh| mesh.view_mut().group.as_mut())
        .and_then(|group| group.members[id].as_mut())
    {
        member.name = Name::new(name.as_bytes()).unwrap();
        if let Some(device) = device {
            member.device = device;
        }
    }
    driver.wait(100_000);
}

/// The draft and its review name the recipient in full, with its id and its device's
/// fingerprint, which tell two members of one name apart. A rename changes the name shown, not
/// where the message goes.
#[test]
fn a_draft_names_its_recipient_by_name_id_and_device() {
    let mut driver = start(true);
    let ridge = member(&driver, 1);
    let identity = format!("PRIVATE [01] / {}", fingerprint(ridge));
    open_messages(&mut driver);
    tap(&mut driver, 233, 265);
    tap(&mut driver, 233, 426);
    type_message(&mut driver);
    type_text(&mut driver, "on my way");
    assert!(texts(&driver).contains(&identity), "{:?}", texts(&driver));
    change_member(&mut driver, 1, "Ridge_Walker07!?", None);
    for line in ["Ridge_Walker07!?", &identity] {
        assert!(
            texts(&driver).iter().any(|text| text == line),
            "{line}: {:?}",
            texts(&driver)
        );
    }
    tap(&mut driver, 333, 131);
    assert_eq!(child(&driver), Some(Child::Review));
    for line in ["Ridge_Walker07!?", &identity, "PRIVATE MESSAGE"] {
        assert!(
            texts(&driver).iter().any(|text| text == line),
            "{line}: {:?}",
            texts(&driver)
        );
    }
    tap(&mut driver, 306, 391);
    let sent = *mesh(&driver).messages().iter().last().unwrap();
    assert_eq!(sent.text(), "on my way");
    assert_eq!(sent.thread(own(&driver)), ridge);
}

/// A recipient removed while its draft shows keeps the draft, and SEND waits, saying why. A
/// device given its id afterwards does not take the draft over.
#[test]
fn a_draft_to_a_removed_member_keeps_its_text_and_cannot_be_sent() {
    let mut driver = start(true);
    let ridge = member(&driver, 1);
    open_messages(&mut driver);
    tap(&mut driver, 233, 265);
    tap(&mut driver, 233, 426);
    type_message(&mut driver);
    type_text(&mut driver, "on my way");
    tap(&mut driver, 333, 131);
    change_member(&mut driver, 1, "Newcomer", Some([0xAB; 8]));
    let removed = format!("REMOVED / {}", fingerprint(ridge));
    for line in [removed.as_str(), "Recipient is no longer a member."] {
        assert!(
            texts(&driver).iter().any(|text| text == line),
            "{line}: {:?}",
            texts(&driver)
        );
    }
    assert!(!texts(&driver).iter().any(|text| text.contains("Newcomer")));
    let before = mesh(&driver).messages().len();
    tap(&mut driver, 306, 391);
    assert_eq!(child(&driver), Some(Child::Review));
    assert_eq!(mesh(&driver).messages().len(), before, "nothing sent");
    tap(&mut driver, 160, 391);
    assert_eq!(child(&driver), Some(Child::Draft));
    assert!(
        texts(&driver).iter().any(|text| text.contains("on my way")),
        "{:?}",
        texts(&driver)
    );
}

/// A private message from member 1 too tall for the conversation to show whole, unread, in an
/// otherwise empty inbox, with the drawer open on its conversation at the top.
fn tall_message() -> Driver<'static> {
    let mut driver = start(false);
    let now = driver.now();
    let own = own(&driver);
    // One wide word a line, more lines than the viewport holds.
    let text = "WWWWWWWWWWWW ".repeat(12);
    if let Some(mesh) = &mut driver.mesh {
        mesh.arrive(
            Arrival {
                from: 1,
                to: Some(own),
                text: text.trim_end(),
                ago: 0,
                carriage: Carriage::Received,
                unread: true,
            },
            now,
        );
    }
    driver.wait(6 * SECOND);
    open_messages(&mut driver);
    tap(&mut driver, 233, 170);
    assert_eq!(child(&driver), Some(Child::Thread(member(&driver, 1))));
    driver
}

fn scroll_to_bottom(driver: &mut Driver) {
    driver.swipe(Point::new(233, 380), Point::new(233, 140), 150_000);
    driver.wait(50_000);
}

fn scroll_to_top(driver: &mut Driver) {
    driver.swipe(Point::new(233, 140), Point::new(233, 380), 150_000);
    driver.wait(50_000);
}

#[test]
fn a_tall_message_is_read_only_once_every_line_has_shown_for_a_second() {
    let mut driver = tall_message();
    let unread = |driver: &Driver| mesh(driver).messages().unread();
    driver.wait(3 * SECOND);
    assert_eq!(unread(&driver), 1, "its top alone does not read it");
    // A quick look at the bottom is not reading it.
    scroll_to_bottom(&mut driver);
    driver.wait(400_000);
    scroll_to_top(&mut driver);
    driver.wait(400_000);
    assert_eq!(unread(&driver), 1, "a fast visit to the bottom");
    scroll_to_bottom(&mut driver);
    driver.wait(1_500_000);
    assert_eq!(unread(&driver), 0, "every line has now shown for a second");
}

#[test]
fn closing_the_drawer_keeps_the_lines_already_read() {
    let mut driver = tall_message();
    let unread = |driver: &Driver| mesh(driver).messages().unread();
    driver.wait(2 * SECOND);
    driver.cover();
    driver.wait(SECOND);
    open_messages(&mut driver);
    tap(&mut driver, 233, 170);
    scroll_to_bottom(&mut driver);
    driver.wait(1_500_000);
    assert_eq!(
        unread(&driver),
        0,
        "the top was read before the drawer closed"
    );
}

#[test]
fn nothing_is_read_while_the_power_off_covers_the_conversation() {
    let mut driver = tall_message();
    let unread = |driver: &Driver| mesh(driver).messages().unread();
    driver.wait(2 * SECOND);
    scroll_to_bottom(&mut driver);
    driver.ask_power_off();
    driver.wait(3 * SECOND);
    assert!(
        driver.stage.drawer().is_some(),
        "the conversation is under it"
    );
    assert_eq!(unread(&driver), 1);
    // CANCEL shows it again, and its lines' second starts again.
    tap(&mut driver, 133, 118);
    assert!(driver.stage.power_off().is_none());
    driver.wait(500_000);
    assert_eq!(unread(&driver), 1);
    driver.wait(SECOND);
    assert_eq!(unread(&driver), 0);
}

#[test]
fn without_a_radio_nothing_can_be_written() {
    let mut driver = start(true);
    driver
        .mesh
        .as_mut()
        .expect("a scripted mesh")
        .view_mut()
        .radio = false;
    driver.wait(100_000);
    open_messages(&mut driver);
    let texts = texts(&driver);
    assert!(
        texts.contains(&"NO RADIO / NOTHING CAN BE SENT".into()),
        "{texts:?}"
    );
    tap(&mut driver, 233, 426);
    assert_eq!(child(&driver), None, "NEW MESSAGE does nothing");
    tap(&mut driver, 233, 170);
    tap(&mut driver, 233, 426);
    assert_eq!(child(&driver), Some(Child::Thread(Thread::Group)));
}

/// On the group's conversation, which has an unread message.
fn in_group_thread() -> Driver<'static> {
    let mut driver = start(true);
    open_messages(&mut driver);
    tap(&mut driver, 233, 170);
    driver
}

#[test]
fn a_ready_message_goes_in_three_taps() {
    let mut driver = in_group_thread();
    let before = mesh(&driver).messages().len();
    tap(&mut driver, 233, 426);
    // ON MY WAY, the row under TYPE A MESSAGE.
    tap(&mut driver, 233, 212);
    assert_eq!(child(&driver), Some(Child::Review));
    // Back from it leads to the others, and it is forgotten.
    tap(&mut driver, 233, 26);
    assert_eq!(child(&driver), Some(Child::Phrases(Thread::Group)));
    tap(&mut driver, 233, 269);
    tap(&mut driver, 306, 391);
    assert_eq!(child(&driver), Some(Child::Thread(Thread::Group)));
    let messages = mesh(&driver).messages();
    assert_eq!(messages.len(), before + 1);
    let sent = *messages.iter().last().unwrap();
    assert_eq!((sent.text(), sent.to), ("Yes", None));
    driver.wait(12 * SECOND);
    assert!(
        texts(&driver).contains(&"REACHED AT LEAST ONE MEMBER".into()),
        "{:?}",
        texts(&driver)
    );
}

#[test]
fn a_message_that_comes_while_one_is_written_shows() {
    let mut driver = in_group_thread();
    driver.wait(2 * SECOND);
    tap(&mut driver, 233, 426);
    tap(&mut driver, 233, 212);
    let now = driver.now();
    driver.mesh.as_mut().unwrap().arrive(
        Arrival {
            from: 2,
            to: None,
            text: "Do not come, go home.",
            ago: 0,
            carriage: Carriage::Received,
            unread: true,
        },
        now,
    );
    driver.wait(100_000);
    assert!(driver.stage.toast().is_some());
    let newer = "New: Do not come, go home.";
    assert!(
        texts(&driver).contains(&newer.into()),
        "{:?}",
        texts(&driver)
    );
    // A key pressed leaves the toast up; a tap on it opens the conversation, and the draft waits.
    tap(&mut driver, 160, 391);
    assert_eq!(child(&driver), Some(Child::Draft));
    assert!(driver.stage.toast().is_some());
    tap(&mut driver, 233, 40);
    assert_eq!(child(&driver), Some(Child::Thread(Thread::Group)));
    tap(&mut driver, 233, 426);
    assert_eq!(child(&driver), Some(Child::Draft));
    assert!(texts(&driver).contains(&"On my way".into()));
}

#[test]
fn a_tap_on_a_message_finds_its_sender() {
    let mut driver = in_group_thread();
    assert!(texts(&driver).iter().any(|text| text.ends_with("  >")));
    tap(&mut driver, 233, 170);
    driver.settle();
    assert_eq!(child(&driver), None);
    assert_eq!(driver.stage.screen(), Screen::Members);
    assert_eq!(driver.stage.member(), Some(2));
}

#[test]
fn a_conversation_opens_at_its_oldest_unread_message() {
    let mut driver = start(false);
    let now = driver.now();
    for i in 0..6 {
        driver.mesh.as_mut().unwrap().arrive(
            Arrival {
                from: 2,
                to: None,
                text: &format!("Number {i}."),
                ago: (60 - i) * SECOND,
                carriage: Carriage::Received,
                unread: i > 0,
            },
            now,
        );
    }
    driver.wait(100_000);
    open_messages(&mut driver);
    tap(&mut driver, 233, 170);
    let shown = texts(&driver);
    assert!(shown.contains(&"Number 1.".into()), "{shown:?}");
    assert!(!shown.contains(&"Number 5.".into()), "{shown:?}");
}

/// Private messages the scripted mesh does not carry on, whose fate the test decides.
#[test]
fn a_private_messages_late_fate_is_told() {
    let mut driver = start(false);
    let own = own(&driver);
    let send = |driver: &mut Driver, text: &str| {
        let now = driver.now();
        let id = driver.mesh.as_mut().unwrap().arrive(
            Arrival {
                from: own,
                to: Some(1),
                text,
                ago: 0,
                carriage: Carriage::Sent,
                unread: false,
            },
            now,
        );
        driver.wait(100_000);
        id
    };
    let told = |driver: &Driver| {
        driver
            .stage
            .events()
            .ordered()
            .filter_map(|event| match event.kind {
                Kind::Delivery { reached, .. } => Some(reached),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let deliver = |driver: &mut Driver, id: u32| {
        driver.mesh.as_mut().unwrap().change_messages(|messages| {
            messages.get_mut(id).unwrap().carriage = Carriage::Delivered;
        });
        driver.wait(100_000);
    };
    let soon = send(&mut driver, "One.");
    deliver(&mut driver, soon);
    assert_eq!(told(&driver), [], "one that arrives at once is no news");
    let late = send(&mut driver, "Two.");
    let dropped = send(&mut driver, "Three.");
    driver.wait(200 * SECOND);
    deliver(&mut driver, late);
    assert_eq!(told(&driver), [true]);
    driver
        .mesh
        .as_mut()
        .unwrap()
        .change_messages(|messages| messages.retain(|message| message.id != dropped));
    driver.wait(100_000);
    assert_eq!(told(&driver), [false, true]);
}

#[test]
fn a_long_name_and_text_stay_in_their_toast() {
    let shot = |private: Option<bool>| {
        let mut driver = start(false);
        if let Some(private) = private {
            let now = driver.now();
            let mut group = sim::group(4, now);
            group.members[1].as_mut().unwrap().name = Name::new(b"Wwwwwwwwwwwwwwww").unwrap();
            let own = group.own;
            let mut mesh = Sim::new(Some(group));
            let arrival = Arrival {
                from: 1,
                to: private.then_some(own),
                text: "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW",
                ago: 0,
                carriage: Carriage::Sent,
                unread: true,
            };
            mesh.arrive(arrival, now);
            driver.mesh = Some(mesh);
        }
        driver.wait(2 * SECOND);
        let mut buffer = FB::boxed();
        driver.stage.draw(&mut *buffer);
        buffer
    };
    let without = shot(None);
    for private in [false, true] {
        let with = shot(Some(private));
        assert!(differing(&with, &without) > 0, "a toast shows");
        // Only the toast differs. Its box, border included, is columns 98 to 367.
        let past = (312..412)
            .flat_map(|y| (0..466).map(move |x| Point::new(x, y)))
            .filter(|&at| !(98..368).contains(&at.x) && with.pixel(at) != without.pixel(at))
            .count();
        let border = with.pixel(Point::new(367, 400));
        let crossed = (318..408)
            .filter(|&y| with.pixel(Point::new(367, y)) != border)
            .count();
        assert_eq!((past, crossed), (0, 0), "private: {private}");
    }
}

#[test]
fn send_to_scrolled_to_its_end_still_lists_the_group_once_members_leave() {
    let mut driver = start(false);
    let now = driver.now();
    driver.mesh = Some(Sim::new(Some(sim::group(20, now))));
    driver.wait(100_000);
    open_messages(&mut driver);
    tap(&mut driver, 233, 426);
    assert_eq!(child(&driver), Some(Child::Recipients));
    for _ in 0..8 {
        driver.swipe(Point::new(233, 380), Point::new(233, 140), 250_000);
        driver.wait(300_000);
    }
    assert!(!texts(&driver).iter().any(|text| text == "GROUP"));
    driver.mesh = Some(Sim::new(Some(sim::group(3, driver.now()))));
    driver.wait(SECOND);
    assert!(
        texts(&driver).iter().any(|text| text == "GROUP"),
        "{:?}",
        texts(&driver)
    );
}
