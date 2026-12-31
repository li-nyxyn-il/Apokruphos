//! Roads by hand: the most walkable way over the real ground between two
//! nodes of a road, for the world editor's Roads tool.
//!
//! The way is found on the world's own cells, from far to near. First over a
//! coarse lattice that spans both nodes with room to go round, then over
//! lattices four times finer each time, each keeping near the way the last one
//! found, down to single cells. So a stretch of eighty leagues and one of
//! eighty paces are both found on the ground a person walks.
//!
//! A step costs its length, more over rough ground, plus what it climbs and
//! drops, plus the square of its grade: a road goes round a hill, or zigzags
//! up it, sooner than straight over. Ledges, water and other people's towns
//! cost far more, but none of them is closed, so there is always a way: what
//! it has to cross is counted in [`OnTheWay`] for the author to judge.
//! Everything is whole numbers, so the same nodes give the same road on every
//! machine.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::chunk::{ground_height, hard_to_cut, is_water, EASY_CUT};
use crate::data::RoadData;
use crate::maps::WorldMaps;
use crate::offroad::biome_terrain;
use crate::road_shape::{shape_points, simplify, SIMPLIFY_TOLERANCE};
use crate::space::WorldCell;
use crate::stamp::Stamps;
use crate::town::WALK_CELLS_PER_MINUTE;
use crate::units::{Distance, Terrain};

/// Lengths are counted in sixteenths of a cell.
const CELL: i64 = 16;
/// What a sixteenth of a cell costs over open ground, over rough ground
/// (`TravelMode::OnFoot`'s paces, 2/3 against 1/2), and on water.
/// ASSUMPTION: a road goes 16 cells round sooner than bridge one more cell.
const OPEN: i64 = 12;
const ROUGH: i64 = 16;
const WET: i64 = 16 * OPEN;
/// ASSUMPTION: a road keeps out of other towns, and off the graded ground
/// round them, unless there is hardly another way.
const TOWN: i64 = 400 * OPEN;
const BY_TOWN: i64 = 4 * OPEN;
/// What a sixteenth of a metre of climb or drop costs. ASSUMPTION: a metre
/// climbed is worth walking four cells (8 m), after Naismith's rule.
const CLIMB: i64 = 48;
/// The grade's cost: at 1 in 8 a step costs twice what it does on the flat,
/// and it grows with the square. ASSUMPTION.
const GRADE: i64 = 192;
/// A ledge, for each step past the one a person can take: the road needs
/// stairs there. ASSUMPTION: worth twenty cells.
const LEDGE: i64 = 20 * CELL * OPEN;
/// A single step up or down, which a person takes in their stride.
const STEP: i64 = CELL * OPEN / 2;

/// The coarsest lattice's nodes across the straight line between two nodes.
const COARSE: i64 = 40;
/// How far the way may wander past the two nodes on the coarsest lattice.
const ROOM: i32 = 24;
/// Each lattice is this many times finer than the last.
const FINER: i32 = 4;
/// How far the finer way may stray from the coarser one, in coarse nodes.
const STRAY: i32 = 3;
/// How many coarse steps are refined at once. Half of what is found is kept,
/// and the rest found again with the ground past it in sight.
const REACH: usize = 24;
/// How many cells the last smoothing looks ahead for a straight way.
const LOOK: usize = 48;
/// How many cells a river runs straight at most. ASSUMPTION: about 50 m, a
/// little more than a river is wide.
const RIVER_LOOK: usize = 24;
/// A straight piece may cost this many hundredths of the way it replaces:
/// a road that turned for every bump would have twice the points.
const EASE: i64 = 103;

/// The ground a road is laid over.
#[derive(Clone, Copy)]
pub struct RoadGround<'a> {
    pub seed: u64,
    pub maps: &'a WorldMaps,
    pub stamps: &'a Stamps,
}

/// One lattice node's ground.
#[derive(Clone, Copy, Debug)]
struct Spot {
    /// The smooth height, in sixteenths of a metre.
    smooth: i32,
    /// The height as it is stood on, in whole steps, on the finest lattice.
    step: i16,
    /// What a sixteenth of a cell costs here.
    pace: i64,
}

