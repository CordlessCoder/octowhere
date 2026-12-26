// Plays every scene of the page on the module that build.sh built, on a virtual clock and with no
// browser, and fails if one waits for a screen that never comes:
//
//   node tools/ui-web/check.mjs [--pictures <directory>] [scene...]
//
// With `--pictures` it writes the selected device's panel at each thing the scene says, as PPM.

import { readFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const here = import.meta.dirname;
const FRAME_MS = 1000 / 60;
// Longer than any scene, so that one which waits on nothing still ends.
const MOST_MS = 180_000;
const UTC0 = 1_790_000_000;

const names = process.argv.slice(2);
let pictures;
const flag = names.indexOf("--pictures");
if (flag >= 0) [, pictures] = names.splice(flag, 2);
if (pictures) mkdirSync(pictures, { recursive: true });

const source = readFileSync(join(here, "www/scenes.js"), "utf8");
const { Director, SCENES } = new Function(`${source}\nreturn { Director, SCENES };`)();
const module = await WebAssembly.compile(readFileSync(join(here, "dist/octowhere-ui.wasm")));

async function play(scene) {
  let wasm;
  const imports = {
    env: {
      console_error: (at, length) => {
        throw new Error(new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, at, length)));
      },
    },
  };
  wasm = (await WebAssembly.instantiate(module, imports)).exports;
  let now = 0;
  let finger = [0, 0, false];
  let range = 1_500;
  let count = 1;
  let said = 0;
  const held = { power: 0, boot: 0, cover: 0 };
  const keys = { power: 1, boot: 2, cover: 4 };
  const places = [];

  // As the map sets the links by distance, without its lossy edge.
  function relink() {
    for (let a = 0; a < count; a++) {
      for (let b = 0; b < count; b++) {
        if (a === b || !places[a] || !places[b]) continue;
        const apart = Math.hypot(places[a][0] - places[b][0], places[a][1] - places[b][1]);
        wasm.set_link(a, b, apart <= range ? 1 : 0);
      }
    }
  }

  function picture(text) {
    if (!pictures) return;
    const size = wasm.size();
    const rgba = new Uint8Array(wasm.memory.buffer, wasm.pixels(), size * size * 4);
    const rgb = Buffer.alloc(size * size * 3);
    for (let i = 0; i < size * size; i++) rgb.set(rgba.subarray(i * 4, i * 4 + 3), i * 3);
    const name = `${scene.id}-${String(said++).padStart(2, "0")}.ppm`;
    writeFileSync(join(pictures, name), Buffer.concat([Buffer.from(`P6 ${size} ${size} 255\n`), rgb]));
    console.log(`  ${name}  before: ${text}`);
  }

  const page = {
    get wasm() {
      return wasm;
    },
    now: () => now,
    start(devices, startUp, grouped) {
      count = devices;
      if (devices > 1) wasm.start_devices(devices, grouped ? 1 : 0, UTC0 + now / 1000);
      else wasm.start(startUp ? 1 : 0, grouped ? 1 : 0);
    },
    select: (n) => wasm.focus(n),
    hold: (key, down) => (held[key] = down ? keys[key] : 0),
    finger: (x, y, down) => (finger = [x, y, down]),
    say: picture,
    // The scenes' waits are in the module's time, so its pace changes nothing here.
    pace() {},
    range(metres) {
      range = metres;
      relink();
    },
    move(n, east, north) {
      places[n] = [east, north];
      wasm.place(n, east, north);
      relink();
    },
  };

  // A visitor starts a scene from wherever they left the page: here with the second of two devices
  // selected, and the first without a fix and its magnetometer stopped.
  wasm.start_devices(2, 1, UTC0);
  wasm.set(10, 0);
  wasm.set(5, 2);
  wasm.focus(1);
  const run = scene.play(new Director(page));
  let ended = false;
  while (!ended) {
    now += FRAME_MS;
    if (now > MOST_MS) throw new Error(`still playing after ${MOST_MS / 1000} s`);
    const [x, y, down] = finger;
    wasm.step(now, UTC0 + now / 1000, x, y, down ? 1 : 0, held.power | held.boot | held.cover);
    ended = run.next().done;
  }
  picture("the end");
  return now / 1000;
}

const unknown = names.filter((name) => !SCENES.some((scene) => scene.id === name));
if (unknown.length) {
  console.error(`no scene ${unknown.join(", ")}; there are ${SCENES.map((scene) => scene.id).join(", ")}`);
  process.exit(1);
}

let failed = false;
for (const scene of SCENES) {
  if (names.length && !names.includes(scene.id)) continue;
  const started = performance.now();
  try {
    const seconds = await play(scene);
    console.log(`${scene.id}: ${seconds.toFixed(0)} s, played in ${((performance.now() - started) / 1000).toFixed(1)} s`);
  } catch (error) {
    failed = true;
    console.error(`${scene.id}: ${error.message}`);
  }
}
process.exitCode = failed ? 1 : 0;
