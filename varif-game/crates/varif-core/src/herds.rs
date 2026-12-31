//! The great herds (Casimir, 30 Dec 2026: massive herds of bison in the
//! valley, and herds roaming the wilderness): hundreds of grazers together,
//! far more than the bubble's creatures ([`crate::roam`]) could be.
//!
//! - **Where they are.** The land is cut into squares of [`HERD_SQUARE`]
//!   cells. Each may hold one herd a season, of a kind and size its biome's
//!   encounter table names ([`crate::encounter::HerdEntry`]), on level land
//!   above the sea and clear of the towns.
//! - **How they move.** A herd grazes its way from one point near its middle
//!   to the next, [`LEG_MINUTES`] at a time. Where it is depends on the clock
//!   alone, so nothing is kept: the same moment always finds it in the same
//!   place, whoever asks and however they came there.
//! - **Livestock.** Flocks of sheep and goats and a few oxen graze outside the
//!   towns the same way. They are owned, and never hunted.
//!
//! Nothing here changes the [`crate::World`] or is saved. The party can hunt
//! from a wild herd ([`crate::Bubble::hunt_herd`]); drawing them, and having
//! them run from the party, is the view's.
//!
//! Every draw is from the seed, the season and the square, in whole numbers.
//! PLACEHOLDER: every number.

use crate::bubble::WorldGen;
use crate::chunk::{ground_height_coarse, SUB_STEPS};
use crate::encounter::encounter_tables;
use crate::mob::MobId;
use crate::ranges::{plenty, share};
use crate::rng::{derive, roll_chance, roll_range};
use crate::space::WorldCell;

/// The domain of every draw about the herds.
pub const DOMAIN_HERDS: u64 = 0x4845_5244_5F5F_5F01;

/// Draw fields under [`DOMAIN_HERDS`]. Never renumber.
const HERD_KIND: u64 = 1;
const HERD_SIZE: u64 = 2;
const HERD_ANCHOR: u64 = 3;
const HERD_WAY: u64 = 4;
const HERD_KEEP: u64 = 5;
const HERD_JITTER: u64 = 6;
const HERD_PATCH: u64 = 7;
const HERD_SHAPE: u64 = 8;
const FLOCK_KIND: u64 = 9;
const FLOCK_SIZE: u64 = 10;
const FLOCK_ANCHOR: u64 = 11;

/// The side of the square of land that may hold one herd, in cells: 1,024 m.
pub const HERD_SQUARE: i32 = 512;

/// The most animals a table may ask for in a herd.
pub const MAX_HERD: u16 = 800;

/// How long a herd takes from one grazing place to the next.
pub const LEG_MINUTES: u64 = 360;

/// How far a grazing place lies from the middle of a herd's range at most, in
/// cells along each axis.
const WAY: i32 = 72;
/// The farthest an animal stands from the middle of its herd, in cells.
const WIDEST: i32 = 110;
/// How many places in a square are tried for the middle of a herd's range.
const ANCHOR_TRIES: u64 = 6;
/// How much the ground may rise across a herd's middle, in metres over
/// [`LEVEL_ACROSS`] cells.
const LEVEL_METRES: i32 = 24;
const LEVEL_ACROSS: i32 = 48;
/// Cells between the places animals of a herd may stand on.
const SPACING: i32 = 3;
/// How many days a herd keeps to a range: a season.
const RANGE_DAYS: u64 = 100;
/// A place is held in eighths of a cell.
pub const EIGHTHS: i32 = 8;

/// The livestock kept outside a town, and how many of each, fewest and most.
const LIVESTOCK: [(&str, (u32, u32)); 3] = [("sheep", (14, 32)), ("goat", (8, 18)), ("ox", (4, 9))];
/// How far a flock's range lies from the edge of its town, in cells.
const PASTURE: (u32, u32) = (22, 70);
/// How far a flock's grazing places lie from its range's middle, in cells.
const PASTURE_WAY: i32 = 6;

/// A great herd as it stands at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Herd {
    /// The same for as long as the herd keeps to its range.
    pub key: u64,
    pub mob: MobId,
    /// About how many animals it has: [`Herd::animals`] has them all.
    pub size: u16,
    /// Its middle, in eighths of a cell.
    pub middle: (i64, i64),
}

/// The point `minute` finds a herd at, in eighths of a cell, that grazes
/// within `reach` cells of `anchor`.
fn on_its_way(key: u64, anchor: WorldCell, reach: i32, minute: u64) -> (i64, i64) {
    let place = |leg: u64| {
        let at = derive(key, DOMAIN_HERDS, &[HERD_WAY, leg]);
        let off = |bits: u64| (bits % (2 * reach as u64 + 1)) as i64 - i64::from(reach);
        (off(at & 0xffff_ffff), off(at >> 32))
    };
    let (leg, into) = (minute / LEG_MINUTES, (minute % LEG_MINUTES) as i64);
    let (from, to) = (place(leg), place(leg + 1));
    let between = |anchor: i32, from: i64, to: i64| {
        let eighths = i64::from(EIGHTHS);
        (i64::from(anchor) + from) * eighths + (to - from) * eighths * into / LEG_MINUTES as i64
    };
    (
        between(anchor.x, from.0, to.0),
        between(anchor.y, from.1, to.1),
    )
}

