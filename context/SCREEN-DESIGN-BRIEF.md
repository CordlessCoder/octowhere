# Screen design brief

This brief is for a design agent working on this device's screens. The design files it links
to under `design/`, other than `DECISIONS.md` and `docs/`, and the `octowhere-*` packages, are
kept with the owner rather than in the repository. "This round" says where
the rounds stand. The rest covers the hardware, the screens as built, the gestures, what the renderer draws and what that costs, and
what data and settings exist. Read it with:

- [`design/handoffs/IMPLEMENTATION-HANDOFF-CURRENT.md`](design/handoffs/IMPLEMENTATION-HANDOFF-CURRENT.md):
  the design agent's hand-off of 2026-09-26, which redesigns every screen. The owner approved
  all of it ([`design/DECISIONS.md`](design/DECISIONS.md)). The start-up, clock, settings and
  always-on screens and C1 compass are built. The rest of this brief records the build.
- [`design/docs/marathon-ui-design-language.md`](design/docs/marathon-ui-design-language.md), the
  design doctrine, and [`design/docs/OCTOWHERE-COLOR-ROLES.md`](design/docs/OCTOWHERE-COLOR-ROLES.md).
  The doctrine was written for an earlier product. Where it disagrees with this brief about this
  device, this brief wins.
- [`design/specs/CLOCK-FACE-SPEC.md`](design/specs/CLOCK-FACE-SPEC.md): the clock
  face, the compass's layout, the zone picker, the icon system and the motion primitives.
- [`design/specs/COMPASS-ANIMATION-ADDENDUM.md`](design/specs/COMPASS-ANIMATION-ADDENDUM.md):
  the compass's motion.
- [`design/specs/CLOCK-WORDMARK-ADDENDUM.md`](design/specs/CLOCK-WORDMARK-ADDENDUM.md): the
  OCTOWHERE wordmark on the clock face, which the 2026-09-29 update removed.
- [`octowhere-implementation-update-2026-09-29/`](octowhere-implementation-update-2026-09-29/AGENTS.md):
  the V11 identity, the HOLD LEVEL horizon and the clock's wide battery well, all built.
- [`octowhere-poweroff-implementation-handoff-2026-09-29/`](octowhere-poweroff-implementation-handoff-2026-09-29/AGENTS.md):
  the power key's confirmation, built.
- [`design/specs/SETTINGS-PANEL-SPEC.md`](design/specs/SETTINGS-PANEL-SPEC.md): the settings
  panel and its second-level screens.
- [`design/specs/IMPLEMENTATION-RESPONSE.md`](design/specs/IMPLEMENTATION-RESPONSE.md) and
  [`design/specs/SETTINGS-DESIGN-RESPONSE.md`](design/specs/SETTINGS-DESIGN-RESPONSE.md):
  what the build interpreted in the settings round, and the design's reply. The reply's two
  changes are built.
- [`design/specs/DISPLAY-AND-MOTION-SPEC.md`](design/specs/DISPLAY-AND-MOTION-SPEC.md):
  round 3, the compass's changes of state, the start-up, screen timeout with the always-on
  face, pixel shift and two panel cells.
- [`design/handoffs/octowhere-pairing-handoff-2026-10-02/`](design/handoffs/octowhere-pairing-handoff-2026-10-02/IMPLEMENTATION-HANDOFF.md):
  the group, name and pairing screens, built. "Group and pairing as built" records where the
  build interpreted it.

Everything those specs describe is implemented and has been approved on the panel. The
2026-09-26 hand-off changes how they look; their behaviour stands where the
hand-off does not change it.
Where a spec and this brief disagree about what is built, the spec's own Decisions section and
the responses are newer, except for round 3: its spec has no decisions section, and the owner's
later decisions are in this brief's "as built" sections.

## This round

This round's brief, `design/handoffs/MESH-FEATURES-ROUND-BRIEF-2026-10-03.md`, sends every open
item at once: where the other members are, messages, removing a member, a GNSS fault at run
time, where outlined text belongs, and what the BOOT key does. The owner scopes it with the
design agent.

The 2026-10-03 round added the radio to the start-up's self-test, a REFRESH DEVICES control to
the group screens, since retired, and a founder's wait for the device it added. Its brief is
`design/handoffs/REFRESH-AND-RADIO-ROUND-BRIEF-2026-10-03.md`, and the owner approved its
hand-off, `design/handoffs/octowhere-radio-refresh-handoff-2026-10-03/` (`design/DECISIONS.md`
entry 29). It is built, and the two boards ran it on 2026-10-03
(`docs/logs/lora/refresh-and-recovery-2026-10-03/`, with their own screens). "Start-up as
built" and "Group and pairing as built" say where the build interpreted it.

The round before was pairing and the group, the screens for step 3 of the location mesh. Its brief
is `design/handoffs/PAIRING-ROUND-BRIEF-2026-10-02.md`, and the owner approved its hand-off,
`design/handoffs/octowhere-pairing-handoff-2026-10-02/` (`design/DECISIONS.md` entry 27).

Round 3 answered the owner's last three questions: smoother changes between the compass's
states, pixel shift against burn-in, and a screen timeout with dimming. Its spec is built,
and the sections below marked "as built" record where the build interpreted it.

Another topic the owner has named is where outlined text belongs in the screens and
animations. The primitive exists and is costed under "What the renderer draws", and
`screen-captures/outline-*.png` show it at the sizes in use. No screen uses it yet.

## Hardware

The device is a round 1.75-inch touch module: a Waveshare ESP32-S3-Touch-AMOLED-1.75.

| Property | Value |
| --- | --- |
| Panel | Round AMOLED, CO5300 controller |
| Resolution | 466 × 466 framebuffer. Only the inscribed circle is visible; the square's corners are lost |
| Active area | 43.76 mm diameter, about 10.65 px/mm (270 ppi). Read from the manufacturer's drawing, not stated there |
| Glass | 48.96 mm outer diameter. The edge of the glass shades the outermost pixel or so |
| Module | 46.00 mm diameter PCB, 10.40 mm deep including the glass |
| Colour | RGB565, 65,536 colours. Smooth gradients band visibly, so use solid fills and stepped fades |
| Black | An unlit AMOLED pixel is off, not dim. Pure black is the field and the strongest contrast step |
| Brightness | Set from the stored setting at boot (10–100 %, default 120 of 255). Changes apply at once, and the firmware can step it every frame at no draw cost. No ambient light sensor |
| Sleep | The panel's display-off and sleep, used by the screen timeout. Touch still reports while it sleeps |
| Touch | CST9217 capacitive, in the same 466 × 466 coordinates. Two contacts, plus a recognised "hand covers the screen" report. No hover, no pressure. A held finger stays held however still it is |
| Buttons | A power key, read through the power controller as a short or a long press (1 s), up to about 250 ms late. A 512 ms hold powers the board on. A BOOT key, read as a short or a long press (1 s) on its own; the long press is reported once held, and nothing uses either yet |
| Sensors | 6-axis IMU (QMI8658), magnetometer (BMM350), GNSS receiver (LC76G), real-time clock (PCF85063A), battery and USB power (AXP2101) |
| Radio | LoRa (SX1272). The location mesh runs on it, under the group key a pairing gives. "Data a screen can show" lists what of it reaches the screens |
| Sound | A small speaker, driven through the audio codec; not yet heard on a board. "Sounds" lists what rings |
| Not driven | SD card slot, microphones. No vibration motor |

Geometry a layout must respect:

- The panel's centre is the pixel corner at (233, 233). Pixel (x, y) covers x..x+1 and y..y+1, so
  pixels 232 and 233 straddle the centre on each axis. Anything drawn symmetric about the centre
  should be symmetric about that corner.
- No screen draws a perimeter ring (owner, 2026-09-27): the glass's own edge is the edge. The one
  exception is the ring that fills as the compass calibrates (`design/DECISIONS.md` 43).
- A layout must fit the circle. Text and slabs near the top and bottom need the chord width at
  their row, not 466. Every screen keeps its ink inside radius 226, except bands, field
  rules and content passing through the edge during a page drag.

The owner judges every design on the physical panel at viewing distance. The earlier 14 px
microtext reads there. S1 and D3 add 12 px labels whose legibility has not yet been checked on
the panel. Touch targets are no smaller than about 10 mm.

## Screens as built

| Layer | Screens |
| --- | --- |
| Pager | Clock face, compass, member face. A ring of three that wraps |
| Sheet | Settings panel, over whichever face it was opened from |
| Second level, under the panel | Zone picker (two steps), brightness and timeout editors, device page, replay chooser, clear-settings confirm |
| Before the pager | Start-up: the self-test, then the identity and the logo card, or the fault screen |

- **Start-up:** the 2026-09-26 hand-off's S1 self-test, G19 identity with G17's opening and
  marks, and G17's card, with round 3's section 2 for the behaviour they keep. The 2026-09-29
  update's V11 replaces the identity's title, its subtitle row, the small logo and the ticks,
  and the card's mark: a Maratype title, a full-width row, a map pin and two corner pluses. "Start-up as
  built" below has where the build interpreted them.
- **Timeout, dimming and the always-on face:** as section 3 of the round 3 spec describes,
  except that the level fades rather than steps (owner). "Timeout and rest as built" below
  has the details.
- **Clock face:** the hand-off's K1, on the round 4 spec: the band `LIME` while the time is
  local, `ORANGE` stopped, `WHITE` without a zone and `RED` without data, with UTC and the
  battery in it over a wide battery well and the seconds to their right; the date and zone as token lines; a 24-hour
  rail with a lime marker on a known local hour; and two dim `PURPLE` scatter fields. "Clock
  face as built" below has where the build interpreted it. A time that a fix or zone change
  replaces types in again by cell reveal: the hours, minutes and seconds over 180 ms, and the
  first token line over 160 ms from 120 ms. A tick never animates the digits.
- **Compass:** C1 adds a fixed dim blue field.
  The settled fields are the design's own (the 2026-09-30 update): heading on its blocks, seed
  4, calibration on its triangles, seed 8, interference on blocks, seed 5, in its blue noise
  palette at 0.62, 0.47 and 0.26, and at a further 0.27 over the centre. HOLD LEVEL keeps its
  sparse stepped tiles as approved; NO DATA has none. The dial, five states and
  state transitions remain as the compass spec and animation addendum describe, with the 66 px
  outlined icon. It no longer has cover-to-recalibrate, its `COVER SCREEN TO RECAL`
  hint, or the divider above it. The tilt line ends the stack. Calibration restarts from the
  panel's COMPASS cell.
- **Settings panel:** S1's eight indexed rows on two pages, four rows per page. A horizontal
  drag switches the whole page. Page 1 is ZONE, BRIGHTNESS, TIMEOUT, ALWAYS ON; page 2 is
  COMPASS, GROUP, NAME, DEVICE. ZONE opens the picker, BRIGHTNESS the editor and TIMEOUT the
  timeout screen. ALWAYS ON opens a screen on the timeout screen's stepper, with OFF, DIM and
  each level from 5 % to 50 %, a choice every 20 px of drag counted from where the drag starts;
  the cell reads `OFF`, or `ON` with `DIM` or the level. COMPASS restarts calibration and closes to the compass. GROUP opens
  the group screen and NAME the keyboard ("Group and pairing as built").
  DEVICE opens the device page, which ends with the attribution, `SOUND`,
  `CLEAR SETTINGS` and `REPLAY START-UP`. SOUND shows the volume and opens a chooser on the timeout
  screen's stepper: OFF, LOW, MEDIUM (the default) and HIGH. OFF has `HELP CALLS STILL RING` in its
  slab ("Sounds"). A tap keeps one, plays a sound at it and goes back to the page's end.
  REPLAY START-UP opens a chooser: the identity and logo card again, or a marked
  demonstration of one part failing. The inner screens use D3's violet active fields and
  orange failure demonstration; CLEAR confirms by the deliberate slide, in orange.
- **Brightness:** any whole percentage from 10 to 100, set from the finger's x over the track:
  p = clamp(round(100 (x − 66) / 334), 10, 100), and the controller gets round(255 p / 100). Each
  of the ten track cells is a tenth of full. The cell the level falls in fills from its left as
  far as the level reaches.
- **Zone picker:** without a trusted date (the clock reads 1 Jan 2000 after a power loss until
  GNSS sets it), a zone is listed under every offset it keeps in a year. Rows then show `--:--`.
  The zone list's order, `NEAREST FIRST` or `A-Z`, shares the count's line below the slab
  (`NEAREST FIRST  03 / 23`). Above the slab, where D3 put it, it met the zone before the
  selected one.

