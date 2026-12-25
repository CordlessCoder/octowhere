//! Calling for help: the power key's page in each of its states, and what a member's call shows.

use embedded_graphics::prelude::Point;
use octowhere_ui::{
    chrome::FB,
    ui::{
        group::view::MessagesView,
        rest::{AlwaysOn, Timeout},
        screens::{PeripheralState, Screen},
        stage::{Key, Sensors, Stage},
    },
};
use octowhere_ui_script::{
    Driver,
    sim::{self, Sim},
};

const SECOND: u64 = 1_000_000;

/// The clock face in a group of four, the caller of [`call`] at id 2.
fn start() -> Driver<'static> {
    let mut driver = Driver::on(Screen::Clock);
    driver.stage = Stage::new(PeripheralState {
        firmware: "0.1.0",
        timeout: Timeout::Never,
        always_on: AlwaysOn::Dim,
        ..PeripheralState::default()
    });
    driver.stage.use_messages(Box::leak(MessagesView::boxed()));
    driver.stage.show(Screen::Clock);
    driver.sensors(super::sensors());
    driver.wait(600_000);
    let now = driver.now();
    driver.mesh = Some(Sim::new(Some(sim::group(4, now))));
    driver.wait(100_000);
    driver
}

fn call(driver: &mut Driver, from: u8) {
    let now = driver.now();
    if let Some(mesh) = &mut driver.mesh {
        mesh.call(from, true, 0, now);
    }
    driver.wait(SECOND);
}

fn slide(driver: &mut Driver, y: i32) {
    driver.swipe(Point::new(110, y), Point::new(370, y), 300_000);
}

pub fn frames() -> Vec<(String, Box<FB>)> {
    let mut frames = Vec::new();
    let mut keep = |name: &str, driver: &Driver| {
        let mut fb = FB::boxed();
        driver.stage.draw(&mut *fb);
        frames.push((name.to_owned(), fb));
    };

    let mut own = start();
    own.key(Key::Long);
    own.wait(400_000);
    keep("help", &own);
    slide(&mut own, 244);
    own.wait(4 * SECOND);
    keep("help-sent", &own);
    own.wait(9 * SECOND);
    keep("help-reached", &own);
    slide(&mut own, 372);
    own.wait(4 * SECOND);
    keep("help-over", &own);

    let mut lost = start();
    let mut sensors: Sensors = super::sensors();
    sensors.gnss.fix = false;
    sensors.gnss.position = None;
    lost.sensors(sensors);
    lost.key(Key::Long);
    lost.wait(400_000);
    keep("help-no-position", &lost);

    let mut theirs = start();
    call(&mut theirs, 2);
    keep("help-toast", &theirs);
    theirs.tap(Point::new(233, 360));
    theirs.wait(SECOND);
    keep("help-event", &theirs);
    theirs.key(Key::Short);
    theirs.wait(SECOND);
    keep("help-always-on", &theirs);
    frames
}
