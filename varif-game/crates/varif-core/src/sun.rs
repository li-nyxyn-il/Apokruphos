//! The sun (Pixel Vista spec D3 and §4.1, roadmap step 58): where it stands
//! at a moment of the year and day, at a latitude, and from that daylight,
//! sunrise and the dawn window.
//!
//! The core's clippy rules ban floating-point trigonometry, so every angle
//! here is a whole number of thousandths of a degree ("mdeg") and every
//! sine a whole number in Q30 (2^30 is 1). Sines come from a table by whole
//! degree, blended between entries; their error is under 4 parts in a
//! hundred thousand. So every machine and `wasm32` agree to the bit.
//!
//! The model is the textbook one: the sun's declination swings with the
//! year by the axial tilt, the hour angle turns 15° an hour from solar
//! noon at 12:00, and the elevation and azimuth follow from the latitude.
//! There is no equation of time and no longitude within a region.

use crate::calendar::{Date, DAYS_PER_YEAR, MINUTES_PER_DAY};
use serde::{Deserialize, Serialize};

/// Thousandths of a degree in a degree.
pub const MDEG: i32 = 1000;

/// The tilt of Varif's axis. PLACEHOLDER: Earth's, 23.44°.
pub const AXIAL_TILT_MDEG: i32 = 23_440;

/// The day of the year (counted from 0) of the winter solstice, when the
/// sun is lowest. Varif's year opens on it (Casimir, 15 Dec 2026): 1 Jhuze
/// is the first day of winter, as 21 December is on Earth, and the year's
/// last day is the last of autumn. With four 100-day seasons, 1 Pyndas is
/// the spring equinox, 1 Aetyr the summer solstice and 1 Measli the autumn
/// equinox.
pub const WINTER_SOLSTICE_DAY: u32 = 0;

/// The place smooth latitude is measured from, and its latitude: Dannon at
/// 33°N, about Texas (Casimir, 16 Dec 2026).
pub const LATITUDE_REFERENCE: &str = "dannon";
pub const LATITUDE_REFERENCE_MDEG: i32 = 33_000;

/// Metres to one degree of latitude: about 111 km, an Earth-sized world, as
/// the far vista's radius (Casimir, 16 Dec 2026).
pub const METRES_PER_DEGREE: i64 = 111_000;

/// Metres to one map cell, north to south: 744 cells of 2 m.
pub const METRES_PER_MAP_CELL: i64 = crate::space::CELLS_PER_MAP_CELL as i64 * 2;

/// The latitude of map row `y`, in thousandths of a degree, with the
/// reference place ([`LATITUDE_REFERENCE`]) on row `reference_y`. Rows grow
/// south, so a smaller row is further north. Integer, so every platform
/// agrees.
pub fn latitude_at_map_y(y: i64, reference_y: i32) -> i32 {
    let north = i64::from(reference_y) - y;
    let mdeg =
        i64::from(LATITUDE_REFERENCE_MDEG) + north * METRES_PER_MAP_CELL * 1000 / METRES_PER_DEGREE;
    mdeg.clamp(-90_000, 90_000) as i32
}

/// The latitude of a region that names none. PLACEHOLDER: 45° north, one
/// latitude for the whole slice (spec §4.1).
pub const DEFAULT_LATITUDE_MDEG: i32 = 45_000;

/// The elevation of the sun's centre at sunrise and sunset: -0.833°, for
/// the sun's radius and the bending of light near the horizon (spec §4.1).
pub const SUNRISE_ELEVATION_MDEG: i32 = -833;

/// How long the dawn window lasts from sunrise (Decided, D14).
pub const DAWN_WINDOW_MINUTES: u32 = 30;

/// 1 in the Q30 fixed point the sines are kept in.
const ONE: i64 = 1 << 30;

/// sin of each whole degree from 0° to 90°, in Q30.
const SIN_DEGREES: [i64; 91] = [
    0, 18739379, 37473049, 56195305, 74900443, 93582766, 112236583, 130856211, 149435979,
    167970228, 186453311, 204879599, 223243478, 241539355, 259761657, 277904834, 295963357,
    313931728, 331804471, 349576144, 367241333, 384794656, 402230767, 419544355, 436730145,
    453782903, 470697435, 487468587, 504091252, 520560366, 536870912, 553017922, 568996477,
    584801711, 600428808, 615873009, 631129609, 646193961, 661061475, 675727625, 690187940,
    704438018, 718473518, 732290163, 745883746, 759250125, 772385229, 785285058, 797945680,
    810363241, 822533958, 834454122, 846120104, 857528349, 868675383, 879557810, 890172315,
    900515665, 910584710, 920376381, 929887697, 939115760, 948057759, 956710970, 965072759,
    973140576, 980911966, 988384560, 995556083, 1002424350, 1008987269, 1015242840, 1021189159,
    1026824413, 1032146887, 1037154959, 1041847103, 1046221891, 1050277989, 1054014162, 1057429273,
    1060522280, 1063292242, 1065738315, 1067859754, 1069655912, 1071126243, 1072270298, 1073087729,
    1073578288, 1073741824,
];

