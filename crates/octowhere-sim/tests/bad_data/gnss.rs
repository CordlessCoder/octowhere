//! NMEA damaged on the bus, or in its form with fields no receiver should send.

use lc76g::NmeaParser;
use octowhere_mesh::packet::{
    Builder, Entry, Hdop, Header, MAX_PLAIN, Plain, Quality, Record, Source, Timebase,
};

use crate::random::{Random, runs};

const SENTENCES: [&str; 8] = [
    "GNRMC,125504.049,A,5542.2389,N,03741.6063,E,0.06,25.82,200926,,,A",
    "GNGGA,125504.049,5542.2389,N,03741.6063,E,1,12,0.98,51.2,M,18.0,M,,",
    "GPGSV,3,1,11,03,03,111,00,04,15,270,00,06,01,010,00,13,06,292,00",
    "GNGSA,A,3,03,04,06,13,,,,,,,,,1.7,1.0,1.3,1",
    "GNGLL,5542.2389,N,03741.6063,E,125504.049,A,A",
    "GNVTG,25.82,T,,M,0.06,N,0.11,K,A",
    "PAIR001,732,0",
    "PAIR063,0,1",
];

/// A sentence with some of its fields replaced or its bytes damaged, and mostly the checksum
/// that fits, so that it reads as far as its fields.
fn sentence(random: &mut Random) -> Vec<u8> {
    let mut fields: Vec<Vec<u8>> = random
        .pick(&SENTENCES)
        .split(',')
        .map(|field| field.as_bytes().to_vec())
        .collect();
    for _ in 0..random.below(4) {
        let at = 1 + random.below(fields.len() - 1);
        match random.below(5) {
            0 => drop(fields.remove(at)),
            1 => fields.insert(at, random.bytes(12)),
            _ => {
                let odd = [
                    "",
                    "-1",
                    "0",
                    "99",
                    "255",
                    "256",
                    "65536",
                    "4294967296",
                    "-0.0",
                    "1e39",
                    "NaN",
                    "inf",
                    "9999.9999",
                    "18099.999",
                    "000000",
                    "310226",
                    "999999.999",
                    "235960.000",
                    "S",
                    "W",
                    "X",
                    ".",
                    "é",
                ];
                fields[at] = random.pick(&odd).as_bytes().to_vec();
            }
        }
        if fields.len() == 1 {
            break;
        }
    }
    let mut body = fields.join(&b',');
    if random.one_in(6) {
        random.damage(&mut body);
    }
    let sum = body.iter().fold(0, |sum, byte| sum ^ byte);
    let sum = if random.one_in(12) {
        random.byte()
    } else {
        sum
    };
    [b"$", &body[..], format!("*{sum:02X}\r\n").as_bytes()].concat()
}

#[test]
fn no_nmea_stops_the_parser_and_every_fix_can_be_sent() {
    let mut fixes = 0;
    runs(200, |seed| {
        let mut random = Random::new(seed);
        let mut parser = NmeaParser::new();
        for _ in 0..200 {
            let mut bytes = sentence(&mut random);
            if random.one_in(20) {
                bytes = random.bytes(600);
            }
            for byte in bytes {
                let _ = parser.push(byte);
            }
            let state = parser.state();
            let (Some(fix), Some(_)) = (state.fix, state.utc) else {
                continue;
            };
            fixes += 1;
            let base = random.word(1_790_000_000);
            let entry = Entry {
                id: 1,
                latitude: fix.latitude.get(),
                longitude: fix.longitude.get(),
                stamp: base,
                quality: Quality::Autonomous,
                hdop: Hdop::from_milli(fix.hdop.map_or(0, |hdop| hdop.get())),
            }
            .quantized();
            let header = Header {
                sender: 1,
                timebase: Timebase {
                    source: Source::Gps,
                    hops: 0,
                },
                base,
            };
            let mut plain = [0; MAX_PLAIN];
            let mut builder = Builder::new(&mut plain, &header);
            builder.positions(&[entry]).expect("it fits");
            let len = builder.finish();
            let plain = Plain::parse(&plain[..len]).expect("a packet");
            let Some(Record::Positions(mut positions)) = plain.records().next() else {
                panic!("no positions");
            };
            assert_eq!(positions.next(), Some(entry));
        }
    });
    assert!(fixes > 0, "none of it read as a fix");
}
