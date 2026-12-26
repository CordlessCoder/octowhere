# Owner decisions on the 26 Sep hand-off

Recorded 2026-09-26. These override the hand-off where they differ.

1. **Everything is approved.** Every new design in the hand-off is to be built: S1 self-test,
   G19 identity with G17's opening and marks, the G17 19-frame card, K1 clock, C1 compass, S1
   settings overview, D3 settings screens, H2b always-on, and `VIOLET` `#B32BE5` as the settings
   editing colour. Items the hand-off marks as proposals count too: C1's top-edge-up and swipe
   views, the D3 replay chooser and the other D3 screens, and H2b.
2. **Replay route.** The replay chooser and its route are already built. Only its look changes, to
   D3's stepper.
3. **Compass background stays blue.** The C1 field breaks the colour table's "blue means a valid
   reading" in letter only: its brightness and density are low enough that it reads as
   unimportant. It stays blue, including while calibrating.
4b. **No perimeter ring** (owner, 2026-09-27). Every screen drew a gray ring at radius 231;
   during a swipe the moving page's ring was cut off by the glass's circle. It is removed from
   every screen, including NO DATA's red ring on the clock and the compass.
4a. **The resting scatter breathes** (owner, 2026-09-27), departing from the hand-off's static
   texture: on the clock face and the settings overview its density falls to 75 % and back
   over 10 s, only while the screen is awake. Settings blooms its scatter in as the clock does,
   and both thin theirs as the page leaves.
4. **Charging stripes may move every frame.** The clock's charging crawl moves 1 px a frame while
   charging. The implementation update of 2026-09-27 replaced it with bands on a 2.4 s loop, and the owner added a 4 s rest between passes so the animation is less distracting. The screen still dims and may go to the always-on face while charging, so it is not
   a cost to avoid.
5. **Always-on battery updates with the minute redraw**, so the shown percent is at most a
   minute old and the panel never wakes for the battery alone. A STOPPED or NO DATA clock has no
   minute to redraw on, and its battery must still update every minute.
6. **The backup stays out of git.** `context/octowhere-design-project/` is ignored; this folder
   holds what the build needs. The older design folders in `context/` are removed.
7. **BOOT is set in KH Interference Bold**, as the design has it, embedded from the copy
   already under `assets/` (owner, 2026-09-26).
8. **The start-up's blue is `#000DF6`**, the colour of the intro cinematic's opening, added as
   a token of its own for the BOOT word and the grid behind it. It is an exception to board
   colours only (owner, 2026-09-26).
9. **HOLD LEVEL replaces TOP EDGE UP** (owner, 2026-09-28). The heading goes when the screen
   stands within 11.5° of vertical whichever edge is up, not only the top or bottom edge, since
   the dial lies in the screen's plane and stops matching the ground. The state line reads
   `HOLD LEVEL` and the icon is a letter L; the thresholds, hysteresis and 750 ms grace are
   unchanged. This overrides the round 3 spec's TOP EDGE UP and the hand-off's state wording.
10. **The hour rail opens over 400 ms** (owner, 2026-09-28), at a steady rate from 240 ms after
    the page settles, rather than with the zone line's 160 ms ease. Eased that fast, most of it
    opened in the first few frames of a swipe. It still closes with the zone line.
11. **ALWAYS ON sets the face's level** (owner, 2026-09-28). The cell opens a stepper of OFF,
    DIM and every whole percent from 5 % to 50 %, instead of toggling. DIM, the default, is the
    level the timeout dims to, so it follows the brightness; a percentage is fixed. The face was
    at 10 %, too dim though it lights about 8 % of the panel. A setting saved as on reads as DIM.
12. **The power key** (owner, 2026-09-29). A short press rests the screen at once, on the
    always-on face or dark, and wakes a resting one. A long press (1 s) opens a power-off
    confirmation over whatever showed: a swipe confirms; a cancel button, a cover, a short press
    or 10 s untouched cancels. The board powers on with a 512 ms hold. Entry 14 replaced the
    placeholder confirmation.
