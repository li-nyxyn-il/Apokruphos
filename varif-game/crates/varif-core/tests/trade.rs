//! Buying and selling (plan track Q1; Notion, "Merchants and Trade
//! (Design)"): prices, stalls that refill, and deals that are refused.

use std::collections::BTreeMap;
use varif_core::sandbox::stand_before;
use varif_core::text::event_line;
use varif_core::{
    asking_price, load_world_with, paying_price, regard_percent, trade_book, Command, CommandError,
    Date, Event, Item, ItemType, Offer, PersonId, PlacePrice, Replay, Role, ShutWhy, Stall, World,
    DEAL_MINUTES, REFILL_DAYS,
};

mod common;

fn world() -> World {
    let factions = include_str!("../../../data/factions.ron");
    load_world_with(common::FIRST_LEG, Some(factions), &common::people()).unwrap()
}

fn person(world: &World, key: &str) -> PersonId {
    let index = world.people.iter().position(|p| p.key == key);
    PersonId(index.unwrap_or_else(|| panic!("no person {key}")) as u32)
}

/// The party beside the merchant `key` at ten on the first Arden of the
/// year, when every stall is open, with `coins` copper.
fn at_stall(key: &str, copper: u32) -> (World, PersonId) {
    let mut world = world();
    world.hour = 10;
    let id = person(&world, key);
    stand_before(&mut world, id);
    set_attitude(&mut world, id, 50);
    let sheet = player(&mut world);
    sheet
        .inventory
        .retain(|item| item.item_type.coin_value().is_none());
    sheet.carry(Item::supply(ItemType::Copper, copper));
    (world, id)
}

fn player(world: &mut World) -> &mut varif_core::Character {
    let id = world.player_id().unwrap();
    world.people[id.index()].sheet.as_mut().unwrap()
}

fn set_attitude(world: &mut World, id: PersonId, attitude: u32) {
    let sheet = world.people[id.index()].sheet.as_mut().unwrap();
    sheet.role = Role::Npc {
        follower: false,
        attitude,
    };
}

fn goods(list: &[(&str, u32)]) -> BTreeMap<String, u32> {
    list.iter().map(|(k, n)| (k.to_string(), *n)).collect()
}

fn deal(person: PersonId, buy: &[(&str, u32)], sell: &[(&str, u32)]) -> Command {
    Command::Trade {
        person,
        buy: goods(buy),
        sell: goods(sell),
    }
}

/// `count` of the good `key`, as a merchant would hand it over.
fn item(key: &str, count: u32) -> Item {
    let mut item = trade_book().good(key).unwrap().item.clone();
    item.count = count;
    item
}

fn left(world: &World, id: PersonId, good: &str) -> u32 {
    let view = world.trade_view(id).unwrap();
    view.wares.iter().find(|w| w.good == good).unwrap().left
}

fn price(world: &World, id: PersonId, good: &str) -> u32 {
    let view = world.trade_view(id).unwrap();
    view.wares.iter().find(|w| w.good == good).unwrap().price
}

#[test]
fn the_real_trade_data_has_no_problems() {
    assert_eq!(trade_book().problems(&world()), Vec::<String>::new());
}

/// Base times place times regard, up for the buyer and down for the seller.
#[test]
fn prices_follow_the_place_and_the_merchants_regard() {
    use PlacePrice::{Cheap, Dear, Usual};
    assert_eq!([0, 50, 100].map(regard_percent), [110, 100, 90]);
    for (base, place, regard, asks, pays) in [
        (8, Usual, 50, 8, 4),
        (8, Cheap, 50, 6, 3),
        (8, Dear, 50, 12, 6),
        (200, Usual, 100, 180, 110),
        (200, Usual, 0, 220, 90),
        (2, Cheap, 50, 2, 0),
        (1, Dear, 50, 2, 0),
        (1, Cheap, 100, 1, 0),
        (u32::MAX, Dear, 0, u32::MAX, 2_899_102_924),
    ] {
        assert_eq!(asking_price(base, place, regard), asks, "{base} {place:?}");
        assert_eq!(paying_price(base, place, regard), pays, "{base} {place:?}");
    }
}

