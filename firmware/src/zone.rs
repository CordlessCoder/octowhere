//! The time zone the clocks show: where the last fix put it, or the one chosen by hand.

use core::cell::Cell;

use defmt::info;
use embassy_futures::select::{Either, select};
use embassy_sync::{
    blocking_mutex::{Mutex as BlockingMutex, raw::CriticalSectionRawMutex},
    signal::Signal,
};
use embassy_time::{Duration, Instant};
use octowhere::{
    settings,
    tz::{self, DATABASE},
    ui::clock::{ZoneId, ZoneMode, ZoneState},
};

use crate::saves;

/// A zone choice from the settings panel, for `zone_task`, which owns the zone.
pub static ZONE_CHOICE: Signal<CriticalSectionRawMutex, ZoneChoice> = Signal::new();
/// The latest fix's latitude and longitude, from `sensor_task` for `zone_task`.
pub static ZONE_FIX: Signal<CriticalSectionRawMutex, (i32, i32)> = Signal::new();
/// The zone the clocks show, from `zone_task` for `sensor_task`.
pub static ZONE_STATE: BlockingMutex<CriticalSectionRawMutex, Cell<ZoneState>> =
    BlockingMutex::new(Cell::new(ZoneState {
        mode: ZoneMode::Automatic,
        zone: None,
    }));

#[derive(Clone, Copy)]
pub enum ZoneChoice {
    Manual(ZoneId),
    Automatic,
    /// Settings were cleared: automatic, with no zone chosen by hand.
    Cleared,
}

/// Moving this far from where the zone was last looked up, in 1e-7 degrees on either axis, looks
/// it up again. The boundaries are simplified to about this.
const ZONE_LOOKUP_DISTANCE_E7: i32 = 100_000;

/// The zone the clocks show, and where GNSS last placed the device for the automatic one.
pub struct ZoneTracker {
    mode: ZoneMode,
    manual: Option<ZoneId>,
    automatic: Option<ZoneId>,
    looked_up_at: Option<(i32, i32)>,
}

impl ZoneTracker {
    /// The zone as stored, to be looked up at the first fix in automatic mode.
    pub fn new(mode: ZoneMode, manual: Option<ZoneId>, automatic: Option<ZoneId>) -> Self {
        Self {
            mode,
            manual,
            automatic,
            looked_up_at: None,
        }
    }

    fn choose(&mut self, choice: ZoneChoice) {
        match choice {
            ZoneChoice::Manual(zone) => {
                self.mode = ZoneMode::Manual;
                self.manual = Some(zone);
            }
            ZoneChoice::Automatic | ZoneChoice::Cleared => {
                self.mode = ZoneMode::Automatic;
                // Look the zone up at the next fix, wherever it is.
                self.looked_up_at = None;
                if matches!(choice, ZoneChoice::Cleared) {
                    self.manual = None;
                    self.automatic = None;
                }
            }
        }
    }

    pub fn state(&self) -> ZoneState {
        ZoneState {
            mode: self.mode,
            zone: match self.mode {
                ZoneMode::Automatic => self.automatic,
                ZoneMode::Manual => self.manual,
            },
        }
    }

    /// Looks up the zone at a fix, if automatic mode wants it, a step at a time so the other
    /// tasks on this core keep running. Returns a zone it newly found.
    async fn follow(&mut self, latitude: i32, longitude: i32) -> Option<ZoneId> {
        let moved = self
            .looked_up_at
            .is_none_or(|(last_latitude, last_longitude)| {
                latitude.abs_diff(last_latitude) >= ZONE_LOOKUP_DISTANCE_E7 as u32
                    || longitude.abs_diff(last_longitude) >= ZONE_LOOKUP_DISTANCE_E7 as u32
            });
        if self.mode != ZoneMode::Automatic || !moved {
            return None;
        }
        let started = Instant::now();
        let mut search = DATABASE.locate(latitude, longitude);
        let (mut steps, mut longest) = (0, Duration::MIN);
        let found = loop {
            let step = Instant::now();
            let progress = search.step();
            longest = longest.max(step.elapsed());
            steps += 1;
            match progress {
                tz::Progress::Searching => embassy_futures::yield_now().await,
                tz::Progress::Found(zone) => break Some(zone),
                tz::Progress::Nowhere => break None,
            }
        };
        self.looked_up_at = Some((latitude, longitude));
        info!(
            "[ZONE] {=str} after {} steps in {}us, longest {}us",
            found.map_or("none", |zone| zone.name),
            steps,
            started.elapsed().as_micros(),
            longest.as_micros(),
        );
        // A fix in a sliver between the simplified boundaries keeps the zone it had.
        let found = found?.id;
        (self.automatic != Some(found)).then(|| {
            self.automatic = Some(found);
            found
        })
    }
}

/// Follows the zone under each fix, and the zone chosen in the settings panel. It stays in thread
/// mode: a lookup yields between its steps, and a yield on `BUS_EXECUTOR` would run it again at
/// once, starving the frame loop for the whole lookup.
#[embassy_executor::task]
pub async fn zone_task(mut zones: ZoneTracker) {
    loop {
        match select(ZONE_FIX.wait(), ZONE_CHOICE.wait()).await {
            Either::First((latitude, longitude)) => {
                if let Some(zone) = zones.follow(latitude, longitude).await {
                    saves::queue(settings::Write::AutomaticZone(zone));
                }
            }
            Either::Second(choice) => zones.choose(choice),
        }
        ZONE_STATE.lock(|state| state.set(zones.state()));
    }
}
