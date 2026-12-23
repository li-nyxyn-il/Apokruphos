//! What the party can carry (plan track Q3; Notion, "Merchants and Trade
//! (Design)"): the limit holds only on setting off, and what is too much can
//! be dropped.

use varif_core::text::event_line;
use varif_core::{
    load_world, trade_book, Command, CommandError, EquipSlot, Event, GameMinutes, Item, ItemType,
    PlaceId, TravelMode, World,
};

mod common;

fn first_leg() -> World {
    load_world(common::FIRST_LEG).unwrap()
}

fn player(world: &mut World) -> &mut varif_core::Character {
    let id = world.player_id().unwrap();
    world.people[id.index()].sheet.as_mut().unwrap()
}

/// A log of timber weighs 100: more than two people can carry.
fn timber(count: u32) -> Item {
    let mut item = trade_book().good("timber").unwrap().item.clone();
    item.count = count;
    item
}

/// Somewhere the first road leads.
fn next(world: &World) -> PlaceId {
    world.neighbours(world.party_at)[0].0
}

fn travel(world: &mut World, to: PlaceId, hours: u32) -> Result<Vec<Event>, CommandError> {
    let time = GameMinutes::from_hours(hours);
    world.apply(Command::Travel { to, time })
}

fn drop_item(item: &str, count: u32) -> Command {
    Command::Drop {
        item: item.to_string(),
        count,
    }
}

#[test]
fn the_sample_pack_is_far_under_the_limit() {
    let mut world = first_leg();
    assert_eq!(world.party_load_limit(), 80);
    assert!(world.party_load() > 0);
    assert!(world.party_load() * 2 <= world.party_load_limit());
    let to = next(&world);
    travel(&mut world, to, 1).unwrap();
}

#[test]
fn coins_story_items_and_what_is_worn_weigh_nothing() {
    let mut world = first_leg();
    let before = world.party_load();
    let sheet = player(&mut world);
    for coin in ItemType::COINS {
        sheet.carry(Item::supply(coin, 1_000));
    }
    let mut letter = timber(3);
    letter.story = true;
    sheet.carry(letter);
    assert_eq!(world.party_load(), before);
    let item = "Trail Shoes".to_string();
    let slot = EquipSlot::Shoes;
    world
        .apply(Command::Equip {
            item,
            slot,
            who: None,
        })
        .unwrap();
    assert_eq!(world.party_load(), before - 1);
}

#[test]
fn horses_and_a_wagon_raise_the_limit() {
    let mut world = first_leg();
    let people = world.party().count() as u32;
    for (mode, limit) in [
        (TravelMode::OnFoot, 40 * people),
        (TravelMode::Horse, 120 * people),
        // The horses are led, and still carry.
        (TravelMode::OnFoot, 120 * people),
        (TravelMode::Caravan, 120 * people + 1_000),
    ] {
        common::travel_by(&mut world, mode);
        assert_eq!(world.party_load_limit(), limit);
    }
}

/// The party is told by how much, by either way of setting off, and nothing
/// moves. An old save over the limit is no different.
#[test]
fn an_overloaded_party_cannot_set_off_until_it_drops_something() {
    let mut world = first_leg();
    let pack = world.party_load();
    player(&mut world).carry(timber(2));
    let mut world = World::from_ron(&world.to_ron().unwrap()).unwrap();
    let to = next(&world);
    let over = CommandError::Overloaded {
        load: pack + 200,
        limit: 80,
    };
    let text = format!("carries {} too much", pack + 120);
    assert!(over.to_string().contains(&text), "{over}");
    let before = world.clone();
    assert_eq!(travel(&mut world, to, 1), Err(over.clone()));
    let walked = varif_core::Distance::from_leagues(1);
    assert_eq!(world.apply(Command::WalkRoad { to, walked }), Err(over));
    assert_eq!(world, before);

    let events = world.apply(drop_item("Timber Log", 2)).unwrap();
    assert_eq!(
        event_line(&world, &events[0]),
        "The party leaves Timber Log ×2 behind."
    );
    assert_eq!(world.party_load(), pack);
    travel(&mut world, to, 1).unwrap();
}

#[test]
fn exactly_the_limit_is_not_too_much() {
    let mut world = first_leg();
    let room = world.party_load_limit() - world.party_load();
    player(&mut world).carry(Item::goods("Sand", room));
    let to = next(&world);
    let mut over = world.clone();
    player(&mut over).carry(Item::goods("Sand", 1));
    assert!(matches!(
        travel(&mut over, to, 1),
        Err(CommandError::Overloaded { .. })
    ));
    travel(&mut world, to, 1).unwrap();
}

/// Losing a companion on the road halves what the party can carry, and it
/// can still walk on, turn back, camp and drop things.
#[test]
fn a_party_already_on_the_road_is_never_stranded() {
    let mut world = first_leg();
    let room = world.party_load_limit() - world.party_load();
    player(&mut world).carry(Item::goods("Sand", room));
    let (from, to) = (world.party_at, next(&world));
    travel(&mut world, to, 2).unwrap();
    let walked = world.journey.unwrap().walked;
    assert!(!walked.is_zero());
    for person in &mut world.people {
        let player = person.is_player();
        person.in_party &= player;
    }
    assert!(world.party_load() > world.party_load_limit());

    let mut on = world.clone();
    travel(&mut on, to, 1).unwrap();
    assert!(on.journey.is_none_or(|journey| journey.walked > walked));
    let mut back = world.clone();
    let walked = back.journey.unwrap().length;
    back.apply(Command::WalkRoad { to: from, walked }).unwrap();
    assert_eq!((back.journey, back.party_at), (None, from));
    world.apply(Command::MakeCamp).unwrap();
    world.apply(drop_item("Sand", 1)).unwrap();
}

#[test]
fn dropping_takes_the_players_first_and_refuses_what_it_cannot_do() {
    let mut world = first_leg();
    player(&mut world).carry(Item::goods("Sand", 2));
    let mut token = Item::goods("Sand", 1);
    token.story = true;
    // A story item keeps to its own stack, whatever it is called.
    player(&mut world).carry(token);
    let friend = world
        .people
        .iter()
        .position(|p| p.in_party && !p.is_player());
    let friend = friend.unwrap();
    let pack = world.people[friend].sheet.as_mut().unwrap();
    pack.carry(Item::goods("Sand", 5));

    let before = world.clone();
    for (command, error) in [
        (
            drop_item("Sand", 8),
            CommandError::PartOfAStory("Sand".into()),
        ),
        (
            drop_item("Sand", 0),
            CommandError::NotCarrying("Sand".into()),
        ),
        (
            drop_item("Gems", 1),
            CommandError::NotCarrying("Gems".into()),
        ),
    ] {
        assert_eq!(world.apply(command), Err(error));
        assert_eq!(world, before);
    }
    world.apply(drop_item("Sand", 3)).unwrap();
    let held = |world: &World, index: usize| {
        let sheet = world.people[index].sheet.as_ref().unwrap();
        sheet.holding_goods("Sand")
    };
    assert_eq!(held(&world, friend), 4);
    let player = world.player_id().unwrap().index();
    assert_eq!(held(&world, player), 1);
}
