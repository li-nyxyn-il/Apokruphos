//! The models made in Blender: `assets/models/<key>.glb`, listed in
//! `data/render/models.ron` ([`varif_core::models`]).
//!
//! Whatever has a [`GameModel`] gets that model's meshes as children, once
//! its file has loaded. They are drawn with the same [`SurfaceMaterial`] as
//! the ground, so they take the same light, cloud shadows and outlines, but
//! under [`SURFACE_FLAG_OWN_LOOK`] they keep their own colours, finish and
//! glow. `import_model.py` lets no model in with a node that is moved or
//! turned, so the nodes are not looked at.
//!
//! The web build has no reader for them yet, so nothing is drawn there.

use bevy::prelude::*;
use varif_core::{parse_models, ModelEntry, ModelKind, Models};

use super::party_model::PartyModel;
use super::rig::CameraRig;
use super::surface::SURFACE_ID_BUILDING_BASE;

/// The models file, built in so the browser has it too.
const MODELS_RON: &str = include_str!("../../../../../data/render/models.ron");

/// The models file, read.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct ModelList(pub Models);

impl Default for ModelList {
    fn default() -> Self {
        ModelList(parse_models(MODELS_RON).expect("the built-in models file reads"))
    }
}

/// Draws the model called `key` here, outlined as the object `id`
/// ([`super::surface::SurfaceObjectId`]).
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct GameModel {
    pub key: String,
    pub id: u16,
}

/// The model's meshes are its children now.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct ModelReady {
    /// How far it reaches sideways from its middle point, in metres.
    pub reach: f32,
}

/// How `entry` is moved and turned from where it is placed.
pub fn placing(entry: &ModelEntry) -> Transform {
    let (x, y, z) = entry.turn;
    Transform::from_xyz(0.0, entry.lift, 0.0).with_rotation(Quat::from_euler(
        EulerRot::YXZ,
        y.to_radians(),
        x.to_radians(),
        z.to_radians(),
    ))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use loading::{fit_models, ModelFiles};

#[cfg(not(target_arch = "wasm32"))]
mod loading {
    use std::collections::HashMap;

    use bevy::ecs::system::SystemParam;
    use bevy::gltf::{Gltf, GltfMaterial, GltfMesh};
    use bevy::mesh::VertexAttributeValues;
    use bevy::pbr::gltf::standard_material_from_gltf_material;
    use bevy::pbr::ExtendedMaterial;
    use bevy::prelude::*;
    use varif_core::Models;

    use super::super::ground::TerrainMaterial;
    use super::super::surface::{SurfaceMaterial, SurfaceObjectId, SURFACE_FLAG_OWN_LOOK};
    use super::{placing, GameModel, ModelList, ModelReady};

    /// One mesh of a model and what it is drawn with.
    #[derive(Clone)]
    struct Part {
        mesh: Handle<Mesh>,
        material: Handle<SurfaceMaterial>,
    }

    /// How far a model's file has got.
    enum File {
        Coming(Handle<Gltf>),
        Ready { parts: Vec<Part>, reach: f32 },
        Failed,
    }

    /// The models' files that have been asked for.
    #[derive(Resource, Default)]
    pub(crate) struct ModelFiles(HashMap<String, File>);

    /// What a model's file is read into. `None` without a renderer.
    #[derive(SystemParam)]
    pub(crate) struct ReadModels<'w> {
        server: Option<Res<'w, AssetServer>>,
        files: Option<Res<'w, Assets<Gltf>>>,
        gltf_meshes: Option<Res<'w, Assets<GltfMesh>>>,
        gltf_materials: Option<Res<'w, Assets<GltfMaterial>>>,
        meshes: ResMut<'w, Assets<Mesh>>,
        materials: ResMut<'w, Assets<SurfaceMaterial>>,
        ground: Option<Res<'w, TerrainMaterial>>,
    }

    /// Marks every vertex of `mesh` as having its own look, and says how far
    /// it reaches sideways.
    pub(super) fn fit_mesh(mesh: &mut Mesh) -> f32 {
        let own_look = [0.0, 0.0, 0.0, f32::from(SURFACE_FLAG_OWN_LOOK)];
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![own_look; mesh.count_vertices()]);
        let Some(VertexAttributeValues::Float32x3(at)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            return 0.0;
        };
        at.iter().map(|[x, _, z]| x.hypot(*z)).fold(0.0, f32::max)
    }

    impl ReadModels<'_> {
        /// The parts of a file, once all of it has loaded and the ground's
        /// material is there to take the light from.
        fn fit(&mut self, file: &Handle<Gltf>) -> Option<File> {
            let server = self.server.as_ref()?;
            if server.load_state(file).is_failed()
                || server.recursive_dependency_load_state(file).is_failed()
            {
                return Some(File::Failed);
            }
            if !server.is_loaded_with_dependencies(file) {
                return None;
            }
            let ground = self.materials.get(&self.ground.as_ref()?.0)?;
            let light = ground.extension.clone();
            let file = self.files.as_ref()?.get(file)?;
            let (mut parts, mut reach) = (Vec::new(), 0.0f32);
            for mesh in &file.meshes {
                for part in &self.gltf_meshes.as_ref()?.get(mesh)?.primitives {
                    let made_of = part.material.as_ref()?;
                    let made_of = self.gltf_materials.as_ref()?.get(made_of)?;
                    let base = standard_material_from_gltf_material(made_of);
                    let mut mesh = self.meshes.get_mut(&part.mesh)?;
                    reach = reach.max(fit_mesh(&mut mesh));
                    parts.push(Part {
                        mesh: part.mesh.clone(),
                        material: self.materials.add(ExtendedMaterial {
                            base,
                            extension: light.clone(),
                        }),
                    });
                }
            }
            Some(File::Ready { parts, reach })
        }
    }

    /// Gives each new [`GameModel`] its meshes, loading its file first.
    pub(crate) fn fit_models(
        mut commands: Commands,
        list: Res<ModelList>,
        mut files: ResMut<ModelFiles>,
        mut read: ReadModels,
        waiting: Query<(Entity, &GameModel), Without<ModelReady>>,
    ) {
        for (entity, model) in &waiting {
            let Some(entry) = list.0.get(&model.key) else {
                warn_once!("There is no model {:?} in models.ron.", model.key);
                continue;
            };
            // Nothing reads the files without a renderer.
            let (Some(server), Some(_)) = (&read.server, &read.files) else {
                return;
            };
            let file = (files.0.entry(model.key.clone()))
                .or_insert_with(|| File::Coming(server.load(Models::asset_path(&model.key))));
            if let File::Coming(handle) = file {
                let handle = handle.clone();
                match read.fit(&handle) {
                    Some(fitted) => *file = fitted,
                    None => continue,
                }
                if matches!(file, File::Failed) {
                    warn!("The model {:?} could not be loaded.", model.key);
                }
            }
            let File::Ready { parts, reach } = file else {
                continue;
            };
            let placed = placing(entry);
            commands
                .entity(entity)
                .insert(ModelReady { reach: *reach })
                .with_children(|parent| {
                    for part in parts {
                        parent.spawn((
                            Mesh3d(part.mesh.clone()),
                            MeshMaterial3d(part.material.clone()),
                            placed,
                            SurfaceObjectId(model.id),
                        ));
                    }
                });
        }
    }
}