impl RoadGround<'_> {
    fn spot(&self, cell: WorldCell, lod: u32) -> Spot {
        let (maps, stamps) = (self.maps, self.stamps);
        let pace = if stamps.footprint(cell).is_some() {
            TOWN
        } else if is_water(cell, maps) {
            WET
        } else if lod == 0 && stamps.reserved(cell) {
            BY_TOWN
        } else {
            match maps.biome_at(cell).map(biome_terrain) {
                Some(Terrain::Rough) => ROUGH,
                _ => OPEN,
            }
        };
        let step = match lod {
            0 if stamps.reserved(cell) => stamps.height(cell, maps),
            0 => ground_height(self.seed, cell, maps),
            _ => 0,
        };
        Spot {
            smooth: stamps.height_coarse(cell, maps, lod),
            step,
            pace,
        }
    }

    /// Whether a cell is on the map.
    pub(crate) fn holds(&self, cell: WorldCell) -> bool {
        self.maps.height.grid.pixel_of(cell).is_some()
    }
}

/// What a way is found for, over its ground.
#[derive(Clone, Copy)]
struct Errand<'a> {
    ground: &'a RoadGround<'a>,
    /// For a river, how it falls.
    fall: Option<Fall>,
}

/// How a river falls from its source to its mouth.
#[derive(Clone, Copy)]
struct Fall {
    /// The height of its mouth, in sixteenths of a metre.
    mouth: i64,
    /// How much higher ground costs a river twice as much to cross, in
    /// sixteenths of a metre.
    twice: i64,
}

/// What a sixteenth of a metre costs a river to climb, in sixteenths of a
/// cell: it goes sixty cells round sooner than cut a metre deeper.
const UPHILL: i64 = 60;
/// A river's [`Fall::twice`] is at least this many metres, and more where it
/// falls so far that the numbers would grow too big. ASSUMPTION: 64 m, so
/// that it keeps to the floor of any valley worth the name.
const TWICE: i64 = 64;
const MOST_TWICES: i64 = 30;

impl Fall {
    fn between(source: i32, mouth: i32) -> Fall {
        let far = i64::from(source - mouth).max(0);
        Fall {
            mouth: i64::from(mouth),
            twice: (far / MOST_TWICES).max(TWICE * CELL),
        }
    }

    /// What a sixteenth of a cell costs at this height. Every step down makes
    /// the rest cheaper, so a river makes for the valley floor and stays on
    /// it, and does not run along a hillside.
    fn pace(&self, smooth: i32) -> i64 {
        let above = (i64::from(smooth) - self.mouth).clamp(0, self.twice * (MOST_TWICES + 2));
        let (times, part) = (above / self.twice, above % self.twice);
        (OPEN << times) + (OPEN << times) * part / self.twice
    }
}

impl Errand<'_> {
    fn spot(&self, cell: WorldCell, lod: u32) -> Spot {
        let spot = self.ground.spot(cell, lod);
        let Some(fall) = self.fall else { return spot };
        let hard = hard_to_cut(cell, 1 << lod);
        let pace = fall.pace(spot.smooth) * hard / EASY_CUT;
        let pace = match spot.pace {
            TOWN => pace * TOWN / OPEN,
            _ => pace,
        };
        Spot { pace, ..spot }
    }

    /// What a step `long` sixteenths of a cell costs from `a` to `b`.
    fn step(&self, a: Spot, b: Spot, long: i64, ledges: bool) -> i64 {
        match self.fall {
            Some(_) => {
                let up = i64::from(b.smooth - a.smooth).max(0);
                (long + up * UPHILL) * (a.pace + b.pace) / 2
            }
            None => step_cost(a, b, long, ledges),
        }
    }

    /// The least a climb or drop between two spots can cost.
    fn least(&self, from: Spot, to: Spot) -> i64 {
        let rise = i64::from(to.smooth - from.smooth);
        match self.fall {
            Some(_) => rise.max(0) * UPHILL * OPEN,
            None => rise.abs() * CLIMB,
        }
    }
}

