//! A placeholder test scene for the 3D canvas (Pixel Vista roadmap step
//! 43). PLACEHOLDER: it stands in for the world until the near terrain
//! (step 44) draws the real ground, and goes then.
//!
//! It is there to be looked at, for the step's check that the canvas shows
//! sharp square pixels at ×2, ×3 and ×4: straight, slanted and curved edges,
//! and a thin pole narrower than a pixel far off. Everything is unlit and
//! drawn in exact palette colours, so with tonemapping off the canvas
//! should hold only those colours and the clear colour. Lighting comes with
//! the surface look at step 46.

use bevy::prelude::*;

use crate::render::camera::WorldCamera;
use crate::render::palette::Palette;

/// Marks what the test scene spawns, so later steps can find and remove it.
#[derive(Component)]
pub struct TestScene;

/// Where the test scene's camera stands and looks: about third-person
/// height and distance (spec §5.2's default orbit is 4 m; this stands back
/// to see the whole scene).
pub const TEST_CAMERA_AT: Vec3 = Vec3::new(0.0, 3.0, 8.0);
pub const TEST_CAMERA_LOOKS_AT: Vec3 = Vec3::new(0.0, 0.8, 0.0);

/// The scene's pieces: a shape, where it stands, how it is turned and the
/// palette colour it is drawn in.
fn pieces() -> Vec<(Mesh, Transform, &'static str)> {
    vec![
        // 2 m fight cells' worth of meadow underfoot.
        (
            Plane3d::default().mesh().size(24.0, 24.0).build(),
            Transform::IDENTITY,
            "Grass Mid",
        ),
        // Straight edges, square to the ground.
        (
            Cuboid::new(1.0, 1.0, 1.0).into(),
            Transform::from_xyz(-2.5, 0.5, 0.0),
            "Granite Lit",
        ),
        // Slanted edges: turned and tipped.
        (
            Cuboid::new(1.0, 1.0, 1.0).into(),
            Transform::from_xyz(0.0, 0.9, 0.0).with_rotation(Quat::from_euler(
                EulerRot::YXZ,
                0.6,
                0.5,
                0.3,
            )),
            "Cloak Mid",
        ),
        // Curved edges.
        (
            Sphere::new(0.6).mesh().ico(4).expect("a valid sphere"),
            Transform::from_xyz(2.5, 0.6, 0.0),
            "Star Gold",
        ),
        // A person's height, for scale (1.8 m).
        (
            Cuboid::new(0.5, 1.8, 0.3).into(),
            Transform::from_xyz(-1.0, 0.9, -2.5),
            "Skin Mid",
        ),
        // Thin: about 2 px wide up close, under a pixel far off.
        (
            Cuboid::new(0.08, 2.5, 0.08).into(),
            Transform::from_xyz(1.5, 1.25, -8.0),
            "Ivory",
        ),
    ]
}

/// The sRGB colour of the palette swatch called `name`.
pub fn swatch(palette: &Palette, name: &str) -> [u8; 3] {
    palette
        .swatches
        .iter()
        .find(|swatch| swatch.name == name)
        .unwrap_or_else(|| panic!("the palette has no colour called {name}"))
        .rgb
}

/// Spawns the test scene and points the world camera at it.
pub(crate) fn spawn_test_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut cameras: Query<&mut Transform, With<WorldCamera>>,
) {
    let palette = Palette::bundled();
    for (mesh, transform, colour) in pieces() {
        let [r, g, b] = swatch(&palette, colour);
        commands.spawn((
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgb_u8(r, g, b),
                unlit: true,
                ..default()
            })),
            transform,
            TestScene,
        ));
    }
    for mut camera in &mut cameras {
        *camera =
            Transform::from_translation(TEST_CAMERA_AT).looking_at(TEST_CAMERA_LOOKS_AT, Vec3::Y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::view3d::tests::view3d_app;

    #[test]
    fn the_test_scene_is_drawn_unlit_in_palette_colours() {
        let mut app = view3d_app(1920, 1080);
        let palette = Palette::bundled();
        let world = app.world_mut();
        let handles: Vec<Handle<StandardMaterial>> = world
            .query_filtered::<&MeshMaterial3d<StandardMaterial>, With<TestScene>>()
            .iter(world)
            .map(|material| material.0.clone())
            .collect();
        assert_eq!(handles.len(), pieces().len());
        let materials = world.resource::<Assets<StandardMaterial>>();
        for handle in handles {
            let material = materials.get(&handle).expect("the material exists");
            assert!(material.unlit);
            let [r, g, b, a] = material.base_color.to_srgba().to_u8_array();
            assert_eq!(a, 255);
            assert!(
                palette
                    .swatches
                    .iter()
                    .any(|swatch| swatch.rgb == [r, g, b]),
                "#{r:02X}{g:02X}{b:02X} is in the palette"
            );
        }
    }

    #[test]
    fn the_world_camera_looks_at_the_test_scene() {
        let mut app = view3d_app(1920, 1080);
        let world = app.world_mut();
        let camera = *world
            .query_filtered::<&Transform, With<WorldCamera>>()
            .single(world)
            .unwrap();
        assert_eq!(camera.translation, TEST_CAMERA_AT);
        let towards = (TEST_CAMERA_LOOKS_AT - TEST_CAMERA_AT).normalize();
        assert!(camera.forward().dot(towards) > 0.9999);
    }
}
