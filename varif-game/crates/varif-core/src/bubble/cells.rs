//! Where things stand in a bubble: its chunks, the party, people, places and roads.

use super::*;
use crate::ids::SiteId;
use crate::town::TownGrid;
use crate::world::{Place, SiteKind};

/// The chunks of a bubble whose middle chunk is `centre`.
pub(super) fn bubble_chunks(centre: ChunkCoord) -> Vec<ChunkCoord> {
    let reach = BUBBLE_SIDE / 2;
    (-reach..=reach)
        .flat_map(|dy| {
            (-reach..=reach).map(move |dx| ChunkCoord::new(centre.x + dx, centre.y + dy))
        })
        .collect()
}

/// The people other than the party standing in `chunks` at `minute`, in the
/// order of the people table.
pub(super) fn people_in(
    world: &World,
    gen: &WorldGen,
    chunks: &BTreeMap<ChunkCoord, Chunk>,
    minute: u64,
) -> Vec<(PersonId, WorldCell)> {
    (0..world.people.len())
        .filter(|&i| !world.people[i].in_party && !world.people[i].is_player())
        .filter(|&i| world.people[i].captive.is_none())
        .filter_map(|i| {
            let id = PersonId(i as u32);
            let cell = person_cell(world, gen, id, minute)?;
            chunks.contains_key(&cell.chunk()).then_some((id, cell))
        })
        .collect()
}

/// The walk-minute of a road of `length` that `along` half cells of its
/// line of `line_length` comes to: rounded to the nearest, and held short
/// of the road's end, which only its gate reaches.
pub(super) fn walked_for(along: i64, line_length: i64, length: Distance) -> Distance {
    let length = i128::from(length.walk_minutes());
    let line_length = i128::from(line_length.max(1));
    let walked = (2 * length * i128::from(along) + line_length) / (2 * line_length);
    Distance::from_walk_minutes(walked.clamp(0, (length - 1).max(0)) as u32)
}

/// The place with this key.
pub(super) fn place_id(world: &World, key: &str) -> Option<PlaceId> {
    (0..world.places.len())
        .map(|i| PlaceId(i as u32))
        .find(|&id| world.place(id).is_some_and(|p| p.key == key))
}

/// The track of the road a journey from `from` to `to` is on, and whether
/// the journey runs against the line's direction.
pub(super) fn journey_track(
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
pub(crate) fn road_cell(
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

/// The cell `walked` along the road the party is on.
pub(crate) fn journey_cell(world: &World, gen: &WorldGen, walked: Distance) -> Option<WorldCell> {
    let journey = world.journey?;
    road_cell(world, gen, journey.from, journey.to, walked, journey.length)
        .ok()
        .map(|(cell, _)| cell)
}

/// The party's cell, and its spot on the road when it is on one.
pub(crate) fn party_cell(
    world: &World,
    gen: &WorldGen,
) -> Result<(WorldCell, Option<RoadSpot>), BubbleError> {
    if let Some(off) = world.off_road {
        return Ok((off.cell, None));
    }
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
pub(super) fn place_end(gen: &WorldGen, key: &str) -> Option<WorldCell> {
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

/// The cell something left at `spot` lies on: on its road's line, or where
/// the road meets the place.
pub fn spot_cell(world: &World, gen: &WorldGen, spot: Spot) -> Option<WorldCell> {
    match spot {
        Spot::In(place) | Spot::Beside(place, _) => place_end(gen, &world.place(place)?.key),
        Spot::Road { from, to, along } => {
            let length = world.road_between(from, to)?.length;
            let (cell, _) = road_cell(world, gen, from, to, along, length).ok()?;
            Some(cell)
        }
    }
}

/// Where a person other than the party stands at `minute`, when that is in
/// world space: on a shaped road, or on a cell of a town's grid.
pub(super) fn person_cell(
    world: &World,
    gen: &WorldGen,
    id: PersonId,
    minute: u64,
) -> Option<WorldCell> {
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

/// The line of the road between two places, as the ground has it.
pub(super) fn world_line<'a>(
    world: &World,
    gen: &'a WorldGen,
    a: PlaceId,
    b: PlaceId,
) -> Result<&'a RoadLine, BubbleError> {
    let key = |id: PlaceId| world.place(id).map(|p| p.key.as_str()).unwrap_or("");
    gen.roads
        .line(key(a), key(b))
        .ok_or(BubbleError::NoRoadShape { from: a, to: b })
}

/// The places at the two ends of a road's line, when the world has the road.
pub(crate) fn line_ends(world: &World, line: &RoadLine) -> Option<(PlaceId, PlaceId)> {
    let (a, b) = (place_id(world, &line.from)?, place_id(world, &line.to)?);
    world.road_between(a, b).map(|_| (a, b))
}

/// The lines of every road of the world that runs through `cell`, in the
/// order of the road net.
pub(crate) fn lines_at<'a>(world: &World, gen: &'a WorldGen, cell: WorldCell) -> Vec<&'a RoadLine> {
    gen.roads
        .lines
        .iter()
        .filter(|line| line.touches(cell) && line_ends(world, line).is_some())
        .collect()
}

/// Those of `lines` with no crossing closed to the party's mode. Refused
/// when that leaves none of several.
pub(super) fn open_lines<'a>(
    world: &World,
    lines: Vec<&'a RoadLine>,
) -> Result<Vec<&'a RoadLine>, BubbleError> {
    let mut refused = None;
    let mut open = Vec::new();
    for line in lines {
        match line_ends(world, line).and_then(|(a, b)| world.closed_crossing(a, b)) {
            Some(closed) => refused = Some(closed),
            None => open.push(line),
        }
    }
    match refused {
        Some(closed) if open.is_empty() => Err(BubbleError::Refused(closed)),
        _ => Ok(open),
    }
}

/// The cell (column, row) of a town grid that a world cell is.
pub(super) fn cell_of_grid(grid: &TownGrid, cell: WorldCell) -> Option<(u32, u32)> {
    let origin = grid.origin_cell();
    let x = u32::try_from(cell.x - origin.x).ok()?;
    let y = u32::try_from(cell.y - origin.y).ok()?;
    (x < grid.width() && y < grid.depth()).then_some((x, y))
}

/// The gate standing on a cell of a place's grid.
pub(super) fn gate_at(place: &Place, cell: (u32, u32)) -> Option<SiteId> {
    let site = place.site_at_cell(cell)?;
    (place.site(site)?.kind == SiteKind::Gate).then_some(site)
}
