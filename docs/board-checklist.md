# First run on two boards

Everything since `ccd38bb` has run only on a PC. This is one sitting with two boards, A and B, the
most important first, so stopping early still leaves the parts that matter most checked. It gathers
the "to see on a board" lists of [the backlog](../context/BACKLOG.md) and [what is not yet
verified](verification.md#not-yet-verified).

You need both boards, USB for both, and a place outdoors or by a window for part 5. Note what fails
and go on. When a board restarts by itself, keep its `[CRASH]` lines and the ELF it was flashed with.

## 1. They start and stay up

Flash both from `firmware/`. The first line erases the stored settings and the group. Radio packets
have changed, so both boards need this build.

```sh
espflash erase-region 0xF00000 0x100000
cargo run --release
```

- [ ] Both reach the clock on empty settings, without a restart. No part of the self-test fails.
- [ ] The log has no `[CRASH]` lines.
- [ ] After the reset button, and after a power off and on, settings are kept and still no `[CRASH]`
      line shows.
- [ ] With the screen left dark for 10 minutes, neither board restarts. Leave this to run during
      part 2 if you like.

## 2. Pairing and calling for help

- [ ] Pair A and B. It works at the first try, and neither board restarts. Pairing is where the
      stack ran out before.
- [ ] On A, hold the power key and slide to call for help. B shows it within a second or so, with
      its sound, and stays on the notice until it is touched.
- [ ] A shows `REACHED 1 OF 1 DEVICES`, within about 10 s.
- [ ] On B, `ANSWER` a phrase. A shows it over its page, which stays.
- [ ] With B's Events drawer open, and again with its power-off confirmation open, a call from A still
      shows and rings there.
- [ ] With SOUND at OFF on B, a call from A still rings there, and a message does not.
- [ ] On A, use `SLIDE WHEN HELP IS OVER`. The call closes on B.
- [ ] Switch B off, call from A, and switch B on again. B has the call within about a minute, and A
      then shows it as reached.
- [ ] Restart A with the reset button while its call is open. A finds its own call again, still
      reached.
- [ ] Call with the screen dark, and with cold or gloved hands.
- [ ] With the device in a pocket, try to set a call off by accident.

## 3. Restarting after a crash

Flash B with `cargo run --release --features crash-test`. Short presses of BOOT pick a test and the
log names it. A long press runs it when the key is let go. Do not attach `probe-rs`, which switches
the watchdog off. Wait 5 minutes between tests, or reset with the button, so that the waits below do
not start.

- [ ] `Panic`, `PanicDisplay` and `Fault` restart at once. `HangFrames`, `HangDisplay`, `HangBus`,
      `StuckSensors` and `StuckRadio` restart within 25 s. The last needs B in the group.
- [ ] Each next start logs the right cause, core and time, and addresses that `addr2line` finds with
      this ELF.
- [ ] Each next start shows the orange RESTARTED notice once the clock is up. Its entry in Events
      names the same cause as the log, and a normal start shows neither.
- [ ] Four crashes in a row: the fourth start waits 10 s, dark, and the reset button ends the wait.
- [ ] After a crash B is still in the group and has its settings.
- [ ] Powering off logs no crash at the next start.

## 4. Motion, sound and touch

- [ ] The clock building in, a colour flooding the screen after a tap, and the slab under a fast
      finger all look like clean steps, with none skipped or torn. A build with `--features
      timing-log` gives the times: a step is 33 ms.
- [ ] The same over the settings and the drawer, which draw two lists at once.
- [ ] A sound during a screen change does not stutter, and the change does not either. Try it while
      changing a setting, which also writes to flash.
- [ ] Sounds are clear and loud enough, with no click before or after. One starts close enough to
      its movement (about 130 ms after it, by the code).
- [ ] Powering off shows its last pictures and ends its sound before the board goes off, up to 1.8 s.
- [ ] Curves and slanted lines are smooth: the rings of the compass and the member face, and the
      member face's grid as it turns. They now take square roots on the FPU, which no simulator runs.
- [ ] In the dark, at a high brightness: the full-screen green, violet, orange and white, and waking
      at full level. Are they too bright?
- [ ] A flood at every tap in the group's screens and messages. Is it too much?
- [ ] The backgrounds. The darkest purple and the dim orange show at a low brightness, and neither
      distracts at a high one in the dark. Small text reads over the messages' rings.

To hear all twelve sounds, flash one board with `--features sound-demo` and press BOOT for each.

To time the member face's cheaper drawing, check out `bench/member-face-draw` and run `cargo run
--release --features member-face-bench`. Its `[FACE-BENCH]` lines give the old drawing and the new
beside each other. Go back to `improvements` and flash again after it.

To measure core 0's stack, check out `bench/stack-watermark` and flash both boards with `cargo run
--release --features stack-watermark-bench`. Remove one from the group and pair it again with the
member face opened in between, send a message each way, and call for help. The `[STACK]` line, every
15 s, gives the deepest use so far and the stack's size.

- [ ] The deepest use stays under about 50,000 bytes. The estimate is 43,000 with nothing for
      interrupts. Above 70,000, tell what was on the screen when `deeper by` was not 0.

Go back to `improvements` and flash both again after it.

## 5. Outdoors, with a fix

- [ ] Walk about 50 m from A with B and back. B's mark on A's member face follows, about every 25 s.
- [ ] Turn on the spot with a calibrated compass. The member face turns with you smoothly.
- [ ] Each member face puts the other in the right direction. `ALL MEMBERS` answers a finger at its
      edge.
- [ ] Calibrate the compass and restart. The calibration is kept, and the heading is right. Try it
      again after changing the case or the battery.
- [ ] If there is time, walk until the two lose each other, and note the distance and the last RSSI
      in the log.

## Afterwards, without watching

- [ ] A day's normal use of both boards with the normal build. Then open each log and look for
      `[CRASH]`: a restart here is the watchdog's false alarm, or a real fault.
- [ ] The battery's warnings, around 20 % and 10 %.
- [ ] `fontdue-target-bench` on this build and with fontdue at `1085b4bb`: whether the text's
      gains in the model hold on a board. The fontdue project wants both logs.

Two boards cannot show hidden nodes, busy channels or a call through a relay. The simulator covers
those (`crates/octowhere-sim/tests/help.rs`). The signal's bandwidth needs an instrument, and so
does the power draw, which has [its own session](power-measuring.md).
