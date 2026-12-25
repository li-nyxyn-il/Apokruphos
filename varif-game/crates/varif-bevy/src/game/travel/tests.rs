use super::*;
use crate::game::testing::first_leg;
use varif_core::time_on_foot;

fn place(world: &VarifWorld, key: &str) -> PlaceId {
    world.find_place(key).unwrap()
}

#[test]
fn the_party_s_own_place_is_already_there() {
    let world = first_leg();
    assert_eq!(
        next_travel(&world, &mut Vec::new(), Some(world.party_at)),
        Err(TravelProblem::AlreadyThere)
    );
}

/// With places in a caravan, Travel goes the caravan's way, whatever is
/// picked on the map.
#[test]
fn a_caravan_goes_its_own_way() {
    let mut world = first_leg();
    let falls = place(&world, "falls");
    world.travel_mode = varif_core::TravelMode::Caravan;
    world.ride = Some(varif_core::Ride {
        to: falls,
        fares: 1,
        guard: false,
        before: varif_core::TravelMode::OnFoot,
        waits_until: u64::MAX,
    });
    let next = world.next_caravan_stop().unwrap();
    for picked in [None, Some(place(&world, "atzhaim")), Some(world.party_at)] {
        let order = next_travel(&world, &mut Vec::new(), picked).unwrap();
        assert!(matches!(order, Command::Travel { to, .. } if to == next));
        world.clone().apply(order).unwrap();
    }
}

#[test]
fn horse_travel_uses_horse_speed_for_the_remaining_leg() {
    let mut world = first_leg();
    world.travel_mode = varif_core::TravelMode::Horse;
    let falls = place(&world, "falls");
    let expected_leg = world.travel_mode.time_for(
        Terrain::Road,
        world.road_between(world.party_at, falls).unwrap().length,
    );
    let foot_leg = time_on_foot(world.road_between(world.party_at, falls).unwrap().length);
    assert!(expected_leg < foot_leg);
    let order = next_travel(&world, &mut Vec::new(), Some(falls)).unwrap();
    assert_eq!(
        order,
        Command::Travel {
            to: falls,
            time: expected_leg.min(LONGEST_ORDER),
        }
    );
}

#[test]
fn a_far_place_is_reached_by_the_shortest_route_one_leg_at_a_time() {
    let world = first_leg();
    let atzhaim = place(&world, "atzhaim");
    let mut plan = Vec::new();
    let order = next_travel(&world, &mut plan, Some(atzhaim)).unwrap();
    let (falls, yhlgrym) = (place(&world, "falls"), place(&world, "yhlgrym"));
    assert_eq!(plan, vec![falls, yhlgrym, atzhaim]);
    assert_eq!(
        order,
        Command::Travel {
            to: falls,
            time: LONGEST_ORDER
        }
    );
}

#[test]
fn a_journey_continues_to_its_own_end_for_no_longer_than_is_left() {
    let mut world = first_leg();
    let atzhaim = place(&world, "atzhaim");
    let falls = place(&world, "falls");
    let mut plan = Vec::new();
    let order = next_travel(&world, &mut plan, Some(atzhaim)).unwrap();
    world.apply(order).unwrap();
    let left = world.journey.unwrap().left();

    // With nothing picked, or a place further on, the party walks on.
    for picked in [None, Some(atzhaim)] {
        let order = next_travel(&world, &mut plan, picked).unwrap();
        assert_eq!(
            order,
            Command::Travel {
                to: falls,
                time: time_on_foot(left).min(LONGEST_ORDER)
            }
        );
    }
}

#[test]
fn a_journey_turns_back_for_a_place_that_is_nearer_behind() {
    let mut world = first_leg();
    let (start, falls) = (world.party_at, place(&world, "falls"));
    let mut plan = Vec::new();
    let order = next_travel(&world, &mut plan, Some(falls)).unwrap();
    world.apply(order).unwrap();
    let walked = world.journey.unwrap().walked;
    let order = next_travel(&world, &mut plan, Some(start)).unwrap();
    assert_eq!(plan, vec![start]);
    assert_eq!(
        order,
        Command::Travel {
            to: start,
            time: time_on_foot(walked).min(LONGEST_ORDER)
        }
    );
    world.apply(order).unwrap();
    assert_eq!((world.journey, world.party_at), (None, start));
}

#[test]
fn a_stop_reached_is_dropped_from_the_plan() {
    let mut world = first_leg();
    let atzhaim = place(&world, "atzhaim");
    let (falls, yhlgrym) = (place(&world, "falls"), place(&world, "yhlgrym"));
    let mut plan = vec![falls, yhlgrym, atzhaim];
    world.party_at = falls;
    let order = next_travel(&world, &mut plan, Some(atzhaim)).unwrap();
    assert_eq!(plan, vec![yhlgrym, atzhaim]);
    let length = world.road_between(falls, yhlgrym).unwrap().length;
    assert_eq!(
        order,
        Command::Travel {
            to: yhlgrym,
            time: time_on_foot(length).min(LONGEST_ORDER)
        }
    );
}
