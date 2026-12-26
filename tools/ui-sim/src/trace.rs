//! What every scene draws and asks for, step by step, as text two builds can be compared by. A
//! change that should leave the screens alone leaves every line's picture and effects as they
//! were; its damage may change, and the comparison says by how much.

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    fs,
    hash::Hasher as _,
    ops::Range,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

use embedded_graphics::prelude::Point;
use octowhere_ui::{
    chrome::{Clip, Dirty, FB},
    ui::{shift, stage::Stage},
};
use octowhere_ui_script::{Driver, FRAME};

use crate::{
    HEIGHT, WIDTH, buttons, caption,
    scenes::{self, Scene},
};

const BYTES: usize = 2;

/// Each row's bytes within `reach` pixels past the glass. Beyond it a buffer keeps whatever was
/// drawn there, which nobody sees.
fn seen(reach: i32) -> Vec<Range<usize>> {
    let radius = WIDTH as f32 / 2.0 + reach as f32;
    (0..HEIGHT)
        .map(|y| {
            let dy = y as f32 + 0.5 - HEIGHT as f32 / 2.0;
            let half = (radius * radius - dy * dy).max(0.0).sqrt();
            let middle = WIDTH as f32 / 2.0;
            let from = (middle - half).ceil().max(0.0) as usize;
            let to = ((middle + half).floor() as usize).min(WIDTH);
            (y * WIDTH + from) * BYTES..(y * WIDTH + to.max(from)) * BYTES
        })
        .collect()
}

fn hash(fb: &FB, rows: &[Range<usize>]) -> u64 {
    // Its keys are fixed, so two builds hash a picture alike.
    let mut hasher = std::hash::DefaultHasher::new();
    for row in rows {
        hasher.write(&fb.buffer()[row.clone()]);
    }
    hasher.finish()
}

/// The two framebuffers the frame loop draws in turn, each repainting the step before's damage
/// as well as its own, and the panel, which is sent only the step's own.
struct Buffers {
    buffers: [Box<FB>; 2],
    drawn: [bool; 2],
    next: usize,
    previous: Dirty,
    panel: Box<FB>,
    /// The pixel shift of the last frame sent. The display core sends the whole frame when it
    /// changes.
    sent: Option<Point>,
}

impl Buffers {
    fn new() -> Self {
        Self {
            buffers: [FB::boxed(), FB::boxed()],
            drawn: [false; 2],
            next: 0,
            previous: Dirty::new_full(),
            panel: FB::boxed(),
            sent: None,
        }
    }

    fn draw(&mut self, stage: &Stage) -> &FB {
        let mut repaint = self.previous.clone();
        repaint.extend(stage.changed());
        self.previous = stage.changed().clone();
        let index = self.next;
        self.next ^= 1;
        let fb = &mut *self.buffers[index];
        if repaint.is_full() || !self.drawn[index] {
            self.drawn[index] = true;
            stage.draw(fb);
        } else if !repaint.is_empty() {
            stage.draw(&mut Clip::new(fb, &repaint));
        }
        fb
    }

    /// Draws the step and sends it, and returns what the panel then shows.
    fn show(&mut self, stage: &Stage) -> &FB {
        let index = self.next;
        self.draw(stage);
        let (from, to) = (self.buffers[index].buffer(), self.panel.buffer_mut());
        let shift = stage.shift();
        let moved = self.sent.replace(shift) != Some(shift);
        if moved || stage.changed().is_full() {
            to.copy_from_slice(from);
        } else {
            for y in 0..HEIGHT {
                for (left, right) in stage.changed().spans(y as i32) {
                    let row = |x: i32| (y * WIDTH + x as usize) * BYTES;
                    to[row(left)..row(right)].copy_from_slice(&from[row(left)..row(right)]);
                }
            }
        }
        &self.panel
    }
}

/// When the steps came after which something is wrong.
struct Faults {
    /// The panel shows something other than the stage drawn whole.
    stale: Vec<u64>,
    /// The stage stands still with its next change already past, which would keep the frame loop
    /// running without a wait.
    overdue: Vec<u64>,
}

/// Plays `scene` and returns a line for each step, and the times of the faulty ones.
fn trace(scene: &Scene) -> (String, Faults) {
    caption::clear();
    buttons::clear();
    let (within_shift, within_glass) = (seen(shift::REACH), seen(0));
    let mut lines = String::new();
    let mut faults = Faults {
        stale: Vec::new(),
        overdue: Vec::new(),
    };
    let mut whole = FB::boxed();
    let mut buffers = Buffers::new();
    let mut lit = true;
    let mut driver = Driver::new();
    driver.observe(|stage, update, now| {
        lit = update.display_on.unwrap_or(lit);
        // The start-up always shows unshifted.
        let rows = if stage.starting_up() {
            &within_glass
        } else {
            &within_shift
        };
        // The stage leaves its buffers alone while the panel is off, since nothing shows.
        let shown = hash(buffers.show(stage), rows);
        let picture = if lit {
            stage.draw(&mut *whole);
            let picture = hash(&whole, rows);
            if shown != picture {
                faults.stale.push(now);
            }
            format!("{picture:016x}")
        } else {
            "off".into()
        };
        if !stage.is_animating()
            && !stage.in_contact()
            && stage.next_change().is_some_and(|due| due + FRAME < now)
        {
            faults.overdue.push(now);
        }
        let changed = stage.changed();
        let damage = if changed.is_full() {
            (WIDTH * HEIGHT) as u32
        } else {
            changed.pixels()
        };
        let shift = stage.shift();
        writeln!(
            lines,
            "{now}\t{damage}\t{picture}\t{} {} {} {} {:?} ({}, {}) {update:?}",
            u8::from(stage.is_changing()),
            u8::from(stage.is_animating()),
            u8::from(stage.in_contact()),
            u8::from(stage.watches_for_wake()),
            stage.next_change(),
            shift.x,
            shift.y,
        )
        .expect("writing to a string");
    });
    (scene.run)(&mut driver);
    drop(driver);
    (lines, faults)
}

