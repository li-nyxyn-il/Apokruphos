//! A camp that stands while the player is away from it (plan track T6).

mod common;
use common::FIRST_LEG;
use varif_core::staying::{ANSWER_DAYS, HUNGER, PAYDAY, THIRST};
use varif_core::{
    good_ground_before_dark, is_daylight, load_world, mob, parse_world_file, Animal,
    AnimalCondition, CampLeg, CaptorKind, Command, CommandError, DebugCommand, Event, Freedom,
    GameMinutes, GameSave, Item, ItemType, MobId, OffRoad, PersonId, Reason, Split, TerrainEdits,
    TravelMode, World, WorldCell, WorldGen, WorldMaps, OX,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");

fn ground(world: &World) -> WorldGen {
    let maps = WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        TABLE,
    );
    WorldGen::new(
        world.game_seed(),
        &parse_world_file(FIRST_LEG).unwrap(),
        maps.unwrap(),
    )
}

/// The first leg with `others` following, camped two hours toward the falls.
/// The first five go with the player.
fn camped(others: usize) -> (World, Vec<PersonId>) {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.inventory.clear();
    }
    let donold = world.person_by_key("donold").unwrap();
    let mut company = vec![donold];
    while company.len() < others {
        let mut friend = world.person(donold).unwrap().clone();
        friend.key = format!("friend{}", company.len());
        friend.name = format!("Friend {}", company.len());
        company.push(PersonId(world.people.len() as u32));
        world.people.push(friend);
    }
    travel(&mut world, "falls", 2);
    world.apply(Command::MakeCamp).unwrap();
    (world, company)
}

fn travel(world: &mut World, to: &str, hours: u32) -> Vec<Event> {
    let to = world.find_place(to).unwrap();
    let time = GameMinutes::from_hours(hours);
    world.apply(Command::Travel { to, time }).unwrap()
}

fn debug(world: &mut World, command: DebugCommand) -> Vec<Event> {
    world.apply(Command::Debug(command)).unwrap()
}

fn give(world: &mut World, kind: ItemType, count: u32) {
    let person = world.player_id().unwrap();
    let item = Item::supply(kind, count);
    debug(world, DebugCommand::GiveItem { person, item });
}

fn leave(world: &mut World, split: Split) -> Vec<Event> {
    world.apply(Command::LeaveCamp { split }).unwrap()
}

/// Lets whole days pass with nothing of the party's own happening.
fn days(world: &mut World, days: u32) -> Vec<Event> {
    let mut events = Vec::new();
    for _ in 0..days {
        // The party is fed and rested by other means.
        let minutes = 24 * 60;
        events.extend(debug(world, DebugCommand::AdvanceMinutes { minutes }));
    }
    events
}

/// Everything of this kind there is with the party and in the camp.
fn all_of(world: &World, kind: ItemType) -> u32 {
    let packs = world.people.iter().filter(|p| p.is_of_company());
    let packs = packs.filter_map(|p| p.sheet.as_ref());
    let packs: u32 = packs.map(|sheet| sheet.holding(kind)).sum();
    let camp = world.standing_camp.iter().flat_map(|camp| &camp.stores);
    let camp = camp.filter(|item| item.item_type == kind);
    packs + camp.map(|item| item.count).sum::<u32>()
}

fn go_to_camp(world: &mut World) -> Vec<Event> {
    let mut events = Vec::new();
    for _ in 0..40 {
        match world.camp_leg(GameMinutes::from_hours(8)).unwrap() {
            CampLeg::Join => {
                events.extend(world.apply(Command::JoinCamp).unwrap());
                return events;
            }
            CampLeg::Order(order) => {
                refresh(world);
                events.extend(world.apply(order).unwrap());
            }
            CampLeg::Across(_) => panic!("the party is on the road"),
        }
    }
    panic!("the party never came to the camp");
}

fn refresh(world: &mut World) {
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        (sheet.health, sheet.fatigue) = (100, 100);
    }
}

