//! Town stamps on the generated ground (C2 step 31).
//!
//! A town grid ([`TownGrid`]) is a hand-made stamp pinned to the world at its
//! `origin`. On the generated ground (steps 29 and 30) it replaces whatever
//! was generated under its footprint, the rectangle of its cells (Bevy world
//! page, 5b, *Generating one chunk*, step 4). It sits there one of three ways
//! ([`StampMode`]):
//!
//! - **Ground**, as every real town does (Casimir, 31 Dec 2026). The town is
//!   a region of the world: the ground is the world's own, terrain edits,
//!   rivers and all, inside the footprint and round it, and the grid only
//!   says what stands on it. The edits are made on the ground of the world's
//!   own seed, so only that seed's ground is checked.
//! - **Terraced** (the default). The ground under the footprint is cut and
//!   filled to one flat base, and each cell stands its grid height above
//!   it. The base is the middle (the median) of the generated ground's
//!   heights under the footprint, so as much is cut as filled. Round the
//!   footprint an apron [`APRON`] cells wide grades back to the ground: a
//!   cell `d` cells out may stand at most `APRON + 1 - d` steps from the
//!   ground under it, so the apron falls a step a cell, a walkable ramp. If
//!   the drop is more than the apron can take, the rest is a retaining wall
//!   at the footprint's edge: a cliff.
//! - **Draped.** Each cell stands its grid height above the generated
//!   ground under it, so the slope or butte comes from the height map and
//!   the grid adds its streets, stairs, terraces and walls. The apron is
//!   left as ground.
//!
//! Inside the footprint the stamp's own layers rule: its blocked cells are
//! [`BLOCKED`], its ramp cells are [`STAIRS`] (they join next-door cells
//! whatever the step, as in a town), and only what it paints as water is
//! [`WATER`]. Road cells
//! inside a footprint are dropped: a road comes in by its gate, and leaves
//! it straight out through the apron ([`crate::road_raster::GATE_EXIT`]).
//!
//! Like the ground, a stamp's heights depend only on the seed, the maps and
//! the world file, never on which chunk asks, so chunks still agree along
//! their edges. Where two stamps' footprints or aprons overlap, the first
//! town in the world file wins.

use crate::chunk::{
    cells_join, generate_chunk_with_heights, ground_height, ground_height_coarse, Chunk, BLOCKED,
    ROAD, STAIRS, STAMP, SUB_STEPS, WATER,
};
use crate::data::WorldFile;
use crate::maps::WorldMaps;
use crate::road_raster::RoadNet;
use crate::space::{ChunkCoord, WorldCell, CHUNK_SIZE};
use crate::town::{Building, StampMode, TownCell, TownGrid};
use crate::world::SiteKind;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

/// The width of the ring round a town stamp's footprint that grades a
/// terraced stamp back to the ground, in cells. ASSUMPTION: 8 cells (about
/// 16 m), so a terraced town can sit up to 8 steps (about 8 m) above or
/// below the ground round it before it needs a retaining wall. Scatter
/// (step 32) keeps off it too.
pub const APRON: i32 = 8;

/// One town grid placed on the world.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// The key of the place the grid belongs to.
    pub place: String,
    /// The world cell of the grid's cell `(0, 0)`.
    pub origin: WorldCell,
    pub width: i32,
    pub depth: i32,
    pub mode: StampMode,
    /// The height of the flat base a terraced stamp stands on, in steps
    /// above sea level. Zero for the others.
    pub base: i16,
    /// The cell each site stands on, by site key, in grid cells.
    pub sites: BTreeMap<String, (u32, u32)>,
    /// The keys of the place's gates.
    pub gates: Vec<String>,
    heights: Vec<i16>,
    cells: Vec<TownCell>,
    ramp: Vec<bool>,
    /// The building each cell is part of, from 1, or 0 for none: those
    /// painted by hand, then the town kit's house lots (step 33). The view
    /// builds on them (step 63).
    lots: Vec<u32>,
    /// What each building painted by hand is, in the order of their
    /// numbers.
    buildings: Vec<Building>,
}

