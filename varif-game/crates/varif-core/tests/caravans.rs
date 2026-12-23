//! Places in a merchants' caravan (plan track Q4; Notion, "Merchants and
//! Trade (Design)"): the fare, the guards, and what ends the ride.

use varif_core::sandbox::stand_before;
use varif_core::text::event_line;
use varif_core::{
    fare, load_world_with, trade_book, Command, CommandError, Distance, Event, GameMinutes, Item,
    ItemType, PersonId, PlaceId, RideOver, Role, TravelMode, World,
};

mod common;

fn world() -> World {
    let factions = include_str!("../../../data/factions.ron");
    load_world_with(common::FIRST_LEG, Some(factions), &common::people()).unwrap()
}

fn place(world: &World, key: &str) -> PlaceId {
    world.find_place(key).unwrap()
}

fn player(world: &mut World) -> &mut varif_core::Character {
    let id = world.player_id().unwrap();
    world.people[id.index()].sheet.as_mut().unwrap()
}

/// The player alone beside `merchant` at ten in the morning of a day the
/// caravan to `to` leaves, with `copper` copper and nothing else.
fn asking(merchant: &str, to: &str, copper: u32) -> (World, PersonId) {
    let mut world = world();
    let index = world.people.iter().position(|p| p.key == merchant);
    let id = PersonId(index.unwrap() as u32);
    for person in &mut world.people {
        person.in_party &= person.is_player();
    }
    world.hour = 10;
    stand_before(&mut world, id);
    let to = place(&world, to);
    while !world
        .caravans_here()
        .iter()
        .any(|offer| offer.to == to && offer.days == 0)
    {
        world.date = world.date.next_day();
    }
    stand_before(&mut world, id);
    let sheet = world.people[id.index()].sheet.as_mut().unwrap();
    sheet.role = Role::Npc {
        follower: false,
        attitude: 50,
    };
    let sheet = player(&mut world);
    sheet.inventory.clear();
    sheet.carry(Item::supply(ItemType::Copper, copper));
    (world, id)
}

/// The texts of the choices on offer.
fn offered(world: &World, id: PersonId) -> Vec<String> {
    let lines = world.dialogue_options(id);
    lines.into_iter().map(|line| line.text).collect()
}

/// Says the choice on offer whose text holds `words`.
fn say(world: &mut World, words: &str) -> Vec<Event> {
    let id = world.conversation.unwrap();
    let offered = offered(world, id);
    let line = offered
        .iter()
        .position(|text| text.contains(words))
        .unwrap_or_else(|| panic!("no \"{words}\" in {offered:?}"));
    world.apply(Command::Say { line }).unwrap()
}

/// Asks about the caravans, and takes places by saying `words`.
fn take(world: &mut World, id: PersonId, words: &str) -> Vec<Event> {
    world.apply(Command::Interact { person: id }).unwrap();
    say(world, "next caravan");
    let events = say(world, words);
    assert!(world.conversation.is_none());
    events
}

fn go(world: &mut World, to: PlaceId, hours: u32) -> Result<Vec<Event>, CommandError> {
    let time = GameMinutes::from_hours(hours);
    world.apply(Command::Travel { to, time })
}

/// The roads out of here carry no encounters, or one every day.
fn encounters(world: &mut World, chance: u32) {
    for road in &mut world.roads {
        road.encounter_chance = chance;
    }
}

#[test]
fn a_copper_goes_five_leagues() {
    for (leagues, copper) in [(1, 1), (5, 1), (6, 2), (45, 9), (216, 44)] {
        assert_eq!(fare(Distance::from_leagues(leagues)), copper, "{leagues}");
    }
}

#[test]
fn one_leaves_every_third_day() {
    let (mut world, _) = asking("ishvael", "falls", 0);
    let falls = place(&world, "falls");
    let mut days = Vec::new();
    for _ in 0..6 {
        let offers = world.caravans_here();
        days.push(offers.iter().find(|o| o.to == falls).unwrap().days);
        world.date = world.date.next_day();
    }
    assert_eq!(days, [0, 2, 1, 0, 2, 1]);
}

