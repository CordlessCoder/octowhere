# Verification

What gives us reason to believe that octowhere works, what each method can show, and what is still
unknown. The recordings behind the numbers are in [`logs/`](logs), and each folder's README says
what was run and how to run it again.

| Method | Shows | Cannot show |
| --- | --- | --- |
| [Host tests](#host-tests) | Logic, drawing, packet formats, drivers' bus traffic | Timing, real parts |
| [The mesh simulator](#the-mesh-simulator) | Groups of up to 32, over hours, with faults | Terrain, interference, the radio's own quirks |
| [Runs on boards](#runs-on-boards) | Real radio, sensors, timing and memory | More than two devices at once |

## Host tests

About 800 tests run on a PC, and [`checks.yml`](../.github/workflows/checks.yml) runs them on every
push to master and every pull request, with the lints and a build of the firmware.
[Building](building.md#testing) has the commands.

- **The screens** are driven with taps, swipes and readings on a simulated clock. For each step a
  test can compare the partial redraw against a full one, pixel for pixel.
- **The drivers** for the panel, the radio, touch and the clock run against fake buses. The radio's
  tests check the registers it writes. The other drivers are tested on how they decode readings.
- **The compass** calibration can be replayed over readings recorded from a board.

## The mesh simulator

[`octowhere-sim`](../crates/octowhere-sim) runs the firmware's own node, unchanged, as many times
as a scenario needs. It models:

- time, which jumps to the next event, so that hours pass in seconds;
- a link between each pair of devices, in each direction, with its own loss and strength;
- packets that occupy the channel for their real airtime, collide, and are captured by a receiver
  when 6 dB stronger than the rest;
- a channel check that sees another packet only a few symbols after it starts, and never one that
  started before the receiver did;
- crystals that drift, storage that fails, and devices that restart from what they stored.

Every random choice comes from one seed, so a failure can be run again exactly.

Its tests cover [pairing and key changes](../crates/octowhere-sim/tests/scenarios.rs),
[messages](../crates/octowhere-sim/tests/messages.rs),
[contention](../crates/octowhere-sim/tests/contention.rs), and
[attacks](../crates/octowhere-sim/tests/security.rs) by a radio that replays and forges packets.
[One](../crates/octowhere-sim/tests/screens.rs) pairs two devices by touching their screens.
[Another set](../crates/octowhere-sim/tests/bad_data) gives a node damaged and made-up packets,
pairing frames, NMEA and stored records, while its screens are used at random, and none may stop
it. A push runs a few seeds of each. `OCTOWHERE_BAD_DATA_RUNS=1000 cargo nextest run -p
octowhere-sim --test bad_data` runs more.

It has changed the design, not only checked it:

- **Two removals made apart.** Parts of a group that each removed someone while out of reach never
  settled on one key, in any of 30 seeds. After the fix they settled in all of 60.
- **The rest of the table.** Packets used to be filled with positions the sender had already sent.
  With 32 moving devices that kept the channel 31% busy, against 8% without (10% now that news goes
  out sooner), and nobody's position was lost for leaving it out. It [was
  dropped](logs/lora/rotation-2026-10-07/README.md).
- **Everyone answering at once.** Devices that found old news at the same moment collided. Without
  a random wait 16.6% of receptions were lost, and with one 0.9%.

## Runs on boards

The mesh has run on two boards, side by side indoors. Mostly they had no satellite fix, so a
debugger gave them a time and position.

| What | Result | Recording |
| --- | --- | --- |
| Pairing, through the screens | Works, with the same code on both | [pairing-screens](logs/lora/pairing-screens-2026-10-02/README.md) |
| A private message and its acknowledgement | 1.13 s from queued to acknowledged | [contention](logs/lora/contention-2026-10-05/README.md) |
| Removing a member | Both switched at the same moment | [removal-changes-boards](logs/lora/removal-changes-boards-2026-10-07/README.md) |
| A device that missed two key changes | Caught up in 19 minutes, before later changes to the pacing | [catch-up](logs/lora/catch-up-2026-10-03/README.md) |
| Signing a member's record, and checking one | About 35 ms and 32 ms | [signing](logs/lora/signing-2026-10-03/README.md) |
| From the timer's start to a lit panel | About 0.79 s, from 1.3 s before the work | [display-startup](logs/display/display-startup-2026-10-08/README.md) |
| Sending a full frame, with nothing else running | 11.5 ms | [co5300-crate](logs/display/co5300-crate-2026-10-05/README.md) |
| Drawing the whole member face | 82 to 99 ms, from up to 315 ms | [runtime-screens](logs/display/runtime-screens-2026-10-04/README.md) |
| Deepest use of core 0's stack | 52,472 of 105,068 bytes, through a pairing, messages and a removal | [board-checks](logs/lora/board-checks-2026-10-05/README.md) |

The code that takes a measurement is kept on a `bench/` branch rather than thrown away, so each
result can be repeated. `AGENTS.md` [lists them](../AGENTS.md#measurement-code).

## Not yet verified

- **Range.** Never measured. Spreading factor 7 is a starting point, and factor 8 may replace it
  after a range test.
- **Power.** Never measured. The figures in the [power
  investigation](../context/POWER-INVESTIGATION.md) are from datasheets. By those, two days on
  about 1,000 mAh is out of reach until the firmware uses the chip's light sleep, and perhaps with
  it, since the GNSS module alone may take more than the budget. [Measuring the power
  draw](power-measuring.md) is the session that finds out.
- **Light sleep and a slower clock while the screen rests**, the `light-sleep` and `rest-clock`
  features. Written from the sources on 25 December 2026, off by default, and never run on a board.
- **The radio changes of 24 December 2026.** Simulated or read from the datasheet, and never run on
  a board: the channel at 869.480 MHz and pairing at 869.850 MHz, the receiver's gain boost,
  position news after 20 s, and packet version 3.
- **The code clean-up of the same date**, which split the firmware's largest files. It passes the
  tests, and has not run on a board.
- **The edge of the band.** The channel sits 17.5 kHz inside its band. Neither the signal's
  occupied bandwidth nor the crystal's error has been measured against that.
- **Sound.** Written from the board's schematic and other drivers for the codec, and never run on a
  board. How loud and clear the speaker is, whether the amplifier clicks as it switches, whether
  the codec takes the bus's 400 kHz (Waveshare's examples use 100), and what the sound costs in
  power are all unknown. The `sound-demo` feature plays each sound from the BOOT key.
- **Restarting after a crash**, written on 25 December 2026. What it keeps and when it restarts are
  tested on the host. The panic handler, the watchdog and the memory the record waits in have never
  run on a board, and nor has the watchdog against a day's normal use, where a false alarm would
  restart a working device. The `crash-test` feature sets off each kind of crash.
- **Core 0's stack** since the start-up's values left the tasks' polls, on the same date. By the
  calls in the ELF it goes about 43 KB deep of 96 KB. `bench/stack-watermark` measures it.
- **The motion of the same date.** The slabs between screens, the faces building in, the notices, the
  floods, the finished pairing, the calibration's ring, the start-up's new cuts, the way to the
  always-on face and power off have run only on the host. They are timed for 30 pictures a
  second, and several redraw the whole panel; whether the board keeps up has not been measured.
- **The cheaper drawing of the member face** of the same date. On the host its pixels match the slower
  drawing, but for two edges fixed with it (`f677660`). No board has timed it: the 82 to 99 ms above
  are from before it.
- **More than two real devices.** Hidden nodes, and two devices starting at the same instant, have
  been tested only in the simulator.
- **One unexplained failure.** On 5 October 2026 two boards did not hear each other for 20 minutes,
  and nothing in [the logs](logs/lora/board-checks-2026-10-05/README.md) says why. It has not been
  seen since.
- **Regulatory compliance.** The settings follow our reading of ETSI EN 300 220-2. No laboratory
  has tested the device.
