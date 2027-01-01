//! Leaving the road (C2 step 36): what a step off the road costs, and the
//! macro cost field fast travel plans over.
//!
//! One cost model serves both levels (5b, *Off-road travel*): on foot the
//! road is 1 league an hour, open ground 2/3 of that and rough ground
//! (forest, hills, marsh) 1/2 (Casimir, 1 Dec 2026, [`TravelMode::pace`]).
//! Costs are counted in [`QUARTERS_PER_MINUTE`]ths of a game minute
//! (quarter-seconds), so a step of one cell costs a whole number: 6 on a
//! road (40 cells a minute, as in towns), 9 on open ground and 12 on rough.
//!
//! - **At the macro level**, a map cell costs crossing it straight:
//!   [`CELLS_PER_MAP_CELL`] steps at its pace. Its pace is the road's if a
//!   road's line runs through it, otherwise its biome's ([`biome_terrain`]),
//!   made rough where the ground climbs at least half a step a cell to a
//!   neighbour, and blocked where it climbs a whole step a cell or more
//!   (`ASSUMPTION`: the micro ground there would be cliffs) or where there is
//!   no biome (sea and unpainted land).
//!
//! - **In the bubble**, a step costs the pace of the cell it enters: the
//!   road's on a road cell, otherwise the pace of the map cell it lies in.
//!   The ground's ramps and cliffs decide only where a person can step.
//!
//! So walking a path in the bubble costs what the macro field charges for
//! the same path, and a straight walk across a map cell costs exactly that
//! map cell's macro cost.
//!
//! Fast travel to any world point plans a route over the field with HPA\*
//! ([`crate::nav::Hierarchy`], [`Entrances::Sparse`] as decided 10 Dec), and
//! [`travel_route`] walks it as off-road steps, one map cell at a time.

use crate::chunk::{is_ford, ROAD};
use crate::command::{Command, CommandError, Event};
use crate::knowledge::MapCell;
use crate::maps::WorldMaps;
use crate::nav::{Entrances, Hierarchy, NavGrid, BLOCKED, NAV_BLOCK};
use crate::road_raster::RoadNet;
use crate::space::{map_cell_centre, WorldCell, CELLS_PER_MAP_CELL};
use crate::town::WALK_CELLS_PER_MINUTE;
use crate::units::{Terrain, TravelMode};
use crate::world::World;

/// The unit of off-road costs: quarter-seconds, 240 to a game minute.
pub const QUARTERS_PER_MINUTE: u32 = 240;

/// The daily chance out of 100 of an encounter off the road where the
/// biome's table gives no `wild_chance` ([`crate::encounter`]). `ASSUMPTION`
/// (Casimir, 10 Dec 2026: a placeholder of 15).
pub const OFF_ROAD_ENCOUNTER_CHANCE: u32 = 15;

/// What one step of one cell on `terrain` costs on foot, in quarter-seconds.
pub const fn step_quarters(terrain: Terrain) -> u32 {
    let (walk, per) = TravelMode::OnFoot.pace(terrain);
    QUARTERS_PER_MINUTE * per / (WALK_CELLS_PER_MINUTE * walk)
}

/// What `quarters` on foot over `terrain` come to for whoever goes by `mode`,
/// rounded up. A rider covers the same ground in less time ([`TravelMode::pace`]).
pub const fn quarters_by(mode: TravelMode, terrain: Terrain, quarters: u32) -> u32 {
    let (foot, foot_per) = TravelMode::OnFoot.pace(terrain);
    let (goes, goes_per) = mode.pace(terrain);
    (quarters * foot * goes_per).div_ceil(foot_per * goes)
}

/// The terrain of a biome, for its pace on foot. `ASSUMPTION` (Claude, 13
/// Dec 2026): the open valleys, lowlands, steppe and desert are open
/// ground; the forests, mountains, gorge and high country are rough.
pub fn biome_terrain(key: &str) -> Terrain {
    match key {
        "shentzlia" | "maphlia_piedmont" | "ptormyk_valley" | "koloudian_desert"
        | "aphlora_lowlands" | "yhlgrym_valley" => Terrain::Open,
        _ => Terrain::Rough,
    }
}

/// The terrain of a step into a cell with `flags` that lies in a map cell of
/// terrain `field` ([`MacroField::terrain`]): the road's on a road cell,
/// otherwise its map cell's, so that crossing a map cell in the bubble costs
/// what the macro field charges for it. A map cell the field blocks (too
/// steep, or off the maps) is rough where the ground lets a person step
/// (`ASSUMPTION`).
pub fn step_terrain(flags: u8, field: Option<Terrain>) -> Terrain {
    if flags & ROAD != 0 {
        Terrain::Road
    } else if is_ford(flags) {
        // Wading is slow. ASSUMPTION: as slow as rough ground.
        Terrain::Rough
    } else {
        field.unwrap_or(Terrain::Rough)
    }
}

