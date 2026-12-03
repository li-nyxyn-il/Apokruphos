//! HPA\*: the grid cut into blocks, a small graph of the block entrances,
//! and a search over that graph refined back into cells.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use super::{search, walk, Area, NavGrid, NavPath};
use crate::knowledge::MapCell;

/// Which border cells become entrances of the block graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entrances {
    /// Every border cell with an open edge into the next block. A route
    /// then costs exactly what [`super::astar`] finds, at the price of many
    /// stored costs per block.
    EveryCell,
    /// Classic HPA\*: each run of open edges along a block side gets one
    /// transition in its middle, or one at each end when the run is
    /// [`LONG_RUN`] or longer. Never cheaper than A\* and it reaches the
    /// same places, with far fewer stored costs.
    Sparse,
}

/// A run of open border edges this long gets a transition at each end
/// (Botea et al.'s threshold).
pub const LONG_RUN: usize = 6;

/// One edge of the block graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Link {
    to: usize,
    minutes: u64,
    /// A walk inside one block, rather than a single step between blocks.
    inside: bool,
}

/// A grid cut into blocks, with the cost between each pair of entrances of
/// a block worked out in advance. Built from one grid; build again when the
/// grid changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hierarchy {
    grid: NavGrid,
    block: u32,
    /// The entrance cells, in cell index order.
    nodes: Vec<MapCell>,
    /// The entrances of each block, by block index.
    block_nodes: Vec<Vec<usize>>,
    /// The graph's edges out of each entrance.
    links: Vec<Vec<Link>>,
}

/// One node of the search over the block graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Reached from the start by a walk inside its block.
    FromStart,
    /// Reached along a link from another entrance.
    Link { from: usize, inside: bool },
}

impl Hierarchy {
    /// Cuts `grid` into blocks of `block` cells on a side (those on the last
    /// row and column may be smaller), finds the entrances and the costs
    /// between them.
    ///
    /// # Panics
    /// When `block` is 0.
    pub fn new(grid: NavGrid, block: u32, entrances: Entrances) -> Hierarchy {
        assert!(block > 0, "a block needs at least one cell on a side");
        let transitions = transitions(&grid, block, entrances);
        let mut cells: Vec<usize> = transitions.iter().flat_map(|&(a, b)| [a, b]).collect();
        cells.sort_unstable();
        cells.dedup();
        let node_of: BTreeMap<usize, usize> = cells
            .iter()
            .enumerate()
            .map(|(node, &cell)| (cell, node))
            .collect();
        let nodes: Vec<MapCell> = cells.iter().map(|&cell| grid.cell_at(cell)).collect();

        let mut links: Vec<Vec<Link>> = vec![Vec::new(); nodes.len()];
        for &(a, b) in &transitions {
            for (from, to) in [(a, b), (b, a)] {
                let minutes = grid
                    .step_cost(grid.cell_at(from), grid.cell_at(to))
                    .expect("a transition is an open step both ways");
                links[node_of[&from]].push(Link {
                    to: node_of[&to],
                    minutes,
                    inside: false,
                });
            }
        }

        let mut hierarchy = Hierarchy {
            grid,
            block,
            nodes,
            block_nodes: Vec::new(),
            links,
        };
        let mut block_nodes = vec![Vec::new(); hierarchy.block_count()];
        for (node, &cell) in hierarchy.nodes.iter().enumerate() {
            block_nodes[hierarchy.block_of(cell)].push(node);
        }
        for (index, members) in block_nodes.iter().enumerate() {
            let area = hierarchy.block_area(index);
            for &node in members {
                let found = search(&hierarchy.grid, area, hierarchy.nodes[node], None, false);
                for &other in members.iter().filter(|&&other| other != node) {
                    if let Some(minutes) = found.minutes_to(&hierarchy.grid, hierarchy.nodes[other])
                    {
                        hierarchy.links[node].push(Link {
                            to: other,
                            minutes,
                            inside: true,
                        });
                    }
                }
            }
        }
        hierarchy.block_nodes = block_nodes;
        hierarchy
    }

    pub fn grid(&self) -> &NavGrid {
        &self.grid
    }

    /// How many cells are entrances of the block graph.
    pub fn entrances(&self) -> usize {
        self.nodes.len()
    }

