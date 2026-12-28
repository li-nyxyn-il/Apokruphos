//! Gathering supplies for the camp in the wild (`varif_core::gather`): wood
//! and food from what stands on the ground, meat from what was hunted, water
//! from a spring or the rain.

mod common;
use common::FIRST_LEG;
use std::collections::BTreeMap;
use varif_core::combat::{Fate, Standing};
use varif_core::mob::Carcass;
use varif_core::weather::SkyState;
use varif_core::{
    gather_book, load_world, parse_world_file, Bubble, BubbleError, Command, CommandError,
    Distance, Event, Find, GatherBook, ItemType, Journey, MobId, ScatterTable, Supply, World,
    WorldCell, WorldGen, WorldMaps, MINUTES_PER_DAY,
};

const CELL: WorldCell = WorldCell { x: 10, y: 20 };

/// The party on the road from Yhlgrym to Atzhaim, on a day of the year.
fn on_the_road(day_of_year: u32) -> World {
    let mut world = load_world(FIRST_LEG).unwrap();
    let at = |world: &World, key| world.find_place(key).unwrap();
    let (from, to) = (at(&world, "yhlgrym"), at(&world, "atzhaim"));
    let road = *world.road_between(from, to).unwrap();
    world.party_at = from;
    world.party_site = None;
    world.party_pos = None;
    world.date.day_of_year = day_of_year;
    world.journey = Some(Journey {
        from,
        to,
        length: road.length,
        walked: Distance::from_walk_minutes(40),
        encounter_chance: 0,
        last_encounter_roll: None,
    });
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
    let text = include_str!("../../../data/world/maps/scatter.ron");
    let props = ScatterTable::from_text(text, &maps.table).unwrap();
    let file = parse_world_file(FIRST_LEG).unwrap();
    WorldGen::new(world.game_seed(), &file, maps).with_scatter(props)
}

fn held(world: &World, kind: ItemType) -> u32 {
    let sheets = world.people.iter().filter(|p| p.in_party);
    sheets
        .filter_map(|p| p.sheet.as_ref())
        .map(|sheet| sheet.holding(kind))
        .sum()
}

/// Empties the party's packs of supplies.
fn use_up(world: &mut World) {
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.inventory.clear();
    }
}

fn gather(prop: &str, supply: Supply) -> Command {
    Command::Gather {
        cell: CELL,
        prop: prop.to_string(),
        supply,
    }
}

#[test]
fn a_broken_file_is_refused() {
    let good = include_str!("../../../data/gather.ron");
    let rows = [
        ("prop: \"small_bush\"", "prop: \"bleja\"", "twice"),
        ("count: 4", "count: 0", "above 0"),
        ("supply: Wood", "supply: Water", "under water"),
        ("days: 5", "days: 0", "above 0"),
    ];
    for (from, to, why) in rows {
        let error = GatherBook::parse(&good.replacen(from, to, 1)).unwrap_err();
        assert!(error.contains(why), "{why}: {error}");
    }
}

/// A prop gives what its season has, once, takes time over it and gives
/// again when it has grown back.
#[test]
fn a_prop_gives_what_it_has_until_it_is_bare_and_then_grows_back() {
    let source = |prop: &str, supply| {
        let mut sources = gather_book().sources.iter();
        let found = sources.find(|s| s.prop == prop && s.supply == supply);
        found.unwrap()
    };
    let mut world = on_the_road(210);
    use_up(&mut world);
    let berries = source("small_bush", Supply::Food);
    let before = world.absolute_minute();
    let events = world.apply(gather("small_bush", Supply::Food)).unwrap();
    assert_eq!(
        events[0],
        Event::Gathered {
            supply: Supply::Food,
            what: "berries".to_string(),
            count: berries.count,
        }
    );
    assert_eq!(held(&world, ItemType::Food), berries.count);
    let took = world.absolute_minute() - before;
    let hands = u64::from(world.company().going);
    assert_eq!(took, u64::from(berries.minutes).div_ceil(hands));

    let bare = Err(CommandError::NothingToGather);
    assert_eq!(world.apply(gather("small_bush", Supply::Food)), bare);
    // Its branches are still there, and so is the bush next to it.
    assert_eq!(
        world.gives(CELL, "small_bush").unwrap().supply,
        Supply::Wood
    );
    let next = world.gives(CELL.offset(1, 0), "small_bush").unwrap();
    assert_eq!(next.supply, Supply::Wood, "the party has no wood yet");
    world.apply(gather("small_bush", Supply::Wood)).unwrap();
    assert_eq!(held(&world, ItemType::Wood), 1);
    assert_eq!(world.gives(CELL, "small_bush"), None);

    for _ in 0..berries.regrows {
        world.date = world.date.next_day();
    }
    assert_eq!(world.date.day_of_year, 310);
    assert!(world.apply(gather("small_bush", Supply::Food)).is_ok());

    // No berries in winter, and nothing at all on a stone.
    let mut winter = on_the_road(5);
    assert_eq!(winter.apply(gather("small_bush", Supply::Food)), bare);
    assert_eq!(winter.apply(gather("boulder", Supply::Wood)), bare);
}