/// Bought anywhere and sold anywhere, nothing gains at neutral regard.
#[test]
fn no_round_trip_between_two_merchants_makes_money() {
    let book = trade_book();
    let world = world();
    let places: Vec<&str> = world.places.iter().map(|p| p.key.as_str()).collect();
    for good in &book.goods {
        let base = good.base_price();
        let cheapest = places
            .iter()
            .map(|p| asking_price(base, book.place_price(p, &good.key), 50))
            .min();
        let dearest = places
            .iter()
            .map(|p| paying_price(base, book.place_price(p, &good.key), 50))
            .max();
        assert!(dearest <= cheapest, "{}", good.key);
    }
}

#[test]
fn a_deal_moves_goods_coins_and_a_quarter_of_an_hour() {
    let (mut world, ishvael) = at_stall("ishvael", 30);
    player(&mut world).carry(item("salt", 4));
    let before = world.trade_view(ishvael).unwrap();
    let (salt, peppers) = (
        left(&world, ishvael, "salt"),
        left(&world, ishvael, "peppers"),
    );
    // Standing at neutral regard is not a given: the faction has a say too.
    let asks = price(&world, ishvael, "peppers");
    let pays = before
        .pack
        .iter()
        .find_map(|line| match &line.offer {
            Offer::Pays { good, price } if good == "salt" => Some(*price),
            _ => None,
        })
        .unwrap();
    assert_eq!(pays, 1);

    let events = world
        .apply(deal(ishvael, &[("peppers", 2)], &[("salt", 3)]))
        .unwrap();
    let paid = 2 * asks - 3 * pays;
    assert_eq!(
        events[0],
        Event::Traded {
            person: ishvael,
            bought: vec![("peppers".into(), 2)],
            sold: vec![("salt".into(), 3)],
            paid,
            earned: 0,
        }
    );
    assert_eq!(world.party_purse(), 30 - paid);
    assert_eq!(player(&mut world).holding_goods("Dried Peppers"), 2);
    assert_eq!(player(&mut world).holding_goods("Salt"), 1);
    assert_eq!(left(&world, ishvael, "peppers"), peppers - 2);
    assert_eq!(left(&world, ishvael, "salt"), salt + 3);
    let after = world.trade_view(ishvael).unwrap();
    assert_eq!(after.merchant_purse, before.merchant_purse + paid);
    assert_eq!((world.hour, world.minute), (10, DEAL_MINUTES));
    assert!(event_line(&world, &events[0]).contains("measure of salt ×3 for dried peppers ×2"));
}

#[test]
fn a_ration_from_a_stall_is_food_that_heals_in_camp() {
    let (mut world, ishvael) = at_stall("ishvael", 30);
    player(&mut world)
        .inventory
        .retain(|item| item.item_type != ItemType::Food);
    world.apply(deal(ishvael, &[("ration", 2)], &[])).unwrap();
    let sheet = player(&mut world);
    assert_eq!(sheet.holding(ItemType::Food), 2);
    let food = sheet
        .inventory
        .iter()
        .find(|item| item.item_type == ItemType::Food);
    assert_eq!(food.unwrap().effects.len(), 1);
}

#[test]
fn a_followers_pack_sells_after_the_players() {
    let (mut world, ishvael) = at_stall("ishvael", 1);
    player(&mut world).carry(item("peppers", 1));
    let donold = person(&world, "donold");
    let pack = world.people[donold.index()].sheet.as_mut().unwrap();
    pack.carry(item("peppers", 3));
    world.apply(deal(ishvael, &[], &[("peppers", 2)])).unwrap();
    assert_eq!(player(&mut world).holding_goods("Dried Peppers"), 0);
    let pack = world.people[donold.index()].sheet.as_ref().unwrap();
    assert_eq!(pack.holding_goods("Dried Peppers"), 2);
}

#[test]
fn a_friend_gets_a_better_price_both_ways() {
    let (mut world, syla) = at_stall("syla", 1_000);
    player(&mut world).carry(item("timber", 1));
    let prices = |world: &World| {
        let view = world.trade_view(syla).unwrap();
        let pays = view.pack.iter().find_map(|line| match &line.offer {
            Offer::Pays { good, price } if good == "timber" => Some(*price),
            _ => None,
        });
        (price(world, syla, "timber"), pays.unwrap())
    };
    set_attitude(&mut world, syla, 25);
    let cold = prices(&world);
    set_attitude(&mut world, syla, 100);
    let warm = prices(&world);
    assert!(warm.0 < cold.0, "{warm:?} {cold:?}");
    assert!(warm.1 > cold.1, "{warm:?} {cold:?}");
}

