//! Travelling merchants, and what a robbery takes (trade design, step Q8).

use std::collections::BTreeMap;
use varif_core::combat::{ActorKey, Fate};
use varif_core::sandbox::stand_before;
use varif_core::text::event_line;
use varif_core::{
    asking_price, load_world_with, mob, paying_price, trade_book, Animal, AnimalCondition, Command,
    CommandError, Event, Item, ItemType, MobId, Offer, PersonId, Role, ShutWhy, World, HORSE,
};

mod common;

const TRAVELLERS: [&str; 2] = ["trader-maphlia-robert", "trader-maphlia-elyssa"];

fn world() -> World {
    let factions = include_str!("../../../data/factions.ron");
    load_world_with(common::FIRST_LEG, Some(factions), &common::people()).unwrap()
}

fn person(world: &World, key: &str) -> PersonId {
    let index = world.people.iter().position(|p| p.key == key);
    PersonId(index.unwrap_or_else(|| panic!("no person {key}")) as u32)
}

fn goods(key: &str, count: u32) -> Item {
    let mut item = trade_book().good(key).unwrap().item.clone();
    item.count = count;
    item
}

/// Sets the clock on by an hour.
fn skip_an_hour(world: &mut World) {
    world.hour += 1;
    if world.hour == 24 {
        world.hour = 0;
        world.date = world.date.next_day();
    }
}

/// Sets the clock on until the merchant sells at the market of `place`.
fn until_at_market(world: &mut World, id: PersonId, place: &str) {
    let place = world.find_place(place).unwrap();
    let market = world.place(place).unwrap().find_site("market");
    for _ in 0..60 * 24 {
        let schedule = &world.person(id).unwrap().schedule;
        let at = schedule.at(world.absolute_hour()).unwrap();
        let rests = world.date.weekday_name() == "Seldyn";
        if at.place == place && at.site == market && !rests && world.hour >= 8 {
            return;
        }
        skip_an_hour(world);
    }
    panic!("never at that market");
}

#[test]
fn a_travelling_merchant_walks_each_road_at_a_walk_and_is_never_in_two_places() {
    let world = world();
    for key in TRAVELLERS {
        let schedule = &world.person(person(&world, key)).unwrap().schedule;
        assert_eq!(
            schedule.cycle_hours() % 24,
            0,
            "{key}: the same hours daily"
        );
        for hour in 0..schedule.cycle_hours() {
            let at = schedule.at(hour).unwrap();
            let market = world.place(at.place).unwrap().find_site("market");
            let selling = at.on_the_road.is_none() && at.site == market;
            assert!(!selling || (7..18).contains(&(hour % 24)), "{key}: {hour}");
        }
        let mut before = schedule.spans.last().unwrap().whereabouts;
        for span in &schedule.spans {
            let now = span.whereabouts;
            match now.on_the_road {
                Some(leg) => {
                    assert_eq!(
                        leg.from, before.place,
                        "{key} sets out from where they were"
                    );
                    assert_eq!(leg.to, now.place);
                    let road = world.road_between(leg.from, leg.to).expect("a road");
                    let walk = varif_core::time_on_foot(road.length);
                    assert_eq!(
                        u64::from(span.hours) * 60,
                        u64::from(walk.minutes()),
                        "{key}"
                    );
                }
                None => assert_eq!(now.place, before.place, "{key} cannot jump"),
            }
            before = now;
        }
    }
}

#[test]
fn a_travelling_merchant_opens_at_the_market_of_each_town_on_the_round() {
    for (key, towns) in [
        (TRAVELLERS[0], ["sthepenhall", "yhlgrym"]),
        (TRAVELLERS[1], ["maphlamar", "sthepenhall"]),
    ] {
        for town in towns {
            let mut world = world();
            let id = person(&world, key);
            until_at_market(&mut world, id, town);
            stand_before(&mut world, id);
            assert!(
                !world.trade_view(id).unwrap().wares.is_empty(),
                "{key} at {town}"
            );
        }
    }
}

#[test]
fn a_travelling_merchant_asks_the_last_town_s_price_and_pays_this_one_s() {
    let mut world = world();
    let id = person(&world, TRAVELLERS[0]);
    until_at_market(&mut world, id, "yhlgrym");
    stand_before(&mut world, id);
    world.people[id.index()].sheet.as_mut().unwrap().role = Role::Npc {
        follower: false,
        attitude: 50,
    };
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    sheet.carry(goods("peppers", 1));
    let regard = world.standing(id).unwrap().friendliness;
    let book = trade_book();
    let base = book.good("peppers").unwrap().base_price();
    let from = book.place_price("sthepenhall", "peppers");
    let here = book.place_price("yhlgrym", "peppers");
    assert_ne!(from, here);
    let view = world.trade_view(id).unwrap();
    let ware = view.wares.iter().find(|w| w.good == "peppers").unwrap();
    assert_eq!(ware.price, asking_price(base, from, regard));
    let mine = view
        .pack
        .iter()
        .find(|l| l.name == "Dried Peppers")
        .unwrap();
    let price = paying_price(base, here, regard);
    assert!(matches!(&mine.offer, Offer::Pays { price: p, .. } if *p == price));
}