/// Everything the player left is there when they are back, and the two are
/// one company again.
#[test]
fn the_camp_waits_where_it_was_left() {
    let (mut world, company) = camped(8);
    give(&mut world, ItemType::Food, 90);
    let before = world.clone();
    let events = leave(&mut world, Split::ByHeads);
    let minder = world.who_minds_camp();
    assert_eq!(events[0], Event::CampLeft { people: 3, minder });
    assert!(!world.camped);
    assert_eq!(world.company().people, 6);
    assert_eq!(world.camp_people(), &company[5..]);
    assert_eq!(world.stores().food_days, 10);
    assert_eq!(world.camp_stores().unwrap().food_days, 10);
    // Nobody left behind is met anywhere, or counted twice.
    for &id in &company[5..] {
        assert_eq!(world.current_site(id), None);
        assert!(!world.nearby_npcs().contains(&id));
    }
    // It is where they stand, so they walk straight back in.
    let events = world.apply(Command::JoinCamp).unwrap();
    assert!(events.contains(&Event::CampJoined {
        people: 3,
        pitched: true
    }));
    assert!(world.camped);
    assert_eq!(world.company(), before.company());
    assert_eq!(world.journey, before.journey);
    assert_eq!(world.stores(), before.stores());
    world.apply(Command::PackUp).unwrap();
}

/// What is in the world stays in the world, wherever it is carried, but for
/// what is eaten once.
#[test]
fn stores_are_never_spent_twice() {
    for split in Split::ALL {
        let (mut world, _) = camped(8);
        give(&mut world, ItemType::Food, 77);
        give(&mut world, ItemType::Water, 200);
        give(&mut world, ItemType::Silver, 3);
        let had = |world: &World| {
            [ItemType::Food, ItemType::Water, ItemType::Silver].map(|kind| all_of(world, kind))
        };
        let start = had(&world);
        leave(&mut world, split);
        assert_eq!(had(&world), start, "{split:?}");
        // Three in the camp eat for two days. The party does not rest.
        days(&mut world, 2);
        let [food, water, silver] = start;
        assert_eq!(had(&world), [food - 6, water - 6, silver], "{split:?}");
        world.apply(Command::JoinCamp).unwrap();
        assert_eq!(had(&world), [food - 6, water - 6, silver], "{split:?}");
        assert_eq!(world.party_purse(), 3 * 20, "the purse went with them");
        // The night they are back all nine eat from one store.
        world.apply(Command::Rest).unwrap();
        assert!(had(&world)[0] <= food - 6 - 9);
    }
}

/// With nothing to eat, those in the camp say so, and are gone once whoever
/// minds it can hold them no longer. The player hears it all on their return.
#[test]
fn a_camp_with_no_stores_empties() {
    let (mut world, company) = camped(8);
    let left = &company[5..];
    for &person in left {
        debug(
            &mut world,
            DebugCommand::SetSpirits {
                person,
                spirits: 45,
            },
        );
    }
    leave(&mut world, Split::ByHeads);
    days(&mut world, 1);
    let cold = world.spirits(left[0]).unwrap();
    assert!(cold <= 45 - HUNGER - THIRST);
    let events = days(&mut world, 2 + ANSWER_DAYS);
    assert!(world.camp_people().is_empty());
    // Nobody tells the player from afar.
    let told = |e: &Event| matches!(e, Event::WalkedOut { .. } | Event::WarnedAtCamp { .. });
    assert!(!events.iter().any(told));
    assert_eq!(world.company().people, 6, "those with the player are not");
    let events = world.apply(Command::JoinCamp).unwrap();
    for &id in left {
        assert!(!world.person(id).unwrap().is_of_company());
        let gone = |e: &&Event| matches!(e, Event::WalkedOut { person, .. } if *person == id);
        assert_eq!(events.iter().filter(gone).count(), 1);
    }
    assert!(!events
        .iter()
        .any(|e| matches!(e, Event::WarnedAtCamp { .. })));
}

/// Fed and warm, they are better off for the rest.
#[test]
fn a_camp_with_stores_holds() {
    let (mut world, company) = camped(8);
    debug(&mut world, DebugCommand::Provision { days: 12 });
    refresh(&mut world);
    let before = world.spirits(company[6]).unwrap();
    leave(&mut world, Split::MoreForCamp);
    days(&mut world, 6);
    assert_eq!(world.camp_people().len(), 3);
    assert!(world.spirits(company[6]).unwrap() >= before);
}

