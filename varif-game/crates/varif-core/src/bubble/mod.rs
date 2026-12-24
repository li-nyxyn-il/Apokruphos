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
use crate::chunk::{cells_join, Chunk, BLOCKED, ROAD, STAMP};
use crate::command::{Command, CommandError, Event};
use crate::data::WorldFile;
use crate::ids::{PersonId, PlaceId};
use crate::maps::WorldMaps;
use crate::offroad::{step_quarters, step_terrain, MacroField, QUARTERS_PER_MINUTE};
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
            field: OnceLock::new(),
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
        bubble.call_wraiths(world, &bubble_chunks(centre));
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

    /// Steps the party one cell, to the next-door cell `to`, and moves the
    /// world with it (C2 step 35).
    ///
    /// The party walks where the ground lets it, and which road it is on
    /// follows from the cell it stands on:
    ///
    /// - **Along a road**, the step's new place along the road's line, as a
    ///   walk-minute of the road ([`Bubble::walked`]), goes to the world as
    ///   [`Command::WalkRoad`]: a step further along walks on, a step back
    ///   turns the party around, and a step onto the gate at either end
    ///   arrives. Most steps stay inside the same walk-minute and spend no
    ///   time; the minute is spent on the step that reaches the next one, so
    ///   a whole road walked cell by cell spends just the minutes, fatigue
    ///   and daily encounter rolls of fast-travelling it.
    /// - **Where roads meet**, a step onto a cell that only another road
    ///   runs through takes that road ([`Command::JoinRoad`]). While roads
    ///   share their cells, the party counts as on the first of them.
    /// - **Off the road** and across open country, a step is a
    ///   [`Command::StepOffRoad`], and a step onto any road takes it.
    /// - **In a town**, a step is a [`Command::StepInTown`]. A town is
    ///   entered and left by its gates.
    /// - **In a camp** the party has pitched, a step goes anywhere in it that
    ///   nothing stands. The world hears nothing of it and no time passes.
    ///
    /// Then the bubble follows the party: when it steps into another chunk,
    /// that chunk becomes the middle, the chunks still in reach are kept and
    /// the new ones generated. If the world refuses the walk, the party does
    /// not move.
    pub fn step(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to: WorldCell,
    ) -> Result<Vec<Event>, BubbleError> {
        self.step_paying(world, gen, to, None)
    }

    /// [`Bubble::step`], paying `quarters` of game time for a step off the
    /// road or across country in place of one whole cell's
    /// ([`step_quarters`]), when given. A front end walking freely pays for
    /// the distance it walked, so a diagonal costs what its straight length
    /// does, not the two cells it crosses. Steps along the road are paid by
    /// how far along the road's line they reach, as before.
    pub fn step_paying(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to: WorldCell,
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        // The step's minutes pass for the clock, not for people's legs, or
        // they would hurry whenever the party walks ([`crate::idle`]).
        world.stepping = true;
        let stepped = self.take_step(world, gen, to, quarters);
        world.stepping = false;
        stepped
    }

    fn take_step(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to: WorldCell,
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        if world.camped {
            return self.step_in_camp(world, gen, to, quarters);
        }
        if self.catch_up(world, gen)? {
            return Ok(Vec::new());
        }
        let here = self.party;
        if here.x.abs_diff(to.x) + here.y.abs_diff(to.y) != 1 {
            return Err(BubbleError::NotNextDoor);
        }
        // Every step is refused off foot, also those that cover no whole
        // walk-minute and so send the world nothing.
        // A walk inside a town is on foot whatever the party travels by.
        if self.grid_cell(world, to).is_none() {
            if world.ride.is_some() {
                return Err(BubbleError::Refused(CommandError::InCaravan));
            }
            if world.travel_mode != TravelMode::OnFoot {
                return Err(BubbleError::Refused(CommandError::NotOnFoot));
            }
        }
        let (Some(from_cell), Some(to_cell)) = (self.cell(here), self.cell(to)) else {
            return Err(BubbleError::CannotStep(to));
        };
        if !cells_join(self.stood_on(here, from_cell), to_cell) {
            return Err(BubbleError::CannotStep(to));
        }
        let mut events = if world.off_road.is_some() {
            self.step_across_country(world, gen, to_cell, to, quarters)?
        } else {
            match self.road.clone() {
                Some(spot) => self.step_on_road(world, gen, &spot, to, to_cell, quarters)?,
                None => self.step_from_place(world, gen, to, to_cell, quarters)?,
            }
        };
        // The creatures live through the step at its price, on the road too,
        // where the world's own clock moves only on whole minutes.
        let passed = quarters
            .or_else(|| self.step_cost(gen, to))
            .unwrap_or_default();
        self.follow(world, gen);
        // One surprise a step: when the world stopped the party on the road,
        // the creatures wait.
        let stopped = events
            .iter()
            .any(|e| matches!(e, Event::RoadEncounter { .. } | Event::FightBegan { .. }));
        if !stopped {
            // Refused, the attacker is still there for the next step; the
            // party's own step stands.
            events.extend(self.live(world, passed).unwrap_or_default());
        }
        Ok(events)
    }

    fn step_in_camp(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to: WorldCell,
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        let here = self.party;
        if here.x.abs_diff(to.x) + here.y.abs_diff(to.y) != 1 {
            return Err(BubbleError::NotNextDoor);
        }
        let (Some(from_cell), Some(to_cell)) = (self.cell(here), self.cell(to)) else {
            return Err(BubbleError::CannotStep(to));
        };
        let camp = world.camp.as_ref();
        let taken = camp.is_some_and(|camp| camp.solid().any(|cell| cell == to));
        if taken || !cells_join(self.stood_on(here, from_cell), to_cell) {
            return Err(BubbleError::CannotStep(to));
        }
        let inside = match camp {
            Some(camp) => camp.in_its_grounds(to),
            // A rough halt, or a camp from before camps were laid out.
            None => {
                let (halted, _) = party_cell(world, gen)?;
                let (x, y) = (to.x - halted.x, to.y - halted.y);
                x.pow(2) + y.pow(2) <= CAMP_GROUNDS.pow(2)
            }
        };
        if !inside {
            return Err(BubbleError::LeavesCamp);
        }
        let passed = quarters
            .or_else(|| self.step_cost(gen, to))
            .unwrap_or_default();
        self.party = to;
        self.follow(world, gen);
        self.live(world, passed)
    }

    /// The party's own cell as it stands on it. Travel across country and
    /// an old save know nothing of props, so either can leave the party in a
    /// tree's cell; it can always step out of one.
    fn stood_on(&self, here: WorldCell, (height, flags): (i16, u8)) -> (i16, u8) {
        let (x, y) = here.in_chunk();
        let in_a_prop = self.chunk(here).is_some_and(|c| c.prop(x, y).is_some());
        (height, if in_a_prop { flags & !BLOCKED } else { flags })
    }

    fn step_on_road(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        spot: &RoadSpot,
        to: WorldCell,
        to_cell: (i16, u8),
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        let on_road = to_cell.1 & ROAD != 0;
        let journey = world.journey.ok_or(BubbleError::Stale)?;
        if journey.from != spot.from || journey.to != spot.to {
            return Err(BubbleError::Stale);
        }
        let (track, reversed) = journey_track(world, gen, spot.from, spot.to)?;
        let (start, end) = track.ends();
        let (from_gate, to_gate) = if reversed { (end, start) } else { (start, end) };
        if to != from_gate && to != to_gate {
            if to_cell.1 & STAMP != 0 {
                if self.party != from_gate {
                    return self.enter_by_gate(world, gen, to);
                }
                // Back into the town the party has only just set out from.
                let mut events = world
                    .apply(Command::WalkRoad {
                        to: spot.from,
                        walked: journey.length,
                    })
                    .map_err(BubbleError::Refused)?;
                self.road = None;
                if !world.is_barred() {
                    events.extend(self.step_in_town(world, to, quarters)?);
                }
                return Ok(events);
            }
            let own = world_line(world, gen, spot.from, spot.to)?;
            if !on_road || !own.touches(to) {
                let others = if on_road {
                    open_lines(world, lines_at(world, gen, to))?
                } else {
                    Vec::new()
                };
                return match others.first() {
                    Some(line) => self.take_road(world, line, to),
                    None => self.step_off(world, gen, to_cell, to, quarters),
                };
            }
        }
        let line_length = track.length();
        let length = journey.length;
        let (along, target) = if to == to_gate {
            (line_length, length)
        } else if to == from_gate {
            (0, Distance::ZERO)
        } else {
            let near = if reversed {
                line_length - spot.along
            } else {
                spot.along
            };
            let on_line = track.along_of(to, near);
            let along = if reversed {
                line_length - on_line
            } else {
                on_line
            };
            (along, walked_for(along, line_length, length))
        };
        let command = if to == from_gate {
            // Back through the gate the party left by: turn around and walk
            // the rest of the way back.
            Some(Command::WalkRoad {
                to: spot.from,
                walked: length,
            })
        } else if target > journey.walked {
            Some(Command::WalkRoad {
                to: spot.to,
                walked: target,
            })
        } else if target < journey.walked {
            Some(Command::WalkRoad {
                to: spot.from,
                walked: length - target,
            })
        } else {
            None
        };
        let events = match command {
            Some(command) => world.apply(command).map_err(BubbleError::Refused)?,
            None => Vec::new(),
        };
        self.party = to;
        self.road = world.journey.map(|now| RoadSpot {
            from: now.from,
            to: now.to,
            along: if now.from == spot.from {
                along
            } else {
                line_length - along
            },
        });
        Ok(events)
    }

    /// Puts the bubble right when the world has moved the party without it:
    /// turned away at a gate, walked across the town by an order, or taken
    /// somewhere. Says whether the party stands somewhere else now.
    fn catch_up(&mut self, world: &World, gen: &WorldGen) -> Result<bool, BubbleError> {
        let same_road = match (&self.road, world.journey) {
            (Some(spot), Some(now)) => (spot.from, spot.to) == (now.from, now.to),
            (None, None) => true,
            _ => false,
        };
        let in_a_grid = !world.away()
            && world
                .place(world.party_at)
                .is_some_and(|p| p.grid.is_some());
        if same_road && !in_a_grid && world.off_road.is_none() {
            return Ok(false);
        }
        let (cell, road) = party_cell(world, gen)?;
        self.road = road;
        if cell == self.party {
            return Ok(false);
        }
        self.party = cell;
        self.follow(world, gen);
        Ok(true)
    }

    /// The cell of the party's town grid that `cell` is, when the party is
    /// in a town and `cell` lies inside it.
    fn grid_cell(&self, world: &World, cell: WorldCell) -> Option<(u32, u32)> {
        if world.away() {
            return None;
        }
        cell_of_grid(world.place(world.party_at)?.grid.as_ref()?, cell)
    }

    /// One step inside the party's town.
    fn step_in_town(
        &mut self,
        world: &mut World,
        to: WorldCell,
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        let cell = self
            .grid_cell(world, to)
            .ok_or(BubbleError::CannotStep(to))?;
        let events = world
            .apply(Command::StepInTown {
                cell,
                quarters: quarters.unwrap_or(step_quarters(Terrain::Road)),
            })
            .map_err(BubbleError::Refused)?;
        self.party = to;
        Ok(events)
    }

    /// A step while at a place: across its town, or out of it. Out of a town
    /// is by a gate only. The step takes a road that leaves here if it goes
    /// onto one, and otherwise goes out into open country, with the first
    /// road out by this gate as the one it left.
    fn step_from_place(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to: WorldCell,
        to_cell: (i16, u8),
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        if self.grid_cell(world, to).is_some() {
            return self.step_in_town(world, to, quarters);
        }
        let here = self.party;
        let from = world.party_at;
        let place = world.place(from).ok_or(BubbleError::NotInWorld(from))?;
        let from_key = place.key.clone();
        let gate = match &place.grid {
            Some(grid) => Some(
                cell_of_grid(grid, here)
                    .and_then(|cell| gate_at(place, cell))
                    .ok_or(BubbleError::CannotStep(to))?,
            ),
            None => None,
        };
        let on_road = if to_cell.1 & ROAD != 0 {
            lines_at(world, gen, to)
        } else {
            Vec::new()
        };
        // The roads out of here that run through the cell. A town's start at
        // the gate the party stands in.
        let leaving: Vec<&RoadLine> = on_road
            .iter()
            .copied()
            .filter(|line| match gate {
                Some(_) => {
                    (line.from == from_key && line.start() == here)
                        || (line.to == from_key && line.end() == here)
                }
                None => line.from == from_key || line.to == from_key,
            })
            .collect();
        if !leaving.is_empty() {
            let line = open_lines(world, leaving)?[0];
            let (track, reversed) = (RoadTrack::of(line), line.from != from_key);
            let toward = if reversed { &line.from } else { &line.to };
            let dest = place_id(world, toward).ok_or(BubbleError::NotInWorld(from))?;
            let line_length = track.length();
            let on_line = track.along_of(to, if reversed { line_length } else { 0 });
            let along = if reversed {
                line_length - on_line
            } else {
                on_line
            };
            let length = world
                .road_between(from, dest)
                .ok_or(BubbleError::NoRoadShape { from, to: dest })?
                .length;
            let walked = walked_for(along, line_length, length);
            let events = world
                .apply(Command::WalkRoad { to: dest, walked })
                .map_err(BubbleError::Refused)?;
            self.party = to;
            self.road = world.journey.map(|now| RoadSpot {
                from: now.from,
                to: now.to,
                along,
            });
            return Ok(events);
        }
        // Open country, or a road that only passes by.
        let dest = world
            .neighbours(from)
            .into_iter()
            .map(|(other, _)| other)
            .find(|&other| {
                let key = world.place(other).map(|p| p.key.as_str());
                gate.is_none() || place.gate_for(key) == gate
            })
            .ok_or(BubbleError::CannotStep(to))?;
        // Both commands or neither, so a refused step leaves the party in
        // the town.
        let (mut after, mut moved) = (world.clone(), self.clone());
        let mut events = after
            .apply(Command::WalkRoad {
                to: dest,
                walked: Distance::ZERO,
            })
            .map_err(BubbleError::Refused)?;
        events.extend(moved.step_off(&mut after, gen, to_cell, to, quarters)?);
        if let Some(line) = on_road.first() {
            if after.fight.is_none() {
                events.extend(moved.take_road(&mut after, line, to)?);
            }
        }
        (*world, *self) = (after, moved);
        Ok(events)
    }

    /// Takes the road of `line` at `to`, one of its cells: from open country,
    /// or from the road under way. The party walks on the way it was going:
    /// along the line as it ran when it was on it already, otherwise away
    /// from the nearer end. At either end of the line the party arrives.
    fn take_road(
        &mut self,
        world: &mut World,
        line: &RoadLine,
        to: WorldCell,
    ) -> Result<Vec<Event>, BubbleError> {
        let track = RoadTrack::of(line);
        let line_length = track.length();
        let on_line = track.nearest(to);
        let before = line
            .touches(self.party)
            .then(|| track.nearest(self.party))
            .filter(|&before| before != on_line);
        let forward = before.map_or(2 * on_line <= line_length, |before| before < on_line);
        let end = |key: &str| place_id(world, key).ok_or(BubbleError::CannotStep(to));
        let (start_id, end_id) = (end(&line.from)?, end(&line.to)?);
        let (from, toward, along) = if forward {
            (start_id, end_id, on_line)
        } else {
            (end_id, start_id, line_length - on_line)
        };
        let length = world
            .road_between(from, toward)
            .ok_or(BubbleError::NoRoadShape { from, to: toward })?
            .length;
        let mut events = world
            .apply(Command::JoinRoad {
                from,
                to: toward,
                walked: walked_for(along, line_length, length),
            })
            .map_err(BubbleError::Refused)?;
        let arriving = [(line.start(), start_id), (line.end(), end_id)]
            .into_iter()
            .find_map(|(cell, id)| (cell == to).then_some(id));
        if let Some(at) = arriving {
            // Too tired for the last minute, the party stands at the end of
            // the road without having come in.
            events.extend(
                world
                    .apply(Command::WalkRoad {
                        to: at,
                        walked: length,
                    })
                    .unwrap_or_default(),
            );
        }
        self.party = to;
        self.road = world.journey.map(|now| RoadSpot {
            from: now.from,
            to: now.to,
            along: if now.from == from {
                along
            } else {
                line_length - along
            },
        });
        Ok(events)
    }

    /// Into a town from outside, when `to` is one of its gates: by the last
    /// minute of a road that comes in there.
    fn enter_by_gate(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to: WorldCell,
    ) -> Result<Vec<Event>, BubbleError> {
        let (at, gate) = (0..world.places.len() as u32)
            .map(PlaceId)
            .find_map(|id| {
                let place = world.place(id)?;
                let cell = cell_of_grid(place.grid.as_ref()?, to)?;
                Some((id, gate_at(place, cell)?))
            })
            .ok_or(BubbleError::CannotStep(to))?;
        let mut roads: Vec<PlaceId> = world
            .neighbours(at)
            .into_iter()
            .map(|(other, _)| other)
            .filter(|&other| {
                let key = world.place(other).map(|p| p.key.as_str());
                world.place(at).and_then(|p| p.gate_for(key)) == Some(gate)
            })
            .collect();
        // The road the party is on or left, when it comes in here.
        let last = world.journey.or(world.off_road.map(|off| off.left));
        roads.sort_by_key(|&other| !last.is_some_and(|j| j.from == other || j.to == other));
        let mut refused = BubbleError::CannotStep(to);
        for from in roads {
            if let Some(closed) = world.closed_crossing(from, at) {
                refused = BubbleError::Refused(closed);
                continue;
            }
            let length = world
                .road_between(from, at)
                .map_or(1, |r| r.length.walk_minutes());
            let mut after = world.clone();
            let mut events = after
                .apply(Command::JoinRoad {
                    from,
                    to: at,
                    walked: Distance::from_walk_minutes(length.saturating_sub(1)),
                })
                .map_err(BubbleError::Refused)?;
            events.extend(
                after
                    .apply(Command::WalkRoad {
                        to: at,
                        walked: Distance::from_walk_minutes(length),
                    })
                    .map_err(BubbleError::Refused)?,
            );
            *world = after;
            let (cell, road) = party_cell(world, gen)?;
            (self.party, self.road) = (cell, road);
            return Ok(events);
        }
        Err(refused)
    }

    /// Sets out from the party's town on the road to `toward`, as
    /// [`Command::WalkRoad`] does with nothing walked yet: walking to the
    /// gate that faces the road first if the party is not standing at it.
    /// The party then stands on the road's first cell, its gate. Needed
    /// where roads leave a town by the same gate along the same cells, and
    /// open to any road with a shape.
    pub fn set_out(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        toward: PlaceId,
    ) -> Result<Vec<Event>, BubbleError> {
        if self.road.is_some() || world.journey.is_some() {
            return Err(BubbleError::Stale);
        }
        let from = world.party_at;
        let (track, reversed) = journey_track(world, gen, from, toward)?;
        let (start, end) = track.ends();
        let events = world
            .apply(Command::WalkRoad {
                to: toward,
                walked: Distance::ZERO,
            })
            .map_err(BubbleError::Refused)?;
        self.party = if reversed { end } else { start };
        self.road = world.journey.map(|now| RoadSpot {
            from: now.from,
            to: now.to,
            along: 0,
        });
        self.follow(world, gen);
        Ok(events)
    }

    /// One step off the road or across country, paid at the pace of the
    /// cell entered ([`crate::offroad`]).
    fn step_off(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to_cell: (i16, u8),
        to: WorldCell,
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        let terrain = step_terrain(to_cell.1, gen.field().terrain(to.map_cell()));
        let events = world
            .apply(Command::StepOffRoad {
                cell: to,
                quarters: quarters.unwrap_or(step_quarters(terrain)),
                terrain,
            })
            .map_err(BubbleError::Refused)?;
        self.party = to;
        self.road = None;
        Ok(events)
    }

    /// A step while off the road (step 36): on across country, onto any road
    /// anywhere along it, or into a town by its gate.
    fn step_across_country(
        &mut self,
        world: &mut World,
        gen: &WorldGen,
        to_cell: (i16, u8),
        to: WorldCell,
        quarters: Option<u32>,
    ) -> Result<Vec<Event>, BubbleError> {
        let left = world.off_road.ok_or(BubbleError::Stale)?.left;
        if to_cell.1 & STAMP != 0 {
            return self.enter_by_gate(world, gen, to);
        }
        let mut roads = if to_cell.1 & ROAD != 0 {
            open_lines(world, lines_at(world, gen, to))?
        } else {
            Vec::new()
        };
        // Back onto the road it left, where that is one of them.
        let own = world_line(world, gen, left.from, left.to).ok();
        roads.sort_by_key(|&line| Some(line) != own);
        let mut events = self.step_off(world, gen, to_cell, to, quarters)?;
        // Something met on the last step is settled first; the next step
        // along the road takes it.
        if let (Some(line), None) = (roads.first(), &world.fight) {
            events.extend(self.take_road(world, line, to)?);
        }
        Ok(events)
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
        self.call_wraiths(world, &fresh);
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
