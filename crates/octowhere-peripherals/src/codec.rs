// ES8311 audio codec, which turns the I2S samples into the signal the speaker's amplifier takes.
// Playback only: its microphone side stays off.
// References: Espressif's es8311.c in esp_codec_dev, and Linux's sound/soc/codecs/es8311.c
// I2C address 0x18, with the board pulling its CE pin low
use embassy_time::Timer;
use embedded_hal_async::i2c::I2c;

use crate::i2c_helper;

const ES8311_ADDR: u8 = 0x18;

// Registers
const REG_RESET: u8 = 0x00;
const REG_CLOCK_ON: u8 = 0x01;
const REG_CLOCK_PRE: u8 = 0x02;
const REG_ADC_OVERSAMPLING: u8 = 0x03;
const REG_DAC_OVERSAMPLING: u8 = 0x04;
const REG_CLOCK_DIVIDERS: u8 = 0x05;
const REG_BCLK_DIVIDER: u8 = 0x06;
const REG_LRCK_HIGH: u8 = 0x07;
const REG_LRCK_LOW: u8 = 0x08;
const REG_SERIAL_IN: u8 = 0x09;
const REG_SERIAL_OUT: u8 = 0x0A;
const REG_POWER_UP_A: u8 = 0x0B;
const REG_POWER_UP_B: u8 = 0x0C;
const REG_ANALOG_POWER: u8 = 0x0D;
const REG_ADC_POWER: u8 = 0x0E;
const REG_BIAS_A: u8 = 0x10;
const REG_BIAS_B: u8 = 0x11;
const REG_DAC_POWER: u8 = 0x12;
const REG_OUTPUT: u8 = 0x13;
const REG_MIC: u8 = 0x14;
const REG_ADC_RAMP: u8 = 0x15;
const REG_ADC_VOLUME: u8 = 0x17;
const REG_DAC_VOLUME: u8 = 0x32;
const REG_DAC_RAMP: u8 = 0x37;
const REG_GPIO: u8 = 0x44;
const REG_PULL_UPS: u8 = 0x45;
const REG_CHIP_ID: u8 = 0xFD;

pub const CHIP_ID: [u8; 2] = [0x83, 0x11];

/// The DAC volume register's value for no gain, and its steps in a decibel.
const VOLUME_0_DB: i16 = 0xBF;
const VOLUME_STEPS: i16 = 2;

/// Every block held in reset, then released with the state machine on. The board clocks the codec,
/// so its master bit stays clear.
const RESET_HOLD: u8 = 0x1F;
const RESET_RUN: u8 = 0x80;
const RESET_MS: u64 = 5;

const WAKE: [(u8, u8); 24] = [
    // Every clock on, taken from the MCLK pin.
    (REG_CLOCK_ON, 0x3F),
    // An MCLK of 256 times the sample rate, undivided, with the oversampling Espressif's es8311
    // component gives that ratio.
    (REG_CLOCK_PRE, 0x00),
    (REG_ADC_OVERSAMPLING, 0x10),
    (REG_DAC_OVERSAMPLING, 0x10),
    (REG_CLOCK_DIVIDERS, 0x00),
    (REG_BCLK_DIVIDER, 0x03),
    (REG_LRCK_HIGH, 0x00),
    (REG_LRCK_LOW, 0xFF),
    // 16-bit I2S in. The serial output is muted, which leaves its pin alone.
    (REG_SERIAL_IN, 0x0C),
    (REG_SERIAL_OUT, 0x4C),
    (REG_POWER_UP_A, 0x00),
    (REG_POWER_UP_B, 0x00),
    (REG_BIAS_A, 0x1F),
    (REG_BIAS_B, 0x7F),
    // The analog supply and references on, then the DAC. The ADC stays powered down.
    (REG_ANALOG_POWER, 0x01),
    (REG_ADC_POWER, 0x62),
    (REG_MIC, 0x00),
    (REG_ADC_RAMP, 0x00),
    (REG_ADC_VOLUME, 0x00),
    (REG_DAC_POWER, 0x00),
    (REG_OUTPUT, 0x10),
    // No equaliser, and changes of volume at once.
    (REG_DAC_RAMP, 0x08),
    (REG_GPIO, 0x00),
    (REG_PULL_UPS, 0x00),
];

/// Espressif's order for its lowest power.
const SLEEP: [(u8, u8); 15] = [
    (REG_DAC_VOLUME, 0x00),
    (REG_ADC_VOLUME, 0x00),
    (REG_ADC_POWER, 0xFF),
    (REG_DAC_POWER, 0x02),
    (REG_MIC, 0x00),
    (REG_ANALOG_POWER, 0xFA),
    (REG_ADC_RAMP, 0x00),
    (REG_CLOCK_PRE, 0x10),
    (REG_RESET, 0x00),
    (REG_RESET, RESET_HOLD),
    (REG_CLOCK_ON, 0x30),
    (REG_CLOCK_ON, 0x00),
    (REG_PULL_UPS, 0x00),
    (REG_ANALOG_POWER, 0xFC),
    (REG_CLOCK_PRE, 0x00),
];

