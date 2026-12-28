//! The coin ladder: what each coin is worth, the party's purse, paying with
//! change, and robbery (Notion, "Currency and Coin Ladder").

use varif_core::combat::{ActorKey, Fate};
use varif_core::text::{coins_text, event_line};
use varif_core::{
    load_world, time_on_foot, Command, CommandError, DebugCommand, Event, GameMinutes, Item,
    ItemType, PersonId, World,
};

mod common;
use common::FIRST_LEG;

fn person(world: &World, key: &str) -> PersonId {
    let index = world.people.iter().position(|p| p.key == key);
    PersonId(index.expect("the person should exist") as u32)
}

fn holding(world: &World, key: &str, coin: ItemType) -> u32 {
    let id = person(world, key);
    world.people[id.index()]
        .sheet
        .as_ref()
        .unwrap()
        .holding(coin)
}

/// Takes the coins `key` carries and gives them `coins` instead.
fn set_coins(world: &mut World, key: &str, coins: &[(ItemType, u32)]) {
    let id = person(world, key);
    let sheet = world.people[id.index()].sheet.as_mut().unwrap();
    sheet
        .inventory
        .retain(|item| item.item_type.coin_value().is_none());
    for (coin, count) in coins {
        sheet.carry(Item::supply(*coin, *count));
    }
}

/// The party at the inn of Sthepenhall, with `coins` in the player's pack.
fn at_the_inn(coins: &[(ItemType, u32)]) -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    let inn = world.place(world.party_at).unwrap().find_site("inn");
    world.apply(Command::Walk { to: inn.unwrap() }).unwrap();
    set_coins(&mut world, "pylgrym", coins);
    world
}

#[test]
fn each_coin_is_worth_its_rung_of_the_ladder() {
    let worth = ItemType::ALL.map(|kind| (kind.label(), kind.coin_value()));
    assert_eq!(
        worth,
        [
            ("Food", None),
            ("Water", None),
            ("Wood", None),
            ("Copper", Some(1)),
            ("Silver", Some(20)),
            ("Gold", Some(200)),
            ("White gold", Some(1_600)),
            ("Goods", None),
        ]
    );
    assert_eq!(Item::supply(ItemType::Gold, 3).value, 200);
    assert_eq!(Item::supply(ItemType::Food, 3).value, 1);
}

#[test]
fn a_silver_pays_for_an_inn_and_leaves_fifteen_copper() {
    let mut world = at_the_inn(&[(ItemType::Silver, 1)]);
    let events = world.apply(Command::Sleep).unwrap();
    assert!(matches!(events[0], Event::Slept { copper: 5, .. }));
    assert_eq!(holding(&world, "pylgrym", ItemType::Silver), 0);
    assert_eq!(holding(&world, "pylgrym", ItemType::Copper), 15);
}

#[test]
fn a_purse_of_four_copper_is_refused_and_unchanged() {
    let mut world = at_the_inn(&[(ItemType::Copper, 4)]);
    let before = world.clone();
    assert_eq!(world.apply(Command::Sleep), Err(CommandError::CannotAfford));
    assert_eq!(world, before);
}

#[test]
fn the_purse_adds_up_every_coin_of_the_party_and_nobody_else() {
    let mut world = at_the_inn(&[(ItemType::Copper, 3), (ItemType::Silver, 2)]);
    set_coins(&mut world, "donold", &[(ItemType::WhiteGold, 1)]);
    set_coins(&mut world, "jhonnohj", &[(ItemType::Gold, 9)]);
    assert_eq!(world.party_purse(), 1_643);
}

#[test]
fn a_purse_past_the_top_of_a_u32_stops_there() {
    let mut world = at_the_inn(&[
        (ItemType::Copper, u32::MAX),
        (ItemType::WhiteGold, u32::MAX),
    ]);
    assert_eq!(world.party_purse(), u32::MAX);
    world.apply(Command::Sleep).unwrap();
    assert_eq!(holding(&world, "pylgrym", ItemType::Copper), u32::MAX - 5);
}

