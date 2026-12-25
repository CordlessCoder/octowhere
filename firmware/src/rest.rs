//! What the chip saves while the screen rests: light sleep between the tasks' work. It is a
//! feature, off by default, and without it this does nothing.

#[cfg(feature = "light-sleep")]
use esp_hal::rtc_cntl::WakeLock;

/// Keeps the chip out of light sleep until it is dropped. A driver waiting on a transfer that
/// esp-hal takes no lock for needs one: light sleep stops the peripheral's clock halfway.
pub struct Awake {
    #[cfg(feature = "light-sleep")]
    _lock: WakeLock,
}

impl Awake {
    pub fn hold() -> Self {
        Self {
            #[cfg(feature = "light-sleep")]
            _lock: WakeLock::new(),
        }
    }

    pub fn release(self) {}
}

/// Whether the screen rests, as the chip was last set up for.
pub struct Rest {
    /// Held while the screen does not rest.
    awake: Option<Awake>,
}

impl Rest {
    /// Starts awake, which `awake` has held since before the scheduler could sleep.
    pub fn new(awake: Awake) -> Self {
        Self { awake: Some(awake) }
    }

    /// Lets the chip save while the screen rests, and has it back at full speed before anything
    /// is drawn once it does not.
    pub fn set(&mut self, resting: bool) {
        if resting == self.awake.is_none() {
            return;
        }
        self.awake = (!resting).then(Awake::hold);
    }
}
