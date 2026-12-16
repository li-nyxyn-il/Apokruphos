//! Road lengths below a league (Casimir, 1 Dec 2026): a length is a
//! `Distance` in walk-minutes, 60 to the league, and never a time. Game time
//! is `GameMinutes`. Only a named travel mode turns one into the other.

mod common;
use common::FIRST_LEG;
use varif_core::{
    check_world_file, load_world, on_foot, parse_world_file, time_on_foot, world_file_text,
    Command, DataError, Distance, Event, GameMinutes, Road, World,
};

fn first_leg() -> World {
    load_world(FIRST_LEG).unwrap()
}

/// Minutes since the start of the day.
fn clock(world: &World) -> u32 {
    world.hour * 60 + world.minute
}

/// A league is sixty walk-minutes, and on foot a walk-minute takes a game
/// minute.
#[test]
fn a_league_is_sixty_walk_minutes_and_one_on_foot_takes_a_game_minute() {
    assert_eq!(Distance::LEAGUE.walk_minutes(), 60);
    assert_eq!(Distance::from_leagues(3), Distance::from_walk_minutes(180));
    assert_eq!(GameMinutes::from_hours(2).minutes(), 120);
    assert_eq!(
        on_foot(GameMinutes::new(30)),
        Distance::from_walk_minutes(30)
    );
    assert_eq!(
        time_on_foot(Distance::from_leagues(2)),
        GameMinutes::from_hours(2)
    );
}

#[test]
fn lengths_and_times_read_in_their_own_words() {
    assert_eq!(Distance::from_leagues(1).to_string(), "1 league");
    assert_eq!(Distance::from_leagues(27).to_string(), "27 leagues");
    assert_eq!(Distance::from_walk_minutes(30).to_string(), "0.5 leagues");
    assert_eq!(Distance::from_walk_minutes(20).to_string(), "0.33 leagues");
    assert_eq!(GameMinutes::from_hours(1).to_string(), "1 hour");
    assert_eq!(GameMinutes::new(30).to_string(), "30 minutes");
    assert_eq!(GameMinutes::new(150).to_string(), "2 hours 30 minutes");
}

/// Every existing road keeps its length, and whole leagues are written back
/// as whole numbers.
#[test]
fn existing_roads_keep_their_whole_league_lengths() {
    let world = first_leg();
    let sthepenhall = world.find_place("sthepenhall").unwrap();
    let falls = world.find_place("falls").unwrap();
    let road = world.road_between(sthepenhall, falls).unwrap();
    assert_eq!(road.length, Distance::from_leagues(45));
    assert_eq!(road.time_on_foot(), GameMinutes::from_hours(45));

    let file = parse_world_file(FIRST_LEG).unwrap();
    let text = world_file_text(&file);
    assert!(text.contains("leagues: 45,"), "{text}");
    assert_eq!(parse_world_file(&text).unwrap(), file);
}

/// The world file with the Sthepenhall-falls road set to `leagues`, as text.
fn with_falls_road(leagues: &str) -> String {
    let at = common::after_road(FIRST_LEG, ("falls", "sthepenhall"));
    let rest = FIRST_LEG[at..].replacen("leagues: 45,", &format!("leagues: {leagues},"), 1);
    format!("{}{rest}", &FIRST_LEG[..at])
}

#[test]
fn a_half_league_road_loads_and_writes_back_as_half_a_league() {
    let text = with_falls_road("0.5");
    assert_ne!(text, FIRST_LEG, "the road should have been found");
    let file = parse_world_file(&text).unwrap();
    let road = file
        .roads
        .iter()
        .find(|r| r.from == "falls" && r.to == "sthepenhall")
        .unwrap();
    assert_eq!(road.leagues, Distance::from_walk_minutes(30));
    assert!(world_file_text(&file).contains("leagues: 0.5,"));
}

#[test]
fn a_half_league_road_is_walked_in_thirty_game_minutes() {
    let mut world = load_world(&with_falls_road("0.5")).unwrap();
    let falls = world.find_place("falls").unwrap();
    let start = clock(&world);
    let events = world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(8),
        })
        .unwrap();
    assert_eq!(clock(&world) - start, 30);
    assert_eq!(world.party_at, falls);
    assert!(events.iter().any(|event| matches!(
        event,
        Event::Traveled { distance, left, time, minute: 30, .. }
            if *distance == Distance::from_walk_minutes(30)
                && *left == Distance::ZERO
                && *time == GameMinutes::new(30)
    )));
    assert!(events
        .iter()
        .any(|event| matches!(event, Event::Arrived { at, .. } if *at == falls)));
}

#[test]
fn a_road_must_be_longer_than_nothing() {
    for leagues in ["0", "0.001"] {
        let file = parse_world_file(&with_falls_road(leagues)).unwrap();
        assert_eq!(
            check_world_file(&file, None, &[]),
            Err(DataError::NoLeagues {
                from: "falls".to_string(),
                to: "sthepenhall".to_string(),
            }),
            "{leagues} leagues"
        );
    }
    assert!(matches!(
        parse_world_file(&with_falls_road("-1")),
        Err(DataError::Parse(_))
    ));
}

#[test]
fn a_part_walked_order_leaves_the_rest_of_the_road() {
    let mut world = first_leg();
    let falls = world.find_place("falls").unwrap();
    world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::new(90),
        })
        .unwrap();
    let journey = world.journey.unwrap();
    assert_eq!(journey.walked, Distance::from_walk_minutes(90));
    assert_eq!(
        journey.left(),
        Distance::from_leagues(45) - Distance::from_walk_minutes(90)
    );
}

#[test]
fn an_old_save_with_leagues_still_reads() {
    let road: Road = ron::from_str("(a: (0), b: (1), leagues: 3, encounter_chance: 10)").unwrap();
    assert_eq!(road.length, Distance::from_leagues(3));
    let road: Road = ron::from_str("(a: (0), b: (1), length: 30, encounter_chance: 10)").unwrap();
    assert_eq!(road.length, Distance::from_walk_minutes(30));
    let journey: varif_core::Journey =
        ron::from_str("(from: (0), to: (1), leagues: 5, leagues_walked: 2, encounter_chance: 10)")
            .unwrap();
    assert_eq!(journey.length, Distance::from_leagues(5));
    assert_eq!(journey.walked, Distance::from_leagues(2));
}

#[test]
fn a_new_place_can_be_half_a_league_away() {
    let mut world = first_leg();
    let events = world
        .apply(Command::AddPlace {
            name: "Mill".to_string(),
            length: Distance::from_walk_minutes(30),
        })
        .unwrap();
    assert!(matches!(
        events.as_slice(),
        [Event::PlaceAdded { length, .. }] if *length == Distance::from_walk_minutes(30)
    ));
    assert_eq!(
        world.apply(Command::AddPlace {
            name: "Nowhere".to_string(),
            length: Distance::ZERO,
        }),
        Err(varif_core::CommandError::NoDistance)
    );
}
