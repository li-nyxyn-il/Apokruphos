//! Travel on the map from where the party stands: the quickest way onto a
//! road and on to a place.
//!
//! A party that has left a road is a point in open country, not a road's
//! end. [`quickest_way`] weighs every road it could reach from there: what
//! crossing the country to a point of the road costs, and how long the roads
//! take on from that point, either way along it. [`travel_toward`] walks it.
//! On a road, the same question finds whether to go on, turn back, or change
//! to another road that runs through the same cell.
//!
//! Nearby, the party crosses the country in a straight line, at the pace of
//! the biome it stands in, to a point of the road sampled every
//! [`SAMPLE`] cells: so it meets the road ahead of itself when that is
//! quicker than going straight to the nearest point. Further off, it goes by
//! the macro cost field ([`crate::MacroField`]), a map cell at a time.
//!
//! `ASSUMPTION`: the straight line nearby ignores the lie of the ground, as
//! fast travel over the macro field does inside a map cell.

use crate::bubble::{line_ends, lines_at, party_cell, RoadTrack, WorldGen};
use crate::command::{Command, CommandError, Event};
use crate::ids::PlaceId;
use crate::knowledge::MapCell;
use crate::offroad::{biome_terrain, step_quarters, QUARTERS_PER_MINUTE};
use crate::space::{map_cell_centre, WorldCell, CELLS_PER_MAP_CELL};
use crate::units::{Distance, GameMinutes, Terrain, TravelMode};
use crate::world::World;

/// How far apart along a near road the points weighed are, in cells.
const SAMPLE: i64 = 32;

/// How far off a road counts as near, in cells: a map cell and a half.
const NEAR: i64 = CELLS_PER_MAP_CELL as i64 * 3 / 2;

/// One leg across open country, as one [`Command::StepOffRoad`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leg {
    pub cell: WorldCell,
    pub quarters: u32,
    pub terrain: Terrain,
}

/// A way from where the party stands to a road, and along it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    /// Across country to the road; empty when the party is on it.
    pub legs: Vec<Leg>,
    /// The road to take, walking toward `to`, joined `walked` along it.
    pub from: PlaceId,
    pub to: PlaceId,
    pub walked: Distance,
    /// What the whole way to the destination takes, in quarter-seconds.
    pub quarters: u64,
}

/// How to reach a point of a road from where the party stands.
#[derive(Clone, Copy)]
enum Reach {
    /// It is there.
    Here,
    /// Straight across to a cell near by.
    Straight(WorldCell),
    /// Over the macro field, to a cell in this map cell.
    Field(MapCell, WorldCell),
}

