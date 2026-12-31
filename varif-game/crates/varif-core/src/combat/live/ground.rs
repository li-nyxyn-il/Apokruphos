//! Places and directions between cells, and the ground bodies move on.

use crate::chunk::{cells_join, BLOCKED};
use crate::space::WorldCell;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// The side of a cell in the units of a [`Spot`].
pub const CELL: i64 = 1024;

/// A place on the ground, in 1024ths of a cell. Whole numbers, so that a
/// fight plays the same on every machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Spot {
    pub x: i64,
    pub y: i64,
}

impl Spot {
    /// The middle of a cell.
    pub fn middle(cell: WorldCell) -> Spot {
        Spot {
            x: i64::from(cell.x) * CELL + CELL / 2,
            y: i64::from(cell.y) * CELL + CELL / 2,
        }
    }

    pub fn cell(self) -> WorldCell {
        WorldCell::new(
            self.x.div_euclid(CELL) as i32,
            self.y.div_euclid(CELL) as i32,
        )
    }

    pub fn distance(self, other: Spot) -> i64 {
        let (x, y) = (other.x - self.x, other.y - self.y);
        (x * x + y * y).isqrt()
    }

    /// The place `far` from here along `way`.
    pub fn along(self, way: Way, far: i64) -> Spot {
        Spot {
            x: self.x + i64::from(way.x) * far / CELL,
            y: self.y + i64::from(way.y) * far / CELL,
        }
    }
}

/// A direction: a vector 1024 long.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Way {
    pub x: i32,
    pub y: i32,
}

impl Way {
    pub const EAST: Way = Way { x: 1024, y: 0 };

    /// The direction of a vector, if it has one.
    pub fn of(x: i64, y: i64) -> Option<Way> {
        let long = (x * x + y * y).isqrt();
        (long > 0).then(|| Way {
            x: (x * CELL / long) as i32,
            y: (y * CELL / long) as i32,
        })
    }

    pub fn between(from: Spot, to: Spot) -> Option<Way> {
        Way::of(to.x - from.x, to.y - from.y)
    }

    /// 1024 times the cosine of the angle between the two.
    pub fn dot(self, other: Way) -> i64 {
        (i64::from(self.x) * i64::from(other.x) + i64::from(self.y) * i64::from(other.y)) / CELL
    }

    /// Turned an eighth of a circle `eighths` times.
    pub fn turned(self, eighths: i32) -> Way {
        const HALF_ROOT: i64 = 724;
        let (mut x, mut y) = (i64::from(self.x), i64::from(self.y));
        for _ in 0..eighths.rem_euclid(8) {
            (x, y) = ((x - y) * HALF_ROOT / CELL, (x + y) * HALF_ROOT / CELL);
        }
        Way::of(x, y).unwrap_or(self)
    }

    /// Whether `other` is within `degrees`, at most 90, of this way. The
    /// cosine is Bhaskara's, whole numbers and good to a hundredth.
    pub fn covers(self, other: Way, degrees: u32) -> bool {
        let square = i64::from(degrees.min(90)).pow(2);
        self.dot(other) >= CELL * (32_400 - 4 * square) / (32_400 + square)
    }
}

/// The ground of a fight, cell by cell.
pub trait Footing {
    /// A cell's height in steps and its flags, as [`crate::chunk::Chunk::cell`]
    /// has them. `None` where there is no ground.
    fn at(&self, cell: WorldCell) -> Option<(i16, u8)>;
}

/// Whether someone can step from `a` to the next-door cell `b`. Someone who
/// stands in a prop's own cell can always step out of it.
pub(super) fn joins(ground: &dyn Footing, a: WorldCell, b: WorldCell) -> bool {
    let (Some((height, flags)), Some(to)) = (ground.at(a), ground.at(b)) else {
        return false;
    };
    cells_join((height, flags & !BLOCKED), to)
}

/// How near its edge a body can stand to a cell it cannot enter.
const MARGIN: i64 = 160;

/// Where a body at `from` ends up that means to go by `(x, y)`, less than a
/// cell: it slides along what it cannot pass.
pub(super) fn slide(ground: &dyn Footing, from: Spot, x: i64, y: i64) -> Spot {
    let mut at = from;
    for (dx, dy) in [(x, 0), (0, y)] {
        if dx == 0 && dy == 0 {
            continue;
        }
        let to = Spot {
            x: at.x + dx,
            y: at.y + dy,
        };
        // Kept a margin off a wall, so nobody stands with an arm in it.
        let ahead = Spot {
            x: to.x + dx.signum() * MARGIN,
            y: to.y + dy.signum() * MARGIN,
        };
        let here = at.cell();
        if ahead.cell() == here || joins(ground, here, ahead.cell()) {
            at = to;
        }
    }
    at
}

