//! Pathfinding over the macro grid: one map cell is one pixel of the
//! strategic map ([`MapCell`]).
//!
//! The design ("Macro pathfinding and water crossings"): cost is travel time
//! per mode, in whole game minutes, integers only. Barriers sit on the edges
//! between cells, not in cells, and a crossing opens its edge with extra
//! minutes. Searches break ties by the lowest cell index, never by floats,
//! so the same grid gives the same route on every machine and every run.
//!
//! [`astar`] searches the whole grid. [`Hierarchy`] is HPA\*: blocks of
//! about [`NAV_BLOCK`] cells on a side, a small graph of their entrances,
//! and a refinement back to cells.
//!
//! ASSUMPTION: moves are 4-connected (no diagonals), so barriers on edges
//! stay simple.

mod hpa;

pub use hpa::{Entrances, Hierarchy};

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use serde::{Deserialize, Serialize};

use crate::knowledge::MapCell;
use crate::units::TravelMode;

/// A cell that cannot be entered, or an edge that cannot be crossed.
pub const BLOCKED: u32 = u32::MAX;

/// The side of an HPA\* block, in cells (design: "about 32 × 32").
pub const NAV_BLOCK: u32 = 32;

/// One travel mode's view of a rectangle of map cells.
///
/// A step to a side-by-side cell costs the minutes to enter that cell plus
/// the extra minutes on the edge between them, so a step can cost more one
/// way than the other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavGrid {
    width: u32,
    height: u32,
    /// Minutes to enter each cell, by cell index. [`BLOCKED`] is impassable.
    cost: Vec<u32>,
    /// Extra minutes on the edge from each cell to the one east of it.
    east: Vec<u32>,
    /// Extra minutes on the edge from each cell to the one south of it.
    south: Vec<u32>,
    /// No passable cell costs less than this. It is only ever lowered, so
    /// it stays a safe floor for the search's estimate.
    least: u32,
}

impl NavGrid {
    /// A grid of `width` by `height` cells that all cost `cost`, with every
    /// edge open.
    pub fn new(width: u32, height: u32, cost: u32) -> NavGrid {
        let cells = width as usize * height as usize;
        NavGrid {
            width,
            height,
            cost: vec![cost; cells],
            east: vec![0; cells],
            south: vec![0; cells],
            least: cost,
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// The index of a cell on the grid: row by row from the top left.
    pub fn index(&self, cell: MapCell) -> Option<usize> {
        let x = u32::try_from(cell.x).ok().filter(|&x| x < self.width)?;
        let y = u32::try_from(cell.y).ok().filter(|&y| y < self.height)?;
        Some(y as usize * self.width as usize + x as usize)
    }

    fn cell_at(&self, index: usize) -> MapCell {
        let width = self.width as usize;
        MapCell::new((index % width) as i32, (index / width) as i32)
    }

    /// Minutes to enter `cell`, or `None` off the grid.
    pub fn cost(&self, cell: MapCell) -> Option<u32> {
        self.index(cell).map(|index| self.cost[index])
    }

    /// Sets the minutes to enter `cell`; [`BLOCKED`] makes it impassable.
    ///
    /// # Panics
    /// When `cell` is off the grid.
    pub fn set_cost(&mut self, cell: MapCell, cost: u32) {
        let index = self.index(cell).expect("the cell is off the grid");
        self.cost[index] = cost;
        self.least = self.least.min(cost);
    }

    /// Which slot holds the edge between two side-by-side cells.
    fn edge_slot(&self, a: MapCell, b: MapCell) -> Option<(bool, usize)> {
        let (low, high) = if (a.y, a.x) <= (b.y, b.x) {
            (a, b)
        } else {
            (b, a)
        };
        let index = self.index(low)?;
        self.index(high)?;
        match (high.x - low.x, high.y - low.y) {
            (1, 0) => Some((true, index)),
            (0, 1) => Some((false, index)),
            _ => None,
        }
    }

    /// The extra minutes on the edge between two side-by-side cells: 0 when
    /// open, [`BLOCKED`] for a barrier. `None` when they are not side by
    /// side on the grid.
    pub fn edge(&self, a: MapCell, b: MapCell) -> Option<u32> {
        self.edge_slot(a, b).map(|(east, index)| {
            if east {
                self.east[index]
            } else {
                self.south[index]
            }
        })
    }

    /// Sets the edge between two side-by-side cells, both ways: 0 opens it,
    /// [`BLOCKED`] closes it, and anything else is a crossing's extra
    /// minutes.
    ///
    /// # Panics
    /// When the cells are not side by side on the grid.
    pub fn set_edge(&mut self, a: MapCell, b: MapCell, extra: u32) {
        let (east, index) = self
            .edge_slot(a, b)
            .expect("the cells are not side by side on the grid");
        if east {
            self.east[index] = extra;
        } else {
            self.south[index] = extra;
        }
    }

    /// The minutes of one step from `from` to the side-by-side cell `to`.
    /// `None` when they are not side by side on the grid, either cell is
    /// blocked, or the edge between them is closed.
    pub fn step_cost(&self, from: MapCell, to: MapCell) -> Option<u64> {
        let from_index = self.index(from)?;
        let to_index = self.index(to)?;
        let extra = self.edge(from, to)?;
        self.step(from_index, to_index, extra)
    }

    fn step(&self, from: usize, to: usize, extra: u32) -> Option<u64> {
        let (left, entered) = (self.cost[from], self.cost[to]);
        if left == BLOCKED || entered == BLOCKED || extra == BLOCKED {
            return None;
        }
        Some(u64::from(entered) + u64::from(extra))
    }

    /// True for a cell on the grid that can be entered.
    pub fn passable(&self, cell: MapCell) -> bool {
        self.cost(cell).is_some_and(|cost| cost != BLOCKED)
    }

    /// The cells one step away from `index`, with the minutes of the step,
    /// going out of it (`backward` false) or coming into it (true).
    fn neighbours(&self, index: usize, backward: bool) -> impl Iterator<Item = (usize, u64)> + '_ {
        let width = self.width as usize;
        let (x, y) = (index % width, index / width);
        let north = (y > 0).then(|| (index - width, self.south[index - width]));
        let west = (x > 0).then(|| (index - 1, self.east[index - 1]));
        let east = (x + 1 < width).then(|| (index + 1, self.east[index]));
        let south = (y + 1 < self.height as usize).then(|| (index + width, self.south[index]));
        [north, west, east, south]
            .into_iter()
            .flatten()
            .filter_map(move |(next, extra)| {
                let (from, to) = if backward {
                    (next, index)
                } else {
                    (index, next)
                };
                self.step(from, to, extra).map(|minutes| (next, minutes))
            })
    }

    /// The least a walk from `a` to `b` can cost: every step enters a cell
    /// costing at least the grid's floor.
    fn estimate(&self, a: MapCell, b: MapCell) -> u64 {
        let steps = (i64::from(a.x) - i64::from(b.x)).unsigned_abs()
            + (i64::from(a.y) - i64::from(b.y)).unsigned_abs();
        steps.saturating_mul(u64::from(self.least))
    }
}

/// A route: the cells in order, from start to end, and the minutes of all
/// its steps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavPath {
    pub cells: Vec<MapCell>,
    pub minutes: u64,
}

