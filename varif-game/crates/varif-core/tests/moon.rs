//! The moon, Ilys (Lighting System Spec B7). CI runs this file on
//! `wasm32-wasip1` too, so the pinned numbers hold on both.

use varif_core::calendar::Date;
use varif_core::{moon_at, sun_at, WorldTime, DAYS_PER_YEAR, MINUTES_PER_DAY, MOON_CYCLE_DAYS};

const LATITUDES: [i32; 3] = [-30_000, 33_000, 62_500];

fn at(day: u32, minute: u32) -> WorldTime {
    WorldTime {
        date: Date {
            year: 192,
            day_of_year: day,
        },
        minute,
    }
}

/// A turn from `a` to `b`, the short way round, in thousandths of a degree.
fn turn(a: i32, b: i32) -> i32 {
    ((b - a + 180_000).rem_euclid(360_000) - 180_000).abs()
}

/// Every full moon of the year stands opposite the sun, and every new moon
/// beside it, to within a degree.
#[test]
fn a_full_moon_is_opposite_the_sun_and_a_new_one_beside_it() {
    for latitude in LATITUDES {
        for cycle in 0..DAYS_PER_YEAR / MOON_CYCLE_DAYS {
            let new = at(cycle * MOON_CYCLE_DAYS, 0);
            let full = at(cycle * MOON_CYCLE_DAYS + MOON_CYCLE_DAYS / 2, 0);
            let (moon, sun) = (moon_at(new, latitude), sun_at(new, latitude));
            assert_eq!(moon.phase_permille, 0);
            assert!((moon.elevation_mdeg - sun.elevation_mdeg).abs() < 1_000);
            assert!(turn(moon.azimuth_mdeg, sun.azimuth_mdeg) < 1_000);
            let (moon, sun) = (moon_at(full, latitude), sun_at(full, latitude));
            assert_eq!(moon.phase_permille, 500);
            assert!(
                (moon.elevation_mdeg + sun.elevation_mdeg).abs() < 1_000,
                "{moon:?} {sun:?}"
            );
            assert!(
                turn(moon.azimuth_mdeg, sun.azimuth_mdeg + 180_000) < 1_000,
                "{moon:?} {sun:?}"
            );
        }
    }
}

/// The half moons follow the sun by a quarter turn: at about the spring
/// equinox the waxing one stands in the south at sunset, and the waning one
/// at sunrise. (From far north, where neither stands near overhead.)
#[test]
fn half_moons_stand_in_the_south_at_sunset_and_sunrise() {
    let waxing = moon_at(at(90, 18 * 60), 62_500);
    assert!((250..275).contains(&waxing.phase_permille), "{waxing:?}");
    assert!(turn(waxing.azimuth_mdeg, 180_000) < 15_000, "{waxing:?}");
    let waning = moon_at(at(110, 6 * 60), 62_500);
    assert!((750..775).contains(&waning.phase_permille), "{waning:?}");
    assert!(turn(waning.azimuth_mdeg, 180_000) < 15_000, "{waning:?}");
}

#[test]
fn the_phase_repeats_after_a_cycle_and_never_runs_backwards_within_one() {
    let phase = |day, minute| moon_at(at(day, minute), 33_000).phase_permille;
    for day in 0..DAYS_PER_YEAR - MOON_CYCLE_DAYS {
        for minute in [0, 731] {
            assert_eq!(phase(day, minute), phase(day + MOON_CYCLE_DAYS, minute));
        }
    }
    let through: Vec<u32> = (0..MOON_CYCLE_DAYS).map(|day| phase(day, 0)).collect();
    assert!(through.windows(2).all(|p| p[0] < p[1]), "{through:?}");
    // It carries on over the turn of the year.
    let last = moon_at(at(DAYS_PER_YEAR - 1, MINUTES_PER_DAY - 1), 33_000);
    assert_eq!(last.phase_permille, 999);
}

/// The moon crosses the sky without a jump: under a degree of height a
/// minute, through a whole cycle.
#[test]
fn the_moon_moves_smoothly() {
    let height = |minute: u32| {
        moon_at(
            at(minute / MINUTES_PER_DAY, minute % MINUTES_PER_DAY),
            33_000,
        )
        .elevation_mdeg
    };
    let mut before = height(0);
    for minute in 1..MOON_CYCLE_DAYS * MINUTES_PER_DAY {
        let now = height(minute);
        assert!((now - before).abs() < 1_000, "minute {minute}");
        before = now;
    }
}

/// Pinned, so the desktop and `wasm32` are seen to agree.
#[test]
fn the_moon_is_pinned() {
    let mut bytes = Vec::new();
    for latitude in LATITUDES {
        for day in (0..DAYS_PER_YEAR).step_by(7) {
            for minute in (0..MINUTES_PER_DAY).step_by(50) {
                let moon = moon_at(at(day, minute), latitude);
                bytes.extend_from_slice(&moon.azimuth_mdeg.to_le_bytes());
                bytes.extend_from_slice(&moon.elevation_mdeg.to_le_bytes());
                bytes.extend_from_slice(&moon.phase_permille.to_le_bytes());
            }
        }
    }
    let digest = bytes.iter().fold(0xCBF2_9CE4_8422_2325_u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3)
    });
    assert_eq!(digest, PINNED, "got {digest}");
}

const PINNED: u64 = 17_593_583_191_797_462_114;
