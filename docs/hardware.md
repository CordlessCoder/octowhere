# Hardware

What octowhere is built from, how the parts connect, and the faults that took the longest to find.
[The hardware notes](hardware-notes.md) record every finding in full, and [the
datasheets](datasheets/README.md) are in the repository.

## Parts

The device is a [Waveshare
ESP32-S3-Touch-AMOLED-1.75](https://www.waveshare.com/esp32-s3-touch-amoled-1.75.htm) with an
[extension board of our own](https://github.com/sean-o-sullivan/octowhere-pcb), in a case made for
it. [Seán O'Sullivan](https://github.com/sean-o-sullivan) designed the board and the case, and
assembled the devices.

The extension board is a four-layer KiCad design, about 36 x 45 mm. It plugs into the Waveshare
board's 8-pin header, which carries power and the radio's SPI bus, and meets five pads beside it,
which carry I2C and the radio's reset and antenna switch. It has its own 1.8 V regulator for the
magnetometer and a U.FL socket for the antenna. Resistors hold the antenna switch on receive until
the firmware drives it.

| Part | Does | On | Connects by |
| --- | --- | --- | --- |
| ESP32-S3 | Two cores at 240 MHz, 16 MB of flash, 8 MB of PSRAM | Waveshare | |
| CO5300 | Drives the 466 x 466 round AMOLED, 1.75 inches across | Waveshare | QSPI |
| CST9217 | Touch | Waveshare | I2C |
| LC76G | GNSS receiver | Waveshare | I2C |
| QMI8658 | Accelerometer and gyroscope | Waveshare | I2C |
| PCF85063A | Real-time clock | Waveshare | I2C |
| AXP2101 | Power, battery charging and the power key | Waveshare | I2C |
| TCA9554 | I/O expander: resets, interrupts and the antenna switch | Waveshare | I2C |
| ES8311 | Audio codec, which plays the sounds through an NS4150B amplifier to a speaker on the board's 2-pin connector | Waveshare | I2C, and I2S for the samples |
| RF-LORA-868-SO | LoRa radio module, on an SX1272 | Extension | SPI |
| BMM350 | Magnetometer | Extension | I2C |
| TE 2195835-3 | Flexible antenna for 863 to 928 MHz, 1.4 dBi at its peak | Extension | Cable, to U.FL |

The Waveshare board also has two microphones, on a codec of their own, and an SD card slot, which
the firmware does not use.

## Connections

```mermaid
flowchart LR
    mcu["ESP32-S3"]
    exp["TCA9554<br/>I/O expander"]
    panel["CO5300 panel"]
    radio["SX1272 module"]
    bus["CST9217, LC76G, QMI8658,<br/>PCF85063A, AXP2101, BMM350"]
    audio["ES8311 codec,<br/>amplifier and speaker"]

    mcu -- "QSPI, 80 MHz" --> panel
    panel -- "TE" --> mcu
    mcu -- "SPI" --> radio
    radio -- "DIO0" --> mcu
    mcu -- "I2C, 400 kHz" --> bus
    mcu -- "I2C" --> exp
    mcu -- "I2S, I2C" --> audio
    exp -- "reset, antenna switch" --> radio
    exp -- "reset" --> bus
```

Eight devices share one I2C bus. That matters most to the radio: its antenna switch hangs off the
I/O expander, so changing between receive and transmit waits its turn behind whatever else is on
the bus. [Architecture](architecture.md#cores-and-tasks) says how the firmware deals with that.

The full [pin map](hardware-notes.md#pin-map) is in the hardware notes.

## What the hardware taught us

**The radio that read all zeros.** Every SX1272 register read back as zero. The firmware had MOSI
one header pin out of place. The schematic to hand, a PDF, was no help: it shows an earlier wiring
of that header. The board's layout file gave the true mapping. MOSI moved by one pin and the chip
identified itself.

**The antenna on the other amplifier.** The SX1272 has two outputs, and the module's datasheet did
not say which one reaches the antenna pin. Two boards on one bench heard each other at about -100
dBm on the default one, which looks like a weak link. A [run through both outputs at several
powers](logs/lora/pa-2026-10-01/README.md) settled it: on the other, the signal was about 70 dB
stronger, and it followed the power setting. All that had been heard before was leakage.

**A solder joint that looked like software.** One board's radio finished sending and receiving, and
never raised its interrupt line. The pad under the module had not wetted. Until it was reworked the
firmware noticed that the line did not follow the radio's flags, and polled them instead. It still
can.

**Packets corrupted by being too close.** About 1% of packets between two boards on a desk failed
their checksum. [Four one-hour runs](logs/lora/crc-2026-10-02/README.md) ruled out the display, the
sensors and other transmitters. At +2 dBm in place of +17 dBm the failures stopped: the receiver
was overloaded at under a metre. The mesh lives with it, because a device that turned its power
down for close friends would lose the distant ones.

**A scan and a flush at the same speed.** Drags tore, on several lines at once. Timing the panel's
signal showed that it takes 16.1 ms to scan and a full frame took 14.0 to 16.6 ms to send, so the
two raced. Starting the flush when the scan reaches line 150 keeps it behind the scan throughout.

**43 ms that the I2C bus needs.** From cold, the display sometimes stayed dark. A binary search
over the delay before the first I2C transaction found 42 ms unreliable and 43 ms working. The
firmware waits 80 ms. The electrical cause is not confirmed.

**Sensors the wrong way round.** Both motion sensors sit face down and turned against the screen.
Their axes were found by holding the device in twelve poses and fitting every possible mapping:
each of the others fitted the accelerometer at least 40 times worse.