/// A route over the macro field: the map cells from start to end, and what
/// walking it costs in quarter-seconds (the start cell is free).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroRoute {
    pub cells: Vec<MapCell>,
    pub quarters: u64,
}

/// The macro cost field of the maps' rectangle on foot, with the HPA\*
/// hierarchy over it.
pub struct MacroField {
    /// The map cell at the field's top left.
    pub origin: MapCell,
    hierarchy: Hierarchy,
    terrain: Vec<Option<Terrain>>,
}

impl MacroField {
    /// The field of `maps` with the roads of `roads`.
    pub fn new(maps: &WorldMaps, roads: &RoadNet) -> MacroField {
        let grid = maps.height.grid;
        let scale = grid.scale;
        // Map cells wholly covered by the maps.
        let x0 = grid.offset.0.div_ceil(scale);
        let y0 = grid.offset.1.div_ceil(scale);
        let x1 = (grid.offset.0 + grid.width) / scale;
        let y1 = (grid.offset.1 + grid.height) / scale;
        let (width, height) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        let origin = MapCell::new(x0 as i32, y0 as i32);
        let local = |x: u32, y: u32| MapCell::new(origin.x + x as i32, origin.y + y as i32);

        let mut road = vec![false; (width * height) as usize];
        for line in &roads.lines {
            for cell in line.cells() {
                let m = cell.map_cell();
                let (dx, dy) = (m.x - origin.x, m.y - origin.y);
                if (0..width as i32).contains(&dx) && (0..height as i32).contains(&dy) {
                    road[(dy as u32 * width + dx as u32) as usize] = true;
                }
            }
        }
        let steps = |m: MapCell| {
            maps.metres_at(map_cell_centre(m))
                .map(|metres| metres / crate::maps::STEP_METRES as i32)
        };
        let mut terrain = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                let m = local(x, y);
                let centre = map_cell_centre(m);
                let here = steps(m);
                let climb = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                    .into_iter()
                    .filter_map(|(dx, dy)| steps(MapCell::new(m.x + dx, m.y + dy)))
                    .map(|there| here.map_or(0, |h| (there - h).abs()))
                    .max()
                    .unwrap_or(0);
                let t = if road[(y * width + x) as usize] {
                    Some(Terrain::Road)
                } else if climb >= CELLS_PER_MAP_CELL {
                    None
                } else {
                    maps.biome_at(centre).map(|key| {
                        if 2 * climb >= CELLS_PER_MAP_CELL {
                            Terrain::Rough
                        } else {
                            biome_terrain(key)
                        }
                    })
                };
                terrain.push(t);
            }
        }
        let mut nav = NavGrid::new(width, height, 0);
        for y in 0..height {
            for x in 0..width {
                let cost = match terrain[(y * width + x) as usize] {
                    Some(t) => CELLS_PER_MAP_CELL as u32 * step_quarters(t),
                    None => BLOCKED,
                };
                nav.set_cost(MapCell::new(x as i32, y as i32), cost);
            }
        }
        MacroField {
            origin,
            hierarchy: Hierarchy::new(nav, NAV_BLOCK, Entrances::Sparse),
            terrain,
        }
    }

    fn to_local(&self, m: MapCell) -> MapCell {
        MapCell::new(m.x - self.origin.x, m.y - self.origin.y)
    }

    fn to_world(&self, m: MapCell) -> MapCell {
        MapCell::new(m.x + self.origin.x, m.y + self.origin.y)
    }

    /// The terrain of a map cell, or `None` where it is blocked or off the
    /// field.
    pub fn terrain(&self, m: MapCell) -> Option<Terrain> {
        let l = self.to_local(m);
        let grid = self.hierarchy.grid();
        let i = grid.index(l)?;
        self.terrain[i]
    }

    /// What entering a map cell costs, in quarter-seconds, or `None` where
    /// it is blocked or off the field.
    pub fn cost(&self, m: MapCell) -> Option<u32> {
        self.terrain(m)
            .map(|t| CELLS_PER_MAP_CELL as u32 * step_quarters(t))
    }

    /// The route on foot from the map cell holding `from` to the one holding
    /// `to`, by HPA\*. The same field gives the same route on every run.
    pub fn route(&self, from: WorldCell, to: WorldCell) -> Option<MacroRoute> {
        let path = self
            .hierarchy
            .path(self.to_local(from.map_cell()), self.to_local(to.map_cell()))?;
        Some(MacroRoute {
            cells: path.cells.iter().map(|&c| self.to_world(c)).collect(),
            quarters: path.minutes,
        })
    }
}