/// A day's walk that would end in the dark stops at good ground before it.
#[test]
fn the_party_stops_at_good_ground_before_dark() {
    let mut world = load_world(FIRST_LEG).unwrap();
    let gen = ground(&world);
    let falls = world.find_place("falls").unwrap();
    let halt = |world: &World, hours| {
        good_ground_before_dark(world, &gen, falls, GameMinutes::from_hours(hours))
    };
    // Setting out at noon and walking till late.
    world.hour = 12;
    let minutes = halt(&world, 12).expect("ground beside the road").minutes();
    let light = |minutes: u32| {
        let mut then = world.world_time();
        then.minute += minutes;
        is_daylight(then, world.party_latitude())
    };
    assert!(light(minutes) && !light(minutes + 65), "{minutes}");
    let mut there = world.clone();
    let time = GameMinutes::new(minutes);
    common::without_encounters(&mut there);
    there.apply(Command::Travel { to: falls, time }).unwrap();
    assert!(varif_core::plan_camp(&there, &gen, None).is_ok());
    // It never cuts short a walk that ends by daylight, or one begun at night.
    assert_eq!(halt(&world, 2), None);
    world.hour = 23;
    assert_eq!(halt(&world, 8), None);
}

/// The way back goes by the roads, from past the next place and the one
/// after, on a road beside it or on its own.
#[test]
fn the_party_finds_its_way_back() {
    let (mut world, _) = camped(6);
    let stands = world.journey;
    give(&mut world, ItemType::Food, 300);
    leave(&mut world, Split::ByHeads);
    travel(&mut world, "falls", 3);
    assert_eq!(world.camp_is_near(), None);
    assert_eq!(
        world.apply(Command::JoinCamp),
        Err(CommandError::CampNotNear)
    );
    let mut near = world.clone();
    go_to_camp(&mut near);
    assert!(near.camped);
    // On to the falls and beyond.
    while world.away() {
        refresh(&mut world);
        travel(&mut world, "falls", 8);
    }
    let falls = world.party_at;
    let next = world.roads.iter().find_map(|road| {
        let ends = [(road.a, road.b), (road.b, road.a)];
        let away = stands.unwrap().from;
        ends.into_iter()
            .find(|(from, to)| *from == falls && *to != away)
    });
    if let Some((_, to)) = next {
        refresh(&mut world);
        let time = GameMinutes::from_hours(3);
        world.apply(Command::Travel { to, time }).unwrap();
    }
    go_to_camp(&mut world);
    assert!(world.camped);
    assert_eq!(world.camp_people(), vec![]);
    let (now, then) = (world.journey.unwrap(), stands.unwrap());
    assert_eq!(
        (now.from, now.to, now.walked),
        (then.from, then.to, then.walked)
    );
}

/// Off the road beyond the reach of the camp they go to the road first.
#[test]
fn from_open_country_the_way_back_starts_at_the_road() {
    let (mut world, _) = camped(6);
    leave(&mut world, Split::ByHeads);
    let left = world.journey.take().unwrap();
    let off = |x| OffRoad {
        cell: WorldCell::new(x, 0),
        stepped_off: Some(WorldCell::new(0, 0)),
        left,
        carry: 0,
        last_encounter_roll: None,
    };
    world.off_road = Some(off(60));
    let walk = world.camp_is_near().expect("a stone's throw");
    assert!((1..10).contains(&walk.minutes()));
    world.off_road = Some(off(20_000));
    assert_eq!(world.camp_is_near(), None);
    let leg = world.camp_leg(GameMinutes::from_hours(8)).unwrap();
    assert!(matches!(leg, CampLeg::Across(_)));
}

