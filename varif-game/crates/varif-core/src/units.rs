//! Lengths and game time, as two types that never mix (Casimir, 1 Dec 2026).
//!
//! A [`Distance`] is a length, counted in walk-minutes: the distance covered
//! on foot on a road in one game minute. Sixty make a league (about 80 m
//! each). It is not a time. [`GameMinutes`] is game time. Each way of
//! travelling covers a different distance in a minute, so the only bridges
//! between the two are named for one: [`on_foot`] and [`time_on_foot`].

use serde::{Deserialize, Serialize};
use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Sub};

/// Walk-minutes in one league.
pub const WALK_MINUTES_PER_LEAGUE: u32 = 60;

/// A length along a road, in walk-minutes.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Distance(u32);

impl Distance {
    pub const ZERO: Distance = Distance(0);
    pub const LEAGUE: Distance = Distance(WALK_MINUTES_PER_LEAGUE);

    pub const fn from_walk_minutes(walk_minutes: u32) -> Distance {
        Distance(walk_minutes)
    }

    pub const fn from_leagues(leagues: u32) -> Distance {
        Distance(leagues.saturating_mul(WALK_MINUTES_PER_LEAGUE))
    }

    /// The nearest whole walk-minute to `leagues`, or `None` for a negative
    /// or not-a-number length.
    pub fn from_leagues_f64(leagues: f64) -> Option<Distance> {
        let walk_minutes = (leagues * f64::from(WALK_MINUTES_PER_LEAGUE)).round();
        (walk_minutes.is_finite() && walk_minutes >= 0.0 && walk_minutes <= f64::from(u32::MAX))
            .then_some(Distance(walk_minutes as u32))
    }

    pub const fn walk_minutes(self) -> u32 {
        self.0
    }

    /// The length in leagues, for showing and for drawing a map.
    pub fn leagues(self) -> f64 {
        f64::from(self.0) / f64::from(WALK_MINUTES_PER_LEAGUE)
    }

    /// Whole leagues, when the length is exactly that.
    pub fn whole_leagues(self) -> Option<u32> {
        self.0
            .is_multiple_of(WALK_MINUTES_PER_LEAGUE)
            .then_some(self.0 / WALK_MINUTES_PER_LEAGUE)
    }

    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }
}

impl Add for Distance {
    type Output = Distance;
    fn add(self, other: Distance) -> Distance {
        Distance(self.0.saturating_add(other.0))
    }
}

impl AddAssign for Distance {
    fn add_assign(&mut self, other: Distance) {
        *self = *self + other;
    }
}

/// What is left of `self` after `other`, never below zero.
impl Sub for Distance {
    type Output = Distance;
    fn sub(self, other: Distance) -> Distance {
        Distance(self.0.saturating_sub(other.0))
    }
}

impl Sum for Distance {
    fn sum<I: Iterator<Item = Distance>>(iter: I) -> Distance {
        iter.fold(Distance::ZERO, Add::add)
    }
}

/// "1 league", "27 leagues", "0.5 leagues": up to two decimals.
impl fmt::Display for Distance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if *self == Distance::LEAGUE {
            return write!(f, "1 league");
        }
        if let Some(whole) = self.whole_leagues() {
            return write!(f, "{whole} leagues");
        }
        let text = format!("{:.2}", self.leagues());
        let text = text.trim_end_matches('0').trim_end_matches('.');
        write!(f, "{text} leagues")
    }
}

/// A span of game time, in minutes.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct GameMinutes(u32);

impl GameMinutes {
    pub const ZERO: GameMinutes = GameMinutes(0);

    pub const fn new(minutes: u32) -> GameMinutes {
        GameMinutes(minutes)
    }

    pub const fn from_hours(hours: u32) -> GameMinutes {
        GameMinutes(hours.saturating_mul(60))
    }

    pub const fn minutes(self) -> u32 {
        self.0
    }

    /// Whole hours, rounded down.
    pub const fn whole_hours(self) -> u32 {
        self.0 / 60
    }

    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }
}

impl Add for GameMinutes {
    type Output = GameMinutes;
    fn add(self, other: GameMinutes) -> GameMinutes {
        GameMinutes(self.0.saturating_add(other.0))
    }
}

impl AddAssign for GameMinutes {
    fn add_assign(&mut self, other: GameMinutes) {
        *self = *self + other;
    }
}

impl Sum for GameMinutes {
    fn sum<I: Iterator<Item = GameMinutes>>(iter: I) -> GameMinutes {
        iter.fold(GameMinutes::ZERO, Add::add)
    }
}

/// "1 hour", "30 minutes", "2 hours 30 minutes".
impl fmt::Display for GameMinutes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (hours, minutes) = (self.0 / 60, self.0 % 60);
        let plural = |n: u32, one: &str| {
            if n == 1 {
                format!("1 {one}")
            } else {
                format!("{n} {one}s")
            }
        };
        match (hours, minutes) {
            (0, m) => write!(f, "{}", plural(m, "minute")),
            (h, 0) => write!(f, "{}", plural(h, "hour")),
            (h, m) => write!(f, "{} {}", plural(h, "hour"), plural(m, "minute")),
        }
    }
}

/// How far the party walks on a road in `time`: one walk-minute a minute.
pub const fn on_foot(time: GameMinutes) -> Distance {
    Distance(time.0)
}

/// How long walking `distance` on a road takes.
pub const fn time_on_foot(distance: Distance) -> GameMinutes {
    GameMinutes(distance.0)
}