/// The quickest way for the party, on a road or off it, to `dest`. `None` in
/// a place, or when no way leads there.
///
/// On a road, the party keeps to roads: the one it is on, either way along
/// it, or another that runs through the same cell. A party with places in a
/// caravan goes on as it is going.
pub fn quickest_way(world: &World, gen: &WorldGen, dest: PlaceId) -> Option<Way> {
    if !world.away() {
        return None;
    }
    let minutes = |d: Distance| {
        let time = world.travel_mode.time_for(Terrain::Road, d);
        u64::from(time.minutes()) * u64::from(QUARTERS_PER_MINUTE)
    };
    // What the roads take from each place to the destination.
    let mut onward: Vec<Option<u64>> = vec![None; world.places.len()];
    for route in world.reachable(dest) {
        onward[route.to.index()] = Some(minutes(route.length));
    }
    *onward.get_mut(dest.index())? = Some(0);

    // The best so far: its cost, then how it is reached, and the road from
    // the join on.
    let mut best: Option<(u64, Reach, (PlaceId, PlaceId, Distance))> = None;
    let mut weigh =
        |cost: u64, reach: Reach, a: PlaceId, b: PlaceId, at: Distance, len: Distance| {
            for (from, to, walked) in [(a, b, at), (b, a, len - at)] {
                let Some(rest) = onward[to.index()] else {
                    continue;
                };
                let total = cost + minutes(len - walked) + rest;
                if best.as_ref().is_none_or(|(least, ..)| total < *least) {
                    best = Some((total, reach, (from, to, walked)));
                }
            }
        };

    if let Some(j) = world.journey {
        if world.ride.is_some() {
            return Some(Way {
                legs: Vec::new(),
                from: j.from,
                to: j.to,
                walked: j.walked,
                quarters: minutes(j.left()) + onward[j.to.index()]?,
            });
        }
        weigh(0, Reach::Here, j.from, j.to, j.walked, j.length);
        if let Ok((cell, _)) = party_cell(world, gen) {
            for line in lines_at(world, gen, cell) {
                let Some((a, b)) = line_ends(world, line) else {
                    continue;
                };
                let same = (a, b) == (j.from, j.to) || (b, a) == (j.from, j.to);
                if same || world.closed_crossing(a, b).is_some() {
                    continue;
                }
                let track = RoadTrack::of(line);
                let length = world.road_between(a, b)?.length;
                let at = walked_at(track.nearest(cell), track.length(), length);
                // A minute more, so that where two roads are as quick the
                // party stays on the one it is on.
                weigh(
                    u64::from(QUARTERS_PER_MINUTE),
                    Reach::Here,
                    a,
                    b,
                    at,
                    length,
                );
            }
        }
    }

    let field = gen.field();
    let start = world.off_road.map(|off| off.cell);
    let ground = start.map_or(Terrain::Rough, |cell| {
        match field.terrain(cell.map_cell()) {
            Some(Terrain::Rough) | None => Terrain::Rough,
            _ => gen
                .maps
                .biome_at(cell)
                .map_or(Terrain::Rough, biome_terrain),
        }
    });
    let far = start.map(|cell| field.reach_from(cell.map_cell()));
    if let (Some(start), Some(far)) = (start, &far) {
        let straight = |cell: WorldCell| {
            let (dx, dy) = (
                i64::from(cell.x) - i64::from(start.x),
                i64::from(cell.y) - i64::from(start.y),
            );
            (dx * dx + dy * dy).isqrt()
        };
        let pace = u64::from(step_quarters(ground));
        // Off the maps there is no field to go by: straight there, however
        // far.
        let near = if field.terrain(start.map_cell()).is_some() {
            NEAR
        } else {
            i64::MAX
        };
        for line in &gen.roads.lines {
            let Some((a, b)) = line_ends(world, line) else {
                continue;
            };
            if world.closed_crossing(a, b).is_some() {
                continue;
            }
            let length = world.road_between(a, b)?.length;
            let track = RoadTrack::of(line);
            let nearest = track.nearest(start);
            let mut join = |s: i64, cost: u64, reach: Reach| {
                weigh(
                    cost,
                    reach,
                    a,
                    b,
                    walked_at(s, track.length(), length),
                    length,
                );
            };
            if straight(track.cell_at(nearest)) <= near {
                // Half cells: twice the cells.
                let reach = (2 * NEAR) / (2 * SAMPLE);
                for i in -reach..=reach {
                    let s = nearest + i * 2 * SAMPLE;
                    if (0..=track.length()).contains(&s) {
                        let cell = track.cell_at(s);
                        let cost = straight(cell) as u64 * pace;
                        join(s, cost, Reach::Straight(cell));
                    }
                }
                // The field counts whole map cells, too coarse for a road
                // this near.
                continue;
            }
            let mut last = None;
            for s in (0..=track.length()).step_by(CELLS_PER_MAP_CELL as usize) {
                let cell = track.cell_at(s);
                let map_cell = cell.map_cell();
                if last == Some(map_cell) || map_cell == start.map_cell() {
                    continue;
                }
                last = Some(map_cell);
                if let Some(cost) = far.cost(map_cell) {
                    join(s, cost, Reach::Field(map_cell, cell));
                }
            }
        }
    }

    let (quarters, reach, (from, to, walked)) = best?;
    let legs = match reach {
        Reach::Here => Vec::new(),
        Reach::Straight(cell) => {
            let start = start?;
            let (dx, dy) = (
                i64::from(cell.x) - i64::from(start.x),
                i64::from(cell.y) - i64::from(start.y),
            );
            vec![Leg {
                cell,
                quarters: (dx * dx + dy * dy).isqrt() as u32 * step_quarters(ground),
                terrain: ground,
            }]
        }
        Reach::Field(map_cell, end) => {
            let cells = far?.path(map_cell)?;
            let last = cells.len();
            cells
                .into_iter()
                .enumerate()
                .skip(1)
                .map(|(i, m)| {
                    Some(Leg {
                        cell: if i + 1 == last {
                            end
                        } else {
                            map_cell_centre(m)
                        },
                        quarters: field.cost(m)?,
                        terrain: field.terrain(m)?,
                    })
                })
                .collect::<Option<Vec<Leg>>>()?
        }
    };
    Some(Way {
        legs,
        from,
        to,
        walked,
        quarters,
    })
}

