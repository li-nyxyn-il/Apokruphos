//! Travel to any point of the world, whether a road leads there or not
//! (Casimir, 29 Dec 2026).
//!
//! The way is planned over the macro cost field ([`crate::MacroField`]), so
//! it goes round what nobody can climb and keeps by a road where that is
//! quicker. The field counts whole map cells and only goes along the grid, so
//! its way is then pulled straight: every stretch the party can walk in one
//! line for no more than the field asks becomes one [`Leg`].
//!
//! Where the point itself cannot be stood on, on a wall of rock or out at
//! sea, the way ends at the nearest place to it that the party can reach.
//!
//! On foot only, like all walking off the road. A party in a town goes out by
//! a gate first ([`CrossWay::out`]).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::bubble::{line_ends, party_cell, RoadTrack, WorldGen};
use crate::command::{Command, CommandError, Event};
use crate::ids::PlaceId;
use crate::knowledge::MapCell;
use crate::offroad::{biome_terrain, step_quarters, QUARTERS_PER_MINUTE};
use crate::space::{map_cell_centre, map_cell_origin, WorldCell, CELLS_PER_MAP_CELL};
use crate::units::{Distance, GameMinutes, Terrain, TravelMode};
use crate::way::Leg;
use crate::world::World;

/// How far apart the points of a line are looked at, in cells.
const LOOK: i64 = CELLS_PER_MAP_CELL as i64 / 4;

/// How far the party goes between two looks at what it has met, in cells:
/// about a quarter of an hour on open ground.
const PIECE: i64 = CELLS_PER_MAP_CELL as i64 / 2;

/// How far round a point nobody can stand on a place to stand is looked for,
/// in map cells. `ASSUMPTION`.
const ROUND: i32 = 48;

/// The largest pocket of ground, cut off from the party, that is told apart
/// from the country round it, in map cells.
const POCKET: usize = 4096;

/// How far inside its map cell the nearest point to the one asked for is
/// kept, in cells.
const MARGIN: i32 = 40;

/// A way across country from where the party stands to a point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrossWay {
    /// From a place: the road it goes out by, toward this place.
    pub out: Option<PlaceId>,
    /// Where the legs start.
    pub start: WorldCell,
    pub legs: Vec<Leg>,
    /// What the legs take, in quarter-seconds.
    pub quarters: u64,
    /// The point asked for cannot be reached, and the way ends as near to it
    /// as the party can come.
    pub short: bool,
}

impl CrossWay {
    /// Where it ends.
    pub fn end(&self) -> WorldCell {
        self.legs.last().map_or(self.start, |leg| leg.cell)
    }

    /// How long it takes, in minutes.
    pub fn minutes(&self) -> u64 {
        self.quarters.div_ceil(u64::from(QUARTERS_PER_MINUTE))
    }
}

/// How far apart two cells are, in cells.
pub(crate) fn straight(a: WorldCell, b: WorldCell) -> i64 {
    let (dx, dy) = (
        i64::from(b.x) - i64::from(a.x),
        i64::from(b.y) - i64::from(a.y),
    );
    (dx * dx + dy * dy).isqrt()
}

/// The cell `i` parts of `n` along the line from `a` to `b`.
fn between(a: WorldCell, b: WorldCell, i: i64, n: i64) -> WorldCell {
    let at = |a: i32, b: i32| {
        let (a, b) = (i64::from(a), i64::from(b));
        (a + (b - a) * i / n) as i32
    };
    WorldCell::new(at(a.x, b.x), at(a.y, b.y))
}

/// One point of the field's way, before it is pulled straight.
#[derive(Clone, Copy)]
struct Stop {
    cell: WorldCell,
    /// It is on a road, and so is the stretch to the next that is.
    road: bool,
}

/// The way across the ground of `gen`.
struct Ground<'a> {
    gen: &'a WorldGen,
    /// The party stands here, whatever the field says of it.
    home: MapCell,
}

