//! The 2D view: the isometric town view with its people, and the strategy
//! map (roadmap steps 1 to 36). It is the default view until the 3D view
//! replaces it piece by piece, and is deleted at Pixel Vista step 72.

pub mod iso;
pub mod people;
pub mod sprite_dx12;
pub mod strategic_view;
pub mod town;

use bevy::app::{App, Plugin};

/// Draws the world in 2D: the strategy map and the town view (which adds
/// the people in it).
pub struct View2dPlugin;

impl Plugin for View2dPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((strategic_view::StrategicViewPlugin, town::TownViewPlugin));
    }
}
