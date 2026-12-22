//! Visual weather (Pixel Vista roadmap step 60, spec §6 and D4).
//!
//! The weather is read by the view, and by one rule: the mountain wraiths
//! walk only in fog ([`crate::World::wraiths_abroad`]; Casimir, 21 Dec
//! 2026, the one exception to D4). No other sim system reads it, and it
//! never touches [`crate::World`]'s own generator. It is a pure function of
//! the game's seed, a place key (a region's), the climate it has and the
//! absolute game hour, drawn on its own domain, [`DOMAIN_WEATHER`].
//!
//! - **States.** Each hour has a [`SkyState`]: clear, haze, overcast, rain,
//!   storm, snow or fog, with a wind and a [`Visibility`] band.
//! - **A Markov chain per climate.** `data/world/weather.ron` gives each
//!   climate a table of hourly moves between states for each season.
//! - **Epochs.** To stay a pure function the chain restarts every
//!   [`EPOCH_HOURS`]: it is warmed up for [`WARMUP_HOURS`] from clear, then
//!   steps hour by hour to the hour asked for. Each step's draw is derived
//!   from (seed, place, epoch, step), so no answer depends on what was asked
//!   before. The cost is a sudden change at most once an epoch, at midnight.
//! - **Wind.** Each epoch has a direction about the climate's prevailing
//!   wind; each hour turns it a little. Its force, on the Beaufort scale,
//!   is drawn from a range per state.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::calendar::{DAYS_PER_YEAR, HOURS_PER_DAY};
use crate::rng::{derive, roll_range};
use crate::sun::WorldTime;
use crate::MINUTES_PER_HOUR;

/// The domain of the visual weather's draws. Kept apart from every other,
/// so the weather can never move a fight or a hill.
pub const DOMAIN_WEATHER: u64 = 0x5745_4154_4845_5201;

/// Hours in a weather epoch: the chain restarts at the start of each
/// (PLACEHOLDER: four days).
pub const EPOCH_HOURS: u64 = 4 * HOURS_PER_DAY as u64;

/// Hours the chain runs from clear before an epoch begins, so it starts
/// from a likely state rather than always clear.
pub const WARMUP_HOURS: u64 = 24;

/// Days in a season: four to the year.
pub const DAYS_PER_SEASON: u32 = DAYS_PER_YEAR / 4;

/// The climate a region with none takes.
pub const DEFAULT_CLIMATE: &str = "temperate";

/// The file the climates are read from, in `data/world/`.
pub const WEATHER_FILE: &str = "weather.ron";

/// The sky's state for an hour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SkyState {
    Clear,
    Haze,
    Overcast,
    Rain,
    Storm,
    Snow,
    Fog,
}

impl SkyState {
    pub const ALL: [SkyState; 7] = [
        SkyState::Clear,
        SkyState::Haze,
        SkyState::Overcast,
        SkyState::Rain,
        SkyState::Storm,
        SkyState::Snow,
        SkyState::Fog,
    ];

    /// How far one sees under this sky.
    pub fn visibility(self) -> Visibility {
        match self {
            SkyState::Clear | SkyState::Overcast => Visibility::Clear,
            SkyState::Haze => Visibility::Hazy,
            SkyState::Rain => Visibility::Reduced,
            SkyState::Storm | SkyState::Snow => Visibility::Poor,
            SkyState::Fog => Visibility::Fog,
        }
    }

    /// The wind's force under this sky, lowest and highest, on the
    /// Beaufort scale (PLACEHOLDER).
    pub fn wind_force(self) -> (u32, u32) {
        match self {
            SkyState::Clear => (0, 3),
            SkyState::Haze => (0, 2),
            SkyState::Overcast => (1, 4),
            SkyState::Rain => (2, 5),
            SkyState::Storm => (6, 9),
            SkyState::Snow => (1, 5),
            SkyState::Fog => (0, 1),
        }
    }
}

/// How far one sees: the view scales its haze bands by it (spec §4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Visibility {
    Clear,
    Hazy,
    Reduced,
    Poor,
    Fog,
}

/// A season of the year. The year opens on the first day of winter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Season {
    Winter,
    Spring,
    Summer,
    Autumn,
}

impl Season {
    pub const ALL: [Season; 4] = [
        Season::Winter,
        Season::Spring,
        Season::Summer,
        Season::Autumn,
    ];

    /// The season of a day of the year (counted from 0).
    pub fn of_day(day_of_year: u32) -> Season {
        Season::ALL[((day_of_year % DAYS_PER_YEAR) / DAYS_PER_SEASON) as usize]
    }
}

/// One state's moves for the next hour: where to, and how likely, as
/// whole-number weights.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeatherRow {
    pub from: SkyState,
    pub to: Vec<(SkyState, u32)>,
}

/// The hourly moves for some seasons of a climate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeasonTable {
    pub seasons: Vec<Season>,
    pub hourly: Vec<WeatherRow>,
}