impl Ground<'_> {
    /// The ground at a cell for somebody walking off the road, or `None`
    /// where nobody can.
    fn at(&self, cell: WorldCell) -> Option<Terrain> {
        let m = cell.map_cell();
        match self.gen.field().terrain(m) {
            Some(Terrain::Road) => Some(
                self.gen
                    .maps
                    .biome_at(cell)
                    .map_or(Terrain::Rough, biome_terrain),
            ),
            None if m == self.home => Some(Terrain::Rough),
            terrain => terrain,
        }
    }

    /// What the straight line between two cells takes off the road, or `None`
    /// when something is in the way.
    fn line(&self, a: WorldCell, b: WorldCell) -> Option<u64> {
        let cells = straight(a, b);
        let looks = (cells / LOOK).max(1);
        let mut paces = 0u64;
        for i in 0..looks {
            let terrain = self.at(between(a, b, 2 * i + 1, 2 * looks))?;
            paces += u64::from(step_quarters(terrain));
        }
        Some(cells as u64 * paces / looks as u64)
    }

    /// What going from one stop to the next takes, by the road if both are on
    /// it.
    fn hop(&self, a: Stop, b: Stop) -> Option<u64> {
        if a.road && b.road {
            return Some(straight(a.cell, b.cell) as u64 * u64::from(step_quarters(Terrain::Road)));
        }
        self.line(a.cell, b.cell)
    }

    /// Pulls the way through `stops` straight. Each leg goes as far as one
    /// line can for no more than the stops it leaves out would take, looking
    /// at the far end first and then ever nearer.
    fn pull(&self, stops: &[Stop]) -> Option<Vec<Leg>> {
        let mut upto = vec![0u64];
        for pair in stops.windows(2) {
            upto.push(upto.last()? + self.hop(pair[0], pair[1])?);
        }
        let mut legs = Vec::new();
        let mut i = 0;
        while i + 1 < stops.len() {
            let mut j = stops.len() - 1;
            let (quarters, terrain) = loop {
                if j == i + 1 {
                    let road = stops[i].road && stops[j].road;
                    let terrain = if road { Terrain::Road } else { Terrain::Open };
                    break (upto[j] - upto[i], terrain);
                }
                match self.line(stops[i].cell, stops[j].cell) {
                    Some(line) if line <= upto[j] - upto[i] => break (line, Terrain::Open),
                    _ => j = i + 1 + (j - i - 1) * 3 / 4,
                }
            };
            legs.push(Leg {
                cell: stops[j].cell,
                quarters: u32::try_from(quarters).ok()?,
                terrain,
            });
            i = j;
        }
        Some(legs)
    }

    /// The field's way through `cells`, from `start` to `end`: along the
    /// road's own line where it keeps to one, otherwise from the middle of
    /// one map cell to the next.
    fn stops(&self, cells: &[MapCell], start: Stop, end: WorldCell) -> Vec<Stop> {
        let field = self.gen.field();
        let on_road: BTreeSet<MapCell> = cells
            .iter()
            .copied()
            .filter(|&m| field.terrain(m) == Some(Terrain::Road))
            .collect();
        let mut roads: BTreeMap<MapCell, (i64, WorldCell)> = BTreeMap::new();
        if !on_road.is_empty() {
            for line in &self.gen.roads.lines {
                let track = RoadTrack::of(line);
                // Half cells: twice the cells.
                for s in (0..=track.length()).step_by(LOOK as usize) {
                    let cell = track.cell_at(s);
                    let m = cell.map_cell();
                    if !on_road.contains(&m) {
                        continue;
                    }
                    let off = straight(cell, map_cell_centre(m));
                    let nearest = roads.entry(m).or_insert((off, cell));
                    *nearest = (*nearest).min((off, cell));
                }
            }
        }
        let mut stops = vec![start];
        let inner = cells.len().saturating_sub(1);
        for m in cells.iter().take(inner).skip(1) {
            stops.push(match roads.get(m) {
                Some(&(_, cell)) => Stop { cell, road: true },
                None => Stop {
                    cell: map_cell_centre(*m),
                    road: false,
                },
            });
        }
        stops.push(Stop {
            cell: end,
            road: false,
        });
        stops
    }
}

/// The map cells of the way from `from` to `to`, both ends in it.
fn field_way(gen: &WorldGen, from: WorldCell, to: WorldCell) -> Option<Vec<MapCell>> {
    let field = gen.field();
    let (a, b) = (from.map_cell(), to.map_cell());
    if a == b {
        return Some(vec![a]);
    }
    if field.terrain(a).is_none() {
        // The party has got somewhere the field says nobody can.
        return field.reach_from(a).path(b);
    }
    field.route(from, to).map(|route| route.cells)
}