13. **The 2026-09-29 implementation update** (owner, 2026-09-29), in
    `context/octowhere-implementation-update-2026-09-29/`, approved in full and built. The
    identity takes V11: a Maratype title at 112 px, a full-width subtitle row, a map pin for
    the small logo and the card's mark, corner pluses for the ticks, and a square dot pulsing
    once a second. HOLD LEVEL's icon becomes a centred horizon, overriding entry 9's letter L.
    The clock loses its wordmark, moves its seconds right, and puts the battery in a wide
    outline-free well under the band lines: a solid fill, barcode slices while charging, and a
    static gray hatch with no level. Maratype stays on the identity's title only; the owner
    rejected it everywhere else. The owner cleared the font's redistribution for the public
    repository.
14. **The power-off confirmation** (owner, 2026-09-29), in
    `context/octowhere-poweroff-implementation-handoff-2026-09-29/`, approved and built. It
    takes the settings cap and the CLEAR slide's gesture, in orange. A cancel returns the
    screen to the rest the key woke it from, and the 10 s restarts on every touch.
15. **The design's reply to responses 2 and 3** (design, 2026-09-29), in
    `handoffs/IMPLEMENTATION-REPLY-2026-09-29-2-AND-3.md`. The pin stays at (437, 175). The
    battery's slices keep the 0.1.0 barcode's widths whatever version runs. The settings hint
    style stays 14 px everywhere. Its review of the recordings approves `power-off.mp4` and the
    vertical charging wipe. It asks that a cancel onto a dimming or darkening screen bring it
    back at the level it had reached and carry on with the time it had left, which is built.
16. **The charging wipe runs along the fill** (owner, 2026-09-29), overriding the vertical wipe
    that entry 15's review approved. Plugged in, the solid layer's end draws back from the
    level to the fill's start; unplugged, it grows back from the start.

17. **A double tap wakes a resting screen** (owner, 2026-09-30), on the always-on face and
    dark alike, instead of any contact. A single tap, a swipe or a hand does not. The touch
    controller watches for the taps in its gesture mode, which the owner took as the power
    saving; its low-power scan mode is not used.18. **The 2026-09-30 typography update** (owner, 2026-09-30), in
    `handoffs/IMPLEMENTATION-HANDOFF-2026-09-30/`, approved and built. KH Interference Bold
    sets the clock's digits and label, the compass readout and caption, the settings' row names
    and selected values; Fraktion Sans Light the clock's band lines and the offset's lower
    neighbour. The compass's settled fields are the design's own fixtures in its blue noise
    palette, and the settings halftone takes the S1 prototype's lobes with three purples that
    brighten with the density. The owner checked the clock in the simulator. Where the build
    departs from the reference renders, `SCREEN-DESIGN-BRIEF.md` says so: the compass fields
    follow `compass_noise.py` where the reference render differs from it, `---` centres in the
    slab, the fields keep off the foreground's boxes rather than its ink, HOLD LEVEL keeps its
    earlier field, the halftone's solid marks stay 4 px and it still breathes (4a).
19. **A zone line too long for the picker's slab scrolls** (owner, 2026-09-30), rather than
    stepping its size down: it holds at its start, runs to its end, holds and runs back.
20. **The clock face's and the identity's scatters vary their brightness too** (owner,
    2026-09-30), with the settings halftone's three purples: dense marks bright, sparse marks
    dark.
21. **The 2026-10-01 start-up and always-on update** (owner, 2026-10-01), in
    `handoffs/octowhere-startup-aod-handoff-2026-10-01/`, approved and built: KH Bold names on
    the self-test, a KH Regular subtitle on a 74 px barcode, and the clock face's KH digits and
    compact labels on the always-on face. BOOT and the fault screen are unchanged. After a
    failed boot the subtitle keeps `SELF TEST n/6 OK` (owner). Its pixel shift is not built:
    the owner will take it up separately, now that no ring stands in its way.