/// Word goes out from a place, and the company packs up and comes.
#[test]
fn a_camp_can_be_sent_for() {
    let (mut world, company) = camped(8);
    give(&mut world, ItemType::Food, 300);
    give(&mut world, ItemType::Water, 300);
    leave(&mut world, Split::ByHeads);
    assert_eq!(
        world.apply(Command::SendForCamp),
        Err(CommandError::CampIsNear)
    );
    travel(&mut world, "falls", 3);
    assert_eq!(
        world.apply(Command::SendForCamp),
        Err(CommandError::NobodyToSend)
    );
    while world.away() {
        refresh(&mut world);
        travel(&mut world, "falls", 8);
    }
    let falls = world.party_at;
    let events = world.apply(Command::SendForCamp).unwrap();
    let Event::CampSentFor { to, time } = events[0] else {
        panic!("{events:?}");
    };
    assert_eq!(to, falls);
    assert_eq!(
        world.apply(Command::SendForCamp),
        Err(CommandError::CampOnItsWay)
    );
    let mut elsewhere = world.clone();

    let minutes = time.minutes() - 1;
    debug(&mut world, DebugCommand::AdvanceMinutes { minutes });
    assert_eq!(world.camp_people().len(), 3);
    assert!(!world.standing_camp.as_ref().unwrap().pitched);
    let events = debug(&mut world, DebugCommand::AdvanceMinutes { minutes: 1 });
    assert!(events.contains(&Event::CampArrived { at: falls }));
    assert_eq!(world.standing_camp, None);
    assert!(!world.camped);
    assert_eq!(world.company().people, 9);
    assert!(company
        .iter()
        .all(|id| world.person(*id).unwrap().at == falls));

    // Someone who does not wait for them finds them there later.
    elsewhere.party_at = world.find_place("yhlgrym").unwrap();
    days(&mut elsewhere, time.minutes() / (24 * 60) + 1);
    let camp = elsewhere.standing_camp.as_ref().unwrap();
    assert_eq!((camp.stands.at, camp.coming), (falls, None));
    elsewhere.party_at = falls;
    elsewhere.apply(Command::JoinCamp).unwrap();
    assert!(!elsewhere.camped);
    assert_eq!(elsewhere.company().people, 9);
}

/// Everybody at the camp counts as a friend outside.
#[test]
fn a_captive_with_a_camp_standing_is_always_fetched() {
    for away in [true, false] {
        let (mut world, company) = camped(8);
        give(&mut world, ItemType::Food, 100);
        leave(&mut world, Split::ByHeads);
        if away {
            travel(&mut world, "falls", 3);
        }
        let capture = DebugCommand::Capture {
            kind: CaptorKind::Robbers,
            by: None,
            away: vec![],
        };
        debug(&mut world, capture);
        assert!(world.is_held());
        let mut events = Vec::new();
        while world.is_held() {
            events.extend(days(&mut world, 1));
        }
        let by = events.iter().find_map(|event| match event {
            Event::Freed {
                how: Freedom::Rescued { by },
            } => Some(*by),
            _ => None,
        });
        let by = by.expect("someone came for them");
        assert!(company[5..].contains(&by));
        assert!(world.person(by).unwrap().in_party);
        assert_eq!(world.camp_people().len(), 2, "the others mind the camp");
    }
}

/// The purse is away with the player, so the first payday waits for them.
#[test]
fn wages_wait_for_the_player_once() {
    let (mut world, company) = camped(7);
    give(&mut world, ItemType::Food, 300);
    give(&mut world, ItemType::Water, 300);
    give(&mut world, ItemType::Wood, 30);
    give(&mut world, ItemType::Silver, 50);
    let person = company[6];
    let reason = Some(Reason::Wage);
    debug(&mut world, DebugCommand::SetReason { person, reason });
    leave(&mut world, Split::ByHeads);
    let paydays = |world: &mut World, count: u32| {
        let mut seen = 0;
        while seen < count {
            days(world, 1);
            seen += u32::from(world.date.weekday_name() == PAYDAY);
        }
    };
    paydays(&mut world, 1);
    assert_eq!(world.why_leave(person), None);
    let mut soon = world.clone();
    let purse = soon.party_purse();
    let events = soon.apply(Command::JoinCamp).unwrap();
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::WagesPaid { people: 1, .. })));
    assert!(soon.party_purse() < purse);
    paydays(&mut world, 1);
    assert!(world.why_leave(person).is_some());
    world.apply(Command::JoinCamp).unwrap();
    assert_eq!(world.why_leave(person), None, "paid, they have no quarrel");
}

