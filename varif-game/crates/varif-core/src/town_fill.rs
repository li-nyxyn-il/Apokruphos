//! Town fill from a town kit (C2 step 33; Casimir, 7 Dec 2026).
//!
//! Towns are true scale, a few hundred cells across, and only their sites,
//! walls, gates, stairs and landmarks are painted by hand. The rest of a
//! town is marked as lots, `+` in the walkable layer, and fills from the
//! town kit: streets that join every site to a gate, and house blocks. The
//! painted cells (open ground, `#` blocked, buildings, ramps, heights, sites)
//! stay as they are.
//!
//! **Seeded and deterministic.** A town's fill comes from a seed made from
//! its place key alone ([`town_seed`]), not the game seed, so a town has
//! the same streets in every game and on every machine, and a new layout
//! comes only from repainting it.
//!
//! **How.**
//!
//! 1. A site standing on a lot becomes street.
//! 2. A street grid: streets [`STREET_WIDTH`] cells wide every 10 to 14
//!    cells each way (seeded spacing and offset), on lot cells only.
//! 3. Every site, then every piece of street a gate cannot yet reach, is
//!    joined to the streets the gates reach by the walk that crosses the
//!    fewest lot cells, and those lot cells become street. Walks keep to the
//!    town's height rule ([`TownGrid::connects`]): lots count as open, and
//!    painted blocked cells are never crossed.
//! 4. The lots left are houses: blocked cells, cut into house lots about
//!    [`HOUSE_LOT`] cells square for the view to draw.

use crate::chunk::fnv1a;
use crate::rng::derive;
use crate::town::TownGrid;
use std::collections::{BTreeSet, VecDeque};

/// The walkable layer's mark for a lot: a cell the town kit fills.
pub const LOT: char = '+';

/// The width of a grid street, in cells. ASSUMPTION: 2 cells, about 4 m.
pub const STREET_WIDTH: i32 = 2;

/// The fewest and most cells from one grid street to the next.
/// ASSUMPTION: 10 to 14 cells (about 20 to 28 m), so a block is 8 to 12
/// cells of houses across.
pub const STREET_SPACING: (i32, i32) = (10, 14);

/// The side of a house lot, in cells. ASSUMPTION: 4 cells, about 8 m.
pub const HOUSE_LOT: u32 = 4;

/// The domain of the town kit's draws, apart from the ground's and the
/// scatter's.
const DOMAIN_TOWN_FILL: u64 = 0x544F_574E_4649_4C01;

/// What the town kit made of one cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FillCell {
    /// Painted by hand: open, blocked or a site. Left as it was.
    Painted,
    /// A lot that became street.
    Street,
    /// A lot that became a house, with its house lot's number, from 1.
    House(u32),
}

/// A town grid with its lots filled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TownFill {
    /// The grid with every lot made open (street) or blocked (house).
    pub grid: TownGrid,
    /// What each cell became, row by row.
    pub cells: Vec<FillCell>,
}

impl TownFill {
    /// What the kit made of cell `(x, y)`.
    pub fn cell(&self, x: u32, y: u32) -> FillCell {
        self.cells[(y * self.grid.width() + x) as usize]
    }

    /// How many house lots the kit made.
    pub fn house_lots(&self) -> u32 {
        self.cells
            .iter()
            .filter_map(|c| match c {
                FillCell::House(n) => Some(*n),
                _ => None,
            })
            .max()
            .unwrap_or(0)
    }
}

/// The seed of a town's fill: from its place key alone.
pub fn town_seed(place: &str) -> u64 {
    fnv1a(place.as_bytes())
}

/// True when a grid has lots for the town kit to fill.
pub fn has_lots(grid: &TownGrid) -> bool {
    grid.walkable.iter().any(|row| row.contains(LOT))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Work {
    Open,
    Blocked,
    Lot,
    Street,
}

/// Fills a grid's lots, with `gates` the cells of its place's gates. A grid
/// with no lots comes back as it was. The grid's layers must already be one
/// rectangle (see the loader's town check).
pub fn fill_town(grid: &TownGrid, gates: &[(u32, u32)]) -> TownFill {
    let mut plan = Plan::new(grid);
    if !plan.work.contains(&Work::Lot) {
        return TownFill {
            grid: grid.clone(),
            cells: vec![FillCell::Painted; plan.w * plan.d],
        };
    }
    let lots: Vec<bool> = plan.work.iter().map(|&k| k == Work::Lot).collect();
    plan.streets_on_sites();
    plan.lay_street_grid();
    plan.join_to_gates(gates);
    let house_lot = plan.house_lots();
    plan.finish(&lots, &house_lot)
}

/// A town grid being filled: what each cell is so far, row by row.
struct Plan<'a> {
    grid: &'a TownGrid,
    w: usize,
    d: usize,
    work: Vec<Work>,
}