/// The cells from `from` to `to` in a straight line, leaving out the first.
fn cells_between(from: Spot, to: Spot) -> impl Iterator<Item = WorldCell> {
    let parts = (from.distance(to) / (CELL / 4)).max(1);
    let mut last = from.cell();
    (1..=parts).filter_map(move |i| {
        let cell = Spot {
            x: from.x + (to.x - from.x) * i / parts,
            y: from.y + (to.y - from.y) * i / parts,
        }
        .cell();
        (std::mem::replace(&mut last, cell) != cell).then_some(cell)
    })
}

/// Whether someone can walk from `from` to `to` in a straight line.
pub(super) fn walks_straight(ground: &dyn Footing, from: Spot, to: Spot) -> bool {
    let mut here = from.cell();
    cells_between(from, to).all(|cell| {
        let corner = WorldCell::new(cell.x, here.y);
        let other = WorldCell::new(here.x, cell.y);
        let ok = if corner == here || corner == cell {
            joins(ground, here, cell)
        } else {
            [corner, other]
                .iter()
                .all(|&by| joins(ground, here, by) && joins(ground, by, cell))
        };
        here = cell;
        ok
    })
}

/// Whether an arrow has a clear way from `from` to `to`: nothing solid
/// stands between them.
pub(super) fn sees(ground: &dyn Footing, from: Spot, to: Spot) -> bool {
    let end = to.cell();
    cells_between(from, to).all(|cell| cell == end || !solid(ground, cell))
}

/// Whether what stands on `cell` stops an arrow.
pub(super) fn solid(ground: &dyn Footing, cell: WorldCell) -> bool {
    ground
        .at(cell)
        .is_none_or(|(_, flags)| flags & BLOCKED != 0)
}

/// How far around a body its way round something is looked for, in cells.
const LOOK: i32 = 24;

/// Every cell that can be walked to from `from` within [`LOOK`], nearest
/// first by steps, each with the one before it.
pub(crate) struct Reach {
    from: WorldCell,
    /// The order the cells were found in, with the index of the one before.
    pub(crate) cells: Vec<(WorldCell, usize)>,
}

impl Reach {
    /// Looks until `until` is found, or everywhere when it is `None`.
    pub(crate) fn around(ground: &dyn Footing, from: WorldCell, until: Option<WorldCell>) -> Reach {
        let side = 2 * LOOK + 1;
        let index = |cell: WorldCell| {
            let (x, y) = (cell.x - from.x + LOOK, cell.y - from.y + LOOK);
            ((0..side).contains(&x) && (0..side).contains(&y)).then(|| (y * side + x) as usize)
        };
        let mut found = vec![false; (side * side) as usize];
        found[index(from).expect("the middle")] = true;
        let mut cells = vec![(from, 0)];
        let mut next = VecDeque::from([0]);
        while let Some(at) = next.pop_front() {
            let here = cells[at].0;
            if Some(here) == until {
                break;
            }
            for (dx, dy) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
                let to = here.offset(dx, dy);
                let Some(i) = index(to).filter(|&i| !found[i]) else {
                    continue;
                };
                if joins(ground, here, to) {
                    found[i] = true;
                    next.push_back(cells.len());
                    cells.push((to, at));
                }
            }
        }
        Reach { from, cells }
    }

    /// The found cell nearest `to`, by the straight distance.
    pub(crate) fn nearest(&self, to: Spot) -> usize {
        (0..self.cells.len())
            .min_by_key(|&i| Spot::middle(self.cells[i].0).distance(to))
            .expect("the first cell is always there")
    }

    /// The cells from the first to the `end`th found, both included.
    fn path(&self, mut end: usize) -> Vec<WorldCell> {
        let mut path = vec![self.cells[end].0];
        while self.cells[end].0 != self.from {
            end = self.cells[end].1;
            path.push(self.cells[end].0);
        }
        path.reverse();
        path
    }
}

/// Where someone at `from` should head to get to `to`: `to` itself when the
/// way is straight, else the last place on the way round that is.
pub(super) fn heading(ground: &dyn Footing, from: Spot, to: Spot) -> Spot {
    if walks_straight(ground, from, to) {
        return to;
    }
    let reach = Reach::around(ground, from.cell(), Some(to.cell()));
    let path = reach.path(reach.nearest(to));
    let straight = path
        .iter()
        .skip(1)
        .map(|&cell| Spot::middle(cell))
        .take_while(|&spot| walks_straight(ground, from, spot))
        .last();
    // Hard against a corner nothing is straight: to the middle of the next
    // cell, which slides it off.
    straight
        .or_else(|| path.get(1).map(|&cell| Spot::middle(cell)))
        .unwrap_or(from)
}
