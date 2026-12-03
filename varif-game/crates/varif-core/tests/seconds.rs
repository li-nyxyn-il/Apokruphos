//! The real-time clock to the second: town walks move every game second,
//! so where the party stands is where the clock has walked it, and a new
//! order starts from there.

mod common;
use common::FIRST_LEG;
use varif_core::{
    load_world, Command, Event, Replay, ReplayEntry, TimeMode, World, SUBCELLS_PER_CELL,
    WALK_CELLS_PER_MINUTE,
};

fn realtime() -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    world
        .apply(Command::SetTimeMode {
            mode: TimeMode::RealTime,
        })
        .unwrap();
    world
}

/// Sixteenths of a cell walked in `seconds`, rounded down.
fn walked_in(seconds: u32) -> u32 {
    seconds * WALK_CELLS_PER_MINUTE * SUBCELLS_PER_CELL as u32 / 60
}

#[test]
fn a_real_time_town_walk_moves_every_game_second() {
    let mut world = realtime();
    world.apply(Command::MoveTo { cell: (8, 4) }).unwrap();
    let start = world.party_pos;

    let moved = world.advance_seconds(1);
    assert_eq!(moved.minutes, 0);
    assert_eq!(world.second, 1);
    assert_eq!(world.town_walk.as_ref().unwrap().walked, walked_in(1));
    assert_ne!(world.party_pos, start);

    world.advance_seconds(2);
    assert_eq!(world.town_walk.as_ref().unwrap().walked, walked_in(3));
    assert_eq!((world.minute, world.second), (0, 3));
}

#[test]
fn a_new_order_mid_walk_starts_where_the_clock_has_walked_the_party() {
    let mut world = realtime();
    world.apply(Command::MoveTo { cell: (8, 4) }).unwrap();
    let first = world.town_walk.clone().unwrap().path;
    // Six seconds is four cells, well short of a minute.
    world.advance_seconds(6);
    assert_eq!(world.minute, 0);
    assert_eq!(world.party_cell(), Some(first[4]));

    world.apply(Command::MoveTo { cell: (4, 3) }).unwrap();
    let second = world.town_walk.clone().unwrap().path;
    assert_eq!(second[0], first[4]);
}

#[test]
fn a_walk_arrives_on_the_second_it_ends() {
    let mut world = realtime();
    world.apply(Command::MoveTo { cell: (8, 4) }).unwrap();
    let cells = world.town_walk.as_ref().unwrap().steps();
    let length = cells * SUBCELLS_PER_CELL as u32;
    let mut seconds = 0;
    let mut arrived = Vec::new();
    while world.town_walk.is_some() {
        arrived = world.advance_seconds(1).events;
        seconds += 1;
    }
    assert_eq!(seconds, (1..).find(|s| walked_in(*s) >= length).unwrap());
    assert!(arrived
        .iter()
        .any(|event| matches!(event, Event::Walked { .. })));
    assert_eq!(world.party_cell(), Some((8, 4)));
    assert_eq!(world.minute, 0);
}

#[test]
fn sixty_seconds_roll_the_minute() {
    let mut world = realtime();
    let moved = world.advance_seconds(59);
    assert_eq!(moved.minutes, 0);
    assert_eq!((world.minute, world.second), (0, 59));
    let moved = world.advance_seconds(2);
    assert_eq!(moved.minutes, 1);
    assert_eq!((world.minute, world.second), (1, 1));
}

#[test]
fn turn_based_seconds_pass_nothing() {
    let mut world = load_world(FIRST_LEG).unwrap();
    let before = world.clone();
    let moved = world.advance_seconds(90);
    assert_eq!(moved.minutes, 0);
    assert_eq!(world, before);
}

#[test]
fn seconds_in_many_calls_make_the_same_world_as_in_one() {
    let mut split = realtime();
    split.apply(Command::MoveTo { cell: (14, 2) }).unwrap();
    let mut whole = split.clone();
    for _ in 0..125 {
        split.advance_seconds(1);
    }
    whole.advance_seconds(125);
    assert_eq!(split, whole);
    assert_eq!((whole.minute, whole.second), (2, 5));
}

#[test]
fn a_real_time_walk_tires_the_party_as_a_turn_based_one_does() {
    let mut turns = load_world(FIRST_LEG).unwrap();
    turns.apply(Command::MoveTo { cell: (8, 4) }).unwrap();
    // The walk spent its minute; the rest of the minute is nothing.
    assert_eq!(turns.minute, 1);

    let mut real = realtime();
    real.apply(Command::MoveTo { cell: (8, 4) }).unwrap();
    real.advance_seconds(60);
    assert_eq!(real.minute, 1);

    // Fatigue is on each member's sheet.
    assert_eq!(real.people, turns.people);
}

#[test]
fn the_replay_records_seconds_as_one_running_entry() {
    let mut world = realtime();
    let mut replay = Replay::new(&world);
    replay
        .apply(&mut world, Command::MoveTo { cell: (8, 4) })
        .unwrap();
    replay.advance_seconds(&mut world, 20);
    replay.advance_seconds(&mut world, 25);
    assert_eq!(
        replay.entries.last(),
        Some(&ReplayEntry::Seconds { seconds: 45 })
    );
    replay
        .apply(&mut world, Command::MoveTo { cell: (4, 3) })
        .unwrap();
    replay.advance_seconds(&mut world, 30);
    assert_eq!(replay.entries.len(), 4);
    assert_eq!(replay.replay().unwrap(), world);
}
