//! Walking the road (C2 step 35): the party steps along the road cell by
//! cell in its bubble, the bubble follows it, and the walk spends the same
//! hours, fatigue and encounter rolls as fast-travelling the road.

mod common;
use std::collections::{BTreeMap, VecDeque};

use common::FIRST_LEG;
use varif_core::chunk::cells_join;
use varif_core::{
    load_world, parse_world_file, Bubble, BubbleError, Chunk, ChunkCoord, Command, CommandError,
    DebugCommand, Event, GameMinutes, PlaceId, RoadNet, TravelMode, World, WorldCell, WorldGen,
    WorldMaps, BUBBLE_SIDE,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");

fn placeholder_maps() -> WorldMaps {
    WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        TABLE,
    )
    .unwrap()
}

fn first_leg() -> World {
    load_world(FIRST_LEG).expect("the first leg data should load")
}

fn ground(world: &World) -> WorldGen {
    WorldGen::new(
        world.game_seed(),
        &parse_world_file(FIRST_LEG).unwrap(),
        placeholder_maps(),
    )
}

fn place(world: &World, key: &str) -> PlaceId {
    world.find_place(key).unwrap()
}

/// Puts the party, its members included, at a site of a place.
fn stand_at(world: &mut World, key: &str, site: &str) {
    let at = place(world, key);
    let site = world.place(at).unwrap().find_site(site).unwrap();
    world.party_at = at;
    world.party_site = Some(site);
    world.party_pos = None;
    world.town_walk = None;
    world.journey = None;
    for member in world.people.iter_mut().filter(|p| p.in_party) {
        member.at = at;
    }
}

/// Puts the party at the gate of `from` that faces the road to `to`.
fn at_the_gate(world: &mut World, from: &str, to: &str) {
    let at = place(world, from);
    let gate = world.place(at).unwrap().gate_for(Some(to)).unwrap();
    let key = world.place(at).unwrap().site(gate).unwrap().key.clone();
    stand_at(world, from, &key);
}

/// The minute of the world's clock, from minute 0 of year 0.
fn now(world: &World) -> u64 {
    world.absolute_minute()
}

/// A shortest walk over the road's cells from the gate of `from` to the
/// gate of `to`, both included, stepping only where the ground lets a
/// person step.
fn road_path(gen: &WorldGen, from: &str, to: &str) -> Vec<WorldCell> {
    let line = gen.roads.line(from, to).unwrap().clone();
    let (start, end) = if line.from == from {
        (line.start(), line.end())
    } else {
        (line.end(), line.start())
    };
    let only = RoadNet { lines: vec![line] };
    let mut chunks: BTreeMap<ChunkCoord, Chunk> = BTreeMap::new();
    let mut cell_of = |c: WorldCell| {
        let (x, y) = c.in_chunk();
        let chunk = chunks
            .entry(c.chunk())
            .or_insert_with(|| gen.chunk(c.chunk()));
        (chunk.height(x, y), chunk.flags(x, y))
    };
    let mut parent: BTreeMap<WorldCell, WorldCell> = BTreeMap::new();
    let mut queue = VecDeque::from([start]);
    parent.insert(start, start);
    while let Some(c) = queue.pop_front() {
        if c == end {
            break;
        }
        for n in [
            c.offset(1, 0),
            c.offset(-1, 0),
            c.offset(0, 1),
            c.offset(0, -1),
        ] {
            if parent.contains_key(&n) || !(only.is_road(n) || n == end) {
                continue;
            }
            if cells_join(cell_of(c), cell_of(n)) {
                parent.insert(n, c);
                queue.push_back(n);
            }
        }
    }
    assert!(parent.contains_key(&end), "the road joins {from} to {to}");
    let mut path = vec![end];
    while *path.last().unwrap() != start {
        path.push(parent[path.last().unwrap()]);
    }
    path.reverse();
    path
}

/// Pitches camp, rests and packs up, the same in both worlds. They have what
/// the night takes, or their companion would stop them to say so.
fn camp(worlds: [&mut World; 2]) {
    for world in worlds {
        let provision = DebugCommand::Provision { days: 1 };
        world.apply(Command::Debug(provision)).unwrap();
        for command in [Command::MakeCamp, Command::Rest, Command::PackUp] {
            world.apply(command).unwrap();
        }
    }
}

