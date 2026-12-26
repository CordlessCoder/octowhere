//! What the start-up leaves on the heap, in a binary of its own: the counting allocator sees
//! every thread, so no other test may run beside it.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicIsize, Ordering},
};

use embedded_graphics::prelude::Point;
use octowhere_ui::{
    chrome::FB,
    ui::{
        screens::Screen,
        settings::Page,
        startup::{Outcome, Part},
    },
};
use octowhere_ui_script::Driver;

/// The bytes allocated and not yet freed.
static LIVE: AtomicIsize = AtomicIsize::new(0);

struct Counting;

// SAFETY: every call goes to `System` unchanged; the count is a side effect.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size() as isize, Ordering::Relaxed);
        // SAFETY: the caller's obligations are `System`'s.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as isize, Ordering::Relaxed);
        // SAFETY: as for `alloc`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Plays the start-up through, drawing every frame, with a touch `skip_after` µs past the last
/// report if given, and returns what it left on the heap once the clock face has shown a while.
fn held_after_startup(skip_after: Option<u64>) -> isize {
    let mut fb = FB::boxed();
    let before = LIVE.load(Ordering::Relaxed);
    let mut driver = Driver::starting();
    driver.observe(|stage, _, _| stage.draw(&mut *fb));
    for part in Part::ALL {
        driver.wait(100_000);
        driver.boot(part, Outcome::Answered);
    }
    if let Some(after) = skip_after {
        driver.wait(after);
        driver.touch(Some(Point::new(400, 233)));
        assert!(
            !driver.stage.starting_up(),
            "the touch skipped the identity"
        );
        driver.stroke(&[]);
    }
    while driver.stage.starting_up() {
        driver.wait(100_000);
    }
    driver.wait(2_000_000);
    LIVE.load(Ordering::Relaxed) - before
}

/// How much the tap that replays the start-up frees, which holds buffers of its own.
fn freed_by_a_replay() -> isize {
    let mut driver = Driver::on(Screen::Clock);
    let mut drag = |from: Point, to: Point| {
        driver.swipe(from, to, 300_000);
        driver.settle();
        driver.wait(400_000);
    };
    // The settings' second page, its last row, and that page's end.
    drag(Point::new(233, 80), Point::new(233, 420));
    drag(Point::new(380, 250), Point::new(80, 250));
    driver.tap(Point::new(233, 366));
    driver.wait(400_000);
    assert!(matches!(driver.stage.page(), Some(Page::Device(_))));
    for _ in 0..2 {
        driver.swipe(Point::new(233, 440), Point::new(233, 80), 300_000);
    }
    driver.wait(400_000);
    driver.tap(Point::new(233, 298));
    driver.wait(400_000);
    let before = LIVE.load(Ordering::Relaxed);
    driver.tap(Point::new(233, 258));
    assert!(driver.stage.starting_up());
    before - LIVE.load(Ordering::Relaxed)
}

/// One test, since another would allocate beside it.
#[test]
fn the_start_up_holds_its_own_buffers_alone() {
    let freed = freed_by_a_replay();
    assert!(freed > 12_000, "a replay freed {freed} bytes");
    let played = held_after_startup(None);
    let skipped = held_after_startup(Some(1_500_000));
    assert!(
        skipped <= played + 1_024,
        "skipped {skipped} bytes, played through {played}"
    );
}
