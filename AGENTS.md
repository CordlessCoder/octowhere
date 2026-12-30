# AGENTS.md

This repository contains `no_std` Rust firmware for the Waveshare ESP32-S3-Touch-AMOLED-1.75.
The board has a 466x466 round CO5300 AMOLED, CST9217 touch controller, QMI8658 IMU, BMM350
magnetometer, PCF85063A RTC, AXP2101 PMIC, TCA9554 I/O expander, LC76G GNSS module, and an
SX1272-based LoRa module.

Hardware topology, pin routing, initialization findings, and saved reference documents are in
[`docs/hardware-notes.md`](docs/hardware-notes.md) and
[`docs/datasheets/README.md`](docs/datasheets/README.md). Check those before changing board
initialization or peripheral mappings.

## Repository map

- `firmware/` is the firmware: its own Cargo workspace, with the board's toolchain and cargo
  configuration ("Build and test"). Its sources are under `firmware/src/`, below. The root is a
  second workspace, of everything else that builds with cargo, for the host.
- `crates/co5300/` is the CO5300 controller's driver: its start-up, windows, brightness,
  sleep and TE, and the datasheet's other controls, which nothing calls yet but the board has
  run; the board cannot read the controller (`context/BACKLOG.md`). It is generic over a QSPI bus trait, the reset and TE pins
  and a delay, so it builds and tests on the host. `firmware/src/drivers/` holds the display path on the board:
  that trait on esp-hal's SPI DMA, and flushing the framebuffer to the panel.
- `crates/octowhere-peripherals/` owns the I2C devices' drivers: touch, power, RTC,
  magnetometer, audio codec, and their shared register helper. They are generic over `embedded-hal-async`'s
  I2C and build and test on the host; the firmware reaches them as `octowhere::peripherals`,
  and keeps their bring-up and the shared bus. The IMU comes from `ph-qmi8658` rather than a
  local module.
- `crates/octowhere-sound/` owns the device's sounds (`Cue`): what each tells, its notes, the
  samples that play them, made as they are needed (`Player`), and the volumes (`Volume`). It has
  no board dependency and builds for the host. `cargo run -p octowhere-sound --example wav --
  <directory>` writes each as a WAV file. The stage decides when one rings
  (`ui/stage/sound.rs`), and `firmware/src/sound.rs` plays it.
- `crates/octowhere-trig/` holds trigonometry and square roots in `f32`, on the FPU, for every
  crate that runs on the board.
- `crates/octowhere-motion/` owns compass calibration, sensor fusion, IMU unit conversion and
  the magnetic declination from the World Magnetic Model 2025 (`declination`), which holds
  until 2030. It has no board or renderer dependency and builds for the host.
- `crates/octowhere-mesh/` owns the location mesh in `context/LORA-PROTOCOL.md`: its rounds
  (`schedule`), the packet's header and records, sealing them with AES-SIV, the table of positions,
  the timebase, the group and its members (`members`), pairing (`pair`), the exchange
  without a radio, messages and the store every node holds them in (`messages`), which
  neighbours are to pass on what a node sent, and what it sends again (`relays`), removing
  a member by moving the group to a new key (`rekey`), and a device's Ed25519 identity, with
  its X25519 key derived from it, which signs its records (`identity`). It has no radio or
  board dependency and builds for the host. `octowhere-node` runs it over time.
- `crates/octowhere-node/` owns the node that runs the mesh over time (`node`): it listens
  throughout, sends when the channel is clear (`access`), keeps the timebase, pairs, passes
  messages on and carries removals out, on
  whatever radio, clock, random source, device and group store it is given (`Radio`, `Time`,
  `Random`, `Device`, `GroupStore`, `Commands`). Beside it are what it shows the screens and
  takes from them (`view`), the messages it shows them with how far each has gone (`inbox`),
  and the changes it stores (`GroupWrite`). The node is the crate's
  `run` feature, which needs nightly for the allocator its large stores are made in; without
  it the crate holds the view and the writes alone, on stable. It logs through defmt on the
  board and `log` on the host (`fmt`). `firmware/src/mesh.rs` and its modules give it the
  board's seams.
- `crates/octowhere-sim/` runs several nodes on the host, each `octowhere-node`'s node
  unchanged, on virtual time: a simulated air between their radios by a link matrix, with
  collisions, half-duplex radios and a channel check that sees a packet a few symbols in, but
  not one that began before the receiver did; clocks with their own drift; stores that can fail a write
  and restart a node from what they hold; and seeded random sources, so that a run repeats.
  Scenarios are its tests (`tests/scenarios.rs`), which read each node's log lines;
  `OCTOWHERE_SIM_LOG=1` prints them as they come. `tests/security.rs` stages the open items of
  the mesh's security review, with a recording of the air and a bare radio that replays or
  forges packets. `tests/bad_data` gives a node and its screens damaged and made-up packets,
  pairings, NMEA and stored records. `tests/screens.rs` drives devices through
  their screens instead, each stage on `octowhere-ui-script`'s driver linked to its node
  (`MeshLink`). The simulators run it open-ended through its `air`: from the host's
  UTC, paced by the host's clock at up to 120 times, but at the host's pace while a finger or
  key is down and 0.6 s after, so that presses keep their length on a device's clock; with a
  bounded log, links changed live, and nodes powered off and on. Needs nightly, as the node
  does.
- `crates/octowhere-renderer/` owns what the screens draw through: the framebuffer, the damage
  (`dirty`), the draw targets that clip and blend coverage (`target`), `Recording`, and text
  (`text`). Other projects draw through it too, on panels of other sizes, so octowhere's geometry,
  fonts and palette stay out of it: it takes the panel's size as const parameters, and
  `octowhere-ui`'s `chrome` names each type at this panel's. `tests/panels.rs` draws on the
  others: wide and tall, and three at once with one framebuffer each.
- `crates/octowhere-ui/` owns screen state, drawing and touch handling. It has no board dependency,
  so it also builds for the host. `src/chrome.rs` is the renderer at the panel's size, with the
  fonts and the palette. The firmware re-exports its `chrome`, `framebuffer`,
  `motion` and `ui` modules, and the UI keeps re-exporting the motion modules under `ui::` for
  existing screen and test paths. `src/ui/mod.rs` says how to add a screen. In `src/ui/`:
  - What screens are made of: `list`, the items a settled screen shows, which draw it and give its
    damage; `control`, a screen's buttons in one table, which it draws and looks a tap up in;
    `parts`, the titles, buttons and figures of the 2026-10-04 hand-off's consistency rules;
    `backdrop`, the pattern behind a place's screens; `slide`, the deliberate slide that confirms
    leaving, removing and declining; `icon`; `text`, placing text by its ink; `stroke`,
    antialiased paths, arcs and polygons; `scatter`, the halftone of the clock, the identity,
    help and power off; and `reveal`, the icons and cells coming in.
  - `stage` holds the screen state and turns touch and readings into redraws and settings to
    store. Its modules: `routing`, where a touch goes; `resting`, resting and what the power key
    opens (its `Modal`); `overlay`, the drawer and toasts; `entry`, the faces' entries; `surface`,
    what fills the panel and the slab from one to the next; `cut`, the cuts that take the whole
    panel; `damage`, the lists of what shows and what a step changes of them; `opening`, the
    start-up; and `sound`.
  - The faces: `clock_screen`, `compass_screen`, and `members`, the others' bearings round a ring
    turned to the true heading, over a grid that keeps to true north. `always_on` is the face the
    screen rests on, and `screens` the ring of faces and the readings they show.
  - The settings: `panel`, the grid; `sheet`, its way over the faces and back, two pages of an
    upright `pager`; `settings`, the pages it opens; and `picker`, the zone picker.
  - `group`, the group, name and pairing screens. Its `view` is what the mesh publishes and the
    requests they make of it, from `octowhere-node`.
  - `events`, what happened at run time (GNSS incidents, messages, calls for help and removals),
    each one entry through its life, and `drawer`, the Events and Messages drawer an upward drag
    opens: its details, the conversations, drafts and their review (`messages`), a removal's
    request, its decline and two that compete (`removals`), the lists that scroll, drawn, measured
    and tapped from the iterator that places their rows (`scroll`), the toasts and the unread arc.
  - `help`, what holding the power key opens, to call the group, and `power_off`, the confirmation
    its POWER OFF opens.
  - `startup`, the self-test, identity, logo card and fault screen that open the firmware.
  - `motion`, the sequences of 33 ms cuts, each picture worked out from its step alone: the slab
    from one screen to the next, the faces building in and the way back to dark or the always-on
    face, a notice, a flood, a pairing's code and its end, the calibration's ring and power off.
  - `gesture` and `pager`; `rest`, the screen timeout, the dim and the fades
    between levels; and `shift`, the pixel shift's positions against burn-in and the column split
    the flush shares.
- `crates/octowhere-ui-script/` steps a stage on a simulated clock for tests, renders and the
  simulators (`Driver`), and links one to a mesh node outside it (`MeshLink`). Its `sim` is a
  mesh for the host, which answers the group screens' requests with a scripted device on the
  other side of a pairing and synthetic names and positions. Its `board` is the simulators' board:
  synthetic readings, the keys and the touch controller, as the firmware's tasks would hand them
  on. It is a crate of its own so that
  the firmware does not link it; `octowhere-ui`'s tests and examples take it as a
  dev-dependency.
- `firmware/src/main.rs` starts the board: the heaps, the executors, and `bring_up`, which
  checks each part behind the self-test and spawns the task that owns it. Each task is in a
  module with the signals others reach it by: `display`, core 1 and the panel; `frame_loop`,
  which feeds the stage and hands on what it draws; `sensors`, the PMIC and RTC, and powering
  off; `gnss`; `motion`, the IMU and magnetometer; `touch`; `zone`; `boot_key`; `lora`, the
  radio and its RF switch, which `mesh` runs the node on; `saves`, the flash's writes; and
  `recovery`, the panic handler and the watchdog ("Crashes"); and `rest`, what the chip saves
  while the screen rests ("Cargo features").
- `firmware/src/crash.rs` holds what is kept of the last crash, when the watchdog is fed, and how
  long repeated crashes hold off a start. It has no board dependency, and `host-tests` tests it.