/// The nearest cell to `to` that the party can walk to from `from`, and the
/// map cells of the way there. For a `to` nobody can stand on.
fn nearest_way(
    gen: &WorldGen,
    from: WorldCell,
    to: WorldCell,
) -> Option<(WorldCell, Vec<MapCell>)> {
    let field = gen.field();
    let middle = to.map_cell();
    // The cell of a map cell that is nearest to `to`.
    let nearest_in = |m: MapCell| {
        let corner = map_cell_origin(m);
        let held = |v: i32, low: i32| v.clamp(low + MARGIN, low + CELLS_PER_MAP_CELL - 1 - MARGIN);
        WorldCell::new(held(to.x, corner.x), held(to.y, corner.y))
    };
    let mut round: Vec<(i64, MapCell, WorldCell)> = (-ROUND..=ROUND)
        .flat_map(|dy| (-ROUND..=ROUND).map(move |dx| (dx, dy)))
        .map(|(dx, dy)| MapCell::new(middle.x + dx, middle.y + dy))
        .filter(|&m| field.terrain(m).is_some())
        .map(|m| (straight(nearest_in(m), to), m, nearest_in(m)))
        .collect();
    round.sort_unstable();
    // The pockets found cut off from the party.
    let mut cut_off: BTreeSet<MapCell> = BTreeSet::new();
    for (_, m, cell) in round {
        if cut_off.contains(&m) {
            continue;
        }
        if let Some(cells) = field_way(gen, from, cell) {
            return Some((cell, cells));
        }
        let mut open = VecDeque::from([m]);
        cut_off.insert(m);
        while let Some(at) = open.pop_front().filter(|_| cut_off.len() < POCKET * 4) {
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let next = MapCell::new(at.x + dx, at.y + dy);
                if field.terrain(next).is_some() && cut_off.insert(next) {
                    open.push_back(next);
                }
            }
        }
    }
    None
}

/// The road the party goes out of its place by to make for `to`: the open one
/// that is nearest to it a little way out, and where it starts.
fn way_out(world: &World, gen: &WorldGen, to: WorldCell) -> Option<(PlaceId, WorldCell)> {
    let here = world.party_at;
    gen.roads
        .lines
        .iter()
        .filter_map(|line| {
            let (a, b) = line_ends(world, line)?;
            let track = RoadTrack::of(line);
            // Half cells: twice the cells.
            let out = 2 * i64::from(CELLS_PER_MAP_CELL);
            let (toward, start, along) = if a == here {
                (b, line.start(), out)
            } else if b == here {
                (a, line.end(), track.length() - out)
            } else {
                return None;
            };
            world.road_between(here, toward)?;
            world
                .closed_crossing(here, toward)
                .is_none()
                .then(|| (straight(track.cell_at(along), to), toward, start))
        })
        .min()
        .map(|(_, toward, start)| (toward, start))
}

/// The way on foot from where the party stands to `to`, or as near to it as
/// the party can come. `None` when it can come no nearer.
pub fn way_across(world: &World, gen: &WorldGen, to: WorldCell) -> Option<CrossWay> {
    let (out, start, road) = if world.away() {
        let (cell, _) = party_cell(world, gen).ok()?;
        (None, cell, world.journey.is_some())
    } else {
        let (toward, start) = way_out(world, gen, to)?;
        (Some(toward), start, true)
    };
    let ground = Ground {
        gen,
        home: start.map_cell(),
    };
    let (end, legs) = way_from(&ground, Stop { cell: start, road }, to)?;
    Some(CrossWay {
        out,
        start,
        quarters: legs.iter().map(|leg| u64::from(leg.quarters)).sum(),
        legs,
        short: end != to,
    })
}

/// The legs from `start` to `to`, or to the nearest point to it, and where
/// they end.
fn way_from(ground: &Ground, start: Stop, to: WorldCell) -> Option<(WorldCell, Vec<Leg>)> {
    let gen = ground.gen;
    let from = start.cell;
    let standable = gen.field().terrain(to.map_cell()).is_some() || to.map_cell() == ground.home;
    let direct = standable.then(|| field_way(gen, from, to)).flatten();
    let (end, cells) = match direct {
        Some(cells) => (to, cells),
        None => nearest_way(gen, from, to)?,
    };
    if end == from {
        return Some((end, Vec::new()));
    }
    Some((end, ground.pull(&ground.stops(&cells, start, end))?))
}

/// What came of one order to cross country.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crossed {
    pub events: Vec<Event>,
    /// The party stands where the way ends.
    pub arrived: bool,
    /// The way ends short of the point asked for ([`CrossWay::short`]).
    pub short: bool,
}

