//! Horses, oxen and wagons (plan track Q6; Notion, "Merchants and Trade
//! (Design)"): what stables sell, and what each way of travelling takes.

use std::collections::BTreeMap;
use varif_core::sandbox::stand_before;
use varif_core::text::event_line;
use varif_core::{
    load_world_with, AdvanceKind, Command, CommandError, DebugCommand, Event, GameMinutes, Item,
    ItemType, Missing, PersonId, Role, Spot, TravelMode, World, HORSE, OX, WAGON_STANDS_MINUTES,
};

mod common;

const STABLEHAND: &str = "stablehand-maphlia-leukes";

fn world() -> World {
    let factions = include_str!("../../../data/factions.ron");
    let mut world = load_world_with(common::FIRST_LEG, Some(factions), &common::people()).unwrap();
    common::without_encounters(&mut world);
    world
}

fn person(world: &World, key: &str) -> PersonId {
    let index = world.people.iter().position(|p| p.key == key);
    PersonId(index.unwrap_or_else(|| panic!("no person {key}")) as u32)
}

fn player(world: &mut World) -> &mut varif_core::Character {
    let id = world.player_id().unwrap();
    world.people[id.index()].sheet.as_mut().unwrap()
}

/// The player and `friends` others at the Sthepenhall stables, at ten in the
/// morning of the first Arden of the year, with 5,000 copper and no more.
fn at_stables(friends: usize) -> (World, PersonId) {
    let mut world = world();
    world.hour = 10;
    let hand = person(&world, STABLEHAND);
    let mut left = friends;
    for index in 0..world.people.len() {
        let person = &mut world.people[index];
        let joins = left > 0 && index != hand.index() && person.sheet.is_some();
        let joins = joins && !person.is_player();
        person.in_party = person.is_player() || joins;
        left -= usize::from(joins);
    }
    assert_eq!(left, 0, "too few people with sheets");
    stand_before(&mut world, hand);
    let sheet = world.people[hand.index()].sheet.as_mut().unwrap();
    sheet.role = Role::Npc {
        follower: false,
        attitude: 50,
    };
    let sheet = player(&mut world);
    sheet.inventory.clear();
    sheet.carry(Item::supply(ItemType::Copper, 5_000));
    (world, hand)
}

fn deal(
    world: &mut World,
    person: PersonId,
    buy: &[(&str, u32)],
    sell: &[(&str, u32)],
) -> Result<Vec<Event>, CommandError> {
    let side = |list: &[(&str, u32)]| -> BTreeMap<String, u32> {
        list.iter().map(|(k, n)| (k.to_string(), *n)).collect()
    };
    world.apply(Command::Trade {
        person,
        buy: side(buy),
        sell: side(sell),
    })
}

fn go(world: &mut World, mode: TravelMode) -> Result<Vec<Event>, CommandError> {
    world.apply(Command::SetTravelMode { mode })
}

fn coins(world: &World) -> u32 {
    let item = |item: &Item| item.item_type.coin_value().unwrap_or(0) * item.count;
    let sheet = world.player().unwrap().sheet.as_ref().unwrap();
    sheet.inventory.iter().map(item).sum()
}

fn set_out(world: &mut World) {
    let to = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(2);
    world.apply(Command::Travel { to, time }).unwrap();
    assert!(world.journey.is_some());
}

