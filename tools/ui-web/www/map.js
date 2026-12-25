"use strict";

// The map of the devices on the simulated radio: where each stands, whom its radio reaches, the
// packets it sends as they are heard, and where the selected device believes the others are.
// Metres east and north are the drawing's units, with north up.

const DeviceMap = (() => {
  const HALF = 2000;
  const GRID = 500;
  const MARK = 90;
  const RING_MS = 700;
  const MOST_RINGS = 8;
  // The outer part of the range, where a link is lossy.
  const LOSSY_FROM = 0.85;
  const OUT = 0, IN_REACH = 1, LOSSY = 2;
  const NS = "http://www.w3.org/2000/svg";

  const svg = document.getElementById("map");
  const byDistance = document.getElementById("by-distance");
  const range = document.getElementById("range");
  const rangeOut = document.getElementById("range-out");
  const reading = document.getElementById("map-reading");
  const layers = {};
  let marks = [];
  let lines = new Map();
  let rings = [];
  let places = [];
  let packets = 0;
  let dragging = null;
  let hooks;

  function make(name, attributes, parent) {
    const element = document.createElementNS(NS, name);
    for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, value);
    parent?.append(element);
    return element;
  }

  svg.setAttribute("viewBox", `${-HALF} ${-HALF} ${2 * HALF} ${2 * HALF}`);
  for (const name of ["grid", "ranges", "links", "rings", "held", "marks"]) {
    layers[name] = make("g", { class: name }, svg);
  }
  for (let at = -HALF; at <= HALF; at += GRID) {
    make("line", { x1: at, x2: at, y1: -HALF, y2: HALF }, layers.grid);
    make("line", { x1: -HALF, x2: HALF, y1: at, y2: at }, layers.grid);
  }
  const reach = make("circle", { class: "reach" }, layers.ranges);

  const clamp = (value) => Math.max(MARK - HALF, Math.min(HALF - MARK, Math.round(value)));

  function point(event) {
    const box = svg.getBoundingClientRect();
    return [
      ((event.clientX - box.left) / box.width) * 2 * HALF - HALF,
      HALF - ((event.clientY - box.top) / box.height) * 2 * HALF,
    ];
  }

  function move(n, east, north) {
    hooks.wasm().place(n, clamp(east), clamp(north));
    relink();
    show();
  }

  function mark(n) {
    const group = make("g", { class: "device-mark", tabindex: "0", role: "button" }, layers.marks);
    make("circle", { class: "grab", r: 2.6 * MARK }, group);
    make("rect", { x: -MARK, y: -MARK, width: 2 * MARK, height: 2 * MARK }, group);
    make("text", { y: 8 }, group).textContent = String(n + 1);
    group.addEventListener("pointerdown", (event) => {
      if (dragging) return;
      event.preventDefault();
      hooks.touched();
      try {
        group.setPointerCapture(event.pointerId);
      } catch {}
      const [east, north] = point(event);
      dragging = { id: event.pointerId, n, moved: false, east: places[n].east - east, north: places[n].north - north };
    });
    group.addEventListener("pointermove", (event) => {
      if (dragging?.id !== event.pointerId) return;
      const [east, north] = point(event);
      dragging.moved ||= Math.hypot(east + dragging.east - places[n].east, north + dragging.north - places[n].north) > MARK / 2;
      if (!dragging.moved) return;
      move(n, east + dragging.east, north + dragging.north);
    });
    for (const type of ["pointerup", "pointercancel"]) {
      group.addEventListener(type, (event) => {
        if (dragging?.id !== event.pointerId) return;
        // Walking a device leaves the selected one, whose view of it the map shows.
        if (!dragging.moved && type === "pointerup") hooks.choose(n);
        dragging = null;
        show();
      });
    }
    group.addEventListener("keydown", (event) => {
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        event.stopPropagation();
        hooks.choose(n);
        return;
      }
      const step = event.shiftKey ? 10 : 50;
      const by = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, step], ArrowDown: [0, -step] }[event.key];
      if (!by) return;
      hooks.touched();
      event.preventDefault();
      event.stopPropagation();
      move(n, places[n].east + by[0], places[n].north + by[1]);
    });
    return group;
  }

  // Sets each link by how far apart its devices stand, while the page is asked to.
  function relink() {
    if (!byDistance.checked) return;
    const wasm = hooks.wasm();
    readPlaces();
    const most = Number(range.value);
    places.forEach((a, from) => {
      places.forEach((b, to) => {
        if (from === to) return;
        const apart = Math.hypot(a.east - b.east, a.north - b.north);
        const state = apart > most ? OUT : apart > LOSSY_FROM * most ? LOSSY : IN_REACH;
        if (wasm.link(from, to) !== state) wasm.set_link(from, to, state);
      });
    });
    hooks.linked();
  }

  function readPlaces() {
    hooks.wasm().describe_places();
    places = [];
    const believed = [];
    for (const line of hooks.readText().split("\n")) {
      const [kind, number, east, north] = line.split("\t");
      const at = { east: Number(east), north: Number(north) };
      if (kind === "at") places[number - 1] = at;
      else if (kind === "held") believed.push({ n: number - 1, ...at });
    }
    return believed;
  }

  // Brings the drawing up to where the devices and links are.
  function show() {
    const believed = readPlaces();
    const wasm = hooks.wasm();
    const selected = hooks.selected();
    places.forEach(({ east, north }, n) => {
      const group = marks[n];
      group.setAttribute("transform", `translate(${east} ${-north})`);
      group.classList.toggle("selected", n === selected);
      group.classList.toggle("off", hooks.isOff(n));
      group.setAttribute(
        "aria-label",
        `Device ${n + 1}, ${east} metres east and ${north} north. The arrow keys move it, and Enter selects it.`,
      );
    });
    const own = places[dragging?.moved ? dragging.n : selected];
    reach.setAttribute("cx", own.east);
    reach.setAttribute("cy", -own.north);
    reach.setAttribute("r", range.value);
    reach.toggleAttribute("hidden", !byDistance.checked);
    for (const [key, line] of lines) {
      const [a, b] = key.split(" ").map(Number);
      const [there, back] = [wasm.link(a, b), wasm.link(b, a)];
      line.setAttribute("x1", places[a].east);
      line.setAttribute("y1", -places[a].north);
      line.setAttribute("x2", places[b].east);
      line.setAttribute("y2", -places[b].north);
      line.dataset.state = there === OUT && back === OUT ? "out" : there === IN_REACH && back === IN_REACH ? "in" : "part";
    }
    // Where the selected device last heard each other was, while that is not where it is.
    layers.held.replaceChildren();
    for (const { n, east, north } of believed) {
      const at = places[n];
      if (!at || Math.hypot(at.east - east, at.north - north) < MARK / 2) continue;
      make("line", { x1: at.east, y1: -at.north, x2: east, y2: -north }, layers.held);
      const ghost = make("g", { transform: `translate(${east} ${-north})` }, layers.held);
      make("rect", { x: -MARK, y: -MARK, width: 2 * MARK, height: 2 * MARK }, ghost);
      make("text", { y: 8 }, ghost).textContent = String(n + 1);
    }
  }

  // Takes the packets that have ended, and starts a ring for each of the latest.
  function hear(now) {
    hooks.wasm().take_packets();
    const text = hooks.readText();
    if (!text) return;
    const sent = text.trim().split("\n").map((line) => line.split("\t").map(Number));
    packets += sent.length;
    reading.textContent = `${packets.toLocaleString("en")} PACKETS`;
    for (const [number, , heard] of sent.slice(-MOST_RINGS)) {
      const from = places[number - 1];
      if (!from) continue;
      const group = make("g", {}, layers.rings);
      const ring = make("circle", { cx: from.east, cy: -from.north, r: 0 }, group);
      places.forEach((to, n) => {
        if (!(heard & (1 << n))) return;
        make("line", { x1: from.east, y1: -from.north, x2: to.east, y2: -to.north }, group);
      });
      rings.push({ at: now, group, ring });
    }
    while (rings.length > MOST_RINGS) rings.shift().group.remove();
  }

  // Moves the rings on, by the page's own clock.
  function animate(now) {
    hear(now);
    const most = byDistance.checked ? Number(range.value) : HALF;
    rings = rings.filter(({ at, group, ring }) => {
      const part = (now - at) / RING_MS;
      if (part >= 1) {
        group.remove();
        return false;
      }
      ring.setAttribute("r", most * part);
      group.setAttribute("opacity", 1 - part);
      return true;
    });
  }

  // Lays out `count` devices on a new run.
  function reset(count) {
    layers.marks.replaceChildren();
    layers.links.replaceChildren();
    layers.rings.replaceChildren();
    rings = [];
    packets = 0;
    reading.textContent = "0 PACKETS";
    dragging = null;
    marks = Array.from({ length: count }, (_, n) => mark(n));
    lines = new Map();
    for (let a = 0; a < count; a++) {
      for (let b = a + 1; b < count; b++) lines.set(`${a} ${b}`, make("line", {}, layers.links));
    }
    relink();
    show();
  }

  function init(given) {
    hooks = given;
    range.addEventListener("input", showRange);
    byDistance.addEventListener("change", () => {
      relink();
      show();
    });
    showRange();
  }

  function showRange() {
    rangeOut.textContent = `${Number(range.value).toLocaleString("en")} m`;
    hooks.fill(range);
    if (marks.length && hooks.wasm()) {
      relink();
      show();
    }
  }

  return {
    init, reset, show, animate, move,
    // A link set by hand stays as it is set.
    byHand() {
      byDistance.checked = false;
      show();
    },
    setRange(metres) {
      range.value = metres;
      byDistance.checked = true;
      showRange();
    },
  };
})();
