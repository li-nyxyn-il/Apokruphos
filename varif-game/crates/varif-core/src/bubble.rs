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
//! grid ([`World::npc_cell`]).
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

use crate::chunk::Chunk;
use crate::data::WorldFile;
use crate::ids::{PersonId, PlaceId};
use crate::maps::WorldMaps;
use crate::road_raster::{RoadLine, RoadNet};
use crate::scatter::{generate_world_chunk, ScatterTable};
use crate::space::{ChunkCoord, WorldCell, CHUNK_SIZE};
use crate::stamp::{generate_chunk_stamped, Stamps};
use crate::trip::NpcPosition;
use crate::units::Distance;
use crate::world::World;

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
}

impl WorldGen {
    /// The generated world of `file` on `maps` for `seed`. For a game, the
    /// seed is the world's [`World::game_seed`].
    pub fn new(seed: u64, file: &WorldFile, maps: WorldMaps) -> WorldGen {
        let stamps = Stamps::of(seed, file, &maps);
        WorldGen {
            seed,
            roads: RoadNet::of(file),
            stamps,
            maps,
            scatter: None,
        }
    }

    /// The same, with props scattered on the ground.
    pub fn with_scatter(mut self, table: ScatterTable) -> WorldGen {
        self.scatter = Some(table);
        self
    }

    /// One chunk of the generated world: ground, roads, town stamps, and
    /// props when there is a scatter table.
    pub fn chunk(&self, coord: ChunkCoord) -> Chunk {
        match &self.scatter {
            Some(table) => {
                generate_world_chunk(coord, &self.maps, &self.roads, &self.stamps, table)
            }
            None => generate_chunk_stamped(coord, &self.maps, &self.roads, &self.stamps),
        }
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

    /// The length of the line, in half cells.
    pub fn length(&self) -> i64 {
        *self.along.last().expect("a line has points")
    }

    /// The cell `s` half cells along the line from its `from` end (held to
    /// the line's ends). The point there lies on the line, so its cell is
    /// one of the road's cells.
    pub fn cell_at(&self, s: i64) -> WorldCell {
        let s = s.clamp(0, self.length());
        if self.points.len() == 1 {
            return half_to_cell(self.points[0], (1, 1));
        }
        // The last piece whose start is at or before `s`.
        let k = (self.along.partition_point(|&a| a <= s) - 1).min(self.points.len() - 2);
        let (a, b) = (self.points[k], self.points[k + 1]);
        let piece = self.along[k + 1] - self.along[k];
        let t = s - self.along[k];
        // The point a + (b - a) * t / piece, kept as a fraction over `piece`.
        let num = (a.0 * piece + (b.0 - a.0) * t, a.1 * piece + (b.1 - a.1) * t);
        half_to_cell(num, (piece, piece))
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

/// The cell holding the point `(num.0 / den.0, num.1 / den.1)` in half
/// cells.
fn half_to_cell(num: (i64, i64), den: (i64, i64)) -> WorldCell {
    WorldCell::new(
        num.0.div_euclid(2 * den.0) as i32,
        num.1.div_euclid(2 * den.1) as i32,
    )
}

/// Where the party is on a road in the bubble.
#[derive(Clone, Debug, PartialEq, Eq)]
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
        }
    }
}

impl std::error::Error for BubbleError {}

