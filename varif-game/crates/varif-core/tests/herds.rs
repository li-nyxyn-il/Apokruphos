//! The great herds (`varif_core::herds`): big, where they belong, always in
//! the same place at the same moment, and there to be hunted from.

mod common;
use common::FIRST_LEG;
use std::collections::BTreeMap;
use varif_core::chunk::fnv1a;
use varif_core::herds::{HERD_SQUARE, LEG_MINUTES};
use varif_core::{
    herds_near, load_world, mob, parse_world_file, Bubble, BubbleError, Distance, Herd, Journey,
    OffRoad, World, WorldCell, WorldGen, WorldMaps,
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
    let file = parse_world_file(FIRST_LEG).unwrap();
    let gen = WorldGen::new(world.game_seed(), &file, maps);
    (world, gen)
}

/// The town of `place`, and the herds within 5 km of it.
fn round(gen: &WorldGen, minute: u64, place: &str) -> (WorldCell, Vec<Herd>) {
    let stamp = gen.stamps.stamps.iter().find(|s| s.place == place).unwrap();
    let at = stamp.origin;
    (at, herds_near(gen, minute, at, 5 * HERD_SQUARE))
}

fn is_wild(herd: &Herd) -> bool {
    mob(&herd.mob).unwrap().huntable()
}

/// Wild herds keep clear of the towns, livestock grazes just outside them,
/// and a herd has about as many animals as it says. The pinned number holds
/// natively and on wasm32.
#[test]
fn herds_graze_the_open_land_and_livestock_by_the_towns() {
    let (_, gen) = world_and_ground();
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut seen = String::new();
    for stamp in &gen.stamps.stamps {
        let herds = herds_near(&gen, 5_000, stamp.origin, 5 * HERD_SQUARE);
        assert_eq!(
            herds,
            herds_near(&gen, 5_000, stamp.origin, 5 * HERD_SQUARE)
        );
        for herd in &herds {
            let animals = herd.animals();
            let share = animals.len() * 100 / usize::from(herd.size);
            // Small herds after the 31 Dec tuning can stand a little under
            // half their number; the lattice keeps about half its places.
            assert!((30..=170).contains(&share), "{} of {herd:?}", animals.len());
            *kinds.entry(herd.mob.to_string()).or_default() += animals.len();
            let nearest = (animals.iter())
                .flat_map(|&at| gen.stamps.stamps.iter().map(move |s| (s, at)))
                .map(|(s, at)| s.distance(herd.cell_of(at)))
                .min();
            assert!(nearest > Some(0), "{herd:?} is in a town");
        }
        seen += &format!("{herds:?}");
    }
    // V2 paints Sthepenhall in Yhlmahn, which has no wild herds, and the
    // 31 Dec tables hold fewer bison, so the slice towns see hundreds.
    assert!(kinds["bison"] > 200, "{kinds:?}");
    assert!(kinds["sheep"] > 20, "{kinds:?}");
    assert_eq!(fnv1a(seen.as_bytes()), 1_056_546_639_331_569_570);
}

/// A herd is one herd whoever looks for it, and grazes on without a jump from
/// one place to the next.
#[test]
fn a_herd_moves_slowly_and_is_the_same_from_anywhere() {
    let (_, gen) = world_and_ground();
    let (at, herds) = round(&gen, 0, "yhlgrym");
    let herd = herds
        .iter()
        .find(|h| is_wild(h))
        .expect("a wild herd")
        .clone();
    let find = |minute, from: WorldCell| {
        let near = herds_near(&gen, minute, from, 5 * HERD_SQUARE);
        near.into_iter().find(|h| h.key == herd.key).unwrap()
    };
    let mut last = herd.clone();
    for minute in 1..=3 * LEG_MINUTES {
        let now = find(minute, at);
        let moved = (now.middle.0 - last.middle.0, now.middle.1 - last.middle.1);
        // Under a cell a minute: about a slow walk at the most.
        assert!(moved.0.abs() <= 8 && moved.1.abs() <= 8, "{moved:?}");
        last = now;
    }
    assert_ne!(last.middle, herd.middle);
    assert_eq!(find(3 * LEG_MINUTES, herd.cell_of((0, 0))), last);
}

/// The party hunts from a herd it stands by, as many as come to a fight, and
/// not from one it cannot see.
#[test]
fn the_party_hunts_from_a_great_herd_in_sight() {
    let (mut world, gen) = world_and_ground();
    let (_, herds) = round(&gen, world.absolute_minute(), "yhlgrym");
    let herd = herds.iter().find(|h| is_wild(h)).unwrap();
    let edge = herd.cell_of(herd.animals()[0]);
    let [from, to] = ["yhlgrym", "atzhaim"].map(|key| world.find_place(key).unwrap());
    let left = Journey {
        from,
        to,
        length: world.road_between(from, to).unwrap().length,
        walked: Distance::from_walk_minutes(60),
        encounter_chance: 0,
        last_encounter_roll: None,
    };
    let mut stand = |at: WorldCell| {
        world.off_road = Some(OffRoad {
            cell: at,
            stepped_off: Some(at),
            left,
            carry: 0,
            last_encounter_roll: None,
        });
        Bubble::drop_in(&world, &gen).unwrap()
    };
    let mut far = stand(edge.offset(0, -60));
    let mut near = stand(edge.offset(0, -10));
    assert_eq!(
        far.hunt_herd(&mut world, &gen),
        Err(BubbleError::OutOfSight)
    );
    near.hunt_herd(&mut world, &gen).unwrap();
    let fight = world.fight.as_ref().unwrap();
    assert!(fight.mobs.values().all(|id| *id == herd.mob));
    let most = usize::from(mob(&herd.mob).unwrap().group.1);
    assert_eq!(fight.mobs.len(), most);
}

/// The land is not even: the valley of Yhlgrym has its bison in every season
/// (Casimir, 30 Dec 2026), and other country as large has none at all.
#[test]
fn the_valley_keeps_its_bison_and_the_land_is_uneven() {
    let (_, gen) = world_and_ground();
    let bison = |at: WorldCell, day: u64| {
        let near = herds_near(&gen, day * 24 * 60, at, 5 * HERD_SQUARE);
        near.iter().filter(|h| h.mob.as_str() == "bison").count()
    };
    let valley = gen.stamps.stamps.iter().find(|s| s.place == "yhlgrym");
    let valley = valley.unwrap().origin;
    for day in [0, 50, 150, 250, 350] {
        assert!(bison(valley, day) >= 2, "day {day}");
    }
    let country = (0..24).map(|n| bison(valley.offset(16_000 + n * 3_000, -40_000), 50));
    let country: Vec<usize> = country.collect();
    assert!(country.iter().any(|&n| n == 0) && country.iter().any(|&n| n > 3));
}