- `firmware/src/board.rs` holds display geometry, the TCA9554 line indices, and the I2C
  addresses that external crates take. GPIO numbers are not there: they live at the binding
  sites in `main.rs`, where the pins are handed out, and `docs/hardware-notes.md` has the pin map.
- `crates/tz/` finds the time zone under a position and converts UTC to local time, from zone
  data built into the binary. `tools/tz-data.py` rebuilds `crates/tz/data/zones.bin` and the
  crate's test vectors from timezone-boundary-builder's boundaries and the IANA rules; its header
  has the command. The boundaries are ODbL, and `crates/tz/data/NOTICE.md` carries the
  attribution the licence asks for. Its default `boundaries` feature, which `octowhere-ui`
  forwards, holds the boundaries and the lookups by position; without it only the tables before
  them are built in, which `tools/ui-web` uses.
- `firmware/src/gnss_time.rs` estimates when each UTC second begins on the local timer, from
  when the GNSS module's bursts arrive. It has no board dependency, and `host-tests` tests it.
- `firmware/src/reference_position.rs` decides which GNSS fixes to store for the module to
  start from: one about a kilometre from the fix stored, at most once every 5 minutes, and the
  latest at power-off when the interval held it back (owner, 2026-10-13). It has no board
  dependency, and `host-tests` tests it.
- `firmware/src/settings.rs` keeps settings in flash across restarts, in an ekv database: the
  time zone mode, the manually chosen zone, the zone GNSS last placed the device in, the display's
  brightness, the screen timeout, and whether the screen rests on the always-on face. The last
  crash is there too. The
  last GNSS fix sits beside them, and clearing the settings keeps it, as the module's own saved
  navigation data keeps a position too. So does the mesh's state: this device's Ed25519 seed,
  which its keys come from, and name, the end of its block of
  message sequence numbers, and its group's key and its generation, id, members and gone
  members, and removals, and the key messages kept for members that missed a switch. Clearing
  the settings leaves the mesh's state (owner).
  `firmware/partitions.csv` is the flash layout, and the cargo runner flashes it.
- `tools/compass-texture.py` records the design's compass fields into
  `crates/octowhere-ui/src/ui/compass_texture.rs`, from the design's own generator, and checks
  the recording repaints it exactly.
- `tools/tz-references.py` writes each zone's reference point into `crates/tz/src/references.rs`,
  which the picker ranks zones by.
- `crates/` also holds the local `lc76g`, `sx127x-lora` and `sx127x-common` crates.
- `host-tests/` is the std test harness for the board-side modules.
- `tools/ui-sim/` runs the stage in a desktop window. `tools/ui-web/` builds it to
  WebAssembly with a page that runs it in a browser, controls in place of the desktop's keys.
  Both run several devices side by side too, each a stage on the firmware's own mesh node on
  `octowhere-sim`'s air, with the link matrix and the air's speed editable while they run;
  one device alone keeps the scripted mesh (`octowhere_ui_script::sim`). The web simulator's
  `build.sh` writes the static site to `dist/`, `deploy.sh` copies it to a server over SSH,
  and `.github/workflows/ui-web.yml` publishes it to GitHub Pages. In its `www/`, `sim.js` runs
  the page, `map.js` draws the devices on the air with their packets, and `scenes.js` holds the
  scenes that touch the real screens by their coordinates. A change that moves what a scene taps
  breaks it: `check.mjs` plays them all without a browser, and the workflow runs it before it
  publishes. `tools/design-compare.py`
  puts screens beside the design's renders. `tools/` also holds the bench scripts.
- `README.md` and the guides in `docs/`, which [`docs/README.md`](docs/README.md) lists, are for
  people new to the project: the architecture, the mesh, the hardware, what is verified and how
  to build. They explain, and this file and `context/` stay the authority. Change them when what
  they say changes, above all "Not yet verified" in `docs/verification.md`.
  `tools/readme-images.py` redraws their pictures from the `render` example.
- `docs/` also holds hardware reference: the topology notes, the datasheet pack, and captured
  GNSS, LoRa and compass traces under `docs/logs/`.
- `context/` holds the agent-facing documents below. This file stays at the root.

`context/` carries what is not in the code:

- [`context/BACKLOG.md`](context/BACKLOG.md) lists open work that is not in progress, and says
  where each entry's detail lives. Read it when choosing what to do next.
- [`context/SCREEN-DESIGN-BRIEF.md`](context/SCREEN-DESIGN-BRIEF.md) briefs a design agent on
  a new screen: the hardware, what the renderer draws and what it costs, what data the screens
  receive, and the approved screens. It describes the screens as built, including the
  settings panel. Captures of their states are in `context/screen-captures/`, drawn by the
  `render` example. Keep it current when the renderer, the costs or the screens' data change. The compass's earlier specification and the design
  round's questions and answers were removed once the firmware implemented them; git history
  has them.
- [`context/design/`](context/design/README.md) is the approved design of every screen, from
  the design agent's hand-off of 2026-09-26: the S1 self-test, the G19 identity and G17 card,
  the K1 clock, the C1 compass, the S1 settings overview with the D3 screens it opens, and the
  H2b always-on face, and the later hand-offs that amend it, the 2026-10-02 pairing and group
  screens last. The owner approved all of it; its `DECISIONS.md` records that and settles
  what the hand-offs left open. Only `DECISIONS.md` and `docs/` are in the repository: the
  hand-offs, renders, references and specs, and the update and power-off packages in
  `context/`, are kept locally and ignored by git (owner, 2026-10-02), and the README lists
  them. Start at `handoffs/IMPLEMENTATION-HANDOFF-CURRENT.md`, which names the render each
  state is checked against. The README says how to run the concept renderers from the fonts
  under `assets/`. `specs/` keeps the earlier functional specs with the owner's decisions
  since (clock face, wordmark, compass animation, settings panel, round 3 display and motion,
  round 4 clock); the hand-off overrides them where they conflict, and
  `SCREEN-DESIGN-BRIEF.md` has where the build interpreted them. Only the start-up's
  identity, logo card and fault screen run at 30 fps; everything else keeps timings in ms. The
  design agent's full backup is `context/octowhere-design-project/`, also kept locally.
- [`context/WORKING-NOTES.md`](context/WORKING-NOTES.md) is how the work is done here: how
  the owner reviews, the board's rules and pitfalls, measuring draws, driving `ui-sim`
  without a display, and what is settled. Read it before using the board.
- [`context/HARDWARE-VERIFICATION.md`](context/HARDWARE-VERIFICATION.md) lists open hardware
  questions from static review. They are questions, not confirmed defects.
- [`context/ui-firmware-review/`](context/ui-firmware-review/README.md) is the 2026-10-04
  code-quality review of the UI crate and the firmware at `57a0c86`: its brief, each
  reviewer's findings, and in the README the bugs verified and the findings to take first.
- [`context/driver-comparison-2026-10-06.md`](context/driver-comparison-2026-10-06.md) weighs
  the drivers we wrote for the touch controller, PMIC, RTC, magnetometer, panel and GNSS
  against crates.io's for the same chips, and says why each stays ours. Read it before
  swapping one for a published crate.
- [`context/POWER-INVESTIGATION.md`](context/POWER-INVESTIGATION.md) holds what the device's
  power was found to depend on (2026-10-04), from datasheets and sources, none of it measured:
  the parts' draw, esp-rtos's light sleep and what it would break, and contention against slots
  for the mesh. The plan to measure them is `docs/power-measuring.md`. Read it before changing
  sleep or medium access.
- [`context/IMPLEMENTATION.md`](context/IMPLEMENTATION.md) is a finished multi-agent brief kept as
  a record. Its partition is historical.
- [`context/LORA-PROTOCOL.md`](context/LORA-PROTOCOL.md) is the agreed design for the location
  mesh of up to 32 nodes: band and radio settings, gossip digest, contention for the channel,
  packet layout, messages, crypto and pairing. Steps 1 to 4 and 6 of its build order are implemented,
  step 5 went with the slots, and step 7 closed with the cancel rule.
- [`context/palette-reference.md`](context/palette-reference.md) records the colour values from the
  reference board and the role each one plays in `chrome.rs`.

`IMPLEMENTATION.md` tells the reader to keep full-frame flushing until a hardware check passes. It
is a record of what that round was told, not current instruction, and the firmware now flushes
partially. `HARDWARE-VERIFICATION.md` has what has been checked of that since.

## Build and test

The repository is two Cargo workspaces. `firmware/` is the board's: the `esp` toolchain from
[`firmware/rust-toolchain.toml`](firmware/rust-toolchain.toml), and from
[`firmware/.cargo/config.toml`](firmware/.cargo/config.toml) the board's target, with `core`
and `alloc` built from source. Cargo reads that configuration from the directory it starts in
and every parent, so a build started inside `firmware/` is for the board and one started
anywhere else is not. The root is the host's: every crate under `crates/`, `host-tests`,
`tools/ui-sim` and `tools/ui-web`, on the nightly from
[`rust-toolchain.toml`](rust-toolchain.toml), which the mesh's node needs for the allocator
API. The firmware builds the crates it takes from `crates/` by path, and pins their
dependencies in its own lockfile; the root's lockfile pins them for the host.

From the root:

```text
cargo fmt --all --check
cargo nextest run --workspace --locked
cargo test --workspace --doc --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo nextest run -p octowhere-node --locked --no-tests=pass
cargo clippy -p octowhere-node --all-targets --locked -- -D warnings
cargo nextest run -p octowhere-node --locked --features phantom
cargo nextest run -p octowhere-tz --locked --no-default-features
cargo clippy -p octowhere-tz --all-targets --locked --no-default-features -- -D warnings
cargo clippy -p ui-web --target wasm32-unknown-unknown --locked -- -D warnings
cargo clippy -p octowhere-renderer --target thumbv8m.main-none-eabihf --locked -- -D warnings
tools/ui-web/build.sh && node tools/ui-web/check.mjs
cargo nextest run -p sx127xlora --locked --features sync
cargo nextest run -p sx127xlora --locked --features sync,half_duplex
cargo clippy -p sx127xlora --all-targets --locked --features sync -- -D warnings
```

