//! A Bevy front end for the Varif world model, as a library.
//!
//! The binary (`src/main.rs`) only reads its arguments and builds an app.
//! Everything else is here: [`VarifGamePlugins`] for the game, and the
//! [`editor`] that `--edit` opens.

pub mod editor;
pub mod game;

use bevy::app::PluginGroupBuilder;
use bevy::prelude::*;
use std::path::Path;
use varif_core::{load_world_with, read_factions_file, World as VarifWorld};

pub use game::{
    CommandRefused, CoreEvent, DialogueOverlay, GameCommand, GameLog, GamePlugin, GameSet,
    GameWorld, InsertWorld, LoadWorld, Mode, WorldGeneration,
};

/// The data the game loads when no path is given.
pub const DEFAULT_DATA: &str = "data/world";

/// Every plugin of the game, to add after Bevy's own.
pub struct VarifGamePlugins;

impl PluginGroup for VarifGamePlugins {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add(GamePlugin)
            .add(game::title::TitlePlugin)
    }
}

/// Loads the world at `path` with the people and factions files beside
/// it, or says why not.
pub fn load_game_world(path: &str) -> Result<VarifWorld, String> {
    let text = varif_core::read_world_text(Path::new(path))
        .map_err(|error| format!("Could not open {path}: {error}"))?;
    let people = varif_core::read_people_dir(&Path::new(path).with_file_name("people"))
        .map_err(|error| format!("Could not read the people files beside {path}: {error}"))?;
    let factions = read_factions_file(Path::new(path))
        .map_err(|error| format!("Could not read the factions file beside {path}: {error}"))?;
    load_world_with(&text, factions.as_deref(), &people)
        .map_err(|error| format!("Could not load {path}: {error}"))
}
