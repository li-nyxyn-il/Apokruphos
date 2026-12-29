//! Marks on the player's map and travel to any point of the world (29 Dec
//! 2026): marking by command, quest and item, taking marks off, and walking
//! across country to a point no road leads to.

mod common;

use common::FIRST_LEG;
use varif_core::{
    load_world, new_mark_key, parse_quest_file, parse_world_file, quest_problems, travel_across,
    way_across, Command, CommandError, Effect, EffectKind, EffectPayload, Event, GameMinutes, Item,
    Knowledge, MapCell, MapMark, MarkedSpot, RevealSource, Terrain, World, WorldCell, WorldGen,
    WorldMaps, CELLS_PER_MAP_CELL, QUARTERS_PER_MINUTE,
};

fn first_leg() -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    // These tests are about the walk.
    for road in &mut world.roads {
        road.encounter_chance = 0;
    }
    world
}

fn ground(world: &World) -> WorldGen {
    let maps = WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        include_str!("../../../data/world/maps/biome_table.ron"),
    )
    .unwrap();
    WorldGen::new(
        world.game_seed(),
        &parse_world_file(FIRST_LEG).unwrap(),
        maps,
    )
}

fn mark(key: &str, name: &str, at: MarkedSpot) -> Knowledge {
    Knowledge::Mark(MapMark {
        key: key.into(),
        name: name.into(),
        at,
    })
}

fn reveal(world: &mut World, knowledge: Knowledge) -> Result<Vec<Event>, CommandError> {
    world.apply(Command::Reveal { knowledge })
}

/// Stands the party in open country at `cell`.
fn stand(world: &mut World, cell: WorldCell) {
    let to = world.neighbours(world.party_at)[0].0;
    world
        .apply(Command::WalkRoad {
            to,
            walked: varif_core::Distance::ZERO,
        })
        .unwrap();
    world
        .apply(Command::StepOffRoad {
            cell,
            quarters: 0,
            terrain: Terrain::Open,
        })
        .unwrap();
}

/// Whether something met the party.
fn met(events: &[Event]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, Event::RoadEncounter { .. }))
}

fn rested(world: &mut World) {
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.fatigue = varif_core::BASE_FATIGUE;
    }
}

/// Walks to `to` in orders of eight hours, rested between them, whatever is
/// met on the way. The orders it took.
fn walk_there(world: &mut World, gen: &WorldGen, to: WorldCell) -> u32 {
    for order in 1..60 {
        rested(world);
        world.fight = None;
        match travel_across(world, gen, to, GameMinutes::from_hours(8)) {
            Ok(crossed) if crossed.arrived => return order,
            Ok(_) => {}
            Err(CommandError::AlreadyThere) => return order - 1,
            Err(error) => panic!("{error}"),
        }
    }
    panic!("never got there");
}

