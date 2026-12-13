//! The clock pump every host shares: a frame's real seconds become game
//! minutes through the world's time scale, and the advance is recorded.

mod common;
use common::FIRST_LEG;
use std::time::Duration;
use varif_core::{
    apply_elapsed_frame, elapsed_game_seconds, is_running, load_world, until_next_minute, Command,
    Event, Replay, ReplayEntry, TimeMode, World,
};

fn loaded() -> World {
    load_world(FIRST_LEG).expect("the first leg data should load")
}

fn realtime() -> (World, Replay) {
    let mut world = loaded();
    let mut replay = Replay::new(&world);
    replay
        .apply(
            &mut world,
            Command::SetTimeMode {
                mode: TimeMode::RealTime,
            },
        )
        .unwrap();
    (world, replay)
}

#[test]
fn sixty_one_second_frames_pass_one_minute() {
    let (mut world, mut replay) = realtime();
    let mut carry = 0;
    for _ in 0..59 {
        let moved = apply_elapsed_frame(&mut world, &mut replay, &mut carry, 1.0);
        assert_eq!(moved.minutes, 0);
    }
    assert_eq!((world.hour, world.minute), (0, 0));

    let moved = apply_elapsed_frame(&mut world, &mut replay, &mut carry, 1.0);
    assert_eq!(moved.minutes, 1);
    assert_eq!((world.hour, world.minute), (0, 1));
    assert_eq!(carry, 0);
}

#[test]
fn every_frame_that_moves_the_clock_is_recorded() {
    let (mut world, mut replay) = realtime();
    let mut carry = 0;
    apply_elapsed_frame(&mut world, &mut replay, &mut carry, 0.5);
    apply_elapsed_frame(&mut world, &mut replay, &mut carry, 150.0);
    // Half a second is no game second yet; the rest is 150 of them.
    assert_eq!(
        replay.entries.last(),
        Some(&ReplayEntry::Seconds { seconds: 150 })
    );
    assert_eq!((world.minute, world.second), (2, 30));
    assert_eq!(replay.entries.len(), 2, "the mode switch and one frame");
    assert_eq!(replay.replay().unwrap(), world);
}

#[test]
fn one_real_second_at_sixty_times_is_one_game_minute() {
    let (mut world, mut replay) = realtime();
    replay
        .apply(&mut world, Command::SetTimeScale { scale: 60 })
        .unwrap();
    let mut carry = 0;
    let moved = apply_elapsed_frame(&mut world, &mut replay, &mut carry, 1.0);
    assert_eq!(moved.minutes, 1);
    assert_eq!((world.hour, world.minute), (0, 1));
    assert_eq!(carry, 0);

    let (mut slower, mut replay) = realtime();
    let mut carry = 0;
    let moved = apply_elapsed_frame(&mut slower, &mut replay, &mut carry, 1.0);
    assert_eq!(moved.minutes, 0);
    assert_eq!(slower.minute, 0);
}

#[test]
fn a_predicted_frame_slice_is_not_yet_a_minute() {
    let (mut world, mut replay) = realtime();
    let mut carry = 0;
    let moved = apply_elapsed_frame(&mut world, &mut replay, &mut carry, 1.0 / 60.0);
    assert_eq!(moved.minutes, 0);
    assert_eq!(world.minute, 0);
}

#[test]
fn a_day_of_frame_time_rolls_the_date_through_advance() {
    let (mut world, mut replay) = realtime();
    let start = world.date;
    let mut carry = 0;
    let moved = apply_elapsed_frame(&mut world, &mut replay, &mut carry, 24.0 * 60.0 * 60.0);
    assert_eq!(moved.minutes, 24 * 60);
    assert_eq!(world.date, start.next_day());
    assert_eq!((world.hour, world.minute), (0, 0));
    assert!(moved
        .events
        .iter()
        .any(|event| matches!(event, Event::DayPassed { date } if *date == world.date)));
}

#[test]
fn turn_based_frames_pass_no_minutes() {
    let mut world = loaded();
    let mut replay = Replay::new(&world);
    let before = world.clone();
    let mut carry = 45_000;
    assert!(!is_running(&world));
    let moved = apply_elapsed_frame(&mut world, &mut replay, &mut carry, 3600.0);
    assert_eq!(moved.minutes, 0);
    assert!(moved.events.is_empty());
    assert!(!moved.stopped);
    assert_eq!(world, before);
    assert_eq!(carry, 0);
    assert!(replay.entries.is_empty());
}

#[test]
fn a_paused_clock_drops_the_gap_instead_of_saving_it() {
    let (mut world, mut replay) = realtime();
    world.clock_paused = true;
    let mut carry = 0;
    let moved = apply_elapsed_frame(&mut world, &mut replay, &mut carry, 120.0);
    assert_eq!(moved.minutes, 0);
    assert_eq!((world.hour, world.minute), (0, 0));
    assert_eq!(carry, 0);

    world.clock_paused = false;
    let moved = apply_elapsed_frame(&mut world, &mut replay, &mut carry, 60.0);
    assert_eq!(moved.minutes, 1);
    assert_eq!(world.minute, 1);
}

#[test]
fn the_wake_waits_out_the_seconds_not_yet_a_minute() {
    let mut world = loaded();
    assert_eq!(until_next_minute(&world, 0), Duration::from_secs(60));
    world.second = 30;
    assert_eq!(until_next_minute(&world, 0), Duration::from_secs(30));
    assert_eq!(
        until_next_minute(&world, 500),
        Duration::from_millis(29_500)
    );
    world.second = 0;
    world.time_scale = 60;
    assert_eq!(until_next_minute(&world, 0), Duration::from_secs(1));
}

#[test]
fn elapsed_seconds_keep_the_part_short_of_a_second() {
    let (world, _) = realtime();
    let mut carry = 0;
    assert_eq!(elapsed_game_seconds(&world, &mut carry, 0.4), 0);
    assert_eq!(carry, 400);
    assert_eq!(elapsed_game_seconds(&world, &mut carry, 1.7), 2);
    assert_eq!(carry, 100);
}

#[test]
fn elapsed_seconds_drop_the_carry_while_the_clock_is_paused() {
    let (mut world, _) = realtime();
    let mut carry = 700;
    world.clock_paused = true;
    assert_eq!(elapsed_game_seconds(&world, &mut carry, 30.0), 0);
    assert_eq!(carry, 0, "paused time does not arrive later");
}