/// A barrier on the edge between two side-by-side cells, closed to the
/// modes it blocks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Barrier {
    pub a: MapCell,
    pub b: MapCell,
    pub blocks: Vec<TravelMode>,
}

/// A crossing over the edge between two side-by-side cells: open to its
/// modes, at `extra` minutes on top of the cell entered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossingEdge {
    pub a: MapCell,
    pub b: MapCell,
    pub modes: Vec<TravelMode>,
    pub extra: u32,
}

/// `base` as `mode` sees it: every barrier that blocks `mode` is closed,
/// then every crossing open to `mode` opens its edge with its extra
/// minutes.
///
/// # Panics
/// When a barrier or crossing names cells that are not side by side on the
/// grid.
pub fn mode_grid(
    base: &NavGrid,
    mode: TravelMode,
    barriers: &[Barrier],
    crossings: &[CrossingEdge],
) -> NavGrid {
    let mut grid = base.clone();
    for barrier in barriers.iter().filter(|b| b.blocks.contains(&mode)) {
        grid.set_edge(barrier.a, barrier.b, BLOCKED);
    }
    for crossing in crossings.iter().filter(|c| c.modes.contains(&mode)) {
        grid.set_edge(crossing.a, crossing.b, crossing.extra);
    }
    grid
}

/// The cheapest route from `from` to `to` over the whole grid, by A\*.
/// `None` when either end is off the grid or blocked, or nothing joins
/// them.
pub fn astar(grid: &NavGrid, from: MapCell, to: MapCell) -> Option<NavPath> {
    if !grid.passable(from) || !grid.passable(to) {
        return None;
    }
    walk(grid, Area::whole(grid), from, to)
}

/// A rectangle of the grid that a search keeps to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Area {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Area {
    pub(crate) fn new(x: u32, y: u32, width: u32, height: u32) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    fn whole(grid: &NavGrid) -> Area {
        Area::new(0, 0, grid.width, grid.height)
    }

    fn len(self) -> usize {
        self.width as usize * self.height as usize
    }

    /// The place in this area of the cell at grid index `index`, or `None`
    /// when the cell is outside it.
    fn local(self, grid: &NavGrid, index: usize) -> Option<usize> {
        let width = grid.width as usize;
        let (x, y) = ((index % width) as u32, (index / width) as u32);
        let inside = (self.x..self.x + self.width).contains(&x)
            && (self.y..self.y + self.height).contains(&y);
        inside.then(|| (y - self.y) as usize * self.width as usize + (x - self.x) as usize)
    }

    /// The grid index of the cell at place `local` in this area.
    fn global(self, grid: &NavGrid, local: usize) -> usize {
        let width = self.width as usize;
        let (x, y) = (
            self.x as usize + local % width,
            self.y as usize + local / width,
        );
        y * grid.width as usize + x
    }
}