impl SeasonTable {
    /// The state after `from`, chosen by `draw`.
    fn next(&self, from: SkyState, draw: u64) -> SkyState {
        let Some(row) = self.hourly.iter().find(|row| row.from == from) else {
            return from;
        };
        let total: u64 = row.to.iter().map(|&(_, w)| u64::from(w)).sum();
        if total == 0 {
            return from;
        }
        let mut pick = draw % total;
        for &(state, weight) in &row.to {
            if pick < u64::from(weight) {
                return state;
            }
            pick -= u64::from(weight);
        }
        from
    }
}

/// A climate: its prevailing wind and its tables.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Climate {
    pub key: String,
    pub name: String,
    /// Where the wind most often blows from, in degrees clockwise from
    /// north.
    pub prevailing_wind_deg: u16,
    pub tables: Vec<SeasonTable>,
}

impl Climate {
    /// The table for `season`.
    fn table(&self, season: Season) -> Option<&SeasonTable> {
        self.tables.iter().find(|t| t.seasons.contains(&season))
    }
}

/// Every climate: the contents of `weather.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Climates {
    pub climates: Vec<Climate>,
}

/// What is wrong with a climates file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WeatherError {
    Parse(String),
    NoClimates,
    DuplicateClimate(String),
    /// A climate gives a season no table, or two.
    Season {
        climate: String,
        season: Season,
        tables: usize,
    },
    /// A table reaches a state it gives no moves from.
    NoRow {
        climate: String,
        state: SkyState,
    },
    /// A table gives a state's moves twice.
    DuplicateRow {
        climate: String,
        state: SkyState,
    },
    /// A row's weights add up to nothing.
    EmptyRow {
        climate: String,
        state: SkyState,
    },
    /// A wind direction of 360° or more.
    Wind {
        climate: String,
        degrees: u16,
    },
    /// A region names a climate the file lacks.
    UnknownClimate {
        region: String,
        climate: String,
    },
}

impl fmt::Display for WeatherError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WeatherError::Parse(e) => write!(f, "{WEATHER_FILE}: {e}"),
            WeatherError::NoClimates => write!(f, "{WEATHER_FILE}: no climates"),
            WeatherError::DuplicateClimate(key) => {
                write!(f, "{WEATHER_FILE}: climate {key} is listed twice")
            }
            WeatherError::Season {
                climate,
                season,
                tables,
            } => write!(
                f,
                "{WEATHER_FILE}: climate {climate} gives {season:?} {tables} tables, not one"
            ),
            WeatherError::NoRow { climate, state } => write!(
                f,
                "{WEATHER_FILE}: climate {climate} reaches {state:?} but gives no moves from it"
            ),
            WeatherError::DuplicateRow { climate, state } => write!(
                f,
                "{WEATHER_FILE}: climate {climate} gives the moves from {state:?} twice in one table"
            ),
            WeatherError::EmptyRow { climate, state } => write!(
                f,
                "{WEATHER_FILE}: climate {climate}'s moves from {state:?} weigh nothing"
            ),
            WeatherError::Wind { climate, degrees } => write!(
                f,
                "{WEATHER_FILE}: climate {climate}'s prevailing wind of {degrees}° is not below 360°"
            ),
            WeatherError::UnknownClimate { region, climate } => {
                write!(f, "region {region} names climate {climate}, which {WEATHER_FILE} lacks")
            }
        }
    }
}

impl std::error::Error for WeatherError {}

impl Climates {
    /// Reads and checks the text of `weather.ron`.
    pub fn parse(text: &str) -> Result<Climates, WeatherError> {
        let climates: Climates =
            ron::from_str(text).map_err(|e| WeatherError::Parse(e.to_string()))?;
        climates.check()?;
        Ok(climates)
    }

