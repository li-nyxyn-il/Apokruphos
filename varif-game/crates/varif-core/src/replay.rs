//! The replay log: what a run did, so it can be played again exactly.
//!
//! The world changes only through [`World::apply`], [`World::advance`] and
//! their like, and all are deterministic. So a run is its starting world plus the list
//! of commands and advances, in order. In real time, history depends on when
//! commands land between passive minutes, which is why the advances are
//! logged too and not only the commands.

use crate::character::drop_repeated_tongues;
use crate::command::{AdvanceKind, ClockAdvance, Command, CommandError, Event};
use crate::pump::is_running;
use crate::world::World;
use serde::{Deserialize, Serialize};
use std::fmt;

/// One thing that changed the world.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplayEntry {
    /// A command the world accepted.
    Command(Command),
    /// A call to [`World::advance`] that moved the clock: `minutes` is what
    /// was asked for, as the host asked it.
    Advance { minutes: u32, kind: AdvanceKind },
    /// Real-time seconds passed with [`World::advance_seconds`]. Seconds
    /// with nothing else between them are kept as one entry, which plays
    /// back the same as the calls that made it.
    Seconds { seconds: u32 },
    /// Real-time seconds people idled through while the turn-based clock
    /// waited ([`World::let_idle`]), kept together as seconds are.
    Idled { seconds: u32 },
}

/// A run: the world it started from and everything that changed it since.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Replay {
    pub start: World,
    pub entries: Vec<ReplayEntry>,
}

/// A recorded command that the replayed world refused, so the log does not
/// fit the world it says it started from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayError {
    /// The place of the entry in [`Replay::entries`].
    pub entry: usize,
    pub error: CommandError,
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "entry {} of the replay was refused: {}",
            self.entry, self.error
        )
    }
}

impl std::error::Error for ReplayError {}

impl Replay {
    /// An empty log starting from a copy of `world`.
    pub fn new(world: &World) -> Replay {
        Replay {
            start: world.clone(),
            entries: Vec::new(),
        }
    }

    /// Applies `command` to `world` and records it if the world accepts it.
    /// A refused command changed nothing, so it is not recorded.
    pub fn apply(
        &mut self,
        world: &mut World,
        command: Command,
    ) -> Result<Vec<Event>, CommandError> {
        let events = world.apply(command.clone())?;
        self.entries.push(ReplayEntry::Command(command));
        Ok(events)
    }

    /// Advances `world` and records the call if it moved the clock.
    pub fn advance(&mut self, world: &mut World, minutes: u32, kind: AdvanceKind) -> ClockAdvance {
        let moved = world.advance(minutes, kind);
        if moved.minutes > 0 {
            self.entries.push(ReplayEntry::Advance { minutes, kind });
        }
        moved
    }

    /// Passes real-time `seconds` on `world` and records them if the clock
    /// is running, adding them to the last entry when that is seconds too.
    pub fn advance_seconds(&mut self, world: &mut World, seconds: u32) -> ClockAdvance {
        let recorded = seconds > 0 && is_running(world);
        let moved = world.advance_seconds(seconds);
        if recorded {
            match self.entries.last_mut() {
                Some(ReplayEntry::Seconds { seconds: before }) => *before += seconds,
                _ => self.entries.push(ReplayEntry::Seconds { seconds }),
            }
        }
        moved
    }

    /// Lets people idle on `world` for `seconds` and records them if anyone
    /// may, adding them to the last entry when that is idling too.
    pub fn let_idle(&mut self, world: &mut World, seconds: u32) {
        if seconds == 0 || !world.may_idle() {
            return;
        }
        world.let_idle(seconds);
        match self.entries.last_mut() {
            Some(ReplayEntry::Idled { seconds: before }) => *before += seconds,
            _ => self.entries.push(ReplayEntry::Idled { seconds }),
        }
    }

    /// Plays every entry on a copy of the start and returns the world it
    /// makes, which is the world the run reached.
    pub fn replay(&self) -> Result<World, ReplayError> {
        let mut world = self.start.clone();
        for (entry, step) in self.entries.iter().enumerate() {
            match step {
                ReplayEntry::Command(command) => {
                    world
                        .apply(command.clone())
                        .map_err(|error| ReplayError { entry, error })?;
                }
                ReplayEntry::Advance { minutes, kind } => {
                    world.advance(*minutes, *kind);
                }
                ReplayEntry::Seconds { seconds } => {
                    world.advance_seconds(*seconds);
                }
                ReplayEntry::Idled { seconds } => world.let_idle(*seconds),
            }
        }
        Ok(world)
    }

    /// Writes the log as text, for saving.
    pub fn to_ron(&self) -> Result<String, String> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| e.to_string())
    }

    /// Reads a log written by [`Replay::to_ron`]. The start is settled the
    /// way [`World::from_ron`] settles a save.
    pub fn from_ron(text: &str) -> Result<Replay, String> {
        let mut replay: Replay = ron::from_str(text).map_err(|e| e.to_string())?;
        replay.start.settle_after_reading();
        for entry in &mut replay.entries {
            if let ReplayEntry::Command(Command::ConfigurePlayer(setup)) = entry {
                drop_repeated_tongues(&mut setup.tongues);
            }
        }
        Ok(replay)
    }
}