impl Bubble {
    /// Drops in: the bubble around the party at the world's current minute.
    /// The world is not changed.
    pub fn drop_in(world: &World, gen: &WorldGen) -> Result<Bubble, BubbleError> {
        if gen.seed != world.game_seed() {
            return Err(BubbleError::SeedMismatch {
                world: world.game_seed(),
                ground: gen.seed,
            });
        }
        let (party, road) = party_cell(world, gen)?;
        let centre = party.chunk();
        let reach = BUBBLE_SIDE / 2;
        let mut chunks = BTreeMap::new();
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let coord = ChunkCoord::new(centre.x + dx, centre.y + dy);
                chunks.insert(coord, gen.chunk(coord));
            }
        }
        let minute = world.absolute_minute();
        let people = (0..world.people.len())
            .filter(|&i| !world.people[i].in_party && !world.people[i].is_player())
            .filter_map(|i| {
                let id = PersonId(i as u32);
                let cell = person_cell(world, gen, id, minute)?;
                chunks.contains_key(&cell.chunk()).then_some((id, cell))
            })
            .collect();
        Ok(Bubble {
            minute,
            seed: gen.seed,
            centre,
            party,
            road,
            chunks,
            people,
        })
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

    /// How far along the road the party's cell is, as the journey counts it:
    /// the nearest point of the road's line to the cell, as a share of the
    /// line, times the road's length, rounded to the nearest walk-minute and
    /// held short of the road's end. `None` off the road.
    pub fn walked(&self, world: &World, gen: &WorldGen) -> Result<Option<Distance>, BubbleError> {
        let Some(spot) = &self.road else {
            return Ok(None);
        };
        let journey = world.journey.ok_or(BubbleError::Stale)?;
        if journey.from != spot.from || journey.to != spot.to {
            return Err(BubbleError::Stale);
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
        let length = i128::from(journey.length.walk_minutes());
        let walked = (2 * length * i128::from(along) + i128::from(line_length))
            / (2 * i128::from(line_length).max(1));
        let walked = walked.clamp(0, (length - 1).max(0)) as u32;
        Ok(Some(Distance::from_walk_minutes(walked)))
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

/// The track of the road a journey from `from` to `to` is on, and whether
/// the journey runs against the line's direction.
fn journey_track(
    world: &World,
    gen: &WorldGen,
    from: PlaceId,
    to: PlaceId,
) -> Result<(RoadTrack, bool), BubbleError> {
    let key = |id: PlaceId| world.place(id).map(|p| p.key.as_str()).unwrap_or("");
    let track = gen
        .track(key(from), key(to))
        .ok_or(BubbleError::NoRoadShape { from, to })?;
    let reversed = track.from != key(from);
    Ok((track, reversed))
}

/// The cell `along` (a distance from `from`, out of the road's `length`)
/// puts someone at on the road from `from` to `to`, and how far along the
/// line that is from `from`, in half cells.
fn road_cell(
    world: &World,
    gen: &WorldGen,
    from: PlaceId,
    to: PlaceId,
    along: Distance,
    length: Distance,
) -> Result<(WorldCell, i64), BubbleError> {
    let (track, reversed) = journey_track(world, gen, from, to)?;
    let line_length = track.length();
    let share = i128::from(line_length) * i128::from(along.walk_minutes())
        / i128::from(length.walk_minutes().max(1));
    let from_start = (share as i64).clamp(0, line_length);
    let on_line = if reversed {
        line_length - from_start
    } else {
        from_start
    };
    Ok((track.cell_at(on_line), from_start))
}

/// The party's cell, and its spot on the road when it is on one.
fn party_cell(world: &World, gen: &WorldGen) -> Result<(WorldCell, Option<RoadSpot>), BubbleError> {
    if let Some(journey) = world.journey {
        let (cell, along) = road_cell(
            world,
            gen,
            journey.from,
            journey.to,
            journey.walked,
            journey.length,
        )?;
        let spot = RoadSpot {
            from: journey.from,
            to: journey.to,
            along,
        };
        return Ok((cell, Some(spot)));
    }
    let at = world.party_at;
    let place = world.place(at).ok_or(BubbleError::NotInWorld(at))?;
    if let Some(grid) = &place.grid {
        let cell = world.party_cell().ok_or(BubbleError::NoPartyCell(at))?;
        return Ok((grid.world_cell(cell), None));
    }
    place_end(gen, &place.key)
        .map(|cell| (cell, None))
        .ok_or(BubbleError::NotInWorld(at))
}

/// Where a place with no grid stands: the end of the first shaped road
/// that meets it (`ASSUMPTION`).
fn place_end(gen: &WorldGen, key: &str) -> Option<WorldCell> {
    gen.roads.lines.iter().find_map(|line| {
        if line.from == key {
            Some(line.start())
        } else if line.to == key {
            Some(line.end())
        } else {
            None
        }
    })
}

/// Where a person other than the party stands at `minute`, when that is in
/// world space: on a shaped road, or on a cell of a town's grid.
fn person_cell(world: &World, gen: &WorldGen, id: PersonId, minute: u64) -> Option<WorldCell> {
    match world.npc_position_at(id, minute)? {
        NpcPosition::OnRoad { from, to, along } => {
            let length = world.road_between(from, to)?.length;
            road_cell(world, gen, from, to, along, length)
                .ok()
                .map(|(cell, _)| cell)
        }
        NpcPosition::At { place, .. } => {
            let grid = world.place(place)?.grid.as_ref()?;
            Some(grid.world_cell(world.npc_cell(id)?))
        }
    }
}
