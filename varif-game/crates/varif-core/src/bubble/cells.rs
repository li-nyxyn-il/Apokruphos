//! Where things stand in a bubble: its chunks, the party, people, places and roads.

use super::*;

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
pub(super) fn road_cell(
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
pub(super) fn party_cell(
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
