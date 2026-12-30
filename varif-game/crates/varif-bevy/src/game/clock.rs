//! The real-time clock (design, "The hour clock and NPC schedules").
//!
//! In real-time mode each frame's seconds go to the world clock through
//! [`varif_core::pump::apply_elapsed_frame`], and through the [`GameLog`] so the run replays exactly.
//! Its events join the [`CoreEvent`] stream. The clock waits while the
//! playback queue plays, so the world never runs ahead of what is shown, and
//! while the player reads the journal or trades.
//!
//! While the turn-based clock waits for an order, the same seconds let
//! people idle ([`varif_core::idle`]): they saunter about and the hour stands
//! still.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use varif_core::command::game_seconds;
use varif_core::pump::{apply_elapsed_frame, is_running};

use super::commands::{apply_commands, CoreEvent};
use super::mode::Mode;
use super::playback::PlaybackQueue;
use super::travel::OpenPages;
use super::world_res::{GameLog, GameWorld};
use super::GameSet;

/// Real milliseconds not yet a whole game second.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClockCarry(pub u128);

/// Game seconds the real-time clock has moved that the creatures on the
/// ground have not lived through yet ([`super::level`] takes them).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GroundSeconds(pub u32);

/// While this is here no time passes by itself, not even for people to idle
/// in: the view's capture draws the same frames every time.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct ClockHeld;

/// Runs the world clock in real time.
pub struct ClockPlugin;

impl Plugin for ClockPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ClockCarry>()
            .init_resource::<GroundSeconds>()
            .add_systems(
                Update,
                pump_clock
                    .in_set(GameSet::Command)
                    .after(apply_commands)
                    .run_if(resource_exists::<GameWorld>)
                    .run_if(not(resource_exists::<ClockHeld>))
                    .run_if(not(in_state(Mode::Title)))
                    .run_if(not(in_state(Mode::Editor))),
            );
    }
}

/// The real time [`pump_clock`] carries between frames: what is left of
/// the last game second, and the seconds owed to the walked ground.
#[derive(SystemParam)]
pub(crate) struct ClockCarries<'w> {
    carry: ResMut<'w, ClockCarry>,
    ground: ResMut<'w, GroundSeconds>,
}

pub(crate) fn pump_clock(
    time: Res<Time>,
    queue: Option<Res<PlaybackQueue>>,
    (pages, auto): (OpenPages, Option<Res<super::auto_walk::AutoWalk>>),
    mut game: ResMut<GameWorld>,
    mut log: ResMut<GameLog>,
    carries: ClockCarries,
    mut events: MessageWriter<CoreEvent>,
) {
    let ClockCarries {
        mut carry,
        mut ground,
    } = carries;
    if queue.is_some_and(|queue| queue.0.busy()) || pages.any() {
        return;
    }
    let frame_seconds = time.delta_secs();
    let added = if frame_seconds.is_finite() && frame_seconds > 0.0 {
        (frame_seconds * 1000.0).round() as u128
    } else {
        0
    };
    let next_carry = carry.0.saturating_add(added);
    if !is_running(&game.0) {
        // The turn-based clock waits for orders, and people idle meanwhile.
        let (seconds, left) = match game.0.may_idle() {
            true => ((next_carry / 1000) as u32, next_carry % 1000),
            false => (0, 0),
        };
        if carry.0 != left {
            carry.0 = left;
        }
        if seconds > 0 {
            log.0.let_idle(&mut game.0, seconds);
        }
        return;
    }
    // A party walking its way by itself pays for the ground it covers, and for
    // nothing else: how fast that goes by must not change the time it takes.
    if auto.is_some_and(|auto| auto.is_moving()) {
        return;
    }
    let (seconds, _) = game_seconds(next_carry, game.0.time_scale);
    if seconds == 0 {
        if carry.0 != next_carry {
            carry.0 = next_carry;
        }
        return;
    }
    let advance = apply_elapsed_frame(&mut game.0, &mut log.0, &mut carry.0, frame_seconds);
    ground.0 = ground.0.saturating_add(seconds);
    events.write_batch(advance.events.into_iter().map(CoreEvent));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::playback::PlaybackPlugin;
    use crate::game::testing::first_leg;
    use crate::game::{GameCommand, GamePlugin, InsertWorld};
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;
    use varif_core::{Command, ReplayEntry, TimeMode};

    /// A game past the title, where each update is `seconds` of real time.
    fn clock_app(seconds: u64) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, GamePlugin, PlaybackPlugin, ClockPlugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs(
                seconds,
            )))
            .insert_world(first_leg());
        // Bevy caps a frame at a quarter second unless told otherwise.
        app.world_mut()
            .resource_mut::<Time<Virtual>>()
            .set_max_delta(Duration::from_secs(seconds));
        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Strategic);
        app.update();
        app.update();
        app
    }

    fn minutes(app: &App) -> u32 {
        let world = &app.world().resource::<GameWorld>().0;
        world.hour * 60 + world.minute
    }

    /// Turn-based time waits for commands; real time runs a game minute a
    /// real minute, and is logged so that the log replays to the world.
    #[test]
    fn real_time_runs_a_game_minute_a_real_minute_and_is_logged() {
        let mut app = clock_app(60);
        let start = minutes(&app);
        for _ in 0..5 {
            app.update();
        }
        assert_eq!(minutes(&app), start, "turn-based time waits");
        let idled = app.world().resource::<GameWorld>().0.idle_clock;
        assert!(idled >= 300, "people idle meanwhile: {idled}");
        app.world_mut()
            .write_message(GameCommand(Command::SetTimeMode {
                mode: TimeMode::RealTime,
            }));
        app.update();
        let before = minutes(&app);
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(minutes(&app), before + 3);

        let log = &app.world().resource::<GameLog>().0;
        assert!(log
            .entries
            .iter()
            .any(|entry| matches!(entry, ReplayEntry::Seconds { .. })));
        let replayed = log.replay().unwrap();
        assert!(replayed == app.world().resource::<GameWorld>().0);
    }

    #[test]
    fn the_clock_waits_while_the_queue_plays() {
        let mut app = clock_app(60);
        app.world_mut()
            .write_message(GameCommand(Command::SetTimeMode {
                mode: TimeMode::RealTime,
            }));
        app.update();
        let before = minutes(&app);
        // A beat that never ends: an encounter card nobody has read.
        let at = app.world().resource::<GameWorld>().0.party_at;
        app.world_mut()
            .resource_mut::<PlaybackQueue>()
            .0
            .push([crate::game::playback::Beat::Encounter { from: at, to: at }]);
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(minutes(&app), before);
    }

    #[test]
    fn editor_mode_does_not_advance_the_clock() {
        let mut app = clock_app(60);
        app.world_mut()
            .write_message(GameCommand(Command::SetTimeMode {
                mode: TimeMode::RealTime,
            }));
        app.update();
        let before = minutes(&app);
        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Editor);
        for _ in 0..4 {
            app.update();
        }
        assert_eq!(minutes(&app), before);
    }

    #[test]
    fn loading_a_world_resets_the_clock_carry() {
        let mut app = clock_app(60);
        app.world_mut().resource_mut::<ClockCarry>().0 = 750;
        app.world_mut()
            .write_message(crate::game::LoadWorld(Box::new(first_leg())));
        app.update();
        assert_eq!(app.world().resource::<ClockCarry>().0, 0);
    }
}
