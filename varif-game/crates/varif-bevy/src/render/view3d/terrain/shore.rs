//! Where the water is from a piece of ground, and which biomes meet there:
//! what [`super::paint`] picks the grounds by.

use std::collections::{BTreeMap, BTreeSet};

use varif_core::{biome_of, WaterKind, WorldCell, WorldMaps, CHUNK_SIZE};

use super::{Neighbourhood, CELL_METRES, SIDE, STEP_HEIGHT};
use crate::wading::{bundled_transitions, open_water, wander};

/// The water nearest a corner of the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shore {
    pub kind: WaterKind,
    /// How far it is, and how far below the corner, in metres.
    pub out: f32,
    pub up: f32,
}

/// For each point of a grid `side` points a side, its distance from the
/// nearest of the `seeds` (row by row, one for each point) and which one that
/// is: in the grid's own steps, and right to within a few hundredths.
pub(crate) fn nearest(side: usize, seeds: &[bool]) -> Vec<Option<(f32, usize)>> {
    let mut near: Vec<Option<usize>> = seeds
        .iter()
        .enumerate()
        .map(|(i, &seed)| seed.then_some(i))
        .collect();
    let off = |i: usize, seed: usize| {
        let gap = |a: usize, b: usize| (a as i64 - b as i64).pow(2);
        gap(i % side, seed % side) + gap(i / side, seed / side)
    };
    // Passed from point to point: down and across, then up and back.
    let take = |near: &mut Vec<Option<usize>>, i: usize, from: usize| {
        if let Some(seed) = near[from] {
            if near[i].is_none_or(|was| off(i, seed) < off(i, was)) {
                near[i] = Some(seed);
            }
        }
    };
    for down in [true, false] {
        for row in 0..side {
            let y = if down { row } else { side - 1 - row };
            if row > 0 {
                let back = if down { y - 1 } else { y + 1 };
                for x in 0..side {
                    for from in x.saturating_sub(1)..=(x + 1).min(side - 1) {
                        take(&mut near, y * side + x, back * side + from);
                    }
                }
            }
            for x in 1..side {
                take(&mut near, y * side + x, y * side + x - 1);
            }
            for x in (0..side - 1).rev() {
                take(&mut near, y * side + x, y * side + x + 1);
            }
        }
    }
    near.iter()
        .enumerate()
        .map(|(i, seed)| seed.map(|seed| ((off(i, seed) as f32).sqrt(), seed)))
        .collect()
}

/// What lies round a chunk that its own cells do not tell.
#[derive(Clone, Debug, Default)]
pub struct Setting {
    /// The water nearest each corner of the chunk, row by row: how far, in
    /// metres, its level in steps, and its kind. Empty where there is none.
    shores: Vec<Option<(f32, f32, WaterKind)>>,
    /// The kind of each cell of water of the chunk, and of the row east and
    /// south of it.
    kinds: BTreeMap<(i32, i32), WaterKind>,
    /// Which biomes there are round it.
    borders: Borders,
}

/// Cells along a side of the blocks a kind of water is asked for in.
const KIND_BLOCK: i32 = 4;