/// The wagons and the oxen stay, however long it is, and so does everything
/// too heavy to carry off.
#[test]
fn what_cannot_be_carried_stays() {
    let (mut world, _) = camped(8);
    world.camped = false;
    common::travel_by(&mut world, TravelMode::Caravan);
    world.apply(Command::MakeCamp).unwrap();
    give(&mut world, ItemType::Wood, 200);
    leave(&mut world, Split::MoreForRoad);
    assert_eq!(world.travel_mode, TravelMode::OnFoot);
    assert_eq!(world.party_animals(OX).count(), 0);
    assert!(world.party_load() <= world.party_load_limit());
    assert_eq!(all_of(&world, ItemType::Wood), 200);
    let wagons = world.wagons.len();
    days(&mut world, 12);
    assert_eq!(world.wagons.len(), wagons);
    world.apply(Command::JoinCamp).unwrap();
    assert_eq!(world.travel_mode, TravelMode::Caravan);
    assert_eq!(world.wagons_driven() as usize, wagons);
    assert!(world.party_animals(OX).count() >= 2);
}

/// Everyone may go, and then the camp just stands.
#[test]
fn a_camp_may_stand_empty() {
    let (mut world, _) = camped(1);
    let id = MobId::new(OX);
    world.animals.push(Animal {
        name: "Beast".to_string(),
        condition: AnimalCondition::fresh(mob(&id).unwrap()),
        mob: id,
        owner: world.player_id().unwrap(),
    });
    give(&mut world, ItemType::Food, 12);
    let events = leave(&mut world, Split::ByHeads);
    assert!(matches!(events[0], Event::CampLeft { people: 0, .. }));
    assert_eq!(world.stores().food_days, 6, "there is nobody to feed there");
    assert_eq!(world.party_animals(OX).count(), 1, "nor to mind an ox");
    travel(&mut world, "falls", 3);
    days(&mut world, 3);
    go_to_camp(&mut world);
    assert!(world.camped);
}

/// The two apart are saved and loaded as they are, and go on the same.
#[test]
fn a_save_keeps_the_two_apart() {
    let (mut world, _) = camped(8);
    give(&mut world, ItemType::Food, 90);
    leave(&mut world, Split::ByHeads);
    travel(&mut world, "falls", 3);
    days(&mut world, 2);
    let save = GameSave::new(&world, None, &TerrainEdits::new());
    let mut loaded = GameSave::from_ron(&save.to_ron().unwrap()).unwrap().world;
    assert_eq!(loaded, world);
    assert_eq!(go_to_camp(&mut loaded), go_to_camp(&mut world));
    assert_eq!(loaded, world);
}

/// What cannot be done, and the reasons why.
#[test]
fn a_camp_is_left_only_when_there_is_one() {
    let (mut world, company) = camped(8);
    let split = Split::ByHeads;
    assert_eq!(
        world.apply(Command::JoinCamp),
        Err(CommandError::NoCampStands)
    );
    let person = company[0];
    assert_eq!(
        world.apply(Command::PutInCharge { person }),
        Err(CommandError::NotStaying(person)),
        "they go with the player"
    );
    let person = company[6];
    world.apply(Command::PutInCharge { person }).unwrap();
    leave(&mut world, split);
    assert_eq!(world.who_minds_camp(), Some(person));
    assert_eq!(
        world.apply(Command::LeaveCamp { split }),
        Err(CommandError::NotCamped)
    );
    assert_eq!(
        world.apply(Command::MakeCamp),
        Err(CommandError::CampIsNear)
    );
    travel(&mut world, "falls", 3);
    world.apply(Command::RoughHalt).unwrap();
    assert_eq!(
        world.apply(Command::LeaveCamp { split }),
        Err(CommandError::NoCampToLeave)
    );
    world.apply(Command::PackUp).unwrap();
    world.apply(Command::MakeCamp).unwrap();
    assert_eq!(
        world.apply(Command::LeaveCamp { split }),
        Err(CommandError::CampStandsElsewhere)
    );
    assert_eq!(world.camp_page().unwrap().title, "Your camp");
}