Tests run under cargo-nextest (owner, 2026-10-06; `cargo install cargo-nextest --locked`),
which runs every test of every binary at once, where `cargo test` runs the binaries one after
another: the workspace took 45 s against 160 s. It runs no doctests, so the second line does:
`host-tests` holds a compile-fail check that a `util::Swap` half whose value is not `Send`
stays on its thread. Without its `run` feature the node has no tests, which nextest counts as
a failure unless told otherwise. nextest shows a test's output only when it fails; its
`--no-capture` shows it as it comes, a test at a time, as `OCTOWHERE_SIM_LOG=1` needs.
Tests build at `opt-level = 1` (owner, 2026-10-08; `[profile.test]` in the root manifest): the
UI's damage tests redraw a whole frame for each one they check, and the workspace's tests took
12 s unoptimised against 1.5 s, for about three times the CPU on a clean build. A debugger
stepping through a test sees optimised code.

From `firmware/`:

```text
cargo fmt --check
cargo build --release --offline
cargo clippy --release --offline -- -D warnings
```

A build of the whole workspace turns on, in each crate, every feature any member asks of it.
So the workspace's tests run the node with the simulator's `run`, `log` and `phantom`,
and `octowhere-tz` with its boundaries; the lines with `-p` test them without. The radio
driver's register tests (`crates/sx127x-lora/tests/driver_sync.rs`) build only with its
blocking `sync` feature, which no member asks for, so only the last three lines check them;
the second runs them in the FIFO layout the firmware uses. A plain `cargo build` in
`tools/ui-web` builds the page's module for WebAssembly, from its own `.cargo/config.toml`.

The web simulator's scenes need Node 22 or later. `node tools/ui-web/check.mjs --pictures <directory>
<scene>` also writes the panel at each caption, which shows where a scene went wrong.

`.github/workflows/checks.yml` runs all of these on each push to master and each pull request,
and lints the firmware under each of its features. It pins the `esp` toolchain at 1.98.1.0:
1.100.0.0 fails to link the firmware (2026-12-24).

The firmware's clippy lints the firmware alone, because the crates it builds by path are not
members of its workspace. The root's clippy lints those, and its nightly flags more than the
`esp` toolchain's.

The root's `cargo fmt --all` covers every member, and the firmware's line its own sources.
Drop `--check` to apply either.

`cargo run --release`, from `firmware/`, uses the configured `espflash` runner to flash
the board with `partitions.csv` and decode its log. The firmware logs only through defmt, so the image holds an index per message rather than
its text, and the serial stream needs the ELF to read. `espflash monitor --non-interactive
--log-format defmt --elf <elf>` reads it, and restarts the board as it opens the port. Do not add
`--no-reset`: it has left the board frozen in download mode. `DEFMT_LOG` in
[`firmware/.cargo/config.toml`](firmware/.cargo/config.toml) sets the level at compile time. It
is `info`, which leaves out the periodic sensor samples and the GNSS start-up trace; build with
`DEFMT_LOG=debug` for them.

[`firmware/espflash.toml`](firmware/espflash.toml) has espflash mark the image for an 80 MHz
flash clock, which the ROM and the bootloader read it at; the firmware sets its own clock when
it starts the PSRAM. espflash reads it from the directory it runs in. QIO does not boot: the ROM
cannot read the bootloader in it.

Every release build emits one `linker_messages` warning about a LOAD segment with RWX permissions.
It is expected for this target and is not a regression.

The UI runs on the host through `crates/octowhere-ui`. Its tests drive a `Stage` through
`octowhere-ui-script`'s `Driver` with taps, swipes and readings, and check that a redraw clipped
to tiles matches a full one. `tools/ui-sim` plays scenes written on the same driver, from its
`scenes.rs`, and records them to GIF or MP4 the same every run, which is the way to share an
animation. Its MP4s are 4:4:4 H.264, which keeps the panel's thin coloured lines sharp. 4:2:0
smears them, and doubling the size to keep a colour sample per pixel breaks players' scaling
(owner). Players built on ffmpeg or VLC take 4:4:4, as do Chromium and Firefox on Linux; Safari
and Windows' decoders were not tried. `ui-sim --trace <directory>` plays every scene
and writes a hash of each frame, its damage and what the step asked for, and fails if a partial
redraw leaves the panel stale, or a stage that stands still waits for a change already past, which
would spin the frame loop; `--compare` holds two traces against each other, which is the check
that a change meant to leave the screens alone does. The `render` example writes every screen to PNG, and lays a frame of each state out in one `screen-atlas.png`
headed by the revision that drew it; the tiles' order is fixed in `examples/render/atlas.rs`,
so two revisions' atlases compare tile for tile until a tile is added. `tools/ui-sim` is also
the interactive window. Both render through the firmware's own drawing code, so they show what the
panel will show, but they say nothing about draw time on the target. Commands are in the headers
of `examples/render.rs` and `tools/ui-sim/src/main.rs`. Keep the crate free of board
dependencies: that is what lets the host build it, and its manifest enforces it.

`host-tests` pulls the board-side modules it can test (`util`, `gnss_time`, `crash`,
`reference_position` and `settings_queue`) in from `firmware/src/` by `#[path]` rather than
copying them, so those must
keep compiling for std on x86. Board-only drivers stay out of it. See [`host-tests/README.md`](host-tests/README.md).

The data-cache settings in [`firmware/.cargo/config.toml`](firmware/.cargo/config.toml) affect
drawing and SPI flush timings. Change them only with a measurement.

`cargo outdated --depth 1`, in `firmware/` and at the root, is the drift check.
`--root-deps-only` fails in `firmware/`: it drops the path dependencies outside the workspace,
and a feature names one. The check rebuilds a temporary manifest with a stable cargo, so any
`cargo-features` line in a manifest stops it working. Weigh that cost before adding one.

## Binary size

Measure the flash image with `espflash save-image`, not the section totals. `xtensa-esp-elf-size`
counts bytes that alignment padding absorbs, and the two disagree by a wide margin on this target.
The image is currently 1,971,168 bytes, 12.58% of the 15,663,104-byte app partition that
`partitions.csv` gives it (the plain build at `3159546`; it was 1,970,048 at `4248ff8`,
1,963,760 at `2d4c90e`, before the kerning, 1,844,992 at `6cc9087`, 1,841,904 at `a5b7a23`,
1,841,408 at `9d0f999`, which dropped the slots, 1,846,208 at `0d2c723`, 1,840,576 at `a691310`,
1,840,544 at `96bcb72`,
1,839,344 at `407e1bf`, before
the scan line's read buffer, 1,845,216 at `089383e`,
1,847,216 after the mesh clean-up, `45c1bda`, 1,846,768
once the firmware moved into `firmware/`, 1,848,064 at `75eef9d`, and at `91b72a4` 1,835,136, and
1,837,792 with the inject features).
Since the move, panic locations name the local crates by absolute path, as they always named
registry crates, so the size moves a little with the checkout's path: a worktree with a longer
one built 96 bytes more. `860d1f6` alone added
36.8 KB to it while its functions grew by about 1 KB, so most of that is likely padding the
image crossed into. Measure from `firmware/` with `espflash save-image --chip esp32s3
--flash-size 16mb --partition-table partitions.csv <elf> <out>`; without those two options it
assumes 4 MB of flash and the default table. The time zone
data is about 390 KB of that, and its boundary tolerance in `tools/tz-data.py` is the lever: the
bench branch `bench/tz-boundary-size` tabulates size against accuracy. PP Fraktion Mono Bold with
all of printable ASCII was about 54 KB; its replacement, Martian Mono Bold, is not measured.
Subsetting it to the glyphs in use is the other lever.

`panic = "immediate-abort"` is the size lever, and it is not taken. It needs
`cargo-features = ["panic-immediate-abort"]` restored to unlock it, which costs the drift check
above. The older route through `build-std-features` no longer exists; the toolchain rejects it and
names the profile setting instead.

It was measured at 43,632 bytes of code and data but only 9,568 bytes of image, 0.23% of the
partition. Most of the saving is in `.rodata`, which the linker pads to a 196,608-byte window
either way. The saving is headroom rather than occupancy: `.rodata` has 31,992 bytes left in that
window and would have 59,936 with the setting, and crossing the window costs a further 65,536 bytes
in one step. Those figures predate the time zone data, which added about 390 KB to `.rodata`, so
remeasure before relying on them. It costs every panic message, location
and backtrace, so it is a poor trade before the feature set is complete.

## Measurement code

