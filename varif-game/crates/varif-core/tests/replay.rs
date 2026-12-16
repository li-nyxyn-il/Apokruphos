//! The replay log: every command and every passive advance, so a run can be
//! played again from its start and come out the same.

mod common;
use common::FIRST_LEG;
use varif_core::{
    load_world, AdvanceKind, Command, CommandError, GameMinutes, Replay, ReplayEntry, ReplayError,
    TimeMode, World,
};

fn first_leg() -> World {
    load_world(FIRST_LEG).unwrap()
}

/// Plays a short run through the log: town walks in both clock modes, a wait
/// across the hours, passive minutes and a day on the road.
fn recorded_run() -> (World, Replay) {
    let mut world = first_leg();
    let mut replay = Replay::new(&world);
    let here = world.party_at;
    let palace = world.place(here).unwrap().find_site("palace").unwrap();
    let falls = world.find_place("falls").unwrap();

    replay
        .apply(&mut world, Command::MoveTo { cell: (8, 7) })
        .unwrap();
    replay
        .apply(
            &mut world,
            Command::SetTimeMode {
                mode: TimeMode::RealTime,
            },
        )
        .unwrap();
    replay
        .apply(&mut world, Command::Walk { to: palace })
        .unwrap();
    replay.advance(&mut world, 3, AdvanceKind::Elapsed);
    replay
        .apply(&mut world, Command::Wait { hours: 5 })
        .unwrap();
    replay.advance(&mut world, 90, AdvanceKind::Elapsed);
    replay
        .apply(
            &mut world,
            Command::Travel {
                to: falls,
                time: GameMinutes::from_hours(8),
            },
        )
        .unwrap();
    (world, replay)
}

/// A replayed log reproduces the world exactly, also after the log is
/// written and read back.
#[test]
fn a_replayed_log_reproduces_the_world_exactly() {
    let (world, replay) = recorded_run();
    assert_eq!(replay.entries.len(), 7);
    let played = replay.replay().unwrap();
    assert_eq!(played.party_pos, world.party_pos);
    assert_eq!(played, world);
    // Written and read back, the log is the same and still plays the same.
    let read = Replay::from_ron(&replay.to_ron().unwrap()).unwrap();
    assert_eq!(read, replay);
    assert_eq!(read.replay().unwrap(), world);
}

#[test]
fn refused_commands_and_idle_minutes_are_not_recorded() {
    let mut world = first_leg();
    let mut replay = Replay::new(&world);
    assert_eq!(
        replay.apply(&mut world, Command::Wait { hours: 0 }),
        Err(CommandError::BadWait)
    );
    let moved = replay.advance(&mut world, 30, AdvanceKind::Elapsed);
    assert_eq!(moved.minutes, 0, "turn-based ignores passive minutes");
    assert!(replay.entries.is_empty());

    replay.apply(&mut world, Command::Step).unwrap();
    replay.advance(&mut world, 2, AdvanceKind::Spend);
    assert_eq!(
        replay.entries,
        [
            ReplayEntry::Command(Command::Step),
            ReplayEntry::Advance {
                minutes: 2,
                kind: AdvanceKind::Spend
            },
        ]
    );
}

#[test]
fn a_log_that_does_not_fit_its_start_names_the_entry() {
    let mut replay = Replay::new(&first_leg());
    replay.entries = vec![
        ReplayEntry::Command(Command::Step),
        ReplayEntry::Command(Command::Wait { hours: 0 }),
    ];
    assert_eq!(
        replay.replay(),
        Err(ReplayError {
            entry: 1,
            error: CommandError::BadWait
        })
    );
}