/// Plays the fight that is on to its end, and leaves the fallen.
fn fight_out(world: &mut World) {
    world.apply(Command::AutoResolve).unwrap();
    let due = |world: &World| world.fight.as_ref()?.fates_due.first().copied();
    while let Some(fighter) = due(world) {
        let fate = varif_core::combat::Fate::Leave;
        world.apply(Command::ChooseFate { fighter, fate }).unwrap();
    }
}

/// The road encounters in `events`, by day.
fn encounters(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter(|e| matches!(e, Event::RoadEncounter { .. } | Event::MobsMet { .. }))
        .map(|e| format!("{e:?}"))
        .collect()
}

/// One step with no roaming creatures about, so the walk is about the road and
/// the clock: `tests/roam.rs` holds what the creatures do.
fn step_alone(
    bubble: &mut Bubble,
    world: &mut World,
    gen: &WorldGen,
    cell: WorldCell,
) -> Result<Vec<Event>, BubbleError> {
    bubble.mobs.clear();
    bubble.step(world, gen, cell)
}

#[test]
fn walking_yhlgrym_to_atzhaim_cell_by_cell_matches_fast_travel() {
    // The C2 test: the same seed and the same legs, one party walking the
    // road a cell at a time, the other fast-travelling it. Both camp and
    // rest after every 8 hours on the road and settle any fight the same
    // way. They arrive at the same minute with the same fatigue, having met
    // the same encounters on the same days.
    let mut fast = first_leg();
    at_the_gate(&mut fast, "yhlgrym", "atzhaim");
    let gen = ground(&fast);
    let mut walking = fast.clone();
    let atzhaim = place(&fast, "atzhaim");
    let path = road_path(&gen, "yhlgrym", "atzhaim");

    let mut bubble = Bubble::drop_in(&walking, &gen).unwrap();
    assert_eq!(bubble.party, path[0]);
    // Both roads out of Yhlgrym leave by its one gate. The order names the
    // one it takes, as the fast travel does (`tests/free_travel.rs` walks out
    // without naming one).
    bubble.set_out(&mut walking, &gen, atzhaim).unwrap();
    let (mut fast_met, mut walk_met) = (Vec::new(), Vec::new());
    let mut next = 1;
    let leg = 8 * 60;
    loop {
        // One leg of fast travel.
        let leg_end = now(&fast) + leg;
        while fast.journey.is_some() || fast.party_at != atzhaim {
            if now(&fast) >= leg_end {
                break;
            }
            let time = GameMinutes::new((leg_end - now(&fast)) as u32);
            match fast.apply(Command::Travel { to: atzhaim, time }) {
                Ok(events) => fast_met.extend(encounters(&events)),
                Err(CommandError::InFight) => {
                    fight_out(&mut fast);
                }
                Err(e) => panic!("fast travel refused: {e}"),
            }
        }
        // The same leg on foot, a cell at a time.
        let leg_end = now(&walking) + leg;
        while next < path.len() && now(&walking) < leg_end {
            match step_alone(&mut bubble, &mut walking, &gen, path[next]) {
                Ok(events) => {
                    walk_met.extend(encounters(&events));
                    next += 1;
                }
                Err(BubbleError::Refused(CommandError::InFight)) => {
                    fight_out(&mut walking);
                }
                Err(e) => panic!("step {next} refused: {e}"),
            }
        }
        assert_eq!(now(&walking), now(&fast), "the legs end together");
        if fast.journey.is_none() {
            break;
        }
        camp([&mut fast, &mut walking]);
    }
    assert_eq!(next, path.len(), "the walk reached Atzhaim's gate");
    assert_eq!(walking.party_at, atzhaim);
    assert_eq!(walking.journey, None);
    assert_eq!(bubble.road, None, "the party is in the town");
    assert_eq!(
        walking.party_site, fast.party_site,
        "both entered by the same gate"
    );
    assert_eq!(
        (walking.date, walking.hour, walking.minute),
        (fast.date, fast.hour, fast.minute)
    );
    let fatigue = |w: &World| {
        w.people
            .iter()
            .filter(|p| p.in_party)
            .map(|p| p.sheet.as_ref().map(|s| s.fatigue))
            .collect::<Vec<_>>()
    };
    assert_eq!(fatigue(&walking), fatigue(&fast));
    assert!(!fast_met.is_empty(), "the road has encounters on this seed");
    assert_eq!(walk_met, fast_met);
}