#[test]
fn a_mark_is_made_moved_and_taken_off() {
    let mut world = first_leg();
    let there = MarkedSpot::Cell(WorldCell::new(900_000, 700_000));
    let events = reveal(&mut world, mark("cave", "The cave", there)).unwrap();
    assert_eq!(
        events,
        vec![Event::PlaceMarked {
            key: "cave".into(),
            name: "The cave".into(),
            source: RevealSource::Direct,
        }]
    );
    assert!(world.known.knows(&mark("cave", "", there)));
    // Again changes nothing, and somewhere else moves it.
    assert_eq!(
        reveal(&mut world, mark("cave", "The cave", there)).unwrap(),
        vec![]
    );
    let map = MarkedSpot::Map(MapCell::new(1200, 900));
    assert_eq!(
        reveal(&mut world, mark("cave", "The cave", map))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(world.known.marks.len(), 1);
    assert_eq!(
        world.known.marks["cave"].at.cell().map_cell(),
        MapCell::new(1200, 900)
    );

    let events = world.apply(Command::Unmark { key: "cave".into() }).unwrap();
    assert!(matches!(&events[..], [Event::MarkRemoved { name, .. }] if name == "The cave"));
    assert!(world.known.marks.is_empty());
    assert_eq!(
        world.apply(Command::Unmark { key: "cave".into() }),
        Err(CommandError::UnknownMark("cave".into()))
    );
    assert_eq!(
        reveal(&mut world, mark(" ", "A name", there)),
        Err(CommandError::BlankMark)
    );
}

#[test]
fn the_players_marks_never_share_a_key() {
    let mut world = first_leg();
    let at = MarkedSpot::Cell(WorldCell::new(1, 1));
    for _ in 0..3 {
        let key = new_mark_key(&world.known.marks);
        reveal(&mut world, mark(&key, "Mark", at)).unwrap();
    }
    let first = world.known.marks.keys().next().unwrap().clone();
    world.apply(Command::Unmark { key: first }).unwrap();
    let key = new_mark_key(&world.known.marks);
    assert!(!world.known.marks.contains_key(&key));
}

#[test]
fn reading_an_item_marks_the_map_and_a_save_keeps_it() {
    let mut world = first_leg();
    let mut chart = Item::goods("Old chart", 1);
    chart.effects = vec![Effect {
        kind: EffectKind::Use,
        payload: EffectPayload::Reveal(mark(
            "barrow",
            "The barrow",
            MarkedSpot::Map(MapCell::new(1200, 900)),
        )),
    }];
    let player = world.people.iter().position(|p| p.is_player()).unwrap();
    world.people[player].sheet.as_mut().unwrap().carry(chart);
    let events = world
        .apply(Command::Use {
            item: "Old chart".into(),
        })
        .unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::PlaceMarked {
            source: RevealSource::Item { .. },
            ..
        }
    )));
    let text = ron::to_string(&world.known).unwrap();
    let back: varif_core::PlayerKnowledge = ron::from_str(&text).unwrap();
    assert_eq!(back, world.known);
    assert!(back.marks.contains_key("barrow"));
}

const QUEST: &str = r#"(
    key: "the-cairn",
    name: "The Cairn",
    kind: Side,
    start: AtStart,
    first: "go",
    stages: [
        (
            key: "go",
            on_enter: [Reveal(Mark((key: "cairn", name: "The cairn", at: Cell((x: 1000, y: 1000)))))],
            exits: [(
                trigger: ReachedSpot(at: Cell((x: 1000, y: 1000)), cells: 50),
                actions: [Unmark("cairn")],
                to: "there",
            )],
        ),
        (key: "there", ending: Some(Succeeded)),
    ],
)"#;

/// A quest marks where to go, and coming there moves it on, whether or not
/// the player kept the mark.
#[test]
fn a_quest_marks_a_spot_and_goes_on_when_the_party_reaches_it() {
    for keeps in [true, false] {
        let mut world = first_leg();
        let quest = parse_quest_file(QUEST).unwrap();
        world.quests.push(quest);
        world
            .apply(Command::StartQuest {
                quest: "the-cairn".into(),
            })
            .unwrap();
        assert!(world.known.marks.contains_key("cairn"));
        if !keeps {
            world
                .apply(Command::Unmark {
                    key: "cairn".into(),
                })
                .unwrap();
        }
        stand(&mut world, WorldCell::new(1000, 1100));
        assert!(world.quest_states["the-cairn"].outcome.is_none());
        world
            .apply(Command::StepOffRoad {
                cell: WorldCell::new(1000, 1040),
                quarters: 240,
                terrain: Terrain::Open,
            })
            .unwrap();
        assert!(world.quest_states["the-cairn"].outcome.is_some(), "{keeps}");
        assert!(world.known.marks.is_empty());
    }
    let mut world = first_leg();
    world
        .quests
        .push(parse_quest_file(&QUEST.replace("x: 1000", "x: -1000")).unwrap());
    let quest = &world.quests[world.quests.len() - 1];
    let problems = quest_problems(&world, quest, &world.quests);
    assert_eq!(problems.len(), 2, "{problems:?}");
}