Code written to take a measurement is kept, not reverted. Commit it to its own `bench/<topic>`
branch, based on a committed revision rather than on uncommitted work, and build it in a temporary
`git worktree` so the main checkout is untouched. Gate it behind a cargo feature that diverts
`async_main`, as `fontdue-target-bench` does, so the branch still builds normally. Report the
branch and the command that reruns it alongside the numbers. The branches below predate the
firmware's move into `firmware/` (2026-10-04), so each builds from its own root, as the
repository did then. A commit without `c5df59e` builds only with the old fonts put back under
`assets/`: their licences keep them out of this repository, and its history was rewritten without
them. The owner has them. Never commit them or push a commit from before the rewrite.
Existing ones: `bench/f32-division`,
and `bench/fontdue`, which adds IRAM placement (`fontdue-iram`), a serial glyph dump
(`fontdue-bench-dump`, compared by `tools/compare-glyph-dumps.py`) and a compressed line store
decode bench (`fontdue-line-store`) to the font benchmark; `bench/opt-level`, which times the
draw alone under `timing-log` and builds the firmware at each candidate opt-level;
`bench/fontdue-pin`, which dumps every glyph's metrics and stops each run on a done marker with
`tools/flash-until.sh`; `bench/gyro-cod`, which measures the gyro offset around the IMU's
on-demand calibration (`gyro-cod-bench`); `bench/compass-draw`, the compass screen's draw timed
per part before the coverage-row rewrite, with the antialiased ring variants and fontdue's share
of the text (`compass-draw-bench`); and `bench/compass-draw-rows`, the same bench on the
rewritten draw path, with pixel checks of the precomputed ring and the turned ticks, the clear
variants and the text split (`compass-draw-bench`); and `bench/compass-states`, the implemented
compass design's full draw in each state, entering, and early and halfway through a swipe
(`compass-state-bench`); and `bench/compass-c1`, which measures C1's full states and entry
steps, a swipe and one-degree redraw with core 1 flushing (`compass-c1-bench`); and
`bench/font-scale`, the same draw with a warm and a cold glyph
cache, and `tools/font-scale-sweep.sh`, which reruns it at each fontdue `scale`;
`bench/glyph-cache`, which counted the removed glyph cache's contents on the host
(`examples/glyph_cache.rs`) and the heap on the board (`glyph-cache-bench`); and
`bench/no-glyph-cache`, both benches on the uncached draw path; and `bench/touch-cover`, which
logs every touch report and polls during a cover (`touch-report-log`); and `bench/zone-lookup`,
which replaces the GNSS position with a tour of synthetic fixes and logs each zone lookup's
steps and time, each settings write, and how long it held core 1 (`zone-lookup-bench`); and
`bench/tz-boundary-size`, a host script that simplifies timezone-boundary-builder's zone
polygons at several tolerances, sizes their encoding and checks every GeoNames city of over
15,000 people against the full set (`tools/tz-boundary-size.py`, usage in its header); and `bench/face-draw`, which starts on the clock
face with a fixed zone, reruns the clock's and the compass's entries in turn with a synthetic
heading, and logs every draw's time and area (`face-draw-bench`); and `bench/tearing`, which drags a
synthetic finger between the faces and logs TE's period and pulse and each flush's wait and
length (`tearing-bench`), with TE moved to a scan line by `tearing-scanline` (`TE_LINE` at build
time), and splits each flush into copying and transfer time, times one transfer alone and logs
core 0's step and draw; `flush-spin` spins on each chunk and `flush-chunk` takes larger chunk
buffers from the heap (`FLUSH_DESCRIPTORS` at build time); and `bench/psram-dma`, built on it,
which sends full flushes by DMA straight from the PSRAM framebuffer (`flush-psram-dma`, chunk
size `DIRECT_CHUNK`) at a build-time SPI clock (`SPI_MHZ`), PSRAM block size (`EXT_BURST`) and
transmit FIFO depth (`OUT_FIFO`), optionally with core 0 no longer drawing (`idle-core0`); and
`bench/clock-draw`, which alternates the clock face (20 s, the RTC's time in a fixed zone) and
the compass (3 s), and logs every draw's time and area with the clock face's time per part,
from an optional timer in `octowhere_ui::part_timing`, and the internal heap's use and peak every 5 s (`clock-draw-bench`); and
`bench/fault-draw`, which plays the start-up's fault demonstration for each part in turn and
logs each fault frame's draw per part, and at start-up times the knocked-out row write and
outlined text alone (`fault-draw-bench`); and `bench/scatter`, which replays the start-up
and logs each identity and card frame's draw, the identity's per part, its damage and the step,
and at start-up times the scatter, its arithmetic's primitives and small fills alone
(`scatter-bench`); and `bench/charge-fault-draw`, which replays a demonstrated failure every
30 s and switches a synthetic 87 % battery's charging every 4 s on the clock face, and logs every
draw with the start-up frame it drew (`charge-fault-bench`, summarised by
`tools/charge-fault-summary.py`); and `bench/fill-rect`, which alternates the clock face and the
compass and logs every draw with the count and time of its solid fills (`fill-rect-bench`,
`fill-rect-scene` for the draw times alone, `fill-rect-off` with the framebuffer's fill skipped,
summarised by `tools/fill-rect-summary.py`; `round-scene` instead replays the start-up and
drags the settings panel between its pages, with `round-restore` putting back the removed circular
clip, summarised by `tools/round-summary.py`), and on the host groups every fill that reaches the
framebuffer by the drawing that asked for it (`tests/fill_sources.rs` in `crates/octowhere-ui`);
and `bench/startup-v11`, which replays the V11 start-up for ever and logs each identity and card
frame's draw by part and the internal heap in use (`startup-bench`, summarised by
`tools/startup-summary.py`); and `bench/touch-latency`, which times each touch read from the
controller's INT edge, caught by a pulse counter, through the read, the step, the draw, core 1's
wait for TE and the flush that show it (`touch-latency-bench`, summarised by
`tools/touch-latency-summary.py`), can replace the controller's reports with a scripted finger
(`touch-latency-synthetic`) and put back the old blocking handoff (`touch-latency-fifo`),
runs the finger on both handoffs with `tools/touch-latency-sweep.sh`, logs every read as it is
made, with the report's bytes (`touch-read-log`), times each lift from its report to the step that counts it, and steps the controller through its modes on each short BOOT press (`touch-mode-probe`); and `bench/compass-field`, which holds the compass on
its settled fields with a turning synthetic heading and logs every draw's time
(`compass-field-bench`, summarised by `tools/compass-field-summary.py`); and
`bench/flush-shift`, which times flushes on core 1 with no wait for TE, whole and in regions,
at each pixel shift position, beside the region flush from before pixel shift
(`flush-shift-bench`, summarised by `tools/flush-shift-summary.py`), on the driver before its
crate at `fa55d07` and on the crate at `a4eaf81` (results in
`docs/logs/display/co5300-crate-2026-10-05/`); and `bench/co5300-controls`, which steps the
panel through the crate's other controls, 6 s each, and counts TE pulses in each mode
(`co5300-controls-bench`); and `bench/settings-save`,
which saves a key nothing reads every 3 s and logs each save's flash operations and how long
it held the display core (`settings-save-bench`, summarised by `tools/settings-save-summary.py`); and
`bench/startup-handover`, which replays the start-up 6 s after each handover, every other time
with a part failing, with a synthetic battery whose charging flips every two rounds, and logs
each start-up and fault frame's and the clock entry's step and draw (`startup-handover-bench`,
summarised by `tools/startup-handover-summary.py`; results in
`docs/logs/display/startup-handover-2026-10-01.md` and, before and after the heap work with the
before build on `bench/startup-heap-before`, `docs/logs/display/startup-heap-2026-10-03/`). And
`bench/gnss-stuck` holds the GNSS module in reset twice and switches its NMEA output off, for
`gnss_task`'s recovery to clear (`gnss-stuck-bench`). And `bench/mesh-pa` sends every round,
cycling the transmitter through both PA pins at two powers each, and logs what each node hears
(`mesh-pa-bench`; results in `docs/logs/lora/pa-2026-10-01/`). And `bench/mesh-crc`
sends in every other slot and logs every packet's bytes, sent and received, with what each
board was doing (`mesh-crc-bench`); `mesh-monitor` adds an RSSI watch of the channel and
`mesh-low-power` sends at +2 dBm. `tools/mesh-crc-compare.py` and `tools/mesh-burst-compare.py`
read two nodes' logs; results in `docs/logs/lora/crc-2026-10-02/`. And `bench/jtag-read` adds
`tools/jtag-read`, a host tool on the owner's probe-rs fork that times reading a framebuffer
over the USB JTAG with the core running and halted; the result is in `context/BACKLOG.md`. And
`bench/stack-watermark` paints core 0's stack at boot and logs the deepest it has been used
every 15 s (`stack-watermark-bench`, with the inject features to drive the boards), on master
since `77d644c`; results under "Memory". And `bench/ui-allocations` counts the stage's heap requests on the host, the
largest, the sizes asked most and the most held at once, through every start-up, on the faces
and through the settings panel and the screens it opens, counting only the stage's own steps
and draws (`crates/octowhere-ui/tests/heap_requests.rs`); results in `context/BACKLOG.md`. And
`bench/runtime-screens` times each step, draw and flush and samples the internal heap while
`tools/runtime-screens-bench.sh` drives the 2026-10-04 hand-off's screens on a board, with
each kind of item a list draws timed apart (`runtime-screens-bench`, summarised by
`tools/runtime-screens-summary.py`; results in `docs/logs/display/runtime-screens-2026-10-04/`).
And `bench/startup-timing` logs, 9 s into each boot, when boot reached each step and when each
part's check started and ended (`startup-timing-bench`, run on the boards by
`tools/startup-timing.sh` and summarised by `tools/startup-timing-summary.py`), and keeps them
for a debugger to read without a reset (`tools/startup-timing-read.py`), which a cold start
needs; `tools/startup-timing-cold.sh` reads each board every time it is plugged back in.
Results in `docs/logs/display/startup-timing-2026-10-06/`. It also marks when `main` starts, when
the settings and the mesh's state have been read, when core 1 starts the panel's controller and
flushes its first frames, and when the panel first lights; `startup-te-check` checks that the
panel's reset turned TE off. Results in `docs/logs/display/display-startup-2026-10-08/`. And `bench/relay-pruning` counts
in the simulator the packets a flood and a removal take, sets them beside the fewest a flood
could use, and tries relay changes through knobs whose defaults are the firmware's
(`crates/octowhere-sim/tests/relay_cost.rs`, an ignored test, summarised by
`tools/relay-*.py`); results in `docs/logs/lora/relay-pruning-2026-10-06/`. And
`bench/contention-review`, built on it, gives every node a fix, measures the channel's use and
what the position table's rotation costs (`crates/octowhere-sim/tests/channel_load.rs`,
summarised by `tools/channel-load.py`), and adds switches for a removal's rest,
acknowledgements, catch-ups and send order; results in
`docs/logs/lora/contention-review-2026-10-07/`. And `bench/removal-changes` carries both onto
master after the removal changes, with switches defaulting to the firmware, and adds rounds to
a removal's switch (`RELAY_COST_EXTRA_ROUNDS`, summarised by `tools/removal-cutoff.py`), a
follow-up packet and an answer to an unlike digest for a chain's end (`RELAY_COST_FOLLOW_UP`,
`RELAY_COST_ANSWER`), and counts positions never shown; results in
`docs/logs/lora/removal-changes-2026-10-07/` and `docs/logs/lora/rotation-2026-10-07/`, whose
rotation runs predate its merge of master, which dropped the rotation and its switch. And
`bench/own-position` logs, for each packet a node sends, its own position's stamp against the
packet's base, before and after a stand-in fix was stamped from the mesh's clock; results in
`docs/logs/lora/own-position-2026-10-08/`. And `bench/crowded-screens` stands 31 placed members
and a private message from each in for what the mesh publishes, turns the heading when told,
and times each frame's step, draw and flush and the heap while
`tools/crowded-screens-bench.py` drives the member face and the drawer
(`crowded-screens-bench`, summarised by `tools/crowded-screens-summary.py`); results in
`docs/logs/display/crowded-screens-2026-10-08/`. And `bench/reference-position` feeds the stored-fix
tracker a stand-in fix once per boot, for a board with no sky, and deletes the stored fix at
boot to clear it after (`reference-position-bench`, `reference-position-forget`); results in
`docs/logs/gnss/reference-position-2026-10-13/`.
And `bench/member-face-draw` turns the member
face with 1, 4 and 31 others placed, drawn by the strokes as they were before `294c551` and as they
are, and logs the medians of the whole draw and of each kind of part (`member-face-bench`, which
needs no fix, compass or second board; `cargo run --release -p octowhere-ui --features face-bench
--example face_bench` runs it on the host). It has not run on a board. And `bench/power` steps the
board through one part's draw at a time, with USB unplugged and a power analyser in the battery's
place: the panel, the GNSS module, the radio, the motion sensors, the sound and the CPU's clock
(`power-bench`, its steps in `firmware/power-bench.txt`, and `power-bench-sleep.txt` with
`light-sleep`). Each step opens with a pattern of pulses in the draw, by which
`tools/power-summary.py` splits the recording. `docs/power-measuring.md` has the session. It has not
run on a board. `bench/power-esp-hal-1.3` is the same on the `esp-hal-1.3` branch.

