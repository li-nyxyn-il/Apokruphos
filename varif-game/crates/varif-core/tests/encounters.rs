//! Encounter tables by biome (Fauna Mob0 and Mob1, started for the slice
//! on 16 Dec 2026): the tables read and check, a road's biomes come from
//! the map along its line, and a road encounter meets a species from the
//! table of the biome the party is walking through.

mod common;
use common::FIRST_LEG;
use varif_core::encounter::{encounter_tables, road_biome_profiles, FieldBiomes, PROFILE_STEPS};
use varif_core::{
    load_world, parse_world_file, BiomeTable, Command, Date, Distance, Event, GameMinutes, Journey,
    WorldGen, WorldMaps,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");

fn gen(seed: u64) -> WorldGen {
    let maps = WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        TABLE,
    )
    .unwrap();
    WorldGen::new(seed, &parse_world_file(FIRST_LEG).unwrap(), maps)
}

#[test]
fn every_table_reads_names_a_biome_and_meetable_species() {
    let biomes = BiomeTable::from_text(TABLE).unwrap();
    let tables = encounter_tables();
    // Every biome but Yhlmahn (wraiths only) and Kamlor (nothing in canon).
    assert_eq!(tables.len(), 10);
    assert!(!tables.contains_key("yhlmahn") && !tables.contains_key("kamlor"));
    for table in tables.values() {
        assert!(biomes.find(&table.biome).is_some(), "{}", table.biome);
        // Every hour of the day has something about.
        for hour in 0..24 {
            assert!(table.pick(hour, 0).is_some(), "{} at {hour}", table.biome);
        }
    }
    // The hours wrap: wolves are about at night on the Yhl'vyn path only.
    let gorge = &tables["yhlvyn_gorge"];
    let wolf = gorge
        .entries
        .iter()
        .find(|e| e.mob.as_str() == "wolf")
        .unwrap();
    assert!(wolf.about_at(23) && wolf.about_at(2) && !wolf.about_at(12));
}

#[test]
fn a_road_encounter_meets_the_species_of_the_biome_walked_through() {
    let mut world = load_world(FIRST_LEG).unwrap();
    let gen = gen(world.game_seed());
    world.set_road_biomes(road_biome_profiles(&gen));
    let (yhlgrym, atzhaim) = (
        world.find_place("yhlgrym").unwrap(),
        world.find_place("atzhaim").unwrap(),
    );
    let road = *world.road_between(yhlgrym, atzhaim).unwrap();

    // The temporary biome map paints by elevation: the road leaves Yhlgrym
    // in Upper Shentz. The party reads the same profile from either end.
    let profile = &world.road_biomes[&("yhlgrym".to_string(), "atzhaim".to_string())];
    assert_eq!(profile.len(), PROFILE_STEPS);
    let at = |world: &mut varif_core::World, from, to, share: u32| {
        world.party_at = from;
        world.journey = Some(Journey {
            from,
            to,
            length: road.length,
            walked: Distance::from_walk_minutes(road.length.walk_minutes() * share / 100),
            encounter_chance: 100,
            last_encounter_roll: None,
        });
        world.journey_biome(from, to).map(str::to_string)
    };
    assert_eq!(
        at(&mut world, yhlgrym, atzhaim, 1).as_deref(),
        Some("upper_shentz")
    );
    let atzhaim_end = at(&mut world, yhlgrym, atzhaim, 99);
    assert!(
        matches!(
            atzhaim_end.as_deref(),
            Some("shentzlia" | "upper_shentz" | "vin_vonelhyl")
        ),
        "{atzhaim_end:?}"
    );
    assert_eq!(at(&mut world, atzhaim, yhlgrym, 1), atzhaim_end);

    // On many days and at many points, a sure encounter meets a species of
    // the table there; the slice's new species turn up.
    let mut seen = std::collections::BTreeSet::new();
    for day in 1..=40 {
        let mut trial = world.clone();
        trial.date = Date::new(192, 1 + day % 8, 1 + day).unwrap();
        trial.hour = day * 5 % 24;
        let share = day * 97 % 100;
        let biome = at(&mut trial, yhlgrym, atzhaim, share).unwrap();
        let table = &encounter_tables()[&biome];
        let events = trial
            .apply(Command::Travel {
                to: atzhaim,
                time: GameMinutes::from_hours(1),
            })
            .unwrap();
        for event in events {
            if let Event::MobsMet { mob, .. } = event {
                assert!(
                    table.entries.iter().any(|e| e.mob == mob),
                    "{mob} in {biome}"
                );
                seen.insert(mob.as_str().to_string());
            }
        }
    }
    assert!(
        ["pronghorn", "wild_ox", "coyote", "fox", "mirasyn"]
            .iter()
            .any(|m| seen.contains(*m)),
        "{seen:?}"
    );
}

/// Off the road, what is met comes from the table of the biome under the
/// party, at that table's wild chance; with no biome map it is by road
/// weight at the old chance.
#[test]
fn off_the_road_an_encounter_meets_the_species_of_the_biome_underfoot() {
    let mut world = load_world(FIRST_LEG).unwrap();
    let gen = gen(world.game_seed());
    let (yhlgrym, atzhaim) = (
        world.find_place("yhlgrym").unwrap(),
        world.find_place("atzhaim").unwrap(),
    );
    let road = *world.road_between(yhlgrym, atzhaim).unwrap();
    world.party_at = yhlgrym;
    world.journey = Some(Journey {
        from: yhlgrym,
        to: atzhaim,
        length: road.length,
        walked: Distance::from_walk_minutes(road.length.walk_minutes() * 9 / 10),
        encounter_chance: 100,
        last_encounter_roll: None,
    });
    let bubble = varif_core::Bubble::drop_in(&world, &gen).unwrap();
    let cell = bubble.party.offset(3, 0);
    world
        .apply(Command::StepOffRoad {
            cell,
            quarters: 1,
            terrain: varif_core::Terrain::Open,
        })
        .unwrap();
    assert_eq!(world.off_road_biome(), None, "no biome map set yet");
    assert_eq!(
        world.off_road_chance(),
        varif_core::OFF_ROAD_ENCOUNTER_CHANCE
    );

    world.set_field_biomes(FieldBiomes::of(&gen.maps));
    let biome = world.off_road_biome().unwrap().to_string();
    let table = &encounter_tables()[&biome];
    assert_eq!(Some(world.off_road_chance()), table.wild_chance);

    let mut met = 0;
    for day in 1..=60 {
        let mut trial = world.clone();
        trial.date = Date::new(192, 1 + day % 8, 1 + day % 28).unwrap();
        trial.hour = day * 5 % 24;
        let events = trial
            .apply(Command::StepOffRoad {
                cell,
                quarters: 60 * varif_core::QUARTERS_PER_MINUTE,
                terrain: varif_core::Terrain::Open,
            })
            .unwrap_or_default();
        for event in events {
            if let Event::MobsMet { mob, .. } = event {
                assert!(
                    table.entries.iter().any(|e| e.mob == mob),
                    "{mob} in {biome}"
                );
                met += 1;
            }
        }
    }
    assert!(met > 0, "sixty days off the road meet something");
}
