//! Seeded randomness. Every draw comes from a stream keyed by
//! `(match seed, season, phase)`, so phases never disturb each other's draws
//! and a replay reproduces every roll exactly.

use crate::fixed::{Fx, FRAC};

/// SplitMix64 finalizer: a strong 64-bit mix.
pub const fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Phases that draw random numbers. Values are part of the replay format: never renumber.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub enum Stream {
    /// Choosing blocs at match start.
    Setup = 1,
    /// Hazard draws.
    Shocks = 2,
    /// Combat rolls.
    Combat = 3,
    /// Tie-breaks inside the executor.
    Executor = 4,
}

/// SplitMix64 generator.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    /// The stream for one phase of one season.
    pub fn stream(seed: u64, season: u32, stream: Stream) -> Rng {
        Rng(mix(seed ^ mix(((season as u64) << 8) ^ stream as u64)))
    }

    /// Next raw value.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        mix(self.0)
    }

    /// Uniform integer in `0..n` (0 when `n == 0`), without modulo bias worth caring about.
    pub fn below(&mut self, n: u64) -> u64 {
        ((self.next_u64() as u128 * n as u128) >> 64) as u64
    }

    /// Uniform fixed-point value in `[0, 1)`.
    pub fn unit(&mut self) -> Fx {
        Fx((self.next_u64() >> (64 - FRAC)) as i64)
    }

    /// True with probability `p`.
    pub fn chance(&mut self, p: Fx) -> bool {
        self.unit() < p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_are_reproducible_and_distinct() {
        let a: Vec<u64> = (0..4)
            .map(|_| Rng::stream(7, 3, Stream::Shocks).next_u64())
            .collect();
        assert!(a.windows(2).all(|w| w[0] == w[1]));
        assert_ne!(
            Rng::stream(7, 3, Stream::Shocks).next_u64(),
            Rng::stream(7, 3, Stream::Combat).next_u64()
        );
        assert_ne!(
            Rng::stream(7, 3, Stream::Shocks).next_u64(),
            Rng::stream(7, 4, Stream::Shocks).next_u64()
        );
    }

    #[test]
    fn unit_is_in_range_and_roughly_uniform() {
        let mut r = Rng::stream(1, 1, Stream::Setup);
        let n = 10_000;
        let hits = (0..n).filter(|_| r.chance(Fx::ratio(1, 4))).count();
        assert!((2_200..2_800).contains(&hits), "{hits}");
        assert!((0..1000).all(|_| (Fx::ZERO..Fx::ONE).contains(&r.unit())));
        assert!((0..1000).all(|_| r.below(6) < 6));
    }

    #[test]
    fn golden_values_never_change() {
        // Pinned: changing these breaks every stored replay.
        let mut r = Rng::stream(42, 1, Stream::Setup);
        assert_eq!(r.next_u64(), GOLDEN);
    }
    const GOLDEN: u64 = 17_221_883_193_252_023_741;
}