## Concurrency

Core 0 runs two executors. The thread-mode one runs `async_main`, the frame loop and the tasks
that never use the I2C bus. `BUS_EXECUTOR` runs every task that does, from the `FROM_CPU_INTR2`
software interrupt at level 1, so they preempt thread mode instead of waiting for it to yield.
Core 1 owns the display SPI/DMA path.

- `async_main`, in thread mode, pulses the panel's reset, loads the settings, starts core 1,
  spawns `bring_up` on `BUS_EXECUTOR`, then runs `frame_loop`. `bring_up` brings each part up
  against its deadline, above thread mode so that the self-test's frames do not hold its checks
  up. It reports when each check starts and how it ends to the start-up's self-test through
  `BOOT_REPORTS`, the radio's last, then spawns the tasks below with the parts that answered. A
  part that fails is left out, and its owner runs without it; there is no motion task without
  the IMU. `frame_loop`
  owns drawing. The start-up's sequence runs from its first step, which waits for core 1 to
  start the panel (`DISPLAY_UP`). It takes touch reads from `TOUCH_READS`, asking for one through `TOUCH_POLL`
  while a contact is held, and the latest sensor values from `SENSOR_STATE` and
  `MOTION_STATE`, draws into its current framebuffer, records `dirty` and the display level to
  set, and hands the state to core 1.
- `sensor_task`, on `BUS_EXECUTOR`, owns the PMIC and RTC, and takes the GNSS state from
  `GNSS_STATE` and the zone from `ZONE_STATE`. It publishes a whole `SensorSnapshot` through the
  `SENSOR_STATE` signal every 250 ms, and passes each fix to `zone_task` through `ZONE_FIX`. It
  passes the PMIC's power key presses to the frame loop through `KEY_PRESSES`. Once
  `GNSS_PARKED` is set, it waits for every write queued to be saved and has the PMIC power the
  board off, and restarts the board if it is still running 3 s later (owner, 2026-10-06). Every
  write reaches `settings_task` through `firmware/src/saves.rs`, which keeps each setting's
  latest change until it is saved, so that none is dropped.
- `gnss_task`, on `BUS_EXECUTOR`, owns the GNSS module. `bring_up` checks only that the module
  answers, so the task first configures it, and sends it the RTC's time and the last fix
  (`$PAIR600`) after a reset or a power-on. The module sends a burst of NMEA each second, and the task reads it only from
  100 ms before the burst is due until it has drained, leaving the bus alone between. It
  publishes the parsed state through `GNSS_STATE` and times UTC on the local timer from each
  fix's burst (`gnss_time`, read with `gps_utc`). It queues the fixes `reference_position`
  picks for `settings_task` to store. When the frame loop sets `POWER_OFF`, once the panel is
  off, it queues the last fix if it is to be stored, has the module save its navigation
  data, waits up to 2 s for it to say it has, and sets `GNSS_PARKED`. After 8 failed reads in a
  row, or 10 s of reads with nothing in them, it resets the module through the I/O expander, at most once a minute, configures it again and
  sends it the RTC's time and the latest fix. It reports through `GNSS_HEALTH` whether it is resetting the module,
  how many resets have failed since it last answered, and when it last answered and gave a
  fix, which the frame loop passes to the stage for its events.
- `motion_task`, on `BUS_EXECUTOR`, owns the IMU and magnetometer, the compass calibration and
  the sensor fusion. It samples every 250 ms, or every 20 ms while the frame loop sets
  `COMPASS_ACTIVE` while the compass or the member face shows, and publishes a
  `MotionSnapshot` through `MOTION_STATE`. The frame loop steps for a sample only when the
  stage asks for it (`Stage::needs_motion`), and hands it any other with its next step.
- `touch_task`, on `BUS_EXECUTOR`, owns the touch controller. It reads it on each falling edge
  of the controller's INT, every 10 ms while a finger is down, or when the frame loop asks, and
  queues each read in `TOUCH_READS` without waiting for it to be taken. A newer contact replaces
  one the frame loop has not taken, a stale read never displaces a report, and a lift or cover
  is kept ahead of the next report. While the stage rests on the always-on face or dark, the
  frame loop asks through `TOUCH_WAKE_GESTURES` for the controller's gesture mode, in which it
  reports only the gestures it recognises; a double tap wakes the screen, and a reset takes the
  controller out of it again.
- `radio_task`, on `BUS_EXECUTOR`, owns the LoRa radio, its `DIO0` line and the RF switch. It
  runs the link test when a `lora-link-*` feature is on, and otherwise the mesh's node on the
  board's seams (`firmware/src/mesh.rs`), which takes the latest fix from `mesh::FIX`, set by `gnss_task`, the RTC's time from
  `mesh::RTC_TIME`, set by `sensor_task`, and GPS time from `GPS_TIME`. It is spawned only when
  the radio answered at boot; otherwise `mesh::offline`, in thread mode, keeps the name and can
  leave the group, and tells the screens there is no radio. Either publishes what the screens
  show of the mesh, which the frame loop takes on `mesh::VIEW_CHANGED`, and the frame loop
  passes the stage's requests on through `mesh::request`. The node publishes the messages
  into the PSRAM buffer `async_main` lends through `mesh::lend_messages`, and the frame loop
  copies them into the stage's own with `mesh::messages_since`; each copy holds a critical
  section for as long as the messages held take to copy, a millisecond or two with the store
  full.
- `sound_task`, on `BUS_EXECUTOR`, owns the ES8311 codec, the I2S output and the speaker's
  amplifier. It plays the stage's `Update::sound`, which the frame loop passes to
  `sound::play`; a newer sound ends the one playing. Each time it starts the clocks with
  silence, wakes the codec, switches the amplifier on, and undoes it all after. It keeps 128 ms
  of samples ahead, since a flash write stops core 0. The power-off waits for its sound
  (`sound::ended`). The self-test does not cover it: a codec that does not answer is logged and
  the device stays silent. It has not run on a board.
- `zone_task`, in thread mode, looks the zone up again whenever a fix moves about a kilometre
  in automatic mode, a zone at a time with a yield between, takes the settings panel's choice
  from `ZONE_CHOICE`, publishes the zone through `ZONE_STATE`, and queues a new zone for
  `settings_task`. It stays out of `BUS_EXECUTOR` because a yield there polls the task again at
  once, which would hold off the frame loop for the whole lookup.
- `settings_task`, in thread mode, owns the flash and saves the settings and the mesh's state
  queued through `saves`.
- `boot_key_task`, in thread mode, owns GPIO0 and passes the BOOT key's short and long presses
  to the frame loop through `BOOT_KEY_PRESSES`. The stage takes them as `Input::boot_key` and
  does nothing with them yet; `sound-demo` plays a sound for each short one.
- `second_core` on core 1 starts the panel's controller once the reset `async_main` pulsed has
  run out, and swaps away the buffer it starts with until the frame loop has drawn it. It waits
  for display TE with a timeout, flushes the handed-off regions
  through `drivers::Display`, sets the display level a frame carries before flushing it, and
  returns the other framebuffer. It moves the picture by the frame's pixel shift as it copies
  each row into its DMA buffers, repeating the framebuffer's edge past it, and flushes in full
  when a frame's shift differs from the last one sent; an unshifted full flush keeps the
  straight copy. A frame can also switch the panel out of sleep before it goes
  out, or into sleep after. The panel comes up dark. TE pulses when the panel's scan
  reaches `board::DISPLAY`'s `te_line`, so a flush runs behind the scan. A full flush
  takes about as long as the scan, so moving the line, or waiting for TE's level instead of its
  edge, brings back tearing.

A flash write stops the cache both cores run from, so core 1 must not touch flash while one
runs. Reads through `esp-storage` may not need it, but the settings store holds core 1 for them
too. `settings::with_display_core_held` asks core 1 to wait, and core 1's loop calls
`settings::hold_display_core_if_asked` before each frame, which spins in IRAM with its
interrupts masked until core 0 is done. The request is answered only at core 1's next frame, so
it must never come from the frame loop, which would then stop handing frames over. Anything else
that touches flash at run time goes through the same pair. Loading at boot happens before core 1
starts.

The I2C bus is an `embassy_sync` `Mutex<CriticalSectionRawMutex, _>`, shared through
`I2cDevice` clones. Nothing in thread mode may use it. The mutex keeps one waiter's waker, and
registering a second wakes the first, so two waiters on `BUS_EXECUTOR` wake each other in turn
at interrupt level. A thread-mode holder then never runs
to release the bus, and core 0 stops; it did, within seconds, with only the GNSS and radio tasks
there. The bus went async on core 0, which binds its interrupt there. A transaction holds the
bus for its length, and a 512-byte GNSS read takes about 12 ms at 400 kHz. The lock has no
priority; the owner chose a plain mutex over a bus-owning task, and a priority-aware mutex is the
route if the radio needs one. The bus has esp-hal's software timeout, per byte. A device can end
a read early, and without a deadline esp-hal then yields for ever waiting for commands that never
run; a yield on `BUS_EXECUTOR` runs again at once, so core 0 stops. The touch controller did, in
its normal and low-power scan modes.