/// Sthepenhall to the falls is 45 leagues: 9 copper for one person, 36
/// hours at caravan pace, and room for 100 weight.
#[test]
fn nine_copper_from_sthepenhall_to_the_falls() {
    let (mut world, ishvael) = asking("ishvael", "falls", 10);
    let falls = place(&world, "falls");
    encounters(&mut world, 0);
    let on_foot = world.party_load_limit();
    let events = take(&mut world, ishvael, "I'll pay");
    assert!(events.contains(&Event::CaravanJoined {
        to: falls,
        paid: 9,
        guard: false
    }));
    assert_eq!(world.party_purse(), 1);
    assert_eq!(world.travel_mode, TravelMode::Caravan);
    assert_eq!(world.party_load_limit(), on_foot + 100);

    let started = world.absolute_minute();
    let mut events = Vec::new();
    while world.party_at != falls {
        events.extend(go(&mut world, falls, 12).unwrap());
        assert!(world.absolute_minute() < started + 60 * 48);
    }
    assert!(events.contains(&Event::CaravanLeft {
        to: falls,
        why: RideOver::Arrived
    }));
    assert_eq!(world.ride, None);
    assert_eq!(world.travel_mode, TravelMode::OnFoot);
    for event in &events {
        assert!(!event_line(&world, event).is_empty());
    }
}

/// Without the fare only guard duty is on offer, and on another day neither
/// is.
#[test]
fn places_are_offered_only_to_those_who_can_have_them() {
    let (mut world, ishvael) = asking("ishvael", "falls", 8);
    let person = ishvael;
    world.apply(Command::Interact { person }).unwrap();
    say(&mut world, "next caravan");
    let said = offered(&world, ishvael).join("\n");
    assert!(!said.contains("I'll pay"), "{said}");
    assert!(said.contains("stand guard"), "{said}");
    say(&mut world, "Another time");
    assert_eq!(world.conversation, Some(ishvael));

    world.date = world.date.next_day();
    say(&mut world, "next caravan");
    let said = offered(&world, ishvael).join("\n");
    let falls = place(&world, "falls");
    let name = world.place_name(falls).to_string();
    assert!(!said.contains(&name), "{said}");
}

/// The caravan keeps to its road: nothing takes the party off it but giving
/// up the places, which are not paid back.
#[test]
fn leaving_the_road_costs_the_places() {
    let (mut world, ishvael) = asking("ishvael", "falls", 10);
    let falls = place(&world, "falls");
    encounters(&mut world, 0);
    take(&mut world, ishvael, "I'll pay");
    let elsewhere = world
        .neighbours(world.party_at)
        .into_iter()
        .map(|(to, _)| to)
        .find(|to| *to != falls)
        .unwrap();
    let refused = Err(CommandError::InCaravan);
    assert_eq!(go(&mut world, elsewhere, 4), refused);
    let mode = TravelMode::Horse;
    assert_eq!(world.apply(Command::SetTravelMode { mode }), refused);
    go(&mut world, falls, 4).unwrap();
    let walked = world.journey.unwrap().walked;
    let step = Command::WalkRoad { to: falls, walked };
    assert_eq!(world.apply(step), refused);

    let events = world.apply(Command::LeaveCaravan).unwrap();
    assert!(events.contains(&Event::CaravanLeft {
        to: falls,
        why: RideOver::Left
    }));
    assert_eq!(world.party_purse(), 1);
    assert_eq!(world.travel_mode, TravelMode::OnFoot);
    assert_eq!(world.journey.unwrap().walked, walked);
    assert_eq!(
        world.apply(Command::LeaveCaravan),
        Err(CommandError::NotInCaravan)
    );
}

