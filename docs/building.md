# Building

- [Two workspaces](#two-workspaces)
- [The simulators](#the-simulators)
- [The firmware](#the-firmware)
- [Testing](#testing)
- [Debugging on a board](#debugging-on-a-board)
- [Contributing](#contributing)

## Two workspaces

| Start cargo in | Builds | Toolchain |
| --- | --- | --- |
| The root | Every library, the simulators and the tests, for your PC | The nightly pinned in [`rust-toolchain.toml`](../rust-toolchain.toml), which rustup installs by itself |
| `firmware/` | The firmware, for the ESP32-S3 | `esp`, Espressif's Rust, which you install once |

## The simulators

**On the desktop.** The mouse is the finger, and keys set the sensors.

```sh
cargo run --release -p ui-sim                # one device
cargo run --release -p ui-sim -- --boards 3  # up to six, on a simulated radio
```

With several devices, a grid beside them sets who hears whom, and the air can run at up to 120
times real time. The keys are listed at the top of [`main.rs`](../tools/ui-sim/src/main.rs).

It also records scenes, the same way every run. MP4 needs `ffmpeg`.

```sh
cargo run --release -p ui-sim -- --scenes                    # list them
cargo run --release -p ui-sim -- --record tour tour.mp4      # a captioned tour of every screen
cargo run --release -p ui-sim -- --record messages out.gif
```

**In a browser.** The published page is <https://cordlesscoder.github.io/octowhere/>. To build it:

```sh
tools/ui-web/build.sh
python3 -m http.server -d tools/ui-web/dist   # then open http://localhost:8000
node tools/ui-web/check.mjs                   # plays every scene, and fails if one gets stuck
```

A link can start one of its scenes, as
[`#pair`](https://cordlesscoder.github.io/octowhere/#pair) does. The others are `#tour`, `#relay`,
`#help`, `#walk`, `#faults` and `#motion`, from
[`scenes.js`](../tools/ui-web/www/scenes.js).

**As pictures.** This writes every screen in every state to PNG files:

```sh
cargo run -p octowhere-ui --example render -- out/
```

## The firmware

Install Espressif's toolchain and the flashing tool:

```sh
cargo install espup espflash --locked
espup install --targets esp32s3 --toolchain-version 1.98.1.0
. ~/export-esp.sh    # in each new shell
```

The version matters. 1.100.0.0 failed to link the firmware when we tried it.

Then connect the board by USB, and from `firmware/`:

```sh
cargo build --release
cargo run --release     # builds, flashes and shows the log
```

Every release build prints one `linker_messages` warning about a segment with RWX permissions. It
is expected.

**All the devices in a group must run compatible firmware.** A device ignores packets of another
protocol version, and the version in this tree is 3.

## Testing

The tests run under [cargo-nextest](https://nexte.st) (`cargo install cargo-nextest --locked`).
From the root:

```sh
cargo fmt --all --check
cargo nextest run --workspace --locked
cargo test --workspace --doc --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

From `firmware/`:

```sh
cargo fmt --check
cargo clippy --release -- -D warnings
```

Some features need runs of their own. [`AGENTS.md`](../AGENTS.md#build-and-test) has the complete
list, and [`checks.yml`](../.github/workflows/checks.yml) runs it.

To watch a simulated scenario, print each node's log as it runs:

```sh
OCTOWHERE_SIM_LOG=1 cargo nextest run -p octowhere-sim --no-capture a_device_joins_through_pairing
```

## Debugging on a board

The firmware logs through [defmt](https://defmt.ferrous-systems.com), so reading the log needs the
ELF file it was built from. `cargo run` handles that. For the more frequent messages, build with
`DEFMT_LOG=debug`.

These features are all off by default. Some let a script act on a running board over USB, through
[probe-rs](https://probe.rs):

| Feature | For |
| --- | --- |
| `touch-inject` | Tapping and swiping, and reading the screen back, with `tools/touch-inject.py` |
| `pair-inject` | Giving the mesh commands, or making it deaf for a while, with `tools/pair-inject.py` |
| `fix-inject`, `rtc-inject` | Standing in for a GNSS fix or a set clock, indoors |
| `lora-link-tx`, `lora-link-rx` | The two ends of a plain radio link test |
| `timing-log`, `damage-debug` | Timing frames, and showing what each one redraws |
| `sound-demo` | Hearing the sounds: each short press of the BOOT key plays the next |
| `gnss-raw-log`, `gnss-full-power` | Looking into satellite reception |
| `light-sleep` | Sleeping between tasks while the screen rests, to measure what it saves |
| `rest-clock` | Slowing the CPU while the screen rests, likewise |
| `crash-test` | Crashing or hanging it, to see it restart: short presses of the BOOT key pick, a long one runs |

A board that crashed restarts by itself, and logs its last crash as `[CRASH]` five seconds into every
start. The addresses in it make sense only with the ELF of the build it names, which is the start of
that file's `sha256sum`.

Read [the working notes](../context/WORKING-NOTES.md) before using a board for the first time. They
hold the traps, such as an `espflash` option that leaves the board stuck in download mode.

## Contributing

- Run the checks above. They fail on any warning.
- Keep the libraries free of the board. If one needs something from it, add to a trait.
- Commit messages are one line, `scope: what changed`, with a body only to say what was wrong.
- A measurement goes in `docs/logs/` with a README that says how to repeat it, and its code on a
  `bench/` branch.
- Read [the protocol's design](../context/LORA-PROTOCOL.md) before changing the mesh, and [the
  design decisions](../context/design/DECISIONS.md) before changing how a screen looks.

[`AGENTS.md`](../AGENTS.md) has the rest of the conventions.