#[test]
fn robbery_takes_every_coin_and_reports_the_full_value() {
    let mut world = load_world(FIRST_LEG).unwrap();
    for stop in ["falls", "yhlgrym"] {
        let to = world.find_place(stop).unwrap();
        while world.party_at != to || world.journey.is_some() {
            let left = world.journey.map(|journey| journey.left());
            let left =
                left.unwrap_or_else(|| world.road_between(world.party_at, to).unwrap().length);
            let time = time_on_foot(left).min(GameMinutes::from_hours(8));
            world.apply(Command::Travel { to, time }).unwrap();
        }
    }
    let jhonnohj = person(&world, "jhonnohj");
    let site = world.person(jhonnohj).unwrap().site.unwrap();
    if world.party_site != Some(site) {
        world.apply(Command::Walk { to: site }).unwrap();
    }
    world.people[jhonnohj.index()]
        .sheet
        .as_mut()
        .unwrap()
        .health = 1;
    world
        .apply(Command::BeginFight { person: jhonnohj })
        .unwrap();
    world.apply(Command::AutoResolve).unwrap();
    set_coins(&mut world, "pylgrym", &[(ItemType::Copper, 10)]);
    // So many coppers that taking them one at a time would never end.
    let loot = [
        (ItemType::Copper, 2_000_000_000),
        (ItemType::Silver, 3),
        (ItemType::Gold, 2),
        (ItemType::WhiteGold, 1),
    ];
    set_coins(&mut world, "jhonnohj", &loot);

    let events = world
        .apply(Command::ChooseFate {
            fighter: ActorKey::person("jhonnohj"),
            fate: Fate::Rob,
        })
        .unwrap();
    let robbed = Event::Robbed {
        person: jhonnohj,
        by: world.player_id(),
        copper: 2_000_002_060,
        goods: Vec::new(),
        horses: Vec::new(),
    };
    assert!(events.contains(&robbed), "{events:?}");
    for (coin, count) in loot {
        assert_eq!(holding(&world, "jhonnohj", coin), 0);
        let had = if coin == ItemType::Copper { 10 } else { 0 };
        assert_eq!(holding(&world, "pylgrym", coin), count + had);
    }
}

#[test]
fn coins_read_as_the_fewest_coins_from_the_top_down() {
    assert_eq!(coins_text(0), "0 copper");
    assert_eq!(coins_text(5), "5 copper");
    assert_eq!(coins_text(20), "1 silver");
    assert_eq!(coins_text(205), "1 gold and 5 copper");
    assert_eq!(coins_text(465), "2 gold, 3 silver and 5 copper");
    assert_eq!(
        coins_text(1_821),
        "1 white gold, 1 gold, 1 silver and 1 copper"
    );
}

#[test]
fn a_robbery_is_told_in_coins() {
    let world = load_world(FIRST_LEG).unwrap();
    let event = Event::Robbed {
        person: person(&world, "jhonnohj"),
        by: None,
        copper: 465,
        goods: Vec::new(),
        horses: Vec::new(),
    };
    assert_eq!(
        event_line(&world, &event),
        "Kraiark Jhonnohj is robbed of 2 gold, 3 silver and 5 copper."
    );
}

#[test]
fn a_save_from_before_the_ladder_loads_and_new_coins_save() {
    let mut world = load_world(FIRST_LEG).unwrap();
    // With only copper in it, a save is what the game wrote before.
    let old = world.to_ron().unwrap();
    assert!(old.contains("Copper") && !old.contains("Silver"));
    assert_eq!(World::from_ron(&old).unwrap().party_purse(), 10);

    set_coins(
        &mut world,
        "pylgrym",
        &[(ItemType::Silver, 1), (ItemType::WhiteGold, 2)],
    );
    let loaded = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(loaded, world);
    assert_eq!(loaded.party_purse(), 3_220);
}

#[test]
fn the_dev_menu_takes_coins_by_their_label() {
    let mut world = at_the_inn(&[(ItemType::WhiteGold, 3)]);
    // An editor can name a stack anything; the type is what counts.
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    for item in &mut sheet.inventory {
        if item.item_type == ItemType::WhiteGold {
            item.name = "Saber gilt".into();
        }
    }
    world
        .apply(Command::Debug(DebugCommand::TakeItem {
            person: player,
            name: "White gold".into(),
            count: 2,
        }))
        .unwrap();
    assert_eq!(holding(&world, "pylgrym", ItemType::WhiteGold), 1);
}

#[test]
fn the_starting_gear_has_the_ladder_prices() {
    let world = load_world(FIRST_LEG).unwrap();
    let player = world.player().unwrap().sheet.as_ref().unwrap();
    for item in &player.inventory {
        let price = match item.name.as_str() {
            "Trail Coat" | "Trail Robes" => 60,
            name if name.starts_with("Trail ") => 20,
            // The travel map, which no merchant takes.
            _ if item.story => 0,
            _ => 1,
        };
        assert_eq!(item.value, price, "{}", item.name);
    }
}