Every lock esp-hal and esp-rtos take raises the interrupt level to 5, so `BUS_EXECUTOR` never runs
inside one. esp-hal saves the FPU registers across interrupts (`float-save-restore`), so the bus
tasks may use floats. esp-hal's async drivers are not `Send`, since each binds its interrupt to
the core that made it, so `bring_up` makes them on `BUS_EXECUTOR` and spawns the bus tasks with
its own spawner, which `start_bring_up` gives it.

The two cores exchange two PSRAM framebuffers through `util::Swap`, which is lock-free and carries
`unsafe impl Send/Sync`. A started `SwapThreadFuture` must be allowed to complete; dropping it
poisons the thread and a later `get()` panics.

## Crashes

A crash restarts the board (owner, 2026-12-25). `firmware/src/recovery.rs` has the board's side and
`firmware/src/crash.rs` the rest. None of it has run on a board.

- A panic, which an exception and a stack overflow the guard catches also end in, writes its record,
  logs as esp-backtrace did, and resets the chip. The record is in the RTC's fast memory, which
  every reset leaves but a loss of power, and is written first, since logging can hang or panic. It
  holds the core, the uptime, the RTC's time, the build, up to 16 return addresses and 448 bytes of
  the message.
- The RTC's watchdog resets the chip when it has not been fed for 15 s, or 30 s until the first
  time. `recovery::heard` feeds it once each of three has reported since the last: the frame loop
  before it hands a frame over, core 1 at each frame, and `sensor_task` at each pass, which needs
  `BUS_EXECUTOR` and the I2C bus. All three report about four times a second or more, whatever the
  screen does. A `RadioOperation` that lasts over 10 s stops the feeding too, so that a radio
  waiting for ever does not leave the device looking well and out of the mesh. The record of a hang
  has when each was last heard from, and the one that stopped first is where to look.
- It does not see a task that waits for ever while those run on, such as the GNSS, motion or touch
  task, or the node waiting for something other than its radio. A new long-running loop in one of
  the three must keep reporting.
- probe-rs switches the watchdog off as it connects, and it stays off until the next start. So a
  board halted for a debugger, or driven by the `tools/*-inject.py` scripts, does not restart from a
  hang, though it still does from a panic.
- It takes 184 bytes of core 0's stack and 7.6 KB of the image.
- Its stage resets the core and not the system: the system reset takes the RTC, and the record with
  it.
- The next start takes the record, before the display core runs, and stores it under `crash` with a
  count of every crash. Only the last is kept, and clearing the settings leaves it. `report_task`
  logs it 5 s into every start as `[CRASH]`, so opening a board's serial port is enough to read it.
  Its addresses belong to the build it names, the first four bytes of the ELF's SHA-256.
- The start after a crash also tells the user, as an event (`Stage::restarted_from`,
  `DECISIONS.md` 49). `Record::stopped` works out what a hang names there.
- The first three crashes in a row restart at once. The fourth waits 10 s before starting, the
  fifth 60 s, and each after that 300 s, with the panel dark. A run of 5 minutes ends the row, and
  so does a reset by the power, the button or USB.

## Rendering

- Damage is `chrome::Dirty`, spans of columns per pair of rows at the panel's 2 × 2 write grain
  (`RowSpans`). `Stage::changed` holds what a step changed: on a settled screen,
  the items of its list that differ from the last step's, where they were and where they are;
  while a slab crosses, those and the columns it moved over; elsewhere, the whole panel. A face's
  list, and the settings panel's, is kept until something it is built from changes: a reading a
  view takes must be in its hash (`Stage::built_from`), which debug builds check by building the
  list again.
- Each framebuffer repaints the previous step's damage and its own, since it last held the frame
  before that, drawing through `chrome::Clip`. The flush sends only the step's own damage, since
  the panel already shows the step before. A buffer not yet drawn is drawn in full. The spans are
  a couple of kilobytes each, so they live on the heap rather than pass through the frame loop's
  stack.
- `Clip` makes every draw land only on damaged pixels. `CoverageTarget::visible` lets a drawing
  skip work outside them, which is what makes a partial redraw cheap: glyphs, ticks and whole
  text lines outside the damage are never rasterized. It is a hint, so a drawing must still clip.
  Laying text out is not free either, since the font and zone tables sit in flash behind the
  data cache the framebuffers keep evicting. So a list keeps each item's box from the step that
  brought it, and an item is laid out again only where the damage meets that box. `ClockView` works
  out the local time once per reading for the same reason.
- Every draw target the screens use is a `chrome::CoverageTarget`, which takes antialiased
  coverage a row at a time and blends it with what is underneath. `chrome::Window` shifts and
  clips once per row, and stands in for embedded-graphics' `translated` and `clipped`, which go
  per pixel. `chrome::OnBackground` names a known background so edges skip the read-back. Nothing
  checks that promise.
- `chrome::Knockout` paints text over a solid background across a run of rows, writing each
  pixel once instead of filling and then blending; the fault screen's band and strip use it.
  It paints each row as it arrives and blends only where a glyph reaches back over pixels
  already painted, so it holds no coverage. `chrome::Recording` keeps coverage drawn into it as
  runs, to blend later in any colour; the identity's title is one, a part a glyph.
  `FontdueRenderer::draw_outline_on_baseline` draws text's outline from its coverage grown by
  a radius; no screen uses it yet.
- `screens::clear_around` clears the round panel's visible circle and the 3 px past it that the
  pixel shift can bring on, in runs of rows that may reach `CLEAR_SLACK` columns further so
  that each run is one fill; below `Clip`, one fill a row
  made most of a partial redraw's calls. The rest of the square's corners are never cleared
  or seen. The clear also leaves the largest box the list paints solid (`List::painted`), such as
  the compass's slab or the clock's band.
  `a_frame_replaces_everything_under_it` draws over an old frame to catch a hole left unpainted.

The display path is split across:

- [`crates/co5300/`](crates/co5300/src/lib.rs), which starts the controller and sends its
  commands: address windows, brightness, sleep and TE.
- [`firmware/src/drivers/qspi_bus.rs`](firmware/src/drivers/qspi_bus.rs), its `Bus` on
  esp-hal's SPI DMA, which streams pixels through two DMA buffers, filling one while the other
  goes out.
- [`crates/octowhere-renderer/src/framebuffer.rs`](crates/octowhere-renderer/src/framebuffer.rs), which
  stores draw-target pixels. The firmware allocates it in PSRAM.
- [`firmware/src/drivers/framebuffer.rs`](firmware/src/drivers/framebuffer.rs), whose `Flush` trait streams the
  framebuffer to the panel and aligns partial flushes to the controller's pixel granularity.

`chrome::Color` selects the framebuffer and panel colour format. Keep the format consistent through
the QSPI, display, framebuffer, and UI layers.

## Radio

The SX1272 sits on its own SPI bus with `NSS` on GPIO18 and `DIO0` on GPIO44. It is configured in
`async_main` as `Sx127xLoraConfig::for_variant::<Sx1272>()` with `auto_optimize` and `use_crc` on,
which leaves the driver defaults in place: 868 MHz, SF7, 125 kHz, CR 4/5, explicit header, 8-symbol
preamble, sync word `0x12`. The mesh then tunes it to band O's 869.48 MHz and +17 dBm on
`PA_BOOST`; the link test keeps 868 MHz and the reset power, +14 dBm on `RFO`.
The mesh also turns the receiver's LNA boost on, with the gain left to the AGC; the link test
receives without it. The driver is built with its `half_duplex` feature, which gives a packet the radio's whole
256-byte FIFO. Without it the FIFO is split between transmit and receive and the driver refuses
any packet over 128 bytes, in either direction; a pairing's group transfer met it first.

The antenna path is the part that catches people. A transmit and a receive select different RF
switch positions, and both are TCA9554 outputs rather than radio pins, so `LoraPath::transmit` and
`LoraPath::receive` each perform an I2C write before the radio call. Skipping one does not fail
loudly; it transmits or listens through the wrong path. That also couples the radio to the shared
I2C bus, so any timing the protocol depends on includes an I2C transaction and waiting for the bus.

`radio_task` runs the mesh, `octowhere-node`'s node on `crates/octowhere-mesh` with the
board's seams in `firmware/src/mesh.rs`. It contends for the channel (owner, 2026-10-05; the
protocol's "Medium access"): the radio receives throughout, and a packet goes after a random
backoff once the modem's status shows no packet under way, at once for a record or message, 20 s
after the last for news of positions, and at the floor otherwise. The radio holds the I2C
bus from that check until its transmission has started, since the switch to transmit is a
write on it (`LoraPath::lock`, whose `HeldPath` the radio's own switches cannot run beside). The modem's RX on-going bit holds throughout continuous
receive, so the check reads only a preamble detected, the modem synchronised or a header read.
Two boards ran it in `docs/logs/lora/contention-2026-10-05/`. The slots it replaced
are on the `tdma` branch. Its packets carry neighbours, a digest of the member table, the member
and gone records asked for or changed, a digest of the messages held, a summary of them when
a neighbour's differs, messages, and positions, with a timebase taken from other nodes without
a fix, under the group key pairing gave the node. Member, gone and key records carry their
device's Ed25519 signature, which a node checks before taking them (the protocol's
"Signatures"); a check takes about 32 ms on the board, and a signature about 35. A node in no group sends nothing and keeps the
radio asleep. Without a fix a node has no position of its own. Commands reach the mesh through
`COMMANDS` in `firmware/src/mesh/device.rs`: start a pairing to add or join, choose a device found, answer the code, cancel,
leave the group, rename, send text, privately only while the id still holds the device the
conversation names, remove a member while its id still holds the device named, and decline a
removal, named by its new key. A device that leaves
sends its gone record in two packets, 10 s apart, before it forgets the key; a pairing started
meanwhile waits for the first. Every node
holds every message for 24 hours in a store in PSRAM, lost at a restart, and the summaries
bring back what a neighbour lacks. A removal sends the new key to each remaining member, and
the group switches to it at the round the key names; a node keeps the old key for any member
not yet heard on the new one, and sends that member its key message under the old key when it
hears it there. Messages and removals have their screens (`context/SCREEN-DESIGN-BRIEF.md`,
"Messages as built" and "Removal as built"; two boards in `docs/logs/lora/messages-2026-10-04/`
and `docs/logs/lora/removal-2026-10-04/`). A pairing takes the radio to band P, 869.85 MHz, at +2 dBm until it
ends; the protocol's "The exchange as built" has the frames and their order, and
`docs/logs/lora/pairing-2026-10-02/` the first pairings between the two boards. The group
screens send the commands, and `pair-inject` lets `tools/pair-inject.py` send them over the USB
JTAG too; `docs/logs/lora/pairing-screens-2026-10-02/` has a pairing through the screens. The
mesh asks `settings_task` to store the group through `saves`, and waits for the write's
result where a pairing's commit depends on it. Keys and nonces come from the hardware's
true random source, which `async_main` enables with the ADC's noise and leaves on. A board whose `DIO0` rises with no flag raised has its
flags polled instead, 1 ms apart; one board did until a joint was reworked
(`docs/hardware-notes.md`).