/// What a step `long` sixteenths of a cell costs a road between two spots.
fn step_cost(a: Spot, b: Spot, long: i64, ledges: bool) -> i64 {
    let rise = i64::from(a.smooth - b.smooth).abs();
    let mut cost = long * (a.pace + b.pace) / 2 + rise * CLIMB + GRADE * rise * rise / long;
    if ledges {
        cost += match i64::from(a.step - b.step).abs() {
            0 => 0,
            1 => STEP,
            high => STEP + LEDGE * (high - 1),
        };
    }
    cost
}

/// The steps a way may take: to each neighbour, and, off the finest lattice,
/// a knight's move, so that it is not held to eight directions.
const MOVES: [(i32, i32, i64); 16] = [
    (1, 0, 16),
    (-1, 0, 16),
    (0, 1, 16),
    (0, -1, 16),
    (1, 1, 23),
    (1, -1, 23),
    (-1, 1, 23),
    (-1, -1, 23),
    (2, 1, 36),
    (2, -1, 36),
    (-2, 1, 36),
    (-2, -1, 36),
    (1, 2, 36),
    (1, -2, 36),
    (-1, 2, 36),
    (-1, -2, 36),
];

/// A box of lattice nodes round part of a way, `size` cells apart.
struct Patch<'a> {
    errand: Errand<'a>,
    /// The lattice node that is node (0, 0) of the box.
    corner: (i32, i32),
    wide: i32,
    tall: i32,
    size: i32,
    lod: u32,
    base: WorldCell,
    /// Whether each node may be stepped on.
    open: Vec<bool>,
    spots: Vec<Option<Spot>>,
}

impl Patch<'_> {
    fn index(&self, node: (i32, i32)) -> Option<usize> {
        let (x, y) = (node.0 - self.corner.0, node.1 - self.corner.1);
        ((0..self.wide).contains(&x) && (0..self.tall).contains(&y))
            .then(|| (y * self.wide + x) as usize)
    }

    fn node(&self, index: usize) -> (i32, i32) {
        let index = index as i32;
        (
            self.corner.0 + index % self.wide,
            self.corner.1 + index / self.wide,
        )
    }

    fn spot(&mut self, index: usize) -> Spot {
        if let Some(spot) = self.spots[index] {
            return spot;
        }
        let (x, y) = self.node(index);
        let cell = self.base.offset(x * self.size, y * self.size);
        let spot = self.errand.spot(cell, self.lod);
        self.spots[index] = Some(spot);
        spot
    }

    /// The cheapest way over the open nodes, both ends included.
    fn way(&mut self, from: (i32, i32), to: (i32, i32)) -> Option<Vec<(i32, i32)>> {
        let (start, goal) = (self.index(from)?, self.index(to)?);
        let end = self.spot(goal);
        let size = i64::from(self.size);
        let errand = self.errand;
        // Never more than the way costs: its length on open ground, and the
        // climb between the two.
        let left = |node: (i32, i32), spot: Spot| {
            let (dx, dy) = (i64::from(node.0 - to.0), i64::from(node.1 - to.1));
            let long = (CELL * CELL * (dx * dx + dy * dy)).isqrt();
            long * size * OPEN + errand.least(spot, end)
        };
        let mut best = vec![i64::MAX; self.open.len()];
        let mut came = vec![usize::MAX; self.open.len()];
        let mut queue = BinaryHeap::new();
        best[start] = 0;
        let first = self.spot(start);
        queue.push(Reverse((left(from, first), start, 0i64)));
        let moves = if self.lod == 0 { &MOVES[..8] } else { &MOVES };
        while let Some(Reverse((_, at, cost))) = queue.pop() {
            if cost > best[at] {
                continue;
            }
            if at == goal {
                let mut way = vec![self.node(at)];
                let mut at = at;
                while came[at] != usize::MAX {
                    at = came[at];
                    way.push(self.node(at));
                }
                way.reverse();
                return Some(way);
            }
            let here = self.spot(at);
            let (x, y) = self.node(at);
            for &(dx, dy, long) in moves {
                let next = (x + dx, y + dy);
                let Some(index) = self.index(next).filter(|&i| self.open[i]) else {
                    continue;
                };
                let there = self.spot(index);
                let total = cost + errand.step(here, there, long * size, self.lod == 0);
                if total < best[index] {
                    best[index] = total;
                    came[index] = at;
                    queue.push(Reverse((total + left(next, there), index, total)));
                }
            }
        }
        None
    }
}

