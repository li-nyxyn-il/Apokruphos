//! Tests that read like the journey: load the first leg and walk it.

use varif_core::{
    load_world, time_on_foot, Command, CommandError, Date, Distance, Event, GameMinutes, World,
};

mod common;
use common::FIRST_LEG;

fn first_leg() -> World {
    load_world(FIRST_LEG).expect("the first leg data should load")
}

/// Walks the party along the road through each named stop in turn, eight
/// hours an order. A party too tired for the next order is rested first.
fn walk(world: &mut World, stops: &[&str]) -> Vec<Event> {
    let mut events = Vec::new();
    for stop in stops {
        let to = world.find_place(stop).expect("the stop should exist");
        events.extend(travel_to(world, to));
    }
    events
}

/// Covers the road to `to` at one league an hour, eight hours at a time.
fn travel_to(world: &mut World, to: varif_core::PlaceId) -> Vec<Event> {
    let mut events = Vec::new();
    loop {
        let left = if let Some(journey) = world.journey {
            assert_eq!(journey.to, to, "a journey is already bound elsewhere");
            journey.left()
        } else if world.party_at == to {
            break;
        } else {
            world
                .road_between(world.party_at, to)
                .expect("the road should exist")
                .length
        };
        if left.is_zero() {
            break;
        }
        let order = Command::Travel {
            to,
            time: time_on_foot(left).min(GameMinutes::from_hours(8)),
        };
        match world.apply(order) {
            Ok(more) => events.extend(more),
            Err(CommandError::TooTired) => {
                // A shortcut for these tests: the routes are what is tested
                // here, so the party is simply rested.
                for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
                    sheet.fatigue = varif_core::BASE_FATIGUE;
                }
                continue;
            }
            Err(error) => panic!("the road should exist: {error}"),
        }
        // Hostile animals met on the road open a fight (combat C5): play
        // it out and leave the fallen, then go on.
        if world.fight.is_some() {
            events.extend(world.apply(Command::AutoResolve).unwrap());
            while let Some(fighter) = world
                .fight
                .as_ref()
                .and_then(|a| a.fates_due.iter().next().copied())
            {
                let fate = varif_core::combat::Fate::Leave;
                events.extend(world.apply(Command::ChooseFate { fighter, fate }).unwrap());
            }
            continue;
        }
        if world.journey.is_none() {
            break;
        }
    }
    events
}

#[test]
fn the_data_loads() {
    let world = first_leg();
    //assert_eq!(world.places.len(), 44);
    assert_eq!(world.find_place("bluestone"), None, "Bluestone was deleted");
    //assert_eq!(world.roads.len(), 54);
    assert_eq!(world.place_name(world.party_at), "Sthepenhall");
    assert_eq!(world.date, Date::new(192, 1, 1).unwrap());
    assert_eq!(world.party().count(), 2, "the Pylgrym and Donold Audsen");
}

#[test]
fn the_party_walks_from_sthepenhall_to_atzhaim() {
    let mut world = first_leg();
    let start = world.date;
    let events = walk(&mut world, &["falls", "yhlgrym", "atzhaim"]);

    let atzhaim = world.find_place("Atzhaim").unwrap();
    assert_eq!(world.party_at, atzhaim);
    let south_gate = world
        .place(atzhaim)
        .unwrap()
        .find_site("south gate")
        .unwrap();
    assert_eq!(
        events[events.len() - 2..],
        [
            Event::Arrived {
                at: atzhaim,
                on: world.date
            },
            Event::EnteredBy {
                at: atzhaim,
                gate: south_gate,
                on: world.date
            },
        ]
    );

    // 45 + 15 + 86 leagues at one league an hour: 146 hours, six days and 2 hours.
    assert_eq!(world.date.days_since(start), 6);
    assert_eq!(world.hour, 2);
    let days_passed = events
        .iter()
        .filter(|e| matches!(e, Event::DayPassed { .. }))
        .count();
    assert_eq!(days_passed, 6);

    // The party's people move with it.
    assert!(world.party().all(|p| p.at == atzhaim));

    // The second temple of the Pylgrymage is a ruin in this era.
    let temple = world.place(atzhaim).unwrap().temple.as_ref().unwrap();
    assert_eq!(temple.krypt_of, "Phionyx");
    assert!(temple.ruined);
}

