//! The party in world space (C2 step 34): dropping in from the macro level
//! to the active bubble of generated chunks around the party, and pulling
//! back out.
//!
//! The macro state stays the truth (5b, *Shifting the frame of reference*).
//! The party is a place, or a [`crate::Journey`]: the road it is on and how
//! far along it is (`walked`). Dropping in maps that to one world cell:
//!
//! - on a road, the cell of the road's line ([`RoadLine`]) that lies
//!   `walked` over the road's length of the way along it, measured along the
//!   line from the end the party set out from;
//! - in a town with a grid, the party's own cell of the grid, placed at the
//!   grid's origin in the world;
//! - at a place with no grid, the end of the first shaped road that meets
//!   it (`ASSUMPTION`: such places have no ground of their own yet).
//!
//! The bubble is the [`BUBBLE_SIDE`] x [`BUBBLE_SIDE`] chunks around that
//! cell (`ASSUMPTION`: 3 x 3), generated with everything the core lays on
//! the ground, and the people standing in it: on a road where
//! [`World::npc_position_at`] puts them, and in a town on their cell of its
//! grid ([`World::npc_cell`]). Wild creatures roam in it too
//! ([`crate::roam`]).
//!
//! Pulling out maps the party's cell back to `walked`, by the point of the
//! road's line nearest the cell. Nothing else of the world changes either
//! way: the clock, fatigue and the day of the last encounter roll carry over
//! as they are, so dropping in and pulling out at any moment leaves the
//! world exactly as it was.
//!
//! Lengths along a line are counted in half cells, as the road raster
//! counts them ([`crate::road_raster`]), with integers only: each piece of
//! the line is as long as the whole-number square root of its squared
//! length.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::OnceLock;

use crate::camp_seats::CAMP_GROUNDS;
use crate::chunk::{biome_of, cells_join, is_water, overlay_of, Chunk, BLOCKED, ROAD, STAMP};
use crate::command::{Command, CommandError, Event};
use crate::data::WorldFile;
use crate::ids::{PersonId, PlaceId};
use crate::leaguestones::{stone_spots, StandingStone, StoneSpot};
use crate::maps::{WorldMaps, STEP_METRES};
use crate::offroad::{quarters_by, step_quarters, step_terrain, MacroField, QUARTERS_PER_MINUTE};
use crate::road_raster::{RoadLine, RoadNet};
use crate::roam::{MobInstance, CATCH_UP_MINUTES};
use crate::save::GroundSave;
use crate::scatter::{generate_world_chunk, ScatterTable};
use crate::space::{ChunkCoord, WorldCell, CHUNK_SIZE};
use crate::stable::Spot;
use crate::stamp::{generate_chunk_stamped, Stamps};
use crate::trip::NpcPosition;
use crate::units::{Distance, Terrain, TravelMode};
use crate::world::World;

mod cells;
pub use cells::spot_cell;
use cells::*;

mod steps;
pub(crate) use cells::{journey_cell, line_ends, lines_at, party_cell, road_cell};

/// The side of the active bubble, in chunks. `ASSUMPTION` (Bevy world page,
/// step 34): 3 x 3 chunks, the party's chunk in the middle.
pub const BUBBLE_SIDE: i32 = 3;

/// How far either way along a road's line, in half cells, pulling out looks
/// for the point nearest the party: the bubble's width, so a party anywhere
/// in its bubble is found on the stretch of road it dropped in on, never on
/// a far bend of the same road that happens to pass close.
pub const TRACK_WINDOW: i64 = 2 * (BUBBLE_SIDE * CHUNK_SIZE) as i64;

/// The generated world of one seed: the maps, the roads' lines and the town
/// stamps, from which any chunk can be built.
pub struct WorldGen {
    pub seed: u64,
    pub maps: WorldMaps,
    pub roads: RoadNet,
    pub stamps: Stamps,
    /// Props on the ground (step 32), when a scatter table is given.
    pub scatter: Option<ScatterTable>,
    /// The macro cost field (step 36), built the first time it is asked for.
    field: OnceLock<MacroField>,
    /// Where the data puts the leaguestones, each with its key in the
    /// [`crate::leaguestones::LeaguestoneBook`].
    pub(crate) stone_spots: Vec<(Option<String>, StoneSpot)>,
    /// The leaguestones on the ground, found the first time they are asked
    /// for ([`WorldGen::stones`]).
    pub(crate) stones: OnceLock<Vec<StandingStone>>,
}