    fn blocks_across(&self) -> usize {
        self.grid.width().div_ceil(self.block) as usize
    }

    fn block_count(&self) -> usize {
        self.blocks_across() * self.grid.height().div_ceil(self.block) as usize
    }

    /// The block a cell on the grid is in.
    fn block_of(&self, cell: MapCell) -> usize {
        let (x, y) = (cell.x as u32 / self.block, cell.y as u32 / self.block);
        y as usize * self.blocks_across() + x as usize
    }

    fn block_area(&self, index: usize) -> Area {
        let across = self.blocks_across();
        let (x, y) = (
            (index % across) as u32 * self.block,
            (index / across) as u32 * self.block,
        );
        Area::new(
            x,
            y,
            self.block.min(self.grid.width() - x),
            self.block.min(self.grid.height() - y),
        )
    }

    /// The cheapest route from `from` to `to` the block graph finds. With
    /// [`Entrances::EveryCell`] it costs what [`super::astar`] finds.
    /// `None` when either end is off the grid or blocked, or nothing joins
    /// them.
    pub fn path(&self, from: MapCell, to: MapCell) -> Option<NavPath> {
        let grid = &self.grid;
        if !grid.passable(from) || !grid.passable(to) {
            return None;
        }
        if from == to {
            return Some(NavPath {
                cells: vec![from],
                minutes: 0,
            });
        }
        let (start_block, goal_block) = (self.block_of(from), self.block_of(to));
        let out_of_start = search(grid, self.block_area(start_block), from, None, false);
        let direct = if start_block == goal_block {
            out_of_start.minutes_to(grid, to)
        } else {
            None
        };
        if start_block == goal_block && self.block_nodes[start_block].is_empty() {
            let minutes = direct?;
            let cells = out_of_start.path_to(grid, to)?;
            return Some(NavPath { cells, minutes });
        }
        let into_goal = search(grid, self.block_area(goal_block), to, None, true);
        let mut to_goal: Vec<(usize, u64)> = self.block_nodes[goal_block]
            .iter()
            .filter_map(|&node| {
                into_goal
                    .minutes_to(grid, self.nodes[node])
                    .map(|minutes| (node, minutes))
            })
            .collect();
        to_goal.sort_unstable_by_key(|&(node, _)| node);

        // Entrances are 0..n; the goal is n. The start is not a node: its
        // walks to its block's entrances seed the search.
        let goal = self.nodes.len();
        let cell_of = |node: usize| if node == goal { to } else { self.nodes[node] };
        let mut frontier = Frontier::new(goal + 1);
        let offer = |frontier: &mut Frontier, node: usize, cost: u64, step: Step| {
            let cell = cell_of(node);
            let key = grid.index(cell).expect("nodes are on the grid");
            frontier.offer(node, cost, step, grid.estimate(cell, to), key);
        };
        if let Some(cost) = direct {
            offer(&mut frontier, goal, cost, Step::FromStart);
        }
        for &node in &self.block_nodes[start_block] {
            if let Some(cost) = out_of_start.minutes_to(grid, self.nodes[node]) {
                offer(&mut frontier, node, cost, Step::FromStart);
            }
        }
        while let Some(node) = frontier.settle_next() {
            if node == goal {
                break;
            }
            let here = frontier.minutes[node];
            for link in &self.links[node] {
                let step = Step::Link {
                    from: node,
                    inside: link.inside,
                };
                offer(&mut frontier, link.to, here + link.minutes, step);
            }
            if let Ok(idx) = to_goal.binary_search_by_key(&node, |&(n, _)| n) {
                let last = to_goal[idx].1;
                let step = Step::Link {
                    from: node,
                    inside: true,
                };
                offer(&mut frontier, goal, here + last, step);
            }
        }
        if !frontier.settled[goal] {
            return None;
        }
        let total = frontier.minutes[goal];

        // Back from the goal to the start, one leg at a time.
        let mut legs = Vec::new();
        let mut node = goal;
        loop {
            match frontier.reached[node].expect("every settled node was reached") {
                Step::FromStart => {
                    legs.push((from, cell_of(node), true));
                    break;
                }
                Step::Link {
                    from: before,
                    inside,
                } => {
                    legs.push((self.nodes[before], cell_of(node), inside));
                    node = before;
                }
            }
        }
        let mut cells = vec![from];
        let leg_count = legs.len();
        for (i, &(a, b, inside)) in legs.iter().rev().enumerate() {
            if inside {
                if i == 0 && a == from {
                    let leg = out_of_start
                        .path_to(grid, b)
                        .expect("the block graph only holds walks it found");
                    cells.extend_from_slice(&leg[1..]);
                } else if i + 1 == leg_count && b == to {
                    let leg = into_goal
                        .path_from(grid, a)
                        .expect("the block graph only holds walks it found");
                    cells.extend_from_slice(&leg[1..]);
                } else {
                    let area = self.block_area(self.block_of(a));
                    let leg =
                        walk(grid, area, a, b).expect("the block graph only holds walks it found");
                    cells.extend_from_slice(&leg.cells[1..]);
                }
            } else {
                cells.push(b);
            }
        }
        Some(NavPath {
            cells,
            minutes: total,
        })
    }
}