#[test]
fn there_is_no_road_straight_to_yhlgrym() {
    // Yhlgrym is reached by way of the falls.
    let mut world = first_leg();
    let before = world.clone();
    let from = world.party_at;
    let to = world.find_place("yhlgrym").unwrap();

    let result = world.apply(Command::Travel {
        to,
        time: GameMinutes::from_hours(1),
    });

    assert_eq!(result, Err(CommandError::NoRoad { from, to }));
    assert_eq!(world, before, "a refused command must change nothing");
}

#[test]
fn travelling_to_where_you_are_is_refused() {
    let mut world = first_leg();
    let here = world.party_at;
    assert_eq!(
        world.apply(Command::Travel {
            to: here,
            time: GameMinutes::from_hours(1)
        }),
        Err(CommandError::AlreadyThere)
    );
}

#[test]
fn making_camp_takes_an_hour_and_does_not_sleep() {
    let mut world = first_leg();
    let falls = world.find_place("falls").unwrap();
    world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(1),
        })
        .unwrap();
    let start = world.date;
    let events = world.apply(Command::MakeCamp).unwrap();
    assert!(world.camped);
    assert_eq!(world.hour, 2);
    assert_eq!(world.date, start);
    assert_eq!(events.len(), 1);

    let events = world.apply(Command::Rest).unwrap();
    assert_eq!(world.hour, 10);
    assert_eq!(world.date, start);
    assert!(world.camped);
    assert!(events
        .iter()
        .any(|event| matches!(event, Event::Rested { .. })));
    assert!(events
        .iter()
        .all(|event| !matches!(event, Event::DayPassed { .. })));
}

#[test]
fn the_journal_records_where_and_when() {
    let mut world = first_leg();
    walk(&mut world, &["falls"]);
    world
        .apply(Command::WriteJournal {
            text: "  The water is loud here.  ".to_string(),
        })
        .unwrap();

    let entry = world.journal.last().unwrap();
    assert_eq!(entry.text, "The water is loud here.");
    assert_eq!(entry.at, world.party_at);
    assert_eq!(entry.date, world.date);

    let empty = world.apply(Command::WriteJournal {
        text: "   ".to_string(),
    });
    assert_eq!(empty, Err(CommandError::EmptyJournalEntry));
}

#[test]
fn the_same_commands_give_the_same_history() {
    let stops = ["falls", "yhlgrym", "atzhaim"];
    let mut first = first_leg();
    let mut second = first_leg();
    assert_eq!(walk(&mut first, &stops), walk(&mut second, &stops));
    assert_eq!(first, second);
}

#[test]
fn a_saved_world_loads_back_identical() {
    let mut world = first_leg();
    walk(&mut world, &["falls", "yhlgrym", "atzhaim"]);
    world
        .apply(Command::WriteJournal {
            text: "A week on the road.".to_string(),
        })
        .unwrap();

    let saved = world.to_ron().expect("the world should save");
    let loaded = World::from_ron(&saved).expect("the save should load");
    assert_eq!(loaded, world);

    // The random number generator is saved too, so the future matches.
    let mut a = world;
    let mut b = loaded;
    assert_eq!(
        walk(&mut a, &["heedhaim", "hylhaim"]),
        walk(&mut b, &["heedhaim", "hylhaim"])
    );
}

#[test]
fn bad_data_is_reported() {
    let text = r#"(
        start: (year: 192, month: 1, day: 1, seed: 1, party_at: "nowhere"),
        places: [(key: "yhlgrym", name: "Yhlgrym", kind: TempleCity)],
    )"#;
    let error = load_world(text).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the start names a place \"nowhere\" that is not in the file"
    );
}