impl WorldGen {
    /// The generated world of `file` on `maps` for `seed`. For a game, the
    /// seed is the world's [`World::game_seed`].
    pub fn new(seed: u64, file: &WorldFile, maps: WorldMaps) -> WorldGen {
        let maps = maps.with_water(&file.water);
        let stamps = Stamps::of(seed, file, &maps);
        let roads = RoadNet::of(file);
        WorldGen {
            seed,
            stone_spots: stone_spots(file, &roads),
            stones: OnceLock::new(),
            roads,
            stamps,
            maps,
            scatter: None,
            field: OnceLock::new(),
        }
    }

    /// The same, with props scattered on the ground.
    pub fn with_scatter(mut self, table: ScatterTable) -> WorldGen {
        self.scatter = Some(table);
        self
    }

    /// One chunk of the generated world: ground, roads, town stamps, props
    /// when there is a scatter table, and leaguestones.
    pub fn chunk(&self, coord: ChunkCoord) -> Chunk {
        let mut chunk = match &self.scatter {
            Some(table) => {
                generate_world_chunk(coord, &self.maps, &self.roads, &self.stamps, table)
            }
            None => generate_chunk_stamped(coord, &self.maps, &self.roads, &self.stamps),
        };
        self.stand_stones(&mut chunk);
        chunk
    }

    /// The props `wanted` picks that stand on the cells from `lo` up to and
    /// leaving out `hi`, with their cell's height in steps, in order of their
    /// cells: the ones [`Self::chunk`] has, found without generating the
    /// chunks, for trees too far off to walk to.
    pub fn props_between(
        &self,
        lo: WorldCell,
        hi: WorldCell,
        wanted: impl Fn(usize) -> bool,
    ) -> Vec<(WorldCell, usize, i16)> {
        let Some(table) = &self.scatter else {
            return Vec::new();
        };
        let (seed, maps) = (self.seed, &self.maps);
        let mut roads: BTreeMap<ChunkCoord, Vec<bool>> = BTreeMap::new();
        table
            .candidates(seed, (lo, hi), &wanted)
            .into_iter()
            .filter_map(|cell| {
                let height = self.stamps.height(cell, maps);
                let metres = i32::from(height) * STEP_METRES as i32;
                let (biome, overlay) = (biome_of(seed, cell, maps), overlay_of(seed, cell, maps));
                let prop = table
                    .prop_at(seed, cell, biome, overlay, metres)
                    .filter(|&prop| wanted(prop))?;
                if is_water(cell, maps) || self.stamps.reserved(cell) || self.at_a_stones_foot(cell)
                {
                    return None;
                }
                let coord = cell.chunk();
                let (x, y) = cell.in_chunk();
                let road = roads
                    .entry(coord)
                    .or_insert_with(|| self.roads.road_mask(coord));
                (!road[(y * CHUNK_SIZE as u32 + x) as usize]).then_some((cell, prop, height))
            })
            .collect()
    }

    /// The macro cost field on foot over the maps, with the roads
    /// ([`MacroField`]).
    pub fn field(&self) -> &MacroField {
        self.field
            .get_or_init(|| MacroField::new(&self.maps, &self.roads))
    }

    /// The track of the road between two places, either way round, if the
    /// road has a shape.
    pub fn track(&self, a: &str, b: &str) -> Option<RoadTrack> {
        self.roads.line(a, b).map(RoadTrack::of)
    }
}

/// A road's line measured along its length, in half cells from its `from`
/// end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadTrack {
    pub from: String,
    pub to: String,
    /// The line's points, in half cells (a cell's centre is `2x + 1`).
    points: Vec<(i64, i64)>,
    /// How far along the line each point is, in half cells.
    along: Vec<i64>,
}

