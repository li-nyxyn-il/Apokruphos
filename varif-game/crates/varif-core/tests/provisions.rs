//! What the company eats, burns and sleeps under (plan track T4).

mod common;
use common::FIRST_LEG;
use varif_core::{
    load_world, map_item, trade_book, Command, CommandError, DebugCommand, Event, GameMinutes,
    Item, ItemType, Night, PersonId, Portion, SiteKind, TravelMode, World, MAP_ITEM, OX,
    STAR_CHART, TENT, WAGON_OXEN,
};

/// The first leg with `people` in the company, those past Donold like him, in
/// Sthepenhall, and nobody on the road to trouble them.
fn company_of(people: usize) -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    let donold = world.person_by_key("donold").unwrap();
    world.people[donold.index()].in_party = people > 1;
    while world.party_ids().len() < people {
        let mut friend = world.person(donold).unwrap().clone();
        friend.key = format!("friend{}", world.people.len());
        world.people.push(friend);
    }
    assert_eq!(world.party_ids().len(), people);
    world
}

fn provision(world: &mut World, days: u32) {
    let command = DebugCommand::Provision { days };
    world.apply(Command::Debug(command)).unwrap();
}

fn empty_packs(world: &mut World) {
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.inventory.clear();
    }
}

fn give(world: &mut World, item: Item) {
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    sheet.carry(item);
}

fn holding(world: &World, kind: ItemType) -> u32 {
    let sheets = world.party().filter_map(|p| p.sheet.as_ref());
    sheets.map(|sheet| sheet.holding(kind)).sum()
}

fn set_out(world: &mut World) -> Result<Vec<Event>, CommandError> {
    let to = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(1);
    world.apply(Command::Travel { to, time })
}

fn sleep(world: &mut World) -> Night {
    if !world.camped {
        world.apply(Command::MakeCamp).unwrap();
    }
    let events = world.apply(Command::Rest).unwrap();
    let night = events.iter().find_map(|event| match event {
        Event::Rested { night, .. } => Some(*night),
        _ => None,
    });
    night.expect("they slept")
}

fn tire(world: &mut World) {
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.fatigue = 60;
    }
}

fn fatigue(world: &World, id: PersonId) -> u32 {
    world.person(id).unwrap().sheet.as_ref().unwrap().fatigue
}

#[test]
fn a_night_takes_a_ration_and_water_for_each_and_wood_for_each_fire() {
    for (people, fires) in [(1, 1), (2, 1), (8, 1), (9, 2), (20, 3)] {
        let mut world = company_of(people as usize);
        provision(&mut world, 3);
        set_out(&mut world).unwrap();
        let night = sleep(&mut world);
        assert!(common::lacked_nothing(&night), "{people}: {night:?}");
        assert_eq!(holding(&world, ItemType::Food), 2 * people);
        assert_eq!(holding(&world, ItemType::Water), 2 * people);
        assert_eq!(holding(&world, ItemType::Wood), 2 * fires);
    }
}

/// The screen says how many nights nobody goes without, and then somebody
/// does.
#[test]
fn the_days_shown_are_the_nights_they_last() {
    let mut world = company_of(5);
    provision(&mut world, 3);
    give(&mut world, Item::supply(ItemType::Food, 4));
    set_out(&mut world).unwrap();
    for left in (1..=3).rev() {
        let stores = world.stores();
        assert_eq!((stores.food_days, stores.water_days), (left, left));
        assert_eq!(stores.fire_nights, left);
        assert!(common::lacked_nothing(&sleep(&mut world)));
    }
    let lines = world.stores().lines();
    assert_eq!(
        lines,
        ["Food for 0 days. Water for 0 days. Wood for 0 nights."]
    );
    let night = sleep(&mut world);
    assert_eq!(night.food, Portion { had: 4, need: 5 });
    assert_eq!(night.water, Portion { had: 0, need: 5 });
}

#[test]
fn what_is_short_is_shared_out() {
    let mut world = company_of(4);
    empty_packs(&mut world);
    provision(&mut world, 1);
    let mut half = world.clone();
    let player = half.player_id().unwrap();
    let sheet = half.people[player.index()].sheet.as_mut().unwrap();
    sheet.take(ItemType::Water, 2);
    set_out(&mut half).unwrap();
    // The meal heals ten, those worst hurt first, and no more than there are.
    for id in half.party_ids() {
        half.people[id.index()].sheet.as_mut().unwrap().health = 50;
    }
    let night = sleep(&mut half);
    assert_eq!(night.water, Portion { had: 2, need: 4 });
    for person in half.party() {
        // Ten from the meal, and three of the five that no water would cost.
        assert_eq!(person.sheet.as_ref().unwrap().health, 57);
    }
}