/// What a stamp makes of one world cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StampCell {
    /// A cell of the stamp's footprint: its height in steps above sea
    /// level, whether a person can stand on it, and whether it is a ramp.
    Footprint {
        height: i16,
        walkable: bool,
        ramp: bool,
        kind: TownCell,
    },
    /// A cell of the apron round the footprint, at its graded height.
    Apron { height: i16 },
}

impl Stamp {
    /// A town grid placed on the ground of `seed`. `gates` names the place's
    /// gate sites.
    pub fn new(seed: u64, grid: &TownGrid, gates: Vec<String>, maps: &WorldMaps) -> Stamp {
        let (width, depth) = (grid.width() as i32, grid.depth() as i32);
        let mut heights = Vec::with_capacity((width * depth) as usize);
        let mut cells = Vec::with_capacity(heights.capacity());
        let mut ramp = Vec::with_capacity(heights.capacity());
        for y in 0..depth as u32 {
            for x in 0..width as u32 {
                let kind = grid.cell(x, y).unwrap_or(TownCell::Blocked);
                if grid.stamp == StampMode::Ground {
                    // The grid's heights are only a copy of the ground, and
                    // so may be behind it.
                    heights.push(0);
                    let wet = kind.is_walkable() && maps.water.wet(grid.world_cell((x, y)), 0);
                    cells.push(if wet { TownCell::Water } else { kind });
                } else {
                    heights.push(grid.height_at(x, y).unwrap_or(0));
                    cells.push(kind);
                }
                ramp.push(grid.ramp(x, y));
            }
        }
        let (lots, buildings) = painted_buildings(grid);
        let origin = grid.origin_cell();
        let base = match grid.stamp {
            StampMode::Draped | StampMode::Ground => 0,
            StampMode::Terraced => {
                let mut ground: Vec<i16> = (0..depth)
                    .flat_map(|y| (0..width).map(move |x| (x, y)))
                    .map(|(x, y)| ground_height(seed, origin.offset(x, y), maps))
                    .collect();
                ground.sort_unstable();
                ground[(ground.len() - 1) / 2]
            }
        };
        Stamp {
            place: grid.place.clone(),
            origin,
            width,
            depth,
            mode: grid.stamp,
            base,
            sites: grid.sites.clone(),
            gates,
            heights,
            cells,
            ramp,
            lots,
            buildings,
        }
    }

    /// The same stamp with the house lots of `fill`, the town kit's fill of
    /// its grid, numbered on from the buildings painted by hand.
    pub fn with_lots(mut self, fill: &crate::town_fill::TownFill) -> Stamp {
        let painted = self.buildings.len() as u32;
        for (lot, cell) in self.lots.iter_mut().zip(&fill.cells) {
            if let crate::town_fill::FillCell::House(n) = cell {
                *lot = painted + n;
            }
        }
        self
    }

    /// What the building with this number is, if it was painted by hand.
    pub fn building(&self, lot: u32) -> Option<&Building> {
        self.buildings.get(lot.checked_sub(1)? as usize)
    }

    /// What a world cell of the footprint is; `None` outside it.
    pub fn town_cell(&self, cell: WorldCell) -> Option<TownCell> {
        let (x, y) = self.local(cell)?;
        Some(self.cells[(y as i32 * self.width + x as i32) as usize])
    }

    /// The building a world cell is part of, if any: one painted by hand or
    /// a house lot of the town kit.
    pub fn house_lot(&self, cell: WorldCell) -> Option<u32> {
        let (x, y) = self.local(cell)?;
        let lot = self.lots[(y as i32 * self.width + x as i32) as usize];
        (lot > 0).then_some(lot)
    }

    /// Whether a person can stand on a world cell of the footprint; `None`
    /// outside it.
    pub fn walkable_at(&self, cell: WorldCell) -> Option<bool> {
        self.town_cell(cell).map(TownCell::is_walkable)
    }

    /// The grid cell of a world cell, if it is in the footprint.
    pub fn local(&self, cell: WorldCell) -> Option<(u32, u32)> {
        let (x, y) = (cell.x - self.origin.x, cell.y - self.origin.y);
        ((0..self.width).contains(&x) && (0..self.depth).contains(&y))
            .then_some((x as u32, y as u32))
    }

