//! Roads in chunks (C2 step 30): each road's shape laid onto the world grid
//! as road cells.
//!
//! A road's line runs through the world cells of its shape
//! ([`RoadData::shape`]), each point the centre of its map cell, except that
//! an end at a place with a town grid starts at the gate the road comes in
//! by ([`Place::gate_for`]) and leaves it straight out through the town
//! stamp's apron (step 31, [`GATE_EXIT`]) before it turns toward its shape. The line is laid one cell wide: a cell is a
//! road cell when the line touches its square, edges and corners included
//! (a "supercover" line). Such a line always joins each road cell to the
//! next by a shared edge, so the road can be walked cell by cell, across
//! chunk borders and from one segment into the next. Like the ground, road
//! cells are worked out from world coordinates alone, so every chunk agrees
//! with its neighbours.
//!
//! Road cells are always walkable. Where two road cells side by side differ
//! by more than a step, both are marked [`STAIRS`] (a graded ramp or
//! switchback, which joins next-door cells whatever the step, as a town's
//! ramp cell does). Where a road crosses water, its cells are a [`BRIDGE`],
//! the default crossing (Casimir, 10 Dec 2026: a bridge by default,
//! `ASSUMPTION`; kinds and fords are set later in the road tool).
//!
//! Positions are counted in half cells, so a cell's centre (`2x + 1`) and
//! the edges of its square (`2x` and `2x + 2`) are all whole numbers.

use crate::chunk::{Chunk, BRIDGE, ROAD, STAIRS, WATER};
use crate::data::{RoadData, WorldFile};
use crate::knowledge::MapCell;
use crate::maps::WorldMaps;
use crate::space::{map_cell_centre, ChunkCoord, WorldCell, CHUNK_SIZE};
use crate::world::Place;

/// One road's line in the world: its two ends' place keys and its points,
/// from `from` to `to`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadLine {
    pub from: String,
    pub to: String,
    pub points: Vec<WorldCell>,
}

impl RoadLine {
    /// The line of a road: the one drawn by hand in the world editor, or else
    /// its shape's, or `None` for a road with neither.
    /// Each end at a place with a town grid and a gate is moved onto the
    /// gate cell that the road comes in by.
    pub fn of(road: &RoadData, file: &WorldFile) -> Option<RoadLine> {
        let mut points: Vec<WorldCell> = if road.line.len() >= 2 {
            road.line
                .iter()
                .map(|&(x, y)| WorldCell::new(x, y))
                .collect()
        } else if road.shape.len() >= 2 {
            road.shape
                .iter()
                .map(|&(x, y)| map_cell_centre(MapCell::new(x, y)))
                .collect()
        } else {
            return None;
        };
        if let Some((gate, exit)) = gate_exit(file, &road.from, &road.to) {
            points[0] = exit;
            points.insert(0, gate);
        }
        if let Some((gate, exit)) = gate_exit(file, &road.to, &road.from) {
            *points.last_mut().expect("two points at least") = exit;
            points.push(gate);
        }
        points.dedup();
        Some(RoadLine {
            from: road.from.clone(),
            to: road.to.clone(),
            points,
        })
    }

    /// The line's first point: its `from` end.
    pub fn start(&self) -> WorldCell {
        self.points[0]
    }

    /// The line's last point: its `to` end.
    pub fn end(&self) -> WorldCell {
        *self.points.last().expect("a line has points")
    }

    fn segments(&self) -> impl Iterator<Item = Segment> + '_ {
        self.points
            .windows(2)
            .map(|pair| Segment::new(pair[0], pair[1]))
    }

    /// True when the line touches this cell's square: it is one of the
    /// road's own cells.
    pub fn touches(&self, cell: WorldCell) -> bool {
        self.segments().any(|s| s.touches(cell))
    }

    /// Every road cell of the line, segment by segment, column by column.
    /// A cell where two segments meet is listed by both.
    pub fn cells(&self) -> Vec<WorldCell> {
        let mut cells = Vec::new();
        for segment in self.segments() {
            for x in segment.columns() {
                if let Some((lo, hi)) = segment.rows_in_column(x) {
                    cells.extend((lo..=hi).map(|y| WorldCell::new(x, y)));
                }
            }
        }
        cells
    }
}

/// The world cell of the gate that a road from `place` toward `other` comes
/// in by, when `place` has a town grid and a gate on it.
pub fn gate_cell(file: &WorldFile, place: &str, other: &str) -> Option<WorldCell> {
    let place: &Place = file.places.iter().find(|p| p.key == place)?;
    let grid = file.towns.iter().find(|t| t.place == place.key)?;
    let gate = place.gate_for(Some(other))?;
    let cell = grid.site_cell(&place.site(gate)?.key)?;
    Some(grid.world_cell(cell))
}

