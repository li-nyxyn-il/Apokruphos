//! The fight grid: cells, range bands and the one path function that the
//! resolver (and later the enemy planner) share.

use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

/// One cell of the walkable grid. A cell is 2 m (combat spec 4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Cell {
    pub x: i32,
    pub y: i32,
}

impl Cell {
    pub const fn new(x: i32, y: i32) -> Cell {
        Cell { x, y }
    }

    /// Cell distance with 8-direction movement: `max(|dx|, |dy|)`.
    pub fn distance(self, other: Cell) -> u32 {
        self.x.abs_diff(other.x).max(self.y.abs_diff(other.y))
    }

    /// The cell as one number, for keying a random draw.
    pub fn key(self) -> u64 {
        (u64::from(self.x as u32) << 32) | u64::from(self.y as u32)
    }
}

/// How far apart two fighters are, as the rules read it. Rules never read
/// raw cell distance, only the band (combat spec 4.2).
///
/// PLACEHOLDER edges: Engaged 0 to 1 cells, Near 2 to 4, Far 5 to 10, Out
/// beyond.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RangeBand {
    Engaged,
    Near,
    Far,
    Out,
}

impl RangeBand {
    pub fn of_distance(cells: u32) -> RangeBand {
        match cells {
            0..=1 => RangeBand::Engaged,
            2..=4 => RangeBand::Near,
            5..=10 => RangeBand::Far,
            _ => RangeBand::Out,
        }
    }

    pub fn between(a: Cell, b: Cell) -> RangeBand {
        RangeBand::of_distance(a.distance(b))
    }

    /// The farthest cell distance still in this band. `Out` has no edge.
    pub fn max_cells(self) -> u32 {
        match self {
            RangeBand::Engaged => 1,
            RangeBand::Near => 4,
            RangeBand::Far => 10,
            RangeBand::Out => u32::MAX,
        }
    }

    /// True when `a` and `b` are in this band or a closer one.
    pub fn reaches(self, a: Cell, b: Cell) -> bool {
        a.distance(b) <= self.max_cells()
    }
}

/// An orthogonal step costs 10 and a diagonal step 14 (combat spec 4.10).
pub const STEP_COST: u32 = 10;
pub const DIAGONAL_COST: u32 = 14;

/// Movement credit is kept in sixteenths of a cell times ten, so that the
/// 10 and 14 step costs stay whole numbers: an orthogonal step costs 160 and
/// a diagonal one 224, and a fighter gains its speed times ten a sub-step.
/// The resolver and the planner both count in it.
pub(crate) const SUBCELLS: u32 = 16;

/// What one step from `from` to the next cell `to` costs, in [`SUBCELLS`].
pub(crate) fn step_cost(from: Cell, to: Cell) -> u32 {
    let per_ten = if from.x != to.x && from.y != to.y {
        DIAGONAL_COST
    } else {
        STEP_COST
    };
    per_ten * SUBCELLS
}

/// The neighbours in a fixed order, so nothing depends on visiting order.
const DIRECTIONS: [(i32, i32); 8] = [
    (0, -1),
    (1, 0),
    (0, 1),
    (-1, 0),
    (1, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
];

/// The ground a fight happens on: a rectangle of cells, the cells nobody can
/// stand on, and the cells a fleeing fighter leaves the fight from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FightGrid {
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub blocked: BTreeSet<Cell>,
    #[serde(default)]
    pub exits: BTreeSet<Cell>,
}

impl FightGrid {
    /// An open field with no walls and no exits.
    pub fn open(width: u32, height: u32) -> FightGrid {
        FightGrid {
            width,
            height,
            blocked: BTreeSet::new(),
            exits: BTreeSet::new(),
        }
    }

    pub fn in_bounds(&self, cell: Cell) -> bool {
        cell.x >= 0 && cell.y >= 0 && (cell.x as u32) < self.width && (cell.y as u32) < self.height
    }

    pub fn walkable(&self, cell: Cell) -> bool {
        self.in_bounds(cell) && !self.blocked.contains(&cell)
    }