Captures drawn by the firmware's own code come from `crates/octowhere-ui/examples/render.rs`,
which also lays a frame of each state out in `screen-atlas.png`, kept in
`context/screen-captures/`, by section like the design's screen family board.
It draws the faces' stills, the member face's, the messages' and the removals' states
(`members-*`, `messages-*`, `removal-*`), and `panel-rest`, `settings-always-on`, `panel-end`,
`panel-scrolling`, `panel-pulling`, `panel-device`, `panel-device-end`, `settings-brightness`,
`settings-timeout`, `settings-sound`, `settings-sound-off`, `settings-clear`, `picker-offset`,
`picker-zone`, `help-*`, `power-off`, `power-off-sliding` and `power-off-confirmed`, and the start-up's `startup-selftest-*`, `startup-frame-*` and `startup-fault-*`;
`examples/outline.rs` draws the outline samples, which `context/screen-captures/` keeps as
`outline-display-40`, `outline-mono-bold-136` and `outline-mono-16`;
`context/screen-captures/` keeps `startup-selftest`, `startup-selftest-failed`,
`startup-identity` (frame 97), `startup-card` (its frame 3) and `startup-fault`. It also draws the
always-on face's `always-on-local`, `always-on-stopped`, `always-on-no-zone` and
`always-on-no-data`, which `context/screen-captures/` keeps. `tools/ui-sim` records scenes as
GIF or MP4 at 20 ms per frame, with the finger marked: `--record compass-states`, `--record
startup` (charging), `--record startup-unplugged`, `--record clock-charging`, `--record startup-failed`, `--record settings`, `--record rest-always-on`, `--record
rest-off`, `--record zone-scroll` and `--record tour`, which walks every screen and state slowly for a viewer new to
the device, in under four minutes, with a caption for each step in a column beside the panel,
and ends by resting, waking and powering off from PWR; `--scenes` lists the rest. Past the
glass's right edge, the simulator draws the board's PWR key at 45° and BOOT at 135°, as arcs
of the bezel that light while held. `tools/ui-web` runs the same stage in a browser page, with the
keys on its bezel and labelled controls for every reading, including the battery's level. The simulator shows the display's
level by scaling colours against the stored level. The captures' fixture is 13:07:42 on Thu 24 Sep 2026 in Europe/Dublin, and heading 047°,
pitch +05, roll −12, calibration 54 %. None of it is a reading.

## Clock face as built

K1 (`design/renderer/concept/family-pass-v1-out/clock-K1-*`) on the round 4 spec
(`design/specs/CLOCK-FACE-ROUND4-SPEC.md`), without the wordmark and with the battery of the
2026-09-29 update. The captures `clock*`, `clock-charging`,
`clock-battery-low` and `clock-battery-unknown` show it. Where the build interpreted them:

- **The halo.** The scatter leaves out every mark within 2 px of an element's box (the hours,
  the icon, each token line and the rail), where the
  design grows each element's ink by 2 px in black. Marks the design lets sit between letters
  do not show. The elements then draw on known black, and a changed hour moves no mark.
- **The scatter** is the firmware's generator with K1's two fields, facings and densities,
  clear of the band's rows by about 4 px. NO DATA has none. Its marks take the settings
  halftone's three purples by how dense the field is where they lie, the brightest from a
  chance of 0.8, where its densest tenth of marks sit (owner, 2026-09-30). The brightest is
  the single colour it had before, so the scatter reads dimmer overall, darkest in the sparse
  lower left.
- **Typography** is the 2026-09-30 update's: the hours, minutes and seconds in Martian Mono
  ExtraBold, 136 px and 40 px, their ink centred on columns 103 and 185, and 401 and 425; the status
  label in Mono ExtraBold 18; UTC and the battery line in Hanken Grotesk Light 16, on baselines 248 and
  266. A withheld time's `--` stays Martian Mono Bold on the same columns. The handoff starts
  the band's ink at column 262; its reference renders start it at 263 and 264, which the build
  matches.
- **The seconds** sit at the band's right, on baseline 244, and show `--` while the time is
  withheld, as K1 has them.
- **The battery line** reads `BAT 87%`, `BAT 87% CHG` while charging, `USB` with USB and no
  battery, and `BAT --` while unknown. With no known level the well holds a static `GRAY` hatch at
  45°, 15 px bands and 20 px gaps along a row, each band a pixel further left each row down,
  across the whole fill, in every state. A known 0 % leaves the well empty.
- **The gauge** is the 2026-09-29 update's: a black well at x 262–439, y 281–310, with no
  outline, and the fill inset 3 px, 172 × 24, growing from the left to
  round(172 × level / 100) px. The entry grows it from the left, out-back over 80 ms, except
  as the start-up hands over: then it builds in from an empty fill, 160 ms in, with the
  slices' build while charging and otherwise the solid growing out from the middle, as when
  charging starts or stops (owner, 2026-10-01). While
  charging, that length splits into upright slices in the identity barcode's narrow and broad
  widths, 20 at 87 %, their gaps taking the barcode's share. They rest on the 2026-09-27
  update's dispersed layout, and the endpoint never moves (`ui/charging.rs`, which matches the
  update's `title_pattern` there). The motion follows the bars of the Marathon logo animation,
  measured frame by frame (owner, 2026-10-01, after `handoffs/BARCODE-MOTION-REVIEW-2026-10-01.md`):
  - **The loop** is two beats of 2.3 s. Each holds the slices apart for 1.5 s, docks pairs in
    5 frames, holds them 15 frames and splits them back in 5. The joined pose repeats the logo's
    eleven gaps along the fill, each scaled by the logo's joined-over-open ratio, so pairs
    close, voids open beside them and most slices move; the second beat uses the ratios
    mirrored. A dock and a split take the logo's 0.14, 0.29, 0.71, 0.86, 1 of the way a frame.
  - **Plugged in**, the solid closes in from both ends to the fill's middle, the fill holds
    empty for 3 frames, then a seed grows in the middle over 3 frames, splits into the end
    slices, which fly out to the ends, and the inner slices appear at their places in the
    logo's order (0.8 s). The owner dropped the logo's hairlines, which belong to its wider
    composition.
  - **Unplugged**, a beat under way finishes first, the build runs backwards, and the solid
    grows back out from the middle. Plugged in again partway, either turns forwards from where
    it is.
  - The solid's wipe and the end slices' flight share the logo's flight curve, `ease::FLIGHT`,
    over 13 frames (433 ms).

  The design has no render of this motion; `ui-sim --record clock-charging` shows it. The loop
  runs while the face shows, dimmed or not, and redraws the fill alone.
  NO DATA holds the slices still, as the update's renders do.
- **The rail** opens from its middle outward, starting with the zone's line in the entry but taking 400 ms, a cell each side at a steady rate, and closes with the zone's line as the page leaves (owner). Its cells are `GRAY` dimmed to 29 %.
- **The entry** follows the round 4 spec's windows and curves: the icon's rows over 150 ms by
  out-cubic, where the old face landed a row every 30 ms, so it shows no row on its first frame.
- **Redraws.** Every part redraws in its own region, as before. A token line that changes also
  redraws the scatter marks its box clears or frees.

## Backdrops as built

Each place has a pattern of its own, so that the screens tell apart without reading their titles
(`DECISIONS.md` 52). Until 2026-12-25 the settings, the group's screens, the drawer, help and power
off all had one halftone. `ui/backdrop.rs` draws them:

| Pattern | Where | What it is |
| --- | --- | --- |
| Barcode | the settings panel and the screens it opens | bars down both sides, as on the start-up's identity |
| Links | the group, its members, pairing and the name's keyboard | nodes and the links between them |
| Log | the Events root, an event's or removal's details, the history's page | dashes in from the glass, 3 px in every 7 |
| Rings | the inbox, a conversation, its recipients, drafts and review | rings 30 px apart about (0, 330), every third bold, and the darkest purple between columns 84 and 390 |
| Hazard | leaving, removing, declining, CLEAR SETTINGS, and COMPASS's START AGAIN? | slanted bars down both sides, 16 px on and off |
| Chevrons | help and power off | the halftone's marks in slanted bars that meet in the middle |

The first four take the halftone's three purples. Hazard and Chevrons take `HAZARD`, `ORANGE` as dim
as those: `#190C01`, `#2A1402` and `#401E03`. Barcode, Links and Hazard keep off the screens' middle
(85, 88) to (387, 371) by themselves. Where the text fills the glass, in the drawer and on help, the
pattern keeps 2 px off every text's ink. All stand still but help's chevrons, which breathe on
decision 4a's 10 s cycle. The clock face and the identity keep their halftones.

On the host, a whole draw takes 11 to 23 µs for Barcode, Links, Log and Hazard, 75 µs for Chevrons,
which costs what the old halftone did, and about 200 µs for Rings. None has been timed on a board.

## Settings as built

S1 has four rows on each of two pages. Each row keeps its action and live value from the older
panel; the rules, index, label and smaller icon follow the selected S1 layout, except that a
rule between two rows spans the wider of them (`DECISIONS.md` 30). Row names are
Martian Mono ExtraBold 20, and the values Martian Mono Bold 20 (the 2026-09-30 update). The
backdrop is a barcode down each side ("Backdrops as built"), which on the panel keeps to the bars
that end within 55 px of its sides, clear of the widest rows. It stands still. A changing value
damages only its row. The panel stands whole and still behind the slab that brings it, and so do
its two pages ("Motion in cuts, as built"); before 2026-12-25 they slid, a redraw of the whole
panel that took about 40 ms a frame on the board
(`docs/logs/display/settings-halftone-2026-10-04/`), and the rows built in over 420 ms.

D3 puts the offset, zone, brightness, timeout and replay selection on a violet field with black
text. Since the 2026-09-30 update the selected values are Martian Mono ExtraBold at their Mono
sizes (offset 51, zone 37, brightness 54, timeout and always-on 43, GOOD 36, a demonstrated
failure 25), centred by ink as before; the offset's lower neighbour is Hanken Grotesk Light 18,
and every other line keeps its Mono face. A zone's name or identifier too long for the slab
scrolls, clipped to the slab less its 13 px padding: it holds 1.2 s at its start, runs to its
end at 40 px/s, holds, and runs back, the two lines on one cycle (owner, 2026-09-30). The
widest names, `BAHIA BANDERAS`, `PORT-AU-PRINCE` and `DUMONTDURVILLE`, overhang by about 36
px, and the 30-character identifiers overhang too. A run redraws only the two lines; `ui-sim
--record zone-scroll` shows it. A simulated replay failure has an orange field and a DEMO label. The device page shows
the state of the position, compass, radio and battery first, in words (user stories, 2026-12-24);
satellites, power and version follow as it scrolls, then the
bundled zone-data attribution, SOUND, REPLAY START-UP and CLEAR SETTINGS. The clear confirmation is
the deliberate slide, in orange. The routes, saves, cancel and cover behavior are unchanged. Host stills are
`panel-rest`, `panel-end`, `settings-brightness`, `settings-timeout`, `picker-offset`,
`picker-zone`, `panel-device`, `panel-device-end`, `replay-chooser` and
`replay-chooser-magnet` from the `render` example. `screen-captures/settings.gif` records the
settings scene from `ui-sim`. On-target draw times are in
`docs/logs/display/settings-draw-2026-09-26.md`. Legibility and touch have not yet been checked
on the physical panel.

## Group and pairing as built

The screens are `crates/octowhere-ui/src/ui/group/`. GROUP and NAME replace GNSS and BATTERY
on the panel's second page: GROUP shows `NN MEMBERS` in white or `NO GROUP` in gray, and NAME
the name in violet with the NAME glyph. The rows keep the panel's own geometry, whose middle
rows are wider than the hand-off's concept of the page. Each group screen builds a list of what
it draws each step, and a step damages only the items that differ, so a countdown repaints its
digits and a scroll its rows. The backdrop is the linked nodes
of "Backdrops as built". The firmware publishes what the
screens show (`group::view`): this device's name and address, the stored group's members, when
each was last heard directly and when its position was observed, the radio's state at boot,
the pairing under way and a founder's wait. The screens ask the mesh through
`Request`, and `octowhere_ui_script::sim` stands in for the mesh on the host. Where the build
interpreted the two hand-offs:

- **No names before the code.** Announcements carry only keys and addresses (owner), so a
  device found shows its address, its last four digits in 40 px, and the code screens name the
  other device by its address. The adding device learns the joining device's name with its
  confirmation, and the joining device learns the adding device's with the group.
- **Phases.** Exchanging keys over the air takes up to 30 s and shows PREPARING. The adding
  device stores the member when the last part is acknowledged, so its phase after the transfer
  is STORING / WRITING MEMBER, where the render has WAITING / FINAL REPLY PENDING. The joining
  device shows STORING / WRITING MEMBERSHIP, then WAITING / FINAL REPLY PENDING until the last
  word comes.
- **Commit order**, which the hand-off asked for. The joining device stores the group, then
  acknowledges the last part; the adding device stores the member on that acknowledgement,
  then says so. If that acknowledgement is lost, the adding device has not stored the member
  and shows CHECK MEMBER / YOUR GROUP REMAINS STORED; the member reaches its table later
  through member records. The joining device shows GROUP STORED / PEER RECEIPT NOT CONFIRMED.
  A device founding a group has no group yet in that case: it waits, below.
- **CANCEL** sends the cancel and stays to show what the mesh reports, normally CANCELLED,
  rather than going straight back to the group: the mesh may already be storing. While it
  stores, the top button is left out, since the mesh can no longer cancel.
- **Returning.** Both sides show RESTORED when the group still held the joining device as a
  member. Otherwise the joining side shows the GROUP OF TWO form of JOINED whenever the group it
  joined has two members.
- **Not shown.** JOIN never shows GROUP FULL: the protocol has no capacity rejection for the
  joining device.
- **Outcomes without a render.** A failed key check (KEY CHECK FAILED) and an unusable group
  (TRANSFER FAILED) are red. Contact lost before the transfer says KEY EXCHANGE DID NOT FINISH.
  The other device's reported mismatch shows PEER DECLINED, as the paired render has it; its
  timeout shows TIME EXPIRED and its failed store SAVE FAILED. The mesh's refusals show IN A
  GROUP and UNAVAILABLE (no random source), and, added with the mesh's removals (2026-10-03)
  and drawn on IN A GROUP's layout without a render, REMOVING in orange: A MEMBER IS BEING
  REMOVED / ADD ONCE THE KEY HAS CHANGED, for an ADD while a removal is under way. Since the
  2026-10-05 hand-off it has BACK to the group and VIEW REQUEST for its action, which opens the
  removal the refusal names, by its new key, as REMOVE's does: never one that came since. It is
  checked as it is tapped; a request no longer listed leaves the refusal up with VIEW REQUEST
  unavailable and THE REQUEST IS NO LONGER LISTED in its first line.