/// Every reason a deal can fail, and nothing moves when it does.
#[test]
fn a_refused_deal_changes_nothing() {
    let (mut world, ishvael) = at_stall("ishvael", 5);
    let sheet = player(&mut world);
    sheet.carry(item("peppers", 200));
    sheet.carry(item("furs", 1));
    let mut letter = Item::goods("Salt", 1);
    letter.story = true;
    sheet.carry(letter);
    let haskel = person(&world, "haskel");
    let refused = [
        (deal(ishvael, &[], &[]), CommandError::EmptyDeal),
        (deal(ishvael, &[("salt", 0)], &[]), CommandError::EmptyDeal),
        (
            deal(ishvael, &[("gems", 1)], &[]),
            CommandError::UnknownGood("gems".into()),
        ),
        (
            deal(ishvael, &[], &[("furs", 1)]),
            CommandError::NotDealtIn {
                person: ishvael,
                good: "furs".into(),
            },
        ),
        (
            deal(ishvael, &[("salt", 13)], &[]),
            CommandError::NotEnoughStock {
                good: "salt".into(),
                left: 12,
            },
        ),
        // The only salt in the pack has a part in a story.
        (
            deal(ishvael, &[], &[("salt", 1)]),
            CommandError::NotCarrying("Measure of salt".into()),
        ),
        (
            deal(ishvael, &[], &[("ration", 1)]),
            CommandError::NotWorthACopper("ration".into()),
        ),
        (
            deal(ishvael, &[], &[("peppers", 200)]),
            CommandError::MerchantCannotPay {
                person: ishvael,
                copper: 200,
            },
        ),
        (
            deal(haskel, &[("salt", 1)], &[]),
            CommandError::NotAMerchant(haskel),
        ),
        (
            deal(person(&world, "syla"), &[("salt", 1)], &[]),
            CommandError::NotHere,
        ),
    ];
    let before = world.clone();
    for (command, error) in refused {
        assert_eq!(world.apply(command.clone()), Err(error), "{command:?}");
        assert_eq!(world, before, "{command:?}");
    }
    let error = world.apply(deal(ishvael, &[("salt", 12)], &[]));
    assert!(matches!(error, Err(CommandError::PriceTooHigh { .. })));
    assert_eq!(world, before);
}

#[test]
fn a_story_item_is_shown_as_not_for_sale() {
    let (mut world, ishvael) = at_stall("ishvael", 5);
    let mut letter = Item::goods("Salt", 1);
    letter.story = true;
    player(&mut world).carry(letter);
    let view = world.trade_view(ishvael).unwrap();
    let offer = |name: &str| {
        let line = view.pack.iter().find(|line| line.name == name);
        line.map(|line| line.offer.clone())
    };
    assert_eq!(offer("Salt"), Some(Offer::NotForSale));
    assert_eq!(offer("Trail Shoes"), Some(Offer::DoesNotDealIn));
    assert_eq!(offer("Food"), Some(Offer::NotWorthACopper));
    assert_eq!(offer("Copper"), None);
}

#[test]
fn stalls_are_shut_at_night_and_on_seldyn_in_maphlia_only() {
    let shut = |world: &World, id| match world.trade_view(id) {
        Err(CommandError::StallShut { why, .. }) => Some(why),
        Ok(_) => None,
        Err(other) => panic!("{other}"),
    };
    // Syla keeps no schedule, so she stands in the market all night.
    let (mut world, syla) = at_stall("syla", 5);
    for (hour, why) in [
        (5, Some(ShutWhy::Night)),
        (6, None),
        (19, None),
        (20, Some(ShutWhy::Night)),
    ] {
        world.hour = hour;
        assert_eq!(shut(&world, syla), why, "{hour}");
    }
    world.hour = 10;
    world.date = Date::new(192, 1, 5).unwrap();
    assert_eq!(world.date.weekday_name(), "Seldyn");
    assert_eq!(shut(&world, syla), None);

    let (mut world, landyn) = at_stall("merchant-maphlia-landyn", 5);
    assert_eq!(shut(&world, landyn), None);
    world.date = Date::new(192, 1, 5).unwrap();
    stand_before(&mut world, landyn);
    assert_eq!(shut(&world, landyn), Some(ShutWhy::RestDay));

    // On Bhurden Ishvael is on the barge, not at the stall.
    let (mut world, ishvael) = at_stall("ishvael", 5);
    world.date = Date::new(192, 1, 2).unwrap();
    stand_before(&mut world, ishvael);
    assert_eq!(shut(&world, ishvael), Some(ShutWhy::AwayFromStall));
}