impl<'a> Plan<'a> {
    fn new(grid: &'a TownGrid) -> Self {
        let (w, d) = (grid.width() as usize, grid.depth() as usize);
        let mut work = Vec::with_capacity(w * d);
        for row in &grid.walkable {
            for c in row.chars() {
                work.push(match c {
                    '.' | ',' | ';' => Work::Open,
                    LOT => Work::Lot,
                    _ => Work::Blocked,
                });
            }
        }
        Plan { grid, w, d, work }
    }

    fn at(&self, x: usize, y: usize) -> usize {
        y * self.w + x
    }

    /// The four cells beside `(x, y)` on the grid.
    fn neighbours(&self, (x, y): (usize, usize)) -> impl Iterator<Item = (usize, usize)> {
        let (w, d) = (self.w, self.d);
        [
            x.checked_sub(1).map(|nx| (nx, y)),
            (x + 1 < w).then_some((x + 1, y)),
            y.checked_sub(1).map(|ny| (x, ny)),
            (y + 1 < d).then_some((x, y + 1)),
        ]
        .into_iter()
        .flatten()
    }

    /// Whether one can step from `a` to `b`: neither blocked, and no more
    /// than a step of height between them unless either is a ramp.
    fn joins(&self, a: (usize, usize), b: (usize, usize)) -> bool {
        let open = |c: (usize, usize)| self.work[self.at(c.0, c.1)] != Work::Blocked;
        if !open(a) || !open(b) {
            return false;
        }
        let grid = self.grid;
        let (Some(ha), Some(hb)) = (
            grid.height_at(a.0 as u32, a.1 as u32),
            grid.height_at(b.0 as u32, b.1 as u32),
        ) else {
            return false;
        };
        ha.abs_diff(hb) <= 1
            || grid.ramp(a.0 as u32, a.1 as u32)
            || grid.ramp(b.0 as u32, b.1 as u32)
    }

    fn walkable(&self, i: usize) -> bool {
        matches!(self.work[i], Work::Open | Work::Street)
    }

    /// Grows `reached` from `starts` over open and street cells.
    fn spread(&self, reached: &mut [bool], starts: &[(usize, usize)]) {
        let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
        for &s in starts {
            let si = self.at(s.0, s.1);
            if self.walkable(si) && !reached[si] {
                reached[si] = true;
                queue.push_back(s);
            }
        }
        while let Some(c) = queue.pop_front() {
            for n in self.neighbours(c) {
                let ni = self.at(n.0, n.1);
                if !reached[ni] && self.walkable(ni) && self.joins(c, n) {
                    reached[ni] = true;
                    queue.push_back(n);
                }
            }
        }
    }

    /// Step 1: sites on lots are street.
    fn streets_on_sites(&mut self) {
        for &(x, y) in self.grid.sites.values() {
            let i = self.at(x as usize, y as usize);
            if self.work[i] == Work::Lot {
                self.work[i] = Work::Street;
            }
        }
    }

    /// Step 2: the street grid, spaced and offset by the town's seed.
    fn lay_street_grid(&mut self) {
        let seed = town_seed(&self.grid.place);
        let draw = |what: u64| derive(seed, DOMAIN_TOWN_FILL, &[what]);
        let (lo, hi) = STREET_SPACING;
        let span = (hi - lo + 1) as u64;
        let sx = lo + (draw(0) % span) as i32;
        let sy = lo + (draw(1) % span) as i32;
        let ox = (draw(2) % sx as u64) as i32;
        let oy = (draw(3) % sy as u64) as i32;
        for y in 0..self.d {
            for x in 0..self.w {
                let on_x = (x as i32 + ox).rem_euclid(sx) < STREET_WIDTH;
                let on_y = (y as i32 + oy).rem_euclid(sy) < STREET_WIDTH;
                let i = self.at(x, y);
                if self.work[i] == Work::Lot && (on_x || on_y) {
                    self.work[i] = Work::Street;
                }
            }
        }
    }

    /// Step 3: joins every site, then every piece of street, to the gates, by
    /// turning the fewest lot cells into street.
    fn join_to_gates(&mut self, gates: &[(u32, u32)]) {
        let mut reached = vec![false; self.w * self.d];
        let gate_cells: Vec<(usize, usize)> = gates
            .iter()
            .map(|&(x, y)| (x as usize, y as usize))
            .collect();
        self.spread(&mut reached, &gate_cells);

        // Sites in key order; the grid's sites map is ordered.
        let mut targets: Vec<(usize, usize)> = self
            .grid
            .sites
            .values()
            .map(|&(x, y)| (x as usize, y as usize))
            .collect();
        let street_cells: Vec<(usize, usize)> = (0..self.d)
            .flat_map(|y| (0..self.w).map(move |x| (x, y)))
            .filter(|&(x, y)| self.work[self.at(x, y)] == Work::Street)
            .collect();
        targets.extend(street_cells);
        // Cells a failed search has already shown cannot reach the gates.
        let mut hopeless = vec![false; self.w * self.d];
        for target in targets {
            let ti = self.at(target.0, target.1);
            if reached[ti] || hopeless[ti] || !self.walkable(ti) {
                continue;
            }
            let Some(path) = self.path_to_reached(target, &reached, &mut hopeless) else {
                continue;
            };
            for &p in &path[1..] {
                let pi = self.at(p.0, p.1);
                if self.work[pi] == Work::Lot {
                    self.work[pi] = Work::Street;
                }
            }
            self.spread(&mut reached, &path);
        }
    }