- **NO RADIO** shows when START is tapped without a radio. Leaving first checks the radio
  before it erases anything.
- **Keyboard.** SAVE returns to where the keyboard opened once the write lands, and an
  unchanged name returns without a write; the fixtures' NAME SAVED and ORIGINAL KEPT lines are
  not shown. While saving the line under the keys says SAVING, a blank name A NAME NEEDS A
  CHARACTER and a seventeenth character 16/16 / NAME IS FULL. An empty draft shows the caret at
  the centre. The middle letter row's half-pixel left edges are rounded up, to 58 + 39 n.
- **Ages.** `08S` under a minute, `05M 20S` under ten, `40M` under an hour, `02H 15M` under a
  day and `03D` after. DIRECT is blue while the member was heard within seven rounds (315 s).
  A member added while its adding device had no UTC shows JOINED TIME UNKNOWN.
- **Members.** The list settles on whole rows after a drag. Its footer counts rows from 1,
  this device included.
- **Names in explanations** (MY NAME, GROUP CREATED) are in Hanken Grotesk Light, as the
  renders have them; Sans Light now carries all printable ASCII so that case shows.
- **Timeout.** A pairing holds the screen awake from START to its end. A cover and either
  power key press cancel it first.
- **Spacing** (2026-10-03). The group screen's count, card and buttons are 18 px apart, and
  every button without a note under its label centres the label by its ink, where the pairing
  hand-off set it 13 px high. REMOVE and its UNAVAILABLE keep their places as a block.
- **The status glyph** stays at the top right of the 2026-10-03 screens, where their renders
  leave it out, since every other group screen has one: the wait's orange on CHECK MEMBER, GROUP PENDING and END CURRENT WAIT?, and the fault's red on NO
  RADIO and SAVE FAILED.
- **MEMBERS** shows two whole rows, y 194 to 406, under its count at y 168, with a rule
  closing the list at y 406 (the 2026-10-05 hand-off). A row's own layout is the pairing
  hand-off's. REFRESH DEVICES is retired with its screens and its events (owner, 2026-10-05;
  `design/DECISIONS.md` 34), and nothing replaces the strip. Events live in RAM, so no refresh
  record outlives the update that removed them.
- **A founder's wait.** The hub shows GROUP PENDING with the device it waits for and the time
  left, and its PAIR asks END CURRENT WAIT? first, which BACK leaves. The wait ends only when a
  new pairing actually starts. CHECK MEMBER counts down, says STORING THE GROUP once the
  joining device is heard, and GROUP STORED once the write lands. If the write fails it shows
  SAVE FAILED in red and tries again every 10 s while the ten minutes last. An ended wait shows
  its outcome on the hub once, GROUP STORED or NO GROUP / WAIT ENDED / NOTHING HEARD, and VIEW
  GROUP goes on to the hub as it now is.

Host stills of every state are in the `render` example, named after the hand-offs' renders
where they match, and the atlas's GROUP + NAME, PAIRING and RECOVERY sections. The boards' own
framebuffers through a pairing, a rename and a cover are in
`docs/logs/lora/pairing-screens-2026-10-02/`. Typing on the 39 px keys with a finger is
accurate and responsive (owner, 2026-10-02). Nobody has judged legibility on the panel yet.

Changed since (user stories, 2026-12-24; [`DECISIONS.md`](design/DECISIONS.md) 39 to 42; the design has not seen it):

- **The member list** puts whoever this device had news of least lately first, by a packet or a
  passed-on position, those never heard from before all, and this device last. The order holds while the
  list shows, so no row moves from under a finger. Its caption counts who was heard, as the member
  face does, and each row gives the member's distance and compass point where both positions are known.
- **A member's page** has MESSAGE, which opens the drawer to write to it, and FIND, which goes to the
  member face with it selected and is unavailable without a position. REMOVE is smaller, under them.
- **Four digits.** The joining device shows the last four digits of its address in 50 px, as the
  adding device lists them.
- **ADD ANOTHER** over VIEW GROUP, once a member is added and while the group has room.
- **Removed.** While the node says another member removed this device, the group screen reads
  REMOVED / BY its name, and its card LEAVE THE OLD GROUP.
- **Leaving** says that the others are told by radio, since they free the member's entry once they
  hear its gone record.

Changed since (second walk of the user stories, 2026-12-25;
[`DECISIONS.md`](design/DECISIONS.md) 50; the design has not seen it):

- **BACK from the member list** returns to the member face when ALL MEMBERS opened it there.
- **Leaving without a radio** says that there is none to tell the others, who still list it.
- **A pairing** that SHOW WHERE or a message's sender leads away from is cancelled, as by a cover.
- **A mismatch the other user reported** ends in CODES DIFFER in `RED`, as this user's own does, and
  not in PEER DECLINED ([`DECISIONS.md`](design/DECISIONS.md) 51).
- **A finished pairing** has HOLD POWER KEY TO CALL FOR HELP at its foot in place of COVER RETURNS TO
  CLOCK (51). GROUP STORED keeps the old line, since nobody has confirmed that group yet.
- **COMPASS in the settings** asks START AGAIN? on a page laid out like these before it forgets a
  finished calibration (51). One that is not finished starts again at once.

## Events as built

The 2026-10-04 hand-off's Events drawer is `crates/octowhere-ui/src/ui/drawer/`, over the
events in `ui/events.rs`. An upward drag on a face opens it and a pull down from the top of its
list closes it. Its list, details, management page, toasts and unread arc follow the hand-off's
geometry, measured on its targets (`examples/render/events.rs` renders them, named after the
targets). The Messages root beside it is the inbox ("Messages as built"). The
backdrop is a log's lines, and the Messages root's a radio's rings ("Backdrops as built"), both kept
2 px clear of every text's ink. Where the build chose what the hand-off left open:

- **Capacity** (the 2026-10-05 hand-off). Events live in RAM and a restart loses them. Live
  events are kept by the state they show and never dropped: a GNSS incident under way, a
  removal the mesh shows, this device's own removal while the mesh says so, and a conversation
  with unread messages. Only settled events are history, at most 16; a new one takes the place
  of the oldest, a read one first. So the drawer can list more than 16, up to 16 + 4 + 64, and
  its counts, scroll and unread arc follow all of them. A live event cannot be dismissed or
  cleared, since its state would bring it back; it is history once that state ends, keeping
  its id, so an open detail and the list's scroll anchor stay with it. A conversation's event
  holds only its thread, counts and newest message's number; the bodies stay in the message
  store. The list takes 4,208 bytes, against 1,704 before. The inbox and the conversations'
  events hold 64 each, the group and every member and as many devices again that held their
  ids; the inbox lists every conversation with unread messages before any without. Only a
  65th conversation with unread messages, which needs 31 members replaced within a day, waits
  untold and unlisted until an older one is read; the unread arc and the inbox's count include
  it throughout.
- **One event each.** A GNSS incident runs from the module stopping to its answering again.
  The user is told of a new incident, its escalation to a fault and the module answering
  again: each marks the event unread, moves it to the top, and shows a toast. The second and
  third resets update the incident quietly.
- **Order.** Calls for help first, then running operations, then the latest told-of change first.
- **GNSS.** The GNSS task's own recovery drives it: RECOVERING when it finds the module stuck (8
  failed reads, or 10 s without NMEA) and resets it, at most once a minute; GNSS FAULT once
  three resets have each been followed by the module being found stuck again; RESPONDING when
  NMEA returns, fix or not. LAST RESPONSE and LAST FIX are the task's own times. A debugger
  halting the core for 10 s looks the same to the task, and starts an incident.
- **Toasts.** One at a time, 5 s untouched, but a call for help's until touched ("Help as built"). A newer one replaces it and keeps the rest the first
  woke the screen from, to return to. One that comes while a finger is down waits for the lift.
  None shows during the start-up, the power-off, or while the drawer is open, whose list shows
  the event, but for a call for help. Any touch off the toast ends it and keeps the screen awake; a tap on it opens its
  event's detail. The compact toast shows while the name's keyboard shows. The 600 ms typing
  pause the hand-off proposed is not built. The toast's inside is black, where the render lets
  the face's halftone show through.
- **Read.** Opening a detail reads its event; a toast timing out reads nothing. MARK ALL READ
  reads events alone, while there are no messages. The unread arc shows while any event is
  unread, over the faces, the panel's screens and the always-on face, and not in the drawer.

Changed since (user stories, 2026-12-24; [`DECISIONS.md`](design/DECISIONS.md) 39 to 42; the design has not seen it):

- **The arc is orange** while a removal another member asked for waits for its switch, read or not,
  and while the notice that this device was removed is unread. It is white for anything else unread.
  The always-on face shows the same.
- **A member joined or left** is an event of its own. One this device added or that a removal took
  is not told of, nor are the members that were there before this device joined.
- **The battery** at 20 % and at 10 % off USB power is one event, told of once a level until it has
  charged 5 % past it.
- **A private message whose fate comes late** is an event: that it reached its recipient's device
  after two minutes or more, or that it was dropped without word of that.
- **A restart after a crash** ([`DECISIONS.md`](design/DECISIONS.md) 49) is told of once, on the
  start that followed it, after the clock has built up. It is history from the start, so it can be
  dismissed. Its detail gives the cause, how long the device had run and how many crashes there
  have been. A hang names what stopped first, and says HANG alone where everything stopped within a
  second, which does not tell.

Changed since (second walk of the user stories, 2026-12-25;
[`DECISIONS.md`](design/DECISIONS.md) 50; the design has not seen it):

- **A touch that comes with a toast** was meant for what lay there before. For the toast's first
  333 ms a touch neither ends nor opens it, and goes where it would have gone.
- **A touch that begins on a toast** is the toast's alone: a drag from it ends it, and moves nothing
  under it, such as a slide the toast covers.
- **A call for help** shows over the drawer too, as the compact toast.

## Messages as built

The 2026-10-04 hand-off's messages are `crates/octowhere-ui/src/ui/drawer/messages.rs`, the
Messages root and the screens it opens: a conversation, SEND TO, the draft on the keyboard and
its review. They follow the hand-off's geometry, taken from its renderer
(`examples/render/messages.rs` renders them, named after the targets). The node keeps what the
screens show of the messages (`MessagesView` in `octowhere-node`'s `view`, kept by its `inbox`),
and the firmware lends the stage a copy in PSRAM. Where the build chose what the hand-off left
open:

- **What shows.** Every message this device can read: its own, the group's, and those to it,
  for as long as the store holds them. A conversation is the group's, or this device's with one
  member's device. The node tags each message with the other member's device and name as it
  took the message, so a device paired in at the id a removed member freed starts a
  conversation of its own and is never shown as the writer of the removed member's messages
  (owner, 2026-10-04).
- **How far a message has gone.** NOT SENT YET until a packet of this device's carries it, SENT, NOT
  CONFIRMED once one has (SENT, NO CONFIRMATION FOR GROUP for the group's), PASSED ON, NOT CONFIRMED
  or REACHED AT LEAST ONE MEMBER once another member's packet has, and REACHED its recipient's DEVICE
  once that acknowledged it, which only a private message is. A message to someone in reach of its
  origin is never relayed, since the origin's own packet reached everyone it would be relayed
  to, so it can go from SENT straight to REACHED. Another member's message is RECEIVED. Since the mesh
  contends for the channel (2026-10-05), each step comes within about a second in reach, where
  each waited for the sender's slot before: NOT SENT YET shows only for a moment.
- **After a restart.** Messages that come back from another member are not news: they are
  never told of again. The node stores how far each member's messages had been read, so those not
  read before the restart come back unread. This device's own say SENT BEFORE THIS DEVICE STARTED.
- **Order.** Conversations newest first, and a conversation's messages newest first, as the
  fixtures have them. Scrolled down, a conversation keeps the message at the top in place as
  newer ones come.
- **Read.** A message counts as read once its whole row has shown in its open conversation for
  a second. One too tall for the conversation to show whole counts once every line of its body
  has shown whole for a second, where the row's edge shrinking puts it (the 2026-10-05
  hand-off). Lines already read stay read while the device runs, closing the drawer included;
  they are kept by the bytes of the text they held, so a rewrap cannot carry them to text that
  has not shown. Up to 16 such messages are held read in part, 24 bytes each; past that a
  message's lines are not recorded and it stays unread. Reading stops, and each row's and
  line's second starts again, while the screen dims or rests or the power-off covers the
  drawer. Opening the inbox, an event or a toast reads nothing. The node keeps the read state.
- **Events.** One event a conversation while it has unread messages. A newer message marks it
  unread, moves it to the top and shows a toast; reading the messages reads it. Opening it opens
  the conversation. MARK ALL READ reads events only, and the management page says so: messages
  stay unread, and the unread arc with them.
- **Toast.** MESSAGE and the conversation's name, then "New private message.", or for the group
  "New message from" its sender. Never the words. A tap opens the conversation.
- **Drafts.** One at a time. CANCEL, and closing the drawer, keep it until it is sent; WRITE to
  the same conversation takes it up again, and WRITE to another starts afresh and drops it.
  REVIEW is unavailable while the draft is blank, and SEND sends once and opens the
  conversation. The review leaves out the hand-off's "Send waits for your radio slot." under the
  character count, with nothing in its place (owner, 2026-10-05; `design/DECISIONS.md` 32).
- **Whom a draft goes to** (the 2026-10-05 hand-off). The keyboard and the review name the
  recipient by its whole name, case kept, and under it PRIVATE, its id and its device's
  fingerprint, so two members of one name are told apart; the group's say GROUP and ALL
  MEMBERS / GROUP. A draft is bound to the device it was written to, not the id: a rename
  changes the name shown, and SEND names the device to the node, which sends nothing if the id
  holds another device by then. A recipient removed while the draft shows keeps the draft; the
  line reads REMOVED and the fingerprint, in gray, and the review's SEND is unavailable, with
  "Recipient is no longer a member." in the caption's place. The private review's caption is
  PRIVATE MESSAGE, and the group's keeps TO ALL MEMBERS.
- **Wrapping.** A message's body breaks at spaces within 250 px, and inside a word too long for
  a line; rows grow to hold it, and it is never cut. An inbox preview is cut with an ellipsis at
  270 px.
- **Names.** In capitals, in Martian Mono ExtraBold and Martian Mono, except the recipient's
  whole name on the keyboard, the review and an ended conversation, which keeps its case. A
  title too wide at 26 px is cut with an ellipsis; the caption under it gives the member's id.
  A member's current name shows wherever its device is still a member, at any id.
- **A removed member** (the 2026-10-05 hand-off). A conversation ends when its id no longer
  holds its device, by a removal or by leaving the group. Its title reads PRIVATE, with the
  name the device had and REMOVED / its fingerprint under it; its messages stay readable and
  scroll between y 142 and 370, above "Recipient is no longer a member." and an unavailable
  WRITE. A device given the id later has a conversation of its own. Its messages' sender, there
  and in the group's conversation, reads its name and / REMOVED, in gray, in capitals as every
  sender is, where the hand-off's render keeps the name's case.

Changed since (user stories, 2026-12-24; [`DECISIONS.md`](design/DECISIONS.md) 39 to 42; the design has not seen it):

- **WRITE** opens a list of seven phrases with TYPE A MESSAGE above them. A phrase goes straight to
  the review, so a message takes three taps from its conversation.
- **While writing,** a toast is compact and keys do not end it, and the review shows a message that
  came since the draft was begun.
- **A conversation opens** at its oldest unread message.
- **A tap on a member's message** goes to that member on the member face.
- **Without a radio,** WRITE and SEND are unavailable, with NO RADIO / NOTHING CAN BE SENT.
- **A message that took a minute or more** to arrive says in its toast when it was written, in
  `ORANGE`: `WRITTEN 40M AGO / TAP TO OPEN` ([`DECISIONS.md`](design/DECISIONS.md) 50).

## Removal as built

The 2026-10-04 hand-off's removal and rekey screens are `crates/octowhere-ui/src/ui/drawer/removals.rs`,
in the drawer, and in the group screens (`ui/group/mod.rs`): REMOVE's confirmation, this device's
request under way, a member awaiting its switch, and why REMOVE cannot go ahead. They follow the
hand-off's geometry, taken from its renderer (`examples/render/removals.rs` renders them, named
after the targets). The node shows the removals as `RemovalsView` in `octowhere-node`'s `view`:
the removal under way, or the last this device switched to or declined; a rival of it that
lost; and the notice that this device was removed. Where the build chose what the hand-off left
open:

- **Identity.** A request is named by its new key's fingerprint, and its target by its device's:
  the first eight bytes of SHA-256 over the device's public key, which the key message carries.
  REMOVE asks to remove the device at an id, and the node refuses if the id holds another device
  by then. A decline names its request by the key.
- **REMOVE.** Opens the slide, or says why it cannot: no radio, or another removal under way,
  with VIEW REQUEST to it, the one under way when REMOVE was tapped, by its new key. The node
  answers every request: started, or why not (no timebase, a removal under way, which it names,
  the id holds another device, its key messages' sequence numbers not stored, no random
  source). Once the slide is done, back and CANCEL do nothing until the answer
  comes. Started, the screen is REMOVING, which counts down.
- **Countdown.** The switch's time on the node's timebase. Without one it reads UNAVAILABLE, and
  nothing estimates it. The rail under this device's own countdown is the time since the request
  out of the time to its switch.
- **Events.** One event per request, by its key, from the request to its outcome. Another
  member's request is told of when it comes and when this device switches to it; the countdown
  changes quietly. This device's own begins read, and is told of when its switch comes. An event cannot be dismissed or cleared while
  its request waits for its switch, or while it can be declined. Being removed is an event of its
  own, told once.
- **Declining.** Before the switch, until it. After it, until a day after this device's switch,
  from the undo the node stores; the node marks it ended when the day is up. Never this device's
  own request. A later removal replacing it ends it too, and says so. After a restart, a switch
  that can still be declined shows again once the node has a timebase, as a new event, since
  events live in RAM.
- **The decline's slide.** Revalidated every step against the request as it is. A switch under
  the confirmation starts the slide again and changes the text to what declining costs after
  it, so a slide begun before the switch cannot finish after it. A request that can no longer be
  declined goes back to its detail. Both slides keep the leave slider's rules: a drag that
  starts on the handle, 90 % of the travel, and four cuts back.
- **Rivals.** While the node shows a losing rival beside the winner, either one's event opens
  TWO REQUESTS, the winner first and the one opened selected. A tap selects a row, and VIEW
  REQUEST opens it.
- **Removed.** CLOSE goes back to the Events list, and LEAVE GROUP opens the group screens' leave
  confirmation. Nothing leaves on its own.
- **Pending member.** A member a removal under way will remove shows the 08 layout in place of
  its detail, and VIEW REQUEST opens the drawer at the request. Other members keep the detail
  the pairing round designed, with REMOVE in orange.
- **Without renders.** DETAILS (the device's and the request's fingerprints in full, and the
  switch), DECLINED HERE, a losing rival's detail, REMOVE UNAVAILABLE, and the removal events'
  rows and toasts. They are in the same style; the atlas's REMOVAL AND REKEY row has them.
- **Long names.** A sentence that a long name would run off the glass names nobody instead
  ("The member was removed from this group."). Titles, captions and the events' rows and
  toasts are cut with an ellipsis, and the removed member's name in large type drops from
  35 px to 28 px before it is cut.
- **Captions.** The drawer's 12 px caption under every title, where the removal renders set it
  at 11 px.
- **Host.** The scripted mesh (`octowhere_ui_script::sim`) runs a removal with an eight-minute
  switch and a day to decline.

Changed since (user stories, 2026-12-24; [`DECISIONS.md`](design/DECISIONS.md) 39 to 42; the design has not seen it):

- **Declining** is headed YOU MAY LOSE THE OTHERS, before the switch and after it.
- **REMOVE's confirmation** says that it takes effect in some minutes and cannot be undone, and that
  others can decline for themselves.
- **This device's request that lost** to another says so on the screen that counted it down, and that
  it can be made again once the other is over ([`DECISIONS.md`](design/DECISIONS.md) 50).
- **Having been removed** is stored with the group, so a restart brings the notice back until this
  device leaves.

## Member face as built

The 2026-10-04 hand-off's spatial member face is `crates/octowhere-ui/src/ui/members.rs`, the
third face in the pager's ring, after the compass. It follows the hand-off's geometry, measured
on its targets (`examples/render/members.rs` renders them, named after the targets). Where the
build chose what the hand-off left open:

- **True heading.** The compass's magnetic heading plus the declination where the device last
  had a fix, in the clock's year, from the World Magnetic Model 2025 (`declination` in
  `octowhere-motion`). It counts only while the compass is calibrated, not held near upright
  and not disturbed, and the clock is trusted. Otherwise the face is NORTH UP / NO HEADING. The
  model holds from 2025 to 2030 and gives nothing within 0.1° of a pole; after 2030 the face
  stays north up until the model is updated. The heading moves in whole degrees and holds until
  the reading is 0.75° from it, so a device at rest does not flicker between two.
- **Own position.** The current fix's. Without one the face shows NO OWN FIX, with the
  selected member's last coordinates and their age, and no nodes or distances. It never stands
  an old position of its own in.
- **Members' positions.** Each member's newest, until the protocol's table would drop it,
  4,095 s (68 min) after it was observed. One received while this device had no UTC shows its
  age as `--`, and UNKNOWN in the middle.
- **Freshness glyph.** The solid square under 5 minutes, the hourglass after: the hand-off's
  proposal, taken as it stands.
- **Selection.** The freshest position first, then whichever member was chosen while it has a
  position, kept by its device, so a device given the id later is not taken for it. A tap
  within 160 px of the centre, inside the rim labels, or on the coordinates' box, selects the
  next member by id. Nodes are not touch targets.