#[test]
fn the_map_lists_every_place_the_roads_reach() {
    let world = first_leg();
    let routes = world.reachable(world.party_at);
    let names: Vec<&str> = routes.iter().map(|r| world.place_name(r.to)).collect();
    // Nearest first.
    assert_eq!(
        names[..4],
        ["Ayin'lil", "Hylvynhani Falls", "Pheo", "Yhlgrym"]
    );

    // Sthepenhall is the only place left off the road graph (unconnected).
    let cut_off: Vec<&str> = world
        .places
        .iter()
        .map(|p| p.name.as_str())
        .filter(|name| *name != "Sthepenhall" && !names.contains(name))
        .collect();
    assert_eq!(cut_off, Vec::<&str>::new());
    assert_eq!(routes.len(), world.places.len() - 1 - cut_off.len());

    let atzhaim_id = world.find_place("atzhaim").unwrap();
    let atzhaim = routes.iter().find(|r| r.to == atzhaim_id).unwrap();
    assert_eq!(atzhaim.length, Distance::from_leagues(146));
    assert_eq!(atzhaim.roads, 3);
    assert_eq!(
        atzhaim.time,
        GameMinutes::from_hours(146),
        "a hundred and forty-six leagues is that many hours"
    );
    assert_eq!(atzhaim.first_step, world.find_place("falls").unwrap());
}

#[test]
fn a_new_place_is_joined_to_where_the_party_stands() {
    let mut world = first_leg();
    walk(&mut world, &["falls"]);
    let falls = world.party_at;

    let events = world
        .apply(Command::AddPlace {
            name: "  Old   Mill Ford ".to_string(),
            length: Distance::from_leagues(3),
        })
        .unwrap();

    let ford = world
        .find_place("old-mill-ford")
        .expect("the key comes from the name");
    assert_eq!(world.place_name(ford), "Old Mill Ford");
    assert_eq!(
        world.place(ford).unwrap().region,
        world.place(falls).unwrap().region
    );
    assert_eq!(
        world.road_between(falls, ford).unwrap().length,
        Distance::from_leagues(3)
    );
    assert_eq!(
        events,
        vec![Event::PlaceAdded {
            place: ford,
            from: falls,
            length: Distance::from_leagues(3),
            on: world.date
        }]
    );

    // It is on the map from anywhere, and the party can walk there.
    assert!(world
        .reachable(world.find_place("atzhaim").unwrap())
        .iter()
        .any(|r| r.to == ford));
    walk(&mut world, &["Old Mill Ford"]);
    assert_eq!(world.party_at, ford);

    // A saved world keeps it.
    let loaded = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(loaded, world);
}

#[test]
fn a_bad_new_place_is_refused() {
    let mut world = first_leg();
    let before = world.clone();
    let add = |name: &str, leagues| Command::AddPlace {
        name: name.to_string(),
        length: Distance::from_leagues(leagues),
    };

    assert_eq!(world.apply(add("  ", 2)), Err(CommandError::EmptyPlaceName));
    assert_eq!(world.apply(add("Ford", 0)), Err(CommandError::NoDistance));
    assert_eq!(
        world.apply(add("heedhaim", 2)),
        Err(CommandError::PlaceExists("Heedhaim".to_string()))
    );
    assert_eq!(world, before, "a refused command must change nothing");
}

#[test]
fn a_short_road_is_one_order_of_its_leagues() {
    // Sima to Hila is 6 leagues, so one order of 6 hours arrives.
    let mut world = first_leg();
    walk(
        &mut world,
        &[
            "falls",
            "yhlgrym",
            "atzhaim",
            "heedhaim",
            "atzch-midili",
            "bahour-ilos",
            "sima",
        ],
    );
    let hila = world.find_place("hila").unwrap();
    let events = world
        .apply(Command::Travel {
            to: hila,
            time: GameMinutes::from_hours(6),
        })
        .unwrap();
    assert_eq!(world.journey, None);
    assert_eq!(world.party_at, hila);
    assert!(events.iter().any(|event| matches!(
        event,
        Event::Traveled { distance, left, time, .. }
            if *distance == Distance::from_leagues(6)
                && left.is_zero()
                && *time == GameMinutes::from_hours(6)
    )));
}