22. **The design accepts both updates as built** (design, 2026-10-01), in
    `handoffs/DESIGN-RESPONSE-2026-10-01.md`: the compass field from `compass_noise.py` over its
    screenshot, `---` centred, rectangular halos, the entry's palette strengths, the halftone's
    lobes, tones, 4 px marks and breathing, the scrolling zone lines, the toned clock and
    identity scatters, the ticker's centring, `SELF TEST n/6 OK`, and the always-on face's
    columns and blocks. The captures become the visual baseline once the design has seen them;
    it has not yet. Its pixel-shift recommendations are for that separate pass, not settled.
23. **Pixel shift's scope and cadence** (owner, 2026-10-01), settling what entry 22 left open.
    It applies to every screen, the always-on face included, with the 2026-10-01 handoff's
    nine positions. The active screens move as round 3 §4 says: at a page change settling,
    the panel opening or closing, or a wake, and failing those at a minute change once 10
    minutes have passed since the last move. The always-on face moves at every minute's
    redraw. The start-up holds at (0, 0) and shifting starts once it hands over. Bands cut at
    radius 232 are painted out to 236, and core 1 repeats the framebuffer's edge pixel where a
    shifted source falls outside it, so a shifted band always meets the glass.
24. **The charging bars dock and split as the logo's do** (owner, 2026-10-01), from
    `handoffs/BARCODE-MOTION-REVIEW-2026-10-01.md` and the Marathon logo animation itself, which
    the owner supplied with `handoffs/reference-joining-splitting.png`. The design's recipe kept
    every gap at 4 px or more, so the slices only re-spaced. Now the joined poses repeat the
    logo's gaps, docks and splits take its measured frames, and charging starts with the
    logo's build (without its hairlines) and stops with the build run backwards. The solid
    wipes in to the fill's middle before the build and back out from it after, on the curve the
    logo's end bars fly on. `SCREEN-DESIGN-BRIEF.md` has the timings. Placement, envelope,
    percentage and the low and unknown treatment are unchanged. The design has not seen it.
25. **The identity's upper scatter field turns on every frame** (owner, 2026-10-01). G19
    turned it by 0.09 rad on frames 66, 77, 88, 99 and 110, and each step flipped a batch of
    marks at once, which read as large jumps. It now turns by the same 0.45 rad in equal steps
    on every frame from 66 to 110, ending where it did. The lower field still holds still. The
    design has not seen it.
26. **The battery gauge builds in after the start-up** (owner, 2026-10-01). When the start-up
    hands over to the clock face, the gauge no longer rises from the left. While charging,
    the slices run their build from an empty fill, as when charging starts. Otherwise the
    solid grows out from the fill's middle, as when charging stops. Both start at the rise's
    160 ms. Other entries to the clock face keep the rise. The design has not seen it.
27. **The pairing and group hand-off** (owner, 2026-10-02), in
    `handoffs/octowhere-pairing-handoff-2026-10-02/`, approved in full, to be built. It answers
    `handoffs/PAIRING-ROUND-BRIEF-2026-10-02.md`. GROUP and NAME replace GNSS and BATTERY on the
    panel's second page, whose readings stay on DEVICE. A name is set on a full QWERTY keyboard
    of all 95 printable ASCII characters, 16 at most and case kept; its 39 × 53 px letter keys
    are an exception to the 10 mm target for that screen alone. Each user confirms the code with
    an orange drag on their own device. A full group refuses ADD before it searches, a returning
    device included. REMOVE shows as unavailable until private rekeying exists. The group
    footer's outer edges are x 94 and 372, and the slider's chevron is centred by its ink. The
    hand-off's own table of implementation defaults is not a record of owner decisions; of
    those, the owner settled that CLEAR SETTINGS keeps the group and the name, and that a
    pairing sends only keys, hardware addresses and its commitment unencrypted. Pairing's
    channel and frames are in `LORA-PROTOCOL.md`, "The exchange as built".
