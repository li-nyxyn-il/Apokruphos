//! Leaving the road (C2 step 36): the macro cost field, stepping off the road
//! in the bubble and back, the party's position off the road, and fast
//! travel to any world point along an HPA* route.

mod common;
use std::collections::BTreeSet;

use common::FIRST_LEG;
use varif_core::{
    load_world, parse_world_file, step_quarters, step_terrain, travel_route, Bubble, Command,
    CommandError, Distance, Event, GameMinutes, Journey, PlaceId, Terrain, World, WorldCell,
    WorldGen, WorldMaps, CELLS_PER_MAP_CELL, QUARTERS_PER_MINUTE, ROAD, STAMP,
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

/// Puts the party `walked` along the road from `from` to `to`.
fn on_the_road(world: &mut World, from: &str, to: &str, walked: u32) {
    let (a, b) = (place(world, from), place(world, to));
    let road = *world.road_between(a, b).unwrap();
    world.party_at = a;
    world.party_site = None;
    world.party_pos = None;
    world.town_walk = None;
    world.journey = Some(Journey {
        from: a,
        to: b,
        length: road.length,
        walked: Distance::from_walk_minutes(walked),
        encounter_chance: road.encounter_chance,
        last_encounter_roll: None,
    });
}

/// What the bubble charges for stepping into `cell`, in quarter-seconds.
fn quarters_into(bubble: &Bubble, gen: &WorldGen, cell: WorldCell) -> u32 {
    let (_, flags) = bubble.cell(cell).unwrap();
    let quarters = step_quarters(step_terrain(flags, gen.field().terrain(cell.map_cell())));
    assert_eq!(bubble.step_cost(gen, cell), Some(quarters));
    quarters
}

#[test]
fn the_macro_field_charges_each_map_cell_a_straight_crossing_at_its_pace() {
    let world = first_leg();
    let gen = ground(&world);
    let field = gen.field();
    let line = gen.roads.line("yhlgrym", "atzhaim").unwrap();
    let mut seen = BTreeSet::new();
    // The slice route, which the old placeholder maps covered alone. The
    // sculpt covers the whole world, so the field's origin is (0, 0).
    for y in 1000..1360 {
        for x in 1060..1440 {
            let m = varif_core::MapCell::new(x, y);
            if let Some(terrain) = field.terrain(m) {
                assert_eq!(
                    field.cost(m),
                    Some(CELLS_PER_MAP_CELL as u32 * step_quarters(terrain))
                );
                seen.insert(format!("{terrain:?}"));
            }
        }
    }
    // A map cell the road runs through costs road pace.
    assert_eq!(
        field.terrain(line.points[5].map_cell()),
        Some(Terrain::Road)
    );
    assert!(seen.contains("Road") && seen.len() >= 2, "{seen:?}");
    // On foot: 40 cells a minute on the road, 2/3 of that on open ground,
    // half on rough.
    assert_eq!(step_quarters(Terrain::Road), 6);
    assert_eq!(step_quarters(Terrain::Open), 9);
    assert_eq!(step_quarters(Terrain::Rough), 12);
}

#[test]
fn an_off_road_route_is_the_same_on_every_run() {
    let world = first_leg();
    let gen = ground(&world);
    let line = gen.roads.line("yhlgrym", "atzhaim").unwrap();
    // From beside Yhlgrym to beside Atzhaim, cross-country.
    let from = line.start().offset(0, -3000);
    let to = line.end().offset(2000, 0);
    let route = gen.field().route(from, to).expect("a way across");
    let again = ground(&world).field().route(from, to).unwrap();
    assert_eq!(route, again);
    assert_eq!(route.cells.first(), Some(&from.map_cell()));
    assert_eq!(route.cells.last(), Some(&to.map_cell()));
    let field = gen.field();
    let mut total = 0u64;
    for pair in route.cells.windows(2) {
        assert_eq!(
            pair[0].x.abs_diff(pair[1].x) + pair[0].y.abs_diff(pair[1].y),
            1
        );
        total += u64::from(field.cost(pair[1]).expect("every cell is passable"));
    }
    assert_eq!(route.quarters, total);
}

/// Cells next to `cell` that a person can step to off the road.
fn off_road_steps(bubble: &Bubble, cell: WorldCell) -> Vec<WorldCell> {
    let here = bubble.cell(cell).unwrap();
    [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .into_iter()
        .map(|(dx, dy)| cell.offset(dx, dy))
        .filter(|&c| {
            bubble.cell(c).is_some_and(|there| {
                there.1 & (ROAD | STAMP) == 0 && varif_core::chunk::cells_join(here, there)
            })
        })
        .collect()
}

#[test]
fn walking_off_the_road_and_back_costs_what_the_macro_field_charges_or_what_is_paid() {
    let mut world = first_leg();
    on_the_road(&mut world, "yhlgrym", "atzhaim", 2000);
    let gen = ground(&world);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let start_cell = bubble.party;
    let walked = world.journey.unwrap().walked;

    // Walk away from the road for up to 40 cells, never doubling back.
    let mut path = vec![start_cell];
    let mut visited = BTreeSet::from([start_cell]);
    while path.len() < 41 {
        let here = *path.last().unwrap();
        let Some(next) = off_road_steps(&bubble, here)
            .into_iter()
            .find(|c| !visited.contains(c))
        else {
            break;
        };
        visited.insert(next);
        path.push(next);
        // Keep the bubble's view current as it follows the party.
        if bubble.cell(next).is_none() {
            break;
        }
    }
    assert!(path.len() > 10, "there is open ground beside the road");

    let start = world.absolute_minute();
    let mut quarters = 0;
    for &cell in &path[1..] {
        quarters += quarters_into(&bubble, &gen, cell);
        bubble.step(&mut world, &gen, cell).unwrap();
    }
    assert!(world.journey.is_none());
    assert_eq!(world.off_road.unwrap().cell, *path.last().unwrap());
    assert_eq!(bubble.road, None);
    // Back, paying half of each step, as a free walk does for a shorter
    // distance walked than a whole cell.
    for &cell in path[..path.len() - 1].iter().rev() {
        let half = quarters_into(&bubble, &gen, cell) / 2;
        quarters += half;
        bubble
            .step_paying(&mut world, &gen, cell, Some(half))
            .unwrap();
    }
    assert_eq!(world.off_road, None, "back on the road");
    assert_eq!(world.journey.unwrap().walked, walked);
    assert!(bubble.road.is_some());
    assert_eq!(
        world.absolute_minute() - start,
        u64::from(quarters / QUARTERS_PER_MINUTE)
    );
}

#[test]
fn off_the_road_the_party_drops_in_where_it_stands_and_the_save_keeps_it() {
    let mut world = first_leg();
    on_the_road(&mut world, "yhlgrym", "atzhaim", 600);
    let gen = ground(&world);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let away = off_road_steps(&bubble, bubble.party)[0];
    bubble.step(&mut world, &gen, away).unwrap();

    let again = Bubble::drop_in(&world, &gen).unwrap();
    assert_eq!(again.party, away);
    assert_eq!(again.road, None);
    bubble.pull_out(&mut world, &gen).unwrap();
    assert_eq!(world.off_road.unwrap().cell, away);

    let text = ron::to_string(&world).unwrap();
    let loaded: World = ron::from_str(&text).unwrap();
    assert_eq!(loaded.off_road, world.off_road);
}

#[test]
fn off_the_road_the_party_camps_but_joins_a_road_to_travel_it() {
    let mut world = first_leg();
    // In a town there is no road to step off.
    let cell = WorldCell::new(0, 0);
    let step = Command::StepOffRoad {
        cell,
        quarters: 6,
        terrain: Terrain::Open,
    };
    assert_eq!(world.apply(step.clone()), Err(CommandError::NotOnARoad));
    assert_eq!(
        world.apply(Command::JoinRoad {
            from: place(&world, "yhlgrym"),
            to: place(&world, "atzhaim"),
            walked: Distance::ZERO
        }),
        Err(CommandError::NotOffRoad)
    );

    on_the_road(&mut world, "yhlgrym", "atzhaim", 600);
    world.apply(step).unwrap();
    let atzhaim = place(&world, "atzhaim");
    let travel = Command::Travel {
        to: atzhaim,
        time: GameMinutes::from_hours(1),
    };
    assert_eq!(world.apply(travel.clone()), Err(CommandError::OffTheRoad));
    for command in [
        Command::Wait { hours: 1 },
        Command::MakeCamp,
        Command::Rest,
        Command::PackUp,
    ] {
        world.apply(command).unwrap();
    }
    assert_eq!(
        world.off_road.unwrap().cell,
        cell,
        "it camped where it stood"
    );
    world
        .apply(Command::JoinRoad {
            from: place(&world, "yhlgrym"),
            to: atzhaim,
            walked: Distance::from_walk_minutes(700),
        })
        .unwrap();
    assert_eq!(world.off_road, None);
    assert_eq!(
        world.journey.unwrap().walked,
        Distance::from_walk_minutes(700)
    );
    world.apply(travel).unwrap();
    on_the_road(&mut world, "yhlgrym", "atzhaim", 600);
    common::travel_by(&mut world, varif_core::TravelMode::Caravan);
    assert_eq!(
        world.apply(Command::StepOffRoad {
            cell,
            quarters: 6,
            terrain: Terrain::Open,
        }),
        Err(CommandError::NotOnFoot)
    );
}

#[test]
fn off_the_road_a_day_rolls_one_encounter_at_most_and_the_same_on_every_run() {
    let run = || {
        let mut world = first_leg();
        on_the_road(&mut world, "yhlgrym", "atzhaim", 600);
        let mut rolls = Vec::new();
        // Thirty days of short steps across open ground.
        for i in 0..(30 * 24 * 4) {
            let step = Command::StepOffRoad {
                cell: WorldCell::new(i, 0),
                quarters: 15 * QUARTERS_PER_MINUTE,
                terrain: Terrain::Road,
            };
            match world.apply(step) {
                Ok(events) => rolls.extend(events.into_iter().filter_map(|e| match e {
                    Event::RoadEncounter { on, .. } => Some(on),
                    _ => None,
                })),
                Err(CommandError::InFight) => {
                    world.apply(Command::AutoResolve).unwrap();
                }
                Err(CommandError::TooTired) => break,
                Err(e) => panic!("{e}"),
            }
        }
        rolls
    };
    let first = run();
    assert_eq!(first, run());
    let days: BTreeSet<_> = first.iter().collect();
    assert_eq!(days.len(), first.len(), "one encounter a day at most");
}

#[test]
fn fast_travel_off_the_road_follows_the_planned_route() {
    let mut world = first_leg();
    on_the_road(&mut world, "yhlgrym", "atzhaim", 600);
    let gen = ground(&world);
    let bubble = Bubble::drop_in(&world, &gen).unwrap();
    let to = bubble.party.offset(-6000, -4000);
    let route = gen.field().route(bubble.party, to).unwrap();
    assert!(route.cells.len() > 5);
    let start = world.absolute_minute();
    let (events, walked) = travel_route(&mut world, gen.field(), &route, to, 100_000).unwrap();
    let met = events
        .iter()
        .any(|e| matches!(e, Event::RoadEncounter { .. }));
    if !met {
        assert_eq!(walked, route.cells.len() - 1);
        assert_eq!(world.off_road.unwrap().cell, to);
        assert_eq!(
            world.absolute_minute() - start,
            route.quarters / u64::from(QUARTERS_PER_MINUTE)
        );
    } else {
        assert!(walked < route.cells.len());
    }
    // A short order stops on time.
    let mut short = first_leg();
    on_the_road(&mut short, "yhlgrym", "atzhaim", 600);
    let start = short.absolute_minute();
    travel_route(&mut short, gen.field(), &route, to, 60).unwrap();
    let spent = short.absolute_minute() - start;
    assert!((60..60 + 40).contains(&spent), "{spent} minutes");
}
