//! The grackles' year (Casimir, 31 Dec 2026: "they should have migration
//! patterns. So certain seasons they move across regions. Not just a constant
//! spawn, but based on date and region data").
//!
//! They breed all over the low country in summer, a few here and a few there.
//! In autumn they gather in the north and go south, and the passage crosses
//! the land from one end to the other in the course of the season: a place
//! sees them for two or three weeks, thickest in the middle, on some days and
//! not on others. They winter in the south, where great flocks roam and wheel
//! over their roosts, and the north has none. In spring the passage comes back
//! the other way.
//!
//! No rule knows of them: the view draws them ([`grackles`] is all it asks).
//! Every draw is from the seed, the day and the place, in whole numbers.
//! PLACEHOLDER: every number.

use crate::ranges::COUNTRY;
use crate::rng::{derive, roll_chance, roll_range};
use crate::space::{WorldCell, CELLS_PER_MAP_CELL, MAP_HEIGHT};
use crate::weather::{Season, DAYS_PER_SEASON};

/// The domain of every draw about the passage of birds.
pub const DOMAIN_MIGRATION: u64 = 0x4D49_4752_4154_4501;

/// Draw fields under [`DOMAIN_MIGRATION`]. Never renumber.
const FLYING: u64 = 1;
const ROOST: u64 = 2;
const BREEDS: u64 = 3;
const ROAMS: u64 = 4;

/// Where the passage begins in autumn and where it ends, in thousandths of the
/// map from its northern edge: the low country's two ends.
const NORTH_END: i64 = 80;
const SOUTH_END: i64 = 640;
/// They winter south of this: from the valley of Yhlgrym down.
const WINTERS_FROM: i64 = 420;
/// How far before and behind its middle the passage reaches.
const PASSAGE: i64 = 55;

/// What the grackles are doing at a place on a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grackles {
    /// They are elsewhere, or keep to the trees today.
    None,
    /// A few that breed here.
    Breeding,
    /// Flock after flock goes over, so many in sight at once.
    Passing { north: bool, flocks: u32 },
    /// Great flocks roam the country, on this heading today, clockwise from
    /// north in degrees.
    Roaming { flocks: u32, heading: u32 },
}

/// How far down the map `cell` is, in thousandths.
fn latitude(cell: WorldCell) -> i64 {
    i64::from(cell.y) * 1_000 / (i64::from(MAP_HEIGHT) * i64::from(CELLS_PER_MAP_CELL))
}

/// How far north of `cell` the middle of the passage is on `day` of the year,
/// in thousandths of the map, in the seasons there is one: less than 0 when it
/// is south of it.
fn passage(day: u32, cell: WorldCell) -> Option<(bool, i64)> {
    let gone =
        i64::from(day % DAYS_PER_SEASON) * (SOUTH_END - NORTH_END) / i64::from(DAYS_PER_SEASON - 1);
    let (north, middle) = match Season::of_day(day) {
        Season::Autumn => (false, NORTH_END + gone),
        Season::Spring => (true, SOUTH_END - gone),
        Season::Winter | Season::Summer => return None,
    };
    Some((north, latitude(cell) - middle))
}

fn draw(seed: u64, field: u64, day: u64, cell: WorldCell) -> u64 {
    let country = |at: i32| i64::from(at.div_euclid(COUNTRY)) as u64;
    let place = [field, day, country(cell.x), country(cell.y)];
    derive(seed, DOMAIN_MIGRATION, &place)
}

/// What the grackles do round `cell` on `day_of_year`, of `day` in all.
pub fn grackles(seed: u64, day: u64, day_of_year: u32, cell: WorldCell) -> Grackles {
    let season = Season::of_day(day_of_year);
    let winters = latitude(cell) >= WINTERS_FROM;
    let wintering = match (season, passage(day_of_year, cell)) {
        (_, Some((north, off))) if off.abs() <= PASSAGE => {
            // Thickest in the middle, and on some days hardly a bird.
            let flocks = match draw(seed, FLYING, day, cell) % 10 {
                0..3 => 0,
                3..6 => 1,
                6..9 => 2,
                _ => 3,
            };
            let thick = u32::from(off.abs() <= PASSAGE / 2);
            return match flocks {
                0 => Grackles::None,
                flocks => Grackles::Passing {
                    north,
                    flocks: flocks + thick,
                },
            };
        }
        (Season::Winter, _) => true,
        // Ahead of the passage or behind it.
        (Season::Autumn, Some((_, off))) => off < 0,
        (Season::Spring, Some((_, off))) => off < 0,
        _ => false,
    };
    if !wintering {
        // Every third country has a colony, the same one every year.
        return if roll_chance(draw(seed, BREEDS, 0, cell), 34) {
            Grackles::Breeding
        } else {
            Grackles::None
        };
    }
    let roams = draw(seed, ROAMS, day, cell);
    if !winters || roll_chance(roams, 45) {
        return Grackles::None;
    }
    Grackles::Roaming {
        flocks: roll_range(roams >> 16, 1, 2),
        heading: roll_range(roams >> 32, 0, 359),
    }
}