28. **The design's files stay out of the repository** (owner, 2026-10-02). The hand-offs,
    renders, references, specs and briefs, and the update and power-off packages in
    `context/`, are kept on the owner's machine and ignored by git; this file and `docs/` stay.
    They were deleted in an ordinary commit, so history up to it still holds them.
29. **The radio, refresh and founder recovery hand-off** (owner, 2026-10-03), in
    `handoffs/octowhere-radio-refresh-handoff-2026-10-03/`, to be built. It answers
    `handoffs/REFRESH-AND-RADIO-ROUND-BRIEF-2026-10-03.md`. The owner approved RADIO as its own
    seventh self-test part, whose real failure takes the red fault screen; a self-test that
    scrolls one row when the radio's check starts, each row widening by where it is; REFRESH
    DEVICES on MEMBERS, running in the background with its time left and what it really heard;
    the founder's wait shown with its deadline; and the group screen's even spacing. The full
    keyboard's touch accuracy is settled on the boards. The owner also settled four points the
    hand-off left to the build: the founder waits for the group's write to land before taking
    it up, and retries a failed write while its ten minutes last; the radio's check reports when
    it starts, for the scroll, and has a deadline of its own; on MEMBERS, BACK's tap region ends
    at y 141, so it does not reach the refresh strip at y 148; and every refresh result offers
    VIEW MEMBERS, back to where the refresh started, and the refresh's first screen has BACK.
30. **The settings panel's rules span the wider row beside them** (owner, 2026-10-03). S1
    drew each rule at its row's width, so the rule under the third row was as short as the
    fourth row's. Each rule between two rows now spans the wider of them: the top and bottom
    rules stay x 83–383, and the three between run x 57–409. The design has not seen it.
31. **The settings halftone runs under the rows** (owner, 2026-10-04). S1 kept it out of a
    rectangle around the rows, and its density stepped at its lobes' edges, so it read as broken
    up. The panel now keeps it off only the title and the hint, and the rows' text blends over
    the marks under it. The density eases from the lobes' to the rest's over 56 px. The screens
    the panel opens keep their middle clear, with the same easing outside it. The design has
    not seen it.
32. **The message review drops its send line** (owner, 2026-10-05). The 2026-10-04 hand-off's
    review screen said "Send waits for your radio slot." under the character count. The mesh
    moved to contention that day, so there is no slot, and a message goes once the channel is
    clear. The line is gone and nothing replaces it. The design has not seen it.
33. **REFRESH DEVICES is to be retired** (owner, 2026-10-05). On contention every device
    listens throughout, so every member in reach is heard within its floor, and a refresh only
    counts who it heard. Removing it changes the group screens around the members list, the
    refresh screens and the events drawer's refresh rows, so it waits for a design round; until
    then the refresh stays as built.
34. **The 2026-10-05 incremental hand-off** (owner, 2026-10-05), in
    `context/octowhere-incremental-handoff-2026-10-05/`, kept locally like the others, approved
    in full, to be built. It retires REFRESH DEVICES and gives MEMBERS back its two whole rows;
    shows a message's recipient by full name, id and device fingerprint, and binds a draft to
    that device; draws crowded bearings as sectors with the selected member at its exact
    bearing; marks a message too tall for the screen read only once every line has been seen;
    keeps live and actionable events beyond the 16 kept as history; and links an add refused
    for a removal to that removal's request. Its own "Implementation response requested" lists
    what the build reports back. The refresh's records needed no migration: events live in RAM,
    so the update that removes the refresh restarts the device without any, and the mesh's
    refresh command and view went with it.
35. **A short press types its key wherever it lifts** (owner, 2026-10-09). The pairing
    hand-off's keyboard acts only on a release inside the key pressed (`KEYBOARD-GEOMETRY.md`).
    A finger's last reports before it lifts can move most of a key's width, 34 px in a tap
    recorded on the panel, so a quick press lit its key and typed nothing. A press shorter than
    300 ms now types the key it came down on wherever it lifts. A longer one keeps the
    hand-off's rule, but its key reaches 16 px past its edge, and so does its pressed look.
    Typing the key under the lift instead would have typed the neighbour. Typing messages on a
    board felt better with it (owner). The design has not seen it.
