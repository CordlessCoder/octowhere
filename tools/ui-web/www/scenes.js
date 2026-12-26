"use strict";

// Scenes the page plays on the real screens: a finger that touches the glass as a person's would,
// and what stands round the devices changed as the page's controls would change it. Each is a
// generator that yields once a frame, so the page plays it on its own clock and `check.mjs` on a
// virtual one. A scene that waits for something that never comes throws, which is how the check
// finds one that the screens have moved on from.

// What shows over the faces, by the status's bits 5–9.
const VIEW = { none: 0, settings: 1, group: 10, events: 11, messages: 12, event: 13, conversation: 15, sendTo: 16, review: 18, write: 23, help: 24 };
const FACE = { clock: 0, compass: 1, members: 2 };
const PAIRING = { found: 2, compare: 4, done: 9 };
// How long the wearer looks at a screen before the next touch.
const LOOK = 1_400;
const READ = 3_200;

class Director {
  // `page` has: `wasm`; `now()`, the module's clock; `start(devices, startUp, grouped)`;
  // `select(n)`; `hold(key, down)`; `finger(x, y, down)`; `say(text)`; `pace(value)`;
  // `range(metres)`; and `move(n, east, north)`.
  constructor(page) {
    this.page = page;
  }

  get wasm() {
    return this.page.wasm;
  }

  // --- Time ---

  *wait(ms) {
    const end = this.page.now() + ms;
    while (this.page.now() < end) yield;
  }

  *until(what, test, most = 15_000) {
    const end = this.page.now() + most;
    while (!test()) {
      if (this.page.now() > end) throw new Error(`waited ${most / 1000} s for ${what}`);
      yield;
    }
  }

  // Runs `change` with how far through `ms` it is, eased at both ends.
  *over(ms, change) {
    const start = this.page.now();
    for (;;) {
      const part = Math.min(1, (this.page.now() - start) / ms);
      change(part * part * (3 - 2 * part));
      if (part === 1) return;
      yield;
    }
  }

  // --- What shows ---

  view() {
    return (this.wasm.status() >> 5) & 31;
  }

  face() {
    return (this.wasm.status() >> 10) & 3;
  }

  *shows(name, most) {
    yield* this.until(`the ${name} screen`, () => this.view() === VIEW[name], most);
    yield* this.wait(400);
  }

  *faces(name) {
    yield* this.until(`the ${name} face`, () => this.view() === VIEW.none && this.face() === FACE[name]);
    yield* this.wait(400);
  }

  // --- The finger and the keys ---

  *tap(x, y) {
    this.page.finger(x, y, true);
    yield* this.wait(110);
    this.page.finger(x, y, false);
    yield* this.wait(250);
  }

  *swipe(x0, y0, x1, y1, ms = 320) {
    this.page.finger(x0, y0, true);
    yield* this.wait(60);
    const start = this.page.now();
    for (;;) {
      const part = Math.min(1, (this.page.now() - start) / ms);
      this.page.finger(x0 + (x1 - x0) * part, y0 + (y1 - y0) * part, true);
      if (part === 1) break;
      yield;
    }
    yield;
    this.page.finger(x1, y1, false);
    yield* this.wait(300);
  }

  *press(key, ms) {
    this.page.hold(key, true);
    yield* this.wait(ms);
    this.page.hold(key, false);
    yield* this.wait(250);
  }

  left() {
    return this.swipe(390, 250, 80, 250);
  }

  right() {
    return this.swipe(80, 250, 390, 250);
  }

  // Up from the bottom for events, and down from the top for settings or to close the events.
  up() {
    return this.swipe(233, 430, 233, 110);
  }

  down() {
    return this.swipe(233, 70, 233, 410);
  }

  // The settings' second page, and its GROUP row.
  *openGroup() {
    yield* this.down();
    yield* this.shows("settings");
    yield* this.left();
    yield* this.wait(400);
    yield* this.tap(233, 190);
    yield* this.shows("group");
  }

  // --- What stands round the devices ---

  start(devices, { startUp = false, grouped = true, failing = 0 } = {}) {
    // The devices keep their readings from the last run, and where they stand.
    const reset = (n) => {
      this.wasm.focus(n);
      for (const [reading, value] of [[0, 37], [1, 0], [2, 0], [3, 100], [4, 0], [5, 0], [6, 0], [8, 0], [10, 1], [11, 0], [13, 0], [14, failing]]) {
        this.wasm.set(reading, value);
      }
    };
    reset(0);
    this.page.start(devices, startUp, grouped);
    for (let n = 1; n < devices; n++) reset(n);
    this.wasm.focus(0);
    if (devices > 1) this.page.range(1_500);
  }

  *turn(to, ms) {
    const from = this.wasm.get(0);
    yield* this.over(ms, (part) => this.wasm.set(0, from + (to - from) * part));
  }

  *walk(n, [x0, y0], [x1, y1], ms) {
    yield* this.over(ms, (part) => this.page.move(n, x0 + (x1 - x0) * part, y0 + (y1 - y0) * part));
  }