#[test]
fn an_order_stops_after_its_hours_and_camp_does_not_walk() {
    let mut world = first_leg();
    walk(&mut world, &["falls", "yhlgrym"]);
    let atzhaim = world.find_place("atzhaim").unwrap();
    let yhlgrym = world.party_at;
    let hour_before = world.hour;

    let events = world
        .apply(Command::Travel {
            to: atzhaim,
            time: GameMinutes::from_hours(8),
        })
        .unwrap();
    assert!(matches!(
        events.last(),
        Some(Event::Traveled { distance, left, time, .. })
            if *distance == Distance::from_leagues(8)
                && *left == Distance::from_leagues(78)
                && *time == GameMinutes::from_hours(8)
    ));
    let journey = world.journey.expect("the canyon is not finished");
    assert_eq!(
        (journey.length, journey.walked),
        (Distance::from_leagues(86), Distance::from_leagues(8))
    );
    assert_eq!(world.party_at, yhlgrym, "the party has not arrived yet");
    assert_eq!(world.hour, (hour_before + 8) % 24);

    for person in world.people.iter_mut().filter(|person| person.in_party) {
        if let Some(sheet) = person.sheet.as_mut() {
            sheet.fatigue = 80;
        }
    }
    let events = world.apply(Command::MakeCamp).unwrap();
    assert!(matches!(events.as_slice(), [Event::CampedOnRoad { .. }]));
    assert!(world.camped);
    assert_eq!(world.hour, (hour_before + 9) % 24);
    assert_eq!(party_fatigue(&world), [80, 80]);
    assert_eq!(world.journey.unwrap().walked, Distance::from_leagues(8));

    // Sleep is the night. It restores fatigue and does not cover leagues.
    let events = world.apply(Command::Rest).unwrap();
    assert!(matches!(events.first(), Some(Event::Rested { .. })));
    assert!(world.camped);
    assert_eq!(world.hour, (hour_before + 17) % 24);
    assert_eq!(party_fatigue(&world), [85, 85]);
    assert_eq!(world.journey.unwrap().walked, Distance::from_leagues(8));

    world.apply(Command::PackUp).unwrap();
    assert!(!world.camped);
    assert_eq!(world.hour, (hour_before + 18) % 24);
    world
        .apply(Command::Travel {
            to: atzhaim,
            time: GameMinutes::from_hours(8),
        })
        .unwrap();
    assert_eq!(world.journey.unwrap().walked, Distance::from_leagues(16));
}

fn party_fatigue(world: &World) -> Vec<u32> {
    world
        .party()
        .filter_map(|person| person.sheet.as_ref().map(|sheet| sheet.fatigue))
        .collect()
}

#[test]
fn the_canyon_is_eighty_six_hours_of_travel() {
    let mut world = first_leg();
    walk(&mut world, &["falls", "yhlgrym"]);
    let start_abs = world.absolute_hour();
    let atzhaim = world.find_place("atzhaim").unwrap();
    let mut traveled = GameMinutes::ZERO;
    while world.party_at != atzhaim {
        let left = world
            .journey
            .map(|journey| journey.left())
            .unwrap_or(Distance::from_leagues(86));
        let time = time_on_foot(left).min(GameMinutes::from_hours(8));
        let events = world.apply(Command::Travel { to: atzhaim, time }).unwrap();
        for event in events {
            if let Event::Traveled { time, .. } = event {
                traveled += time;
            }
        }
    }
    assert_eq!(traveled, GameMinutes::from_hours(86));
    assert_eq!(world.journey, None);
    assert_eq!(world.absolute_hour(), start_abs + 86);
    // 146 hours on foot from Sthepenhall at half a point an hour
    // (ASSUMPTION), with no rest on the way.
    assert_eq!(party_fatigue(&world), [27, 27]);
}

#[test]
fn on_the_road_only_the_night_can_be_answered() {
    let mut world = first_leg();
    let falls = world.find_place("falls").unwrap();
    world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(8),
        })
        .unwrap();
    let before = world.clone();

    let ayin = world.find_place("ayin-lil").unwrap();
    assert_eq!(
        world.apply(Command::Travel {
            to: ayin,
            time: GameMinutes::from_hours(8),
        }),
        Err(CommandError::OnTheRoad)
    );
    assert_eq!(world.apply(Command::Rest), Err(CommandError::NotCamped));
    assert_eq!(world.apply(Command::PackUp), Err(CommandError::NotCamped));
    assert_eq!(world.apply(Command::Sleep), Err(CommandError::OnTheRoad));
    assert_eq!(
        world.apply(Command::WriteJournal {
            text: "A note.".to_string()
        }),
        Err(CommandError::OnTheRoad)
    );
    assert_eq!(
        world.apply(Command::AddPlace {
            name: "Ford".to_string(),
            length: Distance::LEAGUE
        }),
        Err(CommandError::OnTheRoad)
    );
    assert_eq!(world, before, "a refused command must change nothing");

    travel_to(&mut world, falls);
    assert_eq!(
        world.apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(0),
        }),
        Err(CommandError::NoHours)
    );
}