// --- The dev menu's model viewer ----------------------------------------------

/// The ID of the model being looked at: the last before the buildings'.
pub const SURFACE_ID_SHOWN_MODEL: u16 = SURFACE_ID_BUILDING_BASE - 1;

/// How high a held item is shown, in metres: about where a hand holds it.
pub const SHOWN_HAND_HEIGHT: f32 = 1.0;

/// How far from the party's middle the nearest side of the model is.
pub const SHOWN_BESIDE: f32 = 0.7;

/// How fast it turns, in degrees a second.
const TURN_RATE: f32 = 45.0;

/// The model the dev menu shows beside the party.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct ModelShown {
    pub key: Option<String>,
    /// How far it is turned about the upright, in degrees.
    pub turn: f32,
    /// Whether it keeps turning.
    pub turning: bool,
}

/// The model being shown, and which way from the party it stands: to the
/// camera's right when it was chosen, so the camera can go round it.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct Shown {
    way: Vec3,
}

/// Where a model of `kind` that reaches `reach` is shown, from the party's
/// feet at `feet`. It stands level with them, whatever the ground does.
pub fn shown_at(feet: Vec3, way: Vec3, kind: ModelKind, reach: f32) -> Vec3 {
    let up = match kind {
        ModelKind::HeldItem => SHOWN_HAND_HEIGHT,
        ModelKind::Prop | ModelKind::Building => 0.0,
    };
    feet + way * (SHOWN_BESIDE + reach) + Vec3::Y * up
}

