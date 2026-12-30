//! The planned way walked cell by cell on the ground (Casimir, 30 Dec 2026):
//! by road from town to town, and across country, for the game time the same
//! way takes on the map.

mod common;

use std::collections::BTreeMap;

use common::FIRST_LEG;
use varif_core::chunk::BLOCKED;
use varif_core::{
    load_world, parse_world_file, way_across, Bubble, Command, Distance, GameMinutes, ScatterTable,
    Terrain, Trail, World, WorldCell, WorldGen, WorldMaps,
};

fn first_leg() -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    // These tests are about the walk.
    for road in &mut world.roads {
        road.encounter_chance = 0;
    }
    world
}

/// The ground as the game draws it, trees and rocks on it.
fn ground(world: &World) -> WorldGen {
    let maps = WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        include_str!("../../../data/world/maps/biome_table.ron"),
    )
    .unwrap();
    let scatter = ScatterTable::from_text(
        include_str!("../../../data/world/maps/scatter.ron"),
        &maps.table,
    )
    .unwrap();
    let file = parse_world_file(FIRST_LEG).unwrap();
    WorldGen::new(world.game_seed(), &file, maps).with_scatter(scatter)
}

fn rested(world: &mut World) {
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.fatigue = varif_core::BASE_FATIGUE;
    }
}

/// Walks `trail` with whatever comes at the party gone, until `done` or at
/// most `most` steps. How many steps it took.
fn walk(
    world: &mut World,
    gen: &WorldGen,
    trail: &Trail,
    most: usize,
    done: impl Fn(&World, &Bubble) -> bool,
) -> usize {
    let mut bubble = Bubble::drop_in(world, gen).unwrap();
    let (mut along, mut steps) = (0, 0);
    while !done(world, &bubble) && steps < most {
        let mut further = BTreeMap::new();
        let look = |cell: WorldCell| {
            bubble.cell(cell).or_else(|| {
                let (x, y) = cell.in_chunk();
                let coord = cell.chunk();
                let chunk = further.entry(coord).or_insert_with(|| gen.chunk(coord));
                Some((chunk.height(x, y), chunk.flags(x, y)))
            })
        };
        let stretch = trail
            .next_stretch(look, bubble.party, along, &[])
            .unwrap_or_else(|| panic!("no way on from {:?}", bubble.party));
        assert_eq!(stretch.cells[0], bubble.party);
        assert!(stretch.along > along, "it leads on");
        along = stretch.along;
        'stretch: for pair in stretch.cells.windows(2) {
            // A corner is cut by way of either cell beside it.
            let by = WorldCell::new(pair[1].x, pair[0].y);
            for to in [by, pair[1]] {
                if to == bubble.party {
                    continue;
                }
                bubble.mobs.clear();
                rested(world);
                let stepped = bubble.step(world, gen, to);
                if let Err(error) = stepped {
                    panic!("{error} from {:?} to {to:?}", bubble.party);
                }
                world.fight = None;
                steps += 1;
                // Coming into a place puts the party where its road ends.
                if bubble.party != to || done(world, &bubble) {
                    break 'stretch;
                }
            }
        }
    }
    steps
}

/// From an hour short of a town, past the gate that both roads come to, and an
/// hour out on the road beyond.
#[test]
fn the_roads_are_walked_for_just_the_time_they_take() {
    let mut world = first_leg();
    let gen = ground(&world);
    let place = |key: &str| world.find_place(key).unwrap();
    let (yhlgrym, atzhaim) = (place("yhlgrym"), place("atzhaim"));
    let route = world.shortest_route(world.party_at, atzhaim).unwrap();
    let before = route.stops.iter().position(|&stop| stop == yhlgrym);
    let last = match before.expect("Yhlgrym is on the way") {
        0 => world.party_at,
        i => route.stops[i - 1],
    };
    let length = world.road_between(last, yhlgrym).unwrap().length;
    let walked = Distance::from_walk_minutes(length.walk_minutes() - 60);
    let to = world.neighbours(world.party_at)[0].0;
    let walked_out = Command::WalkRoad {
        to,
        walked: Distance::ZERO,
    };
    world.apply(walked_out).unwrap();
    world
        .apply(Command::JoinRoad {
            from: last,
            to: yhlgrym,
            walked,
        })
        .unwrap();

    let trail = Trail::to_place(&world, &gen, atzhaim).unwrap();
    let start = world.absolute_minute();
    let beyond = |world: &World, _: &Bubble| {
        world
            .journey
            .is_some_and(|j| j.to == atzhaim && j.walked.walk_minutes() >= 60)
    };
    let steps = walk(&mut world, &gen, &trail, 20_000, beyond);
    assert!(
        beyond(&world, &Bubble::drop_in(&world, &gen).unwrap()),
        "{steps} steps"
    );
    // The road takes its own minutes.
    let spent = world.absolute_minute() - start;
    assert!((119..=125).contains(&spent), "{spent} minutes");
}