/// The result of a search from one cell inside an [`Area`].
pub(crate) struct Search {
    area: Area,
    /// The minutes to each cell of the area, by its place in the area.
    /// `u64::MAX` where the search did not reach.
    minutes: Vec<u64>,
    /// The place in the area of the cell each was reached from.
    parent: Vec<usize>,
}

const UNREACHED: u64 = u64::MAX;
const NO_PARENT: usize = usize::MAX;

impl Search {
    /// The minutes found to `cell`, when the search reached it.
    pub(crate) fn minutes_to(&self, grid: &NavGrid, cell: MapCell) -> Option<u64> {
        let local = self.area.local(grid, grid.index(cell)?)?;
        Some(self.minutes[local]).filter(|&minutes| minutes != UNREACHED)
    }

    /// Reconstructs the path from the forward search's origin to `cell`.
    pub(crate) fn path_to(&self, grid: &NavGrid, cell: MapCell) -> Option<Vec<MapCell>> {
        let mut local = self.area.local(grid, grid.index(cell)?)?;
        if self.minutes[local] == UNREACHED {
            return None;
        }
        let mut cells = vec![grid.cell_at(self.area.global(grid, local))];
        while self.parent[local] != NO_PARENT {
            local = self.parent[local];
            cells.push(grid.cell_at(self.area.global(grid, local)));
        }
        cells.reverse();
        Some(cells)
    }

    /// Reconstructs the path from `cell` to a backward search's origin.
    pub(crate) fn path_from(&self, grid: &NavGrid, cell: MapCell) -> Option<Vec<MapCell>> {
        let mut local = self.area.local(grid, grid.index(cell)?)?;
        if self.minutes[local] == UNREACHED {
            return None;
        }
        let mut cells = vec![grid.cell_at(self.area.global(grid, local))];
        while self.parent[local] != NO_PARENT {
            local = self.parent[local];
            cells.push(grid.cell_at(self.area.global(grid, local)));
        }
        Some(cells)
    }
}

/// Searches `area` from `origin`.
///
/// Forward, `minutes` is the cost from `origin` to each cell; `backward`,
/// it is the cost from each cell to `origin`. With a `target` (forward
/// only) it is A\* and stops once the target is settled; without one it is
/// Dijkstra over the whole area. Ties go to the lowest cell index.
pub(crate) fn search(
    grid: &NavGrid,
    area: Area,
    origin: MapCell,
    target: Option<MapCell>,
    backward: bool,
) -> Search {
    let mut found = Search {
        area,
        minutes: vec![UNREACHED; area.len()],
        parent: vec![NO_PARENT; area.len()],
    };
    let mut settled = vec![false; area.len()];
    let Some(start) = grid.index(origin).and_then(|i| area.local(grid, i)) else {
        return found;
    };
    let estimate = |index: usize| match target {
        Some(target) if !backward => grid.estimate(grid.cell_at(index), target),
        _ => 0,
    };
    let target_index = target.and_then(|cell| grid.index(cell));
    let mut open = BinaryHeap::new();
    found.minutes[start] = 0;
    let origin_index = area.global(grid, start);
    open.push(Reverse((estimate(origin_index), origin_index)));
    while let Some(Reverse((_, index))) = open.pop() {
        let local = area
            .local(grid, index)
            .expect("only cells in the area are queued");
        if settled[local] {
            continue;
        }
        settled[local] = true;
        if Some(index) == target_index {
            break;
        }
        let here = found.minutes[local];
        for (next, step) in grid.neighbours(index, backward) {
            let Some(next_local) = area.local(grid, next) else {
                continue;
            };
            let minutes = here + step;
            if minutes < found.minutes[next_local] {
                found.minutes[next_local] = minutes;
                found.parent[next_local] = local;
                open.push(Reverse((minutes + estimate(next), next)));
            }
        }
    }
    found
}

/// The cheapest route from `from` to `to` that stays inside `area`.
pub(crate) fn walk(grid: &NavGrid, area: Area, from: MapCell, to: MapCell) -> Option<NavPath> {
    let found = search(grid, area, from, Some(to), false);
    let minutes = found.minutes_to(grid, to)?;
    let mut local = area.local(grid, grid.index(to)?)?;
    let mut cells = vec![grid.cell_at(area.global(grid, local))];
    while found.parent[local] != NO_PARENT {
        local = found.parent[local];
        cells.push(grid.cell_at(area.global(grid, local)));
    }
    cells.reverse();
    Some(NavPath { cells, minutes })
}
