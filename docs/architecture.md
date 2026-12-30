# Architecture

How octowhere's software is put together, and why. [`AGENTS.md`](../AGENTS.md) goes deeper on each
part; this is the way in.

- [The idea](#the-idea)
- [Crates](#crates)
- [Cores and tasks](#cores-and-tasks)
- [Drawing](#drawing)
- [Memory](#memory)
- [Storage](#storage)
- [Start-up](#start-up)

## The idea

Only code that must know about the board does. Everything else is a library with no board
dependency, which takes what it needs through traits. That one rule has paid for most of the rest:

- The mesh node runs up to 32 at a time in a simulator, where two boards are the most we have put
  on a bench.
- Every screen can be drawn, tested and recorded on a PC, by the code that draws it on the device.
- Drivers can be tested against a fake bus.

It costs some indirection. The node is generic over its radio, its clock, its random source, its
storage and even its allocator.

## Crates

```mermaid
flowchart TD
    fw["firmware<br/>(ESP32-S3)"]
    sims["tools/ui-sim, tools/ui-web<br/>(desktop, browser)"]
    sim["octowhere-sim<br/>many nodes, one air"]
    script["octowhere-ui-script<br/>drives the screens"]
    ui["octowhere-ui<br/>the screens"]
    renderer["octowhere-renderer<br/>framebuffer, damage, text"]
    node["octowhere-node<br/>the mesh over time"]
    mesh["octowhere-mesh<br/>the protocol"]
    motion["octowhere-motion<br/>compass and fusion"]
    tz["octowhere-tz<br/>time zones"]
    sound["octowhere-sound<br/>the sounds' samples"]
    drivers["drivers<br/>co5300, lc76g, sx127xlora,<br/>octowhere-peripherals"]

    fw --> ui
    fw --> node
    fw --> drivers
    fw --> sound
    sims --> sim
    sims --> script
    sims --> ui
    sim --> node
    script --> ui
    ui --> renderer
    ui --> node
    ui --> sound
    ui --> motion
    ui --> tz
    node --> mesh
```

The diagram leaves out the direct use some crates make of `octowhere-mesh`, and `octowhere-trig`,
the trigonometry that the compass and the drawing share.

- **`octowhere-mesh`** is the protocol as data and rules: packets, sealing, the member table,
  messages, pairing, key changes. It does no waiting and has no radio.
- **`octowhere-node`** runs it over time: when to send, what to answer, what to store. Its seams
  are the traits `Radio`, `Time`, `Random`, `Device`, `GroupStore` and `Commands`, in
  [`node.rs`](../crates/octowhere-node/src/node.rs).
- **`octowhere-ui`** depends on the node only for its `view`: the state the mesh publishes for the
  screens, and the requests they make of it. The part that runs a node is behind the `run` feature.
- **`octowhere-renderer`** is what the screens draw through. It takes the panel's size, up to 510
  pixels wide, and knows none of octowhere's fonts, colours or layouts, so other projects can draw
  with it too.
- **`firmware`** is its own Cargo workspace, because it needs another toolchain and target. It
  holds the tasks, the board's side of each trait, and the display's DMA path.

The same traits have two implementations:

| Seam | On the board | In the simulator |
| --- | --- | --- |
| `Radio` | SX1272 over SPI, antenna switch over I2C | A link matrix with loss, collisions and capture |
| `Time` | The hardware timer | Virtual time, with a drift for each node |
| `Random` | The chip's true random source | Seeded, so that a run repeats |
| `GroupStore` | A database in flash | Memory that can fail a write |
| `Device` | The GNSS fix, the RTC and the screens | Scripted fixes and clocks |

## Cores and tasks

The firmware is async Rust on [Embassy](https://embassy.dev), with `esp-hal` and `esp-rtos`.

```mermaid
flowchart LR
    subgraph c0["Core 0"]
        subgraph irq["Bus executor (interrupt level 1)"]
            s["sensor_task<br/>power, RTC"]
            g["gnss_task"]
            m["motion_task<br/>IMU, magnetometer"]
            t["touch_task"]
            r["radio_task<br/>the mesh node"]
            a["sound_task<br/>codec, amplifier"]
        end
        subgraph thr["Thread-mode executor"]
            f["frame_loop<br/>steps the UI and draws"]
            z["zone_task"]
            st["settings_task<br/>flash"]
            b["boot_key_task"]
        end
    end
    subgraph c1["Core 1"]
        d["second_core<br/>flushes frames"]
    end
    s & g & m & t & r -- latest state --> f
    f -- requests --> r
    f -- sounds --> a
    r -- writes --> st
    f <-- two framebuffers --> d
```

**Two executors on core 0.** A full redraw can hold the processor for tens of milliseconds. The
radio, GNSS and touch cannot wait that long, so every task that uses the I2C bus runs on an
executor of its own, driven by a software interrupt, which preempts drawing.

**Nothing in thread mode may use the I2C bus.** Two tasks waiting for its lock at interrupt level
wake each other in turn, and a thread-mode task holding the lock would never run to release it.
This stopped core 0 within seconds when it was possible, so the split is a rule and not a
preference.

**The radio depends on that bus too.** Its antenna switch is wired to the I/O expander, not to the
radio, so turning round from receive to transmit is an I2C write. The node takes the bus before it
checks the channel, and holds it until its transmission has started, so that a slow GNSS read
cannot open a gap between the two.

**Core 1 only sends frames.** The two cores swap two framebuffers through a small lock-free
exchange, [`util::Swap`](../firmware/src/util.rs), so one is drawn while the other goes out.

**Tasks share state, not events.** Most publish their latest whole state through a signal, and the
frame loop takes whatever is newest. Things that must each arrive, such as touches and key presses,
are queued instead.

## Drawing

The panel is 466 x 466 pixels in RGB565, 434,312 bytes a frame, on a QSPI link. A full frame takes
about as long to send as the panel takes to scan, and drawing one can take longer than the 33 ms a
frame lasts at 30 frames a second. So the renderer is built to avoid work.

1. **Step.** `Stage`, the state of all the screens, takes the touches and readings and works out
   what changed. The result is a set of column spans for each pair of rows, `Dirty`.
2. **Draw.** The screens draw through `Clip`, which drops every pixel outside the damage. A drawing
   can ask first whether any of a region is visible, and skip laying out text that is not.
3. **Flush.** Core 1 waits for the panel's tearing signal and sends only the damaged regions. It
   also moves the picture by a few pixels over time, against burn-in, as it copies.

**Two buffers complicate damage.** Each was last drawn two frames ago, so it repaints the last
step's damage as well as its own. The flush sends only the new damage, because the panel already
shows the rest.

**Tearing.** The panel signals when its scan reaches a line we choose. Started at the top of the
scan, a flush raced it, and tore wherever it fell behind. Started when the scan reaches line 150,
it follows the scan all the way down. [The measurement](hardware-notes.md) is in the hardware
notes, and the setting in [`board.rs`](../firmware/src/board.rs).

**Text and symbols.** Fonts are rasterised from outlines on the device, through a [fork of
fontdue](https://github.com/CordlessCoder/fontdue) that parses them at compile time and keeps only
the glyphs each screen uses. Symbols are drawn from rectangles and lines in code, so there are no
bitmaps to store.

**What holds it together** is a set of tests that drive the screens with taps, swipes and readings,
and check that each clipped redraw matches a full one, pixel for pixel. A missed piece of damage is
a test failure rather than a smear someone notices later.

## Memory

| Memory | Holds |
| --- | --- |
| Internal SRAM, 512 KB | Code that must not wait for flash, both cores' stacks, DMA buffers, the tasks, and a 192 KiB heap |
| PSRAM, 8 MB | The two framebuffers, the mesh's message store, and the copies of it the screens read |
| Flash, 16 MB | The image, fonts and time zone data, and a 1 MiB settings partition |

PSRAM is a separate heap that code must name to use. It is never a fallback for the ordinary
allocator, because atomics do not work there and an ordinary value may hold one.

Core 0's stack is whatever the statics leave, and it has overflowed more than once as the mesh
grew. Large values now live on the heap, the deepest use has been measured by painting the stack,
and `AGENTS.md` keeps the list of the largest frames and the command that prints it.

## Storage

Settings, this device's identity, its group and its members live in an
[ekv](https://github.com/embassy-rs/ekv) key-value database in flash. It writes in transactions, so
power lost during a write leaves the old state whole, which takes a [patched
ekv](https://github.com/CordlessCoder/ekv).

A flash write stops the cache that both cores run from. So before one, core 1 is asked to wait in
code that sits in RAM, and it agrees only between frames. The frame loop must never ask, since it
is what hands core 1 its next frame.

Messages are not stored in flash. They live in PSRAM, and a device that restarts gets the last
day's back from its neighbours.

## Crashes

A crash restarts the device by itself. A panic does so at once. A hang is caught by the chip's
watchdog, which is fed only while both cores, the frame loop and the task that reads the sensors
keep reporting, and while no radio operation has gone on too long. It restarts the device 15
seconds after the last of them stops.

Either leaves a record in memory that a restart does not clear, and the next start stores it in
flash. The log shows the last crash a few seconds into every start: what it was, when, and the
addresses it came from. The start after a crash also shows a notice, and an entry in Events gives
the cause and how many crashes there have been. A device that keeps crashing waits longer between restarts, up to five
minutes, until it has run for five or someone resets it. [`crash.rs`](../firmware/src/crash.rs) has
the rules, and [`recovery.rs`](../firmware/src/recovery.rs) the board's side.

## Start-up

The panel is lit about 0.8 s after the chip's timer starts
([measured](logs/display/display-startup-2026-10-08/README.md)), and shows a self-test while the
parts come up. Each has a deadline. One that fails is named on a fault screen and left out, and the
device runs without it: with no radio there is no mesh, but the clock and compass still work.
