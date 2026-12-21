//! Creatures in the bubble (Fauna Mob3, `varif_core::roam`): what a chunk
//! holds comes from the seed, the day and the chunk; creatures stand only
//! where they can, keep their number, wander, and are saved.

mod common;
use common::FIRST_LEG;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use varif_core::chunk::{fnv1a, BLOCKED};
use varif_core::encounter::encounter_tables;
use varif_core::{
    cells_join, load_world, mob, parse_world_file, spawn_chunk, Bubble, ChunkCoord, Distance,
    GameSave, Journey, MobInstance, MobState, ScatterTable, World, WorldCell, WorldGen, WorldMaps,
    CLIFF, MAX_ROAMING, ROAD, ROAM_TICK, SPAWN_CLEARANCE, STAMP, WATER,
};

fn world_and_ground() -> (World, WorldGen) {
    let world = load_world(FIRST_LEG).unwrap();
    let maps = WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        include_str!("../../../data/world/maps/biome_table.ron"),
    )
    .unwrap();
    let props = ScatterTable::from_text(
        include_str!("../../../data/world/maps/scatter.ron"),
        &maps.table,
    )
    .unwrap();
    let gen = WorldGen::new(
        world.game_seed(),
        &parse_world_file(FIRST_LEG).unwrap(),
        maps,
    )
    .with_scatter(props);
    (world, gen)
}

/// Puts the party `minutes` along the road from Yhlgrym to Atzhaim.
fn on_the_road(world: &mut World, minutes: u32) {
    let at = |world: &World, key| world.find_place(key).unwrap();
    let (from, to) = (at(world, "yhlgrym"), at(world, "atzhaim"));
    let road = *world.road_between(from, to).unwrap();
    world.party_at = from;
    world.party_site = None;
    world.party_pos = None;
    world.journey = Some(Journey {
        from,
        to,
        length: road.length,
        walked: Distance::from_walk_minutes(minutes),
        encounter_chance: 0,
        last_encounter_roll: None,
    });
}

/// The first moment along the road whose bubble holds a creature.
fn bubble_with_mobs(world: &mut World, gen: &WorldGen) -> Bubble {
    (20..)
        .step_by(3)
        .take(200)
        .find_map(|minutes| {
            on_the_road(world, minutes);
            let bubble = Bubble::drop_in(world, gen).unwrap();
            (!bubble.mobs.is_empty()).then_some(bubble)
        })
        .expect("some bubble on the road holds a creature")
}

/// Each creature is on a cell of its own, in the bubble, that it can stand on.
fn all_stand(bubble: &Bubble) {
    assert!(bubble.mobs.len() <= MAX_ROAMING);
    let mut taken = BTreeSet::from([bubble.party]);
    for m in &bubble.mobs {
        let (_, flags) = bubble.cell(m.cell).expect("in the bubble");
        assert_eq!(flags & (WATER | CLIFF | BLOCKED | STAMP), 0, "{m:?}");
        assert!(taken.insert(m.cell), "two on {:?}", m.cell);
    }
}

fn apart(a: WorldCell, b: WorldCell) -> i64 {
    i64::from(a.x - b.x).pow(2) + i64::from(a.y - b.y).pow(2)
}

/// The groups of a block of chunks around the middle of the road.
fn groups(world: &mut World, gen: &WorldGen, day: u64, hour: u8) -> Vec<Vec<MobInstance>> {
    on_the_road(world, 600);
    let centre = Bubble::drop_in(world, gen).unwrap().centre;
    let table = &encounter_tables()["yhlvyn_gorge"];
    (-8..8)
        .flat_map(|dy| (-8..8).map(move |dx| ChunkCoord::new(centre.x + dx, centre.y + dy)))
        .map(|at| spawn_chunk(gen.seed, day, &gen.chunk(at), table, hour))
        .filter(|group| !group.is_empty())
        .collect()
}

/// A chunk's group is the seed's and the day's, a whole group of one
/// species that is about at the hour, on clear ground off the road. The
/// pinned number holds natively and on wasm32.
#[test]
fn a_chunk_holds_the_same_group_for_the_same_seed_and_day() {
    let (mut world, gen) = world_and_ground();
    let first = groups(&mut world, &gen, 3, 12);
    assert!(first.len() >= 3, "{} groups", first.len());
    assert_eq!(groups(&mut world, &gen, 3, 12), first);
    assert_ne!(groups(&mut world, &gen, 4, 12), first);
    for group in &first {
        let def = mob(&group[0].def).unwrap();
        let sizes = usize::from(def.group.0)..=usize::from(def.group.1);
        assert!(sizes.contains(&group.len()), "{group:?}");
        assert_ne!(def.id.as_str(), "wolf", "wolves are about at night");
        for m in group {
            assert_eq!((&m.def, m.state), (&def.id, MobState::Idle));
            assert_eq!(m.cell.chunk(), m.home);
            let (x, y) = m.cell.in_chunk();
            let flags = gen.chunk(m.home).flags(x, y);
            assert_eq!(flags & (WATER | CLIFF | BLOCKED | STAMP | ROAD), 0);
        }
    }
    assert_eq!(
        fnv1a(format!("{first:?}").as_bytes()),
        11_792_740_000_598_423_078
    );
}

