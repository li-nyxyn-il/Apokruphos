//! Dropping in and pulling out (C2 step 34): the party's macro position
//! maps to a cell of the generated world, the bubble of chunks around it is
//! built, and pulling out maps the cell back without changing the world.

mod common;
use common::FIRST_LEG;
use varif_core::{
    chunk::BLOCKED, load_world, parse_world_file, Bubble, BubbleError, Command, Distance,
    GameMinutes, GameSave, Journey, PersonId, PlaceId, RoadLeg, ScatterTable, Schedule, Span,
    Whereabouts, World, WorldCell, WorldGen, WorldMaps, BUBBLE_SIDE, ROAD,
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

/// The generated world of the first leg, for `world`'s seed, without props.
fn ground(world: &World) -> WorldGen {
    WorldGen::new(
        world.game_seed(),
        &parse_world_file(FIRST_LEG).unwrap(),
        placeholder_maps(),
    )
}

/// The same, with props scattered.
fn ground_with_props(world: &World) -> WorldGen {
    let maps = placeholder_maps();
    let table = ScatterTable::from_text(
        include_str!("../../../data/world/maps/scatter.ron"),
        &maps.table,
    )
    .unwrap();
    WorldGen::new(
        world.game_seed(),
        &parse_world_file(FIRST_LEG).unwrap(),
        maps,
    )
    .with_scatter(table)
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

/// Puts the party `walked` along the road from `from` to `to`.
fn on_the_road(world: &mut World, from: &str, to: &str, walked: Distance) {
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
        walked,
        encounter_chance: road.encounter_chance,
        last_encounter_roll: None,
    });
}

/// A small, fixed sequence of numbers for picking moments.
struct Draws(u64);

impl Draws {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % below
    }
}

/// On every sampled moment of five roads, the bubble is whole and centred on
/// the party, the party stands on a road cell (away from the road's ends),
/// dropping in reads back how far it has walked, and pulling out leaves the
/// world as it was.
#[test]
fn dropping_in_and_pulling_out_on_the_road_leaves_the_world_as_it_was() {
    let mut world = first_leg();
    let gen = ground(&world);
    let mut draws = Draws(34);
    for (from, to) in [
        ("yhlgrym", "atzhaim"),
        ("atzhaim", "yhlgrym"),
        ("falls", "sthepenhall"),
        ("sthepenhall", "falls"),
        ("falls", "yhlgrym"),
    ] {
        let length = world
            .road_between(place(&world, from), place(&world, to))
            .unwrap()
            .length
            .walk_minutes();
        for _ in 0..60 {
            let walked = Distance::from_walk_minutes(draws.next(u64::from(length)) as u32);
            on_the_road(&mut world, from, to, walked);
            let before = world.clone();
            let bubble = Bubble::drop_in(&world, &gen).unwrap();
            assert_eq!(world, before, "dropping in changes nothing");
            assert_eq!(bubble.chunks.len(), (BUBBLE_SIDE * BUBBLE_SIDE) as usize);
            assert_eq!(bubble.party.chunk(), bubble.centre);
            if !walked.is_zero() {
                let (_, flags) = bubble.cell(bubble.party).unwrap();
                assert_ne!(flags & ROAD, 0, "{from} to {to} at {walked:?}: on the road");
            }
            assert_eq!(bubble.walked(&world, &gen).unwrap(), Some(walked));
            bubble.pull_out(&mut world, &gen).unwrap();
            assert_eq!(world, before, "{from} to {to} at {walked:?}");
        }
    }
}

#[test]
fn the_party_is_placed_along_the_line_in_proportion_to_walked() {
    let mut world = first_leg();
    let gen = ground(&world);
    let line = gen.roads.line("yhlgrym", "atzhaim").unwrap().clone();
    let length = world
        .road_between(place(&world, "yhlgrym"), place(&world, "atzhaim"))
        .unwrap()
        .length;
    let distance = |a: WorldCell, b: WorldCell| {
        (i64::from(a.x - b.x).pow(2) + i64::from(a.y - b.y).pow(2)).isqrt()
    };

    // One walk-minute from each end, the party is near that end's gate.
    let one = Distance::from_walk_minutes(1);
    on_the_road(&mut world, "yhlgrym", "atzhaim", one);
    let near_yhlgrym = Bubble::drop_in(&world, &gen).unwrap().party;
    on_the_road(&mut world, "atzhaim", "yhlgrym", one);
    let near_atzhaim = Bubble::drop_in(&world, &gen).unwrap().party;
    assert!(distance(near_yhlgrym, line.start()) < 100);
    assert!(distance(near_atzhaim, line.end()) < 100);

    // Halfway is the same cell whichever way the party walks.
    let half = Distance::from_walk_minutes(length.walk_minutes() / 2);
    let rest = length - half;
    on_the_road(&mut world, "yhlgrym", "atzhaim", half);
    let there = Bubble::drop_in(&world, &gen).unwrap().party;
    on_the_road(&mut world, "atzhaim", "yhlgrym", rest);
    let back = Bubble::drop_in(&world, &gen).unwrap().party;
    assert!(distance(there, back) <= 1, "{there:?} and {back:?}");
}

