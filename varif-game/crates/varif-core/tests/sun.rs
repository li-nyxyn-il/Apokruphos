//! The sun (Pixel Vista roadmap step 58, spec D3 and §4.1): an integer sun
//! model, daylight from sunrise to sunset, and the dawn window. CI runs this
//! file on `wasm32-wasip1` too, so the pinned numbers hold on both.

use varif_core::calendar::Date;
use varif_core::{
    in_dawn_window, is_daylight, sun_at, sunrise, WorldTime, DAWN_WINDOW_MINUTES,
    DEFAULT_LATITUDE_MDEG,
};

const LAT: i32 = DEFAULT_LATITUDE_MDEG;

fn date(month: u32, day: u32) -> Date {
    Date::new(192, month, day).unwrap()
}

/// Minutes from sunrise to sunset.
fn day_length(d: Date, latitude: i32) -> u32 {
    let rise = sunrise(d, latitude).unwrap();
    let set = (rise..1440)
        .find(|&minute| !is_daylight(WorldTime { date: d, minute }, latitude))
        .unwrap();
    set - rise
}

/// Noon stands due south at the textbook heights; the sun rises in the
/// east, sets in the west, and is far below the horizon at midnight.
#[test]
fn noon_stands_due_south_at_the_textbook_heights() {
    // At 45° north: 90 - 45 - 23.44 = 21.56° at the winter solstice
    // (1 Jhuze), 68.44° at the summer solstice (1 Aetyr), and about 45° at
    // the spring equinox (1 Pyndas).
    let noon = |d| sun_at(WorldTime::new(d, 12, 0), LAT);
    for (d, expected) in [
        (date(1, 1), 21_560),
        (date(5, 1), 68_440),
        (date(3, 1), 45_000),
    ] {
        let sun = noon(d);
        assert_eq!(sun.azimuth_mdeg, 180_000, "{d}");
        assert!((sun.elevation_mdeg - expected).abs() <= 250, "{d}: {sun:?}");
    }
    // It rises in the east and sets in the west.
    let d = date(3, 1);
    let morning = sun_at(WorldTime::new(d, 9, 0), LAT);
    let evening = sun_at(WorldTime::new(d, 15, 0), LAT);
    assert!(
        (90_000..180_000).contains(&morning.azimuth_mdeg),
        "{morning:?}"
    );
    assert!(
        (180_000..270_000).contains(&evening.azimuth_mdeg),
        "{evening:?}"
    );
    // Morning and evening mirror each other about noon.
    assert!((morning.azimuth_mdeg + evening.azimuth_mdeg - 360_000).abs() <= 200);
    assert!((morning.elevation_mdeg - evening.elevation_mdeg).abs() <= 200);
    let midnight = sun_at(WorldTime::new(d, 0, 0), LAT);
    assert!(midnight.elevation_mdeg < -40_000, "{midnight:?}");
}

/// Days are long in summer and short in winter, the more so further north,
/// and past the polar circle the sun may not rise or set.
#[test]
fn days_are_long_in_summer_and_short_in_winter() {
    // At 45° north, as on Earth: about 8 h 45 m at the winter solstice,
    // 12 h 10 m at the spring equinox (a little long, for the sun's radius)
    // and 15 h 35 m at the summer solstice.
    let winter = day_length(date(1, 1), LAT);
    let equinox = day_length(date(3, 1), LAT);
    let summer = day_length(date(5, 1), LAT);
    assert!((520..=530).contains(&winter), "{winter}");
    assert!((725..=735).contains(&equinox), "{equinox}");
    assert!((930..=940).contains(&summer), "{summer}");
    // Further north, the seasons swing wider.
    assert!(day_length(date(5, 1), 60_000) > summer);
    assert!(day_length(date(1, 1), 60_000) < winter);
    // Past the polar circle the sun may not rise or set.
    assert_eq!(sunrise(date(1, 1), 70_000), None, "polar night");
    assert_eq!(sunrise(date(5, 1), 70_000), None, "midnight sun");
    let summer_solstice_midnight = WorldTime::new(date(5, 1), 0, 0);
    assert!(is_daylight(summer_solstice_midnight, 70_000));
    assert!(!is_daylight(WorldTime::new(date(1, 1), 12, 0), 70_000));
}

#[test]
fn the_dawn_window_is_the_half_hour_from_sunrise() {
    for d in [date(1, 1), date(3, 1), date(5, 1)] {
        let rise = sunrise(d, LAT).unwrap();
        let at = |minute| WorldTime { date: d, minute };
        assert!(!is_daylight(at(rise - 1), LAT));
        assert!(is_daylight(at(rise), LAT));
        assert!(!in_dawn_window(at(rise - 1), LAT));
        assert!(in_dawn_window(at(rise), LAT));
        assert!(in_dawn_window(at(rise + DAWN_WINDOW_MINUTES - 1), LAT));
        assert!(!in_dawn_window(at(rise + DAWN_WINDOW_MINUTES), LAT));
    }
    // The window moves with the season.
    assert!(sunrise(date(5, 1), LAT).unwrap() + 180 < sunrise(date(1, 1), LAT).unwrap());
}

/// Pinned, so the desktop and `wasm32` are seen to agree: the sun every
/// ten minutes on eight days of the year at three latitudes, as bytes.
#[test]
fn the_sun_is_pinned() {
    let mut bytes = Vec::new();
    for latitude in [-30_000, LAT, 62_500] {
        for month in 1..=8 {
            let d = date(month, 17);
            for minute in (0..1440).step_by(10) {
                let sun = sun_at(WorldTime { date: d, minute }, latitude);
                bytes.extend_from_slice(&sun.azimuth_mdeg.to_le_bytes());
                bytes.extend_from_slice(&sun.elevation_mdeg.to_le_bytes());
            }
            bytes.extend_from_slice(&sunrise(d, latitude).unwrap_or(u32::MAX).to_le_bytes());
        }
    }
    assert_eq!(fnv1a(&bytes), PINNED, "got {}", fnv1a(&bytes));
}

const PINNED: u64 = 16_102_094_279_447_234_640;

/// FNV-1a, as the chunk digests use it.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}