/// Open country is crossed in straight lines, for no more than the field
/// asks, and the clock pays for all of it.
#[test]
fn the_party_crosses_country_to_a_point_with_no_road() {
    let mut world = first_leg();
    let gen = ground(&world);
    let home = world.place(world.party_at).unwrap().key.clone();
    let start = gen
        .roads
        .lines
        .iter()
        .find_map(|l| {
            let ends = [(&l.from, l.start()), (&l.to, l.end())];
            ends.into_iter().find(|(key, _)| **key == home)
        })
        .unwrap()
        .1;
    let to = start.offset(-9_000, -5_000);

    // Out of the town by a gate, then across.
    let way = way_across(&world, &gen, to).unwrap();
    assert!(way.out.is_some());
    assert!(!way.short);
    assert_eq!(way.end(), to);
    let field = gen.field().route(way.start, to).unwrap();
    assert!(way.quarters <= field.quarters + 744 * 24);
    assert!(way.legs.len() < field.cells.len() / 2, "{:?}", way.legs);

    rested(&mut world);
    let before = world.absolute_minute();
    let events = travel_across(&mut world, &gen, to, GameMinutes::from_hours(2))
        .unwrap()
        .events;
    assert!(world.off_road.is_some());
    let spent = world.absolute_minute() - before;
    assert!(met(&events) || (120..120 + 60).contains(&spent), "{spent}");
    // The moves join up, from the gate to where the party is.
    let mut at = way.start;
    for event in &events {
        if let Event::CrossedCountry { from, to, .. } = event {
            assert_eq!(*from, at);
            at = *to;
        }
    }
    assert_eq!(at, world.off_road.unwrap().cell);

    walk_there(&mut world, &gen, to);
    assert_eq!(world.off_road.unwrap().cell, to);
    let minutes = way.quarters / u64::from(QUARTERS_PER_MINUTE);
    assert!(minutes > 60 * 5, "a real walk: {minutes}");
}

/// A point nobody can stand on is walked to as near as may be: out at sea
/// and on the steepest ground of the map.
#[test]
fn a_point_out_of_reach_is_come_as_near_to_as_can_be() {
    let world = first_leg();
    let gen = ground(&world);
    let field = gen.field();
    let start = way_across(&world, &gen, WorldCell::new(0, 0)).map(|way| way.start);
    let here = way_across(&world, &gen, gen.roads.lines[0].start())
        .unwrap()
        .start
        .map_cell();
    assert!(start.is_none(), "the corner of the map is far out at sea");
    // The nearest ground to the party that has land all round it and is too
    // steep to stand on.
    let blocked = (0..2316)
        .flat_map(|y| (0..2770).map(move |x| MapCell::new(x, y)))
        .filter(|&m| field.terrain(m).is_none())
        .filter(|&m| gen.maps.biome_at(varif_core::map_cell_centre(m)).is_some())
        .min_by_key(|m| (m.x - here.x).pow(2) + (m.y - here.y).pow(2))
        .expect("some ground is too steep");
    let to = varif_core::map_cell_centre(blocked);
    let way = way_across(&world, &gen, to).unwrap();
    assert!(way.short);
    assert!(field.terrain(way.end().map_cell()).is_some());
    let (dx, dy) = (way.end().x - to.x, way.end().y - to.y);
    let far = (i64::from(dx).pow(2) + i64::from(dy).pow(2)).isqrt();
    assert!(far < i64::from(CELLS_PER_MAP_CELL) * 60, "{far}");
}

#[test]
fn a_party_in_camp_or_mounted_is_refused_and_nothing_changes() {
    let mut world = first_leg();
    let gen = ground(&world);
    let to = gen.roads.lines[0].start().offset(3_000, 3_000);
    world.travel_mode = varif_core::TravelMode::Horse;
    let before = world.clone();
    let order = |world: &mut World| travel_across(world, &gen, to, GameMinutes::from_hours(1));
    assert_eq!(order(&mut world), Err(CommandError::NotOnFoot));
    assert!(world == before);
    world.travel_mode = varif_core::TravelMode::OnFoot;
    world.camped = true;
    assert_eq!(order(&mut world), Err(CommandError::StillCamped));
}