The `lora-link-tx` and `lora-link-rx` features build the older link test in `radio_task` instead,
sending eight bytes of `OWLK` plus a big-endian sequence number every 250 ms. Transmit waits on `DIO0`'s edge. Receive stays in continuous receive and waits
on `DIO0`'s level, which holds until `RxDone` is cleared. A two-board round trip is recorded in
`docs/logs/lora/round-trip-2026-09-22.log`, with RSSI around -100 dBm: it sent on `RFO`, which
the antenna is not on. The receiver logged every
other sequence number there. Both ends then ran inside the 250 ms sensor loop, and the receiver
listened only in part of it. Since the move the transmit end has run alone, and the two-board
test has not been rerun.

The protocol is designed and written down in
[`context/LORA-PROTOCOL.md`](context/LORA-PROTOCOL.md). Read that before touching the radio. It
settles medium access, packet layout, freshness, crypto and pairing. Its "Firmware structure"
section says what the firmware changed for it.

The driver has more than the link test uses: channel activity detection, RSSI and SNR per packet,
frequency error, and a hardware random source. Low-power listening, with channel activity
detection and long preambles, is the route if continuous receive draws too much
([`context/POWER-INVESTIGATION.md`](context/POWER-INVESTIGATION.md)).

Radio hardware findings, including the RF switch requirement, the pin correction and the SX1272
errata workaround, are in [`docs/hardware-notes.md`](docs/hardware-notes.md).

## Memory

- The internal heap is 192 KiB, from two `esp_alloc::heap_allocator!` calls in `start`: 64 KiB
  in the RAM the second-stage bootloader frees after boot (`#[esp_hal::ram(reclaimed)]`), and
  128 KiB as a static in `.bss`. Core 0's stack is whatever DRAM `.data` and `.bss` leave,
  119,556 bytes at `7f1fc4c`, 87,788 with the sound, which took 5,768, and 80,580 with the motion, help
  and crash recovery (`9ec5130`), and 97,668 since the start-up left the tasks' polls (below);
  `_stack_end_cpu0` and `_stack_start_cpu0` in the ELF give it
  exactly. The tasks' futures are statics, so the stack shrinks as they grow. It was about
  19 KiB with the whole heap in `.bss`, and the clock face overflowed it. The mesh's work took
  it to about 60 KB, and the radio task overflowed it from under a group screen. Tasks on
  `BUS_EXECUTOR` run on the stack thread mode left, so their depth adds to the frame loop's.
  With step 6 of the mesh (2026-10-03) the radio task's poll takes an 18,768-byte frame,
  `Mesh::run` 9,488 and `Mesh::pair` 11,008, about 45 KB on its deepest path, against about
  30 KB before. Painted at boot, the stack's deepest use was 45,336 bytes of 111,212 after the
  start-up, 66,544 on the device adding in a pairing with its group screens drawn and
  messages sent, and 72,076 on the device joining, 65% (`bench/stack-watermark`). Signed
  records then doubled a group's size, to about 5 KB, and every frame that held or moved one
  grew with it, until a pairing overflowed the stack into the tasks' state. A group's records
  and a pairing's welcome now live on the heap: the radio task's poll takes 11,808 bytes,
  `Mesh::pair` 6,448 and `Mesh::run` 2,608, and the largest frames left are leaves,
  `Group::restore` 6,000, Ed25519's `verify` 5,392 and `Group::clone` 5,136. Painted again at
  `6c0639f` (2026-10-05), the deepest use was 42,892 bytes of 105,068 after the start-up and
  52,472 through a pairing with the group screens drawn, a message each way and a removal, on
  both boards. With the member face, messages
  and removals (2026-10-04) the radio task's poll takes 14,576 bytes and `Stage::advance`
  3,200, and core 0's stack is 107,068 bytes; after that day's security fixes (`75eef9d`) the
  radio task's poll takes 15,824, and after the mesh clean-up (`45c1bda`) 16,384, with
  `async_main`'s 15,840; keeping key messages in flash (`0d2c723`) took them to 14,864 and
  16,096, and contention (`9d0f999`) the radio task's to 14,912, and pacing the repairs
  (`e640912`) to 15,328, and hearing relays as acknowledgements (`6cc9087`) to 15,376. The clean-up took a pairing's copy of the group off its receive path,
  so `Pairing::start_transfer` went from 5,344 to 320.
  A value made in a poll and moved on takes room in that poll's frame and in the task's static
  for as long as the task runs. So the firmware's `start` and the node's `Mesh::started` hold
  what only the start-up needs, in frames of their own (18,848 and 11,024 bytes) that are gone
  before the rest goes deep. That took `async_main`'s poll from 17,360 to 2,176 and the radio
  task's from 15,600 to 6,016, and 24 KB off the statics. By the calls in the ELF at `2d4c90e`, the
  frame loop goes 22,960 bytes deep and the radio task 28,432 on top of it, about 51 KB of 97,668
  with nothing for interrupts or calls through pointers. Not yet measured on a board.
  This lists the largest frames, from the
  root:

  ```text
  OBJDUMP=$(ls ~/.rustup/toolchains/esp/xtensa-esp-elf/*/xtensa-esp-elf/bin/xtensa-esp-elf-objdump | head -1)
  $OBJDUMP -d --no-show-raw-insn -C firmware/target/xtensa-esp32s3-none-elf/release/octowhere \
    | awk '/^[0-9a-f]+ <.*>:$/ {name=$0; getline; if ($0 ~ /entry/) {split($0, a, ","); sz=a[2]; gsub(/ /, "", sz); print sz "\t" name}}' \
    | awk -F'\t' '{v=$1; if (v ~ /^0x/) v=strtonum(v); print v "\t" $2}' | sort -rn | head -12
  ```

  Each function's frame is the `entry a1, N` that opens it in `xtensa-esp-elf-objdump -d`, in
  hex once it is large. The dump names code with no symbol of its own after the symbol before
  it, so a large frame can carry an unlikely name.
  The mesh's view and the group screens' list are each kilobytes, so they are filled where they
  live on the heap rather than built on the stack. An overflow is caught by esp-hal's stack
  guard as a panic, or corrupts memory silently. The heap peaked at about 50 KB over the clock
  and the compass (`bench/clock-draw`); 18 KB is in use after boot. `context/BACKLOG.md` has
  the plan for laying SRAM out deliberately.
- PSRAM is registered in the separate `PSRAM_HEAP` static. Framebuffers must be allocated with
  `FB::alloc(&PSRAM_HEAP)` rather than the global allocator. The mesh's message store, about
  49 KB, and the key messages it keeps for catch-up, about 25 KB, are made in place there by
  the node's `zeroed_in`, in the allocator the firmware hands it, from types whose all-zero
  value is valid (`Zeroable`). So are the three copies of what the screens show of the
  messages, 53,256 bytes each: the node's, the one it publishes into, and the stage's.
  Never add PSRAM to the global allocator, even as a fallback after the internal regions: a value
  holding an atomic could land there, and atomics in PSRAM break (owner).
- The reclaimed region stays at 64 KiB. The 8,192 bytes from `0x3FCEB710`, just past it, are the
  ROM's stack for core 1 until that core has started (esp-hal 1.3.0 leaves them out), and by the
  types' sizes the heap can hold about 67 KB by then, with 31 members and every key message kept.
- esp-alloc serves the internal heap's two regions first fit, the 64 KiB one first, and grows a
  block by allocating the new one and copying, so a large request needs that much contiguous
  room in one region. The start-up's identity held two 45,828-byte buffers for its title, and
  with them a raster that still had to grow left no room on 2026-10-03, which panicked both
  boards at boot. fontdue's glyph raster is now made at its largest right after the heap comes up
  (`chrome::raster_buffer`, `Stage::use_raster`) and never grows, and the title is a
  `chrome::Recording` of 36,660 bytes, reserved whole (`TITLE_BYTES` in `ui/identity.rs`).
  The compass dial's ticks borrow the same raster (`FontdueRenderer::with_raster`). Measured on
  the host by `bench/ui-allocations`, the start-up holds at most 61,194 bytes above the raster
  and a fault screen under 1 KB, and the faces and the settings panel's pages make no requests
  as they step and draw. What shows holds a list of about 12 KB, two while two screens show at
  once, and what lies over it another; a replayed start-up frees the first two.
- The current RGB565 configuration uses 466 × 466 × 2 = 434,312 bytes per framebuffer, with two
  framebuffers.
- Core 1 uses the 8 KiB `CORE1_STACK` static.
- Settings are an ekv database in the `storage` partition, 1 MiB at `0xF00000`, 256 pages of
  4 KiB. The firmware formats it when it finds no database. `espflash erase-region 0xF00000
  0x100000` clears it. The 24 KiB `nvs` partition at `0x9000` held settings before and is unused.

Check the allocators in [`firmware/src/main.rs`](firmware/src/main.rs), the framebuffers in
[`firmware/src/display.rs`](firmware/src/display.rs) and
[`crates/octowhere-ui/src/chrome.rs`](crates/octowhere-ui/src/chrome.rs) when changing memory
placement.

## Cargo features

All default off. None belongs in normal firmware behavior.

- `damage-debug`, `timing-log` visualize or log dirty regions and frame timings.
- `gnss-raw-log` dumps raw NMEA; `gnss-full-power` skips the low-power GNSS configuration.
- `sound-demo` plays the next of the device's sounds at each short press of the BOOT key, and logs
  its name, for judging them on the board's speaker.
