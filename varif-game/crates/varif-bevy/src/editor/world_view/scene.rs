//! The world view's picture: a second camera that draws the ground's tiles
//! into an image, which the panel shows. The tiles are made on other threads
//! and swapped in as they finish, and the camera only draws when something
//! in the picture changed, so a view left alone costs nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::camera::visibility::NoFrustumCulling;
use bevy::camera::{ClearColorConfig, RenderTarget};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::math::DVec2;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::tasks::{block_on, futures_lite::future, AsyncComputeTaskPool, Task};
use bevy_egui::{EguiTextureHandle, EguiUserTextures};

use super::camera::{ViewCamera, FIELD_OF_VIEW};
use super::level_for;
use super::tiles::{build, choose, Look, TileKey, TileMesh};
use crate::editor::terrain_mode::GroundNow;
use crate::editor::{EditorState, Mode};

/// Frames the camera goes on drawing after a change: a new mesh takes a frame
/// or two to reach the graphics card.
const LINGER: u8 = 4;

/// Tiles kept beyond those drawn, so that looking back is quick.
const KEPT: usize = 400;

/// Marks the world view's own camera and tiles.
#[derive(Component)]
pub struct ViewPart;

#[derive(Resource, Default)]
pub struct Scene {
    camera: Option<Entity>,
    picture: Option<Handle<Image>>,
    size: UVec2,
    material: Option<Handle<StandardMaterial>>,
    tiles: BTreeMap<TileKey, Tile>,
    ground: Option<Arc<GroundNow>>,
    /// Goes up with every change to the ground or the look.
    version: u64,
    look: Look,
    /// What was drawn last: the camera, how tall, and which tiles.
    shown: Option<(ViewCamera, f64, BTreeSet<TileKey>)>,
    linger: u8,
    frame: u64,
}

#[derive(Default)]
struct Tile {
    entity: Option<Entity>,
    range: Option<(f32, f32)>,
    /// The version the drawn mesh was made at, and the one it should be.
    made: u64,
    wanted: u64,
    task: Option<(u64, Task<TileMesh>)>,
    /// The frame it was last drawn.
    used: u64,
}

type Placed<'w, 's> = Query<
    'w,
    's,
    (&'static mut Transform, &'static mut Visibility),
    (With<ViewPart>, Without<Camera>),
>;

type Eye<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Camera,
        &'static mut Transform,
        &'static mut Projection,
        &'static mut RenderTarget,
    ),
    With<ViewPart>,
>;