/// Casimir's story starts in winter, so every season has something to eat.
#[test]
fn some_plant_feeds_the_party_in_every_season() {
    for day in [0, 100, 200, 300] {
        let world = on_the_road(day);
        let food = |s: &&varif_core::gather::Source| s.supply == Supply::Food;
        let fed = gather_book().sources.iter().filter(food).any(|source| {
            source.seasons.is_empty() || source.seasons.contains(&varif_core::Season::of_day(day))
        });
        assert!(fed, "{:?}", world.date);
    }
}

#[test]
fn nothing_is_gathered_in_town_or_past_what_the_party_can_carry() {
    let mut town = load_world(FIRST_LEG).unwrap();
    for command in [
        gather("stump", Supply::Wood),
        Command::FillFlasks,
        Command::CatchRain,
    ] {
        assert_eq!(town.apply(command), Err(CommandError::NotInTheWild));
    }

    let mut world = on_the_road(210);
    use_up(&mut world);
    let room = world.party_load_limit();
    let player = world.player_id().unwrap().index();
    let wood = varif_core::trade_book().good("firewood").unwrap();
    let mut load = wood.item.clone();
    load.count = room - 1;
    world.people[player].sheet.as_mut().unwrap().carry(load);
    world.apply(gather("stump", Supply::Wood)).unwrap();
    assert_eq!(world.party_load(), room, "only what there was room for");
    let full = Err(CommandError::NoRoomInPacks);
    assert_eq!(world.apply(gather("oak", Supply::Wood)), full);
}

/// Flasks are filled for some days and no further; rain gives a day's worth
/// an hour, and only rain does.
#[test]
fn water_comes_from_a_spring_or_the_rain() {
    let mut world = on_the_road(210);
    use_up(&mut world);
    let all = world.empty_flasks();
    assert_eq!(all, gather_book().water.days * world.mouths());

    for dry in [SkyState::Clear, SkyState::Overcast, SkyState::Snow] {
        world.weather_override = Some(dry);
        assert_eq!(world.apply(Command::CatchRain), Err(CommandError::NoRain));
    }
    for (sky, each) in [
        (SkyState::Rain, gather_book().rain.rain),
        (SkyState::Storm, gather_book().rain.storm),
    ] {
        use_up(&mut world);
        world.weather_override = Some(sky);
        let before = world.absolute_minute();
        world.apply(Command::CatchRain).unwrap();
        assert_eq!(held(&world, ItemType::Water), each * world.mouths());
        assert_eq!(world.absolute_minute() - before, 60);
    }

    world.apply(Command::FillFlasks).unwrap();
    assert_eq!(held(&world, ItemType::Water), all);
    for command in [Command::FillFlasks, Command::CatchRain] {
        assert_eq!(world.apply(command), Err(CommandError::FlasksFull));
    }
}