/// The search over the block graph: the cheapest minutes found to each
/// node, how each was reached, and the nodes still to settle. Ties go to the
/// lowest cell index.
struct Frontier {
    minutes: Vec<u64>,
    reached: Vec<Option<Step>>,
    settled: Vec<bool>,
    open: BinaryHeap<Reverse<(u64, usize, usize)>>,
}

impl Frontier {
    fn new(nodes: usize) -> Frontier {
        Frontier {
            minutes: vec![u64::MAX; nodes],
            reached: vec![None; nodes],
            settled: vec![false; nodes],
            open: BinaryHeap::new(),
        }
    }

    /// Records `cost` to `node` when it is cheaper than what was found.
    fn offer(&mut self, node: usize, cost: u64, step: Step, estimate: u64, key: usize) {
        if cost < self.minutes[node] {
            self.minutes[node] = cost;
            self.reached[node] = Some(step);
            self.open.push(Reverse((cost + estimate, key, node)));
        }
    }

    /// Settles and returns the next node, cheapest estimate first.
    fn settle_next(&mut self) -> Option<usize> {
        while let Some(Reverse((_, _, node))) = self.open.pop() {
            if !self.settled[node] {
                self.settled[node] = true;
                return Some(node);
            }
        }
        None
    }
}

/// The open steps between blocks that become links of the graph, as pairs
/// of grid indices (the cell on the lower side first).
fn transitions(grid: &NavGrid, block: u32, entrances: Entrances) -> Vec<(usize, usize)> {
    let (width, height) = (grid.width(), grid.height());
    let mut chosen = Vec::new();
    let mut side = |cells: Vec<(MapCell, MapCell)>| {
        let open: Vec<bool> = cells
            .iter()
            .map(|&(a, b)| grid.step_cost(a, b).is_some())
            .collect();
        let mut start = 0;
        while start < cells.len() {
            if !open[start] {
                start += 1;
                continue;
            }
            let end = (start..cells.len())
                .find(|&i| !open[i])
                .unwrap_or(cells.len());
            let run = &cells[start..end];
            let picked: Vec<&(MapCell, MapCell)> = match entrances {
                Entrances::EveryCell => run.iter().collect(),
                Entrances::Sparse if run.len() >= LONG_RUN => vec![&run[0], &run[run.len() - 1]],
                Entrances::Sparse => vec![&run[run.len() / 2]],
            };
            for &(a, b) in picked {
                let index = |cell| grid.index(cell).expect("border cells are on the grid");
                chosen.push((index(a), index(b)));
            }
            start = end;
        }
    };
    // Sides between blocks side by side, column by column, top to bottom.
    for x in (block..width).step_by(block as usize) {
        for top in (0..height).step_by(block as usize) {
            let rows = top..(top + block).min(height);
            side(
                rows.map(|y| {
                    let y = y as i32;
                    (MapCell::new(x as i32 - 1, y), MapCell::new(x as i32, y))
                })
                .collect(),
            );
        }
    }
    // Sides between blocks one above the other, row by row, left to right.
    for y in (block..height).step_by(block as usize) {
        for left in (0..width).step_by(block as usize) {
            let columns = left..(left + block).min(width);
            side(
                columns
                    .map(|x| {
                        let x = x as i32;
                        (MapCell::new(x, y as i32 - 1), MapCell::new(x, y as i32))
                    })
                    .collect(),
            );
        }
    }
    chosen
}
