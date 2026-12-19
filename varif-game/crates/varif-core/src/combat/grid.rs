//! The fight grid: cells, range bands and the one path function that the
//! resolver (and later the enemy planner) share.

use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use crate::chunk::{cell_walkable, cells_join, Chunk};
use crate::space::{ChunkCoord, WorldCell};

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
    /// Edges between next-door cells that cannot be stepped across: ledges
    /// on real ground, where the cells do not join by the walking rule
    /// ([`cells_join`], Pixel Vista spec §5.6, D7). Each pair is stored
    /// lower cell first ([`wall_key`]). Empty on an open field, and left out
    /// of saves when empty, so older fights read and write as before.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub walls: BTreeSet<(Cell, Cell)>,
    /// The world cell under the grid's cell `(0, 0)`, for a fight on real
    /// ground ([`FightGrid::from_ground`]); `None` on a placeholder field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<WorldCell>,
}

/// The paths from one cell to every other, from [`FightGrid::paths_from`].
#[derive(Clone, Debug)]
pub struct PathTree {
    from: Cell,
    came_from: Vec<Option<Cell>>,
}

impl PathTree {
    /// The same as `grid.path(from, to)`, for the grid the tree was made
    /// on.
    pub fn path_to(&self, grid: &FightGrid, to: Cell) -> Option<Vec<Cell>> {
        if to == self.from {
            return Some(Vec::new());
        }
        if !grid.walkable(to) {
            return None;
        }
        let mut path = vec![to];
        let mut at = to;
        loop {
            let prev = self.came_from[grid.index(at)]?;
            if prev == self.from {
                break;
            }
            path.push(prev);
            at = prev;
        }
        path.reverse();
        Some(path)
    }
}

/// How a wall between `a` and `b` is keyed: the lower cell first.
pub fn wall_key(a: Cell, b: Cell) -> (Cell, Cell) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

impl FightGrid {
    /// An open field with no walls and no exits.
    pub fn open(width: u32, height: u32) -> FightGrid {
        FightGrid {
            width,
            height,
            blocked: BTreeSet::new(),
            exits: BTreeSet::new(),
            walls: BTreeSet::new(),
            origin: None,
        }
    }

    /// A `width × height` fight on the generated ground whose top-left
    /// cell is the world cell `origin` (Pixel Vista roadmap step 51, spec
    /// §5.6). `chunks` must hold every chunk the rectangle touches; a cell
    /// whose chunk is missing is blocked.
    ///
    /// - A cell nobody can walk on (blocked by a prop or wall, or water
    ///   that is not a bridge, as [`cell_walkable`] reads it) is
    ///   [`blocked`](Self::blocked).
    /// - Two next-door walkable cells that do not join by the walking rule
    ///   ([`cells_join`]: more than a step apart, unless one is stairs) have
    ///   a [`wall`](Self::walls) between them. Edges, not cells: a ledge you
    ///   can walk along outside a fight can be fought on (D7).
    /// - Every walkable cell on the rectangle's edge is an exit.
    pub fn from_ground(origin: WorldCell, width: u32, height: u32, chunks: &[Chunk]) -> FightGrid {
        let by_coord: BTreeMap<ChunkCoord, &Chunk> =
            chunks.iter().map(|chunk| (chunk.coord, chunk)).collect();
        let ground = |cell: Cell| -> Option<(i16, u8)> {
            let world = WorldCell::new(origin.x + cell.x, origin.y + cell.y);
            let chunk = by_coord.get(&world.chunk())?;
            let (x, y) = world.in_chunk();
            Some((chunk.height(x, y), chunk.flags(x, y)))
        };
        let mut grid = FightGrid::open(width, height);
        grid.origin = Some(origin);
        let cells: Vec<Cell> = (0..height as i32)
            .flat_map(|y| (0..width as i32).map(move |x| Cell::new(x, y)))
            .collect();
        for &cell in &cells {
            if !ground(cell).is_some_and(|(_, flags)| cell_walkable(flags)) {
                grid.blocked.insert(cell);
            }
        }
        for &cell in &cells {
            if !grid.walkable(cell) {
                continue;
            }
            for next in [Cell::new(cell.x + 1, cell.y), Cell::new(cell.x, cell.y + 1)] {
                if !grid.walkable(next) {
                    continue;
                }
                let (Some(a), Some(b)) = (ground(cell), ground(next)) else {
                    continue;
                };
                if !cells_join(a, b) {
                    grid.walls.insert(wall_key(cell, next));
                }
            }
            let edge = cell.x == 0
                || cell.y == 0
                || cell.x == width as i32 - 1
                || cell.y == height as i32 - 1;
            if edge {
                grid.exits.insert(cell);
            }
        }
        grid
    }

