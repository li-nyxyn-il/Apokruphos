//! The cliff at Hylvynhani Falls (plan track Q7; Notion, "Merchants and
//! Trade (Design)"): people climb it, goods ride the pulleys, and no horse,
//! ox or wagon goes past.

use std::collections::BTreeMap;
use varif_core::sandbox::stand_before;
use varif_core::{
    load_world_with, CliffSide, Command, CommandError, Event, GameMinutes, Item, ItemType, Offer,
    PersonId, Role, TravelMode, World, HORSE,
};

mod common;

const FOOT: &str = "stablehand-maphlia-saemis";
const TOP: &str = "stablehand-maphlia-heidrian";

/// The player alone, beside `hand` at the falls at ten in the morning of the
/// first Arden of the year, with `copper` copper and nothing else.
fn beside(hand: &str, copper: u32) -> (World, PersonId) {
    let factions = include_str!("../../../data/factions.ron");
    let mut world = load_world_with(common::FIRST_LEG, Some(factions), &common::people()).unwrap();
    common::without_encounters(&mut world);
    for person in &mut world.people {
        person.in_party = person.is_player();
    }
    let index = world.people.iter().position(|p| p.key == hand);
    let id = PersonId(index.unwrap() as u32);
    world.hour = 10;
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

fn player(world: &mut World) -> &mut varif_core::Character {
    let id = world.player_id().unwrap();
    world.people[id.index()].sheet.as_mut().unwrap()
}

fn walk_to(world: &mut World, site: &str) -> Result<Vec<Event>, CommandError> {
    let to = world
        .place(world.party_at)
        .unwrap()
        .find_site(site)
        .unwrap();
    world.apply(Command::Walk { to })
}

fn travel(world: &mut World, to: &str) -> Result<Vec<Event>, CommandError> {
    let to = world.find_place(to).unwrap();
    let time = GameMinutes::from_hours(1);
    world.apply(Command::Travel { to, time })
}

#[test]
fn no_horse_or_wagon_passes_the_cliff_either_way() {
    for (hand, across, road) in [(FOOT, "top", "yhlgrym"), (TOP, "foot", "sthepenhall")] {
        for mode in [TravelMode::Horse, TravelMode::Caravan] {
            let (mut world, _) = beside(hand, 10);
            common::travel_by(&mut world, mode);
            let before = world.clone();
            let refused = Err(CommandError::CliffStopsAnimals);
            assert_eq!(walk_to(&mut world, across), refused);
            assert_eq!(travel(&mut world, road), refused);
            assert_eq!(world, before, "nothing moved");

            // Led is no better than ridden.
            world.travel_mode = TravelMode::OnFoot;
            assert_eq!(travel(&mut world, road), refused);
        }
    }
}

#[test]
fn on_its_own_side_a_party_rides_away() {
    for (hand, road) in [(FOOT, "sthepenhall"), (TOP, "yhlgrym")] {
        let (mut world, _) = beside(hand, 10);
        common::travel_by(&mut world, TravelMode::Horse);
        travel(&mut world, road).unwrap();
        assert!(world.journey.is_some());
    }
}

/// With no coins, and whatever the day.
#[test]
fn everyone_passes_on_foot() {
    for (hand, road) in [(FOOT, "yhlgrym"), (TOP, "sthepenhall")] {
        let (mut world, _) = beside(hand, 0);
        travel(&mut world, road).unwrap();
        assert!(world.journey.is_some());

        // A horse nobody buys can be let go.
        let (mut world, _) = beside(hand, 0);
        common::travel_by(&mut world, TravelMode::Horse);
        let item = world.party_animals(HORSE).next().unwrap().name.clone();
        let events = world.apply(Command::Drop { item, count: 1 }).unwrap();
        assert!(matches!(events[0], Event::TurnedLoose { .. }));
        assert_eq!(world.travel_mode, TravelMode::OnFoot);
        travel(&mut world, road).unwrap();
    }
}

#[test]
fn a_party_from_sthepenhall_comes_in_at_the_foot() {
    let (mut world, _) = beside(FOOT, 0);
    for (from, side) in [
        ("sthepenhall", CliffSide::Foot),
        ("yhlgrym", CliffSide::Top),
    ] {
        world.party_at = world.find_place(from).unwrap();
        world.party_site = None;
        world.party_pos = None;
        world.people[0].at = world.party_at;
        let falls = world.find_place("falls").unwrap();
        for _ in 0..60 {
            if world.party_at == falls && world.journey.is_none() {
                break;
            }
            player(&mut world).fatigue = 100;
            travel(&mut world, "falls").unwrap();
        }
        assert_eq!(world.cliff_side(), Some(side));
    }
}

#[test]
fn goods_ride_the_pulley_for_a_copper_a_hundred() {
    let (mut world, _) = beside(FOOT, 3);
    player(&mut world).carry(Item::goods("Sand", 40));
    assert_eq!(world.pulley_fee(), 0, "carried up the steps");
    player(&mut world).carry(Item::goods("Sand", 101));
    assert_eq!(world.pulley_fee(), 2);
    let events = walk_to(&mut world, "top").unwrap();
    assert_eq!(events[0], Event::PulleyPaid { copper: 2 });
    assert_eq!(world.party_purse(), 1);

    let refused = Err(CommandError::PulleyCosts { copper: 2 });
    let before = world.clone();
    assert_eq!(walk_to(&mut world, "foot"), refused);
    assert_eq!(world, before);
}

#[test]
fn the_stables_at_the_falls_ask_450_and_pay_60() {
    for hand in [FOOT, TOP] {
        let (mut world, person) = beside(hand, 450);
        let deal = |buy: &[&str], sell: &[&str]| {
            let side = |keys: &[&str]| -> BTreeMap<String, u32> {
                keys.iter().map(|key| (key.to_string(), 1)).collect()
            };
            Command::Trade {
                person,
                buy: side(buy),
                sell: side(sell),
            }
        };
        world.apply(deal(&["horse"], &[])).unwrap();
        assert_eq!(world.party_purse(), 0);
        let view = world.trade_view(person).unwrap();
        let offer = view.pack.iter().find_map(|line| match &line.offer {
            Offer::Pays { good, price } => Some((good.clone(), *price)),
            _ => None,
        });
        let (horse, price) = offer.unwrap();
        assert_eq!(price, 60);
        world.apply(deal(&[], &[&horse])).unwrap();
        assert_eq!(world.party_purse(), 60);
    }
}

/// Each side has the caravan that leaves from it.
#[test]
fn caravans_leave_from_their_own_side() {
    for (hand, to) in [(FOOT, "sthepenhall"), (TOP, "yhlgrym")] {
        let (world, _) = beside(hand, 0);
        let offers = world.caravans_here();
        let places: Vec<_> = offers.iter().map(|offer| offer.to).collect();
        assert_eq!(places, [world.find_place(to).unwrap()]);
    }
}

/// A wagon left at the foot is not at hand at the top.
#[test]
fn a_wagon_stays_on_its_side() {
    let (mut world, _) = beside(FOOT, 0);
    common::travel_by(&mut world, TravelMode::Caravan);
    let mode = TravelMode::OnFoot;
    world.apply(Command::SetTravelMode { mode }).unwrap();
    assert_eq!(world.wagons_at_hand(), 1);
    world.animals.clear();
    walk_to(&mut world, "top").unwrap();
    assert_eq!(world.wagons_at_hand(), 0);
    walk_to(&mut world, "foot").unwrap();
    assert_eq!(world.wagons_at_hand(), 1);
}

#[test]
fn a_save_riding_north_of_the_falls_loads() {
    let (mut world, _) = beside(TOP, 0);
    common::travel_by(&mut world, TravelMode::Horse);
    travel(&mut world, "yhlgrym").unwrap();
    let loaded = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(loaded, world);
    assert_eq!(loaded.travel_mode, TravelMode::Horse);
}