/// What reaching each map cell of the field costs from one of them.
pub struct FieldReach<'a> {
    field: &'a MacroField,
    /// The cost of each cell and the cell before it, by cell index.
    reached: Vec<Option<(u64, usize)>>,
}

impl MacroField {
    /// What walking from the map cell `from` to every other costs, by
    /// Dijkstra. The start is free, even where the field blocks it: the
    /// party stands there. Ties go to the lowest cell index.
    pub fn reach_from(&self, from: MapCell) -> FieldReach<'_> {
        let grid = self.hierarchy.grid();
        let (width, cells) = (grid.width() as usize, self.terrain.len());
        let mut reached = vec![None; cells];
        let mut open = std::collections::BinaryHeap::new();
        if let Some(start) = grid.index(self.to_local(from)) {
            reached[start] = Some((0, start));
            open.push(std::cmp::Reverse((0u64, start)));
        }
        while let Some(std::cmp::Reverse((cost, here))) = open.pop() {
            if reached[here].is_some_and(|(least, _)| least < cost) {
                continue;
            }
            let x = here % width;
            let next = [
                here.checked_sub(width),
                (x > 0).then(|| here - 1),
                (x + 1 < width).then_some(here + 1),
                (here + width < cells).then_some(here + width),
            ];
            for there in next.into_iter().flatten() {
                let Some(terrain) = self.terrain[there] else {
                    continue;
                };
                let total = cost + u64::from(CELLS_PER_MAP_CELL as u32 * step_quarters(terrain));
                if reached[there].is_none_or(|(least, _)| total < least) {
                    reached[there] = Some((total, here));
                    open.push(std::cmp::Reverse((total, there)));
                }
            }
        }
        FieldReach {
            field: self,
            reached,
        }
    }
}

impl FieldReach<'_> {
    fn index(&self, m: MapCell) -> Option<usize> {
        self.field.hierarchy.grid().index(self.field.to_local(m))
    }

    /// What reaching a map cell costs, in quarter-seconds, if a way leads
    /// there.
    pub fn cost(&self, m: MapCell) -> Option<u64> {
        self.reached[self.index(m)?].map(|(cost, _)| cost)
    }

    /// The map cells of the way to `m`, the start first.
    pub fn path(&self, m: MapCell) -> Option<Vec<MapCell>> {
        let width = self.field.hierarchy.grid().width() as usize;
        let mut at = self.index(m)?;
        let mut path = Vec::new();
        loop {
            let (_, before) = self.reached[at]?;
            let local = MapCell::new((at % width) as i32, (at / width) as i32);
            path.push(self.field.to_world(local));
            if before == at {
                break;
            }
            at = before;
        }
        path.reverse();
        Some(path)
    }
}

/// Fast travel off the road along `route` toward `to`, for up to `minutes`
/// of game time: one [`Command::StepOffRoad`] for each map cell entered, to
/// its centre (the last to `to` itself), costing what the field charges for
/// it. It stops early when an encounter or anything else stops the clock,
/// or when a step is refused. The party must be off the road, or on a road
/// it leaves by the first step. Returns the events and how many map cells
/// of the route were walked.
pub fn travel_route(
    world: &mut World,
    field: &MacroField,
    route: &MacroRoute,
    to: WorldCell,
    minutes: u32,
) -> Result<(Vec<Event>, usize), CommandError> {
    let start = world.absolute_minute();
    let budget = u64::from(minutes);
    let mut events = Vec::new();
    let mut walked = 0;
    for (i, &m) in route.cells.iter().enumerate().skip(1) {
        if world.absolute_minute() - start >= budget {
            break;
        }
        let terrain = field.terrain(m).ok_or(CommandError::Unreachable)?;
        let cell = if i + 1 == route.cells.len() {
            to
        } else {
            map_cell_centre(m)
        };
        let stepped = world.apply(Command::StepOffRoad {
            cell,
            quarters: CELLS_PER_MAP_CELL as u32 * step_quarters(terrain),
            terrain,
        })?;
        let stopped = stepped
            .iter()
            .any(|e| matches!(e, Event::RoadEncounter { .. }));
        events.extend(stepped);
        walked = i;
        if stopped || world.clock_paused {
            break;
        }
    }
    Ok((events, walked))
}
