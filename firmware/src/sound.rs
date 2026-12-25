//! Plays the stage's sounds: the samples go out over I2S to the ES8311 codec, whose output an
//! amplifier drives the speaker with. The codec, the clocks and the amplifier run only while
//! something sounds.

use core::sync::atomic::{AtomicBool, Ordering};

use defmt::{info, warn};
use embassy_futures::yield_now;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use esp_hal::{
    Async,
    dma::DmaTxStreamBuf,
    gpio::{Level, Output, OutputConfig},
    i2s::master::{Channels, DataFormat, I2s, I2sTx, I2sTxDmaTransfer, TdmConfig},
    peripherals,
    time::Rate,
};
use octowhere::peripherals::codec::{self, Es8311};
#[cfg(feature = "sound-demo")]
use octowhere_sound::{Cue, Volume};
use octowhere_sound::{Player, SAMPLE_RATE, Sound};

use crate::{SharedI2cDevice, rest::Awake};

/// The sound to play next, which replaces one not yet started.
static NEXT: Signal<CriticalSectionRawMutex, Sound> = Signal::new();
/// A sound is waiting or playing.
static BUSY: AtomicBool = AtomicBool::new(false);
static ENDED: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// The samples waiting for the codec: 128 ms of them, so that a flash write, which stops this
/// core, does not leave it without.
const BUFFER_LEN: usize = 4096;
/// What the DMA hands back at once.
const CHUNK_LEN: usize = 1024;
/// How long the codec's supplies get to settle in silence before the amplifier is switched on,
/// which would otherwise be heard. Not measured. The first sample plays once the silence that
/// starts in the buffer has, so this must end before that does.
const SETTLE: Duration = Duration::from_millis(60);
/// How long powering off waits for a sound, more than any lasts from its start.
const LONGEST: Duration = Duration::from_millis(1_800);

type Transfer = I2sTxDmaTransfer<'static, Async, DmaTxStreamBuf>;

/// Plays `sound` as soon as it can, ending any still playing.
pub fn play(sound: Sound) {
    BUSY.store(true, Ordering::Release);
    NEXT.signal(sound);
}

/// Waits until nothing plays, for the power-off, which would cut the last sound short.
pub async fn ended() {
    let waited = with_timeout(LONGEST, async {
        while BUSY.load(Ordering::Acquire) {
            ENDED.wait().await;
        }
    });
    if waited.await.is_err() {
        warn!("[SOUND] still playing; not waiting for it");
    }
}

/// The pins and peripherals the sound takes.
pub struct Parts {
    pub i2s: peripherals::I2S0<'static>,
    pub dma: peripherals::DMA_CH0<'static>,
    pub mclk: peripherals::GPIO42<'static>,
    pub bclk: peripherals::GPIO9<'static>,
    pub ws: peripherals::GPIO45<'static>,
    pub dout: peripherals::GPIO8<'static>,
    /// Switches the amplifier on, high. The board pulls it low.
    pub amplifier: peripherals::GPIO46<'static>,
}

pub struct Speaker {
    codec: Es8311<SharedI2cDevice>,
    amplifier: Output<'static>,
    i2s: I2sTx<'static, Async>,
    /// Silence, except during [`Speaker::play`].
    buffer: DmaTxStreamBuf,
}

impl Speaker {
    pub fn new(parts: Parts, i2c: SharedI2cDevice) -> Self {
        // MCLK runs at 256 times the sample rate, which the codec's clock settings expect.
        let config = TdmConfig::new_tdm_philips()
            .with_sample_rate(Rate::from_hz(SAMPLE_RATE))
            .with_data_format(DataFormat::Data16Channel16)
            .with_channels(Channels::MONO);
        let i2s = I2s::new(parts.i2s, parts.dma, config)
            .expect("the I2S configuration is valid")
            .into_async()
            .with_mclk(parts.mclk)
            .i2s_tx
            .with_bclk(parts.bclk)
            .with_ws(parts.ws)
            .with_dout(parts.dout)
            .build();
        Self {
            codec: Es8311::new(i2c),
            amplifier: Output::new(parts.amplifier, Level::Low, OutputConfig::default()),
            i2s,
            buffer: esp_hal::dma_tx_stream_buffer!(BUFFER_LEN, CHUNK_LEN),
        }
    }