    /// True when a wall stands between the next-door cells `a` and `b`.
    pub fn walled(&self, a: Cell, b: Cell) -> bool {
        !self.walls.is_empty() && self.walls.contains(&wall_key(a, b))
    }

    /// The world cell under grid cell `cell`, on real ground.
    pub fn world_cell(&self, cell: Cell) -> Option<WorldCell> {
        self.origin
            .map(|origin| WorldCell::new(origin.x + cell.x, origin.y + cell.y))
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
        let walkable = self.walkable_table();
        let mut best: Vec<u32> = vec![u32::MAX; size];
        let mut open = BinaryHeap::new();
        best[self.index(from)] = 0;
        open.push(Reverse((0u32, from.x, from.y)));
        while let Some(Reverse((cost, x, y))) = open.pop() {
            let cell = Cell::new(x, y);
            if best[self.index(cell)] < cost {
                continue;
            }
            for (next, step) in self.steps_with(cell, &walkable) {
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
    /// with no step across a wall and no diagonal that cuts a blocked or
    /// walled corner.
    /// `walkable` says which cells can be stood on: a search reads it from a
    /// table it makes once ([`Self::walkable_table`]).
    fn steps_with<'a>(
        &'a self,
        cell: Cell,
        walkable: impl Fn(Cell) -> bool + 'a,
    ) -> impl Iterator<Item = (Cell, u32)> + 'a {
        DIRECTIONS.iter().filter_map(move |&(dx, dy)| {
            let next = Cell::new(cell.x + dx, cell.y + dy);
            if !walkable(next) {
                return None;
            }
            let diagonal = dx != 0 && dy != 0;
            if !diagonal && self.walled(cell, next) {
                return None;
            }
            if diagonal {
                let across = Cell::new(cell.x + dx, cell.y);
                let down = Cell::new(cell.x, cell.y + dy);
                if !walkable(across) || !walkable(down) {
                    return None;
                }
                // The same rule for walls as for blocked corners: none of
                // the four edges round the corner may be walled.
                if self.walled(cell, across)
                    || self.walled(cell, down)
                    || self.walled(across, next)
                    || self.walled(down, next)
                {
                    return None;
                }
            }
            Some((next, if diagonal { DIAGONAL_COST } else { STEP_COST }))
        })
    }

    /// Whether each cell is walkable, as a flat table by [`Self::index`],
    /// and a test that reads it.
    fn walkable_table(&self) -> impl Fn(Cell) -> bool + '_ {
        let table: Vec<bool> = (0..self.height as i32)
            .flat_map(|y| (0..self.width as i32).map(move |x| Cell::new(x, y)))
            .map(|cell| !self.blocked.contains(&cell))
            .collect();
        move |cell| self.in_bounds(cell) && table[self.index(cell)]
    }

    /// The index of an in-bounds cell in a flat table of the grid.
    fn index(&self, cell: Cell) -> usize {
        cell.y as usize * self.width as usize + cell.x as usize
    }

    /// Every path [`FightGrid::path`] would find from `from`, from one
    /// search. The same Dijkstra, run to the end instead of stopping at the
    /// goal: a cell's way back is fixed once it is settled, so each path is
    /// the one `path` finds. The enemy planner asks for many paths from the
    /// same few cells.
    pub fn paths_from(&self, from: Cell) -> PathTree {
        let size = self.width as usize * self.height as usize;
        let mut came_from: Vec<Option<Cell>> = vec![None; size];
        if self.in_bounds(from) {
            let walkable = self.walkable_table();
            let mut best: Vec<u32> = vec![u32::MAX; size];
            let mut open = BinaryHeap::new();
            best[self.index(from)] = 0;
            open.push(Reverse((0u32, from.x, from.y)));
            while let Some(Reverse((cost, x, y))) = open.pop() {
                let cell = Cell::new(x, y);
                if best[self.index(cell)] < cost {
                    continue;
                }
                for (next, step) in self.steps_with(cell, &walkable) {
                    let next_cost = cost + step;
                    let i = self.index(next);
                    if next_cost < best[i] {
                        best[i] = next_cost;
                        came_from[i] = Some(cell);
                        open.push(Reverse((next_cost, next.x, next.y)));
                    }
                }
            }
        }
        PathTree { from, came_from }
    }