    /// The cells to enter, in order, to walk from `from` to `to`: `from` is
    /// not in it and `to` is last. Empty when `from == to`; `None` when there
    /// is no way. Other fighters never block a path (combat spec 4.7).
    ///
    /// Dijkstra over steps of 10 and diagonals of 14. A diagonal may not cut
    /// a blocked corner. Cells are settled in (cost, x, y) order, so among
    /// paths of equal cost the same one is always chosen.
    pub fn path(&self, from: Cell, to: Cell) -> Option<Vec<Cell>> {
        if from == to {
            return Some(Vec::new());
        }
        if !self.walkable(to) {
            return None;
        }
        self.search(from, |cell| cell == to).map(|(_, path)| path)
    }

    /// The exit nearest by path, and the path to it. Ties go to the lower x,
    /// then the lower y.
    pub fn nearest_exit(&self, from: Cell) -> Option<(Cell, Vec<Cell>)> {
        if self.exits.contains(&from) {
            return Some((from, Vec::new()));
        }
        self.search(from, |cell| self.exits.contains(&cell))
    }

    /// The path cost of every cell reachable from `from` for at most
    /// `limit`, by the same steps as [`FightGrid::path`]: 10 a step, 14 a
    /// diagonal, no cut corners. `from` costs 0. The enemy planner's reach
    /// zones are built on this, so its arithmetic matches the resolver's.
    pub fn costs_from(&self, from: Cell, limit: u32) -> BTreeMap<Cell, u32> {
        if !self.walkable(from) {
            return BTreeMap::new();
        }
        let size = self.width as usize * self.height as usize;
        let mut best: Vec<u32> = vec![u32::MAX; size];
        let mut open = BinaryHeap::new();
        best[self.index(from)] = 0;
        open.push(Reverse((0u32, from.x, from.y)));
        while let Some(Reverse((cost, x, y))) = open.pop() {
            let cell = Cell::new(x, y);
            if best[self.index(cell)] < cost {
                continue;
            }
            for (next, step) in self.steps_from(cell) {
                let next_cost = cost + step;
                let i = self.index(next);
                if next_cost <= limit && next_cost < best[i] {
                    best[i] = next_cost;
                    open.push(Reverse((next_cost, next.x, next.y)));
                }
            }
        }
        let mut out = BTreeMap::new();
        for y in 0..self.height as i32 {
            for x in 0..self.width as i32 {
                let cell = Cell::new(x, y);
                let cost = best[self.index(cell)];
                if cost != u32::MAX {
                    out.insert(cell, cost);
                }
            }
        }
        out
    }

