//! The sim's random numbers: seeded, so the same seed always gives the
//! same results on every machine.
//!
//! Only the PCG generator's raw output is used; ranges and chances are
//! computed here, so a new `rand` version can't change the results.

use rand::Rng;
use rand_pcg::Pcg64Mcg;
use serde::{Deserialize, Serialize};

/// A seeded random number generator for the sim. Saved with the map, so a
/// loaded map continues the same numbers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimRng {
    inner: Pcg64Mcg,
}

impl SimRng {
    /// A generator for a seed.
    pub fn new(seed: u64) -> Self {
        Self::stream(seed, 0)
    }

    /// An independent generator for one part of the world (such as one
    /// map), so parts running in parallel don't affect each other.
    pub fn stream(seed: u64, stream: u64) -> Self {
        let high = splitmix64(seed);
        let low = splitmix64(high ^ splitmix64(stream));
        let state = (u128::from(high) << 64) | u128::from(low);
        Self {
            inner: Pcg64Mcg::new(state),
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.inner.next_u64()
    }

    /// A number from 0 up to, but not including, `n`. Unbiased.
    ///
    /// # Panics
    /// If `n` is 0.
    pub fn below(&mut self, n: u64) -> u64 {
        assert!(n > 0, "below(0) has no possible result");
        // Reject the few values that would make some results more likely.
        let threshold = n.wrapping_neg() % n;
        loop {
            let value = self.next_u64();
            if value >= threshold {
                return value % n;
            }
        }
    }

    /// A number from `low` to `high`, both included.
    ///
    /// # Panics
    /// If `low` is greater than `high`.
    pub fn range(&mut self, low: i64, high: i64) -> i64 {
        assert!(low <= high, "range({low}, {high}) is empty");
        let span = high.wrapping_sub(low) as u64;
        let offset = match span.checked_add(1) {
            Some(count) => self.below(count),
            None => self.next_u64(),
        };
        low.wrapping_add(offset as i64)
    }

    /// True `percent` times out of 100.
    pub fn chance_percent(&mut self, percent: u32) -> bool {
        self.below(100) < u64::from(percent)
    }
}

/// Spreads a seed's bits so nearby seeds give unrelated states.
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(rng: &mut SimRng, n: usize) -> Vec<u64> {
        (0..n).map(|_| rng.next_u64()).collect()
    }

    #[test]
    fn the_same_seed_gives_the_same_numbers() {
        assert_eq!(
            first(&mut SimRng::new(42), 100),
            first(&mut SimRng::new(42), 100)
        );
    }

    #[test]
    fn different_seeds_give_different_numbers() {
        assert_ne!(
            first(&mut SimRng::new(1), 10),
            first(&mut SimRng::new(2), 10)
        );
    }

    // Recorded once. If this fails, the generator changed, and old worlds
    // and replays would no longer match.
    #[test]
    fn numbers_never_change() {
        assert_eq!(first(&mut SimRng::new(42), 3), RECORDED);
    }
    const RECORDED: [u64; 3] = [
        17157135294012862659,
        12535477114181901252,
        6141379135694276289,
    ];

    #[test]
    fn below_stays_in_range() {
        let mut rng = SimRng::new(7);
        let mut seen = [false; 6];
        for _ in 0..1000 {
            let n = rng.below(6);
            assert!(n < 6);
            seen[n as usize] = true;
        }
        assert!(seen.iter().all(|s| *s), "{seen:?}");
        assert_eq!(rng.below(1), 0);
    }

    #[test]
    fn range_is_inclusive() {
        let mut rng = SimRng::new(7);
        let mut seen_low = false;
        let mut seen_high = false;
        for _ in 0..1000 {
            let n = rng.range(-2, 2);
            assert!((-2..=2).contains(&n));
            seen_low |= n == -2;
            seen_high |= n == 2;
        }
        assert!(seen_low && seen_high);
    }

    #[test]
    fn chance_in_percent() {
        let mut rng = SimRng::new(7);
        assert!((0..100).all(|_| !rng.chance_percent(0)));
        assert!((0..100).all(|_| rng.chance_percent(100)));
        let hits = (0..10_000).filter(|_| rng.chance_percent(25)).count();
        assert!((2_200..2_800).contains(&hits), "{hits}");
    }

    #[test]
    fn streams_are_independent_and_repeatable() {
        let a = first(&mut SimRng::stream(42, 1), 10);
        assert_eq!(a, first(&mut SimRng::stream(42, 1), 10));
        assert_ne!(a, first(&mut SimRng::stream(42, 2), 10));
        assert_ne!(a, first(&mut SimRng::stream(43, 1), 10));
        assert_ne!(a, first(&mut SimRng::new(42), 10));
    }
}