#[test]
fn dropping_in_twice_at_the_same_moment_gives_the_same_scene() {
    let mut world = first_leg();
    let gen = ground_with_props(&world);
    on_the_road(
        &mut world,
        "yhlgrym",
        "atzhaim",
        Distance::from_walk_minutes(1234),
    );
    let first = Bubble::drop_in(&world, &gen).unwrap();
    let again = Bubble::drop_in(&world, &ground_with_props(&world)).unwrap();
    assert_eq!(first, again);
}

/// Travel across country and saves from before a plant grew know nothing of
/// props, so the party can turn up inside a tree. It can walk out, and not
/// back in.
#[test]
fn a_party_standing_in_a_tree_can_step_out_of_it() {
    let mut world = first_leg();
    let gen = ground_with_props(&world);
    let half = |world: &mut World| {
        on_the_road(
            world,
            "yhlgrym",
            "atzhaim",
            Distance::from_walk_minutes(2000),
        );
    };
    half(&mut world);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    // Off the road by one step, then moved into the nearest tree with a
    // level way out.
    let steps = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    let off = steps
        .iter()
        .map(|&(dx, dy)| bubble.party.offset(dx, dy))
        .find(|&c| {
            bubble
                .cell(c)
                .is_some_and(|(_, f)| f & (ROAD | BLOCKED) == 0)
                && bubble.clone().step(&mut world.clone(), &gen, c).is_ok()
        });
    let off = off.expect("open ground beside the road");
    bubble.step(&mut world, &gen, off).unwrap();
    bubble.mobs.clear();
    let (tree, out) = bubble
        .chunks
        .values()
        .flat_map(|chunk| {
            (0..32 * 32).filter_map(|i| {
                let (x, y) = (i % 32, i / 32);
                (chunk.prop(x, y).is_some() && chunk.blocked(x, y)).then(|| chunk.coord.cell(x, y))
            })
        })
        .find_map(|tree| {
            let (height, _) = bubble.cell(tree)?;
            steps
                .iter()
                .map(|&(dx, dy)| tree.offset(dx, dy))
                .find(|&c| {
                    bubble.cell(c).is_some_and(|(h, f)| {
                        h.abs_diff(height) <= 1
                            && f & ROAD == 0
                            && varif_core::chunk::cell_walkable(f)
                    })
                })
                .map(|out| (tree, out))
        })
        .expect("a tree stands near the road");
    world.off_road.as_mut().unwrap().cell = tree;
    bubble.party = tree;
    bubble.step(&mut world, &gen, out).unwrap();
    assert_eq!(bubble.party, out);
    bubble.mobs.clear();
    assert_eq!(
        bubble.step(&mut world, &gen, tree),
        Err(BubbleError::CannotStep(tree))
    );
}

#[test]
fn in_a_town_the_party_stands_on_its_cell_of_the_town_grid() {
    let mut world = first_leg();
    let gen = ground(&world);
    stand_at(&mut world, "yhlgrym", "market");
    let before = world.clone();
    let bubble = Bubble::drop_in(&world, &gen).unwrap();
    let grid = world
        .place(place(&world, "yhlgrym"))
        .unwrap()
        .grid
        .clone()
        .unwrap();
    assert_eq!(bubble.party, grid.world_cell(world.party_cell().unwrap()));
    assert_eq!(bubble.road, None);
    let (_, flags) = bubble.cell(bubble.party).unwrap();
    assert!(varif_core::chunk::cell_walkable(flags));
    bubble.pull_out(&mut world, &gen).unwrap();
    assert_eq!(world, before);
}