/// Whether a herd may range round `cell`: dry, fairly level land, clear of
/// every town.
fn is_open(gen: &WorldGen, cell: WorldCell) -> bool {
    let metres = |cell| {
        ground_height_coarse(gen.seed, &gen.maps, cell, 3) * crate::maps::STEP_METRES as i32
            / SUB_STEPS
    };
    let here = metres(cell);
    let level = [(1, 0), (0, 1), (-1, 0), (0, -1)].iter().all(|(dx, dy)| {
        let there = metres(cell.offset(dx * LEVEL_ACROSS, dy * LEVEL_ACROSS));
        there > 0 && (there - here).abs() <= LEVEL_METRES
    });
    let clear = |stamp: &crate::Stamp| stamp.distance(cell) > WAY + WIDEST;
    here > 0 && level && gen.stamps.stamps.iter().all(clear)
}

/// The wild herd of the square `(x, y)` at `minute`, if it holds one.
fn herd_of(gen: &WorldGen, minute: u64, (x, y): (i32, i32)) -> Option<Herd> {
    let season = minute / (RANGE_DAYS * 24 * 60);
    let square = [i64::from(x) as u64, i64::from(y) as u64];
    let draw = |field: u64, n: u64| {
        let fields = [field, season, square[0], square[1], n];
        derive(gen.seed, DOMAIN_HERDS, &fields)
    };
    let roll = draw(HERD_KIND, 0) % 1_000_000;
    let day = minute / (24 * 60);
    (0..ANCHOR_TRIES).find_map(|n| {
        let at = draw(HERD_ANCHOR, n);
        let side = HERD_SQUARE as u64;
        let anchor = WorldCell::new(
            x * HERD_SQUARE + (at % side) as i32,
            y * HERD_SQUARE + ((at >> 32) % side) as i32,
        );
        let table = encounter_tables().get(gen.maps.biome_at(anchor)?)?;
        // One country has many and the next none ([`crate::ranges`]).
        let plenty = plenty(gen.seed, day, anchor);
        let mut left = roll;
        let kind = table.herds.iter().find(|kind| {
            let chance = u64::from(kind.chance) * plenty * share(gen.seed, day, &kind.mob, anchor);
            let is_it = left < chance;
            left = left.saturating_sub(chance);
            is_it
        })?;
        if !is_open(gen, anchor) {
            return None;
        }
        let (fewest, most) = kind.size;
        let size = roll_range(draw(HERD_SIZE, 0), fewest.into(), most.into()) as u16;
        let key = draw(HERD_WAY, 0);
        Some(Herd {
            key,
            mob: kind.mob.clone(),
            size,
            middle: on_its_way(key, anchor, WAY, minute),
        })
    })
}

/// The livestock of town `n` of `gen` at `minute`.
fn flocks_of(gen: &WorldGen, minute: u64, n: usize) -> impl Iterator<Item = Herd> + '_ {
    let stamp = &gen.stamps.stamps[n];
    (0..LIVESTOCK.len() as u64).filter_map(move |flock| {
        let draw =
            |field: u64, i: u64| derive(gen.seed, DOMAIN_HERDS, &[field, n as u64, flock, i]);
        // Two towns in three keep each kind.
        if !roll_chance(draw(FLOCK_KIND, 0), 67) {
            return None;
        }
        let (kind, (fewest, most)) = LIVESTOCK[flock as usize];
        let anchor = (0..4 * ANCHOR_TRIES).find_map(|i| {
            let at = draw(FLOCK_ANCHOR, i);
            let off = roll_range(at >> 32, PASTURE.0, PASTURE.1) as i32;
            let along = |side: i32, bits: u64| (bits % side.max(1) as u64) as i32;
            let (w, d) = (stamp.width, stamp.depth);
            let (x, y) = match at % 4 {
                0 => (along(w, at >> 8), -off),
                1 => (along(w, at >> 8), d + off),
                2 => (-off, along(d, at >> 8)),
                _ => (w + off, along(d, at >> 8)),
            };
            let cell = stamp.origin.offset(x, y);
            let metres = |cell| ground_height_coarse(gen.seed, &gen.maps, cell, 2) / SUB_STEPS;
            let clear = |other: &crate::Stamp| other.distance(cell) >= PASTURE.0 as i32;
            let level = (metres(cell) - metres(cell.offset(12, 12))).abs() < 8;
            (metres(cell) > 0 && level && gen.stamps.stamps.iter().all(clear)).then_some(cell)
        })?;
        let key = draw(HERD_WAY, 0);
        Some(Herd {
            key,
            mob: MobId::new(kind),
            size: roll_range(draw(FLOCK_SIZE, 0), fewest, most) as u16,
            middle: on_its_way(key, anchor, PASTURE_WAY, minute),
        })
    })
}

