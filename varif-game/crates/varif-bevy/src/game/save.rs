//! Saving and loading in the Bevy game (Pixel Vista roadmap step 70): F5
//! writes the game to `save.ron`, F9 reads it back, with the party where it
//! stood on the ground when it had dropped in.
//!
//! The save is the core's [`GameSave`]: the whole world, and the bubble's
//! own state when the party has dropped in. Loading replaces the world (a
//! new [`super::WorldGeneration`]); once its ground is built,
//! [`super::level`] puts the saved bubble back, so a save reloads to the
//! same state. On the web build there are no files, so both keys only say
//! that saving is not available there.

use std::path::PathBuf;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use varif_core::{GameSave, TerrainEdits};

use super::level::{ActiveBubble, WorldGround};
use super::mode::Mode;
use super::travel::HudNote;
use super::{GameWorld, LoadWorld};

/// Where F5 writes and F9 reads. `save.ron` in the folder the game runs in,
/// as the egui window and the CLI default to.
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct SavePath(pub PathBuf);

impl Default for SavePath {
    fn default() -> Self {
        SavePath(PathBuf::from("save.ron"))
    }
}

/// A save or a load, from the keys (or a test).
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveAction {
    Save,
    Load,
}

/// A loaded save whose bubble waits for the loaded world's ground.
#[derive(Resource, Default)]
pub struct PendingGround(pub Option<GameSave>);

/// F5 saves, F9 loads, outside the title screen and the editor.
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
        actions.write(SaveAction::Load);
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

/// Writes or reads the save. A load sends the world as a [`LoadWorld`] and
/// leaves its bubble in [`PendingGround`].
pub fn run_save_actions(
    path: Res<SavePath>,
    source: SaveSource,
    mut pending: ResMut<PendingGround>,
    mut note: Option<ResMut<HudNote>>,
    mut actions: MessageReader<SaveAction>,
    mut loads: MessageWriter<LoadWorld>,
) {
    let SaveSource {
        game,
        bubble,
        ground,
    } = source;
    for action in actions.read() {
        let shown = path.0.display();
        let message = match action {
            // The browser build has no files to write or read.
            _ if cfg!(target_arch = "wasm32") => {
                "Saving and loading are not available in the browser build.".to_string()
            }
            SaveAction::Save => {
                let none = TerrainEdits::new();
                let edits = ground.as_deref().map_or(&none, |g| &g.gen.maps.edits);
                match GameSave::new(&game.0, bubble.0.as_ref(), edits)
                    .to_ron()
                    .and_then(|text| std::fs::write(&path.0, text).map_err(|e| e.to_string()))
                {
                    Ok(()) => format!("Saved to {shown}."),
                    Err(error) => format!("Could not save to {shown}: {error}."),
                }
            }
            SaveAction::Load => match std::fs::read_to_string(&path.0)
                .map_err(|e| e.to_string())
                .and_then(|text| GameSave::from_ron(&text))
            {
                Ok(save) => {
                    loads.write(LoadWorld(Box::new(save.world.clone())));
                    pending.0 = save.ground.is_some().then_some(save);
                    format!("Loaded {shown}.")
                }
                Err(error) => format!("Could not load {shown}: {error}."),
            },
        };
        if let Some(note) = note.as_mut() {
            note.0 = Some(message);
        }
    }
}
