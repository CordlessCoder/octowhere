//! Writes every cue to a directory as a WAV file, and all of them in one, a second apart:
//!
//!   cargo run -p octowhere-sound --example wav -- <directory>

use std::{env, fs, io, path::Path};

use octowhere_sound::{Cue, Player, SAMPLE_RATE};

fn main() -> io::Result<()> {
    let directory = env::args()
        .nth(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "usage: wav <directory>"))?;
    let directory = Path::new(&directory);
    fs::create_dir_all(directory)?;
    let mut all = Vec::new();
    for cue in Cue::ALL {
        let samples: Vec<i16> = Player::new(cue).collect();
        write(&directory.join(format!("{}.wav", cue.name())), &samples)?;
        println!(
            "{:>6.1} s  {}",
            all.len() as f32 / SAMPLE_RATE as f32,
            cue.name()
        );
        all.extend(samples);
        all.resize(all.len() + SAMPLE_RATE as usize, 0);
    }
    write(&directory.join("all.wav"), &all)
}

fn write(path: &Path, samples: &[i16]) -> io::Result<()> {
    let bytes = samples.len() as u32 * 2;
    let mut file = Vec::with_capacity(44 + bytes as usize);
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(36 + bytes).to_le_bytes());
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&16u32.to_le_bytes());
    // PCM, one channel.
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    file.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    // Bytes in a frame, then bits in a sample.
    file.extend_from_slice(&2u16.to_le_bytes());
    file.extend_from_slice(&16u16.to_le_bytes());
    file.extend_from_slice(b"data");
    file.extend_from_slice(&bytes.to_le_bytes());
    file.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    fs::write(path, file)
}
