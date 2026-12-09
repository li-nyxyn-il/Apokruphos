//! The one place the world changes: commands in, events out.
//!
//! Input writes [`GameCommand`]s. [`apply_commands`] applies each through
//! the replay log and writes what happened as [`CoreEvent`]s, or a
//! [`CommandRefused`] when the world refuses, which changes nothing
//! (design, "The sync layer").

use bevy::prelude::*;
use varif_core::{Command, CommandError, Event, Replay, World as VarifWorld};

use super::clock::ClockCarry;
use super::world_res::{GameLog, GameWorld, WorldGeneration};

/// A command for the world, from input or UI.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct GameCommand(pub Command);

/// Something that happened in the world.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CoreEvent(pub Event);

/// A command the world refused. The world is as it was.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CommandRefused(pub CommandError);

/// Replace the world: a new game or a load.
#[derive(Message, Clone, Debug)]
pub struct LoadWorld(pub Box<VarifWorld>);

/// Applies every [`GameCommand`] in order, recording the accepted ones in
/// the [`GameLog`].
pub fn apply_commands(
    mut game: ResMut<GameWorld>,
    mut log: ResMut<GameLog>,
    mut incoming: MessageReader<GameCommand>,
    mut events: MessageWriter<CoreEvent>,
    mut refused: MessageWriter<CommandRefused>,
) {
    for GameCommand(command) in incoming.read() {
        match log.0.apply(&mut game.0, command.clone()) {
            Ok(list) => {
                // COMBAT: there is no planning screen yet (combat spec C4),
                // so a fight is played out at once, as its own logged
                // command.
                let fight_began = list
                    .iter()
                    .any(|event| matches!(event, varif_core::Event::FightBegan { .. }));
                events.write_batch(list.into_iter().map(CoreEvent));
                if fight_began {
                    match log.0.apply(&mut game.0, varif_core::Command::AutoResolve) {
                        Ok(list) => {
                            events.write_batch(list.into_iter().map(CoreEvent));
                        }
                        Err(error) => {
                            refused.write(CommandRefused(error));
                        }
                    }
                }
            }
            Err(error) => {
                refused.write(CommandRefused(error));
            }
        }
    }
}

/// Puts each [`LoadWorld`] in place of the world, with a fresh log, resets
/// any leftover clock carry, and bumps the [`WorldGeneration`].
pub fn load_worlds(
    mut game: ResMut<GameWorld>,
    mut log: ResMut<GameLog>,
    mut generation: ResMut<WorldGeneration>,
    mut carry: Option<ResMut<ClockCarry>>,
    mut incoming: MessageReader<LoadWorld>,
) {
    for LoadWorld(world) in incoming.read() {
        game.0 = (**world).clone();
        log.0 = Replay::new(&game.0);
        if let Some(carry) = carry.as_mut() {
            carry.0 = 0;
        }
        generation.0 += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{first_leg, messages, test_app};

    fn write(app: &mut App, command: Command) {
        app.world_mut().write_message(GameCommand(command));
        app.update();
    }

    #[test]
    fn a_test_app_applies_a_command_and_sees_the_events() {
        let mut app = test_app();

        write(
            &mut app,
            Command::WriteJournal {
                text: "Set out from Sthepenhall.".into(),
            },
        );

        let events = messages::<CoreEvent>(&app);
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0].0, Event::JournalWritten { .. }));
        let game = app.world().resource::<GameWorld>();
        assert_eq!(
            game.0.journal.last().unwrap().text,
            "Set out from Sthepenhall."
        );
        assert_eq!(app.world().resource::<GameLog>().0.entries.len(), 1);
        assert!(messages::<CommandRefused>(&app).is_empty());
    }

    #[test]
    fn a_refused_command_changes_nothing_and_is_not_logged() {
        let mut app = test_app();
        let journal = app.world().resource::<GameWorld>().0.journal.len();

        write(&mut app, Command::WriteJournal { text: "  ".into() });

        assert_eq!(
            messages::<CommandRefused>(&app),
            vec![CommandRefused(CommandError::EmptyJournalEntry)]
        );
        assert!(messages::<CoreEvent>(&app).is_empty());
        assert_eq!(app.world().resource::<GameWorld>().0.journal.len(), journal);
        assert!(app.world().resource::<GameLog>().0.entries.is_empty());
    }

    #[test]
    fn commands_apply_in_the_order_they_were_written() {
        let mut app = test_app();
        for text in ["one", "two", "three"] {
            app.world_mut()
                .write_message(GameCommand(Command::WriteJournal { text: text.into() }));
        }
        app.update();
        let journal = &app.world().resource::<GameWorld>().0.journal;
        let last: Vec<&str> = journal[journal.len() - 3..]
            .iter()
            .map(|entry| entry.text.as_str())
            .collect();
        assert_eq!(last, vec!["one", "two", "three"]);
    }

    #[test]
    fn loading_a_world_bumps_the_generation_and_starts_a_fresh_log() {
        let mut app = test_app();
        write(&mut app, Command::WriteJournal { text: "old".into() });
        assert_eq!(app.world().resource::<WorldGeneration>().0, 0);

        let fresh = first_leg();
        app.world_mut()
            .write_message(LoadWorld(Box::new(fresh.clone())));
        app.update();

        assert_eq!(app.world().resource::<WorldGeneration>().0, 1);
        assert!(app.world().resource::<GameWorld>().0 == fresh);
        assert!(app.world().resource::<GameLog>().0.entries.is_empty());
    }
}