#[test]
fn travel_after_dropping_in_and_pulling_out_rolls_the_same_encounters() {
    // Two parties walk Yhlgrym to Atzhaim on the same seed with the same
    // orders. One drops in and pulls out before every order. Every result,
    // encounters and fights included, and the end state are the same.
    let mut plain = first_leg();
    stand_at(&mut plain, "yhlgrym", "gate");
    let gen = ground(&plain);
    let mut dropping = plain.clone();
    let atzhaim = place(&plain, "atzhaim");
    let mut draws = Draws(86);
    let mut arrived = false;
    let mut encounters = 0;
    for _ in 0..400 {
        if dropping.journey.is_some() {
            let bubble = Bubble::drop_in(&dropping, &gen).unwrap();
            bubble.pull_out(&mut dropping, &gen).unwrap();
        }
        assert_eq!(dropping, plain);
        let hours = 1 + draws.next(8) as u32;
        let travel = Command::Travel {
            to: atzhaim,
            time: GameMinutes::from_hours(hours),
        };
        let result = plain.apply(travel.clone());
        assert_eq!(dropping.apply(travel), result);
        match result {
            Ok(events) => {
                encounters += events
                    .iter()
                    .filter(|e| matches!(e, varif_core::Event::RoadEncounter { .. }))
                    .count();
                if events
                    .iter()
                    .any(|e| matches!(e, varif_core::Event::Arrived { .. }))
                {
                    arrived = true;
                    break;
                }
            }
            Err(_) => {
                // Settle a fight, or rest when too tired, the same way in
                // both worlds.
                for fix in [
                    Command::AutoResolve,
                    Command::MakeCamp,
                    Command::Sleep,
                    Command::PackUp,
                ] {
                    assert_eq!(dropping.apply(fix.clone()), plain.apply(fix));
                }
            }
        }
    }
    assert!(arrived, "the party reaches Atzhaim");
    assert!(encounters > 0, "the walk meets at least one encounter");
    assert_eq!(dropping, plain);
}

#[test]
fn people_on_the_road_stand_where_their_schedule_puts_them() {
    let mut world = first_leg();
    let gen = ground(&world);
    let (yhlgrym, atzhaim) = (place(&world, "yhlgrym"), place(&world, "atzhaim"));
    let bren = PersonId(world.people.iter().position(|p| p.key == "bren").unwrap() as u32);
    let length = world.road_between(yhlgrym, atzhaim).unwrap().length;
    // Bren walks the whole road in 86 hours, then spends a day in Atzhaim.
    let hours = length.walk_minutes() / 60;
    world
        .apply(Command::SetSchedule {
            person: bren,
            schedule: Schedule {
                spans: vec![
                    Span {
                        hours,
                        whereabouts: Whereabouts {
                            place: atzhaim,
                            site: None,
                            on_the_road: Some(RoadLeg {
                                from: yhlgrym,
                                to: atzhaim,
                            }),
                        },
                    },
                    Span {
                        hours: 24,
                        whereabouts: Whereabouts {
                            place: atzhaim,
                            site: None,
                            on_the_road: None,
                        },
                    },
                ],
            },
        })
        .unwrap();
    let Some(varif_core::NpcPosition::OnRoad { from, to, along }) = world.npc_position(bren) else {
        panic!("Bren is on the road at the start of the cycle or later in it");
    };
    // The party stands just where Bren is: Bren is in the bubble, on the
    // party's own cell.
    on_the_road(&mut world, "yhlgrym", "atzhaim", along);
    assert_eq!((from, to), (yhlgrym, atzhaim));
    let bubble = Bubble::drop_in(&world, &gen).unwrap();
    let met = bubble.people.iter().find(|(id, _)| *id == bren);
    assert_eq!(met, Some(&(bren, bubble.party)));
}

/// A road without a shape, or a generated world of another seed, cannot be
/// dropped into; and a bubble cannot be pulled out of once the party has
/// left its road, which leaves the world as it was.
#[test]
fn dropping_in_and_pulling_out_refuse_what_they_cannot_map() {
    let mut world = first_leg();
    let gen = ground(&world);
    // Sthepenhall to Ayin-lil is not drawn on the map, so it has no shape.
    let (sthepenhall, ayin_lil) = (place(&world, "sthepenhall"), place(&world, "ayin-lil"));
    on_the_road(
        &mut world,
        "sthepenhall",
        "ayin-lil",
        Distance::from_walk_minutes(60),
    );
    assert_eq!(
        Bubble::drop_in(&world, &gen),
        Err(BubbleError::NoRoadShape {
            from: sthepenhall,
            to: ayin_lil
        })
    );

    let other = WorldGen::new(
        world.game_seed() + 1,
        &parse_world_file(FIRST_LEG).unwrap(),
        placeholder_maps(),
    );
    assert!(matches!(
        Bubble::drop_in(&world, &other),
        Err(BubbleError::SeedMismatch { .. })
    ));

    on_the_road(
        &mut world,
        "yhlgrym",
        "atzhaim",
        Distance::from_walk_minutes(600),
    );
    let bubble = Bubble::drop_in(&world, &gen).unwrap();
    on_the_road(
        &mut world,
        "falls",
        "yhlgrym",
        Distance::from_walk_minutes(60),
    );
    let before = world.clone();
    assert_eq!(bubble.pull_out(&mut world, &gen), Err(BubbleError::Stale));
    assert_eq!(world, before);
}

