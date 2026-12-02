//! The Varif world as Bevy resources: the world itself, the log of what
//! changed it, and a counter that moves whenever it is replaced.

use bevy::prelude::*;
use varif_core::{Replay, World as VarifWorld};

/// The Varif world. Named apart from Bevy's own `World`. Only
/// [`crate::game::apply_commands`] and [`crate::game::load_worlds`] change
/// it; everything else reads it.
#[derive(Resource)]
pub struct GameWorld(pub VarifWorld);

/// Puts a world into an app as [`GameWorld`], with an empty [`GameLog`] of
/// its own.
pub trait InsertWorld {
    fn insert_world(&mut self, world: VarifWorld) -> &mut Self;
}

impl InsertWorld for App {
    fn insert_world(&mut self, world: VarifWorld) -> &mut Self {
        let log = GameLog(Replay::new(&world));
        self.insert_resource(GameWorld(world)).insert_resource(log)
    }
}

/// Every command the world has accepted since it was loaded, so the run can
/// be replayed exactly ([`varif_core::Replay`]).
#[derive(Resource)]
pub struct GameLog(pub Replay);

/// Bumped whenever [`GameWorld`] is replaced (a new game or a load), so
/// everything built from the old world knows to rebuild.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldGeneration(pub u32);