/// Brings the picture up to date with where the view looks and what has been
/// sculpted.
#[allow(clippy::too_many_arguments)]
pub fn draw_the_view(
    mut commands: Commands,
    mut state: ResMut<EditorState>,
    mut scene: ResMut<Scene>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut textures: ResMut<EguiUserTextures>,
    mut placed: Placed,
    mut eye: Eye,
) {
    let state = &mut *state;
    let scene = &mut *scene;
    let open = state.mode == Mode::View && state.view.size.x > 0;
    let Some(session) = state.terrain.session.as_mut().and_then(|s| s.as_mut().ok()) else {
        return;
    };
    if !open {
        if let Some((mut camera, ..)) = scene.camera.and_then(|at| eye.get_mut(at).ok()) {
            camera.is_active = false;
        }
        return;
    }
    let view = &mut state.view;
    scene.frame += 1;

    // What changed on the ground since the last frame.
    let change = session.take_change();
    if scene.ground.is_none() || change.everything || !change.chunks.is_empty() {
        scene.ground = Some(Arc::new(session.ground()));
        scene.version += 1;
    }
    let relook = scene.look != view.look;
    if relook {
        scene.look = view.look;
        scene.version += 1;
    }
    let version = scene.version;
    for (key, tile) in &mut scene.tiles {
        if relook || change.everything || change.chunks.iter().any(|c| key.shows(*c)) {
            tile.wanted = version;
        }
    }
    let ground = scene.ground.clone().expect("made above");

    // The picture, and the camera that draws it.
    if scene.size != view.size || scene.picture.is_none() {
        if let Some(old) = scene.picture.take() {
            textures.remove_image(&old);
        }
        let format = TextureFormat::Bgra8UnormSrgb;
        let image = Image::new_target_texture(view.size.x, view.size.y, format, None);
        let handle = images.add(image);
        view.texture = Some(textures.add_image(EguiTextureHandle::Strong(handle.clone())));
        scene.picture = Some(handle);
        scene.size = view.size;
        scene.linger = LINGER;
    }
    let picture = scene.picture.clone().expect("made above");
    if scene.camera.is_none() {
        let camera = Camera {
            order: -1,
            clear_color: ClearColorConfig::Custom(Color::srgb(0.10, 0.12, 0.17)),
            ..default()
        };
        scene.camera = Some(
            commands
                .spawn((
                    ViewPart,
                    Camera3d::default(),
                    camera,
                    Tonemapping::None,
                    DebandDither::Disabled,
                    RenderTarget::from(picture.clone()),
                ))
                .id(),
        );
        // The tiles bring their own light, in their colours.
        scene.material = Some(materials.add(StandardMaterial {
            unlit: true,
            cull_mode: None,
            ..default()
        }));
        scene.linger = LINGER;
    }
    let material = scene.material.clone().expect("made with the camera");

    // Finished tiles.
    for tile in scene.tiles.values_mut() {
        let Some((made, task)) = &mut tile.task else {
            continue;
        };
        let Some(done) = block_on(future::poll_once(task)) else {
            continue;
        };
        tile.made = *made;
        tile.task = None;
        tile.range = Some(done.range);
        let mesh = Mesh3d(meshes.add(done.mesh));
        match tile.entity {
            Some(entity) => {
                commands.entity(entity).insert(mesh);
            }
            None => {
                let parts = (
                    ViewPart,
                    mesh,
                    MeshMaterial3d(material.clone()),
                    NoFrustumCulling,
                    Visibility::Hidden,
                    Transform::default(),
                );
                tile.entity = Some(commands.spawn(parts).id());
            }
        }
        scene.linger = LINGER;
    }

    let tall = view.tall();
    settle(&mut view.camera, tall, &ground);
    let camera = view.camera;
    let high = f64::from(view.size.y);
    let tiles = &scene.tiles;
    // A tile is ready once its entity is there to be shown.
    let made = |key: TileKey| {
        let tile = tiles.get(&key)?;
        tile.entity
            .is_some_and(|entity| placed.contains(entity))
            .then_some(tile.range)?
    };
    let choice = choose(&camera, high, tall, view.detail, made);

    // Tiles to make: first those that are missing, then those out of date.
    let pool = AsyncComputeTaskPool::get();
    let room = pool.thread_num().max(1) * 2;
    let mut busy = scene.tiles.values().filter(|t| t.task.is_some()).count();
    let stale: Vec<TileKey> = choice
        .draw
        .iter()
        .copied()
        .filter(|key| scene.tiles.get(key).is_some_and(|t| t.made < t.wanted))
        .collect();
    let mut waiting = 0;
    for key in stale.into_iter().chain(choice.make.iter().copied()) {
        let tile = scene.tiles.entry(key).or_insert_with(|| Tile {
            wanted: version,
            used: scene.frame,
            ..default()
        });
        let ready = tile.entity.is_some() && tile.made >= tile.wanted;
        if ready {
            continue;
        }
        waiting += 1;
        if tile.task.is_some() || busy >= room {
            continue;
        }
        busy += 1;
        let (ground, look) = (ground.clone(), scene.look);
        let task = pool.spawn(async move { build(key, look, &ground) });
        tile.task = Some((version, task));
    }

    // Put the chosen tiles in place, and the rest away.
    let draw: BTreeSet<TileKey> = choice.draw.iter().copied().collect();
    let now = (camera, tall, draw);
    if scene.shown.as_ref() != Some(&now) {
        let anchor = camera.anchor();
        for (key, tile) in &mut scene.tiles {
            let Some((mut at, mut seen)) = tile.entity.and_then(|e| placed.get_mut(e).ok()) else {
                continue;
            };
            let show = now.2.contains(key);
            seen.set_if_neq(if show {
                Visibility::Visible
            } else {
                Visibility::Hidden
            });
            if show {
                tile.used = scene.frame;
                let corner = super::camera::cell_point(key.origin());
                let from = corner - DVec2::new(anchor.x, anchor.z);
                *at = Transform::from_xyz(from.x as f32, 0.0, from.y as f32).with_scale(Vec3::new(
                    1.0,
                    tall as f32,
                    1.0,
                ));
            }
        }
        scene.shown = Some(now);
        scene.linger = LINGER;
    }
    let draw = &scene.shown.as_ref().expect("set above").2;
    view.finest = draw.iter().map(|key| key.level).min().unwrap_or_default();
    view.tiles = draw.len();
    view.waiting = waiting;

    // Let go of the tiles longest out of view.
    if scene.tiles.len() > KEPT + view.detail.budget() {
        let mut old: Vec<(u64, TileKey)> = scene
            .tiles
            .iter()
            .filter(|(key, tile)| !draw.contains(key) && tile.task.is_none())
            .map(|(key, tile)| (tile.used, *key))
            .collect();
        old.sort();
        let spare = scene.tiles.len() - KEPT * 3 / 4 - view.detail.budget();
        for (_, key) in old.into_iter().take(spare) {
            if let Some(entity) = scene.tiles.remove(&key).and_then(|tile| tile.entity) {
                commands.entity(entity).despawn();
            }
        }
    }

    if let Some((mut own, mut at, mut lens, mut target)) =
        scene.camera.and_then(|entity| eye.get_mut(entity).ok())
    {
        own.is_active = scene.linger > 0;
        *at = camera.transform();
        *lens = Projection::Perspective(PerspectiveProjection {
            fov: FIELD_OF_VIEW as f32,
            aspect_ratio: camera.aspect as f32,
            near: (camera.distance * 0.002) as f32,
            far: (camera.distance * 100.0) as f32,
            ..default()
        });
        if target.as_image() != Some(&picture) {
            *target = RenderTarget::from(picture);
        }
        scene.linger = scene.linger.saturating_sub(1);
    }
    view.drawn = camera;
    view.drawn_tall = tall;
}

/// Eases the camera's focus onto the ground, and keeps the eye out of it.
fn settle(camera: &mut ViewCamera, tall: f64, ground: &GroundNow) {
    let level = level_for(camera);
    let height = |at: DVec2| {
        let cell = super::camera::cell_under(at);
        f64::from(ground.metres(cell, level)).max(0.0) * tall
    };
    let eye = camera.eye();
    let clear = height(DVec2::new(eye.x, eye.z)) + camera.distance * 0.05;
    let goal = height(camera.focus).max(clear - (eye.y - camera.ground));
    let off = goal - camera.ground;
    // Near enough stands still, so that a view left alone stops drawing.
    if off.abs() < camera.distance * 0.0005 {
        return;
    }
    if off.abs() > camera.distance {
        camera.ground = goal;
    } else {
        camera.ground += off * 0.25;
    }
}
