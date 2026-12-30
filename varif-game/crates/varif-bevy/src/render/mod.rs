//! Drawing the world (design, section 4, Iyve). Rendering only reads the
//! world: it never applies a command.
//!
//! The world is drawn by one of two views, chosen at launch ([`crate::View`],
//! Pixel Vista roadmap step 41):
//!
//! - [`view2d`]: today's isometric map and town views, the default. It is
//!   deleted at step 72, once the 3D view draws everything.
//! - [`view3d`]: the Pixel Vista 3D view, built up from step 43: its
//!   640 × 360 canvas, render targets, near and far terrain, and surface look.
//!
//! The rest is shared by both: the pixel canvas and screen camera
//! ([`camera`], with a flat or a perspective world camera as the view
//! asks), the quill cursor ([`cursor`]), the HUD, the F3 frame-rate readout ([`fps`]), the dialogue
//! panel, the journal, the settings page, the trade screen, the fight screen (bevy_ui over
//! whichever view is under it), the parchment map pieces
//! ([`strategic`]), which the editor reads too, and the locked palette
//! with its ramp table and LUTs ([`palette`]). [`indirect_dx12`] sets up Bevy's
//! renderer, [`minimise_dx12`] keeps it going while the window is minimised, and
//! [`trial`] is how a capture may ask it to draw otherwise.

pub mod camera;
pub mod captivity;
pub mod closing;
pub mod creation;
pub mod cursor;
pub mod dialogue;
pub mod fight;
pub mod fps;
pub mod hud;
pub mod indirect_dx12;
pub mod journal;
pub mod minimise_dx12;
pub mod palette;
pub mod pylgrym;
pub mod settings_page;
pub mod stargaze_page;
pub mod strategic;
pub mod trade;
pub mod trial;
pub mod view2d;
pub mod view3d;

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    /// Done when (roadmap step 40): the build has Bevy's 3D renderer. A 3D
    /// camera takes its perspective view, and the 3D material and glTF
    /// scene types are compiled in.
    #[test]
    fn the_build_has_bevy_3d() {
        let mut world = World::new();
        let camera = world.spawn(Camera3d::default()).id();
        assert!(matches!(
            world.get::<Projection>(camera),
            Some(Projection::Perspective(_))
        ));
        let material = StandardMaterial::default();
        assert!(!material.unlit);
        // The web build leaves glTF out on purpose.
        #[cfg(not(target_arch = "wasm32"))]
        let _ = std::any::type_name::<bevy::gltf::Gltf>();
    }
}