/// The sine of an angle in thousandths of a degree, in Q30.
pub fn sin_mdeg(angle: i32) -> i64 {
    let a = i64::from(angle).rem_euclid(360_000);
    let (quarter, within) = (a / 90_000, a % 90_000);
    // Mirror into the first quarter: sin(180° - x) = sin x, and the second
    // half is the first's negative.
    let x = if quarter % 2 == 0 {
        within
    } else {
        90_000 - within
    };
    let (degree, rest) = ((x / 1000) as usize, x % 1000);
    let low = SIN_DEGREES[degree];
    let high = SIN_DEGREES[(degree + 1).min(90)];
    let s = low + ((high - low) * rest + 500).div_euclid(1000);
    if quarter < 2 {
        s
    } else {
        -s
    }
}

/// The cosine of an angle in thousandths of a degree, in Q30.
pub fn cos_mdeg(angle: i32) -> i64 {
    sin_mdeg(angle.wrapping_add(90_000))
}

/// The angle from -90° to 90°, in thousandths of a degree, whose sine is
/// `s` (Q30, clamped to -1 to 1): the largest whose sine is at most `s`.
pub fn asin_mdeg(s: i64) -> i32 {
    let s = s.clamp(-ONE, ONE);
    let (mut lo, mut hi) = (-90_000, 90_000);
    while lo < hi {
        let mid = lo + (hi - lo + 1) / 2;
        if sin_mdeg(mid) <= s {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

/// The angle of the point `(x, y)` from the x axis toward the y axis, from
/// 0 to 360°, in thousandths of a degree. 0 for the origin. Each input
/// must be within 2^31 either way.
pub fn atan2_mdeg(y: i64, x: i64) -> i32 {
    // Scaled up by 2^30 first, so the square root keeps its precision for
    // small inputs too. Inputs up to 2^31 either way stay inside an i128.
    let (x, y) = (i128::from(x) << 30, i128::from(y) << 30);
    let r = isqrt(x * x + y * y);
    if r == 0 {
        return 0;
    }
    let a = asin_mdeg((y * i128::from(ONE) / r) as i64);
    let angle = if x < 0 { 180_000 - a } else { a };
    angle.rem_euclid(360_000)
}

/// The whole square root of `n`, rounded down.
fn isqrt(n: i128) -> i128 {
    if n <= 0 {
        return 0;
    }
    let mut x = n;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// A moment of the world's clock: the date and the minute of the day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WorldTime {
    pub date: Date,
    /// Minutes since midnight, 0 to [`MINUTES_PER_DAY`] - 1.
    pub minute: u32,
}

impl WorldTime {
    pub fn new(date: Date, hour: u32, minute: u32) -> WorldTime {
        WorldTime {
            date,
            minute: (hour * 60 + minute) % MINUTES_PER_DAY,
        }
    }
}

/// Where the sun stands, seen from the ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sun {
    /// Clockwise from north, 0 to 360°, in thousandths of a degree.
    pub azimuth_mdeg: i32,
    /// Above the horizon (below it when negative), in thousandths of a
    /// degree.
    pub elevation_mdeg: i32,
}

/// The year's angle at `time`, from the winter solstice, in thousandths of a
/// degree: 900 a day, as a 400-day year is 360°, turning smoothly through
/// the day.
pub(crate) fn year_angle_mdeg(time: WorldTime) -> i32 {
    let day = i64::from(
        (time.date.day_of_year + DAYS_PER_YEAR - WINTER_SOLSTICE_DAY % DAYS_PER_YEAR)
            % DAYS_PER_YEAR,
    );
    let minutes_into_year = day * i64::from(MINUTES_PER_DAY) + i64::from(time.minute);
    let minutes_a_year = i64::from(DAYS_PER_YEAR) * i64::from(MINUTES_PER_DAY);
    (minutes_into_year * 360_000 / minutes_a_year) as i32
}

/// The sun's hour angle at `time`, in thousandths of a degree: 0 at noon,
/// 15° an hour, 250 a minute.
pub(crate) fn hour_angle_mdeg(time: WorldTime) -> i32 {
    ((i64::from(time.minute) - i64::from(MINUTES_PER_DAY / 2)) * 250) as i32
}

/// The sines and cosines that place a body on the sun's yearly path across
/// the sky (the sun itself, or the moon) at a latitude.
pub(crate) struct OnTheDome {
    sin_lat: i64,
    cos_lat: i64,
    sin_dec: i64,
    cos_dec: i64,
    sin_hour: i64,
    cos_hour: i64,
}

impl OnTheDome {
    /// A body `along_mdeg` round the yearly path from where the sun stands
    /// at the winter solstice, at an hour angle and a latitude.
    pub(crate) fn new(along_mdeg: i32, hour_mdeg: i32, latitude_mdeg: i32) -> OnTheDome {
        // The declination: -tilt at the winter solstice, +tilt at the summer
        // solstice.
        let sin_dec = -(sin_mdeg(AXIAL_TILT_MDEG) * cos_mdeg(along_mdeg)) >> 30;
        let cos_dec = isqrt(i128::from(ONE) * i128::from(ONE) - i128::from(sin_dec).pow(2)) as i64;
        OnTheDome {
            sin_lat: sin_mdeg(latitude_mdeg),
            cos_lat: cos_mdeg(latitude_mdeg),
            sin_dec,
            cos_dec,
            sin_hour: sin_mdeg(hour_mdeg),
            cos_hour: cos_mdeg(hour_mdeg),
        }
    }

    /// The sun at `time`.
    fn sun(time: WorldTime, latitude_mdeg: i32) -> OnTheDome {
        OnTheDome::new(year_angle_mdeg(time), hour_angle_mdeg(time), latitude_mdeg)
    }

    /// The sine of the body's elevation, in Q30.
    fn sin_elevation(&self) -> i64 {
        let q = |a: i64, b: i64| (a * b) >> 30;
        q(self.sin_lat, self.sin_dec) + q(q(self.cos_lat, self.cos_dec), self.cos_hour)
    }

    /// The body's azimuth and elevation, in thousandths of a degree.
    pub(crate) fn azimuth_and_elevation(&self) -> (i32, i32) {
        let q = |a: i64, b: i64| (a * b) >> 30;
        // North and east parts of the body's direction along the ground.
        let north = q(self.sin_dec, self.cos_lat) - q(q(self.cos_dec, self.sin_lat), self.cos_hour);
        let east = -q(self.cos_dec, self.sin_hour);
        (atan2_mdeg(east, north), asin_mdeg(self.sin_elevation()))
    }
}

/// Where the sun stands at `time`, at `latitude_mdeg` (north positive).
pub fn sun_at(time: WorldTime, latitude_mdeg: i32) -> Sun {
    let (azimuth_mdeg, elevation_mdeg) =
        OnTheDome::sun(time, latitude_mdeg).azimuth_and_elevation();
    Sun {
        azimuth_mdeg,
        elevation_mdeg,
    }
}

/// True when the sun's centre is above [`SUNRISE_ELEVATION_MDEG`]: from
/// sunrise to sunset (spec §4.1). Plain wraiths withdraw from a fight then.
pub fn is_daylight(time: WorldTime, latitude_mdeg: i32) -> bool {
    OnTheDome::sun(time, latitude_mdeg).sin_elevation() > sin_mdeg(SUNRISE_ELEVATION_MDEG)
}

/// The first minute of `date` that is daylight, from midnight to noon, or
/// `None` when the sun does not rise that day (polar night) or never sets
/// (polar day, when midnight is already light).
pub fn sunrise(date: Date, latitude_mdeg: i32) -> Option<u32> {
    let light = |minute: u32| is_daylight(WorldTime { date, minute }, latitude_mdeg);
    let noon = MINUTES_PER_DAY / 2;
    if light(0) || !light(noon) {
        return None;
    }
    // The sun climbs from midnight to noon, so the first light minute is
    // found by halving.
    let (mut dark, mut lit) = (0, noon);
    while lit - dark > 1 {
        let mid = (dark + lit) / 2;
        if light(mid) {
            lit = mid;
        } else {
            dark = mid;
        }
    }
    Some(lit)
}

/// True in the [`DAWN_WINDOW_MINUTES`] starting at sunrise (Decided, D14).
pub fn in_dawn_window(time: WorldTime, latitude_mdeg: i32) -> bool {
    sunrise(time.date, latitude_mdeg)
        .is_some_and(|rise| (rise..rise + DAWN_WINDOW_MINUTES).contains(&time.minute))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_matches_known_sines() {
        assert_eq!(sin_mdeg(0), 0);
        assert_eq!(sin_mdeg(30_000), ONE / 2);
        assert_eq!(sin_mdeg(90_000), ONE);
        assert_eq!(sin_mdeg(150_000), ONE / 2);
        assert_eq!(sin_mdeg(210_000), -ONE / 2);
        assert_eq!(sin_mdeg(-30_000), -ONE / 2);
        assert_eq!(cos_mdeg(60_000), ONE / 2);
        // Between entries, within 4e-5 of the true sine (sin 0.5° = 0.0087265).
        assert!((sin_mdeg(500) - 9_370_065).abs() < ONE * 4 / 100_000);
    }

    #[test]
    fn asin_and_atan2_undo_sin() {
        for a in (-90_000..=90_000).step_by(1_237) {
            assert!((asin_mdeg(sin_mdeg(a)) - a).abs() <= 10, "{a}");
        }
        assert_eq!(atan2_mdeg(0, 5), 0);
        assert!((atan2_mdeg(5, 0) - 90_000).abs() <= 1);
        assert!((atan2_mdeg(0, -5) - 180_000).abs() <= 1);
        assert!((atan2_mdeg(-5, 0) - 270_000).abs() <= 1);
        assert!((atan2_mdeg(3, 3) - 45_000).abs() <= 10);
    }
}