#[test]
fn one_horse_too_few_means_walking() {
    let (mut world, hand) = at_stables(2);
    deal(&mut world, hand, &[("horse", 2)], &[]).unwrap();
    let refused = CommandError::CannotTravel(Missing::Horses { have: 2, need: 3 });
    let before = world.clone();
    assert_eq!(go(&mut world, TravelMode::Horse), Err(refused.clone()));
    assert_eq!(
        refused.to_string(),
        "riding takes a horse for each of you: the party has 2 and needs 3"
    );
    assert_eq!(world, before);

    let events = deal(&mut world, hand, &[("horse", 1)], &[]).unwrap();
    assert_eq!(coins(&world), 5_000 - 900);
    // Bought by the player, but it is the third rider's.
    let bought = events.iter().find_map(|event| match event {
        Event::AnimalBought { owner, .. } => Some(*owner),
        _ => None,
    });
    assert_ne!(bought.unwrap(), world.player_id().unwrap());
    go(&mut world, TravelMode::Horse).unwrap();
    let mut owners: Vec<_> = world.party_animals(HORSE).map(|h| h.owner).collect();
    owners.sort();
    owners.dedup();
    assert_eq!(owners.len(), 3, "one each");
}

#[test]
fn a_caravan_takes_a_wagon_and_two_oxen() {
    let (mut world, hand) = at_stables(0);
    let lacks = |world: &World| world.missing_for(TravelMode::Caravan).unwrap().to_string();
    assert_eq!(
        lacks(&world),
        "the party has no wagon here, and needs 2 oxen to draw one"
    );
    deal(&mut world, hand, &[("wagon", 1), ("ox", 1)], &[]).unwrap();
    assert_eq!(
        lacks(&world),
        "the party needs one more ox to draw its wagon"
    );
    deal(&mut world, hand, &[("ox", 1)], &[]).unwrap();
    go(&mut world, TravelMode::Caravan).unwrap();
    assert_eq!(world.party_load_limit(), 40 + 1_000);
    assert_eq!(coins(&world), 5_000 - 500 - 300);
}

#[test]
fn a_stable_pays_half_and_less_for_a_hurt_horse() {
    let (mut world, hand) = at_stables(0);
    deal(&mut world, hand, &[("horse", 2)], &[]).unwrap();
    let full = world.animals[1].condition.health;
    world.animals[1].condition.health = full / 2;
    let names: Vec<String> = world.animals.iter().map(|a| a.name.clone()).collect();
    let keys: Vec<String> = names.iter().map(|name| format!("horse/{name}")).collect();

    let before = world.clone();
    assert!(deal(&mut world, hand, &[], &[("horse", 1)]).is_err());
    assert!(deal(&mut world, hand, &[], &[(&keys[0], 2)]).is_err());
    assert!(deal(&mut world, hand, &[], &[("horse/Nobody", 1)]).is_err());
    assert!(deal(&mut world, hand, &[(&keys[0], 1)], &[]).is_err());
    assert_eq!(world, before);

    let events = deal(&mut world, hand, &[], &[(&keys[0], 1), (&keys[1], 1)]).unwrap();
    assert_eq!(coins(&world), 5_000 - 600 + 150 + 75);
    let line = event_line(&world, &events[0]);
    assert!(line.contains(&names[0]), "{line}");
    assert!(world.animals.is_empty());
}

#[test]
fn a_rider_who_sells_the_horse_walks() {
    let (mut world, hand) = at_stables(0);
    deal(&mut world, hand, &[("horse", 1)], &[]).unwrap();
    go(&mut world, TravelMode::Horse).unwrap();
    let key = format!("horse/{}", world.animals[0].name);
    let events = deal(&mut world, hand, &[], &[(&key, 1)]).unwrap();
    let mode = TravelMode::OnFoot;
    assert!(events.contains(&Event::TravelModeChanged { mode }));
    assert_eq!(world.travel_mode, mode);
}

#[test]
fn a_new_companion_without_a_horse_puts_everyone_on_foot() {
    for (horses, mode) in [(1, TravelMode::OnFoot), (2, TravelMode::Horse)] {
        let (mut world, hand) = at_stables(0);
        deal(&mut world, hand, &[("horse", horses)], &[]).unwrap();
        go(&mut world, TravelMode::Horse).unwrap();
        let index = world.people.iter().position(|p| p.recruitable);
        let person = PersonId(index.unwrap() as u32);
        let join = DebugCommand::JoinParty { person };
        world.apply(Command::Debug(join)).unwrap();
        assert_eq!(world.party().count(), 2);
        assert_eq!(world.travel_mode, mode, "{horses} horses for two");
    }
}