#[test]
fn a_world_saved_on_the_road_loads_back_on_the_road() {
    let mut world = first_leg();
    let falls = world.find_place("falls").unwrap();
    world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(8),
        })
        .unwrap();

    let loaded = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(loaded, world);
    assert_eq!(loaded.hour, world.hour);
    let mut a = world;
    let mut b = loaded;
    assert_eq!(
        a.apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(8),
        }),
        b.apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(8),
        })
    );
}

#[test]
fn short_orders_on_the_same_day_roll_road_encounters_at_most_once() {
    let mut world = first_leg();
    let falls = world.find_place("falls").unwrap();
    let here = world.party_at;
    for road in &mut world.roads {
        if road.joins(here, falls) {
            road.encounter_chance = 100;
        }
    }
    let mut encounters = 0;
    for _ in 0..8 {
        let events = world
            .apply(Command::Travel {
                to: falls,
                time: GameMinutes::from_hours(1),
            })
            .unwrap();
        encounters += events
            .iter()
            .filter(|e| matches!(e, Event::RoadEncounter { .. }))
            .count();
    }
    assert_eq!(encounters, 1, "at most one roll per calendar day");
}

#[test]
fn traveled_distance_does_not_exceed_remaining_road_on_horseback() {
    let mut world = first_leg();
    let falls = world.find_place("falls").unwrap();
    let here = world.party_at;
    for road in &mut world.roads {
        if road.joins(here, falls) {
            road.length = Distance::from_walk_minutes(3);
            road.encounter_chance = 0;
        }
    }
    world
        .apply(Command::SetTravelMode {
            mode: varif_core::TravelMode::Horse,
        })
        .unwrap();
    let events = world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::new(10),
        })
        .unwrap();
    let traveled = events.iter().find_map(|e| match e {
        Event::Traveled { distance, left, .. } => Some((*distance, *left)),
        _ => None,
    });
    assert_eq!(
        traveled,
        Some((Distance::from_walk_minutes(3), Distance::ZERO))
    );
}

#[test]
fn nearby_npcs_on_the_road_excludes_departure_town_residents() {
    let mut world = first_leg();
    let falls = world.find_place("falls").unwrap();
    let here = world.party_at;
    // Put a non-sited NPC at the departure town.
    for person in &mut world.people {
        if !person.in_party && person.sheet.is_some() {
            person.at = here;
            person.site = None;
            person.schedule.spans.clear();
            break;
        }
    }
    world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(1),
        })
        .unwrap();
    assert!(world.journey.is_some());
    for id in world.nearby_npcs() {
        assert!(
            world.person(id).unwrap().in_party,
            "only followers are nearby on the road"
        );
    }
}

#[test]
fn walk_and_move_to_are_refused_while_camped() {
    let mut world = first_leg();
    world.camped = true;
    let gate = world
        .place(world.party_at)
        .unwrap()
        .sites
        .first()
        .map(|_| varif_core::SiteId(0))
        .unwrap();
    assert_eq!(
        world.apply(Command::Walk { to: gate }),
        Err(CommandError::StillCamped)
    );
    assert_eq!(
        world.apply(Command::MoveTo { cell: (0, 0) }),
        Err(CommandError::StillCamped)
    );
}

#[test]
fn shortest_route_matches_first_of_routes_between() {
    let world = first_leg();
    let start = world.party_at;
    let atzhaim = world.find_place("atzhaim").unwrap();
    let expected = world.routes_between(start, atzhaim).into_iter().next();
    assert_eq!(world.shortest_route(start, atzhaim), expected);
}