- **Crowding** (the 2026-10-05 hand-off). Members whose rim labels would come within 6 px of
  each other's ink are drawn as a sector: a 1 px arc at radius 205 over the least arc that holds
  their bearings, across north where that is shorter, with a radial mark at each end, and
  across it at radius 174 their count and their ages' youngest and oldest, `08 PEERS /
  23S-07M`, in `GRAY`. An age this device cannot tell makes it `23S-07M / UNKNOWN`, or AGE
  UNKNOWN. Members at one bearing are a sector of a single mark. The selected member keeps its
  own node and label at its exact bearing, and the members crowding it make its sector, whose
  arc is `LIME`, with no summary on the rim and `SECTOR +07 / 11S-18M` under the middle, its
  count and ages leaving the selected member out. The labels' ink is measured as it runs along
  its circle; the neighbours that overlap most merge first, and a member with room keeps its
  own node. Only the members' angles relative to each other decide it, so turning the face
  never regroups it. The forward tick hides under a sector as under a node.
- **Distance.** Whole metres below a kilometre, kilometres to a tenth below 100 km and whole
  kilometres beyond, the figure shrinking from 39 px to fit 100 px. The name shrinks from 25 px
  to 14 px to fit the left column, and is cut short past that.
- **Direct contact.** NEVER, in `GRAY`, for a member this device has not heard itself.
- **Without a group.** The no-positions layout, with NO GROUP, whether this device has a fix, and
  PAIR, which opens the group screen. VIEW MEMBERS and PAIR open their screens over the panel, as the drawer's
  VIEW MEMBERS does.
- **N.** `LIME` in both orientations, where true north lies on screen.
- **Motion.** Sampled every 20 ms while the face shows, as for the compass. Turning the device
  counts as use for the timeout.
- **Cost.** A heading change turns the grid and every node, so each degree of turn redraws the
  whole face. A still face redraws only the ages that change. On a board, a still ring stepped
  and drew in about 2 ms (`docs/logs/display/members-2026-10-04/`), and the full redraw took 82
  to 99 ms (`docs/logs/display/runtime-screens-2026-10-04/`). Its lines and arcs were made
  cheaper on 2026-12-25, which no board has timed yet.

Changed since (user stories, 2026-12-24; [`DECISIONS.md`](design/DECISIONS.md) 39 to 42; the design has not seen it):

- **The member followed stays** once its position is older than 68 minutes, in orange as LAST KNOWN
  with its age, until another is chosen. Only the selected member is kept so.
- **The arrow** in the middle points at the selected member. It is hollow, and the distance gray,
  once the position is 5 minutes old.
- **The line under the title** counts the others there was news of in the last 5 minutes, `ALL 7
  HEARD / 5 MIN` or `5 OF 7 HEARD / 5 MIN`. NO RADIO / NOTHING IS SENT in red takes its place, or
  REMOVED BY and a name in orange.
- **Without a heading** the face says why: the calibration's percentage, held upright, interference,
  no position or date for the declination, or a stopped sensor.
- **Without a fix** it shows the satellites in use and in view beside MOVE TO OPEN SKY.
- **ALL MEMBERS,** under the middle, opens the member list. It takes its taps before the middle does.
- **A cover** goes to the clock face.

Changed since (second walk of the user stories, 2026-12-25;
[`DECISIONS.md`](design/DECISIONS.md) 50; the design has not seen it):

- **The line that says who calls for help** is a touch target, marked ` >`. It selects the caller where
  their position is known, and for this device's own call opens the help page.
- **With every position past 68 minutes,** the newest shows as LAST KNOWN. NO POSITIONS is for a group
  whose members' positions were never known.
- **A GNSS receiver that does not answer** is named in place of MOVE TO OPEN SKY, in `RED`.
- **A name cut short** ends in an ellipsis.
- **Without a heading,** and with members on the ring, what brings the heading back takes the title's
  place in 20 px, such as TURN ALL WAYS 035%, over NO DIRECTION / NORTH UP. The members not selected
  are `GRAY` ([`DECISIONS.md`](design/DECISIONS.md) 51).
- **Within 15 m** of the selected member, by a position under 5 minutes old, two rings take the
  arrow's place and CLOSE / LOOK AROUND that of this device's own fix (51).

## The compass's states and changes, as built

The compass's original specification was removed once it was built, so this section is the
record of its states and of what happens between them. The layout is in the clock face spec's
"Compass changes"; the entry, swipe-out and heading-arrival motion is in the animation addendum.
The captures `compass-calibrating`, `compass-heading`, `compass-interference`,
`compass-hold-level` and `compass-no-data` show the five states. The `ui-sim` scene
`compass-states` plays a change of each kind below, and
`context/screen-captures/compass-states.gif` is its recording.

### States

Listed in precedence order: the first whose condition holds is shown.

| State | Condition | Dial | Icon | Caption | State line | Slab | Readout | Tilt line |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| NO DATA | the motion sensors have not yet given an orientation | none | no-data glyph, `RED` | `COMPASS`, `GRAY` | none | `RED` | `NO DATA` | none |
| INTERFERENCE | a heading, and the field is disturbed | turned to the heading | interference glyph, `ORANGE` | `MAGNETIC`, `GRAY` | `INTERFERENCE`, Mono Bold 23 px `ORANGE` | `ORANGE` | degrees | shown |
| HEADING | a heading | turned to the heading | arrow, `BLUE` | `MAGNETIC`, `GRAY` | none | `WHITE` | degrees | shown |
| CALIBRATING | no heading, calibration under 100 % | none | open loop, `ORANGE` | `CALIBRATION`, `ORANGE` | `TURN ALL WAYS`, Mono Regular 20 px `GRAY` | `ORANGE` | percent | shown |
| HOLD LEVEL | no heading, calibrated | none | centred horizon, `WHITE` | `MAGNETIC`, `GRAY` | `HOLD LEVEL`, Mono Regular 20 px `GRAY` | `WHITE` | `---` | shown |

The slab, icon and caption never move or resize. The state line's space is kept when it is
empty. The readout and `---` are Martian Mono ExtraBold 86, and the caption Mono ExtraBold 18 (the
2026-09-30 update). The digits keep one place and the `°` or `%` centres on column 311, level
with the digits' top, so finishing a calibration moves nothing. `---` centres in the slab as
the handoff's text says, where its reference render draws it 12 px above the centre.

### What drives the states

The screens get a reading every 20 ms while the compass shows, and every 250 ms otherwise. The
motion task holds the two conditions that would otherwise flicker, before the screens see them.

- **Interference:** shown once the field's strength has been more than 35 % above or below the
  strength the calibration measured for 200 ms without a break, and cleared once it has been
  within 30 % for 1 s without a break. The fusion still stops using a field on the first
  reading more than 35 % off, and the heading carries on from the gyroscope, without magnetic
  correction.
- **Hold level:** the heading goes when the screen stands within about 11.5° of vertical,
  whichever edge or corner is up, at once, and comes back only past 15°. The dial lies in the
  screen's plane, so held upright it no longer matches directions on the ground.
- **Calibration:** the percentage rises as the device turns through orientations and never
  falls. A calibration is stored, at most every 10 minutes and once it has moved by 3 µT. After a
  restart the stored one is used once eight spaced samples in a row, over about 40° of turn, lie
  within 10 % of its sphere; until then a new one is worked out beside it, and 12 samples off the
  sphere drop the stored one. Only the panel's COMPASS cell restarts it, and that re-enters the compass page, so the
  page runs its entry rather than a change of state.
- **NO DATA:** shows at start-up until the first orientation, and again once a sensor has given
  nothing for 2 s, with MAGNETOMETER STOPPED or MOTION SENSOR STOPPED on the tilt line.

### Changes on the settled page

The round 3 spec's section 1 (`design/specs/DISPLAY-AND-MOTION-SPEC.md`)
specifies these, and they are built as it says. In short:

- **Slab wipe:** a new slab colour covers it from the top in four steps, 0, 20, 40 and 60 ms
  after the change, with the readout redrawn over both colours.
- **Icon rebuild:** the frame takes its new colour at once, and the new glyph builds a row
  every 30 ms.
- **State line:** a line that goes untypes right to left over 60 ms, and a new one types in over
  the next 120 ms, or over the first 120 ms if there was none. A changed caption retypes over
  120 ms.
- **Cuts:** a change into NO DATA is a single frame. On leaving NO DATA, the slab, readout
  and tilt take their new state in the first frame. The dial and readout go in the first frame
  when the heading goes, so no stale bearing shows.
- The dial sweeps as before when a heading arrives, except from a calibration, whose ring closes
  into it ("Motion in cuts, as built"). Back from HOLD LEVEL within 750 ms, the
  dial and icon show at once, and only the state line and slab change.
- A change that arrives while another runs starts from the state shown.

A digit change in the readout or the tilt line always happens in one frame, whatever the
state.

A change of state redraws only the parts that changed, a step at a time: the rows of the slab
the wipe covers, the icon's rows, and the state line's band. None of these frames has been
measured on the device.

## Motion in cuts, as built

Built 2026-12-24 and 25, after the motion of Bungie's Marathon (`design/DECISIONS.md` 43 to 45 and 47),
and run on the host only. The style is taken and nothing of Marathon's is copied. Every sequence here is a row of
hard cuts on one grid: each picture stays for 33.3 ms (`motion::STEP`), two of the device's frames
at best, with no fade and no easing between them. A picture depends on the step alone, so a late
frame skips a picture rather than stretching the sequence.

- **A change of page** (`ui/motion/wipe.rs`). The faces no longer slide. A slab in the next page's
  colour, `DEEP_BLUE` for the compass, `LIME` for the clock and `PURPLE` for the members, crosses
  the glass with its edge under the finger, and the next page stands behind it. Let go, it finishes
  in five cuts, or draws back in three. A touch while it finishes takes hold of it again. Both
  faces keep their accents whole while it crosses, and the scatter holds its breath.
- **Settings, the drawer, and the pages of each** cross behind the same slab, in the same five cuts
  or three, and nothing slides any more. Settings come down from the top in `VIOLET`, and their
  two pages change sideways in it. The drawer comes up from the bottom in `WHITE`, and Events and
  Messages change in it. Closing either, the slab has the colour of the face it goes back to. The
  two pages of each are a row that stops at its ends, not a ring (`ui/pager.rs`), and
  `ui/stage/surface.rs` works out what stands on each side of a slab.
- **Opening a setting** (`ui/motion/notice.rs`). The tapped row turns `VIOLET` with its text
  knocked out, floods the panel from where it is, and the screen shows inverted for a cut and as
  itself after 167 ms. Going back to the panel shows it at once, with the row flickering in
  `VIOLET` for 133 ms, so that the eye finds where it was. A box on the member face opens its
  screen the same way.
- **Going on from there.** In the group's screens, the drawer and the pages a setting leads to, a
  tap that goes on to another screen floods the panel from the rows about the finger, on black,
  since what was tapped has gone: a band at once, most of the panel at 33 ms, all of it at 67, the
  new screen inverted at 100 and as itself at 133. It is `VIOLET`, or an event's own colour, and a
  `RED` event opens at once. Whether a tap goes on is read from how far in each screen is
  (`Flow::level`, `Child::level`). Going back shows what it leads to at once, and in the drawer
  the row of the event or conversation flickers, as in the settings.
- **The clock's build** (`ui/motion/build.rs`). On waking to the clock and as the start-up hands
  over to it, tall bars stand where the big digits will be (0 to 133 ms), hold until 167, and snap
  down into them, the middle last, by 300. The parts show as outlines at 300 and as themselves at
  333, and the small text fills in cell by cell until 500. The gauge then builds as before. It
  does not run on a change of page (owner), nor with the clock stopped, which is a fault. A
  minute that turns meanwhile shows in one frame.
- **From the always-on face to the clock** (`ui/motion/rouse.rs`). The two faces' digits stand on
  the same pixels, so they hold still, at full level from the first cut, and the bars do not run.
  The always-on face's dim blocks light in the band's colour, spread along their rows at 33 ms,
  and close in columns about the minutes at 67 and 100, which are knocked out of them as they
  pass. The band is whole at 133, the icon shows from 167, and the small text fills in until 333.
  Without a zone the digits turn to dashes as the band closes, since the clock face withholds the
  time the always-on face shows in UTC.
- **To the always-on face.** Each screen leaves by its own shapes, its way in played backwards. The
  clock's band is whole about the minutes, then columns, spread blocks and the blocks alone, until
  167 ms, and its digits stand still from the first cut. The compass's dial runs out to long ticks
  and then to its ring, the slab breaks up as the digits come as outlines, and its blocks are lit
  in the slab's colour until 133; one still calibrating starts at the slab, since its ring is not
  whole. The members' ring closes over them and leaves the always-on face outside it, until 200.
  The settings go up behind their `VIOLET` slab and the drawer down behind its `WHITE` one, in the
  five cuts of a page change. The level stays until the last cut, then drops to the always-on
  face's, and the screen counts as resting from the first, so a wake goes ahead at once. From a
  clock that is stopped or cannot be read, a compass with a fault, the help page and the power-off
  confirmation it is one cut.
- **The other faces on waking.** The members open from the middle (`ui/motion/scan.rs`): a ring of
  `PURPLE` blocks grows to the glass's edge in 200 ms, with the face inside it from 100. The
  compass's ring stands whole and closes into the dial, as after a calibration; one still
  calibrating lands its blocks as far as it has come. NO DATA and interference show at once. From
  the always-on face the members' ring opens over it, and for the compass its blocks light, then
  close into the slab as its digits go to outlines, before the ring stands at 67 ms.
- **A notice arriving** (`ui/motion/notice.rs`). Guide lines at the toast's edges, a solid in its
  colour at 33 ms, outlines at 67, solid with its text knocked out from 100 to 300, outlines again,
  and the toast itself from 333. It takes no touch until then. A `RED` toast shows whole at once.
  One that has had its time goes the way it came, in three cuts: a solid outline, outlines, guide
  lines. A `RED` one, and one that woke the screen, just go, and a touch or another toast ends it.
- **A notice opening.** A tap on the toast floods the panel from it with its colour, `VIOLET` for a
  message, then turns the drawer's picture over for a cut, and leaves the drawer showing after
  167 ms. A `RED` one opens straight away.
- **A pairing stored on both devices** (`ui/motion/paired.rs`). A `LIME` field with a hatched tick,
  solid from 100 ms, inverted at 300, larger at 433, back at 567, black at 600, and the result
  from 667, whole at 833. It does not run for a device that waits for the other's confirmation, or
  for a pairing that failed. A sound that marks the result still comes with the result's state.
- **A pairing's code** lands as it comes to be compared: guide lines at its slab's edges, a bar from
  edge to edge, outlines, and the slab empty, each for a cut, and the screen with the code from
  133 ms. The six digits show only then, and never change.
- **Searching.** While the radio listens for a device, a light three blocks long runs along a row of
  fourteen, a block every 100 ms. It says no more than that the search is on.
- **What is let go short**, a slide's handle or the member list between rows, goes to its place in
  four cuts over 133 ms (`ui/ease.rs`), where it eased over 160.
- **The calibration's ring** (`ui/motion/ring.rs`). Thirty-six blocks round the glass's edge, inside
  radius 226, over the dim field. As many show as the percentage the calibration reports, and
  nothing else moves them. They land in clusters, each white for two cuts. On a heading the ring cuts between
  white blocks and long ticks that shorten into the dial, in five cuts, in place of the dial's
  sweep. Calibrated without a heading, the blocks flash and go. NO DATA and interference show at
  once.
- **What was given up for good** floods the panel from its slide in `ORANGE`: leaving the group,
  removing a member, declining a removal and clearing the settings. The rows of the slide are lit
  as it lets go, then the panel, and what came of it shows inverted for a cut and then as itself,
  after 133 ms. SEND does the same in `VIOLET` from its button.
- **Power off** (`ui/motion/shut.rs`). The slide's rows, then the whole panel in `ORANGE` with
  POWERING OFF in black until 300 ms, then it shuts like a tube: 120 rows, 24, a line, a dot,
  and dark. The board powers down after 467 ms, once the dark picture has shown.

Everything here but the slabs, a notice coming and going and the calibration's ring takes the whole
panel, over a screen that is already in place (`ui/stage/cut.rs`). A new contact ends them on that screen, and the
contact goes to it, except on the pairing's tick, where the first tap only shows the result. They
redraw the panel in full at each cut; the board's frame time for that has not been measured.

The `ui-sim` scene `motion` plays them (`--record motion <out>`), and `wake` each face waking from
the always-on face and from dark, `to-rest` each screen going to the always-on face, and `onward`
the start-up and what opens below the first screens.

## Start-up as built

The self-test, identity and card follow the 2026-09-26 hand-off
(`design/handoffs/IMPLEMENTATION-HANDOFF-CURRENT.md` §3.1–3.2), whose frame timings come from
its `renderer/concept/startup_s1_g17.py`. The fault screen and the behaviour around all of it
are section 2 of `design/specs/DISPLAY-AND-MOTION-SPEC.md`. The captures `startup-*` and the
recordings `startup.gif` and `startup-failed.gif`, also as `.mp4`, show it. Where the build
interpreted them:

- **Boot order.** The firmware loads its settings, starts the panel, and draws the self-test
  while the parts come up behind it. The panel is dark for the first 33 ms and at the
  stored level from then. The parts come up in cell order, and the clock, touch, motion and magnet
  checks run during the second the GNSS module needs to settle after its reset. The radio's
  check starts as GNSS's ends and takes about 2 ms. On the device the last cell decides about
  2.35 s after power-on.
- **The self-test opens in cuts** (2026-12-25): the list's first and last rules from edge to edge,
  then all of them and a bar where the title goes, then the screen, from 100 ms. A part decided
  sooner shows the screen at once.
- **A row that passes** turns `LIME`, whole and knocked out, then its right half, then its state
  alone, and shows as itself after 100 ms, where its glyph landed a row at a time over 120. When
  all have passed, the rows light together for the last 67 ms of the hold, and the identity's
  blocks take their place.
- **What passes.** A cell passes when its part's driver brings it up: the power controller's
  chip ID, the clock's registers read (a clock that holds no valid time still passes, and the
  clock face shows it as stopped), the touch controller's start-up, the IMU's mode set, and the
  magnetometer's first compensated sample. GNSS passes if the receiver accepts any command or
  a read of its output succeeds. The radio passes when it reads back the SX1272's version and
  takes its configuration; all zeros or all ones is no reply, and another version a reply not
  as expected. A part that fails is left out: the compass shows NO DATA without the IMU, the
  clock face shows NO DATA without the clock, a failed touch controller leaves the device
  without touch, and without the radio the device keeps its name and can leave its group.
- **Deadlines.** POWER 200 ms, CLOCK 200 ms, TOUCH 600 ms (its start-up waits 220 ms),
  MOTION 500 ms, MAGNET 500 ms, GNSS 1.5 s to answer and 4.5 s with a reset, RADIO 500 ms.
- **Seven parts in six rows** (2026-10-03). As the radio's check starts, the list scrolls up a
  row in the four cuts a list settles in, 133 ms, timed by the clock. Each row is as
  wide as where its middle is: 342 px across the middle four places, 302 px at either end,
  and in between as it moves. Its index, glyph, name and status move with its edges and keep
  their sizes. The status stays 13 px inside the row's right edge, as built from S1, where the
  render's renderer redrew it 8 px in and smaller. A failed part keeps the built hard cut, the
  NO DATA glyph and the red bar, where the render tints the part's glyph. If POWER failed, the
  list comes back once the radio has decided and shown its result for 200 ms. The counter
  counts every decided part, shown or not. The scroll damages only the list.
- **A demonstration's self-test** reads `DEMO, NOT A HARDWARE TEST` where a boot's reads its
  version.
- **Typography** is the 2026-10-01 update's: the parts' names in Martian Mono ExtraBold 18,
  their visible ink from (left + 82, row + 12); the title, indices, statuses and metadata keep
  their faces.
- **Colours.** The design's dim marks are tokens dimmed toward black (`chrome::shade`): the
  outlined title and unlit ticks are `LIME` at 34 %, the partly lit ticks 58 %, the opening's
  block rows 96, 82, 91 and 100 %, the registration marks `GRAY` at 32 % and their hairlines
  25 %; the scatter takes the halftone's purples, below. BOOT and the dim blocks behind the opening are
  `DEEP_BLUE`, `#000DF6`, the intro cinematic's blue, at full, 55 % and 10–18 % (owner).