    /// The cheapest way from `target` to a reached cell, from that cell
    /// back to `target`: a 0-1 breadth-first search where open and street
    /// cells cost nothing and lot cells one. With no way, every cell the
    /// search saw is marked `hopeless`.
    fn path_to_reached(
        &self,
        target: (usize, usize),
        reached: &[bool],
        hopeless: &mut [bool],
    ) -> Option<Vec<(usize, usize)>> {
        let cells = self.w * self.d;
        let mut cost = vec![u32::MAX; cells];
        let mut came: Vec<Option<(usize, usize)>> = vec![None; cells];
        let mut deque = VecDeque::from([target]);
        cost[self.at(target.0, target.1)] = 0;
        let mut found = None;
        let mut done = vec![false; cells];
        while let Some(c) = deque.pop_front() {
            let ci = self.at(c.0, c.1);
            if done[ci] {
                continue;
            }
            done[ci] = true;
            if reached[ci] {
                found = Some(c);
                break;
            }
            for n in self.neighbours(c) {
                if !self.joins(c, n) {
                    continue;
                }
                let ni = self.at(n.0, n.1);
                let step = u32::from(self.work[ni] == Work::Lot);
                if cost[ci] + step < cost[ni] {
                    cost[ni] = cost[ci] + step;
                    came[ni] = Some(c);
                    if step == 0 {
                        deque.push_front(n);
                    } else {
                        deque.push_back(n);
                    }
                }
            }
        }
        let Some(end) = found else {
            for (i, seen) in done.iter().enumerate() {
                if *seen {
                    hopeless[i] = true;
                }
            }
            return None;
        };
        let mut path = vec![end];
        let mut c = end;
        while let Some(p) = came[self.at(c.0, c.1)] {
            path.push(p);
            c = p;
        }
        Some(path)
    }

    /// Step 4: houses, cut into lots. Each cell's house lot number, counted from
    /// 1 in reading order of blocks; 0 for a cell that is no house.
    fn house_lots(&self) -> Vec<u32> {
        let (w, d) = (self.w, self.d);
        let mut house_lot = vec![0u32; w * d];
        let mut next_lot = 0u32;
        let mut block = vec![usize::MAX; w * d];
        let mut blocks = 0usize;
        let mut lot_ids: std::collections::BTreeMap<(usize, u32, u32), u32> = Default::default();
        for y in 0..d {
            for x in 0..w {
                let i = self.at(x, y);
                if self.work[i] != Work::Lot || block[i] != usize::MAX {
                    continue;
                }
                // A new house block: every lot cell joined to this one.
                let mut queue = VecDeque::from([(x, y)]);
                block[i] = blocks;
                let mut members = BTreeSet::new();
                while let Some(c) = queue.pop_front() {
                    members.insert((c.1, c.0));
                    for n in self.neighbours(c) {
                        let ni = self.at(n.0, n.1);
                        if self.work[ni] == Work::Lot && block[ni] == usize::MAX {
                            block[ni] = blocks;
                            queue.push_back(n);
                        }
                    }
                }
                for &(cy, cx) in &members {
                    let key = (blocks, cx as u32 / HOUSE_LOT, cy as u32 / HOUSE_LOT);
                    let id = *lot_ids.entry(key).or_insert_with(|| {
                        next_lot += 1;
                        next_lot
                    });
                    house_lot[self.at(cx, cy)] = id;
                }
                blocks += 1;
            }
        }
        house_lot
    }

    /// The filled grid: what were lots become street (`.`) or house (`#`).
    fn finish(self, lots: &[bool], house_lot: &[u32]) -> TownFill {
        let grid = self.grid;
        let mut cells = vec![FillCell::Painted; self.w * self.d];
        let mut filled = grid.clone();
        filled.walkable = (0..self.d)
            .map(|y| {
                (0..self.w)
                    .map(|x| {
                        let i = self.at(x, y);
                        match (lots[i], self.work[i]) {
                            (false, _) => grid.walkable[y].as_bytes()[x] as char,
                            (true, Work::Street) => {
                                cells[i] = FillCell::Street;
                                '.'
                            }
                            (true, _) => {
                                cells[i] = FillCell::House(house_lot[i]);
                                '#'
                            }
                        }
                    })
                    .collect()
            })
            .collect();
        TownFill {
            grid: filled,
            cells,
        }
    }
}
