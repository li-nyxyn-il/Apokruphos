//! A Bevy front end for the Varif world model, as a library.
//!
//! The binary (`src/main.rs`) only reads its arguments and builds an app.
//! Everything else is here: [`VarifGamePlugins`] for the game, and the
//! editor that `--edit` opens (the `editor` feature, left out of the web
//! build).

#[cfg(feature = "editor")]
pub mod editor;
pub mod game;
pub mod input;
pub mod render;

use bevy::app::PluginGroupBuilder;
use bevy::prelude::*;
use std::path::Path;
use varif_core::{load_world_with_quests, read_factions_file, World as VarifWorld};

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
        let group = PluginGroupBuilder::start::<Self>()
            .add(GamePlugin)
            .add(game::playback::PlaybackPlugin)
            .add(game::travel::TravelPlugin)
            .add(game::clock::ClockPlugin)
            .add(input::PointerPlugin)
            .add(render::camera::PixelCanvasPlugin)
            .add(render::strategic_view::StrategicViewPlugin)
            .add(render::town::TownViewPlugin)
            .add(render::hud::HudPlugin)
            .add(render::dialogue::DialoguePlugin)
            .add(render::fight::FightScreenPlugin)
            .add(game::title::TitlePlugin);
        #[cfg(feature = "probe")]
        let group = group.add(game::probe::ProbePlugin);
        group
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
    let quests = varif_core::read_quests_dir(&Path::new(path).with_file_name("quests"))
        .map_err(|error| format!("Could not read the quest files beside {path}: {error}"))?;
    load_world_with_quests(&text, factions.as_deref(), &people, &quests)
        .map_err(|error| format!("Could not load {path}: {error}"))
}

/// The world in `data/`, built into the program: the web build has no files
/// to read. The same data as [`load_game_world`] reads from `data/world`.
pub fn load_built_in_world() -> Result<VarifWorld, String> {
    const WORLD: &str = varif_core::world_text!(
        include_str!("../../../data/world/start.ron"),
        include_str!("../../../data/world/regions.ron"),
        include_str!("../../../data/world/places.ron"),
        include_str!("../../../data/world/roads.ron"),
        include_str!("../../../data/world/cast.ron"),
        include_str!("../../../data/world/dialogue.ron"),
        include_str!("../../../data/world/towns.ron"),
    );
    const FACTIONS: &str = include_str!("../../../data/factions.ron");
    // The people files in data/people, embedded by build.rs.
    const PEOPLE: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/people.rs"));
    // The quest files in data/quests, embedded by build.rs.
    const QUESTS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/quests.rs"));

    let people: Vec<(String, String)> = PEOPLE
        .iter()
        .map(|(key, text)| (key.to_string(), text.to_string()))
        .collect();
    let quests: Vec<(String, String)> = QUESTS
        .iter()
        .map(|(key, text)| (key.to_string(), text.to_string()))
        .collect();
    load_world_with_quests(WORLD, Some(FACTIONS), &people, &quests)
        .map_err(|error| format!("Could not load the built-in data: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_world_is_the_data_folder() {
        let built_in = load_built_in_world().unwrap();
        let read = load_game_world("../../data/world").unwrap();
        assert!(built_in == read);
    }
}
