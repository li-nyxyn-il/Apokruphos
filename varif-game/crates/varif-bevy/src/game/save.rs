//! Saving and loading in the Bevy game (Pixel Vista roadmap step 70): F5
//! writes the game to `save.ron`, F9 reads it back, with the party where it
//! stood on the ground when it had dropped in.
//!
//! The game also saves itself (Death and Capture, S1): before every fight
//! and after every night's sleep, each to a file of its own beside
//! `save.ron`, so neither ever touches the player's save. Shift+F9 goes back
//! to the newer of the two, and the closing page
//! ([`crate::render::closing`]) offers both. Every file is written beside
//! itself first and then put in place, so a failed write keeps the old one.
//!
//! The save is the core's [`GameSave`]: the whole world, and the bubble's
//! own state when the party has dropped in. Loading replaces the world (a
//! new [`super::WorldGeneration`]); once its ground is built,
//! [`super::level`] puts the saved bubble back, so a save reloads to the
//! same state. On the web build there are no files, so both keys only say
//! that saving is not available there, and the two autosaves last as long as
//! the page is open.

use std::path::{Path, PathBuf};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use varif_core::{Event, GameSave, TerrainEdits, World as VarifWorld};

use super::level::{ActiveBubble, LevelAction, WorldGround};
use super::mode::Mode;
use super::travel::HudNote;
use super::{CoreEvent, GameCommand, GameWorld, LoadWorld, WorldGeneration};

/// Where F5 writes and F9 reads. `save.ron` in the folder the game runs in,
/// as the CLI defaults to.
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct SavePath(pub PathBuf);

impl Default for SavePath {
    fn default() -> Self {
        SavePath(PathBuf::from("save.ron"))
    }
}

impl SavePath {
    /// The file an autosave goes to: `save-before-fight.ron` beside
    /// `save.ron`.
    pub fn of(&self, which: Autosave) -> PathBuf {
        let stem = self.0.file_stem().unwrap_or_default().to_string_lossy();
        let kind = match which {
            Autosave::BeforeFight => "before-fight",
            Autosave::LastNight => "last-night",
        };
        self.0.with_file_name(format!("{stem}-{kind}.ron"))
    }
}

/// The saves the game makes by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Autosave {
    /// The world just before the last fight began.
    BeforeFight,
    /// The world on waking from the last night's sleep.
    LastNight,
}

/// Put in the app to have autosaves written to files too. Without it, as on
/// the web and in tests, they are only kept in memory.
#[derive(Resource)]
pub struct AutosaveFiles;

/// The autosaves made since the game was opened.
#[derive(Resource, Default)]
pub struct Autosaves {
    before_fight: Option<GameSave>,
    last_night: Option<GameSave>,
    /// The one made last.
    latest: Option<Autosave>,
    /// The world as it was before anything this frame could start a fight.
    snapshot: Option<Snapshot>,
}

/// See [`remember_the_world`].
struct Snapshot {
    minute: u64,
    generation: u32,
    save: GameSave,
}

impl Autosaves {
    pub fn get(&self, which: Autosave) -> Option<&GameSave> {
        match which {
            Autosave::BeforeFight => self.before_fight.as_ref(),
            Autosave::LastNight => self.last_night.as_ref(),
        }
    }

    fn keep(&mut self, which: Autosave, save: GameSave) {
        self.latest = Some(which);
        match which {
            Autosave::BeforeFight => self.before_fight = Some(save),
            Autosave::LastNight => self.last_night = Some(save),
        }
    }
}

/// The world as the game opened with it, for a new game.
#[derive(Resource)]
pub struct FreshWorld(pub Box<VarifWorld>);

pub fn keep_the_fresh_world(mut commands: Commands, game: Res<GameWorld>) {
    commands.insert_resource(FreshWorld(Box::new(game.0.clone())));
}

/// A save or a load, from the keys, the closing page or a test.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveAction {
    Save,
    Load,
    /// Back to one autosave.
    LoadAuto(Autosave),
    /// Back to the newer autosave.
    LoadNewestAuto,
    /// Back to the title, to begin again.
    NewGame,
}