#[test]
fn lukrun_trades_wherever_and_whenever_he_is_met() {
    let mut world = world();
    let lukrun = person(&world, "lukrun");
    let ishvael = person(&world, "ishvael");
    world.hour = 23;
    stand_before(&mut world, ishvael);
    assert!(matches!(
        world.trade_view(ishvael),
        Err(CommandError::StallShut {
            why: ShutWhy::Night,
            ..
        })
    ));
    stand_before(&mut world, lukrun);
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    sheet.carry(goods("salt", 2));
    let furs = |world: &World| {
        let sheet = world.person(player).unwrap().sheet.as_ref().unwrap();
        let held = sheet.inventory.iter().filter(|i| i.name == "Furs");
        held.map(|i| i.count).sum::<u32>()
    };
    sheet_copper(&mut world, player, 100);
    let had = furs(&world);
    world
        .apply(Command::Trade {
            person: lukrun,
            buy: BTreeMap::from([("furs".to_string(), 1)]),
            sell: BTreeMap::from([("salt".to_string(), 2)]),
        })
        .unwrap();
    assert_eq!(furs(&world), had + 1);
}

fn sheet_copper(world: &mut World, id: PersonId, copper: u32) {
    let sheet = world.people[id.index()].sheet.as_mut().unwrap();
    sheet.carry(Item::supply(ItemType::Copper, copper));
}

// ---- robbery -----------------------------------------------------------------

/// Jhonnohj beaten, with his fate to be chosen, carrying `pack`.
fn jhonnohj_beaten(pack: Vec<Item>) -> (World, PersonId) {
    let mut world = world();
    let jhonnohj = person(&world, "jhonnohj");
    stand_before(&mut world, jhonnohj);
    let sheet = world.people[jhonnohj.index()].sheet.as_mut().unwrap();
    sheet.health = 1;
    for item in pack {
        sheet.carry(item);
    }
    world
        .apply(Command::BeginFight { person: jhonnohj })
        .unwrap();
    world.apply(Command::AutoResolve).unwrap();
    (world, jhonnohj)
}

fn rob(world: &mut World) -> Vec<Event> {
    world
        .apply(Command::ChooseFate {
            fighter: ActorKey::person("jhonnohj"),
            fate: Fate::Rob,
        })
        .unwrap()
}

fn held(world: &World, id: PersonId, name: &str) -> u32 {
    let sheet = world.person(id).unwrap().sheet.as_ref().unwrap();
    let pack = sheet.inventory.iter().filter(|i| i.name == name);
    pack.map(|i| i.count).sum()
}

#[test]
fn a_robbery_takes_trade_goods_but_not_food_or_story_items() {
    let mut letter = goods("cloak", 1);
    letter.name = "Sealed Letter".to_string();
    letter.story = true;
    let ration = goods("ration", 2);
    assert_ne!(ration.item_type, ItemType::Goods);
    let food = ration.name.clone();
    let (mut world, jhonnohj) = jhonnohj_beaten(vec![goods("furs", 3), letter, ration]);
    let player = world.player_id().unwrap();
    let had = held(&world, player, "Furs");
    let left = held(&world, jhonnohj, &food);
    let worn = world
        .person(jhonnohj)
        .unwrap()
        .sheet
        .as_ref()
        .unwrap()
        .equipped
        .clone();

    let events = rob(&mut world);
    let robbed = events
        .iter()
        .find(|e| matches!(e, Event::Robbed { .. }))
        .expect("he is robbed");
    assert!(event_line(&world, robbed).contains("Furs ×3"));
    assert_eq!(held(&world, jhonnohj, "Furs"), 0);
    assert_eq!(held(&world, player, "Furs"), had + 3);
    assert_eq!(held(&world, jhonnohj, "Sealed Letter"), 1);
    assert_eq!(held(&world, jhonnohj, &food), left);
    let sheet = world.person(jhonnohj).unwrap().sheet.as_ref().unwrap();
    assert_eq!(sheet.equipped, worn);
}

#[test]
fn a_robber_leaves_the_last_horse() {
    let (mut world, jhonnohj) = jhonnohj_beaten(Vec::new());
    for name in ["Ash", "Bay", "Cole"] {
        let horse = MobId::new(HORSE);
        world.animals.push(Animal {
            name: name.to_string(),
            condition: AnimalCondition::fresh(mob(&horse).unwrap()),
            mob: horse,
            owner: jhonnohj,
        });
    }
    let events = rob(&mut world);
    assert!(events.iter().any(|e| matches!(
        e,
        Event::Robbed { horses, .. } if *horses == ["Bay", "Cole"]
    )));
    let owner = |name: &str| world.animals.iter().find(|a| a.name == name).unwrap().owner;
    assert_eq!(owner("Ash"), jhonnohj);
    assert!(world.party_animals(HORSE).any(|a| a.name == "Bay"));
    assert!(world.party_animals(HORSE).any(|a| a.name == "Cole"));
}