36. **A tap that rolls as the finger lifts is a tap on every screen** (owner, 2026-10-12).
    Entry 35 covered only the keyboard. Every other button acts on a tap alone, so a roll of
    more than 16 px as the finger lifted lost the tap, and could scroll or turn what was under
    it. A contact held inside the 16 px for 50 ms is now a press. A press that leaves them
    becomes a drag only on a report 40 ms after it left; if it lifts first, it is a tap where it
    landed. A contact that leaves the 16 px sooner after landing, as a swipe does, is a drag at
    once, so only a drag after a press starts later. The 50 and 40 ms are chosen, not measured:
    the one recorded roll crossed the 16 px on its last report before the lift. On the keyboard,
    a long press that rolls off its key as it lifts now types it. It felt right on a board
    (owner). The design has not seen it.
37. **Open fonts replace the licensed ones** (owner, 2026-12-24). The KH Interference and PP
    Fraktion agreements forbid putting the font files in a public repository, and Marathon
    Shapiro is marked all rights reserved with no licence beside it. The owner chose the faces of
    the design system they built for the Escapement project over closer matches: Saira Expanded
    SemiBold for Shapiro, Martian Mono for KH Interference and Fraktion Mono, and Hanken Grotesk
    Light for Fraktion Sans Light, all under the SIL Open Font License. Martian Mono is cut so
    that its capitals' height and its pen step are KH Interference's, which keeps the layouts;
    `INTERFERENCE` on the compass went from 24 px to 23 px to stay in its band. Earlier entries
    name the faces of their day. Maratype stays, on entry 13's clearance. The history was
    rewritten without the old files (owner, 2026-12-26), so earlier commits do not build as they
    are.
38. **Sound, and where its setting is** (built 2026-12-24; the owner asked for sound, and has not
    yet reviewed or heard this). The device rings for messages, removals, pairings, faults, the
    start-up and the power-off, never for a touch. `SCREEN-DESIGN-BRIEF.md`, "Sounds", has the
    list. The panel's two pages are full and its captions are numbered, so SOUND is a box on the
    DEVICE page above REPLAY START-UP, with its value in it, rather than a ninth cell. It opens the
    timeout screen's stepper. The design has not seen it.
39. **What the user stories asked for** (owner chose all six steps, 2026-12-24; nothing of it has
    been judged on a board). Use cases were written by one set of reviewers who had not seen the
    screens, and another judged the screens against them. The steps are the member face's honesty,
    sensors that stopped, quicker messages, who is here, removals, and starting and lasting a
    weekend. None changes the protocol. `SCREEN-DESIGN-BRIEF.md` has each under its screen,
    "Changed since". The design has not seen any of it.
40. **A member's page finds and writes** (built 2026-12-24). MESSAGE and FIND share the row REMOVE
    had, and REMOVE is a smaller box under them, still ahead of its slide.
41. **What the device has to work with is on the DEVICE page** (built 2026-12-24) rather than on a
    page of its own as proposed: position, compass, radio and battery in words, ahead of the
    figures. The panel has no room for another cell.
42. **Removals stay as they are** (owner, 2026-12-25). It was proposed that one member's decline
    stop a removal for everyone. The rule of 2026-10-03 holds: each device decides for itself. The
    other proposal left open then, a call for help from the power key, is entry 46.