impl RoadTrack {
    /// The track of a road's line.
    pub fn of(line: &RoadLine) -> RoadTrack {
        let points: Vec<(i64, i64)> = line
            .points
            .iter()
            .map(|c| (2 * i64::from(c.x) + 1, 2 * i64::from(c.y) + 1))
            .collect();
        let mut along = Vec::with_capacity(points.len());
        let mut total = 0;
        along.push(0);
        for pair in points.windows(2) {
            let (dx, dy) = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
            // The points are distinct cells, so every piece is at least two
            // half cells long.
            total += (dx * dx + dy * dy).isqrt().max(1);
            along.push(total);
        }
        RoadTrack {
            from: line.from.clone(),
            to: line.to.clone(),
            points,
            along,
        }
    }

    /// The line's first and last cells: a town's gate where the road ends
    /// at a place with a grid.
    pub fn ends(&self) -> (WorldCell, WorldCell) {
        let cell = |p: (i64, i64)| half_to_cell(p, (1, 1));
        (
            cell(self.points[0]),
            cell(*self.points.last().expect("a line has points")),
        )
    }

    /// The length of the line, in half cells.
    pub fn length(&self) -> i64 {
        *self.along.last().expect("a line has points")
    }

    /// The cell `s` half cells along the line from its `from` end (held to
    /// the line's ends). The point there lies on the line, so its cell is
    /// one of the road's cells.
    pub fn cell_at(&self, s: i64) -> WorldCell {
        self.spot_at(s).0
    }

    /// The cell of [`RoadTrack::cell_at`], and where the point lies from its
    /// centre, in 1024ths of a cell.
    pub fn spot_at(&self, s: i64) -> (WorldCell, (i32, i32)) {
        let s = s.clamp(0, self.length());
        if self.points.len() == 1 {
            return (half_to_cell(self.points[0], (1, 1)), (0, 0));
        }
        // The last piece whose start is at or before `s`.
        let k = (self.along.partition_point(|&a| a <= s) - 1).min(self.points.len() - 2);
        let (a, b) = (self.points[k], self.points[k + 1]);
        let piece = self.along[k + 1] - self.along[k];
        let t = s - self.along[k];
        // The point a + (b - a) * t / piece, kept as a fraction over `piece`.
        let num = (a.0 * piece + (b.0 - a.0) * t, a.1 * piece + (b.1 - a.1) * t);
        let cell = half_to_cell(num, (piece, piece));
        let off =
            |num: i64, cell: i32| ((num - (2 * i64::from(cell) + 1) * piece) * 512 / piece) as i32;
        (cell, (off(num.0, cell.x), off(num.1, cell.y)))
    }

    /// How far along the line, in half cells from its `from` end, is the
    /// point of the line nearest the centre of `cell`. Only the stretch
    /// within [`TRACK_WINDOW`] of `near` is searched (the whole line if
    /// none of it is), and between pieces equally near, the point nearer
    /// `near` wins.
    pub fn along_of(&self, cell: WorldCell, near: i64) -> i64 {
        if self.points.len() == 1 {
            return 0;
        }
        let c = (2 * i64::from(cell.x) + 1, 2 * i64::from(cell.y) + 1);
        let in_window = |k: usize| {
            self.along[k + 1] >= near - TRACK_WINDOW && self.along[k] <= near + TRACK_WINDOW
        };
        let pieces: Vec<usize> = (0..self.points.len() - 1).collect();
        let windowed: Vec<usize> = pieces.iter().copied().filter(|&k| in_window(k)).collect();
        let search = if windowed.is_empty() {
            &pieces
        } else {
            &windowed
        };
        let mut best: Option<(i128, i64, i64)> = None;
        for &k in search {
            let (a, b) = (self.points[k], self.points[k + 1]);
            let d = (i128::from(b.0 - a.0), i128::from(b.1 - a.1));
            let e = (i128::from(c.0 - a.0), i128::from(c.1 - a.1));
            let len2 = d.0 * d.0 + d.1 * d.1;
            // How far along the piece the foot of the perpendicular falls,
            // as a fraction u / len2, held to the piece.
            let u = (e.0 * d.0 + e.1 * d.1).clamp(0, len2);
            // The gap from the cell's centre to the foot, times len2.
            let gap = (e.0 * len2 - d.0 * u, e.1 * len2 - d.1 * u);
            let dist2 = (gap.0 * gap.0 + gap.1 * gap.1) / (len2 * len2);
            let piece = i128::from(self.along[k + 1] - self.along[k]);
            let s = self.along[k] + ((2 * piece * u + len2) / (2 * len2)) as i64;
            let key = (dist2, (s - near).abs(), s);
            if best.is_none_or(|b| key < b) {
                best = Some(key);
            }
        }
        best.expect("a line has a piece").2
    }
}

