//! The game side of the Bevy host: the world as a resource, the one place
//! commands are applied, and the view state that follows the core.
//!
//! Each frame runs four stages in order ([`GameSet`]): input turns clicks
//! and taps into [`GameCommand`]s, the command stage applies them,
//! the sync stage brings the ECS in line with the world, and
//! presentation draws it (design, "The sync layer").

pub mod auto_walk;
pub mod camp_plan;
pub mod camp_trip;
pub mod clock;
pub mod commands;
pub mod index;
pub mod level;
pub mod marks;
pub mod mode;
pub mod playback;
pub mod save;
pub mod skirmish;
pub mod title;
pub mod travel;
pub mod world_res;

use bevy::prelude::*;
use bevy::state::app::StatesPlugin;

pub use commands::{
    apply_commands, load_worlds, CommandRefused, CoreEvent, GameCommand, LoadWorld,
};
pub use index::{PersonIndex, PersonRef, PlaceIndex, PlaceRef, SiteIndex, SiteRef};
pub use mode::{wanted_mode, DialogueOverlay, Mode};
pub use world_res::{GameLog, GameWorld, InsertWorld, WorldGeneration};

/// The stages of a frame, run in this order in `Update`.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameSet {
    /// Clicks, taps and UI become [`GameCommand`]s.
    Input,
    /// The one place the world is changed.
    Command,
    /// The ECS follows the world: indexes and mode.
    Sync,
    /// Sprites, tweens and the camera.
    Presentation,
}

/// The messages, resources, states and systems of the game.
pub struct GamePlugin;

impl Plugin for GamePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<StatesPlugin>() {
            app.add_plugins(StatesPlugin);
        }
        app.add_message::<GameCommand>()
            .add_message::<CoreEvent>()
            .add_message::<CommandRefused>()
            .add_message::<LoadWorld>()
            .init_resource::<WorldGeneration>()
            .init_resource::<PlaceIndex>()
            .init_resource::<SiteIndex>()
            .init_resource::<PersonIndex>()
            .init_state::<Mode>()
            .init_state::<DialogueOverlay>()
            .configure_sets(
                Update,
                (
                    GameSet::Input,
                    GameSet::Command,
                    GameSet::Sync,
                    GameSet::Presentation,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (load_worlds, apply_commands)
                    .chain()
                    .in_set(GameSet::Command)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                follow_map_layout
                    .in_set(GameSet::Command)
                    .after(apply_commands)
                    .run_if(resource_exists::<GameWorld>)
                    .run_if(resource_exists::<crate::render::strategic::GameLayout>),
            )
            .add_systems(
                Update,
                (mode::follow_core_mode, index::rebuild_indexes).in_set(GameSet::Sync),
            );
    }
}

/// Gives the world the map's place positions, for the sun's smooth
/// latitude, whenever the layout or the world changes (Casimir, 16 Dec
/// 2026: the sun reads the map file).
fn follow_map_layout(
    layout: Res<crate::render::strategic::GameLayout>,
    mut game: ResMut<GameWorld>,
) {
    if game.0.map_positions != *layout.0.entries() {
        game.0.set_map_layout(&layout.0);
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use varif_core::{load_world, World as VarifWorld};

    /// The world data of `data/world`, but for its small towns.
    pub const FIRST_LEG: &str = varif_core::world_text!(
        include_str!("../../../../data/world/start.ron"),
        include_str!("../../../../data/world/regions.ron"),
        include_str!("../../../../data/world/places.ron"),
        include_str!("../../../../data/world/roads.ron"),
        include_str!("../../../../data/world/cast.ron"),
        include_str!("../../../../data/world/dialogue.ron"),
        include_str!("../../../varif-core/tests/fixtures/small_towns.ron"),
        include_str!("../../../../data/world/water.ron"),
    );

    pub fn first_leg() -> VarifWorld {
        load_world(FIRST_LEG).expect("the world data loads")
    }

    /// A headless app with the game plugin and the first leg loaded.
    pub fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, GamePlugin))
            .insert_world(first_leg());
        app.update();
        app
    }

    /// `world` without where other people stand, for comparing what was
    /// done in it: they idle through real time while the game waits.
    pub fn but_for_idling(world: &VarifWorld) -> VarifWorld {
        let mut world = world.clone();
        world.idle_clock = 0;
        world.npc_stood.clear();
        world.npc_walks.clear();
        world
    }

    /// The messages of type `M` written in the last two updates.
    pub fn messages<M: Message + Clone>(app: &App) -> Vec<M> {
        let messages = app.world().resource::<Messages<M>>();
        messages.get_cursor().read(messages).cloned().collect()
    }
}
