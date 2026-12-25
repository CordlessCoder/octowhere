//! Random choices that lean towards the values at the edges.

use octowhere_sim::rng::SplitMix;

pub struct Random(SplitMix);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(SplitMix::new(seed))
    }

    /// A number below `end`.
    pub fn below(&mut self, end: usize) -> usize {
        (self.0.next_u64() % end as u64) as usize
    }

    /// Whether one of `n` equal chances came up.
    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    pub fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }

    pub fn byte(&mut self) -> u8 {
        match self.below(4) {
            0 => self.pick(&[0, 1, 31, 32, 127, 128, 254, 255]),
            _ => self.0.next_u64() as u8,
        }
    }

    /// A number at an edge, near `near`, or anywhere.
    pub fn word(&mut self, near: u32) -> u32 {
        match self.below(6) {
            0 => self.pick(&[0, 1, u32::MAX / 2, u32::MAX - 1, u32::MAX]),
            1 | 2 => near.wrapping_add(self.below(200) as u32).wrapping_sub(100),
            3 | 4 => near
                .wrapping_add(self.below(200_000) as u32)
                .wrapping_sub(100_000),
            _ => self.0.next_u64() as u32,
        }
    }

    pub fn fill(&mut self, out: &mut [u8]) {
        out.fill_with(|| self.byte());
    }

    /// Up to `most` bytes.
    pub fn bytes(&mut self, most: usize) -> Vec<u8> {
        let mut out = vec![0; self.below(most + 1)];
        self.fill(&mut out);
        out
    }

    pub fn array<const N: usize>(&mut self) -> [u8; N] {
        let mut out = [0; N];
        self.fill(&mut out);
        out
    }

    /// Damages `bytes` in one to four places: bits flipped, bytes replaced, cut short, a run
    /// blanked as unwritten flash is, or a run repeated.
    pub fn damage(&mut self, bytes: &mut Vec<u8>) {
        for _ in 0..=self.below(4) {
            if bytes.is_empty() {
                bytes.push(self.byte());
                continue;
            }
            let at = self.below(bytes.len());
            match self.below(6) {
                0 | 1 => bytes[at] ^= 1 << self.below(8),
                2 => bytes[at] = self.byte(),
                3 => bytes.truncate(at),
                4 => bytes[at..].fill(self.pick(&[0x00, 0xFF])),
                _ => {
                    let end = at + 1 + self.below((bytes.len() - at).min(16));
                    let run = bytes[at..end].to_vec();
                    bytes.splice(at..at, run);
                }
            }
        }
    }
}

/// Makes the runs the environment asks for, or `runs`. A failed test prints the seed its last
/// run had.
pub fn runs(runs: u64, mut run: impl FnMut(u64)) {
    let number = |name| {
        std::env::var(name)
            .ok()
            .and_then(|value| value.parse().ok())
    };
    let runs = number("OCTOWHERE_BAD_DATA_RUNS").unwrap_or(runs);
    let first = number("OCTOWHERE_BAD_DATA_SEED").unwrap_or(1);
    for seed in first..first + runs {
        println!("seed {seed}");
        run(seed);
    }
}
