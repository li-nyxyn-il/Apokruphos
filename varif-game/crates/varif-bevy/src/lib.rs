//! A Bevy front end for the Varif world model, as a library.
//!
//! The binary (`src/main.rs`) only reads its arguments and builds an app.
//! Everything else is here: [`VarifGamePlugins`] for the game, and the
//! editor that `--edit` opens (the `editor` feature, left out of the web
//! build).

pub mod audio;
#[cfg(feature = "dev-menu")]
pub mod dev_menu;
#[cfg(feature = "editor")]
pub mod editor;
pub mod game;
pub mod input;
#[cfg(any(feature = "editor", feature = "dev-menu"))]
mod reason_combo;
pub mod render;
pub mod settings;
pub mod storage;
pub mod wading;
#[cfg(not(target_arch = "wasm32"))]
pub mod window_icon;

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

/// Which view draws the world, chosen at launch (Pixel Vista roadmap step
/// 41). `cargo bevy -- --view 3d` picks the 3D view; the 2D view is the
/// default.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// Today's isometric map and town views ([`render::view2d`]).
    #[default]
    TwoD,
    /// The Pixel Vista 3D view ([`render::view3d`]).
    ThreeD,
}

impl View {
    /// The view a `--view` argument names: `2d` or `3d`.
    pub fn from_name(name: &str) -> Option<View> {
        match name {
            "2d" => Some(View::TwoD),
            "3d" => Some(View::ThreeD),
            _ => None,
        }
    }
}

/// Every plugin of the game, to add after Bevy's own, with the chosen view.
/// `VarifGamePlugins::default()` is the 2D game.
#[derive(Clone, Copy, Debug, Default)]
pub struct VarifGamePlugins {
    pub view: View,
}

impl PluginGroup for VarifGamePlugins {
    fn build(self) -> PluginGroupBuilder {
        let group = PluginGroupBuilder::start::<Self>()
            .add(GamePlugin)
            .add(game::playback::PlaybackPlugin)
            .add(game::travel::TravelPlugin)
            .add(game::level::LevelPlugin)
            .add(game::clock::ClockPlugin)
            .add(settings::SettingsPlugin)
            .add(audio::AudioPlugin)
            .add(input::PointerPlugin)
            .add(render::camera::PixelCanvasPlugin);
        let group = match self.view {
            View::TwoD => group.add(render::view2d::View2dPlugin),
            View::ThreeD => group.add(render::view3d::View3dPlugin),
        };
        let group = group
            .add(render::cursor::CursorPlugin)
            .add(render::hud::HudPlugin)
            .add(render::fps::FpsPlugin)
            .add(render::dialogue::DialoguePlugin)
            .add(render::journal::JournalPlugin)
            .add(render::pylgrym::PylgrymPlugin)
            .add(render::trade::TradePlugin)
            .add(render::settings_page::SettingsPagePlugin)
            .add(render::fight::FightScreenPlugin)
            .add(render::captivity::CaptivityPlugin)
            .add(render::closing::ClosingPlugin)
            .add(game::title::TitlePlugin)
            .add(render::creation::CreationPlugin)
            .add(ChosenView(self.view));
        #[cfg(feature = "dev-menu")]
        let group = group.add(dev_menu::DevMenuPlugin);
        group
    }
}

/// Puts the chosen [`View`] in the app, so systems can ask which one runs.
struct ChosenView(View);

impl Plugin for ChosenView {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.0);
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

/// The world file of `data/world` (start, regions, places, roads, cast,
/// dialogue and towns), built into the program.
pub const BUILT_IN_WORLD: &str = varif_core::world_text!(
    include_str!("../../../data/world/start.ron"),
    include_str!("../../../data/world/regions.ron"),
    include_str!("../../../data/world/places.ron"),
    include_str!("../../../data/world/roads.ron"),
    include_str!("../../../data/world/cast.ron"),
    include_str!("../../../data/world/dialogue.ron"),
    include_str!("../../../data/world/towns.ron"),
    include_str!("../../../data/world/water.ron"),
);