    /// The walkable neighbours of `cell` and what stepping to each costs,
    /// with no diagonal that cuts a blocked corner.
    fn steps_from(&self, cell: Cell) -> impl Iterator<Item = (Cell, u32)> + '_ {
        DIRECTIONS.iter().filter_map(move |&(dx, dy)| {
            let next = Cell::new(cell.x + dx, cell.y + dy);
            if !self.walkable(next) {
                return None;
            }
            let diagonal = dx != 0 && dy != 0;
            if diagonal
                && (!self.walkable(Cell::new(cell.x + dx, cell.y))
                    || !self.walkable(Cell::new(cell.x, cell.y + dy)))
            {
                return None;
            }
            Some((next, if diagonal { DIAGONAL_COST } else { STEP_COST }))
        })
    }

    /// The index of an in-bounds cell in a flat table of the grid.
    fn index(&self, cell: Cell) -> usize {
        cell.y as usize * self.width as usize + cell.x as usize
    }

    fn search(&self, from: Cell, goal: impl Fn(Cell) -> bool) -> Option<(Cell, Vec<Cell>)> {
        if !self.in_bounds(from) {
            return None;
        }
        // Flat tables rather than maps: the same search, much cheaper, and
        // the planner runs it often.
        let size = self.width as usize * self.height as usize;
        let mut best: Vec<u32> = vec![u32::MAX; size];
        let mut came_from: Vec<Option<Cell>> = vec![None; size];
        let mut open = BinaryHeap::new();
        best[self.index(from)] = 0;
        open.push(Reverse((0u32, from.x, from.y)));
        while let Some(Reverse((cost, x, y))) = open.pop() {
            let cell = Cell::new(x, y);
            if best[self.index(cell)] < cost {
                continue;
            }
            if cell != from && goal(cell) {
                let mut path = vec![cell];
                let mut at = cell;
                while let Some(prev) = came_from[self.index(at)] {
                    if prev == from {
                        break;
                    }
                    path.push(prev);
                    at = prev;
                }
                path.reverse();
                return Some((cell, path));
            }
            for (next, step) in self.steps_from(cell) {
                let next_cost = cost + step;
                let i = self.index(next);
                if next_cost < best[i] {
                    best[i] = next_cost;
                    came_from[i] = Some(cell);
                    open.push(Reverse((next_cost, next.x, next.y)));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_follow_the_placeholder_edges() {
        assert_eq!(RangeBand::of_distance(0), RangeBand::Engaged);
        assert_eq!(RangeBand::of_distance(1), RangeBand::Engaged);
        assert_eq!(RangeBand::of_distance(2), RangeBand::Near);
        assert_eq!(RangeBand::of_distance(4), RangeBand::Near);
        assert_eq!(RangeBand::of_distance(5), RangeBand::Far);
        assert_eq!(RangeBand::of_distance(10), RangeBand::Far);
        assert_eq!(RangeBand::of_distance(11), RangeBand::Out);
    }

    #[test]
    fn a_straight_path_is_straight() {
        let grid = FightGrid::open(10, 10);
        let path = grid.path(Cell::new(0, 0), Cell::new(3, 0)).unwrap();
        assert_eq!(
            path,
            vec![Cell::new(1, 0), Cell::new(2, 0), Cell::new(3, 0)]
        );
    }

    #[test]
    fn a_diagonal_path_is_diagonal() {
        let grid = FightGrid::open(10, 10);
        let path = grid.path(Cell::new(0, 0), Cell::new(2, 2)).unwrap();
        assert_eq!(path, vec![Cell::new(1, 1), Cell::new(2, 2)]);
    }

    #[test]
    fn walls_are_walked_around_and_corners_not_cut() {
        let mut grid = FightGrid::open(5, 5);
        grid.blocked.insert(Cell::new(1, 0));
        grid.blocked.insert(Cell::new(1, 1));
        let path = grid.path(Cell::new(0, 0), Cell::new(2, 0)).unwrap();
        assert_eq!(path.last(), Some(&Cell::new(2, 0)));
        assert!(path.iter().all(|c| grid.walkable(*c)));
        // Each step is to a neighbour and no step cuts a blocked corner.
        let mut at = Cell::new(0, 0);
        for &next in &path {
            assert_eq!(at.distance(next), 1);
            if at.x != next.x && at.y != next.y {
                assert!(grid.walkable(Cell::new(next.x, at.y)));
                assert!(grid.walkable(Cell::new(at.x, next.y)));
            }
            at = next;
        }
    }

    #[test]
    fn equal_paths_always_pick_the_same_one() {
        let grid = FightGrid::open(10, 10);
        let a = grid.path(Cell::new(0, 0), Cell::new(4, 2)).unwrap();
        for _ in 0..10 {
            assert_eq!(grid.path(Cell::new(0, 0), Cell::new(4, 2)).unwrap(), a);
        }
    }

    #[test]
    fn no_way_through_is_none() {
        let mut grid = FightGrid::open(3, 3);
        for y in 0..3 {
            grid.blocked.insert(Cell::new(1, y));
        }
        assert_eq!(grid.path(Cell::new(0, 0), Cell::new(2, 0)), None);
        assert_eq!(grid.path(Cell::new(0, 0), Cell::new(1, 0)), None);
    }

    #[test]
    fn the_nearest_exit_wins_and_ties_go_to_lower_x() {
        let mut grid = FightGrid::open(9, 9);
        grid.exits.insert(Cell::new(0, 4));
        grid.exits.insert(Cell::new(8, 4));
        let (exit, path) = grid.nearest_exit(Cell::new(4, 4)).unwrap();
        assert_eq!(exit, Cell::new(0, 4));
        assert_eq!(path.len(), 4);
        let (exit, _) = grid.nearest_exit(Cell::new(6, 4)).unwrap();
        assert_eq!(exit, Cell::new(8, 4));
    }
}