/// Traces every scene into `directory`, a file each. Returns whether no step was at fault.
pub fn write(directory: &Path) -> bool {
    fs::create_dir_all(directory).expect("creating the trace's directory");
    let next = AtomicUsize::new(0);
    let sound = AtomicUsize::new(0);
    let workers = thread::available_parallelism().map_or(1, usize::from);
    thread::scope(|scope| {
        for _ in 0..workers.min(scenes::SCENES.len()) {
            scope.spawn(|| {
                while let Some(scene) = scenes::SCENES.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let (lines, faults) = trace(scene);
                    let path = directory.join(scene.name).with_extension("tsv");
                    fs::write(&path, lines).expect("writing a trace");
                    let mut clean = true;
                    for (steps, what) in [
                        (faults.stale, "leave the panel stale"),
                        (faults.overdue, "wait for a change already past"),
                    ] {
                        if let Some(first) = steps.first() {
                            clean = false;
                            let count = steps.len();
                            println!("{}: {count} steps {what}, the first at {first}", scene.name);
                        }
                    }
                    sound.fetch_add(usize::from(clean), Ordering::Relaxed);
                }
            });
        }
    });
    sound.into_inner() == scenes::SCENES.len()
}

/// Compares two directories of traces, scene by scene. Returns whether every scene is in both
/// and shows the same pictures and asks for the same things at every step.
pub fn compare(before: &Path, after: &Path) -> bool {
    let (before, after) = (read(before), read(after));
    let mut same = true;
    let (mut was, mut is) = (0, 0);
    for name in before
        .keys()
        .chain(after.keys().filter(|&name| !before.contains_key(name)))
    {
        let (Some(old), Some(new)) = (before.get(name), after.get(name)) else {
            println!("{name}: in one trace only");
            same = false;
            continue;
        };
        let sum = |lines: &[Line]| lines.iter().map(|line| line.damage).sum::<u64>();
        was += sum(old);
        is += sum(new);
        if sum(old) != sum(new) {
            println!("{name}: damage {} -> {}", sum(old), sum(new));
        }
        let differs = |field: fn(&Line) -> &str| {
            let mut steps = old
                .iter()
                .zip(new)
                .filter(|(old, new)| field(old) != field(new));
            let first = steps.next()?;
            Some((first, 1 + steps.count()))
        };
        if let Some(((old, _), count)) = differs(|line| &line.picture) {
            println!("{name}: {count} pictures differ, the first at {}", old.now);
            same = false;
        }
        if let Some(((old, new), count)) = differs(|line| &line.effects) {
            println!(
                "{name}: {count} steps' effects differ, the first at {}\n  - {}\n  + {}",
                old.now, old.effects, new.effects
            );
            same = false;
        }
        if old.len() != new.len() {
            println!("{name}: {} steps -> {}", old.len(), new.len());
            same = false;
        }
    }
    let verdict = if same { "the same" } else { "different" };
    println!("{} scenes, {verdict}; damage {was} -> {is}", before.len());
    same
}

struct Line {
    now: String,
    damage: u64,
    picture: String,
    effects: String,
}

fn read(directory: &Path) -> BTreeMap<String, Vec<Line>> {
    fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("reading {}: {error}", directory.display()))
        .map(|entry| entry.expect("reading the trace's directory").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "tsv"))
        .map(|path| {
            let name = path.file_stem().expect("a trace has a name");
            let lines = fs::read_to_string(&path).expect("reading a trace");
            let lines = lines
                .lines()
                .map(|line| {
                    let mut fields = line.splitn(4, '\t').map(str::to_owned);
                    let mut field = || fields.next().expect("a trace's line has four fields");
                    Line {
                        now: field(),
                        damage: field().parse().expect("damage is a number"),
                        picture: field(),
                        effects: field(),
                    }
                })
                .collect();
            (name.to_string_lossy().into_owned(), lines)
        })
        .collect()
}

/// Plays `names`, or every scene, on one thread and writes nothing, drawing each step as the
/// frame loop would if `draw`.
pub fn run(names: &[String], draw: bool) {
    let all = || scenes::SCENES.iter().collect();
    let scenes: Vec<&Scene> = if names.is_empty() {
        all()
    } else {
        names.iter().map(|name| scenes::find(name)).collect()
    };
    for scene in scenes {
        caption::clear();
        buttons::clear();
        let mut buffers = Buffers::new();
        let mut driver = Driver::new();
        driver.observe(|stage, _, _| {
            if draw {
                buffers.draw(stage);
            }
        });
        (scene.run)(&mut driver);
    }
}
