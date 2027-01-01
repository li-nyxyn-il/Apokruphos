//! Which animals live where, and how many (Casimir, 31 Dec 2026: "the
//! variation is so even that it makes the whole world feel very one note").
//!
//! An encounter table says what a whole biome holds, and a biome runs for
//! hundreds of kilometres. Here the land is parted into countries a few
//! kilometres across, which run into one another:
//!
//! - **How rich** a country is ([`plenty`]): some are full of game and some
//!   all but empty.
//! - **What it holds** ([`share`]): this valley has the bison, the next the
//!   pronghorn, and a third the rabbits.
//!
//! Half of each stays as it is for good, so that a place can be known by its
//! animals, and half moves on with the seasons, so that the herds do. Over the
//! whole land both come to about 100, so the tables' own numbers still say how
//! many there are in all.
//!
//! One country is known for what it holds whatever the draws say: the valley of
//! Yhlgrym has its bison all year ([`KNOWN_FOR`]).
//!
//! Nothing is saved: every draw is from the seed, the season and the place, in
//! whole numbers. PLACEHOLDER: every number.

use crate::mob::MobId;
use crate::rng::derive;
use crate::space::WorldCell;
use crate::weather::DAYS_PER_SEASON;

/// The domain of every draw about what lives where.
pub const DOMAIN_RANGES: u64 = 0x5241_4E47_4553_0001;

/// Draw fields under [`DOMAIN_RANGES`]. Never renumber.
const PLENTY: u64 = 1;
const SHARE: u64 = 2;

/// How far apart the points are that a country is drawn from, in cells: 4 km.
pub const COUNTRY: i32 = 2_048;

/// The most [`plenty`] and [`share`] come to, out of 100.
const RICHEST: i64 = 300;
const MOST_SHARE: i64 = 400;

/// Countries known for a species (Casimir, 30 Dec 2026: "massive herds of bison
/// in the valley"): which, the middle, how far it reaches in cells, and how
/// much of it there is in the middle at the least, out of 100. The valley from
/// Yhlgrym up the road to Atzhaim, 24 km of it.
const KNOWN_FOR: [(&str, WorldCell, i64, i64); 1] =
    [("bison", WorldCell::new(913_000, 860_000), 12_000, 165)];

/// How much of `mob` (or of any game, for `None`) `cell` has at the least for
/// what its country is known for, less and less toward the edge of it.
fn known(mob: Option<&MobId>, cell: WorldCell) -> i64 {
    let here = KNOWN_FOR.iter().map(|&(of, middle, reach, least)| {
        let away = i64::from((cell.x - middle.x).abs().max((cell.y - middle.y).abs()));
        let its = mob.is_none_or(|mob| mob.as_str() == of);
        if its {
            least * (reach - away).max(0) / reach
        } else {
            0
        }
    });
    here.max().unwrap_or(0)
}

/// A draw from 0 to 1,000 for each point of the lattice, and between them
/// what is between.
fn lie_of(seed: u64, fields: [u64; 3], cell: WorldCell) -> i64 {
    let at = |x: i32, y: i32| {
        let [kind, of, season] = fields;
        let place = [kind, of, season, i64::from(x) as u64, i64::from(y) as u64];
        (derive(seed, DOMAIN_RANGES, &place) % 1_001) as i64
    };
    let (x, y) = (cell.x.div_euclid(COUNTRY), cell.y.div_euclid(COUNTRY));
    let (along, down) = (
        i64::from(cell.x.rem_euclid(COUNTRY)),
        i64::from(cell.y.rem_euclid(COUNTRY)),
    );
    let side = i64::from(COUNTRY);
    let row = |y: i32| at(x, y) * (side - along) + at(x + 1, y) * along;
    (row(y) * (side - down) + row(y + 1) * down) / (side * side)
}

/// The mean of what lies there for good and what the season of `day` brings,
/// from 0 to 1,000.
fn now(seed: u64, day: u64, kind: u64, of: u64, cell: WorldCell) -> i64 {
    let season = day / u64::from(DAYS_PER_SEASON) + 1;
    (lie_of(seed, [kind, of, 0], cell) + lie_of(seed, [kind, of, season], cell)) / 2
}

/// How much game the country round `cell` holds on `day`, out of 100 of what
/// its biome's table says.
pub fn plenty(seed: u64, day: u64, cell: WorldCell) -> u64 {
    let here = now(seed, day, PLENTY, 0, cell);
    let drawn = (100 + (here - 500) * 3 / 5).clamp(0, RICHEST);
    // Known for one kind, a country has at least the usual number of any.
    drawn.max(known(None, cell).min(100)) as u64
}

/// How much of it is `mob`, out of 100 of the weight or chance the table gives
/// it.
pub fn share(seed: u64, day: u64, mob: &MobId, cell: WorldCell) -> u64 {
    let of = mob
        .as_str()
        .bytes()
        .fold(0, |of, byte| derive(of, DOMAIN_RANGES, &[byte.into()]));
    let here = now(seed, day, SHARE, of, cell);
    let drawn = (100 + (here - 500)).clamp(0, MOST_SHARE);
    drawn.max(known(Some(mob), cell)) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Over the land it comes to about what the tables say, but one country is
    /// nearly empty and another full, a step changes little, and some of it
    /// moves on with the season.
    #[test]
    fn countries_differ_and_the_land_as_a_whole_does_not() {
        let bison = MobId::new("bison");
        let places: Vec<WorldCell> = (0..40)
            .flat_map(|x| (0..40).map(move |y| WorldCell::new(x * 1_500, y * 1_500 - 9_000)))
            .collect();
        for of in [
            &(|cell, day| plenty(192, day, cell)) as &dyn Fn(WorldCell, u64) -> u64,
            &|cell, day| share(192, day, &bison, cell),
        ] {
            let here: Vec<u64> = places.iter().map(|&cell| of(cell, 9)).collect();
            let mean = here.iter().sum::<u64>() / here.len() as u64;
            assert!((85..=125).contains(&mean), "{mean}");
            assert!(here.iter().filter(|&&n| n < 40).count() > 100);
            assert!(here.iter().filter(|&&n| n > 180).count() > 100);
            let same = |a: u64, b: u64| a.abs_diff(b) < 25;
            let near = |&cell: &WorldCell| same(of(cell, 9), of(cell.offset(32, 0), 9));
            assert!(places.iter().all(near), "no step in it");
            assert!(places.iter().all(|&cell| of(cell, 0) == of(cell, 99)));
            let moved = places
                .iter()
                .filter(|&&cell| !same(of(cell, 9), of(cell, 109)));
            assert!(moved.count() > places.len() / 2);
        }
    }
}