43. **Motion after Marathon's, in all five places proposed** (owner, 2026-12-24, from mock-ups on
    the real screens). The owner asked for motion that draws on Bungie's Marathon, whose style is
    taken without its artwork, since the repository is public. A slab carries a change of page, the
    clock builds in from bars, a notice flickers in and floods the panel when opened, a finished
    pairing shows a tick, and a ring fills as the compass calibrates. `SCREEN-DESIGN-BRIEF.md`,
    "Motion in cuts, as built", has the timings. The clock's build runs only on waking and after
    the start-up, so it never slows a change of page (owner). The ring departs from 4b, for that
    state alone. These are the agent's own choices, which the owner has not reviewed: every notice
    but a `RED` one flickers in; the compass and the member face keep their old entries on waking
    (until entry 44);
    the first tap on the pairing's tick only ends it. Faults and a stopped clock show at once, as
    before. The design has not seen it, and it has not run on a board.
44. **The same motion everywhere else** (asked for by the owner, 2026-12-24, on seeing
    entry 43's; built 2026-12-25). Settings, the drawer and the pages of
    each come behind the slab of a change of page instead of sliding; a tapped row floods the panel
    to open its screen; the member face and the compass build in on waking, as the clock does; what
    is given up by a slide, SEND, and power off take the panel in their colour; and a notice leaves
    as it came. `SCREEN-DESIGN-BRIEF.md`, "Motion in cuts, as built", has each. These are the
    agent's own choices, which the owner has not reviewed: which places it went to; `VIOLET` for
    the settings' slab and `WHITE` for the drawer's; the settings panel's rows no longer build in
    one by one; the row that opened a screen flickers on the way back, and the steps below it do
    not move; and power off's 300 ms fade to dark, now a flood that shuts in 467 ms. Left as they
    were: the wake's fade up (until entry 45), the dim and the fade to off (owner, 25 Sep 2026), the picker's and
    the lists' scrolling, the slide's way back, the always-on face, and the start-up. The design
    has not seen it, and it has not run on a board.
45. **No fade on waking, and a way from the always-on face** (owner, 2026-12-25). The 250 ms fade up
    is dropped, since the faces build in: a wake from the always-on face or dark is at full level
    from its first cut. The owner asked what coming from the always-on face could look like. Its
    digits are the clock's, on the same pixels, so they hold still and its dim blocks close into the
    band about them; the members' ring opens over it, and for the compass the blocks close into
    the slab. These are the agent's own choices, which the owner has not reviewed: the sequence
    itself; that a touch in the dim keeps its fade, since nothing else moves there; and that the
    pixel shift no longer moves on a wake from the always-on face, which moves with each of its own
    redraws. Going to the always-on face is still one cut. It has not run on a board.
46. **The power key calls for help** (owner, 2026-12-25, from the user stories' proposals; built the
    same day). Holding it opens a page whose slide calls the whole group, and POWER OFF is a button
    there that opens the confirmation as it was. `SCREEN-DESIGN-BRIEF.md`, "Help as built", has the
    screens and `LORA-PROTOCOL.md`, "Messages", the two message kinds. It is `ORANGE`, since `RED` is
    for faults. These are the agent's own choices, which the owner has not reviewed: each member's
    device acknowledges a call, so that the caller sees who has it, at the cost of one more private
    message a member; the notice of a call stays until touched, and comes back after the screen
    rests; the caller calls it off by a slide of its own; a member's call ends only by their word or
    after its 24 hours; and the sounds borrow others until their own are designed. The design has
    not seen it, and it has not run on a board.
47. **The cuts carried into the start-up, to rest, and below the first screens** (2026-12-25). The
    owner asked what else could take the same motion and named the start-up. These are all the
    agent's own choices, which the owner has not reviewed: the self-test opens in cuts in place of
    its 200 ms rise in level, a passed row lights instead of building its glyph, and all of them
    light on the way out; the card's last frame shuts to a band instead of going black; the way to
    the always-on face, which 45 left as one cut, runs each screen's way in
    backwards (the owner saw the clock's green band come over the compass, 2026-12-25); a tap that
    goes on to another screen floods the panel in the group's screens and the drawer as it does from
    the settings; a pairing's code lands, and its search has a running light; and what is let go
    short settles in cuts. The wordmark, its subtitle row, the pin and the fault screen keep their
    design, which already moves this way. The dim keeps its fade, which is a warning and not an
    arrival; the panel going off keeps its own; and the help page opens at once, since it is for an
    emergency. It has not run on a board.
48. **A call for help rings at OFF** (owner, 2026-12-25). SOUND at OFF silences everything but a
    member's call for help, since someone may be hurt. These are the agent's own choices, which the
    owner has not reviewed: it rings at MEDIUM then, and the SOUND screen says `HELP CALLS STILL RING`
    beside OFF. The design has not seen it, and it has not run on a board.
49. **A restart after a crash is an event** (owner, 2026-12-25). The device says so in a notice over
    the clock, once the start-up is over and the clock has built up, and the event stays in the
    drawer until dismissed. It is `ORANGE`, since the crash is over and `RED` is for a fault under
    way, and makes no sound, since the start-up has just made its own. The owner chose this from
    renders, over an entry in white with no notice. The design has not seen it, and it has not run on a
    board.
50. **A second walk of the user stories** (2026-12-25). Four agents who had not built the screens
    walked them again against the same stories. The owner had asked for that flow and offered the
    time. These are all the agent's own choices, which the owner has not reviewed. A member's call
    for help shows and rings over the drawer and over the confirmation of powering off, whose place
    it takes; it showed over neither before, so a scrolled list could hide it. A distance says how old
    the position behind it is, and none is measured from a fix that has gone. SHOW WHERE is unavailable
    without a position, since the member face then showed somebody else. A toast ignores touches for
    its first 333 ms and keeps those that begin on it to itself. An answer shows over the caller's page
    rather than closing it. The brief's "Changed since" lists have the rest. The design has not seen
    it, and it has not run on a board.
51. **Five screens from the second walk** (owner, 2026-12-25), chosen from renders beside the old
    ones, "Build all five". COMPASS in the settings asks before it forgets a finished
    calibration. The member face says large what brings its direction back, and grays the members it
    cannot point to. Within 15 m it says CLOSE in place of the arrow, which two fixes' errors swing
    there; the 15 m is a guess, not a measurement. A mismatch the other user reported is named, since
    PEER DECLINED gave no reason to distrust the pairing. A finished pairing says how to call for
    help, in fewer words than the render had, which came too near the edge of the panel. The design has
    not seen them, and they have not run on a board.
52. **A backdrop for each place** (owner, 2026-12-25), chosen from three proposals on the real screens.
    The owner found that the purple halftone made several screens look alike. The settings take
    barcodes, the group linked nodes, the events a log's lines, the messages a radio's rings, and what
    gives something up a hazard's bars in dim `ORANGE`. Power off takes the halftone in dim orange
    chevrons from another of the proposals, which the owner liked there. `SCREEN-DESIGN-BRIEF.md`,
    "Backdrops as built", has each. This replaces the halftone of entries 18 and 31, and ends 4a's
    breathing on the settings and in the drawer; the clock face and the identity are unchanged. These
    are the agent's own choices, which the owner has not reviewed: help takes the chevrons too, since
    the power key opens both and the proposal's picture showed them there; and COMPASS's START AGAIN?
    counts as giving something up. The design has not seen it, and it has not run on a board.
53. **The choices in entries 38 to 52 are approved** (owner, 2026-12-26, from the simulator). It covers
    the ones those entries mark as the agent's own and not reviewed. None of it has run on a board, so
    the motion's timing, the sounds' loudness and the colours' brightness are still to be judged there.
54. **The replay list goes round** (owner, 2026-12-26). It shows the last choice above the first and
    the first below the last, so a drag past either end now goes on to the other.
55. **Every slide that confirms something works the same** (owner, 2026-12-26). CLEAR and powering off
    now confirm at 90 % of the way, ignore a drag that starts up or down, and go back in steps when
    let go short, as the slides that leave, remove, decline and call for help did already. This
    replaces the gesture entry 14 took from CLEAR, which confirmed with the handle's middle over the
    target and put it back at once.