/// Whether they come to a roost near `cell` before dark on `day_of_year`: in
/// every fifth country of those they winter in, the same one all winter, and
/// wherever the passage rests for the night.
pub fn grackles_roost(seed: u64, day: u64, day_of_year: u32, cell: WorldCell) -> bool {
    match grackles(seed, day, day_of_year, cell) {
        Grackles::Passing { .. } => roll_chance(draw(seed, ROOST, day, cell), 40),
        Grackles::Breeding => false,
        Grackles::Roaming { .. } | Grackles::None => {
            let gone = passage(day_of_year, cell).is_some_and(|(_, off)| off >= 0);
            let summer = Season::of_day(day_of_year) == Season::Summer;
            let year = day / u64::from(crate::calendar::DAYS_PER_YEAR);
            !gone
                && !summer
                && latitude(cell) >= WINTERS_FROM
                && roll_chance(draw(seed, ROOST, year, cell), 20)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(latitude: i64) -> impl Iterator<Item = WorldCell> {
        let y = latitude * i64::from(MAP_HEIGHT) * i64::from(CELLS_PER_MAP_CELL) / 1_000;
        (0..60).map(move |x| WorldCell::new(x * COUNTRY, y as i32 + 40))
    }

    /// The days of the year on which more than a third of the countries at a
    /// latitude see them go over, first and last, and which way.
    fn passes(place: i64, season: u32) -> Option<(u32, u32, bool)> {
        let mut days = Vec::new();
        let mut north = None;
        for day in season * DAYS_PER_SEASON..(season + 1) * DAYS_PER_SEASON {
            let over = at(place).filter_map(|cell| match grackles(192, day.into(), day, cell) {
                Grackles::Passing { north, flocks } => {
                    assert!((1..=4).contains(&flocks));
                    Some(north)
                }
                _ => None,
            });
            let over: Vec<bool> = over.collect();
            if over.len() > 20 {
                days.push(day);
                north = over.first().copied();
            }
        }
        Some((*days.first()?, *days.last()?, north?))
    }

    /// The passage goes south through autumn and north through spring, and is
    /// over a place for some weeks only.
    #[test]
    fn the_passage_crosses_the_land() {
        for (season, southward) in [(3, true), (1, false)] {
            let places = [180, 300, 450, 560];
            let seen: Vec<_> = places.map(|place| passes(place, season).unwrap()).into();
            for (first, last, north) in &seen {
                assert_eq!(*north, !southward);
                assert!((12..=26).contains(&(last - first)), "{seen:?}");
            }
            let in_turn = |a: u32, b: u32| if southward { a < b } else { a > b };
            assert!(seen.windows(2).all(|w| in_turn(w[0].0, w[1].0)), "{seen:?}");
        }
        assert!(passes(450, 0).is_none() && passes(450, 2).is_none());
    }

    /// In winter the north has none and the south has great flocks, though not
    /// everywhere; in summer a few breed here and there.
    #[test]
    fn they_winter_in_the_south() {
        let count = |day: u32, place: i64, fits: fn(&Grackles) -> bool| {
            let all = at(place).map(|cell| grackles(192, day.into(), day, cell));
            all.filter(fits).count()
        };
        let roams = |g: &Grackles| matches!(g, Grackles::Roaming { .. });
        let breeds = |g: &Grackles| matches!(g, Grackles::Breeding);
        assert_eq!(count(50, 200, |g| *g != Grackles::None), 0);
        assert!((15..50).contains(&count(50, 450, roams)));
        assert_eq!(count(250, 450, roams), 0);
        assert!((8..35).contains(&count(250, 450, breeds)));
        // Before the passage has come north again they are still there.
        assert!(count(101, 450, roams) > 10);
        assert_eq!(count(199, 450, roams), 0);
        let roosts = |day: u32, place| {
            let roost = |&cell: &WorldCell| grackles_roost(192, day.into(), day, cell);
            at(place).filter(roost).count()
        };
        assert!((4..25).contains(&roosts(50, 450)));
        assert_eq!((roosts(50, 200), roosts(250, 450)), (0, 0));
    }
}