/// How far a road runs straight out of a town's gate before it turns toward
/// the next point of its shape, in cells: through the town stamp's apron
/// ([`crate::stamp::APRON`]) and one cell past it, so that a road never
/// cuts back across the town it leaves.
pub const GATE_EXIT: i32 = crate::stamp::APRON + 1;

/// The gate cell a road from `place` toward `other` comes in by, and the
/// cell [`GATE_EXIT`] cells straight out from it, away from the side of the
/// town grid the gate stands on. A gate inside the grid, on no side, has
/// its exit on itself.
pub fn gate_exit(file: &WorldFile, place: &str, other: &str) -> Option<(WorldCell, WorldCell)> {
    let gate = gate_cell(file, place, other)?;
    let grid = file.towns.iter().find(|t| t.place == place)?;
    let local = (gate.x - grid.origin.0, gate.y - grid.origin.1);
    let (w, d) = (grid.width() as i32, grid.depth() as i32);
    let out = if local.0 == 0 {
        (-1, 0)
    } else if local.0 == w - 1 {
        (1, 0)
    } else if local.1 == 0 {
        (0, -1)
    } else if local.1 == d - 1 {
        (0, 1)
    } else {
        (0, 0)
    };
    Some((gate, gate.offset(out.0 * GATE_EXIT, out.1 * GATE_EXIT)))
}

/// Where a hand-drawn road's line begins or ends at `place`, on its way to
/// or from `other`: straight out of the gate it uses, where the place has a
/// town, or else the middle of the place's spot on the strategic map.
pub fn road_end(
    file: &WorldFile,
    place: &str,
    other: &str,
    spot: Option<(i32, i32)>,
) -> Option<WorldCell> {
    gate_exit(file, place, other)
        .map(|(_, exit)| exit)
        .or_else(|| spot.map(|(x, y)| map_cell_centre(MapCell::new(x, y))))
}

/// The roads of the world with shapes, laid as lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoadNet {
    pub lines: Vec<RoadLine>,
}

impl RoadNet {
    /// Every road of the world file that has a shape.
    pub fn of(file: &WorldFile) -> RoadNet {
        RoadNet {
            lines: file
                .roads
                .iter()
                .filter_map(|road| RoadLine::of(road, file))
                .collect(),
        }
    }

    /// Every road's line, in the data's order.
    pub fn lines(&self) -> &[RoadLine] {
        &self.lines
    }

    /// The line of the road between two places, either way round.
    pub fn line(&self, a: &str, b: &str) -> Option<&RoadLine> {
        self.lines
            .iter()
            .find(|l| (l.from == a && l.to == b) || (l.from == b && l.to == a))
    }

    fn segments(&self) -> impl Iterator<Item = Segment> + '_ {
        self.lines.iter().flat_map(RoadLine::segments)
    }

    /// True when a road's line touches this cell's square.
    pub fn is_road(&self, cell: WorldCell) -> bool {
        self.segments().any(|s| s.touches(cell))
    }

    /// The chunk's road cells: for each of its cells, whether it is a road
    /// cell, row by row from the top left.
    pub fn road_mask(&self, coord: ChunkCoord) -> Vec<bool> {
        let side = CHUNK_SIZE as usize;
        let mut mask = vec![false; side * side];
        let origin = coord.origin();
        let (x0, y0) = (origin.x, origin.y);
        let (x1, y1) = (x0 + CHUNK_SIZE - 1, y0 + CHUNK_SIZE - 1);
        for segment in self.segments() {
            if !segment.near(x0, y0, x1, y1) {
                continue;
            }
            for x in segment.columns().filter(|x| (x0..=x1).contains(x)) {
                if let Some((lo, hi)) = segment.rows_in_column(x) {
                    for y in lo.max(y0)..=hi.min(y1) {
                        mask[(y - y0) as usize * side + (x - x0) as usize] = true;
                    }
                }
            }
        }
        mask
    }

    /// Lays the roads onto a chunk built by [`crate::chunk::generate_chunk`]
    /// with the same seed and maps: marks its road cells [`ROAD`], those on
    /// water [`BRIDGE`], and road cells more than a step from a road cell
    /// beside them, in this chunk or the next, [`STAIRS`].
    pub fn lay(&self, chunk: &mut Chunk, seed: u64, maps: &WorldMaps) {
        self.lay_with(
            chunk,
            |cell| crate::chunk::ground_height(seed, cell, maps),
            |_| false,
        );
    }

    /// [`RoadNet::lay`] on a chunk whose heights come from `height_of`
    /// (town stamps, step 31), leaving out the road cells `skip` names (a
    /// stamp's footprint, which the stamp has replaced). A road cell next to
    /// a skipped one still gets stairs if the step between them needs it.
    pub(crate) fn lay_with(
        &self,
        chunk: &mut Chunk,
        height_of: impl Fn(WorldCell) -> i16,
        skip: impl Fn(WorldCell) -> bool,
    ) {
        let mask = self.road_mask(chunk.coord);
        let side = CHUNK_SIZE as u32;
        for y in 0..side {
            for x in 0..side {
                if !mask[(y * side + x) as usize] || skip(chunk.coord.cell(x, y)) {
                    continue;
                }
                let mut flags = ROAD;
                if chunk.flags(x, y) & WATER != 0 {
                    flags |= BRIDGE;
                }
                let here = chunk.height(x, y);
                let cell = chunk.coord.cell(x, y);
                for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    let inside = (0..side as i32).contains(&nx) && (0..side as i32).contains(&ny);
                    let (road, there) = if inside {
                        let i = (ny as u32 * side + nx as u32) as usize;
                        (mask[i], chunk.height(nx as u32, ny as u32))
                    } else {
                        let next = cell.offset(dx, dy);
                        (self.is_road(next), height_of(next))
                    };
                    if road && here.abs_diff(there) > 1 {
                        flags |= STAIRS;
                    }
                }
                chunk.add_flags(x, y, flags);
            }
        }
    }
}

