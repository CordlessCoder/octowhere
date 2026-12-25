//! Core 1: the panel's bus and the flushing of each frame handed over.

use alloc::{alloc::Allocator, boxed::Box};

use defmt::{debug, info, warn};
use embassy_futures::select::{Either, select};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use embassy_time::{Duration, Instant, Timer};
use embedded_graphics::prelude::*;
use esp_hal::{
    dma_rx_buffer, dma_tx_buffer,
    gpio::{Input, InputConfig, Level, Output, OutputConfig},
    peripherals, spi,
    time::Rate,
};
use octowhere::{
    board,
    chrome::{self, Dirty, FB},
    crash::Part,
    drivers::{Display, framebuffer::Flush as _, qspi_bus::QspiBus},
    settings,
    util::{Swap, SwapThread},
};
use static_cell::{ConstStaticCell, StaticCell};

use crate::{PSRAM_HEAP, recovery, rest::Awake};

/// The panel's pins and the peripherals its bus takes.
pub struct Panel {
    pub sck: peripherals::GPIO38<'static>,
    pub sio0: peripherals::GPIO4<'static>,
    pub sio1: peripherals::GPIO5<'static>,
    pub sio2: peripherals::GPIO6<'static>,
    pub sio3: peripherals::GPIO7<'static>,
    pub cs: peripherals::GPIO12<'static>,
    pub te: peripherals::GPIO13<'static>,
    pub reset: Output<'static>,
    /// When core 0 released the panel's reset.
    pub reset_at: Instant,
    pub spi: peripherals::SPI2<'static>,
    pub dma: peripherals::DMA_CH2<'static>,
}

/// One core's half of the frame exchange.
pub type Frames = SwapThread<'static, SwapState<&'static esp_alloc::EspHeap>>;

static CORE1_STACK: ConstStaticCell<esp_hal::system::Stack<8192>> =
    ConstStaticCell::new(esp_hal::system::Stack::new());
static CORE1_EXECUTOR: StaticCell<esp_rtos::embassy::Executor> = StaticCell::new();
static SWAP: StaticCell<Swap<SwapState<&esp_alloc::EspHeap>>> = StaticCell::new();
/// Set by core 1 once the panel has started, for the frame loop's first step.
pub static DISPLAY_UP: Signal<CriticalSectionRawMutex, ()> = Signal::new();