- `crash-test` crashes or hangs the board on purpose ("Crashes"). Each short press of the BOOT key
  picks the next test and logs its name, and a long press runs it once the key is let go.
- `light-sleep` has the chip light-sleep whenever no task is ready while the screen rests, dark or
  on the always-on face, through esp-rtos's idle hook. It has not run on a board;
  `context/POWER-INVESTIGATION.md` has what may break. A driver that waits on a transfer esp-hal
  takes no wake lock for must hold a `rest::Awake`: the panel's flushes, the radio's SPI and the
  sound do. The USB log drops while the chip sleeps.
- `rest-clock` runs the CPU at 80 MHz in place of 240 while the screen rests, through esp-hal's
  experimental clock calls. The PLL and the peripherals' clocks stay as they are. It has not run on
  a board.
- `rtc-inject` lets `tools/rtc-inject.py` set the RTC over the USB JTAG with probe-rs, either as
  though GNSS set it or as the RTC's own unconfirmed time, without a reset. After one, GNSS no
  longer sets the clock until the firmware restarts.
- `pair-inject` lets `tools/pair-inject.py` give the mesh its commands over the USB JTAG,
  beside the screens: add, join, choose, accept, decline, mismatch, cancel, leave, rename,
  send, remove and keep. Its `deaf` makes a pairing or the mesh drop what it hears for
  a while, to lose a frame or a switch on purpose, and its `phantom` enrols a member no device
  stands behind, so that two boards can try a removal with a member left to tell.
- `fix-inject` lets `tools/fix-inject.py` stand a position in for a GNSS fix over the USB JTAG,
  stamped with the RTC's time, for the screens alone or for the mesh too. The mesh then takes
  GPS time from the RTC, so only one board of a group may be given it; the others take their
  timebase from it.
- `touch-inject` lets `tools/touch-inject.py` tap, swipe and cover the screen and press the
  power key over the USB JTAG, and read the framebuffer drawn last back to a PNG, for driving
  the screens on a board nobody holds. A read takes about 11 s and interrupts the board.
- `lora-link-tx` and `lora-link-rx` build the two ends of a link test. They are mutually exclusive
  and `main.rs` refuses both with a `compile_error!`.
- `fontdue-target-bench` diverts `async_main` into the on-target font benchmark, which never
  returns. `fontdue-target-bench-gcc` implies it and only tags the results with a different
  baseline label. Keep benchmark-only paths out of the normal frame loop.

## Fonts and layout

The active UI uses the compile-time fontdue renderer in
[`crates/octowhere-ui/src/chrome.rs`](crates/octowhere-ui/src/chrome.rs), with the font data under
`assets/`. Martian Mono ExtraBold (`MONO_HEAVY`) sets the large readings, the clock's label, the
compass caption, the settings' row names and selected values, and members' names, in capitals, on
the member face and in messages. Martian Mono Regular (`MONO`) sets the identity's subtitle, and
names, addresses and the keyboards, so that a name keeps its case. Martian Mono Bold (`MONO_BOLD`)
sets values and statuses. Hanken Grotesk Light (`SANS`) sets the clock's band lines, the offset
picker's lower neighbour, the always-on face's battery value, the group screens' explanations and
messages' bodies. Saira Expanded SemiBold (`DISPLAY`) sets the screens' titles. Maratype sets the
identity's title and nothing else: the owner rejected it on every other screen.
`ui/text.rs` has the helpers that place text by its ink. fontdue kerns the two that have kerning,
Hanken Grotesk and Saira, so there `advance` of a line's start is not where the next character goes:
take it from `pens`.

The repository is public, so a font goes in `assets/` only if its licence allows that. The fonts in
`assets/fonts` are under the SIL Open Font License, each family's beside it, and `tools/fonts.py`
cuts them from the families' variable fonts. It enlarges Martian Mono's em, so that its capitals
and pen step match the face the screens were laid out in: take a new weight from the script, not
from the family's own files. The owner cleared Maratype for the repository (2026-09-29).

Every font is built from its full font file, and the macro's `chars:` list picks the glyphs it
keeps (owner). Do not add a pre-subset file under `assets/`; widen `chars:` for a new
character instead. A character outside the list draws as the font's missing glyph.

## Design language

The firmware has three faces, the clock, the compass and the members, with the settings panel
and the Events drawer over them, and all
follow the approved design in `context/design/`, listed above. Change how any of them looks or
moves only against it or a new design round. A new screen starts
from a design round rather than from a sketch in code.

[`context/design/docs/marathon-ui-design-language.md`](context/design/docs/marathon-ui-design-language.md)
is the doctrine the screens were designed from, and
[`context/design/docs/OCTOWHERE-COLOR-ROLES.md`](context/design/docs/OCTOWHERE-COLOR-ROLES.md)
says what each colour means here. The doctrine is project-agnostic and was carried in from an
earlier product, so it describes the visual language and the working method, not this board's
screens. Read it before changing how anything looks. These rules constrain the code directly:

- Colour tokens are a single source of truth. They live in
  [`crates/octowhere-ui/src/chrome.rs`](crates/octowhere-ui/src/chrome.rs) as
  `LIME`, `RED`, `ORANGE`, `PURPLE`, `BLUE`, `VIOLET`, `GRAY`, `WHITE`, `BLACK`. Every one is a value from the
  reference board except `BLACK`, which stays pure for panel contrast, and the 2026-10-04
  hand-off's structural `TRACK`, `DISABLED`, `GRID_LINE` and `GRID_MARK`. Define a new colour there,
  not at the call site, and take its value from
  [`context/palette-reference.md`](context/palette-reference.md) rather than inventing one.
- `RED` means a fault. Do not spend it on a data series, an idle state or a prompt.
- A screen must not imply data, capability or state the system does not have. No invented sensor
  readings, no status word without a condition behind it, no control with no implementation path.
  Synthetic values are for visual exploration and must be recognisable as synthetic.
- Saturated fills carry black knockout text and black symbols. That pairing is the look, so a
  bright slab with white text on it is a departure rather than a variation.
- Motion is hard cuts on a 33 ms grid, in flat colour: no fades, blurs or bounces. Compute a picture
  from its step, never from the last one, and damage what it covered before as well as what it
  covers now. A fault never waits for a sequence, and a new contact ends one.
- Symbols are built from primitives on integer geometry, not drawn as bitmaps. A new icon is
  rectangles and lines in code, which keeps it scalable and keeps the framebuffer free of assets.
- A screen that suggests a new capability is a proposal about behaviour, not a visual change. Add
  the capability first, or leave the control out.

`crates/octowhere-ui/src/ui/screens.rs` holds the ring of screens and draws a frame of them.
Each face is a list built in its own module, `clock_screen.rs`, `compass_screen.rs` and
`members.rs`.

## Dependencies and conventions

`firmware/Cargo.toml` owns the firmware's dependency versions, features, and git patches. Each
local crate owns its own, and the host side shares the root's lockfile.

Three forks are load-bearing. `fontdue` and `fontdue-macros` are forked for the
`fontdue_font_from_file!` compile-time font macro, `FontRepr`, and the `raster` module, none of
which exist upstream. They are git dependencies of `crates/octowhere-renderer` and
`crates/octowhere-ui`, whose manifests must pin the same revision, or the fonts do not compile, and
the firmware reaches them as `octowhere::fontdue`. `tca9554` is forked to replace the
atomic register masks with a mutex-guarded cache and a `RawMutex` type parameter, and is a patch
in the firmware's manifest. Dropping either will not compile. `ekv` is forked so that losing power
during a save cannot leave a database that does not mount, which the firmware would format. Upstream
compiles in its place, and brings that back.

`octowhere-ui`, `octowhere-renderer`, `octowhere-tz`, `octowhere-motion`, `octowhere-trig`,
`octowhere-mesh`, `octowhere-node`, `octowhere-peripherals`, `co5300`,
`lc76g`, `sx127x-lora` and `sx127x-common` are local path crates. `octowhere-tz` lives in
`crates/tz`, and the firmware reaches it as `octowhere::tz`.
`crates/sx127x-lora` publishes the package name `sx127xlora`, so the manifest key and the directory
differ. Check [`firmware/Cargo.toml`](firmware/Cargo.toml) before relying on a fork-only API or changing a dependency.

The ESP32-S3's FPU is single precision, so `f64` arithmetic is emulated in software. Code
that runs on the board uses `f32` and libm's `f` functions, even where it ports a design
script written in doubles; a test against the script's output checks the result instead
(owner). The compass calibration fit in `octowhere-motion` keeps `f64` on purpose and says
why. libm's `sinf`, `cosf`, `sincosf`, `tanf`, `asinf` and `hypotf` compute in `f64` inside, and
its `sqrtf` in integers, so `clippy.toml` refuses them; use `octowhere_trig`.

`firmware/src/lib.rs` deliberately carries `#![expect(unused)]` while the firmware is being built. `PERF:` comments
mark measured or suspected hot spots and open questions; they are context, not a task list.

## Writing conventions

Commit messages are short. Subject is one line, `scope: what changed`, imperative, lowercase after
the prefix, no trailing period. Add a body only when the subject does not say enough, and use it to
say what was wrong, never to restate the diff or list the touched symbols. Read the last few commits
that touched the same area before writing one. Keep the bench out of the history: no board or part
names, no instrument names, no measured figures from a run, no "tested on", no wiring. That belongs
in `docs/` or the working notes. No AI attribution or co-author trailers.

A comment earns its place by saying what the code cannot. Do not restate the adjacent line, the
signature, or the log string. Do not explain why a value is cloned or a lifetime is arranged a
certain way when the compiler rejects every alternative; comment the invariants a reader could
break silently instead, like the ordering the types do not enforce or the call a caller owes
afterwards. Keep it short and plain, with no second sentence rephrasing the first.

Reserve undefined-behaviour vocabulary for undefined behaviour. A sensor reading taken before the
reference settled is unreliable, stale or not yet settled, not "undefined", "invalid" or "garbage".
To a Rust reader "undefined" means memory unsafety. UB vocabulary belongs in `# Safety` sections.

Dependency versions are looked up, not recalled. Use `cargo add` so the current version is resolved
for you, and `cargo info <crate>` to see one first. Choosing an older version is allowed and costs a
written reason: an MSRV, a pin, a transitive requirement, a yanked release, a known regression. Say
which. Silence reads as a claim that the version is current.