    /// The world cell of the grid's cell `(x, y)`.
    pub fn world_cell(&self, (x, y): (u32, u32)) -> WorldCell {
        self.origin.offset(x as i32, y as i32)
    }

    /// How many cells a world cell lies outside the footprint, counting a
    /// diagonal step as one: 0 inside it.
    pub fn distance(&self, cell: WorldCell) -> i32 {
        let gap = |c: i32, lo: i32, size: i32| (lo - c).max(c - (lo + size - 1)).max(0);
        gap(cell.x, self.origin.x, self.width).max(gap(cell.y, self.origin.y, self.depth))
    }

    /// The footprint and apron, as the first and last world cell of the
    /// rectangle that holds them.
    pub fn reserved_bounds(&self) -> (WorldCell, WorldCell) {
        (
            self.origin.offset(-APRON, -APRON),
            self.origin
                .offset(self.width - 1 + APRON, self.depth - 1 + APRON),
        )
    }

    /// What the stamp makes of a world cell, or `None` beyond its apron.
    /// `ground` is the generated ground's height at the cell.
    pub fn cell(&self, cell: WorldCell, ground: impl FnOnce() -> i16) -> Option<StampCell> {
        let d = self.distance(cell);
        if d > APRON {
            return None;
        }
        if let Some((x, y)) = self.local(cell) {
            let i = (y as i32 * self.width + x as i32) as usize;
            let height = match self.mode {
                StampMode::Terraced => self.base.saturating_add(self.heights[i]),
                StampMode::Draped | StampMode::Ground => ground().saturating_add(self.heights[i]),
            };
            return Some(StampCell::Footprint {
                height,
                walkable: self.cells[i].is_walkable(),
                ramp: self.ramp[i],
                kind: self.cells[i],
            });
        }
        let g = ground();
        let height = match self.mode {
            StampMode::Draped | StampMode::Ground => g,
            StampMode::Terraced => {
                let limit = APRON + 1 - d;
                let lift = (i32::from(self.base) - i32::from(g)).clamp(-limit, limit);
                (i32::from(g) + lift).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
            }
        };
        Some(StampCell::Apron { height })
    }

    /// The world cells of the place's gates, in the order of [`Stamp::gates`].
    pub fn gate_cells(&self) -> Vec<WorldCell> {
        self.gates
            .iter()
            .filter_map(|g| self.sites.get(g))
            .map(|&c| self.world_cell(c))
            .collect()
    }
}

/// Each cell's building painted by hand, from 1 in reading order or 0 for
/// none, and what each building is.
fn painted_buildings(grid: &TownGrid) -> (Vec<u32>, Vec<Building>) {
    let (w, d) = (grid.width(), grid.depth());
    let at = |(x, y): (u32, u32)| (y * w + x) as usize;
    let mut lots = vec![0; (w * d) as usize];
    let mut buildings = Vec::new();
    for start in (0..d).flat_map(|y| (0..w).map(move |x| (x, y))) {
        let Some(mark) = grid.building_at(start.0, start.1) else {
            continue;
        };
        if lots[at(start)] != 0 {
            continue;
        }
        buildings.push(grid.buildings[&mark].clone());
        let number = buildings.len() as u32;
        lots[at(start)] = number;
        let mut queue = vec![start];
        while let Some(cell) = queue.pop() {
            for next in grid.neighbours(cell) {
                if lots[at(next)] == 0 && grid.building_at(next.0, next.1) == Some(mark) {
                    lots[at(next)] = number;
                    queue.push(next);
                }
            }
        }
    }
    (lots, buildings)
}

/// Every town grid of a world file, placed on the ground of one seed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stamps {
    pub seed: u64,
    pub stamps: Vec<Stamp>,
}

