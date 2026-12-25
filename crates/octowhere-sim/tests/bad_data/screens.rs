//! The screens of one node, used at random and drawn.

use std::{cell::RefCell, rc::Rc};

use embedded_graphics::prelude::Point;
use octowhere_sim::Sim;
use octowhere_ui::{
    chrome::FB,
    ui::{
        gesture::Micros,
        group::view::{MeshView, MessagesView, Request},
        rest::Timeout,
        screens::{PeripheralState, Screen},
        stage::Stage,
    },
};
use octowhere_ui_script::{Driver, MeshLink};

use crate::random::Random;

/// The node the screens show, which also runs the air.
struct Node {
    sim: Rc<RefCell<Sim>>,
    node: usize,
    view: u32,
    messages: u32,
}

impl MeshLink for Node {
    fn view(&mut self, now: Micros) -> Option<MeshView> {
        let mut sim = self.sim.borrow_mut();
        sim.run_to(now);
        let (view, seen) = sim.view_since(self.node, self.view)?;
        self.view = seen;
        Some(view)
    }

    fn messages(&mut self, into: &mut MessagesView) -> bool {
        let sim = self.sim.borrow();
        let seen = sim.messages_since(self.node, self.messages, into);
        self.messages = seen.unwrap_or(self.messages);
        seen.is_some()
    }

    fn request(&mut self, request: Request, _: Micros) {
        // A node that left its group tests little more.
        if !matches!(request, Request::Leave) {
            self.sim.borrow().command(self.node, request.into());
        }
    }
}

pub struct Screens {
    driver: Driver<'static>,
    fb: Box<FB>,
}

impl Screens {
    /// The screens of `node`, which run the air from now on.
    pub fn new(sim: &Rc<RefCell<Sim>>, node: usize) -> Self {
        let mut driver = Driver::new();
        driver.stage = Stage::new(PeripheralState {
            timeout: Timeout::Never,
            ..PeripheralState::default()
        });
        driver.stage.use_messages(Box::leak(MessagesView::boxed()));
        driver.stage.show(Screen::Clock);
        // The air has run already, and the screens catch up with it before they listen.
        driver.wait(sim.borrow().now_us());
        driver.link = Some(Box::new(Node {
            sim: sim.clone(),
            node,
            view: 0,
            messages: 0,
        }));
        Self {
            driver,
            fb: FB::boxed(),
        }
    }

    pub fn run_to(&mut self, at: Micros) {
        self.driver.wait(at.saturating_sub(self.driver.now()));
    }

    fn draw(&mut self) {
        self.driver.stage.draw(&mut *self.fb);
    }

    /// Touches the panel somewhere.
    pub fn touch(&mut self, random: &mut Random) {
        let mut point = || Point::new(random.below(466) as i32, random.below(466) as i32);
        let (from, to) = (point(), point());
        let (from, to) = match random.below(6) {
            0 => (Point::new(233, 430), Point::new(233, 100)),
            1 => (Point::new(380, 260), Point::new(80, 260)),
            2 => (from, to),
            _ => (from, from),
        };
        if from == to {
            self.driver.tap(from);
        } else {
            self.driver.swipe(from, to, 200_000);
        }
        self.driver.wait(400_000);
        self.draw();
    }

    /// Opens the messages, and then a conversation.
    pub fn read_messages(&mut self, random: &mut Random) {
        self.driver.stage.show(Screen::Clock);
        self.driver.wait(600_000);
        self.driver
            .swipe(Point::new(233, 430), Point::new(233, 120), 250_000);
        self.driver.wait(700_000);
        self.driver
            .swipe(Point::new(380, 260), Point::new(80, 260), 300_000);
        self.driver.wait(700_000);
        self.draw();
        self.driver
            .tap(Point::new(233, random.pick(&[170, 265, 360])));
        self.driver.wait(700_000);
        self.draw();
    }
}
