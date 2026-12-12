//! Travel modes and fatigue per game minute (Casimir, 1 Dec 2026): on foot,
//! horseback and caravan each cover their own distance in a minute, and
//! fatigue accrues by the minute from the activity, the mode and the terrain,
//! never from the distance or from how the time was ordered.

mod common;
use common::FIRST_LEG;
use varif_core::{
    load_world, Activity, Command, CommandError, Distance, Event, GameMinutes, PersonId, Terrain,
    TravelMode, World, FATIGUE_UNITS_PER_POINT,
};

fn first_leg() -> World {
    load_world(FIRST_LEG).unwrap()
}

/// Minutes since the start of the day.
fn clock(world: &World) -> u32 {
    world.hour * 60 + world.minute
}

/// Each party member's fatigue and the part of a point not yet spent.
fn tiredness(world: &World) -> Vec<(u32, u32)> {
    world
        .party()
        .filter_map(|p| p.sheet.as_ref())
        .map(|s| (s.fatigue, s.fatigue_carry))
        .collect()
}

#[test]
fn each_mode_covers_its_own_distance_in_an_hour_on_a_road() {
    let hour = GameMinutes::from_hours(1);
    assert_eq!(
        TravelMode::OnFoot.distance_in(Terrain::Road, hour),
        Distance::LEAGUE
    );
    assert_eq!(
        TravelMode::Horse.distance_in(Terrain::Road, hour),
        Distance::from_leagues(2)
    );
    assert_eq!(
        TravelMode::Caravan.distance_in(Terrain::Road, hour),
        Distance::from_walk_minutes(75)
    );
    assert_eq!(
        TravelMode::OnFoot.distance_in(Terrain::Open, hour),
        Distance::from_walk_minutes(40)
    );
    assert_eq!(
        TravelMode::Caravan.distance_in(Terrain::Rough, hour),
        Distance::from_walk_minutes(15)
    );
}

#[test]
fn the_time_for_a_distance_rounds_up_to_a_whole_minute() {
    assert_eq!(
        TravelMode::Horse.time_for(Terrain::Road, Distance::from_leagues(27)),
        GameMinutes::new(810)
    );
    assert_eq!(
        TravelMode::Horse.time_for(Terrain::Road, Distance::from_walk_minutes(3)),
        GameMinutes::new(2)
    );
}

#[test]
fn on_horseback_the_falls_road_takes_twenty_two_and_a_half_hours() {
    let mut world = first_leg();
    world
        .apply(Command::SetTravelMode {
            mode: TravelMode::Horse,
        })
        .unwrap();
    let falls = world.find_place("falls").unwrap();
    let start = clock(&world);
    let events = world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(24),
        })
        .unwrap();
    assert_eq!(world.party_at, falls);
    assert!(events.iter().any(|e| matches!(
        e,
        Event::Traveled { distance, time, .. }
            if *distance == Distance::from_leagues(45) && *time == GameMinutes::new(1350)
    )));
    assert_eq!(clock(&world) - start, 1350);
}

#[test]
fn one_long_order_and_many_short_ones_cost_the_same_fatigue() {
    // Orders of `hours` until the party reaches the falls. A road encounter
    // can stop an order at midnight; the next order goes on from there.
    let falls_road = |hours: u32| {
        let mut world = first_leg();
        let falls = world.find_place("falls").unwrap();
        while world.party_at != falls {
            world
                .apply(Command::Travel {
                    to: falls,
                    time: GameMinutes::from_hours(hours),
                })
                .unwrap();
        }
        tiredness(&world)
    };
    let at_once = falls_road(45);
    assert_eq!(at_once, falls_road(1));
    assert_eq!(at_once, falls_road(9));
    assert_eq!(
        at_once,
        falls_road(5),
        "an order may run past the road's end"
    );
    // ASSUMPTION: half a point an hour on foot on a road.
    assert_eq!(at_once[0], (100 - 22, FATIGUE_UNITS_PER_POINT / 2));
}

#[test]
fn the_old_rule_is_gone_and_short_orders_tire_too() {
    let mut world = first_leg();
    let falls = world.find_place("falls").unwrap();
    world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(8),
        })
        .unwrap();
    assert_eq!(tiredness(&world)[0], (96, 0), "eight hours cost 4");
}

#[test]
fn a_horse_tires_the_rider_less_each_minute() {
    let foot = Activity::Travel {
        mode: TravelMode::OnFoot,
        terrain: Terrain::Road,
    };
    let horse = Activity::Travel {
        mode: TravelMode::Horse,
        terrain: Terrain::Road,
    };
    assert!(horse.strain_per_minute() < foot.strain_per_minute());
    assert_eq!(Activity::Idle.strain_per_minute(), 0);
}

#[test]
fn rough_ground_tires_more_than_a_road() {
    let on = |terrain| {
        Activity::Travel {
            mode: TravelMode::OnFoot,
            terrain,
        }
        .strain_per_minute()
    };
    assert!(on(Terrain::Road) < on(Terrain::Open));
    assert!(on(Terrain::Open) < on(Terrain::Rough));
}

#[test]
fn waiting_costs_no_fatigue() {
    let mut world = first_leg();
    let before = tiredness(&world);
    world.apply(Command::Wait { hours: 10 }).unwrap();
    assert_eq!(tiredness(&world), before);
}

#[test]
fn walking_across_town_tires_like_walking_a_road() {
    let mut world = first_leg();
    let palace = world
        .place(world.party_at)
        .unwrap()
        .find_site("palace")
        .unwrap();
    world.apply(Command::Walk { to: palace }).unwrap();
    let foot = Activity::Travel {
        mode: TravelMode::OnFoot,
        terrain: Terrain::Road,
    };
    // The walk across Sthepenhall takes one minute.
    assert_eq!(tiredness(&world)[0], (100, foot.strain_per_minute()));
}

#[test]
fn an_order_that_would_spend_more_than_someone_has_is_refused() {
    let mut world = first_leg();
    let falls = world.find_place("falls").unwrap();
    let pylgrym = world
        .people
        .iter()
        .position(|p| p.is_player())
        .map(|i| PersonId(i as u32))
        .unwrap();
    world.people[pylgrym.index()]
        .sheet
        .as_mut()
        .unwrap()
        .fatigue = 3;
    let before = world.clone();
    assert_eq!(
        world.apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(8),
        }),
        Err(CommandError::TooTired)
    );
    assert_eq!(world, before);
    world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(6),
        })
        .unwrap();
}

#[test]
fn the_mode_can_change_on_the_road_and_is_kept_in_a_save() {
    let mut world = first_leg();
    let falls = world.find_place("falls").unwrap();
    world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(1),
        })
        .unwrap();
    let events = world
        .apply(Command::SetTravelMode {
            mode: TravelMode::Caravan,
        })
        .unwrap();
    assert_eq!(
        events,
        [Event::TravelModeChanged {
            mode: TravelMode::Caravan
        }]
    );
    let loaded = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(loaded.travel_mode, TravelMode::Caravan);
}
