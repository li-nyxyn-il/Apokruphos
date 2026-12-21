//! The moon, Ilys (Lighting System Spec B7): where it stands at a moment and
//! latitude, and how much of its cycle has passed.
//!
//! Varif has one moon (Casimir, 18 Dec 2026). It keeps to the sun's yearly
//! path across the sky, ahead of the sun by its phase: beside the sun when
//! new, opposite it when full. So a full moon rises at sunset, rides high in
//! winter and low in summer. Whole numbers throughout, on the same integer
//! trigonometry as [`crate::sun`], so every platform agrees to the bit.

use crate::calendar::{DAYS_PER_YEAR, MINUTES_PER_DAY};
use crate::sun::{
    atan2_mdeg, cos_mdeg, hour_angle_mdeg, sin_mdeg, year_angle_mdeg, OnTheDome, WorldTime,
    AXIAL_TILT_MDEG,
};

/// Days from one new moon to the next. PLACEHOLDER: 40, from the lunar
/// calendar; the manuscript implies a little less. The first moment of year
/// 0 is a new moon (PLACEHOLDER), and as ten cycles fill a 400-day year, so
/// is the first of every year.
pub const MOON_CYCLE_DAYS: u32 = 40;

/// Where the moon stands, seen from the ground, and its phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moon {
    /// Clockwise from north, 0 to 360°, in thousandths of a degree.
    pub azimuth_mdeg: i32,
    /// Above the horizon (below it when negative), in thousandths of a
    /// degree.
    pub elevation_mdeg: i32,
    /// How much of the cycle has passed, 0 to 999: 0 is new, 250 the first
    /// quarter, 500 full and 750 the last quarter.
    pub phase_permille: u32,
}

/// Where Ilys stands at `time`, at `latitude_mdeg` (north positive), and its
/// phase.
pub fn moon_at(time: WorldTime, latitude_mdeg: i32) -> Moon {
    let cycle = u64::from(MOON_CYCLE_DAYS) * u64::from(MINUTES_PER_DAY);
    let days =
        u64::from(time.date.year) * u64::from(DAYS_PER_YEAR) + u64::from(time.date.day_of_year);
    let into_cycle = (days * u64::from(MINUTES_PER_DAY) + u64::from(time.minute)) % cycle;
    // How far ahead of the sun the moon is along the yearly path.
    let ahead = (into_cycle * 360_000 / cycle) as i32;
    let sun = year_angle_mdeg(time);
    let moon = (sun + ahead) % 360_000;
    // Being further round the sky, it crosses the south later than the sun
    // by the difference of their right ascensions.
    let hour = hour_angle_mdeg(time) - (right_ascension_mdeg(moon) - right_ascension_mdeg(sun));
    let (azimuth_mdeg, elevation_mdeg) =
        OnTheDome::new(moon, hour, latitude_mdeg).azimuth_and_elevation();
    Moon {
        azimuth_mdeg,
        elevation_mdeg,
        phase_permille: (into_cycle * 1000 / cycle) as u32,
    }
}

/// The right ascension of a body `along_mdeg` round the yearly path from
/// where the sun stands at the winter solstice.
fn right_ascension_mdeg(along_mdeg: i32) -> i32 {
    let y = -(cos_mdeg(along_mdeg) * cos_mdeg(AXIAL_TILT_MDEG)) >> 30;
    atan2_mdeg(y, sin_mdeg(along_mdeg))
}
