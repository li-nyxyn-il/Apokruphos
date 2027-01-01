use super::*;
use std::collections::BTreeMap;

/// The party is where no creature minds it.
const UNSEEN: Senses = Senses {
    daylight: true,
    camped: false,
    warded: false,
    sheltered: true,
};

/// Rough ground: strips of water, cliff's edge, blocked cells, road and
/// a two-step rise with no cliff flag, between strips of clear ground.
fn rough(coord: ChunkCoord) -> Chunk {
    let side = CHUNK_SIZE as usize;
    let mut height = vec![5; side * side];
    let mut flags = vec![0; side * side];
    for i in 0..side * side {
        match i % side {
            4 => flags[i] = WATER,
            10 => flags[i] = CLIFF,
            16 => flags[i] = BLOCKED,
            22 => flags[i] = ROAD,
            28.. => height[i] = 7,
            _ => {}
        }
    }
    Chunk::from_layers(coord, height, flags)
}

/// Over many seeds, creatures appear and an hour later still stand only
/// on clear ground, and none has crossed what a person could not.
#[test]
fn creatures_never_stand_on_or_cross_ground_that_stops_them() {
    let table = &encounter_tables()["greenwood"];
    let chunk = rough(ChunkCoord::new(0, 0));
    let walls = [4, 10, 16, 28];
    let strip = |cell: WorldCell| {
        let x = cell.in_chunk().0;
        assert!(![4, 10, 16].contains(&x), "a creature stands on column {x}");
        walls.iter().filter(|&&wall| wall <= x).count()
    };
    let mut moved = 0;
    for seed in 0..400 {
        let mobs = spawn_chunk(seed, 1, &chunk, table, 12);
        if mobs.is_empty() {
            continue;
        }
        assert!(mobs.iter().all(|m| m.cell.in_chunk().0 != 22), "on a road");
        let mut bubble = Bubble {
            minute: 0,
            seed,
            centre: chunk.coord,
            party: WorldCell::new(-100, -100),
            road: None,
            chunks: BTreeMap::from([(chunk.coord, chunk.clone())]),
            people: Vec::new(),
            mobs: mobs.clone(),
            mob_quarters: 0,
        };
        for _ in 0..60 {
            bubble.roam(240, UNSEEN);
            for (now, then) in bubble.mobs.iter().zip(&mobs) {
                assert_eq!(strip(now.cell), strip(then.cell), "{now:?}");
                moved += usize::from(now.cell != then.cell);
            }
        }
    }
    assert!(moved > 100);
}

/// A creature far from home walks back.
#[test]
fn a_strayed_creature_goes_home() {
    let flat = |x| {
        let coord = ChunkCoord::new(x, 0);
        let cells = (CHUNK_SIZE * CHUNK_SIZE) as usize;
        (
            coord,
            Chunk::from_layers(coord, vec![0; cells], vec![0; cells]),
        )
    };
    let home = ChunkCoord::new(0, 0);
    let mut bubble = Bubble {
        minute: 0,
        seed: 1,
        centre: home,
        party: WorldCell::new(-100, -100),
        road: None,
        chunks: (0..3).map(flat).collect(),
        people: Vec::new(),
        mobs: vec![MobInstance {
            uid: MobUid(1),
            def: MobId::new("deer"),
            cell: WorldCell::new(80, 16),
            home,
            state: MobState::Idle,
        }],
        mob_quarters: 0,
    };
    bubble.roam(ROAM_TICK, UNSEEN);
    assert_eq!(bubble.mobs[0].state, MobState::Return);
    // It walks home at a deer's walk, not a person's.
    bubble.roam(75 * ROAM_TICK, UNSEEN);
    assert!(away(bubble.mobs[0].cell, home.cell(16, 16)) <= HOME_NEAR);
    assert_ne!(bubble.mobs[0].state, MobState::Return);
}

const DAY: Senses = Senses {
    daylight: true,
    camped: false,
    warded: false,
    sheltered: false,
};

