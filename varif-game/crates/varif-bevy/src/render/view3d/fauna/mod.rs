//! The wildlife of the 3D view (Casimir, 30 Dec 2026: fill the world out with
//! animals): the shapes every animal is drawn with ([`shapes`]), the great
//! herds on the land ([`herds`]) and the birds over it ([`birds`]).
//!
//! The creatures the party can meet are the core's ([`varif_core::roam`]), and
//! [`super::mob_model`] draws them with the same shapes. What is here only
//! reads the world: nothing it does is saved or changes a rule (Fauna 8.1).
//!
//! An animal alone costs next to nothing, but every entity costs a draw in the
//! ID pass, so animals in number are posed on the processor and drawn as one
//! mesh ([`shapes::Drove`]).

pub mod birds;
pub mod herds;
pub mod shapes;

use bevy::camera::visibility::NoFrustumCulling;
use bevy::ecs::system::SystemParam;
use bevy::math::DVec2;
use bevy::prelude::*;
use varif_core::{WorldCell, CHUNK_SIZE};

use super::ground::{GroundOrigin, TerrainMaterial, ViewFocus};
use super::surface::hash_u32;
use super::terrain::CELL_METRES;
use super::time_lapse::TimeLapse;
use crate::game::clock::ClockHeld;

/// Whether the wildlife is to be drawn at all, and whether it moves.
#[derive(SystemParam)]
pub(crate) struct Stage<'w> {
    lapse: Option<Res<'w, TimeLapse>>,
    held: Option<Res<'w, ClockHeld>>,
    time: Res<'w, Time>,
}

impl Stage<'_> {
    /// The view is up over the country and passes it by in seconds.
    fn is_aloft(&self) -> bool {
        self.lapse.as_ref().is_some_and(|lapse| lapse.is_aloft())
    }

    /// A capture is on: the same frame has to come out the same.
    fn is_held(&self) -> bool {
        self.held.is_some()
    }

    fn seconds(&self) -> f32 {
        if self.is_held() {
            0.0
        } else {
            self.time.delta_secs()
        }
    }
}

/// Where the party is in the world, in metres east and south.
fn place_of(focus: &ViewFocus) -> DVec2 {
    middle_of(focus.cell) + focus.offset.as_dvec2() * f64::from(CELL_METRES)
}

/// The middle of `cell` in the world, in metres.
fn middle_of(cell: WorldCell) -> DVec2 {
    (DVec2::new(cell.x.into(), cell.y.into()) + 0.5) * f64::from(CELL_METRES)
}

/// The cell at `place`, in metres.
fn cell_at(place: DVec2) -> WorldCell {
    let cell = (place / f64::from(CELL_METRES)).floor();
    WorldCell::new(cell.x as i32, cell.y as i32)
}

/// `place` as the scene counts it, from the floating origin.
fn in_scene(place: DVec2, height: f32, origin: GroundOrigin) -> Vec3 {
    let side = f64::from(CHUNK_SIZE) * f64::from(CELL_METRES);
    let corner = DVec2::new(origin.0.x.into(), origin.0.y.into()) * side;
    let from = (place - corner).as_vec2();
    Vec3::new(from.x, height, from.y)
}

/// A number from 0 to 1 that is always the same for `seed` and `n`.
fn chance(seed: u32, n: u32) -> f32 {
    let mixed = hash_u32(seed ^ hash_u32(n.wrapping_mul(0x9e37_79b1).wrapping_add(0x7f4a_7c15)));
    (mixed >> 8) as f32 / 16_777_216.0
}

/// The heading of `way`, clockwise from north, in radians.
fn heading_of(way: Vec2) -> f32 {
    way.x.atan2(-way.y)
}

/// The way a heading goes, in metres east and south.
fn way_of(heading: f32) -> Vec2 {
    Vec2::new(heading.sin(), -heading.cos())
}

/// One mesh that is made anew as what it draws moves.
#[derive(Default)]
struct Living {
    drawn: Option<(Entity, Handle<Mesh>)>,
}

impl Living {
    /// Draws `mesh` from `at`, or nothing.
    fn show<B: Bundle>(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        material: &TerrainMaterial,
        mesh: Option<Mesh>,
        at: Vec3,
        with: impl FnOnce() -> B,
    ) {
        let Some(mesh) = mesh else {
            if let Some((entity, _)) = self.drawn.take() {
                commands.entity(entity).despawn();
            }
            return;
        };
        let at = Transform::from_translation(at);
        match &self.drawn {
            Some((entity, handle)) => {
                // The handle is held, so the asset is there to take the place of.
                let _ = meshes.insert(handle.id(), mesh);
                commands.entity(*entity).insert(at);
            }
            None => {
                let handle = meshes.add(mesh);
                let entity = commands
                    .spawn((
                        Mesh3d(handle.clone()),
                        MeshMaterial3d(material.0.clone()),
                        at,
                        // Its bounds change with every step.
                        NoFrustumCulling,
                        with(),
                    ))
                    .id();
                self.drawn = Some((entity, handle));
            }
        }
    }
}