/// Trail's end: into a town, and no way left to go.
#[test]
fn the_party_comes_in_by_the_gate_and_is_there() {
    let mut world = first_leg();
    let gen = ground(&world);
    let home = world.party_at;
    let out = world.neighbours(home)[0].0;
    let time = GameMinutes::new(45);
    world.apply(Command::Travel { to: out, time }).unwrap();
    let trail = Trail::to_place(&world, &gen, home).unwrap();
    let there = |world: &World, _: &Bubble| !world.away();
    walk(&mut world, &gen, &trail, 5_000, there);
    assert_eq!(world.party_at, home);
    assert!(Trail::to_place(&world, &gen, home).is_none());
}

#[test]
fn a_point_is_walked_to_across_country_round_what_stands_in_the_way() {
    let mut world = first_leg();
    let gen = ground(&world);
    let from = Bubble::drop_in(&world, &gen).unwrap().party;
    let to = from.offset(-1500, 2200);
    let planned = way_across(&world, &gen, to).unwrap();
    let trail = Trail::to_point(&world, &gen, to).unwrap();
    assert_eq!(trail.end(), to);
    let before = world.absolute_minute();
    let steps = walk(&mut world, &gen, &trail, 20_000, |_, bubble| {
        bubble.party == to
    });
    assert_eq!(world.off_road.unwrap().cell, to, "after {steps} steps");
    // These steps go along the grid and the plan does not, so they take
    // longer, but not twice as long.
    let spent = world.absolute_minute() - before;
    assert!(
        (planned.minutes()..2 * planned.minutes()).contains(&spent),
        "{spent} minutes for {} planned",
        planned.minutes()
    );
}

/// Off a road the party makes for it, and goes on by it.
#[test]
fn the_way_to_a_place_from_open_country_goes_to_the_road_first() {
    let mut world = first_leg();
    let gen = ground(&world);
    let falls = world.find_place("falls").unwrap();
    let time = GameMinutes::new(60);
    world.apply(Command::Travel { to: falls, time }).unwrap();
    let on_road = Bubble::drop_in(&world, &gen).unwrap().party;
    world
        .apply(Command::StepOffRoad {
            cell: on_road.offset(60, 60),
            quarters: 0,
            terrain: Terrain::Open,
        })
        .unwrap();
    let trail = Trail::to_place(&world, &gen, falls).unwrap();
    let on = |world: &World, _: &Bubble| world.journey.is_some();
    let steps = walk(&mut world, &gen, &trail, 1000, on);
    assert!(world.journey.is_some(), "after {steps} steps");
}

/// A long wall across the way is walked round, however far off its end is,
/// and a wall with no end is said to be one.
#[test]
fn a_wall_is_walked_round_and_a_closed_ring_is_not() {
    let world = first_leg();
    let gen = ground(&world);
    let from = Bubble::drop_in(&world, &gen).unwrap().party;
    let trail = Trail::to_point(&world, &gen, from.offset(-1500, 2200)).unwrap();
    // Flat ground with a wall south of the party, `half` cells either way.
    let walled = |half: i32| {
        move |cell: WorldCell| {
            let on = cell.y == from.y + 10 && (cell.x - from.x).abs() <= half;
            Some((0, if on { BLOCKED } else { 0 }))
        }
    };
    for half in [5, 40, 120] {
        let found = trail.next_stretch(walled(half), from, 0, &[]).unwrap();
        for cell in &found.cells {
            assert_eq!(walled(half)(*cell).unwrap().1, 0);
        }
    }
    let ring = |cell: WorldCell| {
        let far = (cell.x - from.x).abs().max((cell.y - from.y).abs());
        Some((0, if far == 1 { BLOCKED } else { 0 }))
    };
    assert_eq!(trail.next_stretch(ring, from, 0, &[]), None);
}