    /// Plays `sound`, and any that comes meanwhile, then switches everything off again.
    async fn play(self, sound: Sound) -> Self {
        // The transfer runs on between the waits that hold a lock for it.
        let _awake = Awake::hold();
        let Self {
            mut codec,
            mut amplifier,
            i2s,
            buffer,
        } = self;
        let mut transfer = match i2s.write(buffer) {
            Ok(transfer) => transfer,
            Err((error, i2s, buffer)) => {
                warn!("[SOUND] {} not played: {}", sound, error);
                return Self {
                    codec,
                    amplifier,
                    i2s,
                    buffer,
                };
            }
        };
        if let Err(error) = stream(&mut codec, &mut amplifier, &mut transfer, sound).await {
            warn!("[SOUND] {} cut short: {=str}", sound, error);
        }
        amplifier.set_low();
        if codec.sleep().await.is_err() {
            warn!("[SOUND] the codec did not go to sleep");
        }
        let (i2s, buffer) = transfer.stop();
        Self {
            codec,
            amplifier,
            i2s,
            buffer: silenced(buffer),
        }
    }
}

/// The buffer full of silence again, as a transfer starts with it.
fn silenced(buffer: DmaTxStreamBuf) -> DmaTxStreamBuf {
    let (descriptors, mut bytes) = buffer.split();
    bytes.fill(0);
    DmaTxStreamBuf::new(descriptors, bytes).expect("the buffer was made from these")
}

async fn stream(
    codec: &mut Es8311<SharedI2cDevice>,
    amplifier: &mut Output<'static>,
    transfer: &mut Transfer,
    mut sound: Sound,
) -> Result<(), &'static str> {
    const NO_ANSWER: &str = "the codec did not answer";
    let started = Instant::now();
    let Some(gain) = sound.volume.decibels() else {
        return Ok(());
    };
    codec.wake(gain).await.map_err(|_| NO_ANSWER)?;
    Timer::at(started + SETTLE).await;
    amplifier.set_high();

    let mut player = Player::new(sound.cue);
    let mut next = None;
    // The silence queued since the last sample. Once it fills the buffer, the sample has played.
    let mut silence = 0;
    while silence < BUFFER_LEN {
        if let Some(sound) = NEXT.try_take() {
            player.stop();
            next = Some(sound);
        }
        if transfer.available_bytes() == 0 {
            transfer
                .wait_for_available_async()
                .await
                .map_err(|_| "the samples ran out")?;
            continue;
        }
        let queued = transfer.push_with(|room| {
            let count = room.len().min(CHUNK_LEN);
            fill(&mut player, &mut room[..count])
        });
        if queued > 0 {
            silence = 0;
        } else if let Some(waiting) = next.take() {
            player = Player::new(waiting.cue);
            if waiting.volume != sound.volume
                && let Some(gain) = waiting.volume.decibels()
            {
                codec.set_volume(gain).await.map_err(|_| NO_ANSWER)?;
            }
            sound = waiting;
        } else {
            silence += transfer.push_with(|room| {
                room.fill(0);
                room.len()
            });
        }
        // Making the samples must not hold up the radio and the GNSS, which share this executor.
        yield_now().await;
    }
    Ok(())
}

/// Every cue in turn, one for each press of the BOOT key.
#[cfg(feature = "sound-demo")]
#[derive(Default)]
pub struct Demo(usize);

#[cfg(feature = "sound-demo")]
impl Demo {
    /// The next cue, at `volume`, or at the default if that is off.
    pub fn next(&mut self, volume: Volume) -> Sound {
        let cue = Cue::ALL[self.0];
        self.0 = (self.0 + 1) % Cue::ALL.len();
        info!("[SOUND] demo: {=str}", cue.name());
        Sound {
            cue,
            volume: match volume {
                Volume::Off => Volume::default(),
                volume => volume,
            },
        }
    }
}

/// Writes the player's next samples, and returns their length in bytes.
fn fill(player: &mut Player, room: &mut [u8]) -> usize {
    let samples = room.as_chunks_mut::<2>().0.iter_mut().zip(player);
    2 * samples
        .map(|(bytes, sample)| *bytes = sample.to_le_bytes())
        .count()
}

/// Plays what [`play`] asks for.
#[embassy_executor::task]
pub async fn sound_task(mut speaker: Speaker) {
    // A restart that did not cut the power may have left the codec awake.
    match speaker.codec.chip_id().await {
        Ok(codec::CHIP_ID) => info!("[SOUND] ES8311 found"),
        Ok(id) => warn!("[SOUND] unexpected codec id {=[u8]:#04x}", id),
        Err(_) => warn!("[SOUND] the codec does not answer"),
    }
    _ = speaker.codec.sleep().await;
    loop {
        let sound = NEXT.wait().await;
        // One asked for just as the last ended can find this cleared after `play` set it.
        BUSY.store(true, Ordering::Release);
        info!("[SOUND] {}", sound);
        speaker = speaker.play(sound).await;
        BUSY.store(NEXT.signaled(), Ordering::Release);
        ENDED.signal(());
    }
}