/// Every herd and flock that may have an animal within `reach` cells of
/// `cell` at the game's `minute` ([`crate::World::absolute_minute`]).
pub fn herds_near(gen: &WorldGen, minute: u64, cell: WorldCell, reach: i32) -> Vec<Herd> {
    let reach = reach + WIDEST;
    let square = |at: i32| at.div_euclid(HERD_SQUARE);
    // A herd grazes past the edge of its square by as much as its way.
    let wide = reach + WAY;
    let wild = (square(cell.y - wide)..=square(cell.y + wide))
        .flat_map(|y| (square(cell.x - wide)..=square(cell.x + wide)).map(move |x| (x, y)));
    let towns = (0..gen.stamps.stamps.len())
        .filter(|&n| gen.stamps.stamps[n].distance(cell) <= reach + PASTURE.1 as i32);
    let near = |herd: &Herd| {
        let (x, y) = herd.middle_cell_offset(cell);
        x.pow(2) + y.pow(2) <= i64::from(reach).pow(2)
    };
    wild.filter_map(|square| herd_of(gen, minute, square))
        .chain(towns.flat_map(|n| flocks_of(gen, minute, n)))
        .filter(near)
        .collect()
}

impl Herd {
    /// How far its middle is from `cell`, in cells.
    fn middle_cell_offset(&self, cell: WorldCell) -> (i64, i64) {
        let whole = |at: i64| at.div_euclid(i64::from(EIGHTHS));
        (
            whole(self.middle.0) - i64::from(cell.x),
            whole(self.middle.1) - i64::from(cell.y),
        )
    }

    /// Where each of its animals stands from its middle, in eighths of a
    /// cell: in clumps with trodden ground between them, over a long patch of
    /// land. The same for as long as the herd keeps its key.
    pub fn animals(&self) -> Vec<(i32, i32)> {
        let draw = |field: u64, x: i32, y: i32| {
            let place = [field, i64::from(x) as u64, i64::from(y) as u64];
            derive(self.key, DOMAIN_HERDS, &place)
        };
        // About half the places on the lattice are kept, so the patch holds
        // twice as many as there are animals. An ellipse a quarter longer one
        // way than the round one and a quarter narrower the other, along an
        // axis or a diagonal.
        let places = i64::from(self.size) * 2;
        let long = draw(HERD_SHAPE, 0, 0) % 4;
        let within = |x: i64, y: i64| {
            let (a, b) = match long {
                0 => (x, y),
                1 => (y, x),
                2 => (x + y, x - y),
                _ => (x - y, x + y),
            };
            // The diagonals' sums are longer by the root of two.
            let scale = if long < 2 { 1 } else { 2 };
            // π(a² · 16/25 + b² · 25/16) ≤ places, in whole numbers.
            314 * (a * a * 256 + b * b * 625) <= places * scale * 400 * 100
        };
        let side = (1..=WIDEST / SPACING)
            .find(|&n| i64::from(n * n) * 2 >= places)
            .unwrap_or(WIDEST / SPACING);
        let mut animals = Vec::with_capacity(self.size.into());
        for y in -side..=side {
            for x in -side..=side {
                if !within(x.into(), y.into()) {
                    continue;
                }
                let clump = draw(HERD_PATCH, x.div_euclid(4), y.div_euclid(4)) % 100;
                let share = if clump < 30 { 18 } else { 62 };
                if !roll_chance(draw(HERD_KEEP, x, y), share) {
                    continue;
                }
                let jitter = draw(HERD_JITTER, x, y);
                let most = (SPACING * EIGHTHS * 2 / 3) as u64;
                let off = |bits: u64| (bits % (most + 1)) as i32 - most as i32 / 2;
                animals.push((
                    x * SPACING * EIGHTHS + off(jitter & 0xffff_ffff),
                    y * SPACING * EIGHTHS + off(jitter >> 32),
                ));
            }
        }
        animals
    }

    /// The cell an animal at `place` from the middle stands on.
    pub fn cell_of(&self, place: (i32, i32)) -> WorldCell {
        let whole =
            |middle: i64, off: i32| (middle + i64::from(off)).div_euclid(i64::from(EIGHTHS)) as i32;
        WorldCell::new(whole(self.middle.0, place.0), whole(self.middle.1, place.1))
    }
}