// PERF: The unit of scheduling for embassy is a task, not an async Future - it may be beneficial to
// move some Futures into their own tasks.
#[embassy_executor::task]
async fn second_core(panel: Panel, mut swap: Frames) {
    // The panel's writes hold no lock of their own.
    let mut awake = Awake::hold();
    info!("[DISPLAY] core_started");
    let spi_config = spi::master::Config::default()
        .with_frequency(Rate::from_mhz(80))
        .with_mode(spi::Mode::_0);

    let mut dma_tx_command = dma_tx_buffer!(64).unwrap();
    let dma_rx_reply = dma_rx_buffer!(4).unwrap();
    let mut dma_tx = dma_tx_buffer!(4095 * 2).unwrap();
    let mut dma_tx_swap = dma_tx_buffer!(4095 * 2).unwrap();
    let dma_burst = esp_hal::dma::BurstConfig {
        external_memory: esp_hal::dma::ExternalBurstConfig::Size64,
        internal_memory: esp_hal::dma::InternalBurstConfig::Enabled,
    };
    dma_tx_command.set_burst_config(dma_burst).unwrap();
    dma_tx.set_burst_config(dma_burst).unwrap();
    dma_tx_swap.set_burst_config(dma_burst).unwrap();

    let te = Input::new(panel.te, InputConfig::default());
    let cs = Output::new(panel.cs, Level::High, OutputConfig::default());

    let spi = spi::master::Spi::new(panel.spi, spi_config)
        .expect("SPI failed")
        .with_sck(panel.sck)
        .with_sio0(panel.sio0)
        .with_sio1(panel.sio1)
        .with_sio2(panel.sio2)
        .with_sio3(panel.sio3)
        .with_dma(panel.dma)
        .into_async();
    let bus = QspiBus::new(
        spi,
        spi_config,
        dma_tx_command,
        dma_rx_reply,
        dma_tx,
        dma_tx_swap,
        cs,
    );
    Timer::at(panel.reset_at + Duration::from_millis(co5300::RESET_MS.into())).await;
    let mut display: Display<'_, chrome::Color> =
        Display::after_reset(bus, panel.reset, te, embassy_time::Delay, board::DISPLAY)
            .await
            .expect("display init failed");
    info!("[DISPLAY] OK");
    DISPLAY_UP.signal(());

    let mut prev_swap_spi = Duration::MIN;
    let mut first_flush = true;
    let mut sent_shift = Point::zero();
    loop {
        settings::hold_display_core_if_asked();
        recovery::heard(Part::Display);
        #[cfg(feature = "crash-test")]
        recovery::test::on_display_core();
        // The buffer core 1 starts with holds nothing until the frame loop draws it.
        if !swap.get().drawn {
            swap.swap().await;
            continue;
        }
        let state = swap.get();
        let SwapState {
            fb,
            timings,
            dirty,
            drawn: _,
            shift,
            brightness,
            display_on,
            #[cfg(feature = "damage-debug")]
            debug_changed,
        } = state;

        let start = Instant::now();

        if *display_on == Some(true) && display.display_on().await.is_err() {
            warn!("[DISPLAY] display on failed");
        }
        let is_first_flush = first_flush;
        let moved = *shift != sent_shift;
        if dirty.is_empty() && !is_first_flush && !moved {
            timings.vsync_wait = Duration::MIN;
        } else {
            if is_first_flush {
                debug!("[DISPLAY] first_flush_without_te");
                first_flush = false;
            } else {
                match select(
                    display.wait_for_te(),
                    // A wait that starts just after a pulse lasts a whole frame.
                    Timer::after(Duration::from_millis(40)),
                )
                .await
                {
                    Either::First(_) => {}
                    Either::Second(()) => warn!("[DISPLAY] te_timeout"),
                }
            }
            timings.vsync_wait = start.elapsed();
        }
        if let Some(level) = brightness.take()
            && display.set_brightness(level).await.is_err()
        {
            warn!("[DISPLAY] brightness command failed");
        }

        #[cfg(feature = "timing-log")]
        let (mut regions, mut pixels) = (0u32, 0u32);
        if is_first_flush || moved || dirty.is_full() {
            #[cfg(feature = "damage-debug")]
            let debug_full = debug_changed.is_full();
            #[cfg(not(feature = "damage-debug"))]
            let debug_full = false;
            fb.flush_moved(&mut display, *shift, debug_full)
                .await
                .expect("display flush failed");
            if moved {
                info!("[DISPLAY] shift {} {}", shift.x, shift.y);
            }
            sent_shift = *shift;
            #[cfg(feature = "timing-log")]
            {
                (regions, pixels) = (1, board::LCD_WIDTH as u32 * board::LCD_HEIGHT as u32);
            }
        } else {
            for region in dirty.rectangles(chrome::FLUSH_OVERHEAD) {
                #[cfg(feature = "damage-debug")]
                let overlay = debug_changed.intersects(&region).then_some(region);
                #[cfg(not(feature = "damage-debug"))]
                let overlay = None;
                #[cfg(feature = "timing-log")]
                {
                    regions += 1;
                    pixels += region.size.width * region.size.height;
                }
                fb.flush_region(&mut display, region, *shift, overlay)
                    .await
                    .expect("display region flush failed");
            }
        };

        if display_on.take() == Some(false) && display.display_off().await.is_err() {
            warn!("[DISPLAY] display off failed");
        }
        timings.spi_time = start.elapsed() - timings.vsync_wait;

        timings.swap_spi = prev_swap_spi;

        #[cfg(feature = "timing-log")]
        info!(
            "timing spi: vsync={}us flush={}us swap={}us regions={} pixels={}",
            timings.vsync_wait.as_micros(),
            timings.spi_time.as_micros(),
            timings.swap_spi.as_micros(),
            regions,
            pixels,
        );

        let before_swap = start.elapsed();
        // The panel shows its own copy of the frame, so nothing here needs the chip until the next.
        awake.release();
        swap.swap().await;
        awake = Awake::hold();
        prev_swap_spi = start.elapsed() - before_swap;
    }
}

#[derive(Debug, Default)]
pub struct Timings {
    pub vsync_wait: Duration,
    pub spi_time: Duration,
    pub swap_draw: Duration,
    pub swap_spi: Duration,
    pub frametime: Duration,
}

pub struct SwapState<A: Allocator = alloc::alloc::Global> {
    pub fb: Box<chrome::FB, A>,
    /// What the display core flushes from `fb`.
    pub dirty: Dirty,
    /// `fb` holds a whole frame. Until it does, it is drawn in full.
    pub drawn: bool,
    /// How far the display moves the picture against burn-in. A frame whose shift differs
    /// from the last one sent goes out whole.
    pub shift: Point,
    /// The display level to set as this frame goes out.
    pub brightness: Option<u8>,
    /// Switch the panel on before this frame goes out, or off once it has.
    pub display_on: Option<bool>,
    /// The step's own damage, which the display core outlines.
    #[cfg(feature = "damage-debug")]
    pub debug_changed: Dirty,
    pub timings: Timings,
}

impl SwapState<&'static esp_alloc::EspHeap> {
    fn new() -> Self {
        Self {
            fb: FB::alloc(&PSRAM_HEAP),
            dirty: Dirty::new(),
            drawn: false,
            shift: Point::zero(),
            brightness: None,
            display_on: None,
            #[cfg(feature = "damage-debug")]
            debug_changed: Dirty::new(),
            timings: Timings::default(),
        }
    }
}

/// Starts core 1 on the panel, and returns the frame loop's half of the exchange.
pub fn start(
    panel: Panel,
    cpu: peripherals::CPU_CTRL<'static>,
    interrupt: peripherals::FROM_CPU_INTR1<'static>,
) -> Frames {
    let swap = SWAP.init_with(|| Swap::new(SwapState::new(), SwapState::new()));
    let (frame_loop, display) = swap.split();
    esp_rtos::start_second_core(cpu, interrupt, CORE1_STACK.take(), move || {
        let executor = CORE1_EXECUTOR.init_with(esp_rtos::embassy::Executor::new);
        executor.run(|spawner| {
            spawner.spawn(second_core(panel, display).unwrap());
        })
    });
    frame_loop
}