/// The world in `data/`, built into the program: the web build has no files
/// to read. The same data as [`load_game_world`] reads from `data/world`.
pub fn load_built_in_world() -> Result<VarifWorld, String> {
    const FACTIONS: &str = include_str!("../../../data/factions.ron");
    let people = varif_core::bundled::people();
    let quests = varif_core::bundled::quests();
    load_world_with_quests(BUILT_IN_WORLD, Some(FACTIONS), &people, &quests)
        .map_err(|error| format!("Could not load the built-in data: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::first_leg;
    use crate::render::view2d::town::ShownView;
    use bevy::time::TimeUpdateStrategy;
    use bevy::window::{PrimaryWindow, WindowResolution};
    use std::time::Duration;

    /// A view is named 2d or 3d, and the game takes only the chosen one.
    #[test]
    fn the_game_takes_only_the_chosen_view() {
        assert_eq!(View::from_name("2d"), Some(View::TwoD));
        assert_eq!(View::from_name("3d"), Some(View::ThreeD));
        assert_eq!(View::from_name("iso"), None);
        assert_eq!(View::default(), View::TwoD);
        let two = VarifGamePlugins { view: View::TwoD }.build();
        assert!(two.contains::<render::view2d::View2dPlugin>());
        assert!(!two.contains::<render::view3d::View3dPlugin>());
        let three = VarifGamePlugins { view: View::ThreeD }.build();
        assert!(three.contains::<render::view3d::View3dPlugin>());
        assert!(!three.contains::<render::view2d::View2dPlugin>());
    }

    /// The whole game, headless on a 1920 × 1080 window, out of the title
    /// screen onto the map.
    fn launch(view: View) -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            VarifGamePlugins { view },
        ));
        // What Bevy's input and window plugins would give a real window.
        app.init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<ButtonInput<KeyCode>>()
            .add_message::<bevy::input::mouse::MouseWheel>()
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                250,
            )))
            .insert_world(first_leg());
        app.world_mut().spawn((
            Window {
                resolution: WindowResolution::new(1920, 1080),
                ..default()
            },
            PrimaryWindow,
        ));
        app.update();
        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Strategic);
        for _ in 0..4 {
            app.update();
        }
        app
    }

    /// Done when (Pixel Vista roadmap step 41): both views launch. Both
    /// leave the title screen for the same mode, since the game logic is
    /// shared; only the 2D view builds its map and town view. And (step
    /// 43) the 3D view draws with a 3D camera into its 640 × 360 canvas;
    /// the 2D view keeps its flat camera and canvas.
    #[test]
    fn both_views_launch() {
        use crate::render::camera::{CanvasSize, WorldCamera};
        let mut two = launch(View::TwoD);
        let mut three = launch(View::ThreeD);
        let mode = |app: &App| *app.world().resource::<State<Mode>>().get();
        assert_ne!(mode(&two), Mode::Title);
        assert_eq!(mode(&three), mode(&two));
        assert_eq!(*two.world().resource::<View>(), View::TwoD);
        assert_eq!(*three.world().resource::<View>(), View::ThreeD);
        assert!(two.world().contains_resource::<ShownView>());
        assert!(!three.world().contains_resource::<ShownView>());

        let cameras = |app: &mut App| {
            let world = app.world_mut();
            let flat = world
                .query_filtered::<(), (With<WorldCamera>, With<Camera2d>)>()
                .iter(world)
                .count();
            let perspective = world
                .query_filtered::<(), (With<WorldCamera>, With<Camera3d>)>()
                .iter(world)
                .count();
            (flat, perspective)
        };
        assert_eq!(cameras(&mut two), (1, 0));
        assert_eq!(cameras(&mut three), (0, 1));
        assert_eq!(
            three.world().resource::<CanvasSize>().0,
            render::view3d::CANVAS_3D
        );
        assert!(three
            .world()
            .contains_resource::<render::view3d::targets::PixelVistaTargets>());
        assert!(!two
            .world()
            .contains_resource::<render::view3d::targets::PixelVistaTargets>());
    }

    #[test]
    fn the_built_in_world_is_the_data_folder() {
        let built_in = load_built_in_world().unwrap();
        let read = load_game_world("../../data/world").unwrap();
        assert!(built_in == read);
    }
}
