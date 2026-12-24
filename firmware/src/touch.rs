//! The touch controller, and the reads of it that wait for the frame loop.

use core::cell::RefCell;

use defmt::warn;
use embassy_futures::select::{Either4, select4};
use embassy_sync::{
    blocking_mutex::{Mutex as BlockingMutex, raw::CriticalSectionRawMutex},
    signal::Signal,
};
use embassy_time::{Duration, Timer};
use esp_hal::gpio::{Input, Output};
use octowhere::{
    peripherals::touch::{Cst9217, TouchData},
    util::{Place, TouchKind, place_touch},
};

use crate::SharedI2cDevice;

/// Asks `touch_task` to read the controller without waiting for its report.
pub static TOUCH_POLL: Signal<CriticalSectionRawMutex, ()> = Signal::new();
/// Whether the stage wants the controller in gesture mode, reporting only the gestures that can
/// wake a resting screen, from the frame loop for `touch_task`.
pub static TOUCH_WAKE_GESTURES: Signal<CriticalSectionRawMutex, bool> = Signal::new();
/// Reads of the touch controller the frame loop has not taken, oldest first: see
/// [`put_touch_read`].
static TOUCH_READS: BlockingMutex<CriticalSectionRawMutex, RefCell<heapless::Deque<TouchRead, 2>>> =
    BlockingMutex::new(RefCell::new(heapless::Deque::new()));
static TOUCH_READY: Signal<CriticalSectionRawMutex, ()> = Signal::new();

pub type TouchRead = Result<TouchData, ()>;

fn touch_kind(read: &TouchRead) -> TouchKind {
    match read {
        Ok(TouchData::Points(points)) if !points.is_empty() => TouchKind::Contact,
        Ok(
            TouchData::Points(_)
            | TouchData::Lifted(_)
            | TouchData::Gesture(_)
            | TouchData::CoverGesture,
        ) => TouchKind::Kept,
        Ok(TouchData::Stale) | Err(()) => TouchKind::Stale,
    }
}

/// Queues a read for the frame loop without waiting for it to be taken, as [`place_touch`]
/// places it.
fn put_touch_read(read: TouchRead) {
    TOUCH_READS.lock(|reads| {
        let mut reads = reads.borrow_mut();
        let back = reads.back().map(touch_kind);
        match place_touch(touch_kind(&read), back, reads.is_full()) {
            Place::Push => _ = reads.push_back(read),
            Place::Replace => {
                if let Some(back) = reads.back_mut() {
                    *back = read;
                }
            }
            Place::Drop => {}
        }
    });
    TOUCH_READY.signal(());
}

/// Waits for the oldest read the frame loop has not taken.
pub async fn take_touch_read() -> TouchRead {
    loop {
        if let Some(read) = TOUCH_READS.lock(|reads| reads.borrow_mut().pop_front()) {
            return read;
        }
        TOUCH_READY.wait().await;
    }
}

/// Reads the touch controller when it signals a report, or when the frame loop asks through
/// `TOUCH_POLL`, and queues each read for the frame loop. Puts the controller in and out of
/// gesture mode as `TOUCH_WAKE_GESTURES` asks, trying again each second until it switches.
#[embassy_executor::task]
pub async fn touch_task(mut touch: TouchDriver) {
    const RETRY: Duration = Duration::from_secs(1);
    let mut gestures = false;
    let mut wanted = false;
    loop {
        if gestures != wanted {
            let switched = if wanted {
                touch.enter_gesture_mode().await.is_ok()
            } else {
                touch.leave_gesture_mode().await.is_ok()
            };
            if switched {
                gestures = wanted;
            } else {
                warn!("[TOUCH] switching gesture mode to {} failed", wanted);
            }
        }
        let retry = async {
            if gestures == wanted {
                core::future::pending::<()>().await;
            }
            Timer::after(RETRY).await;
        };
        match select4(
            touch.wait_for_touch(),
            TOUCH_POLL.wait(),
            TOUCH_WAKE_GESTURES.wait(),
            retry,
        )
        .await
        {
            Either4::First(Err(_)) | Either4::Fourth(()) => continue,
            Either4::Third(asked) => {
                wanted = asked;
                continue;
            }
            Either4::First(Ok(())) | Either4::Second(()) => {}
        }
        let read = touch.read_touch_data().await.map_err(|_| ());
        // A poll asked for while this read ran is answered by it.
        TOUCH_POLL.reset();
        put_touch_read(read);
    }
}

pub type TouchDriver =
    Cst9217<SharedI2cDevice, Input<'static>, Output<'static>, embassy_time::Delay>;
