# octowhere

Octowhere is a handheld device that shows a group of friends where everyone is, without phones, a
network or a server. Each member carries one. The devices share positions and messages directly
over an encrypted LoRa radio mesh, and pass on what they hear for members out of each other's
reach.

![Five of the device's screens: the clock, the compass, the members around you, a conversation and the start-up](docs/images/screens.png)

This repository holds the whole of the software: the ESP32-S3 firmware, written in `no_std` Rust,
the mesh protocol and its cryptography, the user interface and its renderer, the drivers, and the
simulators it is developed on.

**[Try it in your browser](https://cordlesscoder.github.io/octowhere/).** The simulator runs the
device's own drawing and mesh code, compiled to WebAssembly. It can show you around:
[take the tour](https://cordlesscoder.github.io/octowhere/#tour),
[pair two devices](https://cordlesscoder.github.io/octowhere/#pair),
[send a message past its sender's range](https://cordlesscoder.github.io/octowhere/#relay) or
[call for help](https://cordlesscoder.github.io/octowhere/#help). Every reading in it is synthetic.

## What it does

- **Finds your group.** Members appear around a ring at their true bearing, with their distance and
  the age of their position. An old position is never drawn as a current one.
- **Works out of range.** Every device broadcasts what it knows, not only its own position, so a
  position reaches members its owner's radio cannot.
- **Carries messages** to the whole group or privately to one member. Every device keeps a message
  for 24 hours, so it still arrives when its recipient comes back into range.
- **Calls for help.** Hold the power key and slide: every member's device rings and shows who called
  and how far away they are, and the caller sees whose devices have it.
- **Pairs on the screen.** Two devices exchange keys over the radio, and both people check that the
  same six-digit code shows on each.
- **Removes a member** by moving the rest of the group to a new key. Any member can ask for it, and
  each device's user can decline.
- **Tells the time and the way.** A clock that finds its own time zone from the GNSS position,
  offline, and a tilt-compensated compass that calibrates itself.
- **Says what is wrong.** A stopped sensor, a silent radio, a missing fix or a low battery is named on
  the screen, never covered by the last good reading.

A group holds up to 32 devices, and none of them is special: any member can add another, and the
group works with any of them missing.

## How it works

```mermaid
flowchart LR
    subgraph ext["Our extension board"]
        lora["LoRa radio<br/>SX1272"]
        mag["Magnetometer<br/>BMM350"]
    end
    subgraph board["Waveshare ESP32-S3-Touch-AMOLED-1.75"]
        parts["GNSS, IMU, touch,<br/>clock, power"]
        subgraph esp["ESP32-S3"]
            core0["Core 0<br/>sensors, mesh, UI"]
            core1["Core 1<br/>display"]
        end
        amoled["Round AMOLED<br/>466 x 466"]
    end
    others(("Other<br/>devices")) <-. "869.48 MHz" .-> lora
    lora <-- SPI --> core0
    mag -- I2C --> core0
    parts -- I2C --> core0
    core0 -- frames --> core1
    core1 -- QSPI --> amoled
```

The device is a Waveshare development board with an [extension board of our
own](https://github.com/sean-o-sullivan/octowhere-pcb), which adds the radio and the magnetometer.
Core 0 reads the sensors, runs the mesh and draws. Core 1 does nothing but send finished frames to
the panel.

The mesh node, the user interface and most of the drivers know nothing of the board. They take
their radio, clock, bus and storage through traits, so the same code runs in the firmware, in the
tests and in the simulators.

| Read about | In |
| --- | --- |
| The software: crates, tasks, rendering, memory, start-up | [Architecture](docs/architecture.md) |
| The radio protocol: sharing the channel, packets, time, security | [The mesh](docs/mesh.md) |
| The parts, the pins, and what the hardware taught us | [Hardware](docs/hardware.md) |
| What was tested and measured, and what was not | [Verification](docs/verification.md) |
| Building, flashing, testing and the simulators | [Building](docs/building.md) |

## Some of the engineering

- **No sender, and nothing else, in the clear.** Packets are sealed whole with AES-SIV, which needs
  no nonce on the air: 16 bytes of overhead, and no address for a listener to follow. [How packets
  are built](docs/mesh.md#packets).
- **A mesh tested at sizes we cannot build.** The simulator runs the firmware's node, unchanged, up
  to 32 at a time on virtual time, with collisions, hidden nodes, drifting clocks and failed
  writes. A run repeats exactly from its seed. It chose between designs, and found bugs, that two
  boards on a bench could not show. [How it is tested](docs/verification.md).
- **Tear-free frames over a link as slow as the scan.** Sending a full frame takes about as long as
  the panel takes to scan one. The flush starts on the panel's own signal at scan line 150, so it
  stays behind the scan all the way down. [The display path](docs/architecture.md#drawing).
- **Redraws of only what changed.** Each step works out which pixels differ, down to the panel's 2
  x 2 write grain, and a test compares each partial redraw against a full one.
- **Time zones without a network.** The boundaries of the world's time zones, simplified to about
  390 KB, sit in flash beside their rules.

## Quick start

The simulator needs only [rustup](https://rustup.rs), which installs the toolchain the repository
pins:

```sh
git clone https://github.com/CordlessCoder/octowhere
cd octowhere
cargo run --release -p ui-sim               # one device, in a window
cargo run --release -p ui-sim -- --boards 3 # three, on a simulated radio
```

The mouse is the finger. Drag sideways to change face, down for the settings and up for events and
messages. [Building](docs/building.md) covers the firmware, which needs Espressif's Rust toolchain,
and the tests.

## Repository

| Path | Holds |
| --- | --- |
| [`firmware/`](firmware) | The firmware for the board, a Cargo workspace of its own |
| [`crates/octowhere-mesh`](crates/octowhere-mesh) | The protocol: packets, sealing, members, pairing, messages, key changes |
| [`crates/octowhere-node`](crates/octowhere-node) | The node that runs the protocol over time, on any radio and clock |
| [`crates/octowhere-sim`](crates/octowhere-sim) | Many nodes on a simulated air, and the scenarios that test them |
| [`crates/octowhere-ui`](crates/octowhere-ui) | The screens and gestures |
| [`crates/octowhere-renderer`](crates/octowhere-renderer) | The framebuffer, partial redraws and text, for a panel of any size |
| [`crates/octowhere-ui-script`](crates/octowhere-ui-script) | Drives the screens on a simulated clock, for tests and recordings |
| [`crates/octowhere-motion`](crates/octowhere-motion) | Compass calibration, sensor fusion, magnetic declination |
| [`crates/octowhere-trig`](crates/octowhere-trig) | Trigonometry in `f32`, on the FPU |
| [`crates/octowhere-sound`](crates/octowhere-sound) | The device's sounds, as notes and the samples that play them |
| [`crates/tz`](crates/tz) | The time zone at a position, and local time from UTC |
| [`crates/co5300`](crates/co5300), [`crates/lc76g`](crates/lc76g), [`crates/octowhere-peripherals`](crates/octowhere-peripherals) | Drivers for the panel, the GNSS module, and the touch, power, clock, magnetometer and audio chips |
| [`crates/sx127x-lora`](crates/sx127x-lora), [`crates/sx127x-common`](crates/sx127x-common) | The radio's driver, forked from [ardentTech/sx127x](https://github.com/ardentTech/sx127x) to support the SX1272 |
| [`tools/ui-sim`](tools/ui-sim), [`tools/ui-web`](tools/ui-web) | The desktop and browser simulators |
| [`host-tests/`](host-tests) | Tests of the firmware modules that also build on a PC |
| [`docs/`](docs) | The documentation, datasheets and recorded measurements |
| [`context/`](context) | Working documents: the full protocol design, the design decisions and the backlog |

## Status

Octowhere is a working prototype. Positions, messages, pairing and removing a member are built,
have screens, and have run between two boards. These things are still open, and
[Verification](docs/verification.md#not-yet-verified) has the full list:

- **Range has not been measured**, so the choice of spreading factor waits for a range test.
- **Power draw has not been measured.** The target is two days on a battery of about 1,000 mAh,
  which the datasheets say needs light sleep. The firmware has that only as an untested option.
  [Measuring it](docs/power-measuring.md) takes one session with a power analyser.
- **The latest radio changes have not run on a board.** The channel, the receiver's gain boost, the
  pace of position updates and packet version 3 have been tested in the simulator or against the
  datasheet only.
- **The radio settings are for Europe.** They use the 869.40 to 869.65 MHz band under ETSI EN 300
  220-2. Check your own country's rules before transmitting.

## Credits

- **[Seán O'Sullivan](https://github.com/sean-o-sullivan)** designed the [extension
  board](https://github.com/sean-o-sullivan/octowhere-pcb) and the case, and assembled the devices.
- **Roman Moisieiev** wrote the firmware and the rest of the software.

## Licence

The code is under the [MIT licence](LICENSE), except where a crate's manifest says otherwise. Some
of what is bundled with it has its own terms:

- Martian Mono, Hanken Grotesk and Saira, in [`assets/fonts/`](assets/fonts), are under the SIL
  Open Font License. Each family's copy of it is beside the fonts.
- Maratype, which sets the name on the start-up screen, is by Artyom Galinov. It is published as
  free for commercial use, and its file carries no licence text.
- The time zone boundaries come from OpenStreetMap, © OpenStreetMap contributors, under the [Open
  Database License](https://opendatacommons.org/licenses/odbl/1-0/). [The
  notice](crates/tz/data/NOTICE.md) has the details.
- The datasheets in [`docs/datasheets/`](docs/datasheets) belong to their publishers.