#[test]
fn a_cell_by_cell_walk_spends_the_road_s_minutes_and_the_bubble_follows() {
    let mut world = first_leg();
    common::without_encounters(&mut world);
    at_the_gate(&mut world, "yhlgrym", "falls");
    let gen = ground(&world);
    let path = road_path(&gen, "yhlgrym", "falls");
    let falls = place(&world, "falls");
    let length = world
        .road_between(falls, place(&world, "yhlgrym"))
        .unwrap()
        .length;
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    bubble.set_out(&mut world, &gen, falls).unwrap();
    let start = now(&world);
    let mut travelled = 0;
    let mut rested = 0;
    for (i, &cell) in path.iter().enumerate().skip(1) {
        let events = match step_alone(&mut bubble, &mut world, &gen, cell) {
            Ok(events) => events,
            Err(BubbleError::Refused(CommandError::TooTired)) => {
                let before = now(&world);
                for command in [Command::MakeCamp, Command::Rest, Command::PackUp] {
                    world.apply(command).unwrap();
                }
                rested += now(&world) - before;
                step_alone(&mut bubble, &mut world, &gen, cell).unwrap()
            }
            Err(e) => panic!("step {i}: {e}"),
        };
        travelled += events
            .iter()
            .map(|e| match e {
                Event::Traveled { time, .. } => u64::from(time.minutes()),
                _ => 0,
            })
            .sum::<u64>();
        // The bubble keeps the party in its middle chunk, and its chunks are
        // the ground's own.
        assert_eq!(bubble.centre, cell.chunk());
        if i % 997 == 0 {
            assert_eq!(bubble.chunks.len(), (BUBBLE_SIDE * BUBBLE_SIDE) as usize);
            for (coord, chunk) in &bubble.chunks {
                assert_eq!(chunk, &gen.chunk(*coord));
            }
        }
    }
    assert_eq!(travelled, u64::from(length.walk_minutes()));
    assert_eq!(now(&world) - start - rested, travelled);
    assert_eq!(world.party_at, falls);
}

#[test]
fn turning_back_to_the_gate_returns_to_the_town_and_spends_the_way_back() {
    let mut world = first_leg();
    common::without_encounters(&mut world);
    at_the_gate(&mut world, "yhlgrym", "atzhaim");
    let gate_site = world.party_site;
    let gen = ground(&world);
    let path = road_path(&gen, "yhlgrym", "atzhaim");
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let atzhaim = place(&world, "atzhaim");
    bubble.set_out(&mut world, &gen, atzhaim).unwrap();
    let start = now(&world);
    for &cell in &path[1..=400] {
        step_alone(&mut bubble, &mut world, &gen, cell).unwrap();
    }
    let out = now(&world) - start;
    let walked = world.journey.unwrap().walked.walk_minutes();
    assert_eq!(u64::from(walked), out);
    assert!(out >= 5, "400 cells is several walk-minutes");
    for &cell in path[..400].iter().rev() {
        step_alone(&mut bubble, &mut world, &gen, cell).unwrap();
    }
    assert_eq!(world.journey, None);
    assert_eq!(world.party_at, place(&world, "yhlgrym"));
    assert_eq!(world.party_site, gate_site);
    assert_eq!(bubble.road, None);
    // Each walk-minute out is a walk-minute back, give or take the one the
    // party turned in.
    let back = now(&world) - start - out;
    assert!(back.abs_diff(out) <= 1, "out {out}, back {back}");
}

#[test]
fn fast_travel_from_a_road_cell_goes_on_from_where_the_walk_stopped() {
    let mut world = first_leg();
    common::without_encounters(&mut world);
    at_the_gate(&mut world, "yhlgrym", "atzhaim");
    let gen = ground(&world);
    let path = road_path(&gen, "yhlgrym", "atzhaim");
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let atzhaim = place(&world, "atzhaim");
    bubble.set_out(&mut world, &gen, atzhaim).unwrap();
    for &cell in &path[1..=3000] {
        step_alone(&mut bubble, &mut world, &gen, cell).unwrap();
    }
    let walked = world.journey.unwrap().walked;
    assert_eq!(bubble.walked(&world, &gen).unwrap(), Some(walked));
    let events = world
        .apply(Command::Travel {
            to: place(&world, "atzhaim"),
            time: GameMinutes::from_hours(2),
        })
        .unwrap();
    assert!(!events.iter().any(|e| matches!(e, Event::Departed { .. })));
    assert_eq!(
        world.journey.unwrap().walked.walk_minutes(),
        walked.walk_minutes() + 120
    );
}

