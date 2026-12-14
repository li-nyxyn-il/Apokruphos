//! The 3D view (Pixel Vista spec, roadmap steps 43 onward). Empty for now:
//! with it chosen, the game runs with its HUD, dialogue and fight screen
//! but draws no world. Step 43 adds the 640×360 3D canvas.

use bevy::app::{App, Plugin};

/// Draws the world in 3D. Nothing yet.
pub struct View3dPlugin;

impl Plugin for View3dPlugin {
    fn build(&self, _app: &mut App) {}
}
