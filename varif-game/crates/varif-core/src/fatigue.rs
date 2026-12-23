//! Fatigue by the game minute (Casimir, 1 Dec 2026).
//!
//! Fatigue accrues for each game minute from what the party is doing: its
//! activity and travel mode, times a factor for the terrain. It does not
//! depend on distance or on how the time was ordered, so walking a road by
//! hand and fast-travelling it cost the same, and so do one long travel
//! order and many short ones. Rest recovers it.
//!
//! Every number here is an ASSUMPTION, to be tuned.
//!
//! A character's [`crate::Character::fatigue`] is in whole points. The part
//! of a point not yet spent is kept in [`crate::Character::fatigue_carry`], in
//! [`FATIGUE_UNITS_PER_POINT`]ths of a point, so whole numbers keep every run
//! the same.

use crate::units::{Terrain, TravelMode};
use serde::{Deserialize, Serialize};

/// Fatigue units in one point of fatigue.
pub const FATIGUE_UNITS_PER_POINT: u32 = 60_000;

/// What the party is doing while the clock moves, for fatigue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Activity {
    /// Standing, waiting, talking, making or striking camp.
    #[default]
    Idle,
    Travel {
        mode: TravelMode,
        terrain: Terrain,
    },
}

impl Activity {
    /// Fatigue units spent each game minute.
    ///
    /// ASSUMPTION: on foot half a point an hour, on horseback or by caravan a
    /// quarter, times 100% on a road, 150% on open ground and 200% on rough
    /// ground.
    pub fn strain_per_minute(self) -> u32 {
        match self {
            Activity::Idle => 0,
            Activity::Travel { mode, terrain } => {
                let per_hour_in_thousandths = match mode {
                    TravelMode::OnFoot => 500,
                    TravelMode::Horse | TravelMode::Caravan => 250,
                };
                let percent = match terrain {
                    Terrain::Road => 100,
                    Terrain::Open => 150,
                    Terrain::Rough => 200,
                };
                // Thousandths of a point an hour are units a minute, since a
                // point is 60,000 units and an hour is 60 minutes.
                per_hour_in_thousandths * percent / 100
            }
        }
    }

    /// Fatigue units spent each game minute by someone who feels `percent`
    /// of it ([`crate::Character::road_strain_percent`]). Rounded for the
    /// minute, so a road costs the same however its hours are cut up.
    pub fn strain_for(self, percent: u32) -> u32 {
        self.strain_per_minute() * percent / 100
    }
}

/// Fatigue units a night in camp recovers each game minute.
/// ASSUMPTION: five points over the eight hours of the night.
pub const CAMP_RECOVERY_PER_MINUTE: u32 = 625;

/// Fatigue units a night at an inn or a residence recovers each game minute.
/// ASSUMPTION: fifteen points over the eight hours of the night.
pub const INN_RECOVERY_PER_MINUTE: u32 = 1_875;

/// Whole points recovered at `rate` units a minute over `minutes`.
pub fn recovered(rate: u32, minutes: u32) -> u32 {
    let units = u64::from(rate) * u64::from(minutes);
    (units / u64::from(FATIGUE_UNITS_PER_POINT)) as u32
}

/// Spends `minutes` of `activity`, felt at `percent`, from a fatigue of `fatigue` points with
/// `carry` units already spent toward the next point. Returns the points
/// left (never below zero) and the new carry.
pub fn spend(
    fatigue: u32,
    carry: u32,
    activity: Activity,
    percent: u32,
    minutes: u32,
) -> (u32, u32) {
    let units = u64::from(carry) + u64::from(activity.strain_for(percent)) * u64::from(minutes);
    let point = u64::from(FATIGUE_UNITS_PER_POINT);
    let points = (units / point).min(u64::from(u32::MAX)) as u32;
    (fatigue.saturating_sub(points), (units % point) as u32)
}

/// [`spend`] for several runs of minutes, each felt at its own percent.
pub fn spend_runs(fatigue: u32, carry: u32, activity: Activity, runs: &[(u32, u32)]) -> (u32, u32) {
    let start = (fatigue, carry);
    runs.iter()
        .fold(start, |(left, carry), &(percent, minutes)| {
            spend(left, carry, activity, percent, minutes)
        })
}

/// Whole points that the runs of minutes in `runs`, each felt at its own
/// percent, will cost someone with `carry`.
pub fn cost(carry: u32, activity: Activity, runs: &[(u32, u32)]) -> u32 {
    u32::MAX - spend_runs(u32::MAX, carry, activity, runs).0
}