/// The most walkable way from one cell to another, as the few points of a
/// line, both ends included. `None` when an end is off the map or `carry_on`
/// says to stop.
pub fn walkable_way(
    ground: &RoadGround,
    from: WorldCell,
    to: WorldCell,
    carry_on: &dyn Fn() -> bool,
) -> Option<Vec<WorldCell>> {
    let fall = None;
    way_for(Errand { ground, fall }, from, to, carry_on)
}

/// The way water would find from one cell down to another, as
/// [`walkable_way`] gives a road's: along the valleys, uphill only where
/// there is no way round.
pub fn downhill_way(
    ground: &RoadGround,
    from: WorldCell,
    to: WorldCell,
    carry_on: &dyn Fn() -> bool,
) -> Option<Vec<WorldCell>> {
    let height = |cell| ground.stamps.height_coarse(cell, ground.maps, 0);
    let fall = Some(Fall::between(height(from), height(to)));
    way_for(Errand { ground, fall }, from, to, carry_on)
}

fn way_for(
    errand: Errand,
    from: WorldCell,
    to: WorldCell,
    carry_on: &dyn Fn() -> bool,
) -> Option<Vec<WorldCell>> {
    let ground = errand.ground;
    if !ground.holds(from) || !ground.holds(to) {
        return None;
    }
    if from == to {
        return Some(vec![from]);
    }
    let (dx, dy) = (i64::from(to.x - from.x), i64::from(to.y - from.y));
    let straight = (dx * dx + dy * dy).isqrt();
    let (mut size, mut lod) = (1i32, 0u32);
    while straight / i64::from(size) > COARSE {
        size *= FINER;
        lod += 2;
    }
    // Node (0, 0) of every lattice is `from`, so each finer one has the
    // coarser one's nodes.
    let goal = |size: i32| {
        let near = |d: i64| {
            (d + i64::from(size) / 2)
                .div_euclid(i64::from(size))
                .try_into()
                .expect("the map is far smaller than an i32")
        };
        (near(dx), near(dy))
    };
    let end: (i32, i32) = goal(size);
    let corner = (end.0.min(0) - ROOM, end.1.min(0) - ROOM);
    let (wide, tall) = (end.0.abs() + 2 * ROOM + 1, end.1.abs() + 2 * ROOM + 1);
    let mut patch = Patch {
        errand,
        corner,
        wide,
        tall,
        size,
        lod,
        base: from,
        open: Vec::new(),
        spots: vec![None; (wide * tall) as usize],
    };
    patch.open = (0..(wide * tall) as usize)
        .map(|i| {
            let (x, y) = patch.node(i);
            ground.holds(from.offset(x * size, y * size))
        })
        .collect();
    let mut way = patch.way((0, 0), end)?;
    while size > 1 {
        size /= FINER;
        lod -= 2;
        way = finer(errand, from, &way, size, lod, goal(size), carry_on)?;
    }
    let cells: Vec<WorldCell> = way.iter().map(|&(x, y)| from.offset(x, y)).collect();
    Some(straighten(errand, &cells))
}