impl Setting {
    /// The setting of the middle chunk of `n`.
    pub fn of(n: &Neighbourhood, seed: u64, maps: &WorldMaps) -> Setting {
        let origin = n.centre().coord.origin();
        let borders = Borders::over(origin, CHUNK_SIZE, seed, maps);
        // The cells of water, and the corners that touch one.
        const WIDE: usize = 3 * CHUNK_SIZE as usize;
        const SIDE_POINTS: usize = WIDE + 1;
        let mut touched: Vec<bool> = vec![false; SIDE_POINTS * SIDE_POINTS];
        let mut cells = vec![None; SIDE_POINTS * SIDE_POINTS];
        let mut any = false;
        for y in 0..WIDE {
            for x in 0..WIDE {
                let cell = (x as i32 - SIDE, y as i32 - SIDE);
                let (_, flags) = n.cell(cell.0, cell.1);
                if !open_water(flags) {
                    continue;
                }
                any = true;
                for corner in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)] {
                    let i = corner.1 * SIDE_POINTS + corner.0;
                    touched[i] = true;
                    cells[i].get_or_insert(cell);
                }
            }
        }
        if !any {
            return Setting {
                borders,
                ..Setting::default()
            };
        }
        let mut blocks = BTreeMap::new();
        let mut kind_of = |(x, y): (i32, i32)| {
            let block = (x.div_euclid(KIND_BLOCK), y.div_euclid(KIND_BLOCK));
            *blocks
                .entry(block)
                .or_insert_with(|| maps.water_kind(origin.offset(x, y)))
        };
        let near = nearest(SIDE_POINTS, &touched);
        let shores = (0..=SIDE)
            .flat_map(|y| (0..=SIDE).map(move |x| (x, y)))
            .map(|(x, y)| {
                let i = (y + SIDE) as usize * SIDE_POINTS + (x + SIDE) as usize;
                let (off, seed) = near[i]?;
                let cell = cells[seed]?;
                let level = f32::from(n.cell(cell.0, cell.1).0);
                Some((off * CELL_METRES, level, kind_of(cell)))
            })
            .collect();
        let kinds = (0..=SIDE)
            .flat_map(|y| (0..=SIDE).map(move |x| (x, y)))
            .filter(|&(x, y)| open_water(n.cell(x, y).1))
            .map(|cell| (cell, kind_of(cell)))
            .collect();
        Setting {
            shores,
            kinds,
            borders,
        }
    }

    /// The water nearest the chunk's corner `(x, y)`, which is `height` steps
    /// high.
    pub(super) fn shore(&self, (x, y): (i32, i32), height: f32) -> Option<Shore> {
        let place = (y * (SIDE + 1) + x) as usize;
        let (out, level, kind) = self.shores.get(place).copied()??;
        let up = ((height - level) * STEP_HEIGHT).max(0.0);
        Some(Shore { kind, out, up })
    }

    /// The kind of water in cell `(x, y)` of the chunk.
    pub(super) fn kind(&self, cell: (i32, i32)) -> WaterKind {
        self.kinds.get(&cell).copied().unwrap_or_default()
    }

    pub(super) fn borders(&self) -> &Borders {
        &self.borders
    }
}

/// Cells between the points the biomes are looked at: 16 m.
pub(crate) const LATTICE: i32 = 8;
/// The furthest two biomes mix over their border, in points: 120 m and more,
/// the widest [`varif_core::Transitions`] may ask for.
const FAR_POINTS: i32 = 8;

/// How much of each biome there is round a point, adding up to 1; one alone
/// away from any border, and none where there is none.
type Shares = Vec<(u8, f32)>;

/// Which biomes there are round each point of a lattice over a square of
/// ground, so that their grounds can run into each other at a border.
#[derive(Clone, Debug, Default)]
pub struct Borders {
    /// The world cell of the first point, and points along a side.
    origin: (i32, i32),
    side: i32,
    points: Vec<Shares>,
}