    fn search(&self, from: Cell, goal: impl Fn(Cell) -> bool) -> Option<(Cell, Vec<Cell>)> {
        if !self.in_bounds(from) {
            return None;
        }
        // Flat tables rather than maps: the same search, much cheaper, and
        // the planner runs it often.
        let size = self.width as usize * self.height as usize;
        let walkable = self.walkable_table();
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
            for (next, step) in self.steps_with(cell, &walkable) {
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

    /// One search from a cell finds the very path `path` finds to every
    /// other cell, ties included, round blocked cells and walls.
    #[test]
    fn a_path_tree_gives_the_same_paths_as_path() {
        let mut grid = FightGrid::open(9, 7);
        for y in 1..6 {
            grid.blocked.insert(Cell::new(4, y));
        }
        grid.walls
            .insert(wall_key(Cell::new(6, 2), Cell::new(6, 3)));
        grid.walls
            .insert(wall_key(Cell::new(2, 4), Cell::new(3, 4)));
        let cells: Vec<Cell> = (-1..8)
            .flat_map(|y| (-1..10).map(move |x| Cell::new(x, y)))
            .collect();
        for &from in &cells {
            let tree = grid.paths_from(from);
            for &to in &cells {
                assert_eq!(
                    tree.path_to(&grid, to),
                    grid.path(from, to),
                    "{from:?} to {to:?}"
                );
            }
        }
    }

    /// On an open field a straight path is straight and a diagonal path is
    /// diagonal, and equal paths always pick the same one.
    #[test]
    fn open_paths_are_straight_and_always_the_same() {
        let grid = FightGrid::open(10, 10);
        let cases = [
            (
                "straight",
                Cell::new(3, 0),
                vec![Cell::new(1, 0), Cell::new(2, 0), Cell::new(3, 0)],
            ),
            (
                "diagonal",
                Cell::new(2, 2),
                vec![Cell::new(1, 1), Cell::new(2, 2)],
            ),
        ];
        for (name, to, expected) in cases {
            assert_eq!(grid.path(Cell::new(0, 0), to).unwrap(), expected, "{name}");
        }
        let a = grid.path(Cell::new(0, 0), Cell::new(4, 2)).unwrap();
        for _ in 0..10 {
            assert_eq!(grid.path(Cell::new(0, 0), Cell::new(4, 2)).unwrap(), a);
        }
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

    // Step 51: fights on real ground (Pixel Vista spec §5.6).

    use crate::chunk::{Chunk, BLOCKED, BRIDGE, ROAD, STAIRS, WATER};
    use crate::space::CHUNK_SIZE;

    /// One flat chunk at `coord`, at height 10, with `edit` run over each
    /// cell's (height, flags) by its place in the chunk.
    fn ground(coord: ChunkCoord, edit: impl Fn(u32, u32, &mut i16, &mut u8)) -> Chunk {
        let side = CHUNK_SIZE as u32;
        let mut heights = Vec::new();
        let mut flags = Vec::new();
        for y in 0..side {
            for x in 0..side {
                let (mut h, mut f) = (10, 0);
                edit(x, y, &mut h, &mut f);
                heights.push(h);
                flags.push(f);
            }
        }
        Chunk::from_layers(coord, heights, flags)
    }

    /// A ledge: every cell with x >= 5 stands three steps higher.
    fn ledge(x: u32, _y: u32, h: &mut i16, _f: &mut u8) {
        if x >= 5 {
            *h = 13;
        }
    }

    #[test]
    fn a_ledge_refuses_a_step_across_its_wall() {
        let chunk = ground(ChunkCoord::new(0, 0), ledge);
        let grid = FightGrid::from_ground(WorldCell::new(0, 0), 10, 6, &[chunk]);
        // Both sides are standing room: a ledge is edges, not cells.
        assert!(grid.walkable(Cell::new(4, 2)) && grid.walkable(Cell::new(5, 2)));
        assert!(grid.walled(Cell::new(4, 2), Cell::new(5, 2)));
        assert!(grid.walled(Cell::new(5, 2), Cell::new(4, 2)));
        assert_eq!(grid.walls.len(), 6);
        // No way up: the wall runs the grid's whole height.
        assert_eq!(grid.path(Cell::new(4, 2), Cell::new(5, 2)), None);
        assert!(grid
            .costs_from(Cell::new(0, 0), u32::MAX)
            .keys()
            .all(|cell| cell.x < 5));
        // Each side is still a field of its own.
        assert!(grid.path(Cell::new(0, 0), Cell::new(4, 5)).is_some());
        assert!(grid.path(Cell::new(5, 0), Cell::new(9, 5)).is_some());
    }

    #[test]
    fn a_step_or_stairs_is_no_wall() {
        let chunk = ground(ChunkCoord::new(0, 0), |x, y, h, f| {
            if x >= 5 {
                *h = 13;
            }
            if x == 6 {
                *h = 12;
            }
            if (x == 4 || x == 5) && y == 3 {
                *f |= STAIRS;
            }
        });
        let grid = FightGrid::from_ground(WorldCell::new(0, 0), 10, 6, &[chunk]);
        // One step (13 to 12) joins; the stairs row crosses the ledge.
        assert!(!grid.walled(Cell::new(5, 0), Cell::new(6, 0)));
        assert!(!grid.walled(Cell::new(4, 3), Cell::new(5, 3)));
        assert!(grid.walled(Cell::new(4, 2), Cell::new(5, 2)));
        let path = grid.path(Cell::new(4, 2), Cell::new(5, 2)).unwrap();
        assert!(path.contains(&Cell::new(4, 3)) && path.contains(&Cell::new(5, 3)));
    }

    #[test]
    fn a_diagonal_may_not_cut_a_walled_corner() {
        let mut grid = FightGrid::open(4, 4);
        let (from, to) = (Cell::new(1, 1), Cell::new(2, 2));
        assert_eq!(grid.path(from, to), Some(vec![to]));
        for (a, b) in [
            (from, Cell::new(2, 1)),
            (from, Cell::new(1, 2)),
            (Cell::new(2, 1), to),
            (Cell::new(1, 2), to),
        ] {
            grid.walls = BTreeSet::from([wall_key(b, a)]);
            let path = grid.path(from, to).unwrap();
            assert_eq!(path.len(), 2, "a wall between {a:?} and {b:?}");
            assert_ne!(path, vec![to]);
        }
    }

    /// Water, blocked ground and a missing chunk are blocked, but a bridge is
    /// not.
    #[test]
    fn water_and_blocked_ground_are_blocked_but_a_bridge_is_not() {
        let chunk = ground(ChunkCoord::new(0, 0), |x, y, _h, f| match (x, y) {
            (1, 1) => *f |= BLOCKED,
            (2, 1) => *f |= WATER,
            (3, 1) => *f |= WATER | ROAD | BRIDGE,
            _ => {}
        });
        let grid = FightGrid::from_ground(WorldCell::new(0, 0), 5, 3, &[chunk]);
        assert_eq!(
            grid.blocked,
            BTreeSet::from([Cell::new(1, 1), Cell::new(2, 1)])
        );
        assert!(grid.walkable(Cell::new(3, 1)));
        assert!(grid.walls.is_empty());

        // A missing chunk is blocked ground.
        let chunk = ground(ChunkCoord::new(0, 0), |_, _, _, _| {});
        let grid = FightGrid::from_ground(WorldCell::new(30, 0), 4, 2, &[chunk]);
        assert_eq!(
            grid.blocked,
            BTreeSet::from([
                Cell::new(2, 0),
                Cell::new(3, 0),
                Cell::new(2, 1),
                Cell::new(3, 1)
            ])
        );
    }

    #[test]
    fn a_fight_spans_chunks_from_its_world_origin() {
        // The grid starts two cells left of a chunk edge and one row above
        // it, so it reads four chunks; the ledge is the right-hand chunks.
        let chunks = [
            ground(ChunkCoord::new(-1, -1), |_, _, _, _| {}),
            ground(ChunkCoord::new(0, -1), |_, _, h, _| *h = 14),
            ground(ChunkCoord::new(-1, 0), |_, _, _, _| {}),
            ground(ChunkCoord::new(0, 0), |_, _, h, _| *h = 14),
        ];
        let origin = WorldCell::new(-2, -1);
        let grid = FightGrid::from_ground(origin, 6, 4, &chunks);
        assert_eq!(grid.origin, Some(origin));
        assert_eq!(grid.world_cell(Cell::new(2, 1)), Some(WorldCell::new(0, 0)));
        assert!(grid.blocked.is_empty());
        let expected: BTreeSet<_> = (0..4).map(|y| (Cell::new(1, y), Cell::new(2, y))).collect();
        assert_eq!(grid.walls, expected);
    }

    #[test]
    fn exits_are_the_walkable_edge() {
        let chunk = ground(ChunkCoord::new(0, 0), |x, y, _h, f| {
            if (x, y) == (0, 1) {
                *f |= BLOCKED;
            }
        });
        let grid = FightGrid::from_ground(WorldCell::new(0, 0), 4, 3, &[chunk]);
        // The 4 x 3 rectangle's ring is 10 cells; one is blocked.
        assert_eq!(grid.exits.len(), 9);
        assert!(!grid.exits.contains(&Cell::new(0, 1)));
        assert!(!grid.exits.contains(&Cell::new(1, 1)));
    }

    #[test]
    fn an_open_field_reads_and_writes_as_before() {
        let grid = FightGrid::open(3, 2);
        let text = ron::to_string(&grid).unwrap();
        assert!(
            !text.contains("walls") && !text.contains("origin"),
            "{text}"
        );
        let old = "(width: 3, height: 2, blocked: [], exits: [])";
        let read: FightGrid = ron::from_str(old).unwrap();
        assert_eq!(read, grid);

        let chunk = ground(ChunkCoord::new(0, 0), ledge);
        let on_ground = FightGrid::from_ground(WorldCell::new(0, 0), 8, 2, &[chunk]);
        let text = ron::to_string(&on_ground).unwrap();
        let back: FightGrid = ron::from_str(&text).unwrap();
        assert_eq!(back, on_ground);
    }
}
