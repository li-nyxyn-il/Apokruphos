//! Drawing the world (design, section 4, Iyve). Rendering only reads the
//! world: it never applies a command.

pub mod camera;
pub mod dialogue;
pub mod fight;
pub mod hud;
pub mod iso;
pub mod people;
pub mod sprite_dx12;
pub mod strategic;
pub mod strategic_view;
pub mod town;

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
        let _ = std::any::type_name::<bevy::gltf::Gltf>();
    }
}