/// A loaded save whose bubble waits for the loaded world's ground.
#[derive(Resource, Default)]
pub struct PendingGround(pub Option<GameSave>);

/// F5 saves, F9 loads and Shift+F9 loads the newer autosave, outside the title screen and the editor.
pub fn read_save_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mode: Option<Res<State<Mode>>>,
    mut actions: MessageWriter<SaveAction>,
) {
    let Some(keys) = keys else {
        return;
    };
    if matches!(
        mode.as_deref().map(|m| *m.get()),
        Some(Mode::Title | Mode::Editor)
    ) {
        return;
    }
    if keys.just_pressed(KeyCode::F5) {
        actions.write(SaveAction::Save);
    }
    if keys.just_pressed(KeyCode::F9) {
        let auto = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        actions.write(if auto {
            SaveAction::LoadNewestAuto
        } else {
            SaveAction::Load
        });
    }
}

/// What a save writes: the world, the bubble the party walks, and the
/// ground with its sculpted edits.
#[derive(SystemParam)]
pub struct SaveSource<'w> {
    game: Res<'w, GameWorld>,
    bubble: Res<'w, ActiveBubble>,
    ground: Option<Res<'w, WorldGround>>,
}

impl SaveSource<'_> {
    /// The game as it stands, as a save.
    fn save(&self) -> GameSave {
        let none = TerrainEdits::new();
        let edits = self.ground.as_ref().map_or(&none, |g| &g.gen.maps.edits);
        GameSave::new(&self.game.0, self.bubble.0.as_ref(), edits)
    }
}

/// Writes `text` to `path` by way of a file beside it, so that a write that
/// fails half way leaves what was there.
pub fn write_in_place(path: &Path, text: &str) -> std::io::Result<()> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let written = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        std::fs::remove_file(&part).ok();
    }
    written
}

fn write_save(path: &Path, save: &GameSave) -> Result<(), String> {
    let text = save.to_ron()?;
    write_in_place(path, &text).map_err(|e| e.to_string())
}

fn read_save(path: &Path) -> Result<GameSave, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    GameSave::from_ron(&text)
}

/// The autosave file written last, when there is one.
fn newest_file(path: &SavePath) -> Option<Autosave> {
    [Autosave::BeforeFight, Autosave::LastNight]
        .into_iter()
        .filter_map(|which| {
            let changed = std::fs::metadata(path.of(which)).ok()?.modified().ok()?;
            Some((changed, which))
        })
        .max_by_key(|(changed, _)| *changed)
        .map(|(_, which)| which)
}

/// What a load changes: the world, the bubble waiting for its ground, and
/// for a new game the mode.
#[derive(SystemParam)]
pub struct LoadInto<'w> {
    pending: ResMut<'w, PendingGround>,
    loads: MessageWriter<'w, LoadWorld>,
    next: ResMut<'w, NextState<Mode>>,
}

impl LoadInto<'_> {
    fn load(&mut self, save: GameSave) {
        self.loads.write(LoadWorld(Box::new(save.world.clone())));
        self.pending.0 = save.ground.is_some().then_some(save);
    }
}