/// Flat open ground, 3 by 3 chunks, the party in the middle of the
/// middle one, and `count` of a species `off` cells east of it, whose
/// home is the chunk `home`.
fn meeting(def: &str, count: i32, off: i32, home: ChunkCoord) -> Bubble {
    let cells = (CHUNK_SIZE * CHUNK_SIZE) as usize;
    let chunks = (0..9).map(|i| {
        let coord = ChunkCoord::new(i % 3, i / 3);
        (
            coord,
            Chunk::from_layers(coord, vec![0; cells], vec![0; cells]),
        )
    });
    let party = WorldCell::new(48, 48);
    Bubble {
        minute: 0,
        seed: 1,
        centre: party.chunk(),
        party,
        road: None,
        chunks: chunks.collect(),
        people: Vec::new(),
        mobs: (0..count)
            .map(|i| MobInstance {
                uid: MobUid(i as u64),
                def: MobId::new(def),
                cell: party.offset(off, i),
                home,
                state: MobState::Idle,
            })
            .collect(),
        mob_quarters: 0,
    }
}

const EAST: ChunkCoord = ChunkCoord::new(2, 1);

fn gap(bubble: &Bubble) -> i64 {
    squared(bubble.mobs[0].cell, bubble.party)
}

#[test]
fn shy_grazers_watch_the_party_then_run_from_it() {
    for def in ["deer", "elk"] {
        let mut bubble = meeting(def, 2, 27, EAST);
        assert_eq!(bubble.roam(ROAM_TICK, DAY), None);
        assert_eq!(bubble.mobs[0].state, MobState::Alert, "{def}");
        assert_eq!(gap(&bubble), 27 * 27, "it watches from where it is");

        let mut bubble = meeting(def, 2, 8, EAST);
        assert_eq!(bubble.roam(ROAM_TICK, DAY), None);
        assert_eq!(bubble.mobs[0].state, MobState::Flee, "{def}");
        assert_eq!(bubble.roam(30 * ROAM_TICK, DAY), None);
        // It has stopped to look back, and is not gone for good.
        let stops = i64::from(NOTICE_DAY * 2 / 3).pow(2);
        assert!((stops..stops * 2).contains(&gap(&bubble)), "{def}");
        assert_eq!(bubble.mobs[0].state, MobState::Alert, "{def}");

        // In the dark it has not noticed a party this far off.
        let mut bubble = meeting(def, 2, 18, EAST);
        let night = Senses {
            daylight: false,
            ..DAY
        };
        bubble.roam(ROAM_TICK, night);
        assert_eq!(bubble.mobs[0].state, MobState::Idle, "{def}");
    }
}

/// Casimir, 31 Dec 2026: "They are a herd animal, they should be fine with
/// people walking up to them."
#[test]
fn herd_animals_let_the_party_walk_up() {
    let mut bubble = meeting("bison", 2, 12, EAST);
    bubble.roam(ROAM_TICK, DAY);
    assert_eq!(bubble.mobs[0].state, MobState::Idle, "it pays no mind");
    let mut bubble = meeting("bison", 2, 1, EAST);
    assert_eq!(bubble.roam(60 * ROAM_TICK, DAY), None);
    assert_eq!(bubble.mobs[0].state, MobState::Alert);
    assert_eq!(gap(&bubble), 1, "it looks up and stays");
}

#[test]
fn hunters_stalk_then_attack_together_but_keep_from_a_camp() {
    let mut bubble = meeting("wolf", 3, 25, EAST);
    assert_eq!(bubble.roam(ROAM_TICK, DAY), None);
    assert_eq!(bubble.mobs[0].state, MobState::Stalk);
    let contact = bubble.roam(60 * ROAM_TICK, DAY).expect("they come");
    assert_eq!((contact.mob.as_str(), contact.count), ("wolf", 3));
    assert_eq!(contact.home, EAST);

    let mut bubble = meeting("wolf", 3, 12, EAST);
    let camp = Senses {
        camped: true,
        ..DAY
    };
    assert_eq!(bubble.roam(60 * ROAM_TICK, camp), None);
    assert!(gap(&bubble) > 12 * 12);

    // Nor do they come into a town.
    let mut bubble = meeting("wolf", 3, 12, EAST);
    assert_eq!(bubble.roam(60 * ROAM_TICK, UNSEEN), None);
}

#[test]
fn a_territorial_beast_attacks_only_near_its_home() {
    let mut bubble = meeting("lion", 1, 12, ChunkCoord::new(1, 1));
    assert!(bubble.roam(60 * ROAM_TICK, DAY).is_some());

    let mut bubble = meeting("lion", 1, 12, EAST);
    assert_eq!(bubble.roam(60 * ROAM_TICK, DAY), None);
    assert_eq!(bubble.mobs[0].state, MobState::Alert);
    assert_eq!(gap(&bubble), 12 * 12);
}