pub struct Es8311<I> {
    i2c: I,
}

impl<I: I2c> Es8311<I> {
    pub fn new(i2c: I) -> Self {
        Self { i2c }
    }

    /// Reads the chip id, which is [`CHIP_ID`] for an ES8311.
    pub async fn chip_id(&mut self) -> Result<[u8; 2], I::Error> {
        Ok([
            i2c_helper::read_reg_byte(&mut self.i2c, ES8311_ADDR, REG_CHIP_ID).await?,
            i2c_helper::read_reg_byte(&mut self.i2c, ES8311_ADDR, REG_CHIP_ID + 1).await?,
        ])
    }

    /// Powers the codec up to play 16-bit mono at `decibels` of gain, from -95 to 32. MCLK must be
    /// running, at 256 times the sample rate. It loses its registers to [`sleep`](Self::sleep), so
    /// this sets them all.
    pub async fn wake(&mut self, decibels: i8) -> Result<(), I::Error> {
        self.write(REG_RESET, RESET_HOLD).await?;
        Timer::after_millis(RESET_MS).await;
        self.write(REG_RESET, 0x00).await?;
        self.write(REG_RESET, RESET_RUN).await?;
        self.write_all(&WAKE).await?;
        self.set_volume(decibels).await
    }

    pub async fn set_volume(&mut self, decibels: i8) -> Result<(), I::Error> {
        self.write(REG_DAC_VOLUME, volume(decibels)).await
    }

    /// Powers it all down until [`wake`](Self::wake). MCLK may stop after it.
    pub async fn sleep(&mut self) -> Result<(), I::Error> {
        self.write_all(&SLEEP).await
    }

    async fn write_all(&mut self, writes: &[(u8, u8)]) -> Result<(), I::Error> {
        for &(reg, val) in writes {
            self.write(reg, val).await?;
        }
        Ok(())
    }

    async fn write(&mut self, reg: u8, val: u8) -> Result<(), I::Error> {
        i2c_helper::write_reg(&mut self.i2c, ES8311_ADDR, reg, val).await
    }
}

fn volume(decibels: i8) -> u8 {
    (VOLUME_0_DB + i16::from(decibels) * VOLUME_STEPS).clamp(0, 0xFF) as u8
}

#[cfg(test)]
mod tests {
    use core::convert::Infallible;

    use embedded_hal_async::i2c::{ErrorType, Operation};

    use super::*;

    /// Keeps what was written to each register, and the order of the writes.
    struct Registers {
        now: [u8; 256],
        writes: Vec<(u8, u8)>,
    }

    impl ErrorType for Registers {
        type Error = Infallible;
    }

    impl I2c for Registers {
        async fn transaction(
            &mut self,
            address: u8,
            operations: &mut [Operation<'_>],
        ) -> Result<(), Self::Error> {
            assert_eq!(address, ES8311_ADDR);
            for operation in operations {
                let Operation::Write(&[reg, val]) = *operation else {
                    unreachable!("putting the codec to sleep only writes single registers");
                };
                self.now[usize::from(reg)] = val;
                self.writes.push((reg, val));
            }
            Ok(())
        }
    }

    #[test]
    fn volume_steps_are_half_a_decibel_from_0_db() {
        assert_eq!(volume(0), 0xBF);
        assert_eq!(volume(-1), 0xBD);
        assert_eq!(volume(-95), 0x01);
        assert_eq!(volume(32), 0xFF);
        assert_eq!(volume(i8::MIN), 0x00);
    }

    #[test]
    fn sleep_silences_the_dac_first_and_ends_with_everything_off() {
        let mut codec = Es8311::new(Registers {
            now: [0; 256],
            writes: Vec::new(),
        });
        let mut context = core::task::Context::from_waker(core::task::Waker::noop());
        assert!(core::pin::pin!(codec.sleep()).poll(&mut context).is_ready());
        let Registers { now, writes } = codec.i2c;
        assert_eq!(writes[0], (REG_DAC_VOLUME, 0));
        assert_eq!(now[usize::from(REG_CLOCK_ON)], 0);
        assert_eq!(now[usize::from(REG_ANALOG_POWER)], 0xFC);
        // Held in reset, with the state machine off.
        assert_eq!(now[usize::from(REG_RESET)], RESET_HOLD);
    }

    #[test]
    fn waking_leaves_the_microphone_side_off_and_the_dac_on() {
        let set = |reg| {
            WAKE.iter()
                .rfind(|write| write.0 == reg)
                .map(|write| write.1)
        };
        assert_eq!(set(REG_DAC_POWER), Some(0x00));
        // The amplifier and modulator of the microphone powered down, and its output muted.
        assert_eq!(set(REG_ADC_POWER).map(|val| val & 0x60), Some(0x60));
        assert_eq!(set(REG_SERIAL_OUT).map(|val| val & 0x40), Some(0x40));
    }
}