    /// Checks the climates: at least one, keys unique, each season in one
    /// table, every reachable state with one row that weighs something.
    pub fn check(&self) -> Result<(), WeatherError> {
        if self.climates.is_empty() {
            return Err(WeatherError::NoClimates);
        }
        let mut keys = BTreeSet::new();
        for climate in &self.climates {
            let name = || climate.key.clone();
            if !keys.insert(climate.key.as_str()) {
                return Err(WeatherError::DuplicateClimate(name()));
            }
            if climate.prevailing_wind_deg >= 360 {
                return Err(WeatherError::Wind {
                    climate: name(),
                    degrees: climate.prevailing_wind_deg,
                });
            }
            for season in Season::ALL {
                let tables = climate
                    .tables
                    .iter()
                    .filter(|t| t.seasons.contains(&season))
                    .count();
                if tables != 1 {
                    return Err(WeatherError::Season {
                        climate: name(),
                        season,
                        tables,
                    });
                }
            }
            for table in &climate.tables {
                let mut rows = BTreeSet::new();
                for row in &table.hourly {
                    if !rows.insert(row.from) {
                        return Err(WeatherError::DuplicateRow {
                            climate: name(),
                            state: row.from,
                        });
                    }
                    if row.to.iter().all(|&(_, w)| w == 0) {
                        return Err(WeatherError::EmptyRow {
                            climate: name(),
                            state: row.from,
                        });
                    }
                }
                // The chain starts from clear, so clear needs a row too.
                let reached = table
                    .hourly
                    .iter()
                    .flat_map(|row| row.to.iter().filter(|(_, w)| *w > 0).map(|(s, _)| *s))
                    .chain([SkyState::Clear]);
                for state in reached {
                    if !rows.contains(&state) {
                        return Err(WeatherError::NoRow {
                            climate: name(),
                            state,
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// The climate with `key`.
    pub fn climate(&self, key: &str) -> Option<&Climate> {
        self.climates.iter().find(|c| c.key == key)
    }

    /// Checks that every region's climate is in the file.
    pub fn check_regions(&self, regions: &[crate::Region]) -> Result<(), WeatherError> {
        for region in regions {
            if self.climate(region.climate()).is_none() {
                return Err(WeatherError::UnknownClimate {
                    region: region.key.key().to_string(),
                    climate: region.climate().to_string(),
                });
            }
        }
        Ok(())
    }
}

/// The weather for an hour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Weather {
    pub sky: SkyState,
    /// Where the wind blows from, in degrees clockwise from north.
    pub wind_from_deg: u16,
    /// The wind's force on the Beaufort scale, 0 to 12.
    pub wind_force: u8,
    pub visibility: Visibility,
}

/// The climates of `data/world/weather.ron`, built into the program: what
/// the rules read.
pub fn climates() -> &'static Climates {
    static CLIMATES: OnceLock<Climates> = OnceLock::new();
    CLIMATES.get_or_init(|| {
        Climates::parse(include_str!("../../../data/world/weather.ron"))
            .expect("data/world/weather.ron is checked by the tests")
    })
}

/// Hours since the start of year 0 at `time`'s hour.
pub fn absolute_hour(time: WorldTime) -> u64 {
    let days =
        u64::from(time.date.year) * u64::from(DAYS_PER_YEAR) + u64::from(time.date.day_of_year);
    days * u64::from(HOURS_PER_DAY) + u64::from(time.minute / MINUTES_PER_HOUR)
}

/// The season of an absolute hour.
fn season_of_hour(hour: u64) -> Season {
    let day = (hour / u64::from(HOURS_PER_DAY)) % u64::from(DAYS_PER_YEAR);
    Season::of_day(day as u32)
}

/// A place key folded to a number (FNV-1a), so the weather of a place
/// does not depend on where it sits in any list.
fn place_hash(place: &str) -> u64 {
    place.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3)
    })
}

/// The weather at `place` (a region's key) in `climate` at absolute game
/// hour `hour`, for the game of `seed`.
pub fn weather_at(seed: u64, climate: &Climate, place: &str, hour: u64) -> Weather {
    *weather_since_epoch(seed, climate, place, hour)
        .last()
        .expect("an epoch holds at least its first hour")
}

/// The weather of every hour from the start of `hour`'s epoch to `hour`
/// itself, as [`weather_at`] gives each: what has blown since the epoch
/// began, for the view's drifting clouds.
pub fn weather_since_epoch(seed: u64, climate: &Climate, place: &str, hour: u64) -> Vec<Weather> {
    let place = place_hash(place);
    let epoch = hour / EPOCH_HOURS;
    let start = epoch * EPOCH_HOURS;
    let draw = |step: u64, field: u64| derive(seed, DOMAIN_WEATHER, &[place, epoch, step, field]);
    // Steps 0 to WARMUP_HOURS - 1 warm the chain up on the hours before the
    // epoch; then one step an hour from its start to `hour`.
    let step_on = |sky: SkyState, step: u64| {
        let at = (start + step).saturating_sub(WARMUP_HOURS);
        let Some(table) = climate.table(season_of_hour(at)) else {
            return sky;
        };
        table.next(sky, draw(step, 0))
    };
    let swing = roll_range(draw(0, 1), 0, 90) as i32 - 45;
    let weather = |sky: SkyState, steps: u64| {
        let turn = roll_range(draw(steps, 2), 0, 30) as i32 - 15;
        let (low, high) = sky.wind_force();
        Weather {
            sky,
            wind_from_deg: (i32::from(climate.prevailing_wind_deg) + swing + turn).rem_euclid(360)
                as u16,
            wind_force: roll_range(draw(steps, 3), low, high) as u8,
            visibility: sky.visibility(),
        }
    };
    let mut sky = (0..WARMUP_HOURS).fold(SkyState::Clear, step_on);
    let mut hours = vec![weather(sky, WARMUP_HOURS)];
    for step in WARMUP_HOURS..WARMUP_HOURS + (hour - start) {
        sky = step_on(sky, step);
        hours.push(weather(sky, step + 1));
    }
    hours
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seasons_follow_the_calendar() {
        assert_eq!(Season::of_day(0), Season::Winter);
        assert_eq!(Season::of_day(99), Season::Winter);
        assert_eq!(Season::of_day(100), Season::Spring);
        assert_eq!(Season::of_day(200), Season::Summer);
        assert_eq!(Season::of_day(399), Season::Autumn);
    }

    #[test]
    fn place_hashes_are_fnv_1a() {
        assert_eq!(place_hash(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(place_hash("a"), 0xaf63_dc4c_8601_ec8c);
    }
}
