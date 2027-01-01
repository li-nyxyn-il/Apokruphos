//! Creatures in the bubble (Fauna Mob3, `varif_core::roam`): what a chunk
//! holds comes from the seed, the day and the chunk; creatures stand only
//! where they can, keep their number, wander, and are saved.

mod common;
use common::FIRST_LEG;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use varif_core::chunk::{fnv1a, BLOCKED};
use varif_core::encounter::encounter_tables;
use varif_core::roam::clearance;
use varif_core::weather::SkyState;
use varif_core::{
    cells_join, load_world, mob, parse_world_file, spawn_chunk, spawn_game, spawn_wraiths, Bubble,
    BubbleError, ChunkCoord, Command, Distance, Event, GameSave, Journey, MobId, MobInstance,
    MobState, OffRoad, ScatterTable, World, WorldCell, WorldGen, WorldMaps, CLEARED_DAYS, CLIFF,
    MAX_ROAMING, ROAD, ROAM_TICK, STAMP, WATER,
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

/// Puts the party `minutes` along the road from `from` to `to`.
fn on_the_road_from(world: &mut World, from: &str, to: &str, minutes: u32) {
    let at = |world: &World, key| world.find_place(key).unwrap();
    let (from, to) = (at(world, from), at(world, to));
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

/// Puts the party `minutes` along the road from Yhlgrym to Atzhaim.
fn on_the_road(world: &mut World, minutes: u32) {
    on_the_road_from(world, "yhlgrym", "atzhaim", minutes);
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

/// The groups ten leagues along the road from Yhlgrym.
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
        let (fewest, most) = def.standing();
        let sizes = usize::from(fewest)..=usize::from(most);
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
        2_232_370_216_039_760_625
    );
}

/// The quiet game besides: common, never dangerous, never the same species as
/// the chunk's group, whose number a fight would count it in, and rabbits and
/// jackalopes among it.
#[test]
fn quiet_game_is_common_and_never_dangerous() {
    let (mut world, gen) = world_and_ground();
    on_the_road(&mut world, 600);
    let centre = Bubble::drop_in(&world, &gen).unwrap().centre;
    let table = &encounter_tables()["yhlvyn_gorge"];
    let (mut bands, mut kinds) = (0, BTreeSet::new());
    for (dx, dy) in (-5..5).flat_map(|dy| (-5..5).map(move |dx| (dx, dy))) {
        let chunk = gen.chunk(ChunkCoord::new(centre.x + dx, centre.y + dy));
        for day in 0..10 {
            let group = spawn_chunk(gen.seed, day, &chunk, table, 12);
            let game = spawn_game(gen.seed, day, &chunk, table, 12);
            bands += usize::from(!game.is_empty());
            for m in &game {
                assert!(!mob(&m.def).unwrap().hostile);
                assert!(group.iter().all(|other| other.def != m.def));
                kinds.insert(m.def.to_string());
            }
        }
    }
    assert!((60..=250).contains(&bands), "{bands} bands in 1,000");
    assert!(kinds.contains("rabbit") && kinds.contains("jackalope"));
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
            assert!(apart(m.cell, bubble.party) > i64::from(clearance(&m.def)).pow(2));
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
    whole.advance_mobs(&world, ticks * ROAM_TICK);
    for _ in 0..ticks * ROAM_TICK / 4 {
        pieces.advance_mobs(&world, 4);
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
    // Walk in daylight, when the valley's wolves won't interrupt the walk.
    world.hour = 12;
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
    bubble.advance_mobs(&world, 1003);
    let text = GameSave::new(&world, Some(&bubble), &gen.maps.edits)
        .to_ron()
        .unwrap();
    let load = |text: &str| {
        let (_, loaded, _) = GameSave::from_ron(text).unwrap().restore(&gen).unwrap();
        loaded.unwrap()
    };
    let mut loaded = load(&text);
    assert_eq!(loaded, bubble);
    loaded.advance_mobs(&world, 777);
    bubble.advance_mobs(&world, 777);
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

/// Puts `count` of a species next door to the party's next step, all after
/// it, from a chunk of the bubble.
fn put_beside(bubble: &mut Bubble, def: &str, count: u64, near: WorldCell) {
    bubble.mobs.clear();
    let free: Vec<WorldCell> = (-3..=3)
        .flat_map(|dy| (-3..=3).map(move |dx| near.offset(dx, dy)))
        .filter(|&c| {
            let bad = WATER | CLIFF | BLOCKED | STAMP;
            c != near && c != bubble.party && bubble.cell(c).is_some_and(|(_, f)| f & bad == 0)
        })
        .take(count as usize)
        .collect();
    assert_eq!(free.len() as u64, count);
    for (i, cell) in free.into_iter().enumerate() {
        bubble.mobs.push(MobInstance {
            uid: varif_core::MobUid(i as u64),
            def: MobId::new(def),
            cell,
            home: bubble.centre,
            state: MobState::Idle,
        });
    }
}

fn fights_begun(events: &[Event]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, Event::FightBegan { .. }))
        .count()
}

/// Wolves beside the road come at the party in its next step: one fight,
/// with the whole pack, which leaves the ground for it. Beaten, their chunk
/// stays empty for `CLEARED_DAYS` and then holds groups again.
#[test]
fn an_attack_opens_one_fight_and_a_beaten_group_stays_gone() {
    let (mut world, gen) = world_and_ground();
    on_the_road(&mut world, 60);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let path = down_the_road(&bubble, &gen);
    put_beside(&mut bubble, "wolf", 3, path[0]);
    let mut events = Vec::new();
    for &next in &path {
        events.extend(bubble.step(&mut world, &gen, next).unwrap());
        if world.fight.is_some() {
            break;
        }
    }
    assert_eq!(fights_begun(&events), 1);
    let fight = world.fight.as_ref().unwrap();
    assert_eq!(fight.mobs.len(), 3);
    assert_eq!(fight.roamed_from, Some(bubble.centre));
    assert!(bubble.mobs.is_empty());
    assert!(bubble.advance_mobs(&world, 10_000).is_none());

    // The party beats them.
    let fight = world.fight.as_mut().unwrap();
    for (key, fighter) in &mut fight.fight.fighters {
        if fight.mobs.contains_key(key) {
            fighter.health = 0;
            fighter.standing = varif_core::combat::Standing::Fled;
        }
    }
    world.apply(Command::AutoResolve).unwrap();
    assert!(world.fight.is_none());
    let days = |world: &World| {
        let start = varif_core::Date {
            year: 0,
            day_of_year: 0,
        };
        u64::from(world.date.days_since(start))
    };
    assert_eq!(
        world.cleared,
        BTreeMap::from([(bubble.centre, days(&world))])
    );
}

/// A cleared chunk holds nothing until `CLEARED_DAYS` have gone, then what
/// its day draws.
#[test]
fn a_cleared_chunk_refills_after_cleared_days() {
    let (mut world, gen) = world_and_ground();
    let bubble = bubble_with_mobs(&mut world, &gen);
    let home = bubble.mobs[0].home;
    let start = varif_core::Date {
        year: 0,
        day_of_year: 0,
    };
    let today = u64::from(world.date.days_since(start));
    let held = |world: &World| {
        let bubble = Bubble::drop_in(world, &gen).unwrap();
        bubble.mobs.iter().any(|m| m.home == home)
    };
    for (since, holds) in [(0, false), (CLEARED_DAYS - 1, false), (CLEARED_DAYS, true)] {
        world.cleared = BTreeMap::from([(home, today - since)]);
        assert_eq!(held(&world), holds, "{since} days on");
    }
    // And the clearing is saved.
    let text = GameSave::new(&world, None, &gen.maps.edits)
        .to_ron()
        .unwrap();
    assert_eq!(GameSave::from_ron(&text).unwrap().world, world);
}

/// On the step where the road's own encounter stops the party, roaming
/// wolves wait: never two fights from one step.
#[test]
fn a_road_encounter_and_an_attack_never_share_a_step() {
    let (mut world, gen) = world_and_ground();
    let mut both_ready = 0;
    for minutes in (60..120).step_by(5) {
        on_the_road(&mut world, minutes);
        world.fight = None;
        world.holdup = None;
        world.journey.as_mut().unwrap().encounter_chance = 100;
        let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
        for next in down_the_road(&bubble, &gen) {
            put_beside(&mut bubble, "wolf", 2, next);
            let minute = world.absolute_minute();
            let calm = bubble.clone();
            // Hold the pack back until the step on which the minute turns.
            let mut trial = world.clone();
            bubble.mobs.clear();
            let events = bubble.step(&mut trial, &gen, next).unwrap();
            if trial.absolute_minute() == minute {
                world = trial;
                continue;
            }
            let met = |e: &Event| matches!(e, Event::RoadEncounter { .. });
            assert!(events.iter().any(met));
            let mut bubble = calm;
            let events = bubble.step(&mut world, &gen, next).unwrap();
            assert!(events.iter().any(met));
            assert!(fights_begun(&events) <= 1);
            assert_eq!(bubble.mobs.len(), 2, "the pack has not struck");
            both_ready += 1;
            break;
        }
    }
    assert!(both_ready > 0);
}

/// The party hunts a herd it can see, all of it, and not one it can't.
#[test]
fn the_party_hunts_a_creature_in_sight() {
    let (mut world, gen) = world_and_ground();
    on_the_road(&mut world, 60);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let near = down_the_road(&bubble, &gen)[1];
    put_beside(&mut bubble, "deer", 3, near);
    let uid = bubble.mobs[0].uid;
    let before = (world.clone(), bubble.clone());
    assert_eq!(
        bubble.hunt(&mut world, varif_core::MobUid(99)),
        Err(BubbleError::OutOfSight)
    );
    assert_eq!((world.clone(), bubble.clone()), before);
    let events = bubble.hunt(&mut world, uid).unwrap();
    assert_eq!(fights_begun(&events), 1);
    assert_eq!(world.fight.as_ref().unwrap().mobs.len(), 3);
    assert!(bubble.mobs.is_empty());
}

/// Standing still while the clock runs, the party is attacked too.
#[test]
fn waiting_creatures_come_while_the_party_stands() {
    let (mut world, gen) = world_and_ground();
    on_the_road(&mut world, 60);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let near = down_the_road(&bubble, &gen)[0];
    put_beside(&mut bubble, "wolf", 2, near);
    let events = bubble.pass_time(&mut world, &gen, 40 * ROAM_TICK).unwrap();
    assert_eq!(fights_begun(&events), 1);
    let again = bubble.pass_time(&mut world, &gen, 40 * ROAM_TICK).unwrap();
    assert!(again.is_empty());
}

/// Whether a cell of the bubble is as high as its biome asks for wraiths to
/// come from it.
fn is_high(bubble: &Bubble, gen: &WorldGen, cell: WorldCell) -> bool {
    let (x, y) = cell.in_chunk();
    let biome = bubble.chunks[&cell.chunk()].biome(x, y);
    i64::from(bubble.cell(cell).unwrap().0) >= i64::from(gen.maps.table.wraiths_from(biome))
}

/// The bubble where a road crosses the height, with ground on both sides of
/// it: the road from Yhlgrym to Atzhaim, which climbs through 1,500 m on the
/// 1 Jan 2027 sculpt. The Hylhaim–Heedhaim road now stands above 2,300 m.
fn at_the_height(world: &mut World, gen: &WorldGen) -> Bubble {
    (20..900)
        .step_by(3)
        .find_map(|minutes| {
            on_the_road_from(world, "yhlgrym", "atzhaim", minutes);
            let bubble = Bubble::drop_in(world, gen).ok()?;
            let high = bubble
                .chunks
                .keys()
                .filter(|c| is_high(&bubble, gen, c.cell(16, 16)));
            (1..=8).contains(&high.count()).then_some(bubble)
        })
        .expect("the road crosses the height")
}

/// A thousand days, hour by hour, where the road passes the height: a
/// wraith is only ever there at night and in fog, only appears on high
/// ground, and no kryptid comes at all.
#[test]
fn wraiths_come_only_at_night_in_fog_and_from_high_ground() {
    let (mut world, gen) = world_and_ground();
    let mut bubble = at_the_height(&mut world, &gen);
    let (mut met, mut foggy_days, mut clear_nights) = (BTreeSet::new(), 0, 0);
    for _ in 0..1000 {
        for hour in 0..24 {
            world.hour = hour;
            // Only wraiths, so the cap on creatures leaves them room.
            bubble.mobs.clear();
            bubble.pass_time(&mut world, &gen, 0).unwrap();
            let fog = world
                .party_weather(varif_core::weather::climates())
                .is_some_and(|w| w.sky == SkyState::Fog);
            foggy_days += u32::from(fog && world.is_daylight());
            clear_nights += u32::from(!fog && !world.is_daylight());
            for m in &bubble.mobs {
                let Some(spirit) = mob(&m.def).unwrap().spirit else {
                    continue;
                };
                assert_eq!(m.def.as_str(), "mahni", "{spirit:?}");
                assert!(fog && !world.is_daylight(), "{:?} {hour}", world.date);
                assert!(is_high(&bubble, &gen, m.cell), "{m:?}");
                met.insert(m.uid);
            }
        }
        world.date = world.date.next_day();
    }
    assert!(met.len() > 20, "{} wraiths", met.len());
    assert!(foggy_days > 100 && clear_nights > 100);
}

/// A bubble in Shentzlia where some ground is at the biome's wraith height
/// and some lies between that and the usual 1,000 m. The temporary biome
/// map v2 paints the valley floor below 1,000 m, so this band is off the
/// valley road, on a slope of the basin. The 1 Jan 2027 sculpt moved that
/// slope; the old window at (5210, 4240) now stands above 2,700 m.
fn in_shentzlia_between(world: &mut World, gen: &WorldGen) -> Bubble {
    on_the_road(world, 60);
    let left = world.journey.expect("on the road");
    let per = gen.maps.height.grid.cells_per_pixel();
    let usual = i64::from(gen.maps.table.wraiths_from(None));
    for py in 4008..4032 {
        for px in 6136..6216 {
            let cell = gen
                .maps
                .height
                .grid
                .pixel_origin(px, py)
                .offset(per / 2, per / 2);
            world.journey = None;
            world.off_road = Some(OffRoad {
                cell,
                stepped_off: Some(cell),
                left,
                carry: 0,
                last_encounter_roll: None,
            });
            let Ok(bubble) = Bubble::drop_in(world, gen) else {
                continue;
            };
            let mut high = false;
            let mut between = false;
            for chunk in bubble.chunks.values() {
                let cells = || (0..32).flat_map(|y| (0..32).map(move |x| (x, y)));
                let low = cells().all(|(x, y)| !is_high(&bubble, gen, chunk.coord.cell(x, y)));
                high |= !low;
                between |= low && cells().all(|(x, y)| i64::from(chunk.height(x, y)) > usual);
            }
            if high && between {
                return bubble;
            }
        }
    }
    panic!("Shentzlia still has ground between 1,000 m and its wraith height");
}

/// Low ground gives none in the thickest fog, and a chunk of high ground
/// gives the same ones for the same seed and hour.
#[test]
fn low_ground_gives_no_wraiths() {
    let (mut world, gen) = world_and_ground();
    let bubble = in_shentzlia_between(&mut world, &gen);
    let (mut given, mut between) = ([0, 0], false);
    for chunk in bubble.chunks.values() {
        let cells = || (0..32).flat_map(|y| (0..32).map(move |x| (x, y)));
        let low = cells().all(|(x, y)| !is_high(&bubble, &gen, chunk.coord.cell(x, y)));
        // Shentzlia's own height is above the usual one, and it is what counts.
        let usual = i64::from(gen.maps.table.wraiths_from(None));
        between |= low && cells().all(|(x, y)| i64::from(chunk.height(x, y)) > usual);
        for hour in 0..2000 {
            let group = spawn_wraiths(gen.seed, hour, chunk, &gen.maps.table);
            assert_eq!(spawn_wraiths(gen.seed, hour, chunk, &gen.maps.table), group);
            assert!(group.iter().all(|m| is_high(&bubble, &gen, m.cell)));
            given[usize::from(low)] += group.len();
        }
    }
    assert!(given[0] > 0 && between);
    assert_eq!(given[1], 0);
}

/// Wraiths that are about go at first light, and when the fog lifts, while
/// the animals stay.
#[test]
fn wraiths_withdraw_at_dawn_and_when_the_fog_lifts() {
    let (mut world, gen) = world_and_ground();
    let mut bubble = at_the_height(&mut world, &gen);
    let near = down_the_road(&bubble, &gen)[0];
    put_beside(&mut bubble, "mahni", 2, near);
    let wraiths = bubble.mobs.clone();
    put_beside(&mut bubble, "deer", 1, near.offset(0, 6));
    bubble.mobs[0].uid = varif_core::MobUid(50);
    bubble.mobs.extend(wraiths);
    let kinds = |world: &mut World, hour, sky| {
        world.hour = hour;
        world.weather_override = Some(sky);
        let mut bubble = bubble.clone();
        bubble.minute = world.absolute_minute();
        bubble.pass_time(world, &gen, 0).unwrap();
        let count = |def| bubble.mobs.iter().filter(|m| m.def.as_str() == def).count();
        (count("mahni"), count("deer"))
    };
    assert_eq!(kinds(&mut world, 1, SkyState::Fog), (2, 1));
    assert_eq!(kinds(&mut world, 12, SkyState::Fog), (0, 1));
    assert_eq!(kinds(&mut world, 1, SkyState::Overcast), (0, 1));
}

/// A wraith that reaches the party opens a fight with its group.
#[test]
fn wraiths_that_reach_the_party_open_a_fight() {
    let (mut world, gen) = world_and_ground();
    world.hour = 1;
    world.weather_override = Some(SkyState::Fog);
    let mut bubble = at_the_height(&mut world, &gen);
    let near = down_the_road(&bubble, &gen)[0];
    put_beside(&mut bubble, "mahni", 2, near);
    let events = bubble.pass_time(&mut world, &gen, 40 * ROAM_TICK).unwrap();
    assert_eq!(fights_begun(&events), 1);
    let fight = world.fight.as_ref().unwrap();
    assert!(fight.mobs.values().all(|def| def.as_str() == "mahni"));
    assert!(bubble
        .mobs
        .iter()
        .all(|m| m.def.as_str() != "mahni" || m.home != bubble.centre));
}

/// Wraiths come into an unwatched camp and stay out of a watched one, while
/// the watch lasts.
#[test]
fn a_night_watch_keeps_roaming_wraiths_out_of_the_camp() {
    let (mut world, gen) = world_and_ground();
    world.hour = 1;
    world.weather_override = Some(SkyState::Fog);
    let mut bubble = at_the_height(&mut world, &gen);
    let near = down_the_road(&bubble, &gen)[0];
    put_beside(&mut bubble, "mahni", 2, near);
    world.camped = true;
    let player = world.player_id().unwrap();
    let fights = |world: &World| {
        let (mut world, mut bubble) = (world.clone(), bubble.clone());
        let events = bubble.pass_time(&mut world, &gen, 40 * ROAM_TICK).unwrap();
        fights_begun(&events)
    };
    assert_eq!(fights(&world), 1, "nobody watches");
    let watcher = Some(player);
    world.apply(Command::SetWatch { watcher }).unwrap();
    assert_eq!(fights(&world), 0, "the player watches");
    let watcher = None;
    world.apply(Command::SetWatch { watcher }).unwrap();
    assert_eq!(fights(&world), 1, "and stops");
}

/// Casimir, 31 Dec 2026: "I want to be able to walk up to them", and mobs
/// "should stop running once they get a certain distance away". Bison let the
/// party come next to them and stay; deer run from it, and not for ever.
#[test]
fn bison_let_the_party_come_and_deer_run_only_so_far() {
    let (mut world, gen) = world_and_ground();
    on_the_road(&mut world, 60);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    // Keep the whole group within LOOKS_UP regardless of the road's heading.
    let from = bubble.party;
    put_beside(&mut bubble, "bison", 3, from);
    let before = bubble.mobs.clone();
    assert!(bubble.advance_mobs(&world, 40 * ROAM_TICK).is_none());
    assert!(bubble.mobs.iter().all(|m| m.state == MobState::Alert));
    assert!(bubble
        .mobs
        .iter()
        .zip(&before)
        .all(|(a, b)| a.cell == b.cell));

    put_beside(&mut bubble, "deer", 3, from);
    let ran = (0..8).any(|_| {
        bubble.advance_mobs(&world, ROAM_TICK);
        bubble.mobs.iter().any(|m| m.state == MobState::Flee)
    });
    assert!(ran);
    for _ in 0..60 {
        bubble.advance_mobs(&world, 10 * ROAM_TICK);
    }
    assert!(bubble.mobs.iter().all(|m| m.state != MobState::Flee));
    let far = |m: &MobInstance| apart(m.cell, from);
    assert!(bubble.mobs.iter().all(|m| far(m) > 8 * 8), "they got away");
}

/// Wolves do not run from a camp: they keep off and watch it.
#[test]
fn wolves_wait_round_a_camp() {
    let (mut world, gen) = world_and_ground();
    on_the_road(&mut world, 60);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let near = down_the_road(&bubble, &gen)[1];
    put_beside(&mut bubble, "wolf", 3, near);
    world.camped = true;
    assert!(bubble.advance_mobs(&world, 200 * ROAM_TICK).is_none());
    assert!(!bubble.mobs.is_empty());
    let waits = |m: &MobInstance| matches!(m.state, MobState::Alert | MobState::Flee);
    assert!(bubble.mobs.iter().all(waits), "{:?}", bubble.mobs);
}