/// A way found again on a lattice [`FINER`] times finer, keeping near it. It
/// goes piece by piece, so a long way takes no more memory than a short one.
fn finer(
    errand: Errand,
    base: WorldCell,
    coarse: &[(i32, i32)],
    size: i32,
    lod: u32,
    goal: (i32, i32),
    carry_on: &dyn Fn() -> bool,
) -> Option<Vec<(i32, i32)>> {
    let ground = errand.ground;
    let last = coarse.len() - 1;
    let fine = |node: (i32, i32)| (node.0 * FINER, node.1 * FINER);
    let mut way = vec![(0, 0)];
    let mut from = 0;
    loop {
        if !carry_on() {
            return None;
        }
        let until = (from + REACH).min(last);
        let target = if until == last {
            goal
        } else {
            fine(coarse[until])
        };
        let start = *way.last().expect("it starts with one");
        // The ground within reach of the coarse way.
        let stray = STRAY * FINER;
        let near: Vec<(i32, i32)> = coarse[from..=until].iter().map(|&n| fine(n)).collect();
        let ends = [start, target];
        let every = || near.iter().chain(&ends);
        let low = |of: fn(&(i32, i32)) -> i32| every().map(of).min().expect("two at least");
        let high = |of: fn(&(i32, i32)) -> i32| every().map(of).max().expect("two at least");
        let corner = (low(|n| n.0) - stray, low(|n| n.1) - stray);
        let wide = high(|n| n.0) + stray - corner.0 + 1;
        let tall = high(|n| n.1) + stray - corner.1 + 1;
        let mut patch = Patch {
            errand,
            corner,
            wide,
            tall,
            size,
            lod,
            base,
            open: vec![false; (wide * tall) as usize],
            spots: vec![None; (wide * tall) as usize],
        };
        for &(x, y) in every() {
            for dy in -stray..=stray {
                for dx in -stray..=stray {
                    let node = (x + dx, y + dy);
                    if let Some(index) = patch.index(node) {
                        patch.open[index] = patch.open[index]
                            || ground.holds(base.offset(node.0 * size, node.1 * size));
                    }
                }
            }
        }
        let found = patch.way(start, target)?;
        if until == last {
            way.extend(&found[1..]);
            return Some(way);
        }
        // Keep the way as far as it draws level with the middle of the
        // stretch, and go on from there.
        let middle = fine(coarse[from + REACH / 2]);
        let off = |n: &(i32, i32)| {
            let (dx, dy) = (i64::from(n.0 - middle.0), i64::from(n.1 - middle.1));
            dx * dx + dy * dy
        };
        let keep = (1..found.len())
            .min_by_key(|&i| off(&found[i]))
            .unwrap_or(found.len() - 1);
        way.extend(&found[1..=keep]);
        from += REACH / 2;
    }
}

/// The cells of a straight line, a step to a neighbour each time.
fn cells_between(a: WorldCell, b: WorldCell) -> impl Iterator<Item = WorldCell> {
    let (dx, dy) = (i64::from(b.x - a.x), i64::from(b.y - a.y));
    let steps = dx.abs().max(dy.abs()).max(1);
    let at = move |d: i64, n: i64| ((2 * d * n + steps).div_euclid(2 * steps)) as i32;
    (0..=steps).map(move |n| a.offset(at(dx, n), at(dy, n)))
}

/// What going straight from one cell to another costs.
fn line_cost(errand: Errand, a: WorldCell, b: WorldCell) -> i64 {
    let (dx, dy) = (i64::from(b.x - a.x), i64::from(b.y - a.y));
    let steps = dx.abs().max(dy.abs()).max(1);
    let long = ((CELL * CELL * (dx * dx + dy * dy)).isqrt() / steps).max(CELL);
    let mut last: Option<Spot> = None;
    let mut cost = 0;
    for cell in cells_between(a, b) {
        let here = errand.spot(cell, 0);
        if let Some(last) = last.replace(here) {
            cost += errand.step(last, here, long, true);
        }
    }
    cost
}