#[test]
fn someone_too_hostile_to_talk_will_not_trade() {
    let (mut world, ishvael) = at_stall("ishvael", 5);
    set_attitude(&mut world, ishvael, 0);
    assert_eq!(
        world.trade_view(ishvael),
        Err(CommandError::WillNotTrade(ishvael))
    );
}

/// The number of the "Show me what you have" choice, if they are offered it.
fn wares_line(world: &World, id: PersonId) -> Option<usize> {
    world
        .dialogue_options(id)
        .iter()
        .position(|option| option.text == "Show me what you have.")
}

/// Every merchant can be asked to trade, and nobody else can.
#[test]
fn merchants_and_only_merchants_offer_to_show_their_wares() {
    let world = world();
    for (index, person) in world.people.iter().enumerate() {
        if person.is_player() {
            continue;
        }
        let trades = trade_book().merchant(&person.key).is_some();
        let offers = wares_line(&world, PersonId(index as u32)).is_some();
        assert_eq!(offers, trades, "{}", person.key);
    }
}

/// Asking opens the trade and keeps the talk open. While it is open a deal
/// can be struck with them and nobody else, and things can be left behind.
#[test]
fn a_deal_is_struck_while_talking_to_the_merchant() {
    let (mut world, ishvael) = at_stall("ishvael", 30);
    player(&mut world).carry(item("staff", 1));
    world.apply(Command::Interact { person: ishvael }).unwrap();
    let line = wares_line(&world, ishvael).unwrap();
    let events = world.apply(Command::Say { line }).unwrap();
    assert!(events.contains(&Event::WaresShown { person: ishvael }));
    assert_eq!(world.conversation, Some(ishvael));

    world.apply(deal(ishvael, &[("salt", 1)], &[])).unwrap();
    let staff = Command::Drop {
        item: "Trail Staff".into(),
        count: 1,
    };
    world.apply(staff).unwrap();
    assert_eq!(world.conversation, Some(ishvael));
    assert!(wares_line(&world, ishvael).is_some());

    let syla = person(&world, "syla");
    assert_eq!(
        world.apply(deal(syla, &[("salt", 1)], &[])),
        Err(CommandError::InConversation)
    );
}

#[test]
fn a_merchant_says_why_the_stall_is_shut() {
    let night = |world: &mut World| world.hour = 21;
    let seldyn = |world: &mut World| world.date = Date::new(192, 1, 5).unwrap();
    type Change = fn(&mut World);
    for (key, change, why, words) in [
        ("syla", night as Change, ShutWhy::Night, "until morning"),
        (
            "merchant-maphlia-landyn",
            seldyn as Change,
            ShutWhy::RestDay,
            "day of rest",
        ),
    ] {
        let (mut world, id) = at_stall(key, 5);
        change(&mut world);
        stand_before(&mut world, id);
        world.apply(Command::Interact { person: id }).unwrap();
        let line = wares_line(&world, id).unwrap();
        let events = world.apply(Command::Say { line }).unwrap();
        let shut = Event::StallShut { person: id, why };
        assert!(events.contains(&shut), "{key}: {events:?}");
        assert!(event_line(&world, &shut).contains(words));
        assert_eq!(world.conversation, Some(id));
    }
}

/// Stacks of one thing across the party are one line, and coins are left out.
#[test]
fn the_party_s_pack_lists_each_thing_once_with_its_weight() {
    let mut world = world();
    let sheet = player(&mut world);
    sheet.inventory.clear();
    sheet.carry(Item::supply(ItemType::Copper, 9));
    sheet.carry(item("metal", 2));
    let mut token = item("metal", 1);
    token.story = true;
    sheet.carry(token);
    let pack: Vec<_> = world
        .party_pack()
        .into_iter()
        .map(|line| (line.name, line.count, line.load, line.story))
        .collect();
    assert_eq!(
        pack,
        [
            ("Metal Bar".to_string(), 2, 20, false),
            ("Metal Bar".to_string(), 1, 0, true),
            // What Donold set out with.
            ("Food".to_string(), 5, 5, false),
            ("Water".to_string(), 5, 5, false),
        ]
    );
}