/// Rides out of Sthepenhall until the first attack, having said `words`.
fn until_attacked(words: &str) -> (World, Vec<Event>) {
    let (mut world, ishvael) = asking("ishvael", "falls", 10);
    let falls = place(&world, "falls");
    take(&mut world, ishvael, words);
    encounters(&mut world, 100);
    world.ride.as_mut().unwrap().waits_until = u64::MAX;
    // What is met, if anything, depends on the day.
    for _ in 0..200 {
        let mut trial = world.clone();
        let events = go(&mut trial, falls, 20).unwrap();
        if events
            .iter()
            .any(|e| matches!(e, Event::MobsMet { hostile: true, .. }))
        {
            return (trial, events);
        }
        world.date = world.date.next_day();
    }
    panic!("nothing hostile was met");
}

fn fights(events: &[Event]) -> usize {
    let began = |e: &&Event| matches!(e, Event::FightBegan { .. });
    events.iter().filter(began).count()
}

#[test]
fn guards_ride_free_and_fight_what_attacks() {
    let (mut world, events) = until_attacked("stand guard");
    assert_eq!(world.party_purse(), 10);
    assert_eq!(fights(&events), 1);
    assert!(world.fight.is_some());
    let ride = world.ride;
    assert!(ride.unwrap().guard);
    // Once it is over the caravan goes on, with no second fight that day.
    world.fight = None;
    let falls = place(&world, "falls");
    assert_eq!(fights(&go(&mut world, falls, 1).unwrap()), 0);
    assert_eq!(world.ride, ride);
}

#[test]
fn those_who_paid_leave_the_fighting_to_the_guards() {
    let (world, events) = until_attacked("I'll pay");
    assert_eq!(fights(&events), 0);
    assert!(world.fight.is_none());
    let defended = |e: &Event| matches!(e, Event::CaravanDefended { .. });
    assert!(events.iter().any(defended));
}

/// A long way goes town by town, and the caravan waits a day in each.
#[test]
fn it_waits_a_day_in_a_town_on_the_way() {
    let (mut world, ishvael) = asking("ishvael", "maphlamar", 100);
    encounters(&mut world, 0);
    take(&mut world, ishvael, "I'll pay");
    assert_eq!(world.party_purse(), 100 - 44);
    let start = world.party_at;
    let next = world.next_caravan_stop().unwrap();
    while world.party_at == start {
        go(&mut world, next, 24).unwrap();
    }
    assert_eq!(world.party_at, next);
    assert!(world.ride.is_some());
    world.apply(Command::Wait { hours: 23 }).unwrap();
    assert!(world.ride.is_some());
    let events = world.apply(Command::Wait { hours: 2 }).unwrap();
    let why = RideOver::WentOn;
    let to = place(&world, "maphlamar");
    assert!(events.contains(&Event::CaravanLeft { to, why }));
    assert_eq!(world.travel_mode, TravelMode::OnFoot);
}

#[test]
fn a_save_on_the_way_loads() {
    let (mut world, ishvael) = asking("ishvael", "falls", 10);
    let falls = place(&world, "falls");
    encounters(&mut world, 0);
    take(&mut world, ishvael, "I'll pay");
    go(&mut world, falls, 5).unwrap();
    let mut loaded = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(loaded, world);
    while loaded.party_at != falls {
        go(&mut loaded, falls, 12).unwrap();
    }
    assert_eq!(loaded.ride, None);
}

/// check-data finds a line with nobody to ask, no road or a wrong day, or
/// one that would go past the falls.
#[test]
fn a_bad_line_is_a_problem() {
    let world = world();
    let mut book = trade_book().clone();
    assert_eq!(book.problems(&world), Vec::<String>::new());
    book.caravans[0].from = "atzhaim".into();
    book.caravans[1].to = "nowhere".into();
    book.caravans[2].day = 3;
    book.caravans[3].to = "sthepenhall".into();
    let problems = book.problems(&world).join("\n");
    for words in [
        "no merchant",
        "there is none of",
        "never comes",
        "pass a cliff",
    ] {
        assert!(problems.contains(words), "{words}: {problems}");
    }
}