#[test]
fn a_cliff_stops_an_attacker() {
    let mut bubble = meeting("wolf", 1, 5, EAST);
    // Every cell from column 50 on is a cliff's height above the party.
    for chunk in bubble.chunks.values_mut() {
        let coord = chunk.coord;
        let side = CHUNK_SIZE as usize;
        let height = (0..side * side)
            .map(|i| {
                let x = coord.x * CHUNK_SIZE + (i % side) as i32;
                if x >= 50 {
                    9
                } else {
                    0
                }
            })
            .collect();
        *chunk = Chunk::from_layers(coord, height, vec![0; side * side]);
    }
    assert_eq!(bubble.roam(60 * ROAM_TICK, DAY), None);
    assert_eq!(bubble.mobs[0].state, MobState::Alert);
}

/// A wraith comes down a slope at half a person's pace and stops
/// [`DESCENT`] cells from where it came; no camp keeps it off.
#[test]
fn wraiths_drift_downhill_a_limited_way_and_do_not_mind_a_camp() {
    let mut bubble = meeting("mahni", 1, 40, ChunkCoord::new(2, 1));
    // Falling to the west, a step every two cells.
    for chunk in bubble.chunks.values_mut() {
        let (coord, side) = (chunk.coord, CHUNK_SIZE as usize);
        let height = (0..side * side)
            .map(|i| ((coord.x * CHUNK_SIZE + (i % side) as i32) / 2) as i16)
            .collect();
        *chunk = Chunk::from_layers(coord, height, vec![0; side * side]);
    }
    let start = bubble.mobs[0].cell;
    let height = |bubble: &Bubble| bubble.cell(bubble.mobs[0].cell).unwrap().0;
    let mut last = height(&bubble);
    for _ in 0..4000 {
        bubble.roam(ROAM_TICK, UNSEEN);
        assert!(height(&bubble) <= last, "it climbs");
        last = height(&bubble);
        assert!(away(bubble.mobs[0].cell, middle_of(EAST)) <= DESCENT);
    }
    assert!(bubble.mobs[0].cell.x < start.x - 40);

    let camp = Senses {
        camped: true,
        daylight: false,
        warded: false,
        sheltered: false,
    };
    let mut bubble = meeting("mahni", 2, 12, EAST);
    assert_eq!(bubble.roam(12 * ROAM_TICK, camp), None, "it is slow");
    assert_eq!(squared(bubble.mobs[0].cell, bubble.party), 36);
    let contact = bubble.roam(60 * ROAM_TICK, camp).expect("it comes");
    assert_eq!((contact.mob.as_str(), contact.count), ("mahni", 2));

    let warded = Senses {
        warded: true,
        ..camp
    };
    let mut bubble = meeting("mahni", 2, 12, EAST);
    assert_eq!(bubble.roam(200 * ROAM_TICK, warded), None, "it stays out");
}

/// The player notices a stalking creature at 12 cells, and further off with
/// Baldyro's gift. One that only watches is not remarked on.
#[test]
fn baldyro_lets_a_stalker_be_noticed_sooner() {
    let mut world = crate::load_world(crate::world_text!(
        include_str!("../../../../data/world/start.ron"),
        include_str!("../../../../data/world/regions.ron"),
        include_str!("../../../../data/world/places.ron"),
        include_str!("../../../../data/world/roads.ron"),
        include_str!("../../../../data/world/cast.ron"),
        include_str!("../../../../data/world/dialogue.ron"),
        include_str!("../../tests/fixtures/small_towns.ron"),
        include_str!("../../../../data/world/water.ron"),
    ))
    .unwrap();
    let seen_at = |world: &World, state: MobState| {
        let far = (0..=NOTICE_DAY).rev().find(|&off| {
            let mut bubble = meeting("wolf", 1, off, EAST);
            bubble.mobs[0].state = state;
            bubble.stalker(world).is_some()
        });
        far.unwrap_or(-1)
    };
    let sights = [-1, 0, 1, 2, 3].map(|standing| {
        world.favor.pin(Beyond::Baldyro, standing);
        assert_eq!(seen_at(&world, MobState::Alert), -1);
        seen_at(&world, MobState::Stalk)
    });
    let plain = STALKER_NOTICED;
    assert_eq!(sights, [plain, plain, plain + 5, plain + 10, plain + 10]);
}
