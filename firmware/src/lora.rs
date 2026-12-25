//! The LoRa radio: its start-up, its RF switch behind the I/O expander, and the task that owns it.

#[cfg(any(feature = "lora-link-tx", feature = "lora-link-rx"))]
use defmt::warn;
use defmt::{debug, error, info};
#[cfg(any(feature = "lora-link-tx", feature = "lora-link-rx"))]
use embassy_futures::select::{Either, select};
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex,
    mutex::{Mutex, MutexGuard},
};
use embassy_time::{Duration, Timer};
use embedded_hal_async::spi::{ErrorType, Operation, SpiDevice};
use embedded_hal_bus::spi::ExclusiveDevice;
use esp_hal::{
    gpio::{Input, Level, Output, OutputConfig},
    peripherals, spi,
    time::Rate,
};
use octowhere::{board, ui::startup::Outcome};
use sx127xlora::{Sx1272, driver::Sx1272Lora, types::Sx127xLoraConfig};
use tca9554::Tca9554;

use crate::{I2cBus, PSRAM_HEAP, SharedI2cDevice, mesh, rest::Awake};

type LoraSpi = AwakeSpi<
    ExclusiveDevice<
        spi::master::Spi<'static, esp_hal::Async>,
        Output<'static>,
        embassy_time::Delay,
    >,
>;
pub type SensorLora = Sx1272Lora<LoraSpi>;

/// Keeps the chip awake through each transaction, which esp-hal does not for an SPI without DMA.
pub struct AwakeSpi<D>(D);

impl<D: ErrorType> ErrorType for AwakeSpi<D> {
    type Error = D::Error;
}

impl<D: SpiDevice> SpiDevice for AwakeSpi<D> {
    async fn transaction(
        &mut self,
        operations: &mut [Operation<'_, u8>],
    ) -> Result<(), Self::Error> {
        let _awake = Awake::hold();
        self.0.transaction(operations).await
    }
}

type I2cBusGuard<'a> = MutexGuard<'a, CriticalSectionRawMutex, I2cBus>;

pub struct LoraPath {
    bus: &'static Mutex<CriticalSectionRawMutex, I2cBus>,
    output: u8,
}

impl LoraPath {
    pub fn new(bus: &'static Mutex<CriticalSectionRawMutex, I2cBus>, output: u8) -> Self {
        Self { bus, output }
    }

    /// Takes the I2C bus, so that nothing else on it comes between what the holder does next.
    pub async fn lock(&mut self) -> HeldPath<'_> {
        let bus = self.bus;
        HeldPath {
            bus: bus.lock().await,
            path: self,
        }
    }

    pub async fn receive(&mut self) -> Result<(), ()> {
        self.lock().await.receive().await
    }
}

/// The RF switch with the I2C bus held. The path's own switches take the bus, so they are out
/// of reach until this is dropped. That holds because the guard carries the path's lifetime: a
/// `'static` guard would compile, and end the borrow at its last use with the bus still held.
pub struct HeldPath<'a> {
    path: &'a mut LoraPath,
    bus: I2cBusGuard<'a>,
}

impl HeldPath<'_> {
    const RX: u8 = 1 << board::EXIO_LORA_RX_SWITCH;
    const TX: u8 = 1 << board::EXIO_LORA_TX_SWITCH;

    pub async fn receive(&mut self) -> Result<(), ()> {
        self.write_output((self.path.output | Self::RX) & !Self::TX)
            .await
    }

    pub async fn transmit(&mut self) -> Result<(), ()> {
        self.write_output((self.path.output | Self::TX) & !Self::RX)
            .await
    }

    async fn write_output(&mut self, output: u8) -> Result<(), ()> {
        Tca9554::new(&mut *self.bus, board::EXPANDER)
            .write_output(output)
            .await
            .map_err(|_| ())?;
        self.path.output = output;
        Ok(())
    }
}

pub struct RadioTask {
    pub lora: SensorLora,
    pub dio0: Input<'static>,
    pub path: LoraPath,
    pub mesh: mesh::Start,
}

/// Owns the radio: the mesh, or a link test in its place.
#[embassy_executor::task]
pub async fn radio_task(task: RadioTask) {
    #[cfg(feature = "lora-link-tx")]
    link_tx(task).await;
    #[cfg(feature = "lora-link-rx")]
    link_rx(task).await;
    #[cfg(not(any(feature = "lora-link-tx", feature = "lora-link-rx")))]
    {
        let RadioTask {
            lora,
            dio0,
            path,
            mesh,
        } = task;
        mesh::Mesh::new(
            mesh::BoardRadio::new(lora, dio0, path),
            mesh::BoardTime,
            mesh::BoardRandom,
            mesh::BoardDevice,
            mesh::BoardGroupStore,
            &PSRAM_HEAP,
            mesh,
        )
        .await
        .run(&mesh::BoardCommands)
        .await;
    }
}

#[cfg(feature = "lora-link-tx")]
async fn link_tx(task: RadioTask) -> ! {
    use sx127xlora::types::TxDone;
    let RadioTask {
        mut lora,
        mut dio0,
        mut path,
        ..
    } = task;
    lora.map_dio0::<TxDone>().await.unwrap();
    let mut sequence = 0u32;
    loop {
        Timer::after(Duration::from_millis(250)).await;
        let mut payload = *b"OWLK\0\0\0\0";
        payload[4..].copy_from_slice(&sequence.to_be_bytes());
        if path.lock().await.transmit().await.is_err() {
            warn!("[LORA] LINK_TX_SWITCH_FAILED");
            continue;
        }
        if lora.tx(&payload).await.is_err() {
            warn!("[LORA] LINK_TX_FAILED");
        } else {
            match select(
                dio0.wait_for_rising_edge(),
                Timer::after(Duration::from_secs(2)),
            )
            .await
            {
                Either::First(()) => {
                    info!("[LORA] LINK_TX_DONE sequence={}", sequence);
                    let _ = lora.clear_interrupt::<TxDone>().await;
                }
                Either::Second(()) => warn!("[LORA] LINK_TX_TIMEOUT"),
            }
        }
        sequence = sequence.wrapping_add(1);
        let _ = path.receive().await;
    }
}

