//! The BOOT key.

use defmt::{info, warn};
use embassy_futures::select::{Either, select};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
use embassy_time::{Duration, Timer};
use esp_hal::gpio::Input;
use octowhere::ui::stage::Key as StageKey;

/// BOOT key presses, from `boot_key_task`, for the frame loop.
pub static BOOT_KEY_PRESSES: Channel<CriticalSectionRawMutex, StageKey, 2> = Channel::new();
/// A BOOT key held this long is a long press, as the power key's is.
const BOOT_KEY_LONG: Duration = Duration::from_secs(1);
/// How long the BOOT key's level must hold before a press or a release counts.
const BOOT_KEY_SETTLE: Duration = Duration::from_millis(20);

/// Reads the BOOT key on GPIO0, which the key pulls to ground, and passes its presses to the
/// frame loop. A long press goes out as soon as the key has been held for it.
#[embassy_executor::task]
pub async fn boot_key_task(mut key: Input<'static>) {
    #[cfg(feature = "crash-test")]
    let mut picked = 0;
    loop {
        key.wait_for_low().await;
        Timer::after(BOOT_KEY_SETTLE).await;
        if key.is_high() {
            continue;
        }
        let press = match select(
            key.wait_for_high(),
            Timer::after(BOOT_KEY_LONG - BOOT_KEY_SETTLE),
        )
        .await
        {
            Either::First(()) => StageKey::Short,
            Either::Second(()) => StageKey::Long,
        };
        let name = match press {
            StageKey::Short => "Short",
            StageKey::Long => "Long",
        };
        info!("[KEY] BOOT {}", name);
        if BOOT_KEY_PRESSES.try_send(press).is_err() {
            warn!("[KEY] BOOT queue full, {} dropped", name);
        }
        key.wait_for_high().await;
        Timer::after(BOOT_KEY_SETTLE).await;
        #[cfg(feature = "crash-test")]
        crate::recovery::test::pressed(press, &mut picked);
    }
}