/// Pulls a way of cells straight wherever going straight is hardly harder, so
/// that open ground is crossed in clean lines and only the points that
/// matter are kept.
fn straighten(errand: Errand, cells: &[WorldCell]) -> Vec<WorldCell> {
    // What the way costs up to each cell.
    let mut upto = vec![0i64; cells.len()];
    let mut here = errand.spot(cells[0], 0);
    for i in 1..cells.len() {
        let next = errand.spot(cells[i], 0);
        let (a, b) = (cells[i - 1], cells[i]);
        let long = if a.x != b.x && a.y != b.y { 23 } else { CELL };
        upto[i] = upto[i - 1] + errand.step(here, next, long, true);
        here = next;
    }
    let look = if errand.fall.is_some() {
        RIVER_LOOK
    } else {
        LOOK
    };
    let mut kept = vec![0];
    let mut at = 0;
    while at + 1 < cells.len() {
        let mut ahead = look.min(cells.len() - 1 - at);
        while ahead > 1 {
            let cost = line_cost(errand, cells[at], cells[at + ahead]);
            if cost <= (upto[at + ahead] - upto[at]) * EASE / 100 {
                break;
            }
            ahead = ahead * 2 / 3;
        }
        at += ahead.max(1);
        kept.push(at);
    }
    // Then the points themselves, while one can be done without. A river
    // keeps its own: it goes straight nowhere for long.
    while errand.fall.is_none() {
        let before = kept.len();
        let mut i = 1;
        while i + 1 < kept.len() {
            let (a, b) = (kept[i - 1], kept[i + 1]);
            if b - a <= 4 * LOOK
                && line_cost(errand, cells[a], cells[b])
                    <= (line_cost(errand, cells[a], cells[kept[i]])
                        + line_cost(errand, cells[kept[i]], cells[b]))
                        * EASE
                        / 100
            {
                kept.remove(i);
            } else {
                i += 1;
            }
        }
        if kept.len() == before {
            break;
        }
    }
    kept.into_iter().map(|i| cells[i]).collect()
}

/// What a line has to cross, for its author.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OnTheWay {
    /// Cells of the line.
    pub cells: u32,
    /// Cells of it on water, which will be bridges.
    pub water: u32,
    /// Places it needs stairs.
    pub ledges: u32,
    /// Cells of it inside a town.
    pub town: u32,
    /// The metres it climbs, one way, and drops.
    pub climb: u32,
    pub drop: u32,
}

impl OnTheWay {
    /// Both stretches together.
    pub fn and(self, other: OnTheWay) -> OnTheWay {
        OnTheWay {
            cells: self.cells + other.cells,
            water: self.water + other.water,
            ledges: self.ledges + other.ledges,
            town: self.town + other.town,
            climb: self.climb + other.climb,
            drop: self.drop + other.drop,
        }
    }
}

/// The levellest dry ground outside a town near a cell: the best of the
/// cells on a grid as far as `reach` round it. Used to turn a point of the
/// strategic map, a mile across, into a node a road can go through.
pub fn easy_ground(ground: &RoadGround, near: WorldCell, reach: i32) -> WorldCell {
    let step = (reach / 6).max(1);
    let hard = |cell: WorldCell| {
        let here = ground.spot(cell, 0);
        let around = [(step, 0), (-step, 0), (0, step), (0, -step)];
        let steep: i64 = around
            .iter()
            .map(|&(dx, dy)| ground.spot(cell.offset(dx, dy), 0))
            .map(|there| i64::from(there.smooth - here.smooth).pow(2))
            .sum();
        // Nearer is a little better, so that flat ground keeps the point.
        let (dx, dy) = (i64::from(cell.x - near.x), i64::from(cell.y - near.y));
        let off = (dx * dx + dy * dy).isqrt();
        (here.pace > ROUGH, steep + off / 4)
    };
    (-6..=6)
        .flat_map(|y| (-6..=6).map(move |x| near.offset(x * step, y * step)))
        .filter(|&cell| ground.holds(cell))
        .min_by_key(|&cell| hard(cell))
        .unwrap_or(near)
}