#[cfg(feature = "lora-link-rx")]
async fn link_rx(task: RadioTask) -> ! {
    use sx127xlora::types::RxDone;
    let RadioTask {
        mut lora,
        mut dio0,
        mut path,
        ..
    } = task;
    lora.map_dio0::<RxDone>().await.unwrap();
    if path.receive().await.is_err() {
        warn!("[LORA] LINK_RX_SWITCH_FAILED");
    }
    // Continuous receive stays listening between packets, so none is missed while one is
    // read out.
    if lora.rx(None).await.is_err() {
        warn!("[LORA] LINK_RX_START_FAILED");
    }
    info!("[LORA] LINK_RX_START");
    loop {
        // DIO0 stays high until RxDone is cleared, so a level wait cannot miss a packet.
        match select(dio0.wait_for_high(), Timer::after(Duration::from_secs(2))).await {
            Either::First(()) => match lora.rx_packet().await {
                Ok(packet) => info!(
                    "[LORA] LINK_RX_OK len={} rssi={} snr_raw={} payload={}",
                    packet.length,
                    packet.rssi,
                    packet.snr_raw,
                    packet.payload(),
                ),
                Err(_) => warn!("[LORA] LINK_RX_PACKET_FAILED"),
            },
            Either::Second(()) => warn!("[LORA] LINK_RX_TIMEOUT"),
        }
        let _ = lora.clear_all_interrupts().await;
    }
}

/// Holds the radio in reset, then releases it listening. The GNSS reset is left released, since a
/// reset clears the module's time; `pulse_gnss_reset` resets it when it has to be.
pub async fn reset_lora(i2c: SharedI2cDevice) -> Result<(), ()> {
    let mut exio = Tca9554::new(i2c, board::EXPANDER);
    let gps_reset = 1 << board::EXIO_GPS_RESET;
    let lora_reset = 1 << board::EXIO_LORA_RESET;
    let lora_rx_switch = 1 << board::EXIO_LORA_RX_SWITCH;
    let lora_tx_switch = 1 << board::EXIO_LORA_TX_SWITCH;
    let fail = |_| ();
    exio.init().await.map_err(fail)?;
    // Set while every pin is still an input, so no output starts high and then falls. The GNSS
    // reset's bit stays low in every write, for `pulse_gnss_reset`.
    exio.write_output(!(gps_reset | lora_reset | lora_tx_switch))
        .await
        .map_err(fail)?;
    let output_mask = lora_reset | lora_rx_switch | lora_tx_switch;
    exio.write_direction(!output_mask).await.map_err(fail)?;
    info!("[TCA9554] OK");
    Timer::after(Duration::from_millis(10)).await;
    exio.write_output(!(gps_reset | lora_tx_switch))
        .await
        .map_err(fail)?;
    Timer::after(Duration::from_micros(200)).await;
    exio.write_output(!(gps_reset | lora_reset | lora_tx_switch))
        .await
        .map_err(fail)?;
    Timer::after(Duration::from_millis(10)).await;
    let direction = exio.read_direction().await.map_err(fail)?;
    debug!("[TCA9554] direction={=u8:#04x}", direction);
    Ok(())
}

pub async fn start_lora(
    spi: peripherals::SPI3<'static>,
    sck: peripherals::GPIO16<'static>,
    mosi: peripherals::GPIO43<'static>,
    miso: peripherals::GPIO17<'static>,
    cs: peripherals::GPIO18<'static>,
) -> Result<SensorLora, Outcome> {
    let config = spi::master::Config::default()
        .with_frequency(Rate::from_mhz(8))
        .with_mode(spi::Mode::_0);
    let spi = spi::master::Spi::new(spi, config)
        .expect("LoRa SPI failed")
        .with_sck(sck)
        .with_mosi(mosi)
        .with_miso(miso)
        .into_async();
    let cs = Output::new(cs, Level::High, OutputConfig::default());
    let spi = AwakeSpi(ExclusiveDevice::new(spi, cs, embassy_time::Delay).expect("LoRa CS failed"));
    let mut config = Sx127xLoraConfig::for_variant::<Sx1272>();
    config.auto_optimize = true;
    config.use_crc = true;
    match Sx1272Lora::new_with_config(spi, config).await {
        Ok(lora) => {
            info!("[LORA] init_ok");
            Ok(lora)
        }
        // A bus with nothing on it reads all zeros or all ones.
        Err(sx127xlora::driver::Sx127xError::InvalidVersion(version @ (0x00 | 0xFF))) => {
            error!(
                "[LORA] init_failed reason=no_chip version={=u8:#04x}",
                version
            );
            Err(Outcome::NoReply)
        }
        Err(sx127xlora::driver::Sx127xError::InvalidVersion(version)) => {
            error!(
                "[LORA] init_failed reason=invalid_version version={=u8:#04x}",
                version
            );
            Err(Outcome::BadReply)
        }
        Err(sx127xlora::driver::Sx127xError::SPI(_)) => {
            error!("[LORA] init_failed reason=spi");
            Err(Outcome::NoReply)
        }
        Err(_) => {
            error!("[LORA] init_failed reason=configuration");
            Err(Outcome::BadReply)
        }
    }
}