impl RoadTrack {
    /// How far along the line the point nearest the centre of `cell` is,
    /// searching the whole line: for coming back to the road from open
    /// country, anywhere along it.
    pub fn nearest(&self, cell: WorldCell) -> i64 {
        // A `near` beyond either end by more than the window leaves every
        // piece out of the window, so the whole line is searched; ties go
        // to the point nearer the line's start.
        self.along_of(cell, -4 * TRACK_WINDOW - 1)
    }
}

/// The cell holding the point `(num.0 / den.0, num.1 / den.1)` in half
/// cells.
fn half_to_cell(num: (i64, i64), den: (i64, i64)) -> WorldCell {
    WorldCell::new(
        num.0.div_euclid(2 * den.0) as i32,
        num.1.div_euclid(2 * den.1) as i32,
    )
}

/// Where the party is on a road in the bubble.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RoadSpot {
    /// The journey's ends, as the journey has them.
    pub from: PlaceId,
    pub to: PlaceId,
    /// How far along the road's line from the journey's `from`, in half
    /// cells, at the moment of dropping in.
    pub along: i64,
}

/// The active bubble: the chunks around the party, and who stands in them,
/// at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bubble {
    /// The minute dropped in at, counted from minute 0 of year 0.
    pub minute: u64,
    /// The seed of the ground.
    pub seed: u64,
    /// The chunk the party stands in, the middle of the bubble.
    pub centre: ChunkCoord,
    /// The party's cell.
    pub party: WorldCell,
    /// Where on the road the party is, when it is on one.
    pub road: Option<RoadSpot>,
    /// The bubble's chunks.
    pub chunks: BTreeMap<ChunkCoord, Chunk>,
    /// The people standing in the bubble, other than the party, in the
    /// order of the people table.
    pub people: Vec<(PersonId, WorldCell)>,
    /// The creatures roaming in the bubble ([`crate::roam`]).
    pub mobs: Vec<MobInstance>,
    /// The creatures' own clock, in quarter-seconds: it starts at the
    /// minute dropped in at and runs by [`Bubble::advance_mobs`].
    pub mob_quarters: u64,
}

/// Why the party cannot drop in or pull out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BubbleError {
    /// The ground was generated for another seed than the world's.
    SeedMismatch { world: u64, ground: u64 },
    /// The road the party is on has no shape, so no cells.
    NoRoadShape { from: PlaceId, to: PlaceId },
    /// The party is at a place with no town grid and no shaped road.
    NotInWorld(PlaceId),
    /// The party is in a town but stands on no cell of its grid.
    NoPartyCell(PlaceId),
    /// The world has moved on since the bubble was made: the party is no
    /// longer on the road it dropped in on.
    Stale,
    /// A step goes to a cell that is not next door (sharing an edge).
    NotNextDoor,
    /// A step goes to a cell the party cannot step to: blocked, too steep,
    /// or in or out of a town anywhere but at a gate.
    CannotStep(WorldCell),
    /// A step out of the camp the party has pitched.
    LeavesCamp,
    /// The creature to hunt is not in the bubble, or too far off to see.
    OutOfSight,
    /// What the party would gather from is too far off.
    OutOfReach,
    /// The world refused the walk.
    Refused(CommandError),
}