  say(text) {
    this.page.say(text);
  }
}

const SCENES = [
  {
    id: "tour",
    title: "Take the tour",
    about: "From the start-up through every main screen. 50 s.",
    *play(d) {
      d.start(1, { startUp: true });
      d.say("Power on. The self-test checks each part, then the device shows its name.");
      yield* d.until("the start-up to end", () => (d.wasm.status() & 1) === 0, 20_000);
      yield* d.faces("clock");
      d.say("The clock, set by satellite, in the time zone its position is in.");
      yield* d.wait(7_000);
      d.say("Swipe for the compass, which holds its heading while the device tilts.");
      yield* d.left();
      yield* d.faces("compass");
      yield* d.over(1_800, (part) => d.wasm.set(1, Math.round(18 * Math.sin(part * 2 * Math.PI))));
      yield* d.turn(128, 2_600);
      yield* d.wait(LOOK);
      d.say("Again for the group: where each member is, turning as you turn.");
      yield* d.left();
      yield* d.faces("members");
      yield* d.turn(20, 2_600);
      yield* d.wait(LOOK);
      d.say("A tap in the middle picks the next member, with their distance.");
      yield* d.tap(233, 233);
      yield* d.wait(LOOK);
      yield* d.tap(233, 233);
      yield* d.wait(LOOK);
      d.say("Up from the bottom: what has happened, and beside it the messages.");
      yield* d.up();
      yield* d.shows("events");
      yield* d.wait(READ);
      yield* d.left();
      yield* d.shows("messages");
      yield* d.wait(LOOK);
      yield* d.tap(233, 165);
      yield* d.shows("conversation");
      yield* d.wait(READ);
      yield* d.tap(233, 25);
      yield* d.shows("messages");
      yield* d.down();
      yield* d.faces("members");
      d.say("Down from the top: the settings.");
      yield* d.down();
      yield* d.shows("settings");
      yield* d.wait(READ);
      yield* d.swipe(233, 420, 233, 80);
      yield* d.faces("members");
      d.say("That is the device. The screen is yours: swipe, tap and hold as you like.");
    },
  },
  {
    id: "pair",
    title: "Pair two devices",
    about: "Two strangers become a group, on the firmware's own cryptography. 25 s.",
    *play(d) {
      d.start(2, { grouped: false });
      d.say("Two devices, in no group. On the first, GROUP, then ADD.");
      yield* d.wait(1_200);
      yield* d.openGroup();
      yield* d.tap(156, 353);
      yield* d.wait(700);
      yield* d.tap(233, 353);
      d.page.select(1);
      d.say("On the second, JOIN.");
      yield* d.wait(500);
      yield* d.openGroup();
      yield* d.tap(310, 353);
      yield* d.wait(700);
      yield* d.tap(233, 353);
      d.page.select(0);
      d.say("The first listens for devices that want to join.");
      yield* d.until("a device to be found", () => d.wasm.pairing() === PAIRING.found, 60_000);
      yield* d.wait(LOOK);
      yield* d.tap(233, 247);
      d.say("They agree on a key in the open. Someone in the middle would change the code.");
      yield* d.until("the code", () => d.wasm.pairing() === PAIRING.compare, 60_000);
      yield* d.wait(READ);
      d.say("The codes match, so slide on each to confirm.");
      yield* d.swipe(149, 353, 330, 353, 500);
      yield* d.wait(600);
      d.page.select(1);
      yield* d.until("the second device's code", () => d.wasm.pairing() === PAIRING.compare, 30_000);
      yield* d.swipe(149, 353, 330, 353, 500);
      yield* d.until("the group", () => d.wasm.pairing() === PAIRING.done, 60_000);
      yield* d.wait(1_500);
      d.say("Both hold the group's key now, and everything they send is sealed with it.");
      yield* d.wait(READ);
    },
  },
  {
    id: "relay",
    title: "Send a message past your range",
    about: "Three devices in a line. The ends cannot hear each other. 20 s.",
    *play(d) {
      d.start(3);
      d.page.range(1_300);
      d.page.move(0, -1_000, 0);
      d.page.move(1, 0, 150);
      d.page.move(2, 1_000, 0);
      d.say("Device 1 reaches 2, and 2 reaches 3, but 1 and 3 are too far apart. The map shows it.");
      yield* d.wait(READ);
      d.say("Device 1 writes to device 3.");
      yield* d.up();
      yield* d.shows("events");
      yield* d.left();
      yield* d.shows("messages");
      yield* d.tap(233, 426);
      yield* d.shows("sendTo");
      yield* d.wait(700);
      yield* d.tap(233, 327);
      yield* d.shows("write");
      yield* d.wait(700);
      yield* d.tap(233, 212);
      yield* d.shows("review");
      yield* d.wait(LOOK);
      d.page.select(2);
      const before = d.wasm.messages_held();
      d.page.select(0);
      yield* d.tap(306, 391);
      d.say("Only 2 hears it, cannot read it, and passes it on.");
      yield* d.wait(400);
      d.page.select(2);
      yield* d.until("the message to arrive", () => d.wasm.messages_held() > before, 60_000);
      yield* d.wait(1_600);
      yield* d.tap(233, 360);
      yield* d.shows("conversation");
      d.say("Device 3 opens it. Its acknowledgement goes back the same way.");
      yield* d.wait(READ);
      d.page.select(0);
      yield* d.wait(READ);
    },
  },
  {
    id: "help",
    title: "Call for help",
    about: "Hold PWR, slide, and everyone knows where you are. 25 s.",
    *play(d) {
      d.start(3);
      // The devices need each other's positions before a call can say how far it is.
      d.wasm.set_speed(3);
      d.say("Three devices in a group learn where each other are.");
      yield* d.wait(6_000);
      d.wasm.set_speed(0);
      d.say("On device 1, hold PWR for a second. It works from any screen.");
      yield* d.press("power", 1_150);
      yield* d.shows("help");
      yield* d.wait(LOOK);
      yield* d.swipe(110, 244, 372, 244, 600);
      d.page.select(1);
      d.say("The others ring, and say how far away the call is.");
      yield* d.until("the call", () => d.wasm.calls_open() > 0, 30_000);
      yield* d.wait(1_600);
      yield* d.tap(233, 360);
      yield* d.wait(READ + 800);
      d.page.select(0);
      d.say("Device 1 sees who has it.");
      yield* d.wait(READ);
      d.say("Slide again when help is over.");
      yield* d.swipe(110, 372, 372, 372, 600);
      yield* d.until("the call to end", () => d.wasm.calls_open() === 0, 30_000);
      yield* d.wait(LOOK);
    },
  },
  {
    id: "walk",
    title: "Lose sight of a friend",
    about: "One walks out of range and back, on the member face and the map. 35 s.",
    *play(d) {
      const near = [500, 300];
      const far = [1_900, 1_500];
      d.start(3);
      d.page.move(0, -300, -200);
      d.page.move(1, -900, 500);
      d.page.move(2, ...near);
      d.wasm.set_speed(3);
      yield* d.wait(1_000);
      yield* d.right();
      yield* d.faces("members");
      d.say("Device 1's member face, with device 3 picked. The radio's time runs ten times fast.");
      yield* d.wait(4_000);
      yield* d.tap(233, 233);
      yield* d.wait(1_000);
      d.say("Device 3 walks off. Its distance follows while its packets still arrive.");
      yield* d.walk(2, near, far, 9_000);
      d.say("Out of range. The map keeps a hollow square where 1 last heard it was.");
      yield* d.wait(6_000);
      d.say("Back in range, its next packet puts it right.");
      yield* d.walk(2, far, near, 6_000);
      yield* d.wait(5_000);
      d.wasm.set_speed(0);
    },
  },
  {
    id: "faults",
    title: "Break something",
    about: "A radio that never answers, then a magnetometer that stops. 25 s.",
    *play(d) {
      d.start(1, { startUp: true, failing: 7 });
      d.say("The radio does not answer the self-test. The device says so, and starts without it.");
      yield* d.until("the start-up to end", () => (d.wasm.status() & 1) === 0, 20_000);
      yield* d.faces("clock");
      yield* d.wait(6_500);
      yield* d.left();
      yield* d.faces("compass");
      d.say("On the compass, magnetic interference. The heading stays, marked as doubtful.");
      d.wasm.set(4, 1);
      yield* d.wait(READ);
      d.wasm.set(4, 0);
      yield* d.wait(LOOK);
      d.say("Then the magnetometer stops. No heading at all is better than an old one.");
      d.wasm.set(5, 2);
      yield* d.wait(READ);
      d.wasm.set(5, 0);
      d.wasm.set(14, 0);
      d.say("It answers again, and the heading is back. Every fault here is in the controls.");
      yield* d.wait(LOOK);
    },
  },
  {
    id: "motion",
    title: "Watch the motion slowed",
    about: "Every change is a few hard cuts, here at a fifth of their speed. 30 s.",
    *play(d) {
      d.start(1);
      d.say("Every change on the device is drawn in cuts of 33 ms. Here they run at a fifth of that.");
      yield* d.wait(6_500);
      try {
        d.page.pace(0.2);
        yield* d.left();
        yield* d.faces("compass");
        d.say("A slab follows the finger, and takes the panel once you let go.");
        yield* d.right();
        yield* d.faces("clock");
        d.say("PWR rests the screen, and from dark the clock builds in from bars.");
        yield* d.press("power", 150);
        yield* d.wait(500);
        yield* d.press("power", 150);
        yield* d.wait(900);
        d.wasm.member_does(1);
        d.say("A message flickers in.");
        yield* d.wait(600);
      } finally {
        d.page.pace(1);
      }
      d.say("Slow, pause or step the device yourself in the display's controls.");
    },
  },
];