/// Dropping in along the whole road: creatures stand well clear of the
/// party, and the same moment holds the same ones. In a town there are none
/// on the town's ground.
#[test]
fn creatures_stand_clear_of_the_party_and_out_of_towns() {
    let (mut world, gen) = world_and_ground();
    let mut seen = 0;
    for minutes in (0..240).step_by(4) {
        on_the_road(&mut world, minutes);
        let before = world.clone();
        let bubble = Bubble::drop_in(&world, &gen).unwrap();
        assert_eq!(world, before);
        all_stand(&bubble);
        for m in &bubble.mobs {
            assert!(apart(m.cell, bubble.party) > i64::from(SPAWN_CLEARANCE).pow(2));
        }
        seen += bubble.mobs.len();
    }
    assert!(seen > 0);
    let again = Bubble::drop_in(&world, &gen).unwrap();
    assert_eq!(again, Bubble::drop_in(&world, &gen).unwrap());
}

/// An hour of wandering: creatures move, stay where they can stand, and end
/// in the same cells whether the hour comes in one piece or many.
#[test]
fn creatures_wander_the_same_however_the_time_is_cut() {
    let (mut world, gen) = world_and_ground();
    let mut whole = bubble_with_mobs(&mut world, &gen);
    let start = whole.clone();
    let mut pieces = whole.clone();
    let ticks = 600;
    whole.advance_mobs(ticks * ROAM_TICK);
    for _ in 0..ticks * ROAM_TICK / 4 {
        pieces.advance_mobs(4);
        all_stand(&pieces);
    }
    assert_eq!(whole, pieces);
    assert_eq!(whole.mobs.len(), start.mobs.len());
    assert!(whole
        .mobs
        .iter()
        .zip(&start.mobs)
        .any(|(a, b)| a.cell != b.cell));
}

/// The steps from the party's cell down the road toward Atzhaim, as far as
/// the bubble shows it.
fn down_the_road(bubble: &Bubble, gen: &WorldGen) -> Vec<WorldCell> {
    let track = gen.track("yhlgrym", "atzhaim").unwrap();
    let near = track.nearest(bubble.party);
    let mut from = BTreeMap::from([(bubble.party, bubble.party)]);
    let mut queue = VecDeque::from([bubble.party]);
    while let Some(at) = queue.pop_front() {
        for (dx, dy) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
            let next = at.offset(dx, dy);
            let (Some(a), Some(b)) = (bubble.cell(at), bubble.cell(next)) else {
                continue;
            };
            if b.1 & ROAD != 0 && cells_join(a, b) && !from.contains_key(&next) {
                from.insert(next, at);
                queue.push_back(next);
            }
        }
    }
    let mut at = *from
        .keys()
        .max_by_key(|&&c| track.along_of(c, near))
        .unwrap();
    let mut path = Vec::new();
    while at != bubble.party {
        path.push(at);
        at = from[&at];
    }
    path.reverse();
    path
}

/// Walking down the road, creatures come and go with their chunks, never
/// more than the cap, never one twice, and the world is what it is without
/// them. After a jump of the clock they are the new day's.
#[test]
fn creatures_come_and_go_with_the_chunks() {
    let (mut world, gen) = world_and_ground();
    on_the_road(&mut world, 30);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let mut bare_world = world.clone();
    let mut bare = bubble.clone();
    let mut met = BTreeSet::new();
    for _ in 0..16 {
        for next in down_the_road(&bubble, &gen) {
            bubble.step(&mut world, &gen, next).unwrap();
            bare.mobs.clear();
            bare.step(&mut bare_world, &gen, next).unwrap();
            all_stand(&bubble);
            let uids: BTreeSet<_> = bubble.mobs.iter().map(|m| m.uid).collect();
            assert_eq!(uids.len(), bubble.mobs.len());
            met.extend(uids);
        }
    }
    assert!(!met.is_empty(), "nothing met");
    assert!(met.len() > bubble.mobs.len(), "none left behind");
    assert_eq!(world, bare_world);

    world.date = world.date.next_day();
    let here = bubble.party;
    let back = [(1, 0), (0, 1), (-1, 0), (0, -1)]
        .map(|(dx, dy)| here.offset(dx, dy))
        .into_iter()
        .find(|&c| bubble.clone().step(&mut world.clone(), &gen, c).is_ok())
        .unwrap();
    let old: BTreeSet<_> = bubble.mobs.iter().map(|m| m.uid).collect();
    bubble.step(&mut world, &gen, back).unwrap();
    assert!(bubble.mobs.iter().all(|m| !old.contains(&m.uid)));
}

/// A saved game puts every creature back; a save from before there were any
/// loads with none.
#[test]
fn a_save_keeps_every_creature_in_place() {
    let (mut world, gen) = world_and_ground();
    let mut bubble = bubble_with_mobs(&mut world, &gen);
    bubble.advance_mobs(1003);
    let text = GameSave::new(&world, Some(&bubble), &gen.maps.edits)
        .to_ron()
        .unwrap();
    let load = |text: &str| {
        let (_, loaded, _) = GameSave::from_ron(text).unwrap().restore(&gen).unwrap();
        loaded.unwrap()
    };
    let mut loaded = load(&text);
    assert_eq!(loaded, bubble);
    loaded.advance_mobs(777);
    bubble.advance_mobs(777);
    assert_eq!(loaded, bubble, "and they go on as they would have");

    // The same text as an older build wrote it, without the new fields.
    let ground = text.find("ground: Some(").unwrap();
    let from = ground + text[ground..].find("        mobs: [").unwrap();
    let to = from + text[from..].find("mob_quarters").unwrap();
    let to = to + text[to..].find('\n').unwrap() + 1;
    let old = load(&format!("{}{}", &text[..from], &text[to..]));
    assert!(old.mobs.is_empty());
    assert_eq!((old.party, &old.people), (bubble.party, &bubble.people));
}