/// The wagon stands where it was left, with what was left in it, and is
/// gone after ten days.
#[test]
fn a_party_whose_ox_dies_can_walk_on() {
    let (mut world, hand) = at_stables(0);
    deal(&mut world, hand, &[("wagon", 1), ("ox", 2)], &[]).unwrap();
    go(&mut world, TravelMode::Caravan).unwrap();
    player(&mut world).carry(Item::goods("Sand", 500));
    set_out(&mut world);

    world.animals[0].condition.dead = true;
    let events = go(&mut world, TravelMode::OnFoot).unwrap();
    assert!(events.contains(&Event::WagonLeft { on_the_road: true }));
    assert!(matches!(world.wagons[0].stands, Some(Spot::Road { .. })));

    // On the road and overloaded, the party can still go on.
    let mut on = world.clone();
    let walked = on.journey.unwrap().walked;
    let to = on.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(2);
    on.apply(Command::Travel { to, time }).unwrap();
    assert!(on.journey.unwrap().walked > walked);
    assert_eq!(on.wagons_at_hand(), 0, "the wagon is behind");

    // What is dropped beside the wagon goes in it, and comes out again.
    let item = "Sand".to_string();
    let dropped = world.apply(Command::Drop { item, count: 500 }).unwrap();
    assert!(matches!(dropped[0], Event::Dropped { in_wagon: true, .. }));
    let refused = CommandError::CannotTravel(Missing::Caravan {
        wagon: false,
        oxen: 1,
    });
    assert_eq!(go(&mut world, TravelMode::Caravan), Err(refused));
    let mut mended = world.clone();
    mended.animals[0].condition.dead = false;
    go(&mut mended, TravelMode::Caravan).unwrap();
    assert!(mended.party_load() >= 500);

    let mut saved = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(saved, world);

    let days = |world: &mut World, minutes: u64| {
        let gone = world.advance(minutes as u32, AdvanceKind::Spend).events;
        gone.contains(&Event::WagonLost)
    };
    assert!(!days(&mut saved, WAGON_STANDS_MINUTES - 60));
    assert_eq!(saved.wagons.len(), 1);
    assert!(days(&mut saved, 60));
    assert!(saved.wagons.is_empty(), "and the sand with it");
}

/// A save from before travel took animals loads with the party going as it
/// went, and is given what that takes once.
#[test]
fn an_old_save_loads_riding() {
    for mode in [TravelMode::Horse, TravelMode::Caravan] {
        let (mut old, _) = at_stables(1);
        old.travel_mode = mode;
        let text = old.to_ron().unwrap();
        assert!(text.contains("means_owned: true"));
        let text = text.replace("means_owned: true", "means_owned: false");
        let loaded = World::from_ron(&text).unwrap();
        assert_eq!(loaded.travel_mode, mode);
        assert_eq!(loaded.missing_for(mode), None);
        let animals = match mode {
            TravelMode::Horse => loaded.party_animals(HORSE).count(),
            _ => loaded.party_animals(OX).count(),
        };
        assert_eq!(animals, 2);
        let again = World::from_ron(&loaded.to_ron().unwrap()).unwrap();
        assert_eq!(again, loaded, "given once");
    }
}

#[test]
fn the_dev_menu_can_have_a_party_ride_without_horses() {
    let (mut world, _) = at_stables(1);
    let mode = TravelMode::Horse;
    assert!(go(&mut world, mode).is_err());
    let command = Command::Debug(DebugCommand::SetTravelMode { mode });
    world.apply(command).unwrap();
    assert_eq!(world.travel_mode, mode);
    set_out(&mut world);
    assert_eq!(world.travel_mode, mode);
}