/// What a road's line crosses on the ground.
pub fn crossed(ground: &RoadGround, line: &[WorldCell]) -> OnTheWay {
    let mut sum = OnTheWay::default();
    let mut last: Option<i16> = None;
    for pair in line.windows(2) {
        for cell in cells_between(pair[0], pair[1]).skip(usize::from(last.is_some())) {
            let step = ground.stamps.height(cell, ground.maps);
            sum.cells += 1;
            sum.water += u32::from(is_water(cell, ground.maps));
            sum.town += u32::from(ground.stamps.footprint(cell).is_some());
            if let Some(last) = last.replace(step) {
                sum.ledges += u32::from(step.abs_diff(last) > 1);
                let by = u32::from(step.abs_diff(last));
                if step > last {
                    sum.climb += by;
                } else {
                    sum.drop += by;
                }
            }
        }
    }
    sum
}

/// The length of a line of cells, in cells.
pub fn line_cells(line: &[(i32, i32)]) -> u64 {
    // In sixteenths, so that many short pieces do not each lose a part.
    let sixteenths: i64 = line
        .windows(2)
        .map(|pair| {
            let dx = i64::from(pair[1].0 - pair[0].0);
            let dy = i64::from(pair[1].1 - pair[0].1);
            (CELL * CELL * (dx * dx + dy * dy)).isqrt()
        })
        .sum();
    (sixteenths / CELL) as u64
}

/// The length of a line of cells, as the rules count a road: to the nearest
/// minute's walk, and never none.
pub fn line_distance(line: &[(i32, i32)]) -> Distance {
    let per = u64::from(WALK_CELLS_PER_MINUTE);
    let minutes = ((line_cells(line) + per / 2) / per).max(1);
    Distance::from_walk_minutes(minutes.min(u64::from(u32::MAX)) as u32)
}

/// Lays a road on a line drawn by hand: its nodes, its line, and the shape,
/// length, crossings and leaguestones that follow from it. `ends` are its two
/// places' spots on the strategic map, where they have them. What stands
/// along the road keeps its share of the way.
pub fn lay_by_hand(
    road: &mut RoadData,
    nodes: Vec<WorldCell>,
    line: &[WorldCell],
    ends: [Option<(i32, i32)>; 2],
) {
    road.nodes = nodes.iter().map(|c| (c.x, c.y)).collect();
    road.line = line.iter().map(|c| (c.x, c.y)).collect();
    if line.len() < 2 {
        return;
    }
    let mut path: Vec<_> = line.iter().map(|cell| cell.map_cell()).collect();
    path.dedup();
    let mut shape = shape_points(&simplify(&path, SIMPLIFY_TOLERANCE));
    if shape.len() == 1 {
        shape.push(shape[0]);
    }
    if let Some(end) = ends[0] {
        shape[0] = end;
    }
    if let Some(end) = ends[1] {
        *shape.last_mut().expect("two at least") = end;
    }
    road.shape = shape;
    let was = u64::from(road.leagues.walk_minutes()).max(1);
    road.leagues = line_distance(&road.line);
    let now = u64::from(road.leagues.walk_minutes());
    let moved = |at: Distance| {
        let at = u64::from(at.walk_minutes()) * now / was;
        Distance::from_walk_minutes(at.clamp(1, (now - 1).max(1)) as u32)
    };
    for stone in &mut road.leaguestones {
        stone.at = moved(stone.at);
    }
    for crossing in &mut road.crossings {
        crossing.at = moved(crossing.at);
    }
}

/// The stretches of a hand-drawn road's line between its nodes, first end to
/// last: one more than it has nodes. `None` when the line does not go through
/// them all.
pub fn stretches(road: &RoadData) -> Option<Vec<Vec<WorldCell>>> {
    let mut parts = vec![Vec::new()];
    let mut nodes = road.nodes.iter().peekable();
    for &(x, y) in &road.line {
        let cell = WorldCell::new(x, y);
        parts.last_mut()?.push(cell);
        while nodes.next_if(|&&node| node == (x, y)).is_some() {
            parts.push(vec![cell]);
        }
    }
    nodes.peek().is_none().then_some(parts)
}