/// A tenth a day, the same whether the clock moves a day at a time, all at
/// once, or with a deal every day, and even for a stall that keeps few.
#[test]
fn an_empty_stall_refills_in_ten_days_however_the_clock_jumps() {
    let merchant = trade_book().merchant("syla").unwrap();
    let full = Stall::full(merchant, 100);
    let mut empty = full.clone();
    empty.purse = 0;
    empty.stock.values_mut().for_each(|held| *held = 0);
    let ten = 100 + u64::from(REFILL_DAYS);
    assert_ne!(empty.on(merchant, ten - 1).left("timber"), 2);
    let mut daily = empty.clone();
    for day in 101..=ten {
        daily = daily.on(merchant, day);
        assert_eq!(daily, empty.on(merchant, day));
    }
    assert_eq!(daily, full.on(merchant, ten));
    assert_eq!(full.on(merchant, 4_000), empty.on(merchant, 4_000));
    assert_eq!(empty.on(merchant, 105).copper(), 100);
}

/// What the party sells is sold on, so a stall comes back down to full.
#[test]
fn what_a_stall_has_over_goes_in_time() {
    let merchant = trade_book().merchant("syla").unwrap();
    let mut stall = Stall::full(merchant, 100);
    // Two more timber than usual, and three staves she does not keep.
    stall.stock.insert("timber".into(), 40);
    stall.stock.insert("staff".into(), 30);
    assert_eq!(stall.on(merchant, 101).left("staff"), 2);
    let later = stall.on(merchant, 103);
    assert_eq!((later.left("staff"), later.left("timber")), (0, 2));
}

#[test]
fn a_replay_and_a_save_keep_the_stalls_and_an_old_save_has_them_full() {
    let (mut world, ishvael) = at_stall("ishvael", 100);
    let mut replay = Replay::new(&world);
    for _ in 0..2 {
        replay
            .apply(&mut world, deal(ishvael, &[("salt", 5)], &[]))
            .unwrap();
    }
    let replay = Replay::from_ron(&replay.to_ron().unwrap()).unwrap();
    assert_eq!(replay.replay().unwrap(), world);
    let saved = world.to_ron().unwrap();
    assert_eq!(World::from_ron(&saved).unwrap(), world);
    assert_eq!(left(&world, ishvael, "salt"), 2);

    // A save from before there was trade says nothing of stalls or stories.
    // The travel map, itself a story item, came later still.
    let (mut fresh, ishvael) = at_stall("ishvael", 100);
    for sheet in fresh.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.inventory.retain(|item| !item.story);
    }
    let text = fresh.to_ron().unwrap();
    assert!(!text.contains("stalls:") && !text.contains(" story:"));
    let old = World::from_ron(&text).unwrap();
    assert_eq!(left(&old, ishvael, "salt"), 12);
}

/// A Star Chart can be bought at a market, for about forty copper.
#[test]
fn a_market_sells_a_star_chart() {
    let (mut world, syla) = at_stall("syla", 200);
    assert_eq!(left(&world, syla, "star-chart"), 1);
    let price = price(&world, syla, "star-chart");
    assert!((30..=60).contains(&price), "{price}");
    assert!(!world.carries_star_chart());
    world.apply(deal(syla, &[("star-chart", 1)], &[])).unwrap();
    assert!(world.carries_star_chart());
    assert_eq!(world.party_purse(), 200 - price);
}

/// A worn weapon brings its share of the price, and the most worn goes first.
#[test]
fn a_worn_weapon_brings_less() {
    let (mut world, syla) = at_stall("syla", 0);
    let sword = item("sword", 1);
    let full = sword.durability;
    let offer = |world: &World| {
        let view = world.trade_view(syla).unwrap();
        let line = view.pack.into_iter().find(|line| line.name == "Sword");
        line.unwrap().offer
    };
    for (left, wanted) in [
        (vec![full], Some(80)),
        (vec![full / 2], Some(40)),
        (vec![0], None),
        (vec![full, full / 4], Some(20)),
    ] {
        let sheet = player(&mut world);
        sheet.inventory.retain(|item| item.name != "Sword");
        for durability in left {
            sheet.carry(Item {
                durability,
                ..sword.clone()
            });
        }
        let pays = match offer(&world) {
            Offer::Pays { price, .. } => Some(price),
            Offer::NotWorthACopper => None,
            other => panic!("{other:?}"),
        };
        assert_eq!(pays, wanted);
    }
    world.apply(deal(syla, &[], &[("sword", 1)])).unwrap();
    assert_eq!(world.party_purse(), 20);
    let mut kept = player(&mut world).inventory.iter();
    assert_eq!(kept.find(|i| i.name == "Sword").unwrap().durability, full);
}