/// The party's stand-in, where it stands and whether it shows.
type PartyStandIn<'w, 's> =
    Query<'w, 's, (&'static Transform, &'static Visibility), (With<PartyModel>, Without<Shown>)>;

/// The shown model, as [`show_the_model`] moves it.
type ShownModels<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static GameModel,
        &'static Shown,
        Option<&'static ModelReady>,
        &'static mut Transform,
        &'static mut Visibility,
    ),
>;

/// Shows the chosen model beside the party's stand-in, where that shows.
pub(crate) fn show_the_model(
    mut commands: Commands,
    (list, time, rig): (Res<ModelList>, Res<Time>, Res<CameraRig>),
    mut wanted: ResMut<ModelShown>,
    party: PartyStandIn,
    mut shown: ShownModels,
) {
    let mut there = false;
    for (entity, model, stands, ready, mut transform, mut visibility) in &mut shown {
        let entry = list.0.get(&model.key);
        let (Some(entry), true) = (entry, wanted.key.as_ref() == Some(&model.key)) else {
            commands.entity(entity).despawn();
            continue;
        };
        there = true;
        if wanted.turning {
            wanted.turn = (wanted.turn + TURN_RATE * time.delta_secs()) % 360.0;
        }
        let Ok((feet, seen)) = party.single() else {
            continue;
        };
        visibility.set_if_neq(*seen);
        let reach = ready.map_or(0.0, |ready| ready.reach);
        transform.set_if_neq(
            Transform::from_translation(shown_at(feet.translation, stands.way, entry.kind, reach))
                .with_rotation(Quat::from_rotation_y(wanted.turn.to_radians())),
        );
    }
    let Some(key) = wanted.key.as_ref().filter(|_| !there) else {
        return;
    };
    let (sin, cos) = rig.yaw.to_radians().sin_cos();
    commands.spawn((
        GameModel {
            key: key.clone(),
            id: SURFACE_ID_SHOWN_MODEL,
        },
        // North is -z, so the right of a heading is (cos, sin) in x and z.
        Shown {
            way: Vec3::new(cos, 0.0, sin),
        },
        Transform::default(),
        Visibility::Hidden,
        Name::new(format!("Shown model {key}")),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_item_is_shown_in_reach_of_a_hand_and_the_rest_on_the_ground() {
        let feet = Vec3::new(10.0, 3.0, -4.0);
        let saber = shown_at(feet, Vec3::X, ModelKind::HeldItem, 0.2);
        assert!((saber - Vec3::new(10.9, 4.0, -4.0)).length() < 1e-5);
        let house = shown_at(feet, Vec3::X, ModelKind::Building, 5.0);
        assert!((house - Vec3::new(15.7, 3.0, -4.0)).length() < 1e-5);
    }

    #[test]
    fn a_model_is_lifted_and_turned_as_its_line_says() {
        let entry = ModelEntry {
            kind: ModelKind::Prop,
            lift: 0.5,
            turn: (0.0, 90.0, 0.0),
        };
        let at = placing(&entry).transform_point(Vec3::X);
        assert!((at - Vec3::new(0.0, 0.5, -1.0)).length() < 1e-5, "{at}");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_models_mesh_is_marked_as_having_its_own_look() {
        use super::super::surface::SURFACE_FLAG_OWN_LOOK;
        use bevy::mesh::VertexAttributeValues;
        let mut mesh = Mesh::from(Cuboid::new(2.0, 9.0, 0.0));
        assert!((loading::fit_mesh(&mut mesh) - 1.0).abs() < 1e-6);
        let Some(VertexAttributeValues::Float32x4(marks)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!("the mesh has vertex colours");
        };
        assert_eq!(marks.len(), mesh.count_vertices());
        let own = f32::from(SURFACE_FLAG_OWN_LOOK);
        assert!(marks.iter().all(|mark| *mark == [0.0, 0.0, 0.0, own]));
    }

    /// Choosing a model puts it beside the party, choosing none takes it away.
    #[test]
    fn the_chosen_model_is_shown_and_put_away() {
        let mut app = super::super::tests::view3d_app(1280, 720);
        let count = |app: &mut App| {
            let world = app.world_mut();
            world.query::<&Shown>().iter(world).count()
        };
        assert_eq!(count(&mut app), 0);
        app.world_mut().resource_mut::<ModelShown>().key = Some("item_niaviopti".into());
        app.update();
        app.update();
        assert_eq!(count(&mut app), 1);
        app.world_mut().resource_mut::<ModelShown>().key = None;
        app.update();
        app.update();
        assert_eq!(count(&mut app), 0);
    }
}