#[test]
fn a_captive_eats_too() {
    let mut world = company_of(2);
    set_out(&mut world).unwrap();
    let person = world.person_by_key("jhonnohj").unwrap();
    let take = DebugCommand::TakeCaptive { person };
    world.apply(Command::Debug(take)).unwrap();
    provision(&mut world, 1);
    assert_eq!(world.stores().people, 3);
    assert_eq!(sleep(&mut world).food, Portion { had: 3, need: 3 });
}

#[test]
fn without_tents_a_night_gives_half_the_rest() {
    let rested = |people, tents: u32| {
        let mut world = company_of(people);
        empty_packs(&mut world);
        provision(&mut world, 1);
        let player = world.player_id().unwrap();
        let sheet = world.people[player.index()].sheet.as_mut().unwrap();
        for item in &mut sheet.inventory {
            if item.name == "Tent" {
                item.count = tents;
            }
        }
        sheet.inventory.retain(|item| item.count > 0);
        set_out(&mut world).unwrap();
        tire(&mut world);
        let night = sleep(&mut world);
        (night.shelter, fatigue(&world, player) - 60)
    };
    assert_eq!(rested(2, 0), (Portion::default(), 5), "bedrolls will do");
    assert_eq!(rested(6, 3), (Portion { had: 6, need: 6 }, 5));
    assert_eq!(rested(6, 1), (Portion { had: 2, need: 6 }, 3));
    assert_eq!(rested(6, 0), (Portion { had: 0, need: 6 }, 2));
}

/// Anyone may come without a seat in a wagon, but each past the five costs
/// twice the food and water of the one before (Casimir, 30 Dec 2026).
#[test]
fn followers_without_a_seat_cost_twice_the_one_before() {
    for (people, eats) in [(6, 6), (7, 8), (8, 12)] {
        let mut world = company_of(people);
        set_out(&mut world).unwrap();
        empty_packs(&mut world);
        give(&mut world, Item::supply(ItemType::Food, 2 * eats));
        give(&mut world, Item::supply(ItemType::Water, 2 * eats));
        let stores = world.stores();
        assert_eq!((stores.seatless, stores.rations), (people as u32 - 6, eats));
        assert_eq!((stores.food_days, stores.water_days), (2, 2));
        assert_eq!(
            sleep(&mut world).food,
            Portion {
                had: eats,
                need: eats
            }
        );
        assert_eq!(holding(&world, ItemType::Water), eats);
        let said = stores.lines().join(" ");
        assert_eq!(said.contains("no seat in a wagon"), people > 6, "{said}");
    }
    // A wagon seats twelve, whether it is on the move or stands by.
    let mut world = company_of(19);
    provision(&mut world, 1);
    assert_eq!((world.wagons_driven(), world.seatless()), (2, 0));
    world.wagons.pop();
    assert_eq!((world.seatless(), world.stores().rations), (1, 20));
    let mode = TravelMode::OnFoot;
    world.apply(Command::SetTravelMode { mode }).unwrap();
    assert_eq!((world.wagons_driven(), world.seatless()), (0, 1));
}

/// Past the five, more backs carry no more until there is a wagon for them.
#[test]
fn a_large_company_needs_wagons_to_carry_more() {
    assert_eq!(company_of(6).party_load_limit(), 6 * 40);
    let mut world = company_of(21);
    assert_eq!(world.party_load_limit(), 6 * 40);
    assert_eq!(world.stores().wagons, Portion { had: 0, need: 2 });
    let lines = world.stores().lines().join(" ");
    assert!(
        lines.contains("You need 2 wagons, and have none"),
        "{lines}"
    );

    provision(&mut world, 10);
    assert_eq!(world.travel_mode, TravelMode::Caravan);
    assert_eq!(world.wagons_driven(), 2);
    assert_eq!(world.party_load_limit(), 21 * 40 + 2_000);
    // What the screen promises can be carried.
    assert!(world.party_load() <= world.party_load_limit());
    assert_eq!(world.stores().food_days, 10);
    set_out(&mut world).unwrap();

    // An ox dies: one wagon stands behind, and they can still go on.
    let ox = world.animals.iter().position(|a| a.mob.as_str() == OX);
    world.animals[ox.unwrap()].condition.dead = true;
    let mode = TravelMode::Caravan;
    let events = world.apply(Command::SetTravelMode { mode }).unwrap();
    assert!(events.contains(&Event::WagonLeft { on_the_road: true }));
    assert_eq!(world.wagons_driven(), 1);
    assert_eq!(world.party_animals(OX).count() as u32, 2 * WAGON_OXEN - 1);
    assert_eq!(world.party_load_limit(), 18 * 40 + 1_000);
    set_out(&mut world).unwrap();
}

