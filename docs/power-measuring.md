# Measuring the power draw

One session with a Nordic Power Profiler Kit II (PPK2) shows where the battery's charge goes and
which savings are worth building. It takes about an hour and a half, most of it waiting, and half an
hour more to try the next esp-hal. The background, with the datasheets' figures, is in the [power
investigation](../context/POWER-INVESTIGATION.md).

A test build steps the board through one part at a time by itself: the panel dark, the always-on
face, each kind of screen, the radio listening, the GNSS module, the motion sensors, the sound, and
the CPU at three clocks. A script then splits the recording into those steps.

**None of this has run on a board.** The screens' part of the test build and the script are tested on
a PC. If a step looks wrong, suspect the build first.

## Connect

You need one assembled device, the PPK2 with nRF Connect for Desktop's Power Profiler app, and a
lead for the board's battery connector, a 2-pin MX1.25.

1. Flash first, over USB, with nothing on the battery connector (commands below). Then **unplug USB
   and leave it unplugged**. With both connected, the charger would push current into the PPK2.
2. Find the connector's ground with a multimeter: it is the pin with continuity to the USB
   connector's shell. Waveshare's page does not give the polarity, and leads differ.
3. In the app, choose **Source meter** and set **3850 mV**, about a cell's average.
4. With the output still off, connect the PPK2's `GND` to the battery connector's ground and `VOUT`
   to the other pin.
5. Plug a second USB supply into the PPK2's `USB POWER ONLY` socket. It needs that above 400 mA,
   which a white screen may reach.
6. Set the data logger to **1,000 samples a second** and an hour. More only makes the file larger:
   the app averages what it leaves out.

Put the device where it sees the sky, on a windowsill at least, or the GNSS steps measure a search
instead of tracking. Turn other octowhere devices off.

## Run

The test build is on its own branch, so give it its own folder:

```sh
git worktree add ../octowhere-power bench/power
cd ../octowhere-power/firmware
```

Flash with `cargo run --release --features <features>`. Watch the log until the start-up has shown
every part OK, then write down the line that starts `[POWER] rails`: it says which supplies the PMIC
has on. Stop the log and unplug.

`bench/power` is the one to use. It is on the same esp-hal as the normal build. Its twin,
`bench/power-esp-hal-1.3`, takes the same steps on esp-hal 1.3.0 and is only for the fourth
recording below.

For each recording: start it, then switch the PPK2's output on, and hold the power key for 2 s if
the board does not start by itself. Leave the device alone until the time is up. When it has
finished its steps it begins them again, so running over does no harm.

| | Features | Record for | What it measures |
| --- | --- | --- | --- |
| 1 | `power-bench` | 40 min | Every part, one at a time |
| 2 | `power-bench,light-sleep` | 35 min | The same with the chip asleep between tasks, screen resting |
| 3 | none, from the main branch | 15 min or more | The real firmware in a group, screen dark, to check the sums |
| 4 | `power-bench,light-sleep`, from `bench/power-esp-hal-1.3` | 35 min | Light sleep with esp-hal 1.3.0's fixes |

The fourth is for a board on which the `esp-hal-1.3` branch has already run well. By its sources that
version should sleep at a lower current, so judge light sleep by it, and by the second only if the
upgrade is not taken. It needs a newer toolchain, with which the other builds do not link, so install
it under a name of its own:

```sh
espup install --targets esp32s3 --toolchain-version 1.100.0.0 --name esp1100 \
    --export-file ~/export-esp1100.sh
git worktree add ../../octowhere-power-1.3 bench/power-esp-hal-1.3
cd ../../octowhere-power-1.3/firmware
. ~/export-esp1100.sh
cargo +esp1100 run --release --features power-bench,light-sleep
```

If there is time for one only, do the first. Its GNSS steps take 21 minutes of it. Without sky, take
the two `gnss` lines out of `firmware/power-bench.txt` and the word `gnss-alp` off the `dark` line,
and it takes 16. The battery life it prints then leaves the GNSS module out.

For the third, pair the device with another first, over USB. Let the screen go dark, and select only
the dark, settled part of the recording to export.

Export each as CSV with the timestamp and the current, then:

```sh
cd ..
uv run tools/power-summary.py run1.csv
uv run tools/power-summary.py --sleep run2.csv
uv run tools/power-summary.py --whole run3.csv
uv run tools/power-summary.py --sleep run4.csv
```

## Write down

- The script's whole output for each recording, and the CSV files.
- The `[POWER] rails` line, the commit, and which board it was.
- Whether it saw the sky. The script prints `NO FIX` beside a GNSS step that ended without one, and
  that step then says little about tracking.
- Anything seen on the way: a step that never went dark, a restart, a board that did not wake after
  light sleep.

Save them in a new folder under `docs/logs/`, as the other measurements are.

## From readings to hours

The script does this sum. By hand, it is:

> hours = capacity × usable share ÷ mean current

With 1,000 mAh and 90 % of it usable, **two days need a mean of 18.8 mA or less**. The 90 % is an
assumption, for a cell that is cold, aged or cut off early. Change it with `--usable`, and the
capacity with `--capacity`.

The mean is the `dark` step, which has everything on that a pocketed device has, plus what each
screen adds for its share of the day:

```sh
uv run tools/power-summary.py --day clock=0.05,compass=0.02 run1.csv
```

That day has the clock face lit 5 % of the time, 72 minutes, and the compass 2 %. `always=0.98` is
a day on the always-on face. Transmitting is left out: a packet of 92 ms every 45 s at 90 mA is
0.2 mA on average.

Check three things before believing it:

- `dark` agrees with the sum of its parts, which the script prints, to about 10 %.
- The floor reads the same at the end as before. If it moved, something was left on.
- The third recording is close to `dark`.

The PPK2 is good to 10 % below 50 mA and 15 % above, so differences under about 1 mA are weak
evidence unless they repeat.

## What each reading decides

The expected values are the datasheets', at 3.3 V. The battery's side should read about the same: its
higher voltage and the converter's loss roughly cancel.

| Compare | Expected | If so, or if more |
| --- | --- | --- |
| `gnss-alp` with `run` | unknown | Over about 8 mA, the GNSS module has to be off between fixes for two days |
| `gnss-full` with `run` | 36 mA | More than the whole budget, so ALP or switching it off is a must |
| Run 4's `floor`, or run 2's, with run 1's | from 33–48 mA to a few | Light sleep is the largest saving there is, and worth making safe |
| Run 4's `dark`, or run 2's, with run 1's | | What light sleep saves in real use, with the tasks' waking |
| `idle-80` with `floor-again` | 11 mA less | `rest-clock` is worth trying, above all if light sleep fails |
| `run` with `random-off` | small | Over 2 mA, the tasks should run less often in the dark |
| `receive-boost` with `run` | 10.8 mA | Continuous receive stays, or the radio listens in short windows |
| `receive-boost` with `receive` | 1.1 mA | The price of the extra range |
| `motion` with `run` | 1 mA | The motion sensors could sleep while the screen is dark |
| `mic-off` with `floor` | unknown | Any drop is free: put the microphones' codec to sleep at start-up |
| `random-off` with `mic-off` | unknown | Over 1 mA, the random source could run only when keys need it |
| `always` with `run` | unknown | Whether the always-on face can stay on all day |
| `clock`, `white`, `black` with `run` | unknown | Whether pixels, brightness or the panel itself cost the most |

By the datasheets a dark device in a group draws 45 to 60 mA before the GNSS module is counted, which
is 15 to 20 hours. So no single change reaches two days. It takes light sleep, and a GNSS module that
is off or idle most of the time, and a radio at 10.8 mA leaves about 8 mA for both.

## If something goes wrong

- **The script finds few marks.** Each step opens with a pattern of 100 ms pulses in the current. A
  recording under 100 samples a second loses them, and one that starts late misses the first.
- **Steps are missing after some point.** The board probably restarted there. Plug USB in and look
  for `[CRASH]` in the log. The CPU's clock steps are the likeliest cause, so they come last.
- **Run 2 or 4 stops, or the board is dead until it is powered off and on.** Light sleep did not end. The
  watchdog stands still while the chip sleeps, so it cannot help. That is a finding: note the step.
- **To change the steps,** edit `firmware/power-bench.txt`, which the build and the script both read.
  Its header lists the words.