- **BOOT** is set in Martian Mono ExtraBold at 38 px, turned a quarter clockwise, as the design
  has it (owner).
- **The opening's backdrop** of 185 dim blocks comes from a fixed sequence of the firmware's
  own, not Python's generator, so the blocks sit elsewhere at the same density.
- **The title** is Maratype at 112 px (2026-09-29 update), its pen on whole pixels, so its ink
  sits about a quarter pixel right of the design's `(33, 177)..(433, 289)`. Only its seven
  letters are embedded. Its outline is 2 px inside each glyph's edge, where the design's is
  1.55 px. A glyph types in by its outline's shade rising over 55 ms, which at 30 fps is one
  frame at part shade. Its partly lit frames show 2 px slices of the filled word.
- **The subtitle row** is V11's, as wide as the title's ink: the barcode's 20 bars widened to
  74 px, the square at x 115 with its octagonal hole and a dot that pulses once a second from
  dark on frame 22, the digits in 4 × 5 px modules, the GNSS symbol in 5 px modules, and the two
  lines of copy in Martian Mono Regular 18 with their ink from x 261 at tops 309 and 325 (the
  2026-10-01 update). The barcode takes what the 400 px row leaves after the copy's widest
  line, 172 px. After a failed boot the second line still reads `SELF TEST n/7 OK`, as the
  owner chose over `n/7 FAIL`, which is 194 px and would not fit. Its fractional edges are blended
  rather than rounded, and each row of set modules is one span, so no seam shows between them.
- **The barcode builds in** as the charging gauge's slices do (owner, 2026-10-01, after
  `DECISIONS.md` entry 24), where the design shows it whole from its frame: from frame 21 a
  solid as long as the bars closes in on their middle over 13 frames along the flight curve,
  three frames later a seed grows there for three frames and splits into the end bars, which fly
  out to their places over 13 frames, and each inner bar appears on the logo's frame nearest its
  place. The bars rest from frame 58, inside the frames the identity redraws whole.
- **The pluses** replace the ticks: 7 px arms, 1 px thick, 10 px out from the title's ink
  corners, at (23, 167) and (442, 298), with the ticks' flicker.
- **The scatter's gap** runs from row 163 to 340, clear of the taller title and row.
- **The registration marks' centres** are 2 × 2 squares, where the design has a 4 px diamond.
- **The pin** replaces the small logo: V11's round head, point and octagonal hole, at 1.17 px
  a unit from (437, 175), antialiased by an even-odd fill. The update's text puts its origin
  at (437, 212), but its renders and script place it at (437, 175), and the build follows them.
  Partly lit, it shows three 1 px stems, as the script has it.
- **The scatter** uses the firmware's generator, not the design's Python surrogate, with the
  design's two fields, facings and densities. The upper field turns by the design's 0.45 rad
  from frame 66 to 110, but in equal steps on every frame rather than five steps of 0.09
  (owner, 2026-10-01), so marks change a few at a time. The scatter is its own module
  (`ui::scatter`), with its grid origin, the band it stops short of and its colour as
  parameters, and one or more fields on that grid, each a circle and a seed with its own
  facing and density. Where fields overlap, the first to show a point gives its mark. A mark
  shows only if it lies wholly inside the glass. The owner wants it on more pages later. Its
  marks take the settings halftone's three purples by how dense the field is where they lie,
  the brightest from a chance of 0.71, where its densest tenth of marks sit (owner,
  2026-09-30), so it reads brighter than the single `PURPLE` at 27 % it had. A mark whose tone
  changes as the upper field turns redraws with the marks the turn moves.
- **Redraws.** Every identity frame before frame 67, when the pin settles, redraws in full.
  From then on a frame redraws only the scatter marks its turns move, the square's dot, and
  the UTC digits when the minute changes.
- **The card** shows the pin in place of the mark, 17.5 px a unit about the centre and 1.9 times
  that from frame 13, with the mark's cadence: striped, dark, lit, grown, then dark on lime. It
  has no tile frame or hatch. On its last frame, black in the design, the lime page shuts to a band
  44 px tall across the middle, where the clock's bars grow from (2026-12-25). The pin, and the row's square, are drawn as shapes symmetric
  about a centre line: solid spans for whole pixels, and 4 × 4 samples only where an edge
  crosses a pixel, as the design's 4× renders sample.
- **The title's coverage** is built once per start-up, filled and hollow, a few glyphs a frame
  over the opening, and freed when the card starts. Rasterizing the 112 px glyphs every frame
  cost more than a frame. It is kept as runs of coverage, a glyph at a time, and holds about
  37 KB of the internal heap while the identity plays.
- **The card's lime page** runs to the glass's edge, where the design's stops at radius 232,
  since the frame clears straight to lime rather than painting a disc over black.
- **The UTC digits** show dashes (`000 000 111 000 000`) when the clock has no time or its
  oscillator stopped, since a time it cannot vouch for is not data.
- **The mark** is rectangles and a stripe test, drawn at any size from one description. Since
  the pin replaced it on the start-up, only the replay chooser shows it, as `GOOD`'s icon.
- **The ticker** on the fault screen follows the 2026-09-27 update: one line, 4 px a frame,
  turning every 36 frames (1.2 s, owner; the update asked for 12) between the failed parts' names in `FAULT_BLUE` and `FAULT_FAULT_` in
  `FAULT_YELLOW`, both moving while hidden. With more than one failure the count and the first
  two failures sit above the band, with `+N` for the rest, in place of the hatch. The hatch's
  stripes and gaps are 6 px and still (owner).
- **The exit.** After its 120 frames the fault screen breaks up and lifts away over 18 frames,
  as the update specifies, then the clock runs its entry. A touch skips it. The ticker and the
  giant name keep moving as it lifts (owner), where the update froze the last frame.
- **The giant name** is rasterized at 100 px and drawn with each pixel as a 2 × 2 block. At
  200 px its largest glyph needs a 140 KB raster, and that allocation failed on the device.
  The edges show 2 px antialiasing steps.
- **The fault screen's field** runs red to the glass's edge, where the spec stops it at
  radius 229 (owner, 2026-09-25). The band and the strip run to the edge with it, and the text
  in them is no longer clipped to 229. The black rim cost a clear of the whole panel under
  the red.
- **Touch.** A touch during the identity or the card goes to the clock face with its entry
  finished. A touch during the fault screen goes to the clock face, which runs its entry. The
  finger that skipped is not a gesture: the faces ignore it until it lifts.
- **After the card** the clock builds in (see "Motion in cuts, as built"). After the fault screen
  it runs its entry with the time whole.
- **Timing.** The identity, the card and the fault screen hold 30 fps on the device. Their
  frames are counted by the clock, so a slow frame is skipped rather than stretching the
  sequence. The identity runs 120 frames and the card 19, 4.6 s together.
- **Replay.** The spec's Replay section matches what is built, except that the identity's
  line reads `SELF TEST 6/7 OK` after a failed boot, as the fault screen's does, where the spec
  has `SELF TEST 5/6`. Beyond the spec, `REPLAY START-UP` opens a chooser of a good start-up
  or a demonstration of one part failing (settings spec decision 12), nine choices with BACK.
  Its chooser uses D3's violet GOOD choice and orange marked demonstration. A demonstration's
  radio starts as its GNSS decides, 1.3 s in, and fails 2 ms later.

## Help as built

Built 2026-12-25 from the user stories' proposal ([`DECISIONS.md`](design/DECISIONS.md) 46; the
design has not seen it), in `crates/octowhere-ui/src/ui/help.rs`. The `render` example draws its
states as `help-*`, two of which `context/screen-captures/` keeps.

- **A long press** of the power key opens the page from any face or settings screen, over what
  shows, and cancels back to it as the power-off confirmation does. From a resting screen a call
  takes the press and one slide.
- **The slide** is where the power-off's is: `SLIDE TO CALL FOR HELP`, how many it tells, and
  whether with a position. Without a fix it gives the last one's age, or `WITHOUT A POSITION.`, in
  `ORANGE`. With no radio, no group or nobody else in it the page says so in place of the slide.
- **FULL BRIGHTNESS** stores the highest level. **POWER OFF** opens the confirmation below.
- **While this device's call is open** the page gives its age, how far it got, and the three members
  most likely to come: those whose devices have the call first, then those whose positions are
  under five minutes old, the nearest first among each. Each has its distance and compass point from
  this device's fix, when it was last heard, and `HAS YOUR CALL` once its device acknowledged it. An
  older position grays the distance and gives its age, `HEARD 58S / POSITION 02H`. Without a fix
  nothing is measured, and a member with a position reads `NO OWN FIX`. `REACHED 2 OF 4 DEVICES` counts devices, not people who read it. The key opens this page again
  as long as the call is open.
- **SLIDE WHEN HELP IS OVER** calls it off, and the page then says whether that has gone out.
- **It closes by itself** after 10 s untouched, or after 60 s while a call is open. An event that
  comes over an open call, which may be the answer to it, shows there as the compact toast. Before a
  call the toast waits until the page closes or the call is made.
- **A removed device** can still call, but is told that others may not get it: those who took up the
  group's new key do not.
- **A call the mesh did not take up** within 3 s reads `Not sent. Slide again.`
- **A member's call** is an event, first in the list, with `SHOW WHERE`, which goes to the caller on
  the member face, and `ANSWER`, which opens the phrases to them. It cannot be dismissed while open.
  `SHOW WHERE` is unavailable without a position, and the toast then says `VIEW CALL` in place of
  `SEE WHERE`. A distance says how long ago it was, once the position is a minute old: `1.2 km from
  here, 2 h ago.`
- **Over anything.** The call shows over the drawer, as the compact toast, and takes the place of the
  confirmation of powering off, unless a finger is on it, and it rings over both. Only the slide that
  calls for help keeps it waiting.
  Its toast stays until touched, comes back over another toast's end and after the screen has
  rested, and lets the screen time out as usual.
- **While any call is open,** this device's too, the arc is `ORANGE` with `HELP` over it on the clock,
  the compass and the always-on face. The member face has it in the line under its title, `HELP /`
  and the caller's name, clear of the marks on its rim.
- **A call whose message is gone** without word that it is over reads `NO LONGER HELD`.

## Power key as built

Since 2026-12-25 the confirmation opens from POWER OFF on the help page, not from the key itself.

The confirmation follows the power-off hand-off of 2026-09-29. Captures: `power-off.png`,
`power-off-sliding.png`, `power-off-confirmed.png`, `power-off.mp4` (`--record power-off`) and
`power-off-dim-cancel.mp4` (`--record power-off-dim-cancel`).

- **A short press** rests the screen at once, on the always-on face if ALWAYS ON is on and
  dark otherwise, without the dim. On a resting screen it wakes it, as a double tap would.
- **A long press** cuts to the help page from any face or settings screen. On a resting
  screen it shows at full level at once, with no clock frame first. The screen
  keeps what showed under it, and a cancel, of that page or of the confirmation, returns to it.
- **The layout** is the settings cap titled `POWER OFF`, with the section `SYSTEM / POWER`, a
  `CANCEL` button and an orange power icon. Under it are the orange `SLIDE TO POWER OFF`, a
  60 × 64 px handle that travels 240 px to an orange-outlined target, two gray help lines, and
  `AUTO CANCEL / 10 S` under the footer rule. The breadcrumb and footer use the settings
  pages' 14 px hint style, where the study has 12 px. There is no perimeter ring (`DECISIONS.md` 4b).
- **The slide** follows the finger and confirms only when let go past 90 % of the way, as every
  slide here does (`DECISIONS.md` 55). Let go short, it goes back in steps. A tap does nothing, nor
  does a drag that starts up or down. A drag redraws only the slider's rows.
- **Once confirmed**, the slide's orange takes the panel with `POWERING OFF` in it and shuts to
  dark in 467 ms ("Motion in cuts, as built"), before the panel goes off and the board powers
  down. Until 2026-12-25 it faded over 300 ms. Nothing takes it back.
- **Cancelling.** The top cap, a cover, or 10 s untouched cancels. Every touch restarts the
  10 s, and after a wake from rest they count from when the screen is fully up. A cancel puts
  the screen back as it rested before the key woke it: dimmed, darkening, on the always-on
  face or off. A dim or darkening one comes back at the level it had reached and carries on
  with the time it had left (design reply, `power-off-dim-cancel.mp4`). A short press cancels and rests the
  screen. While the confirmation shows, the screen timeout holds.
- **The start-up ignores the key**, so the press that powers the board on does nothing more.