#[test]
fn a_market_holds_enough_for_the_company_that_comes() {
    let stock = |people| {
        let mut world = company_of(people);
        world.hour = 10;
        let syla = world.person_by_key("syla").unwrap();
        varif_core::sandbox::stand_before(&mut world, syla);
        let view = world.trade_view(syla).unwrap();
        let left = |good: &str| view.wares.iter().find(|w| w.good == good).unwrap().left;
        ["ration", "water", "firewood", TENT, "salt"].map(left)
    };
    assert_eq!(stock(1), [20, 20, 20, 4, 4]);
    assert_eq!(stock(4), [20, 20, 20, 4, 4]);
    assert_eq!(stock(20), [100, 100, 100, 20, 4]);
}

#[test]
fn those_the_inn_has_no_bed_for_eat_from_the_stores() {
    for (people, outside) in [(8, 0), (10, 4)] {
        let mut world = company_of(people);
        provision(&mut world, 1);
        give(&mut world, Item::supply(ItemType::Copper, 100));
        let food = holding(&world, ItemType::Food);
        let place = world.party_at;
        let sites = &world.place(place).unwrap().sites;
        let inn = sites.iter().position(|site| site.kind == SiteKind::Inn);
        let site = Some(varif_core::SiteId(inn.unwrap() as u32));
        let go = DebugCommand::Teleport { place, site };
        world.apply(Command::Debug(go)).unwrap();
        let events = world.apply(Command::Sleep).unwrap();
        let told = events
            .iter()
            .any(|event| matches!(event, Event::SleptOutside { people, .. } if *people == outside));
        assert_eq!(told, outside > 0);
        assert_eq!(holding(&world, ItemType::Food), food - outside);
    }
}

/// A new game's company of one, two or four sets out from Sthepenhall with
/// what each of them brings, and reaches the falls with nobody hungry,
/// thirsty or cold and nothing spent.
#[test]
fn a_new_company_can_reach_the_falls_on_what_it_brings() {
    for people in [1, 2, 4] {
        let mut world = company_of(people);
        let falls = world.find_place("falls").unwrap();
        let day = |world: &mut World| {
            let time = GameMinutes::from_hours(8);
            world.apply(Command::Travel { to: falls, time }).unwrap();
        };
        let purse = world.party_purse();
        let mut nights = 0;
        day(&mut world);
        while world.party_at != falls {
            let night = sleep(&mut world);
            for share in [night.food, night.water, night.wood] {
                assert!(share.is_full(), "{people} people: {night:?}");
            }
            world.apply(Command::PackUp).unwrap();
            day(&mut world);
            nights += 1;
        }
        assert_eq!(nights, 5);
        assert_eq!(world.party_purse(), purse);
    }
}

/// The player sets out with the travel map. It weighs nothing and can't be
/// lost, and a save from before it was an item is given one, once.
#[test]
fn the_player_carries_the_travel_map() {
    let world = load_world(FIRST_LEG).unwrap();
    assert!(world.carries_map());
    let player = world.player_id().unwrap();
    let pack = &world.people[player.index()]
        .sheet
        .as_ref()
        .unwrap()
        .inventory;
    let map = pack.iter().find(|item| item.name == MAP_ITEM).unwrap();
    assert_eq!(*map, map_item(), "the data's map is the one the code gives");
    assert_eq!(map.load(), 0);

    let mut without = world.clone();
    let sheet = without.people[player.index()].sheet.as_mut().unwrap();
    sheet.inventory.retain(|item| item.name != MAP_ITEM);
    let text = without.to_ron().unwrap();
    assert!(!World::from_ron(&text).unwrap().carries_map());
    assert!(text.contains("map_carried: true"));
    let old = text.replace("map_carried: true", "map_carried: false");
    let read = World::from_ron(&old).unwrap();
    assert!(read.carries_map());
    let pack = &read.people[player.index()]
        .sheet
        .as_ref()
        .unwrap()
        .inventory;
    assert_eq!(pack.iter().filter(|i| i.name == MAP_ITEM).count(), 1);
}

/// Anyone who goes with the player may carry the Star Chart, and it counts
/// only while they do.
#[test]
fn a_star_chart_in_anyone_s_pack_is_the_party_s() {
    let mut world = company_of(2);
    assert!(!world.carries_star_chart());
    let chart = trade_book().good(STAR_CHART).unwrap().item.clone();
    let friend = world.person_by_key("donold").unwrap();
    let sheet = world.people[friend.index()].sheet.as_mut().unwrap();
    sheet.carry(chart.clone());
    assert!(world.carries_star_chart());
    world.people[friend.index()].in_party = false;
    assert!(!world.carries_star_chart());
    give(&mut world, chart);
    assert!(world.carries_star_chart());
}