/// Sends the party to `to` across country, or as near to it as it can come,
/// for up to `time`. In a place it goes out by a gate first, and the walk to
/// the gate is on top of `time`. Like any order it stops early when something
/// is met. Refused, it changes nothing.
pub fn travel_across(
    world: &mut World,
    gen: &WorldGen,
    to: WorldCell,
    time: GameMinutes,
) -> Result<Crossed, CommandError> {
    if world.ride.is_some() {
        return Err(CommandError::InCaravan);
    }
    if world.travel_mode != TravelMode::OnFoot {
        return Err(CommandError::NotOnFoot);
    }
    if world.camped {
        return Err(CommandError::StillCamped);
    }
    let way = way_across(world, gen, to).ok_or(CommandError::Unreachable)?;
    if way.legs.is_empty() {
        return Err(CommandError::AlreadyThere);
    }
    let on_the_way = |events| Crossed {
        events,
        arrived: false,
        short: way.short,
    };
    let mut events = Vec::new();
    if let Some(toward) = way.out {
        events = world.apply(Command::WalkRoad {
            to: toward,
            walked: Distance::ZERO,
        })?;
        if !world.away() || met_something(world, &events) {
            return Ok(on_the_way(events));
        }
    }
    let ground = Ground {
        gen,
        home: way.start.map_cell(),
    };
    let start = world.absolute_minute();
    let mut from = way.start;
    for leg in &way.legs {
        let cells = straight(from, leg.cell);
        let pieces = (cells / PIECE).max(1);
        // A stretch with nothing happening on it is one move.
        let mut same_leg = false;
        let mut paid = 0u64;
        for i in 1..=pieces {
            if world.absolute_minute() - start >= u64::from(time.minutes()) {
                return Ok(on_the_way(events));
            }
            let (a, b) = (
                between(from, leg.cell, i - 1, pieces),
                between(from, leg.cell, i, pieces),
            );
            let terrain = match leg.terrain {
                Terrain::Road => Terrain::Road,
                _ => ground
                    .at(between(from, leg.cell, 2 * i - 1, 2 * pieces))
                    .unwrap_or(Terrain::Rough),
            };
            let due = u64::from(leg.quarters) * i as u64 / pieces as u64;
            let piece = Leg {
                cell: b,
                quarters: (due - paid) as u32,
                terrain,
            };
            paid = due;
            match cross(world, a, piece, &mut events, same_leg) {
                Ok(false) => same_leg = true,
                Ok(true) => return Ok(on_the_way(events)),
                Err(error) if events.is_empty() => return Err(error),
                Err(_) => return Ok(on_the_way(events)),
            }
        }
        from = leg.cell;
    }
    Ok(Crossed {
        events,
        arrived: true,
        short: way.short,
    })
}

/// Whether these events, or a fight, hold the party up.
fn met_something(world: &World, events: &[Event]) -> bool {
    world.fight.is_some()
        || events
            .iter()
            .any(|e| matches!(e, Event::RoadEncounter { .. } | Event::FightBegan { .. }))
}

/// Walks one leg from `from`, adding what happens to `events` and an
/// [`Event::CrossedCountry`] after it. With `goes_on`, a leg on which nothing
/// happens lengthens the last event instead. True when something met stops
/// the party there.
pub(crate) fn cross(
    world: &mut World,
    from: WorldCell,
    leg: Leg,
    events: &mut Vec<Event>,
    goes_on: bool,
) -> Result<bool, CommandError> {
    let before = world.absolute_minute();
    let stepped = world.apply(Command::StepOffRoad {
        cell: leg.cell,
        quarters: leg.quarters,
        terrain: leg.terrain,
    })?;
    let spent = (world.absolute_minute() - before) as u32;
    let stopped = met_something(world, &stepped);
    let (mut from, mut spent) = (from, spent);
    if goes_on && stepped.is_empty() {
        if let Some(&Event::CrossedCountry { from: a, time, .. }) = events.last() {
            events.pop();
            from = a;
            spent += time.minutes();
        }
    }
    events.extend(stepped);
    events.push(Event::CrossedCountry {
        from,
        to: leg.cell,
        time: GameMinutes::new(spent),
        on: world.date,
        hour: world.hour,
        minute: world.minute,
    });
    Ok(stopped)
}