/// The walk-minute of a road of `length` at `s` half cells along its line of
/// `line_length`, short of either end: only a step or an order arrives.
fn walked_at(s: i64, line_length: i64, length: Distance) -> Distance {
    let whole = i128::from(length.walk_minutes());
    let line = i128::from(line_length.max(1));
    let at = (2 * whole * i128::from(s) + line) / (2 * line);
    Distance::from_walk_minutes(at.clamp(1.min(whole - 1), (whole - 1).max(0)) as u32)
}

/// Sends the party, on a road or off it, toward `dest` by the quickest way
/// from where it stands, for up to `time`: across country to the road, if it
/// is off one, and on along it no further than its end. Like any order, it
/// stops early when something is met. Refused, it changes nothing.
pub fn travel_toward(
    world: &mut World,
    gen: &WorldGen,
    dest: PlaceId,
    time: GameMinutes,
) -> Result<Vec<Event>, CommandError> {
    go_toward(world, gen, dest, time, true)
}

/// Sends the party from open country onto the road [`travel_toward`] would
/// take to `dest`, for up to `time`, and no further.
pub fn back_to_the_road(
    world: &mut World,
    gen: &WorldGen,
    dest: PlaceId,
    time: GameMinutes,
) -> Result<Vec<Event>, CommandError> {
    go_toward(world, gen, dest, time, false)
}

fn go_toward(
    world: &mut World,
    gen: &WorldGen,
    dest: PlaceId,
    time: GameMinutes,
    onward: bool,
) -> Result<Vec<Event>, CommandError> {
    let way = quickest_way(world, gen, dest).ok_or(CommandError::NoRoad {
        from: world.party_at,
        to: dest,
    })?;
    if !way.legs.is_empty() && world.travel_mode != TravelMode::OnFoot {
        return Err(CommandError::NotOnFoot);
    }
    let start = world.absolute_minute();
    let left = |world: &World| {
        u64::from(time.minutes()).saturating_sub(world.absolute_minute() - start) as u32
    };
    let mut events = Vec::new();
    for leg in &way.legs {
        if left(world) == 0 {
            return Ok(events);
        }
        let stepped = world.apply(Command::StepOffRoad {
            cell: leg.cell,
            quarters: leg.quarters,
            terrain: leg.terrain,
        });
        match stepped {
            Ok(stepped) => {
                let stopped = stepped
                    .iter()
                    .any(|e| matches!(e, Event::RoadEncounter { .. } | Event::FightBegan { .. }));
                events.extend(stepped);
                if stopped || world.fight.is_some() {
                    return Ok(events);
                }
            }
            Err(error) if events.is_empty() => return Err(error),
            Err(_) => return Ok(events),
        }
    }
    let on_it = world.journey.is_some_and(|j| {
        (j.from, j.to) == (way.from, way.to) || (j.to, j.from) == (way.from, way.to)
    });
    if !on_it {
        events.extend(world.apply(Command::JoinRoad {
            from: way.from,
            to: way.to,
            walked: way.walked,
        })?);
    }
    if left(world) == 0 || !onward {
        return Ok(events);
    }
    let onward = Command::Travel {
        to: way.to,
        time: GameMinutes::new(left(world)),
    };
    match world.apply(onward) {
        Ok(more) => events.extend(more),
        // It has come as far as the road.
        Err(error) if way.legs.is_empty() => return Err(error),
        Err(_) => {}
    }
    Ok(events)
}
