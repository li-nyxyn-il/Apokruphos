//! A small seeded random number generator (SplitMix64).
//!
//! The generator lives inside the [`crate::World`] and is saved with it. The
//! same seed and the same commands therefore always produce the same history,
//! which makes bugs reproducible and saves exact. It is written out here, not
//! taken from a library, so that its output can never change under an upgrade.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// True with the given chance out of 100. A chance of 0 is never true and
    /// a chance of 100 or more is always true.
    pub fn chance(&mut self, percent: u32) -> bool {
        (self.next_u64() % 100) < u64::from(percent)
    }
}

/// The SplitMix64 finalizer: scrambles one 64-bit value into another.
///
/// [`Rng::next_u64`] is this applied to a counter. On its own it is the mix
/// step of [`derive`].
pub fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The domain of every draw a fight makes ([`crate::combat`]).
pub const DOMAIN_FIGHT: u64 = 0x4649_4748_5400_0001;
/// The domain of road and chunk encounter rolls (Fauna 8.4): whether the
/// party meets something on a road today, what it meets, and hunts. Kept
/// apart so that it can never collide with a fight.
pub const DOMAIN_ENCOUNTER: u64 = 0x454E_434F_554E_5401;
/// The domain of the generated ground: the chunk generator's height noise
/// and biome dithering (C2 step 29, [`crate::chunk`]).
pub const DOMAIN_GROUND: u64 = 0x4752_4F55_4E44_0001;
/// The domain of the scatter of props on the generated ground (C2 step 32,
/// [`crate::scatter`]). Kept apart from the ground's own draws, so a change
/// to the props never moves a hill.
pub const DOMAIN_SCATTER: u64 = 0x5343_4154_5445_5201;
/// The domain of a captive's draws ([`crate::captivity`]).
pub const DOMAIN_CAPTIVITY: u64 = 0x4341_5054_4956_4501;

/// The domain of being seen at a profane rite ([`crate::apokrupha`]).
pub const DOMAIN_PROFANE: u64 = 0x5052_4F46_414E_4501;

/// The domain of the order in which the words of a tongue are learned
/// ([`crate::library`]).
pub const DOMAIN_WORDS: u64 = 0x574F_5244_5300_0001;

/// The domain of the robbers met on a road ([`crate::robbers`]).
pub const DOMAIN_ROBBERS: u64 = 0x524F_4242_4552_5301;

/// The domain of the weapon someone goes about with ([`crate::arms`]).
pub const DOMAIN_ARMS: u64 = 0x4152_4D53_0000_0001;

/// The domain of the rites spoken over a haunt in camp
/// ([`crate::World::camp_rite`]): one roll for a spirit and a night.
pub const DOMAIN_CAMP_RITE: u64 = 0x5249_5445_0000_0001;

/// The domain of where things stand in a camp ([`crate::camp_ground`]).
pub const DOMAIN_CAMP: u64 = 0x4341_4D50_0000_0001;

/// The domain of which fireside talk is told ([`crate::talks`]).
pub const DOMAIN_TALKS: u64 = 0x5441_4C4B_5300_0001;

/// A random value from a key, without a stream.
///
/// `h = mix(seed ^ domain)`, then `h = mix(h ^ field)` for each field in
/// order. No draw depends on how many draws came before it, so adding a draw
/// somewhere, or visiting things in another order, cannot change an
/// unrelated outcome.
///
/// Keys are folded by mixing after each field, never by XOR or addition
/// alone: a SplitMix64 seed `a` and `a + 0x9E37_79B9_7F4A_7C15` are shifted
/// copies of one stream, so plain arithmetic on seeds is not safe.
pub fn derive(seed: u64, domain: u64, fields: &[u64]) -> u64 {
    let mut h = mix(seed ^ domain);
    for field in fields {
        h = mix(h ^ field);
    }
    h
}

/// True with the given chance out of 100, read from one derived value. The
/// same modulo as [`Rng::chance`].
pub fn roll_chance(value: u64, percent: u32) -> bool {
    (value % 100) < u64::from(percent)
}

/// A whole number from `min` to `max`, both included, read from one derived
/// value. `max` below `min` reads as `min`.
pub fn roll_range(value: u64, min: u32, max: u32) -> u32 {
    if max <= min {
        return min;
    }
    let span = u64::from(max - min) + 1;
    min + (value % span) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The generator is pinned: the same seed gives the same numbers,
    /// SplitMix from seed zero gives the known first value, and `mix` is the
    /// generator's own step.
    #[test]
    fn the_generator_is_pinned() {
        let mut a = Rng::new(192);
        let mut b = Rng::new(192);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        assert_eq!(Rng::new(0).next_u64(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(mix(0x9E37_79B9_7F4A_7C15), Rng::new(0).next_u64());
    }

    #[test]
    fn derive_is_pinned() {
        // These numbers are saved implicitly in every fight log. If this test
        // fails, the derivation changed: bump `combat::COMBAT_RNG_VERSION`.
        assert_eq!(derive(0, DOMAIN_FIGHT, &[]), PINNED[0]);
        assert_eq!(derive(1, DOMAIN_FIGHT, &[1, 2, 3]), PINNED[1]);
        assert_eq!(derive(1, DOMAIN_ENCOUNTER, &[1, 2, 3]), PINNED[2]);
    }

    const PINNED: [u64; 3] = [
        0x747E_0B73_0C9B_0783,
        0x17C1_9780_CE5D_A39F,
        0x65F0_350A_DB90_149A,
    ];

    #[test]
    fn derive_depends_on_order_and_domain() {
        assert_ne!(
            derive(9, DOMAIN_FIGHT, &[1, 2]),
            derive(9, DOMAIN_FIGHT, &[2, 1])
        );
        assert_ne!(
            derive(9, DOMAIN_FIGHT, &[1]),
            derive(9, DOMAIN_ENCOUNTER, &[1])
        );
        assert_ne!(derive(9, DOMAIN_FIGHT, &[]), derive(9, DOMAIN_FIGHT, &[0]));
    }

    #[test]
    fn roll_range_stays_inside() {
        for value in 0..1000u64 {
            let n = roll_range(derive(value, DOMAIN_FIGHT, &[]), 3, 7);
            assert!((3..=7).contains(&n));
        }
        assert_eq!(roll_range(5, 4, 4), 4);
        assert_eq!(roll_range(5, 9, 2), 9);
    }

    #[test]
    fn chance_respects_its_bounds() {
        let mut rng = Rng::new(7);
        for _ in 0..1000 {
            assert!(!rng.chance(0));
            assert!(rng.chance(100));
        }
    }
}