impl fmt::Display for BubbleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BubbleError::SeedMismatch { world, ground } => write!(
                f,
                "the ground was generated for seed {ground}, not the world's seed {world}"
            ),
            BubbleError::NoRoadShape { from, to } => write!(
                f,
                "the road from place {} to place {} has no shape",
                from.0, to.0
            ),
            BubbleError::NotInWorld(place) => {
                write!(f, "place {} has no town grid and no shaped road", place.0)
            }
            BubbleError::NoPartyCell(place) => {
                write!(f, "the party stands on no cell of place {}'s grid", place.0)
            }
            BubbleError::Stale => {
                write!(f, "the party is no longer on the road it dropped in on")
            }
            BubbleError::NotNextDoor => write!(f, "a step goes to a cell next door"),
            BubbleError::CannotStep(cell) => {
                write!(f, "the party cannot step to cell ({}, {})", cell.x, cell.y)
            }
            BubbleError::LeavesCamp => {
                write!(f, "the camp is still standing: pack up to go farther")
            }
            BubbleError::OutOfSight => write!(f, "there is no such creature in sight"),
            BubbleError::OutOfReach => write!(f, "that is out of reach"),
            BubbleError::Refused(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for BubbleError {}

impl Bubble {
    /// Drops in: the bubble around the party at the world's current minute,
    /// at the player's seat when it is camped. The world is not changed.
    pub fn drop_in(world: &World, gen: &WorldGen) -> Result<Bubble, BubbleError> {
        if gen.seed != world.game_seed() {
            return Err(BubbleError::SeedMismatch {
                world: world.game_seed(),
                ground: gen.seed,
            });
        }
        let (halted, road) = party_cell(world, gen)?;
        let party = world.camp_seat().unwrap_or(halted);
        let centre = party.chunk();
        let chunks: BTreeMap<ChunkCoord, Chunk> = bubble_chunks(centre)
            .into_iter()
            .map(|coord| (coord, gen.chunk(coord)))
            .collect();
        let minute = world.absolute_minute();
        let people = people_in(world, gen, &chunks, minute);
        let mut bubble = Bubble {
            minute,
            seed: gen.seed,
            centre,
            party,
            road,
            chunks,
            people,
            mobs: Vec::new(),
            mob_quarters: minute * u64::from(QUARTERS_PER_MINUTE),
        };
        bubble.fill_with_mobs(world, gen, &bubble_chunks(centre));
        bubble.call_wraiths(world, gen, &bubble_chunks(centre));
        Ok(bubble)
    }

    /// A bubble as saved (roadmap step 70): its moment, its middle chunk,
    /// the party, the people and the creatures where they stood, with its
    /// chunks generated
    /// again on `gen`. The same ground and state give the same bubble.
    pub fn restore(gen: &WorldGen, saved: &GroundSave) -> Bubble {
        Bubble {
            minute: saved.minute,
            seed: gen.seed,
            centre: saved.centre,
            party: saved.party,
            road: saved.road.clone(),
            chunks: bubble_chunks(saved.centre)
                .into_iter()
                .map(|coord| (coord, gen.chunk(coord)))
                .collect(),
            people: saved.people.clone(),
            mobs: saved.mobs.clone(),
            mob_quarters: saved.mob_quarters,
        }
    }

    /// Puts the people of the bubble where the world has them now. Someone
    /// idling moves with no minute passing ([`World::let_idle`]).
    pub fn place_people(&mut self, world: &World, gen: &WorldGen) {
        self.people = people_in(world, gen, &self.chunks, self.minute);
    }

    /// The chunk holding `cell`, when it is in the bubble.
    pub fn chunk(&self, cell: WorldCell) -> Option<&Chunk> {
        self.chunks.get(&cell.chunk())
    }

    /// The height and flags of a cell of the bubble.
    pub fn cell(&self, cell: WorldCell) -> Option<(i16, u8)> {
        let (x, y) = cell.in_chunk();
        self.chunk(cell).map(|c| (c.height(x, y), c.flags(x, y)))
    }

    /// What one whole step into `cell` costs off the road, in quarter-seconds
    /// ([`step_quarters`]): the pace of the road on a road cell or in a town,
    /// otherwise of the map cell it lies in. `None` outside the bubble.
    pub fn step_cost(&self, gen: &WorldGen, cell: WorldCell) -> Option<u32> {
        let (_, flags) = self.cell(cell)?;
        if flags & STAMP != 0 {
            return Some(step_quarters(Terrain::Road));
        }
        Some(step_quarters(step_terrain(
            flags,
            gen.field().terrain(cell.map_cell()),
        )))
    }

    /// How far along the road the party's cell is, as the journey counts it:
    /// the nearest point of the road's line to the cell, as a share of the
    /// line, times the road's length, rounded to the nearest walk-minute and
    /// held short of the road's end. `None` off the road. A camped party is
    /// where it left the road, wherever in its camp the player walks.
    pub fn walked(&self, world: &World, gen: &WorldGen) -> Result<Option<Distance>, BubbleError> {
        let Some(spot) = &self.road else {
            return Ok(None);
        };
        let journey = world.journey.ok_or(BubbleError::Stale)?;
        if journey.from != spot.from || journey.to != spot.to {
            return Err(BubbleError::Stale);
        }
        if world.camped {
            return Ok(Some(journey.walked));
        }
        let (track, reversed) = journey_track(world, gen, spot.from, spot.to)?;
        let line_length = track.length();
        let near = if reversed {
            line_length - spot.along
        } else {
            spot.along
        };
        let on_line = track.along_of(self.party, near);
        let along = if reversed {
            line_length - on_line
        } else {
            on_line
        };
        Ok(Some(walked_for(along, line_length, journey.length)))
    }

    /// Keeps the party's chunk in the middle of the bubble, generating the
    /// chunks that come into reach and dropping those that leave it, and
    /// places the people again when the clock has moved or the bubble has.
    /// Creatures leave with their chunk and come with a new one, and are all
    /// drawn afresh when the clock has jumped ([`CATCH_UP_MINUTES`]).
    /// Wraiths come with a new chunk and on each new hour, and go when their
    /// time is over.
    pub(crate) fn follow(&mut self, world: &World, gen: &WorldGen) {
        let centre = self.party.chunk();
        let moved = centre != self.centre;
        let mut fresh = Vec::new();
        if moved {
            let wanted = bubble_chunks(centre);
            self.chunks.retain(|coord, _| wanted.contains(coord));
            for coord in wanted {
                self.chunks.entry(coord).or_insert_with(|| {
                    fresh.push(coord);
                    gen.chunk(coord)
                });
            }
            self.centre = centre;
            let chunks = &self.chunks;
            self.mobs.retain(|m| chunks.contains_key(&m.cell.chunk()));
        }
        let minute = world.absolute_minute();
        let hour = u64::from(crate::MINUTES_PER_HOUR);
        let new_hour = minute / hour != self.minute / hour;
        if minute.abs_diff(self.minute) > CATCH_UP_MINUTES {
            self.mobs.clear();
            fresh = bubble_chunks(centre);
        }
        if moved || minute != self.minute {
            self.minute = minute;
            self.people = people_in(world, gen, &self.chunks, minute);
        }
        self.fill_with_mobs(world, gen, &fresh);
        if new_hour {
            fresh = bubble_chunks(centre);
        }
        self.call_wraiths(world, gen, &fresh);
    }

    /// Pulls out: the party's cell back to the macro level. On a road, the
    /// journey's `walked` becomes [`Bubble::walked`]; nothing else of the
    /// world changes.
    pub fn pull_out(&self, world: &mut World, gen: &WorldGen) -> Result<(), BubbleError> {
        if let Some(walked) = self.walked(world, gen)? {
            if let Some(journey) = world.journey.as_mut() {
                journey.walked = walked;
            }
        }
        Ok(())
    }
}