impl Stamps {
    /// The towns of `file` on the ground of `seed`, in the file's order, each
    /// with its lots filled from the town kit (step 33).
    pub fn of(seed: u64, file: &WorldFile, maps: &WorldMaps) -> Stamps {
        let stamps = file
            .towns
            .iter()
            .map(|grid| {
                let gates: Vec<String> = file
                    .places
                    .iter()
                    .find(|p| p.key == grid.place)
                    .map(|p| {
                        p.sites
                            .iter()
                            .filter(|s| s.kind == SiteKind::Gate)
                            .map(|s| s.key.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                if crate::town_fill::has_lots(grid) {
                    let cells: Vec<(u32, u32)> =
                        gates.iter().filter_map(|g| grid.site_cell(g)).collect();
                    let fill = crate::town_fill::fill_town(grid, &cells);
                    Stamp::new(seed, &fill.grid, gates, maps).with_lots(&fill)
                } else {
                    Stamp::new(seed, grid, gates, maps)
                }
            })
            .collect();
        Stamps { seed, stamps }
    }

    /// The stamp whose footprint holds the cell, if one does.
    pub fn footprint(&self, cell: WorldCell) -> Option<&Stamp> {
        self.stamps.iter().find(|s| s.local(cell).is_some())
    }

    /// True when the cell is in a stamp's footprint or apron, where scatter
    /// (step 32) places nothing.
    pub fn reserved(&self, cell: WorldCell) -> bool {
        self.stamps.iter().any(|s| s.distance(cell) <= APRON)
    }

    /// What the stamps make of a world cell, or `None` where no stamp
    /// reaches. A footprint wins over an apron; otherwise the first stamp
    /// wins.
    pub fn cell(&self, cell: WorldCell, maps: &WorldMaps) -> Option<StampCell> {
        let ground = || ground_height(self.seed, cell, maps);
        if let Some(stamp) = self.footprint(cell) {
            return stamp.cell(cell, ground);
        }
        if maps.wet(cell, 0) {
            // A river past the walls keeps its own height.
            return None;
        }
        self.stamps
            .iter()
            .find(|s| s.distance(cell) <= APRON)
            .and_then(|s| s.cell(cell, ground))
    }

    /// The height of a world cell with the stamps on it, in steps above sea
    /// level.
    pub fn height(&self, cell: WorldCell, maps: &WorldMaps) -> i16 {
        match self.cell(cell, maps) {
            Some(StampCell::Footprint { height, .. } | StampCell::Apron { height }) => height,
            None => ground_height(self.seed, cell, maps),
        }
    }

    /// The height of a world cell for drawing it from far off, in sixteenths
    /// of a step ([`crate::chunk::SUB_STEPS`]): just as it is close to, in a
    /// town that is not draped, so that its hills show from outside it, and
    /// [`ground_height_coarse`] at `lod` everywhere else.
    pub fn height_coarse(&self, cell: WorldCell, maps: &WorldMaps, lod: u32) -> i32 {
        let exact = |stamp: &&Stamp| stamp.mode != StampMode::Draped;
        match self
            .footprint(cell)
            .filter(exact)
            .and_then(|stamp| stamp.cell(cell, || ground_height(self.seed, cell, maps)))
        {
            Some(StampCell::Footprint { height, .. }) => i32::from(height) * SUB_STEPS,
            _ => ground_height_coarse(self.seed, maps, cell, lod),
        }
    }
}

/// One chunk of the generated world with its roads and town stamps: the
/// ground of [`crate::chunk::generate_chunk`] with each stamp's heights,
/// blocked cells and ramps in its footprint and its apron graded, then the
/// roads laid, leaving out footprints. `stamps` must be built with the same
/// seed and maps.
pub fn generate_chunk_stamped(
    coord: ChunkCoord,
    maps: &WorldMaps,
    roads: &RoadNet,
    stamps: &Stamps,
) -> Chunk {
    let seed = stamps.seed;
    let mut chunk =
        generate_chunk_with_heights(seed, coord, maps, |cell| stamps.height(cell, maps));
    let farmland = maps.table.find_overlay("farmland");
    let side = CHUNK_SIZE as u32;
    for y in 0..side {
        for x in 0..side {
            let cell = coord.cell(x, y);
            if let Some(StampCell::Footprint { ramp, kind, .. }) = stamps.cell(cell, maps) {
                chunk.clear_flags(x, y, WATER);
                let mut flags = STAMP;
                match kind {
                    TownCell::Paved => {}
                    TownCell::Country => chunk.leave_open(x, y, None),
                    TownCell::Field => chunk.leave_open(x, y, farmland),
                    TownCell::Water => flags |= WATER,
                    TownCell::Blocked => flags |= BLOCKED,
                }
                if ramp {
                    flags |= STAIRS;
                }
                chunk.add_flags(x, y, flags);
            }
        }
    }
    roads.lay_with(
        &mut chunk,
        |cell| stamps.height(cell, maps),
        |cell| stamps.footprint(cell).is_some(),
    );
    chunk
}

/// Generated chunks of one world, kept as they are asked for: the ground,
/// roads and stamps as a person walks them, cell by cell.
pub struct Ground<'a> {
    maps: &'a WorldMaps,
    roads: &'a RoadNet,
    stamps: &'a Stamps,
    scatter: Option<&'a crate::scatter::ScatterTable>,
    chunks: BTreeMap<ChunkCoord, Chunk>,
}

impl<'a> Ground<'a> {
    pub fn new(maps: &'a WorldMaps, roads: &'a RoadNet, stamps: &'a Stamps) -> Ground<'a> {
        Ground {
            maps,
            roads,
            stamps,
            scatter: None,
            chunks: BTreeMap::new(),
        }
    }

    /// The same, with props scattered on the ground (step 32).
    pub fn with_scatter(mut self, table: &'a crate::scatter::ScatterTable) -> Ground<'a> {
        self.scatter = Some(table);
        self.chunks.clear();
        self
    }

    /// The chunk at `coord`, generated the first time it is asked for.
    pub fn chunk(&mut self, coord: ChunkCoord) -> &Chunk {
        let (maps, roads, stamps, scatter) = (self.maps, self.roads, self.stamps, self.scatter);
        self.chunks.entry(coord).or_insert_with(|| match scatter {
            Some(table) => crate::scatter::generate_world_chunk(coord, maps, roads, stamps, table),
            None => generate_chunk_stamped(coord, maps, roads, stamps),
        })
    }

    /// A world cell's height and flags.
    pub fn cell(&mut self, cell: WorldCell) -> (i16, u8) {
        let (x, y) = cell.in_chunk();
        let chunk = self.chunk(cell.chunk());
        (chunk.height(x, y), chunk.flags(x, y))
    }

    /// True when `a` and `b` are next-door world cells a person can step
    /// between ([`cells_join`]), across chunk borders too.
    pub fn joins(&mut self, a: WorldCell, b: WorldCell) -> bool {
        a.x.abs_diff(b.x) + a.y.abs_diff(b.y) == 1 && cells_join(self.cell(a), self.cell(b))
    }

    /// Every cell a person can walk to from `starts` without leaving the
    /// rectangle from `lo` to `hi`, both included.
    pub fn reach(
        &mut self,
        starts: &[WorldCell],
        (lo, hi): (WorldCell, WorldCell),
    ) -> BTreeSet<WorldCell> {
        let inside = |c: WorldCell| (lo.x..=hi.x).contains(&c.x) && (lo.y..=hi.y).contains(&c.y);
        let mut seen = BTreeSet::new();
        let mut queue = VecDeque::new();
        for &start in starts {
            if inside(start)
                && crate::chunk::cell_walkable(self.cell(start).1)
                && seen.insert(start)
            {
                queue.push_back(start);
            }
        }
        while let Some(c) = queue.pop_front() {
            for n in [
                c.offset(-1, 0),
                c.offset(1, 0),
                c.offset(0, -1),
                c.offset(0, 1),
            ] {
                if inside(n) && !seen.contains(&n) && self.joins(c, n) {
                    seen.insert(n);
                    queue.push_back(n);
                }
            }
        }
        seen
    }
}

/// Something wrong with a town stamp on the generated ground of one seed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StampProblem {
    /// No walk from any of the town's gates reaches this site on the
    /// generated ground.
    SiteCutOff {
        seed: u64,
        place: String,
        site: String,
    },
    /// No walk from this gate reaches a road cell outside the town.
    GateOffTheRoad {
        seed: u64,
        place: String,
        gate: String,
    },
    /// A road's line runs through a town's footprint other than at its own
    /// gate, so the stamp cuts the road.
    RoadCrossesTown {
        from: String,
        to: String,
        place: String,
    },
}

impl fmt::Display for StampProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StampProblem::SiteCutOff { seed, place, site } => write!(
                f,
                "on the generated ground of seed {seed}, no walk from a gate of \"{place}\" reaches its site \"{site}\""
            ),
            StampProblem::GateOffTheRoad { seed, place, gate } => write!(
                f,
                "on the generated ground of seed {seed}, the gate \"{gate}\" of \"{place}\" does not reach a road"
            ),
            StampProblem::RoadCrossesTown { from, to, place } => write!(
                f,
                "the road from \"{from}\" to \"{to}\" runs through the town grid of \"{place}\"; bend its shape round the town"
            ),
        }
    }
}