/// Writes or reads a save. A load sends the world as a [`LoadWorld`] and
/// leaves its bubble in [`PendingGround`].
pub fn run_save_actions(
    path: Res<SavePath>,
    source: SaveSource,
    mut autosaves: ResMut<Autosaves>,
    fresh: Option<Res<FreshWorld>>,
    mut into: LoadInto,
    mut note: Option<ResMut<HudNote>>,
    mut actions: MessageReader<SaveAction>,
) {
    for action in actions.read() {
        let shown = path.0.display();
        let auto = match action {
            SaveAction::LoadAuto(which) => Some(*which),
            SaveAction::LoadNewestAuto => autosaves.latest.or_else(|| newest_file(&path)),
            _ => None,
        };
        let message = match action {
            SaveAction::NewGame => {
                let Some(fresh) = fresh.as_ref() else {
                    continue;
                };
                into.loads.write(LoadWorld(fresh.0.clone()));
                into.pending.0 = None;
                into.next.set(Mode::Title);
                *autosaves = Autosaves::default();
                None
            }
            SaveAction::LoadAuto(_) | SaveAction::LoadNewestAuto => Some(match auto {
                None => "The game has not saved itself yet.".to_string(),
                Some(which) => {
                    let words = match which {
                        Autosave::BeforeFight => "before the fight",
                        Autosave::LastNight => "the last night's sleep",
                    };
                    let kept = autosaves.get(which).cloned();
                    match kept.map_or_else(|| read_save(&path.of(which)), Ok) {
                        Ok(save) => {
                            into.load(save);
                            format!("Back to {words}.")
                        }
                        Err(error) => format!("Could not go back to {words}: {error}."),
                    }
                }
            }),
            // The browser build has no files to write or read.
            _ if cfg!(target_arch = "wasm32") => {
                Some("Saving and loading are not available in the browser build.".to_string())
            }
            // It would only write over a save worth going back to.
            SaveAction::Save if source.game.0.pylgrym_dead() => {
                Some("The Pylgrym is dead: there is nothing to save.".to_string())
            }
            SaveAction::Save => Some(match write_save(&path.0, &source.save()) {
                Ok(()) => format!("Saved to {shown}."),
                Err(error) => format!("Could not save to {shown}: {error}."),
            }),
            SaveAction::Load => Some(match read_save(&path.0) {
                Ok(save) => {
                    into.load(save);
                    format!("Loaded {shown}.")
                }
                Err(error) => format!("Could not load {shown}: {error}."),
            }),
        };
        if let Some(note) = note.as_mut() {
            note.0 = message;
        }
    }
}

/// What can change the world this frame.
#[derive(SystemParam)]
pub struct Stirring<'w, 's> {
    commands: MessageReader<'w, 's, GameCommand>,
    levels: MessageReader<'w, 's, LevelAction>,
}

/// Keeps the world as it is before this frame's commands, in case one of
/// them starts a fight: a fight is only known of once it has begun. The
/// clock alone can bring one too, so the copy is never more than a game
/// minute old.
pub fn remember_the_world(
    source: SaveSource,
    pending: Res<PendingGround>,
    generation: Res<WorldGeneration>,
    mut stirring: Stirring,
    mut autosaves: ResMut<Autosaves>,
) {
    let stirred = stirring.commands.read().count() + stirring.levels.read().count() > 0;
    let world = &source.game.0;
    // A loaded world whose ground is not back yet waits for it.
    if world.fight.is_some() || world.pylgrym_dead() || pending.0.is_some() {
        return;
    }
    let minute = world.absolute_minute();
    let stale = autosaves
        .snapshot
        .as_ref()
        .is_none_or(|kept| kept.minute != minute || kept.generation != generation.0);
    if stirred || stale || source.bubble.is_changed() {
        autosaves.snapshot = Some(Snapshot {
            minute,
            generation: generation.0,
            save: source.save(),
        });
    }
}

/// Makes the autosaves: of the world before a fight, once one begins, and
/// of the world after a night's sleep. A night that ends in a fight makes
/// only the first.
pub fn autosave(
    source: SaveSource,
    path: Res<SavePath>,
    files: Option<Res<AutosaveFiles>>,
    mut events: MessageReader<CoreEvent>,
    mut autosaves: ResMut<Autosaves>,
    mut note: Option<ResMut<HudNote>>,
) {
    let (mut began, mut slept) = (false, false);
    for CoreEvent(event) in events.read() {
        began |= matches!(event, Event::FightBegan { .. });
        slept |= matches!(event, Event::Slept { .. } | Event::Rested { .. });
    }
    let world = &source.game.0;
    let made = if began {
        let kept = autosaves.snapshot.take();
        kept.map(|kept| (Autosave::BeforeFight, kept.save))
    } else if slept && world.fight.is_none() && !world.pylgrym_dead() {
        Some((Autosave::LastNight, source.save()))
    } else {
        None
    };
    let Some((which, save)) = made else {
        return;
    };
    if files.is_some() {
        let file = path.of(which);
        if let Err(error) = write_save(&file, &save) {
            let text = format!(
                "The game could not save itself to {}: {error}.",
                file.display()
            );
            warn!("{text}");
            if let Some(note) = note.as_mut() {
                note.0 = Some(text);
            }
        }
    }
    autosaves.keep(which, save);
}