#[test]
fn a_save_on_the_ground_reloads_to_the_same_world_and_bubble() {
    // Roadmap step 70: drop in on the road, walk a few cells, save, load.
    let mut world = first_leg();
    let gen = ground(&world);
    on_the_road(
        &mut world,
        "yhlgrym",
        "atzhaim",
        Distance::from_walk_minutes(30),
    );
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let mut walked = 0;
    for _ in 0..40 {
        let here = bubble.party;
        let next = [
            here.offset(1, 0),
            here.offset(0, 1),
            here.offset(-1, 0),
            here.offset(0, -1),
        ]
        .into_iter()
        .find(|&c| {
            bubble.cell(c).is_some_and(|(_, f)| f & ROAD != 0)
                && bubble.clone().step(&mut world.clone(), &gen, c).is_ok()
                && c != here
        });
        let Some(next) = next else { break };
        bubble.step(&mut world, &gen, next).unwrap();
        walked += 1;
        if walked == 6 {
            break;
        }
    }
    assert!(walked > 0, "the party walked on the road");
    let text = GameSave::new(&world, Some(&bubble), &gen.maps.edits)
        .to_ron()
        .unwrap();
    let (loaded, loaded_bubble, note) = GameSave::from_ron(&text)
        .unwrap()
        .restore(&ground(&world))
        .unwrap();
    assert_eq!(loaded, world);
    assert_eq!(loaded_bubble, Some(bubble));
    assert_eq!(note, None);
    // A bare world, as older saves are, loads with no bubble.
    let old = GameSave::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!((old.world, old.ground), (world, None));
}

#[test]
fn a_fight_begun_dropped_in_moves_onto_the_ground_around_the_party() {
    let mut world = first_leg();
    let gen = ground(&world);
    stand_at(&mut world, "yhlgrym", "market");
    let bubble = Bubble::drop_in(&world, &gen).unwrap();
    let foe = world
        .nearby_npcs()
        .into_iter()
        .find(|&id| !world.person(id).unwrap().in_party)
        .expect("someone at the market");
    world.apply(Command::BeginFight { person: foe }).unwrap();

    assert!(world.lay_fight_on_ground(&bubble));
    let fight = &world.fight.as_ref().unwrap().fight;
    let grid = &fight.grid;
    let leader = fight
        .fighters
        .values()
        .find(|f| grid.world_cell(f.cell) == Some(bubble.party));
    assert!(leader.is_some(), "the leader stands on the party's cell");
    let cells: std::collections::BTreeSet<_> = fight.fighters.values().map(|f| f.cell).collect();
    assert_eq!(cells.len(), fight.fighters.len(), "one fighter a cell");
    assert!(cells.iter().all(|&c| grid.walkable(c)));
    assert!(!world.lay_fight_on_ground(&bubble), "a fight moves once");

    // The fight plays out on the ground.
    world.apply(Command::AutoResolve).unwrap();
    assert!(world
        .fight
        .as_ref()
        .is_none_or(|f| f.fight.outcome.is_some()));
}

/// The minutes the party's steps take hurry nobody round it: people idle
/// only as the seconds pass, and the bubble puts them where that takes them.
#[test]
fn the_partys_steps_leave_other_people_to_idle_at_their_own_pace() {
    let mut world = first_leg();
    stand_at(&mut world, "yhlgrym", "market");
    let gen = ground(&world);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let minute = world.absolute_minute();
    let mut steps = 0;
    for (x, y) in [(1, 0), (0, 1), (-1, 0), (0, -1)].repeat(20) {
        let to = bubble.party.offset(x, y);
        steps += u32::from(bubble.step(&mut world, &gen, to).is_ok());
    }
    assert!(steps > 20, "{steps}");
    assert!(world.absolute_minute() > minute, "the steps took time");
    assert_eq!(world.idle_clock, 0);

    let people = bubble.people.clone();
    world.let_idle(60);
    bubble.place_people(&world, &gen);
    assert_ne!(bubble.people, people, "a minute on they have moved");
    let grid = world.place(world.party_at).unwrap().grid.as_ref().unwrap();
    for (id, cell) in &bubble.people {
        if let (Some(_), Some(at)) = (world.idle_of(*id), world.npc_cell(*id)) {
            assert_eq!(*cell, grid.world_cell(at));
        }
    }
}