#[test]
fn travel_from_inside_a_town_walks_to_the_gate_first() {
    let mut world = first_leg();
    common::without_encounters(&mut world);
    stand_at(&mut world, "yhlgrym", "market");
    let start = now(&world);
    let events = world
        .apply(Command::Travel {
            to: place(&world, "atzhaim"),
            time: GameMinutes::from_hours(1),
        })
        .unwrap();
    let walked_to_gate = events
        .iter()
        .position(|e| matches!(e, Event::Walked { .. }))
        .expect("the party walks to the gate");
    let departed = events
        .iter()
        .position(|e| matches!(e, Event::Departed { .. }))
        .unwrap();
    assert!(walked_to_gate < departed);
    let spent = now(&world) - start;
    assert!(spent > 60, "the walk to the gate is on top of the hour");
    assert_eq!(world.journey.unwrap().walked.walk_minutes(), 60);
}

/// A step two cells away, on horseback, or off a town's streets other than
/// by its gate is refused, and a refused step changes nothing.
#[test]
fn steps_that_cannot_be_taken_change_nothing() {
    let mut world = first_leg();
    at_the_gate(&mut world, "yhlgrym", "atzhaim");
    let gen = ground(&world);
    let path = road_path(&gen, "yhlgrym", "atzhaim");
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let atzhaim = place(&world, "atzhaim");
    bubble.set_out(&mut world, &gen, atzhaim).unwrap();
    bubble.step(&mut world, &gen, path[1]).unwrap();
    assert!(world.journey.is_some(), "the party has set out");
    let (before, kept) = (world.clone(), bubble.clone());

    // Two cells away.
    assert_eq!(
        bubble.step(&mut world, &gen, path[3]),
        Err(BubbleError::NotNextDoor)
    );
    // With a caravan.
    common::travel_by(&mut world, TravelMode::Caravan);
    let caravan = world.clone();
    assert_eq!(
        bubble.step(&mut world, &gen, path[2]),
        Err(BubbleError::Refused(CommandError::NotOnFoot))
    );
    assert_eq!(world, caravan);
    world.travel_mode = TravelMode::OnFoot;
    world.animals.clear();
    world.wagons.clear();
    assert_eq!(world, before);
    assert_eq!(bubble, kept);

    // In a town the party walks from cell to cell and stays in the town.
    let mut world = first_leg();
    stand_at(&mut world, "yhlgrym", "market");
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let here = bubble.party;
    let next = [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .into_iter()
        .map(|(dx, dy)| here.offset(dx, dy))
        .find(|c| {
            let (Some(a), Some(b)) = (bubble.cell(here), bubble.cell(*c)) else {
                return false;
            };
            cells_join(a, b)
        })
        .expect("the market has a cell beside it");
    bubble.step(&mut world, &gen, next).unwrap();
    assert_eq!(bubble.party, next);
    assert_eq!((world.journey, world.off_road), (None, None));
    assert_eq!(world.party_at, place(&world, "yhlgrym"));
}

/// Riding goes along the road by hand too, in half the minutes.
#[test]
fn a_ride_along_the_road_takes_half_as_long() {
    let mut world = first_leg();
    common::without_encounters(&mut world);
    at_the_gate(&mut world, "yhlgrym", "atzhaim");
    let gen = ground(&world);
    let path = road_path(&gen, "yhlgrym", "atzhaim");
    let atzhaim = place(&world, "atzhaim");
    common::travel_by(&mut world, TravelMode::Horse);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    bubble.set_out(&mut world, &gen, atzhaim).unwrap();
    let start = now(&world);
    for &cell in &path[1..8_000] {
        step_alone(&mut bubble, &mut world, &gen, cell).unwrap();
    }
    let walked = u64::from(world.journey.unwrap().walked.walk_minutes());
    assert!(walked > 100);
    assert_eq!(world.travel_mode, TravelMode::Horse);
    assert_eq!((now(&world) - start) * 2, walked);
}