/// The weight one person can carry and set off. PLACEHOLDER.
pub const PERSON_LOAD: u32 = 40;
/// What a horse adds to that. PLACEHOLDER.
pub const HORSE_LOAD: u32 = 80;
/// What a wagon and its oxen add. PLACEHOLDER.
pub const WAGON_LOAD: u32 = 1_000;

/// How the party travels (Casimir, 1 Dec 2026). Each mode covers its own
/// distance in a game minute, by [`Terrain`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TravelMode {
    #[default]
    OnFoot,
    /// The fastest mode.
    Horse,
    /// Faster than walking on a road, slower than walking off it.
    Caravan,
}

/// The ground travelled over, for pace and for fatigue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Terrain {
    #[default]
    Road,
    /// Open ground off the road.
    Open,
    /// Forest, hills and marsh.
    Rough,
}

impl TravelMode {
    pub const ALL: [TravelMode; 3] = [TravelMode::OnFoot, TravelMode::Horse, TravelMode::Caravan];

    pub fn name(self) -> &'static str {
        match self {
            TravelMode::OnFoot => "on foot",
            TravelMode::Horse => "on horseback",
            TravelMode::Caravan => "by caravan",
        }
    }

    /// The weight a party of `people` can set off with in this mode: 40 for
    /// each person, 80 more for each horse when riding, one apiece, and
    /// 1,000 more for a caravan's wagon. PLACEHOLDER numbers.
    ///
    /// ASSUMPTION: the mode stands for the animals until the party owns
    /// them (plan track Q5 and Q6).
    pub fn load_limit(self, people: u32) -> u32 {
        let carried = people.saturating_mul(PERSON_LOAD);
        carried.saturating_add(match self {
            TravelMode::OnFoot => 0,
            TravelMode::Horse => people.saturating_mul(HORSE_LOAD),
            TravelMode::Caravan => WAGON_LOAD,
        })
    }

    /// The pace on `terrain`: `(walk_minutes, game_minutes)`, the distance
    /// covered in that many game minutes.
    ///
    /// On foot (Casimir, 1 Dec 2026): road 1 league an hour, open ground
    /// 2/3, rough ground 1/2. ASSUMPTION, the proposed paces: horse road 2,
    /// open 1.5, rough 2/3; caravan road 1.25, open 1/2, rough 1/4.
    pub const fn pace(self, terrain: Terrain) -> (u32, u32) {
        match (self, terrain) {
            (TravelMode::OnFoot, Terrain::Road) => (1, 1),
            (TravelMode::OnFoot, Terrain::Open) => (2, 3),
            (TravelMode::OnFoot, Terrain::Rough) => (1, 2),
            (TravelMode::Horse, Terrain::Road) => (2, 1),
            (TravelMode::Horse, Terrain::Open) => (3, 2),
            (TravelMode::Horse, Terrain::Rough) => (2, 3),
            (TravelMode::Caravan, Terrain::Road) => (5, 4),
            (TravelMode::Caravan, Terrain::Open) => (1, 2),
            (TravelMode::Caravan, Terrain::Rough) => (1, 4),
        }
    }

    /// The distance covered on `terrain` in `time`, rounded down.
    pub fn distance_in(self, terrain: Terrain, time: GameMinutes) -> Distance {
        let (walk, per) = self.pace(terrain);
        let covered = u64::from(time.0) * u64::from(walk) / u64::from(per);
        Distance(covered.min(u64::from(u32::MAX)) as u32)
    }

    /// How long covering `distance` on `terrain` takes, rounded up to a
    /// whole game minute.
    pub fn time_for(self, terrain: Terrain, distance: Distance) -> GameMinutes {
        let (walk, per) = self.pace(terrain);
        let minutes = (u64::from(distance.0) * u64::from(per)).div_ceil(u64::from(walk));
        GameMinutes(minutes.min(u64::from(u32::MAX)) as u32)
    }
}

/// Reads and writes a [`Distance`] as leagues in the world data: a whole
/// number when it is one (`leagues: 3`), else a decimal (`leagues: 0.5`).
pub(crate) mod leagues_text {
    use super::Distance;
    use serde::de::{self, Visitor};
    use serde::{Deserializer, Serializer};
    use std::fmt;

    pub fn serialize<S: Serializer>(distance: &Distance, s: S) -> Result<S::Ok, S::Error> {
        match distance.whole_leagues() {
            Some(whole) => s.serialize_u32(whole),
            None => s.serialize_f64(distance.leagues()),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Distance, D::Error> {
        struct Leagues;
        impl Visitor<'_> for Leagues {
            type Value = Distance;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "a length in leagues, 0 or more")
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Distance, E> {
                u32::try_from(v)
                    .ok()
                    .and_then(|v| v.checked_mul(super::WALK_MINUTES_PER_LEAGUE))
                    .map(Distance::from_walk_minutes)
                    .ok_or_else(|| E::custom(format!("{v} leagues is too long")))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Distance, E> {
                match u64::try_from(v) {
                    Ok(v) => self.visit_u64(v),
                    Err(_) => Err(E::custom(format!("a road cannot be {v} leagues long"))),
                }
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Distance, E> {
                Distance::from_leagues_f64(v)
                    .ok_or_else(|| E::custom(format!("a road cannot be {v} leagues long")))
            }
        }
        d.deserialize_any(Leagues)
    }
}