## Timeout and rest as built

Section 3 of the round 3 spec is built. The recordings `rest-always-on.mp4` and `rest-off.mp4`
show it with a 15 s timeout. Where the build differs from the spec or interprets it:

- **Fades (owner, 25 Sep 2026).** The level fades instead of stepping. The dim fades down over
  500 ms. On the way to off, the level fades from the dim to dark over 300 ms, and then the
  panel gets its display-off and sleep commands. A touch in the dim, or as it darkens, fades back up
  over 250 ms. A wake from the always-on face or dark comes up at full level at once, since the
  face builds in (owner, 2026-12-25); it faded too before. On the way to the
  always-on face, where the spec has one cut, each screen leaves in its own shapes ("Motion in cuts,
  as built").
- **The dim** lasts 5 s from its start, fade included, then the always-on face or the fade to
  off.
- **Calibrating** counts as use while the compass or the member face shows, each time it gets
  further, since the hand is turning the device and not touching it (2026-12-25).
- **Off** is the panel's display-off and sleep. The touch controller still reports with the
  panel asleep, so the spec's fallback (a black frame at level 0) is not needed.
- **A double tap wakes** the always-on face or the dark screen (owner, 30 Sep 2026), rather
  than any contact: its second tap must come within 400 ms of the first. The touch controller
  recognises the taps itself, in its gesture mode, while the screen rests.
- **A wake from off** lights the panel and builds the face in ("Motion in cuts, as built") after
  140 ms, once the panel is out of sleep.
- **The timer restarts** on a wake, any contact, a cover, the pager, the panel or the grid moving, a
  second-level screen opening or closing, and on the compass a heading more than 10° from the
  heading at the last restart. It does not run during the start-up or a replay, and restarts
  when the clock face takes over.
- **The levels.** The dim is 30 % of the level that shows, at least 8 (3 % of 255) and never
  above the level itself. The always-on face is at the level ALWAYS ON sets: DIM, the default, is the dim level, so it
  follows the brightness; a percentage is fixed whatever the brightness. With
  the brightness editor open, the dim is taken from the level being previewed. A wake from the
  panel discards the preview and fades up to the stored level.
- **The always-on face** is the hand-off's H2b with the 2026-10-01 update's typography: the
  clock face's Mono ExtraBold digits on its columns, Mono Bold dashes while the time is unknown, `BAT`
  in Mono ExtraBold 14 and its value in Hanken Grotesk Light 14 a Mono space on, ending at x 365, `UTC /
  NO ZONE` and `STOPPED` in Mono ExtraBold 16, and `CLOCK` under NO DATA in Mono ExtraBold 14; the date stays
  Martian Mono Regular 16. It keeps its dim blue blocks where
  the rules were, a 24-hour rail and the battery in every state. With local time the blocks are
  H2's, which step sideways with the minute; NO ZONE and STOPPED take the quieter bars their
  renders have. NO ZONE shows UTC with a subdued blue marker on its hour, STOPPED
  dashes and no marker, and NO DATA red dashes, the word and `CLOCK`. It redraws in full when
  its minute, date or state changes, and at no other time. The battery it shows is taken again
  only at those redraws, and once a minute by the stage's own clock while the time stands still
  (STOPPED or NO DATA), so a reading never wakes the panel on its own (owner). Its dim colours
  are `BLUE` and `LIME` dimmed toward black.
- **The settings pages** use S1's four rows each, with separate hit regions and two resting
  positions. A horizontal drag moves a slab between them; a flick moves to the other page. The D3
  picker, brightness, timeout and replay choices use violet slabs with black values. The
  selected demo failure is orange and says DEMO. The clear warning reads `ERASES ZONE, LAST
  FIX ZONE,` `BRIGHTNESS, TIMEOUT` `AND ALWAYS ON` on three lines. These screens have host
  captures but still need owner review and measurement on the board.
- **Pixel shift** moves the whole picture along round 3's nine positions, (0, 0) then eight
  round a 3 px circle, a step at a time (`ui::shift`; `design/DECISIONS.md` entry 23). The
  faces, the panel and its screens move when a new page settles, when the panel settles open
  or shut, and at a wake from off, and failing those at a minute's change once 10 minutes have passed
  since the last move. The always-on face moves at each of its redraws, and
  a wake from it moves nothing, so that its digits stay where they are. The start-up shows
  unmoved, and so does a replay of it from DEVICE, so its authored composition never moves
  mid-way; the handover to the clock is where the held position returns. The display core
  moves the picture as it sends it, repeating the framebuffer's edge past it, so a move is a
  full flush and costs no draw. Touch is taken minus the offset. The clock's band, the clear
  warning's rules and the screen clear reach r 236, the glass plus the shift's 3 px, so a
  shifted band still meets the glass's edge. Nothing else reaches the edge.

## Gestures as built

A contact becomes a drag after 16 px of movement, and its axis is decided then. One that lifts
before that is a tap, reported where it landed. So is a press, a contact held inside the 16 px
for 50 ms, that lifts before a report 40 ms after it left them, since a finger's last reports
before it lifts can move a key's width; a press's drag starts on that report
(`design/DECISIONS.md` 36). A keyboard's key also types on a drag that lifts within 16 px of
it, and on any press shorter than 300 ms wherever it lifts (`design/DECISIONS.md` 35). The firmware tracks one finger's position and
velocity. It sees a second contact but no gesture uses one.

| Where | Gesture | Effect |
| --- | --- | --- |
| A face | A drag at least as sideways as vertical | Turns the page |
| A face | A downward drag, with the downward movement at least twice the sideways movement | Opens the panel over the face |
| A face | An upward drag, with the upward movement at least twice the sideways movement | Opens the Events drawer over the face |
| A face | Any other drag (under two to one either way); a tap but on the member face | Nothing |
| Member face | A tap within 160 px of the centre, or on the coordinates' box | Selects the next member with a position |
| Member face | A tap on VIEW MEMBERS or VIEW GROUP | Opens the member list or the group screen over the panel |
| Member face | A tap on the line that says who calls for help | Selects the caller, or opens this device's own call |
| Toast | A tap, once it has shown for 333 ms | Opens its event's detail in the drawer |
| Toast | A drag that starts on it | Ends it, and moves nothing else |
| Drawer root | A drag more sideways than vertical | Moves a slab from Events to Messages, or back |
| Drawer root | A vertical drag in the list | Scrolls it, a pixel at a time; a downward pull with the list at its top closes the drawer |
| Drawer root | A tap on the chevron, a row, OPTIONS | Closes the drawer, opens the event, opens the management page |
| Drawer child | A tap on the back arrow or a button | Goes back, or acts |
| REMOVE, DECLINE | A drag that starts on the handle and lets go past 90 % of the track | Asks the mesh to remove the member, or to decline the request; anything short goes back |
| TWO REQUESTS | A tap on a row | Selects that request |
| Messages root, SEND TO | A tap on a row | Opens the conversation, or a draft to that destination |
| Conversation, SEND TO, review | A vertical drag | Scrolls it, a pixel at a time |
| Draft | A tap on a key, or in the field | Types, or moves the caret to the nearest place in the two lines showing |
| Panel | A tap on a row of the visible page | Opens it |
| Panel | A drag at least as sideways as vertical | Moves a slab from one page to the other |
| Panel | An upward drag | Closes the panel |
| Panel | A downward drag | Nothing |
| Picker, device page | A vertical drag | Steps the list (picker) or scrolls it (device page) |
| Brightness | A tap in the top cap, or anywhere else | Cancels, or keeps the level |
| Brightness, clear confirm | A horizontal drag | Sets the level, or moves the handle (only if the drag starts on the handle) |
| Dimmed | A contact | Fades back to the level and does nothing else. The finger is ignored until it lifts |
| Always-on face, off | A double tap | Wakes the screen (see "Timeout and rest as built"), and does nothing else. A contact, a single tap or a swipe does nothing |
| Dimmed, always-on face, off | Cover | Nothing |
| Any screen | Cover | Goes to the clock face, discarding any edit in progress. From the panel a slab crosses to it, and the face under it becomes the clock. It is the only cover gesture |

Physics:

- **Sheet:** a slab's edge follows 1:1. A release commits past a quarter of the height, or faster
  than 600 px/s. The remainder takes five cuts, the way back three (see "Motion in cuts, as
  built").
- **Page:** a slab's edge follows 1:1 and commits by the same rule, over the width. The remainder
  takes five cuts, the way back three. The two pages of the settings, and Events and Messages,
  go the same way, and stop at their ends.
- **Picker list:** one row per 40 px of travel. A release faster than 500 px/s keeps stepping,
  its speed decaying with a 200 ms time constant until it is under 60 px/s or at the list's end.

There is no long press, double tap or edge swipe. Each is small firmware work on the gesture
tracker, but it is a proposal the design must name.

## Data a screen can show

A screen shows only data the system has: no invented readings, and no status word without a
condition behind it. A design that needs data the screens do not receive yet must say so, since
plumbing it is firmware work. There are three grades.

1. **Reaches the screens today:**
   - The time, as UTC from the real-time clock, read about every 250 ms. With it: whether GNSS
     has set the clock since boot, and whether the clock stopped since it was last set.
   - The time zone in force: its IANA name, UTC offset, daylight saving flag and abbreviation,
     and whether it was chosen automatically or by hand. The screens convert to local time
     themselves. The offset the zone last had while the clock was trusted is kept for the
     clock's fault states.
   - Built into the screens' code: the zone table (all 444 zones' names, rules and reference
     points), and the tzdata and boundary-data releases.
   - The compass: `live`, calibration percentage, heading in tenths of a degree (magnetic),
     pitch and roll in whole degrees, and a `disturbed` flag.
   - Battery: presence, percentage and voltage. Power: charging, and whether USB is present.
     Until the power controller first answers, the battery reads as unknown (`--`).
   - GNSS: fix, satellites in use and in view, HDOP, and the last fix's position.
   - The local magnetic declination where the device last had a fix, from the World Magnetic
     Model 2025, for a true heading.
   - The display brightness, and the firmware version (`0.1.0`, the crate's version string).
   - Touch contacts and the cover report.
   - From the mesh: this device's name and hardware address, and whether the radio answered
     at boot; the stored group's members with their ids, names, addresses and join times, when
     each was last heard directly and where and when its newest position was observed; the
     messages this device can read, with how far each has gone and whether it is unread; the
     removals: who asked to remove which device, by its fingerprint, the switch's time, whether
     this device switched, declined or can still decline and until when, a rival that lost, and
     who removed this device; how the last leave, rename or removal asked for went; and the
     pairing under way, with its role, phase, deadline, the
     devices found, the other device's address and its name once sent, the code, and the
     group's size and this device's id once the pairing holds them.
2. **Known to the firmware, not passed to the screens:** GNSS time to the millisecond, fix
   quality, and when the clock was last set from GNSS. Also the compass calibration's internals.
   From the mesh: the timebase, and the packets' signal; other members' private messages,
   which it cannot read; and which members have been heard on a removal's new key.
3. **Does not exist:** raise to wake, or any wake but a double tap or the power key (the
   IMU's wake-on-motion and the BOOT key are unused); a 12-hour clock (ruled out by the clock
   spec); units, languages or vibration; Wi-Fi or Bluetooth; alarms, timers, step
   counting; and an uncertainty for a position: HDOP alone does not give one.

## Sounds

What rings, from the least to the most important. Of two at once the more important plays, and for
3 s after one only a more important one does, so that a run of messages rings once.

| Sound | When |
| --- | --- |
| Start-up | the self-test ends with every part answering, in a replay too |
| Group message | one arrives, unless the group's conversation is open on a lit screen |
| Private message | one arrives, unless its conversation is open on a lit screen |
| Notice | another member asks for a removal, this device switches to one, its own included, or a member joins or leaves |
| Help over | a member's call for help is called off |
| Pairing failed | a pairing ends without a group, unless it was cancelled here |
| Paired | a pairing ends well |
| Warning | the GNSS receiver has not come back after three resets, this device was removed, or the battery fell to 20 % or 10 % |
| Help called | this device's own slide calls for help |
| Start-up fault | the fault screen shows |
| Help | a member calls for help |
| Power off | the slide confirms it |

A sound follows its event, not the toast, which but for a call for help does not show over the drawer. Nothing rings for a
touch, for a message recovered after a restart, for late word of one sent from here, for the receiver being reset or answering again, or
for an event during the start-up and the power-off confirmation, but for a member's call for help
before that is confirmed.

At OFF a member's call for help still rings, at MEDIUM, since someone may be hurt (owner,
2026-12-25). Nothing else does, the end of that call and this device's own call included. The three
for help play others' notes until their own are designed: Warning's for Help, Notice's for Help
called, Paired's for Help over.

## Settings

| Setting | Stored | On the panel |
| --- | --- | --- |
| Time zone mode, automatic or manual | yes | ZONE, then the picker |
| Manual zone | yes | the picker |
| Last zone GNSS found (automatic mode's memory) | yes | shown through ZONE |
| Brightness | yes | BRIGHTNESS |
| Compass calibration | yes, kept by CLEAR SETTINGS, and checked before it is used again | COMPASS |
| Screen timeout | yes | TIMEOUT, then the timeout screen |
| Always-on face | yes | ALWAYS ON |
| Sound's volume, or off for all but calls for help | yes | DEVICE, then SOUND |
| This device's name | yes, kept by CLEAR SETTINGS | NAME, then the keyboard |
| The group: its key, this device's id and the members | yes, kept by CLEAR SETTINGS | GROUP |
| The last GNSS fix, for the GNSS module to start from | yes, kept by CLEAR SETTINGS | not shown |

- Settings live in an ekv database in flash. Clearing erases all seven stored keys. The device
  returns to its defaults: automatic zone, brightness 120, a 1 min timeout, ALWAYS ON off
  and medium sound.
- Adding a setting is a new key.
- A save erases one or more 4 KiB flash pages, and the display waits through it: about 23 ms
  usually, up to 85 ms. It follows tapping to keep a brightness, a timeout or ALWAYS ON,
  storing a zone, or clearing. The panel with the new value reaches the screen before the
  write starts, so the pause follows the confirmation. Storing the last fix pauses it too,
  with nothing on the screen to explain it: at most once every 5 minutes while the device
  moves, about a kilometre at a time.

## What the renderer draws

The firmware is `no_std` Rust drawing into an RGB565 framebuffer. Every draw goes through a
target that takes antialiased coverage a row at a time and blends it with what is already there.

- **Fonts:** six faces, each at any pixel size and antialiased.
  - Saira Expanded SemiBold, the display face. Printable ASCII.
  - Martian Mono Regular: the identity's subtitle, names, addresses, keys and small captions.
    Printable ASCII, `©` and `°`.
  - Martian Mono Bold. Printable ASCII and `°`.
  - Martian Mono ExtraBold: the clock's and always-on face's digits, the compass readout,
    captions, row names, the self-test's names and the settings' selected values. Printable ASCII
    without the lowercase letters.
  - Hanken Grotesk Light, proportional: the clock's band lines, the offset's lower neighbour, the
    always-on face's battery value, explanations and messages' bodies. Printable ASCII.
  - Maratype: the identity's title only, its seven letters.
  - Any other glyph in these fonts' files can be added, at a cost in flash, not draw time.
    `tools/fonts.py` cuts other weights and widths of the first three families. Adding a face
    costs flash and needs its licence checked.
- **Upright text:** aligned in a box, or pen on a baseline. Ink bounds can be measured before
  drawing, so a design can centre by ink and tests can check that text fits.
- **Stretched text:** upright text scaled taller than its font without widening, as the
  start-up's word and running line.
- **Text larger than about 100 px** needs a glyph raster of 4 bytes a pixel of its box on the
  240 KiB internal heap. Past that it is drawn at half size with each pixel doubled, as the
  fault screen's giant name.
- **Quarter-turned text:** a transpose and a flip of the upright raster. It costs about what
  upright text costs. The start-up's BOOT uses it.
- **Rotated text at any angle:** a string centred on a point, as the compass's `N E S W`. It is
  the costliest text.
- **Outlined text:** upright text drawn as a ring just outside each glyph's edge, 1 or 2 px wide
  (any whole number works; wider ones cost more). Drawn alone it gives hollow letters; with the
  text drawn over it in another colour it gives a halo. The ring keeps the glyphs'
  antialiasing. Counters and gaps narrower than twice the width fill in: at 16 px, Mono's
  small counters close even at 1 px. Each glyph's ring is its own, so letters set closer than
  the width get rings that cross their neighbours. No screen uses it yet. The captures
  `outline-*.png` show it at the sizes in use. Measured on the device, against the same text drawn plainly,
  in the faces before `DECISIONS.md` 37:

  | Text | Plain | 1 px ring | 2 px ring |
  | --- | ---: | ---: | ---: |
  | Shapiro 40 px, `OCTOWHERE` | 2.1 ms | 4.4 ms | 6.4 ms |
  | Fraktion Bold 136 px, `48` | 2.0 ms | 4.6 ms | 6.8 ms |
  | Fraktion 16 px, `WED 25 SEP` | 0.6 ms | 1.0 ms | 1.4 ms |

  A halo costs the ring plus the plain text. Stretched, doubled and rotated text have no outline
  yet.
- **Solid rectangles:** exact, and the cheapest thing to draw. C1 builds its fixed blue field
  from these; it does not store a texture image. The settled fields are the design's shapes,
  recorded by `tools/compass-texture.py` into `ui/compass_texture.rs`, and drawn a row at a
  time, cut to radius 229 and kept 2 px off the still foreground's boxes.
- **The 5 × 5 icon system:** outlined, at any module size. The frame is a quarter of the module
  (at least 2 px), black inside, and the modules are in the state colour. In use: 96 px (clock
  and second-level screens), 66 px (compass and panel cells). The glyphs are in the specs'
  symbol tables.
- **A band clipped to the page's circle:** full-width rows whose ends meet radius 232 with an
  antialiased pixel, as the clock's band and the field rules.
- **Antialiased ring:** a full circle between two radii. There is no arc or partial ring yet.
- **Antialiased polygons:** any polygon, and curves once flattened. A fill needs about 5 bytes of
  scratch per pixel of its bounding box, from the 240 KiB internal heap, so very large shapes
  do not fit.
- **Motion, all in use:** a colour fade toward black in steps; the icon row build; the cell
  reveal of text; the rule draw-out; the dial sweep. Going from one screen to another is a slab
  that crosses two still pictures, or a flood from what was tapped, and nothing slides; that, the
  faces' builds on waking and power off are sequences of cuts ("Motion in cuts, as built"). The device page's list scrolls under a fixed edge. There is
  no group alpha and no transparency.

Constraints:

- **Draw order is the layering.** A later draw covers an earlier one.
- **An antialiased edge must know its background to look right.** Text uses `BLACK` or its
  band or slab colour. The compass dial blends over C1's field instead of assuming black.
- **Symbols are built in code** from rectangles and polygons on integer geometry, never bitmaps.
- **No bitmap images or photographs.**

## What drawing costs

The frame loop runs on one core and the transfer to the panel on the other, with two framebuffers
between them. A frame draws only when something changed. On a settled screen, only the parts
that changed redraw. Measured on the device, per frame:

| Frame | Draw |
| --- | ---: |
| Either face at rest | nothing drawn |
| Clock, a second ticks | about 1.9 ms |
| Clock, a token line typing in | about 7 ms, at most 18 ms |
| Compass, tilt changes by a degree, before C1 | 1.7 ms |
| Compass, a step of the dial sweep, before C1 | 7–12 ms |
| Compass, heading changes by a degree, before C1 | about 13 ms |
| Compass, heading changes by a degree, over the design's field (2026-09-30) | 14.0 ms median, 16.7 ms p90; 10.8 and 14.3 ms over the field before it |
| Clock drawn in full | about 20 ms, at most 25 ms |
| Compass drawn in full, before C1 | 13–23 ms |
| C1 compass heading, full | 22.857 ms median |
| C1 compass heading, one-degree redraw | 11.151 ms median |
| Start-up identity, a frame of its opening grid | about 15 ms, at most 19 ms |
| Start-up identity, a frame while its title and marks build | about 23 ms, at most 31 ms |
| Start-up identity, once settled | nothing but the scatter's turns and the digits |
| Start-up card, a frame | about 12 ms, at most 22 ms |
| V11 identity, a frame while its title types in | 20.8 ms median, at most 25.9 ms |
| V11 identity, a frame of its flicker or the pin's arrival | 23–24 ms median, at most 26 ms |
| V11 identity, a frame of its opening, building the title | 18.8 ms median, at most 27.2 ms |
| V11 card, a frame with the pin at 1× | 19.0 ms median, at most 26.9 ms |
| V11 card, a frame with the pin at 1.9× | 28.5 ms median, at most 30.5 ms |
| Start-up fault screen, a frame | 24.1 ms median, at most 26.6 ms |
| Start-up fault screen's exit, a frame | 28.2 ms median, at most 30.1 ms |
| Clock's charging gauge, a redraw of the fill alone | 2.5 ms median, at most 5.8 ms |
| Clock's breathing scatter, a step's redraw | 0.93 ms median, about five a second |

The V11 rows were measured on `bench/startup-v11`. Of a full identity frame, the clear is
about 9 ms and the scatter 4 ms. Of a full clock draw, the clear is about 7 ms, the scatter 3.3 ms and the band 3.4 ms. The new clock face's minute change and its entry's other steps were not measured on their own. The gauge and the fault screen were measured with a synthetic 87 % battery on `bench/charge-fault-draw`. Settings draws are recorded in
[`docs/logs/display/settings-draw-2026-09-26.md`](../docs/logs/display/settings-draw-2026-09-26.md).
C1's settled states, entry points and a swipe frame were measured in
[`docs/logs/display/compass-c1-draw-2026-09-26.md`](../docs/logs/display/compass-c1-draw-2026-09-26.md).

- A slab redraws what it crosses at each step, and a sequence of cuts the whole panel. Recolouring the clock's band redraws the band's rows.
- A sparse change costs more per pixel than a compact one. The framebuffers are in external
  memory, reached through a cache in 64-byte lines, so each row a change touches costs at least
  a line.
- The settled panel redraws only a visible row whose reading changed. While a slab
  crosses it, only what the slab crosses redraws. Opening a row redraws in full at each cut. Every second-level
  screen redraws in full on any change.
- Cost grows with the area a change touches and with how many separate places it touches. Each
  separate region sent to the panel costs about as much as 1,000 more pixels.
- A new screen redraws in full on every change until its own change tracking is written. The
  design should say which elements change and how often, as the specs' change tables do.
- The flash image is 1,400,960 bytes, 8.94 % of the app partition. Flash is not a constraint.

## Owner decisions that bind later screens

- Colour tokens only. `RED` is only for a fault.
- `BLUE` marks a live, valid reading on a status icon. C1's dim field is the approved exception;
  it carries no status. `GRAY` as an icon colour marks a value that is valid but unconfirmed.
- Each colour's meaning is in [`design/docs/OCTOWHERE-COLOR-ROLES.md`](design/docs/OCTOWHERE-COLOR-ROLES.md).
- Every icon is outlined. The bands and slabs carry the colour where a state must be loud.
- Filled means reading, outlined means editing. A mode in force is filled `GRAY`.
- Elements that come and go keep their space, so nothing else moves between states.
- Wording is shortened before it is shrunk.
- Fades may look stepped. Durations are not stretched to add frames.
- Digits never animate on a tick. A value that a new fix or zone replaces may type in again.
  Accents build after the page settles, and stay whole while a swipe covers them. A fault shows
  at once.
- Nothing on a face can be changed by an accidental touch. Faces take no taps.
- A destructive action takes two stages, the second a drag. It is marked `ORANGE`, never `RED`.
- Cover means "go to the clock face" everywhere, discarding any edit in progress. It is the only
  cover gesture.
- Settings live on the panel. A new setting is a new cell or lives under an existing one.
- Pixel shift moves the whole picture up to 3 px, the bands included. Anything drawn to the
  glass's edge reaches 3 px past it (r 236), and anything meant to stay clear of the edge
  keeps 3 px from it.

## Colour

Colours come only from these tokens. Each is a swatch from the reference board except `BLACK`.

| Token | Hex | Role |
| --- | --- | --- |
| `LIME` | `#C0FE04` | The identity and its card; on the member face, orientation and the selected member |
| `RED` | `#F24723` | Faults only |
| `ORANGE` | `#F1710D` | Attention: calibrating, interference, a stopped clock, the clear confirm; the compass's `N` |
| `PURPLE` | `#5500E4` | The identity's scatter |
| `BLUE` | `#409DE4` | A live, valid reading's status icon |
| `VIOLET` | `#B32BE5` | The active choice in D3 settings screens; on the member face, the age of direct contact |
| `GRAY` | `#888E98` | Frames, rules, minor marks, captions, secondary text, a mode in force, an unconfirmed value |
| `WHITE` | `#D2D3D6` | Primary text, major marks, neutral bands and slabs, field rules |
| `BLACK` | `#000000` | The field; knockout text and symbols on saturated fills |

The 2026-10-04 hand-off adds four values that are not on the board and carry no status:
`TRACK` (`#30343A`) for rules, scroll and progress tracks, `DISABLED` (`#444952`) for a control
that cannot be used yet, and the member face's grid, `GRID_LINE` (`#0C1521`) and `GRID_MARK`
(`#4B628B`).

A new colour is allowed if it comes from the reference board. Its unused swatches:

| Hex | Appearance |
| --- | --- |
| `#FFFAC3` | pale yellow |
| `#ECDB0B` | yellow |
| `#01E67C` | green |
| `#81EBB1` | pale green |
| `#E8337C` | deep pink |
| `#31333B` | dark neutral |
| `#1E1F24` | near-black neutral |

`BLACK` stays pure rather than taking the board's near-black, because an unlit pixel is a
contrast step no near-black reaches. The two neutrals above would read as lit grey on this panel.

## Rules that bind the code

From the doctrine, as the firmware applies it:

- No invented data. Everything shown comes from the data above or is a fixed label. Synthetic
  values are for exploration only and must look synthetic.
- `RED` means a fault, never a data series, an idle state or a prompt.
- Saturated fills carry black knockout text and black symbols.
- Symbols are primitives on integer geometry, in code.
- A control implies a capability. Use only settings with an implementation path, or name the
  capability as a proposal.

## Starting a new round

The owner sets the round's question. The layers above are where a new screen can live: a page in
the pager, a sheet like the panel, or a second-level screen under the panel. Say which one, and
what it adds to the gestures table.

The earlier rounds worked well with:

1. A concept image of every state at 466 × 466, on a pure black field, with the circle shown.
   That includes each value state, each editing state, and the screen's entry and exit.
2. A specification an implementer can build from without guessing. It covers each element's
   position in panel pixels, face, size and colour token; the states, their conditions and
   precedence; what changes when, and how it animates; the gestures and the regions they act on;
   and the flows between screens.
3. A list of what the design needs that the firmware does not have yet: data, gestures, glyphs,
   primitives, settings. Each item is firmware work, and the owner decides on it.
4. A decisions section for what the owner settles during the round.

The implementer comes back with questions where the specification leaves a choice open. The owner
reviews the result in the desktop simulator, which runs the firmware's own drawing code, then on
the panel.