/// A carcass gives its meat, as much as there is room for, and keeps the rest.
#[test]
fn meat_is_cut_from_a_carcass_as_far_as_it_can_be_carried() {
    let mut world = on_the_road(210);
    use_up(&mut world);
    let spoils_at = world.absolute_minute() + u64::from(MINUTES_PER_DAY);
    let carcass = |id, mob: &str| Carcass {
        id,
        mob: MobId::new(mob),
        place: varif_core::PlaceId(0),
        spoils_at,
        cell: Some(CELL),
        taken: 0,
    };
    world.carcasses = vec![carcass(1, "bison"), carcass(2, "wolf")];
    let meat = world.carcass(1).unwrap().meat_left();
    let player = world.player_id().unwrap().index();
    let wood = varif_core::trade_book().good("firewood").unwrap();
    let mut load = wood.item.clone();
    load.count = world.party_load_limit() - 5;
    let sheet = |world: &mut World| world.people[player].sheet.take().unwrap();
    let mut laden = sheet(&mut world);
    laden.carry(load);
    world.people[player].sheet = Some(laden);

    let harvest = |id| Command::Harvest { carcass: id };
    world.apply(harvest(1)).unwrap();
    assert_eq!(held(&world, ItemType::Food), 5);
    assert_eq!(world.apply(harvest(1)), Err(CommandError::NoRoomInPacks));
    use_up(&mut world);
    world.apply(harvest(1)).unwrap();
    let most = world.party_load_limit().min(meat - 5);
    assert_eq!(held(&world, ItemType::Food), most);

    assert_eq!(world.apply(harvest(2)), Err(CommandError::NoMeat), "a wolf");
    assert_eq!(world.apply(harvest(3)), Err(CommandError::NoCarcass));
}

/// On the ground, the party gathers from the props that stand by it, fills
/// its flasks at a spring, and is out of reach of the rest.
#[test]
fn on_the_ground_the_party_uses_what_it_stands_by() {
    let side = varif_core::CHUNK_SIZE as u32;
    let find = |world: &World, gen: &WorldGen, bubble: &Bubble, water: bool| {
        let coords = bubble.chunks.keys();
        let mut cells =
            coords.flat_map(|coord| (0..side * side).map(|i| coord.cell(i % side, i / side)));
        cells.find(|&cell| {
            let find = bubble.find_on(world, gen, cell);
            find.is_some_and(|find| (find == Find::Water) == water)
        })
    };
    let mut world = on_the_road(210);
    use_up(&mut world);
    let gen = ground(&world);
    // Springs are far apart, so this walks up the road until one is near.
    let near = (10..200).step_by(10).find_map(|minutes| {
        world.journey.as_mut().unwrap().walked = Distance::from_walk_minutes(minutes);
        let bubble = Bubble::drop_in(&world, &gen).unwrap();
        let plant = find(&world, &gen, &bubble, false)?;
        let spring = find(&world, &gen, &bubble, true)?;
        Some((bubble, plant, spring))
    });
    let (mut bubble, plant, spring) = near.expect("a spring and a plant by the road");
    bubble.mobs.clear();
    let too_far = bubble.gather(&mut world, &gen, plant);
    assert_eq!(too_far, Err(BubbleError::OutOfReach));

    bubble.party = plant.offset(1, 1);
    let events = bubble.gather(&mut world, &gen, plant).unwrap();
    assert!(matches!(events[0], Event::Gathered { .. }), "{events:?}");
    assert_eq!(bubble.minute, world.absolute_minute(), "it kept up");

    bubble.party = spring;
    let events = bubble.gather(&mut world, &gen, spring).unwrap();
    assert!(matches!(events[0], Event::FlasksFilled { rain: false, .. }));
    assert_eq!(world.empty_flasks(), 0);
}

/// An animal killed on the ground lies where it fell, for the party to walk
/// up to.
#[test]
fn a_killed_animal_lies_where_it_fell() {
    let mut world = on_the_road(210);
    let gen = ground(&world);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let hunt = Command::Hunt {
        mob: MobId::new("deer"),
        count: Some(1),
    };
    world.apply(hunt).unwrap();
    assert!(world.lay_fight_on_ground(&bubble));
    let fight = world.fight.as_mut().unwrap();
    let origin = fight.fight.grid.origin.unwrap();
    let deer = *fight.mobs.keys().next().unwrap();
    let fallen = fight.fight.fighters.get_mut(&deer).unwrap();
    fallen.standing = Standing::Downed;
    fallen.health = 0;
    let fell = origin.offset(fallen.cell.x, fallen.cell.y);
    let plans = BTreeMap::new();
    world.apply(Command::SubmitPlans { plans }).unwrap();
    let kill = Command::ChooseFate {
        fighter: deer,
        fate: Fate::Kill,
    };
    world.apply(kill).unwrap();
    let carcass = world.carcasses[0].clone();
    assert_eq!(carcass.cell, Some(fell));
    bubble.party = fell;
    bubble.harvest(&mut world, &gen, carcass.id).unwrap();
    assert_eq!(world.carcasses[0].meat_left(), 0);
}