/// One straight piece of a road's line, in half cells: from `a` to `b`
/// with `a` the western end (or the northern, for a north-south piece).
#[derive(Clone, Copy, Debug)]
struct Segment {
    ax: i64,
    ay: i64,
    bx: i64,
    by: i64,
}

impl Segment {
    fn new(p: WorldCell, q: WorldCell) -> Segment {
        let half = |c: WorldCell| (2 * i64::from(c.x) + 1, 2 * i64::from(c.y) + 1);
        let (mut a, mut b) = (half(p), half(q));
        if (b.0, b.1) < (a.0, a.1) {
            std::mem::swap(&mut a, &mut b);
        }
        Segment {
            ax: a.0,
            ay: a.1,
            bx: b.0,
            by: b.1,
        }
    }

    /// The columns of cells the segment passes over, west to east.
    fn columns(&self) -> std::ops::RangeInclusive<i32> {
        // The ends are cell centres (odd half cells), so each end's column
        // is the one it is the centre of.
        (((self.ax - 1) / 2) as i32)..=(((self.bx - 1) / 2) as i32)
    }

    /// The rows of the cells in column `x` whose squares the segment
    /// touches, or `None` if it does not reach the column.
    fn rows_in_column(&self, x: i32) -> Option<(i32, i32)> {
        let (left, right) = (2 * i64::from(x), 2 * i64::from(x) + 2);
        let from = left.max(self.ax);
        let to = right.min(self.bx);
        if from > to {
            return None;
        }
        // The segment's y at `from` and `to`, as fractions over `den`.
        let (num_a, num_b, den) = if self.bx == self.ax {
            (self.ay, self.by, 1)
        } else {
            let dx = self.bx - self.ax;
            let dy = self.by - self.ay;
            let at = |x: i64| self.ay * dx + (x - self.ax) * dy;
            (at(from), at(to), dx)
        };
        let (lo, hi) = (num_a.min(num_b), num_a.max(num_b));
        // A cell row y spans 2y to 2y + 2, edges included: it is touched
        // when 2y <= hi and 2y + 2 >= lo.
        let row_lo =
            (lo - 2 * den).div_euclid(2 * den) + i64::from((lo - 2 * den).rem_euclid(2 * den) != 0);
        let row_hi = hi.div_euclid(2 * den);
        Some((row_lo as i32, row_hi as i32))
    }

    /// True when the segment touches the cell's square.
    fn touches(&self, cell: WorldCell) -> bool {
        self.columns().contains(&cell.x)
            && self
                .rows_in_column(cell.x)
                .is_some_and(|(lo, hi)| (lo..=hi).contains(&cell.y))
    }

    /// True when the segment's bounding box meets the cells from `(x0, y0)`
    /// to `(x1, y1)`.
    fn near(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> bool {
        let (lo_y, hi_y) = (self.ay.min(self.by), self.ay.max(self.by));
        self.bx >= 2 * i64::from(x0)
            && self.ax <= 2 * i64::from(x1) + 2
            && hi_y >= 2 * i64::from(y0)
            && lo_y <= 2 * i64::from(y1) + 2
    }
}

/// Where a road's line crosses water: each run of its cells on water, as
/// its first and last cell along the line. Each is a bridge by default.
/// Until the river and lake layer exists, the only water is the sea (ground
/// painted at or below sea level), so on the slice route there is none.
pub fn water_crossings(line: &RoadLine, maps: &WorldMaps) -> Vec<(WorldCell, WorldCell)> {
    let mut runs = Vec::new();
    let mut run: Option<(WorldCell, WorldCell)> = None;
    for cell in line.cells() {
        let wet = crate::chunk::is_water(cell, maps);
        run = match (run, wet) {
            (None, true) => Some((cell, cell)),
            (Some((first, _)), true) => Some((first, cell)),
            (Some(done), false) => {
                runs.push(done);
                None
            }
            (None, false) => None,
        };
    }
    runs.extend(run);
    runs
}
