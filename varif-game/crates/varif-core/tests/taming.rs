//! Taming a wild animal and riding it (`varif_core::taming`), and mounts that
//! are not horses.

mod common;
use common::FIRST_LEG;
use varif_core::roam::MobUid;
use varif_core::taming::{Wild, WildId};
use varif_core::{
    herds_near, load_world, mob, parse_world_file, Bubble, BubbleError, Command, CommandError,
    Distance, Event, Item, ItemType, Journey, MobId, MobInstance, MobState, OffRoad, Skill,
    TravelMode, World, WorldCell, WorldGen, WorldMaps, HERD_SQUARE,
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

/// The player alone in the wild at `at`, `rank` good with animals and with
/// `food` rations.
fn alone_at(world: &mut World, at: WorldCell, rank: u32, food: u32) {
    let [from, to] = ["yhlgrym", "atzhaim"].map(|key| world.find_place(key).unwrap());
    world.off_road = Some(OffRoad {
        cell: at,
        stepped_off: Some(at),
        left: Journey {
            from,
            to,
            length: world.road_between(from, to).unwrap().length,
            walked: Distance::from_walk_minutes(60),
            encounter_chance: 0,
            last_encounter_roll: None,
        },
        carry: 0,
        last_encounter_roll: None,
    });
    for person in &mut world.people {
        person.in_party = person.is_player();
    }
    let id = world.player_id().unwrap();
    let sheet = world.people[id.index()].sheet.as_mut().unwrap();
    sheet.skills.insert(Skill::AnimalHandling, rank);
    sheet.inventory.clear();
    sheet.carry(Item::supply(ItemType::Food, food));
}

/// Where a herd of bison grazes, and one of its animals.
fn by_the_bison(world: &World, gen: &WorldGen) -> (WorldCell, Wild) {
    let mut stamps = gen.stamps.stamps.iter();
    let town = stamps.find(|s| s.place == "yhlgrym").unwrap().origin;
    let herd = herds_near(gen, world.absolute_minute(), town, 6 * HERD_SQUARE)
        .into_iter()
        .find(|herd| herd.mob.as_str() == "bison")
        .expect("bison in the valley");
    let at = herd.cell_of(herd.animals()[0]);
    let animal = Wild::OfHerd {
        herd: herd.key,
        animal: 0,
    };
    (at.offset(1, 0), animal)
}

fn food(world: &World) -> u32 {
    let sheet = world.player().unwrap().sheet.as_ref().unwrap();
    let food = sheet.inventory.iter();
    let food = food.filter(|item| item.item_type == ItemType::Food);
    food.map(|item| item.count).sum()
}

/// A bison of the valley eats from the hand three times and then follows, and
/// is no more in the herd; the player rides it, as they would a horse.
#[test]
fn a_bison_is_tamed_by_hand_and_ridden() {
    let (mut world, gen) = world_and_ground();
    let (at, wild) = by_the_bison(&world, &gen);
    alone_at(&mut world, at, 2, 9);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    for left in [2, 1] {
        let events = bubble.tame(&mut world, &gen, wild).unwrap();
        let mob = MobId::new("bison");
        assert_eq!(events, [Event::AteFromHand { mob, left }]);
    }
    let events = bubble.tame(&mut world, &gen, wild).unwrap();
    let Some(Event::Tamed { name, .. }) = events.first() else {
        panic!("{events:?}");
    };
    assert_eq!(food(&world), 6, "a ration a meal");
    assert!(world.has_tamed(wild.id()));
    assert_eq!(world.party_mounts().count(), 1);
    let again = bubble.tame(&mut world, &gen, wild);
    assert!(matches!(again, Err(BubbleError::Refused(_))));

    let name = name.clone();
    world.apply(Command::Ride { name }).unwrap();
    assert_eq!(world.travel_mode, TravelMode::Horse);
    let player = world.player_id().unwrap();
    assert_eq!(world.mount_of(player).unwrap().mob.as_str(), "bison");
}

/// It asks for skill, for food, and for an animal of a kind that can be tamed;
/// more skill saves meals.
#[test]
fn taming_asks_for_skill_and_food() {
    let (mut world, gen) = world_and_ground();
    let (at, wild) = by_the_bison(&world, &gen);
    let bison = MobId::new("bison");
    alone_at(&mut world, at, 1, 5);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let shies = CommandError::ShiesFromYou {
        mob: bison.clone(),
        rank: 2,
    };
    let refused = bubble.tame(&mut world, &gen, wild);
    assert_eq!(refused, Err(BubbleError::Refused(shies)));
    assert_eq!(food(&world), 5, "it took nothing");

    alone_at(&mut world, at, 2, 0);
    let refused = bubble.tame(&mut world, &gen, wild);
    let nothing = CommandError::NothingToFeed(bison.clone());
    assert_eq!(refused, Err(BubbleError::Refused(nothing)));

    alone_at(&mut world, at, 4, 5);
    assert_eq!(world.meals_to_tame(&bison, wild.id()), Some(1));
    let wolf = Command::Tame {
        mob: MobId::new("wolf"),
        who: WildId(7),
    };
    let never = CommandError::NeverTame(MobId::new("wolf"));
    assert_eq!(world.apply(wolf), Err(never));
}

/// One of the bubble's own is tamed the same way, only from near by, and
/// leaves it.
#[test]
fn a_roaming_animal_is_tamed_from_near_by() {
    let (mut world, gen) = world_and_ground();
    let (at, _) = by_the_bison(&world, &gen);
    alone_at(&mut world, at, 4, 5);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let one = |uid: u64, away: i32| MobInstance {
        uid: MobUid(uid),
        def: MobId::new("bison"),
        cell: bubble.party.offset(away, 0),
        home: bubble.centre,
        state: MobState::Idle,
    };
    bubble.mobs = vec![one(1, 2), one(2, 9)];
    let far = bubble.tame(&mut world, &gen, Wild::Roaming(MobUid(2)));
    assert_eq!(far, Err(BubbleError::OutOfReach));
    let near = Wild::Roaming(MobUid(1));
    bubble.tame(&mut world, &gen, near).unwrap();
    assert_eq!(bubble.mobs.len(), 1);
    assert!(mob(&MobId::new("bison")).unwrap().ridden);
}

/// Riding covers the same open ground as walking, a cell at a time, in less
/// time.
#[test]
fn a_rider_goes_by_hand_and_faster() {
    let (mut world, gen) = world_and_ground();
    let (at, _) = by_the_bison(&world, &gen);
    alone_at(&mut world, at, 2, 9);
    let spent = |mut world: World| {
        let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
        let start = world.absolute_minute();
        let here = bubble.party;
        let next = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .map(|(x, y)| here.offset(x, y))
            .into_iter()
            .find(|&to| bubble.clone().step(&mut world.clone(), &gen, to).is_ok())
            .expect("a way to go");
        for n in 0..400 {
            bubble.mobs.clear();
            let to = if n % 2 == 0 { next } else { here };
            bubble.step(&mut world, &gen, to).unwrap();
        }
        world.absolute_minute() - start
    };
    let on_foot = spent(world.clone());
    get_up_on_a_bison(&mut world);
    let riding = spent(world);
    assert!(
        riding > 0 && riding * 4 <= on_foot * 3,
        "{riding} {on_foot}"
    );
}

/// Puts the player on a bison of their own.
fn get_up_on_a_bison(world: &mut World) {
    let who = WildId(1);
    while !world.has_tamed(who) {
        let mob = MobId::new("bison");
        world.apply(Command::Tame { mob, who }).unwrap();
    }
    let name = world.party_mounts().next().unwrap().name.clone();
    world.apply(Command::Ride { name }).unwrap();
}