impl Borders {
    /// The borders over the square of `cells` a side from `origin`, which lies
    /// on the lattice. Nothing where one biome is all there is.
    pub fn over(origin: WorldCell, cells: i32, seed: u64, maps: &WorldMaps) -> Borders {
        let side = cells / LATTICE + 1;
        let wide = side + 2 * FAR_POINTS;
        let biome = |x: i32, y: i32| {
            let at = |v: i32| (v - FAR_POINTS) * LATTICE;
            biome_of(seed, origin.offset(at(x), at(y)), maps).map(|biome| biome as u8)
        };
        // A few points first: most ground is nowhere near a border.
        let few = |v: i32| (v * 3).min(wide - 1);
        let some: BTreeSet<Option<u8>> = (0..=wide / 3)
            .flat_map(|y| (0..=wide / 3).map(move |x| biome(few(x), few(y))))
            .collect();
        if some.len() <= 1 {
            return Borders::default();
        }
        let all: Vec<Option<u8>> = (0..wide)
            .flat_map(|y| (0..wide).map(move |x| biome(x, y)))
            .collect();
        let blends = &bundled_transitions().biome_blends;
        let point = LATTICE as f32 * CELL_METRES;
        let shares = |x: i32, y: i32, half_width: f32| -> Shares {
            let reach = ((half_width / point).ceil() as i32).min(FAR_POINTS);
            let mut sums: BTreeMap<u8, f32> = BTreeMap::new();
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let weight = 1.0 - ((dx * dx + dy * dy) as f32).sqrt() * point / half_width;
                    let there = all[((y + dy) * wide + x + dx) as usize];
                    if let Some(biome) = there.filter(|_| weight > 0.0) {
                        *sums.entry(biome).or_default() += weight;
                    }
                }
            }
            let whole: f32 = sums.values().sum();
            sums.into_iter().map(|(b, sum)| (b, sum / whole)).collect()
        };
        let key = |biome: u8| maps.table.biomes[usize::from(biome)].key.as_str();
        let points = (FAR_POINTS..FAR_POINTS + side)
            .flat_map(|y| (FAR_POINTS..FAR_POINTS + side).map(move |x| (x, y)))
            .map(|(x, y)| {
                // Nothing to add up where the biome is the same all round.
                let here = all[(y * wide + x) as usize];
                let same = [-FAR_POINTS, -FAR_POINTS / 2, 0, FAR_POINTS / 2, FAR_POINTS]
                    .iter()
                    .flat_map(|dy| [-1, 0, 1].map(|dx| (dx * FAR_POINTS, *dy)))
                    .all(|(dx, dy)| all[((y + dy) * wide + x + dx) as usize] == here);
                if let Some(biome) = here.filter(|_| same) {
                    return vec![(biome, 1.0)];
                }
                let mut wide = shares(x, y, blends.half_width_m);
                wide.sort_by(|a, b| b.1.total_cmp(&a.1));
                match wide[..] {
                    [(a, _), (b, _), ..] => {
                        let half_width = blends.half_width(key(a), key(b));
                        match half_width == blends.half_width_m {
                            true => wide,
                            false => shares(x, y, half_width),
                        }
                    }
                    _ => wide,
                }
            })
            .collect();
        Borders {
            origin: (origin.x, origin.y),
            side,
            points,
        }
    }

    /// How much there is at a world corner of each of the two biomes that a
    /// piece of ground round `corners` is mostly of: the two, and the second's
    /// part of both at each corner. `None` away from any border.
    pub(crate) fn mix<const N: usize>(
        &self,
        corners: [(i32, i32); N],
    ) -> Option<([usize; 2], [f32; N])> {
        if self.points.is_empty() {
            return None;
        }
        let shares = corners.map(|corner| self.shares(corner));
        let mut sums: BTreeMap<u8, f32> = BTreeMap::new();
        for &(biome, share) in shares.iter().flatten() {
            *sums.entry(biome).or_default() += share;
        }
        let mut most: Vec<(u8, f32)> = sums.into_iter().collect();
        most.sort_by(|a, b| b.1.total_cmp(&a.1));
        let [(a, _), (b, _), ..] = most[..] else {
            return most.first().map(|one| ([usize::from(one.0); 2], [0.0; N]));
        };
        // In one order whichever there is more of, so that the pattern runs on
        // from one triangle to the next.
        let (a, b) = (a.min(b), a.max(b));
        let lattice = (bundled_transitions().biome_blends.wander_m / 2.0 / CELL_METRES) as i32;
        let mut i = 0;
        let parts = shares.map(|shares| {
            let of = |biome: u8| -> f32 {
                let held = shares.iter().filter(|share| share.0 == biome);
                held.map(|share| share.1).sum()
            };
            let (x, y) = corners[i];
            i += 1;
            let part = of(b) / (of(a) + of(b)).max(1e-6);
            let stray = wander(x, y, lattice.max(1), 0xb0de) * 2.0 - 1.0;
            (part + stray * 1.6 * part * (1.0 - part)).clamp(0.0, 1.0)
        });
        Some(([usize::from(a), usize::from(b)], parts))
    }

    fn shares(&self, (x, y): (i32, i32)) -> Shares {
        let along = |v: i32, origin: i32| {
            let at = ((v - origin) as f32 / LATTICE as f32).clamp(0.0, (self.side - 1) as f32);
            let low = (at as i32).min(self.side - 2);
            (low, at - low as f32)
        };
        let ((px, tx), (py, ty)) = (along(x, self.origin.0), along(y, self.origin.1));
        let mut sums: BTreeMap<u8, f32> = BTreeMap::new();
        for (dx, dy, weight) in [
            (0, 0, (1.0 - tx) * (1.0 - ty)),
            (1, 0, tx * (1.0 - ty)),
            (0, 1, (1.0 - tx) * ty),
            (1, 1, tx * ty),
        ] {
            for &(biome, share) in &self.points[((py + dy) * self.side + px + dx) as usize] {
                *sums.entry(biome).or_default() += share * weight;
            }
        }
        sums.into_iter().filter(|share| share.1 > 0.0).collect()
    }
}