/// The town grids of `file` with their copies of the ground taken again from
/// `maps`, which must have the file's rivers and lakes on them
/// ([`TownGrid::with_ground`]).
pub fn towns_on_ground(file: &WorldFile, maps: &WorldMaps) -> Vec<TownGrid> {
    let at = |cell| {
        (
            ground_height(file.start.seed, cell, maps),
            maps.water.wet(cell, 0),
        )
    };
    file.towns.iter().map(|town| town.with_ground(at)).collect()
}

/// The seeds `varif check-data` checks the stamps on. ASSUMPTION: three
/// seeds are enough to catch a town that only fits the ground by luck.
pub const CHECK_SEEDS: [u64; 3] = [0, 1, 192];

/// The gate check, rerun on the generated ground of `seed` (Casimir, 7 Dec
/// 2026): every site of each town is reached from a gate, walking the
/// stamped world inside the footprint and apron, and each gate a road comes
/// in by reaches a road cell outside the footprint. Also lists each road
/// whose line runs through a town other than at its own gate.
pub fn stamp_problems(seed: u64, file: &WorldFile, maps: &WorldMaps) -> Vec<StampProblem> {
    let roads = RoadNet::of(file);
    let stamps = Stamps::of(seed, file, maps);
    let mut problems = Vec::new();
    for line in &roads.lines {
        let gates: BTreeSet<WorldCell> = [line.start(), line.end()].into_iter().collect();
        for stamp in &stamps.stamps {
            if line
                .cells()
                .into_iter()
                .any(|c| !gates.contains(&c) && stamp.local(c).is_some())
            {
                problems.push(StampProblem::RoadCrossesTown {
                    from: line.from.clone(),
                    to: line.to.clone(),
                    place: stamp.place.clone(),
                });
            }
        }
    }
    let mut ground = Ground::new(maps, &roads, &stamps);
    for stamp in &stamps.stamps {
        if stamp.mode == StampMode::Ground && seed != file.start.seed {
            continue;
        }
        let (lo, hi) = stamp.reserved_bounds();
        let bounds = (lo.offset(-1, -1), hi.offset(1, 1));
        let reached = ground.reach(&stamp.gate_cells(), bounds);
        for (site, &cell) in &stamp.sites {
            if !reached.contains(&stamp.world_cell(cell)) {
                problems.push(StampProblem::SiteCutOff {
                    seed,
                    place: stamp.place.clone(),
                    site: site.clone(),
                });
            }
        }
        let road_gates: BTreeSet<WorldCell> = roads
            .lines
            .iter()
            .flat_map(|l| [l.start(), l.end()])
            .collect();
        for gate in &stamp.gates {
            let cell = stamp.world_cell(stamp.sites[gate]);
            if !road_gates.contains(&cell) {
                continue;
            }
            let reached = ground.reach(&[cell], bounds);
            let on_road = reached
                .iter()
                .any(|&c| stamp.local(c).is_none() && ground.cell(c).1 & ROAD != 0);
            if !on_road {
                problems.push(StampProblem::GateOffTheRoad {
                    seed,
                    place: stamp.place.clone(),
                    gate: gate.clone(),
                });
            }
        }
    }
    problems
}
