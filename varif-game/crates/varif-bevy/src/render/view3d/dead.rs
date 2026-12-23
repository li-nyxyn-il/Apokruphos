//! The dead who lie where they fell, and the marks left for those laid to
//! rest ([`varif_core::burial`]): small props beside the road, or where the
//! road meets a town.
//!
//! PLACEHOLDER: shapes and colours, until there are models. Everything here
//! only reads the world.

use std::collections::BTreeMap;

use bevy::prelude::*;
use varif_core::{spot_cell, PersonId, Rest, Spot, World as VarifWorld, WorldCell, WorldGen};

use super::effects::cell_height;
use super::ground::{cell_position, TerrainStream};
use super::params::{GroundView, ViewHolders};
use super::surface::SurfaceObjectId;
use super::tactical::painted;
use crate::game::GameWorld;
use crate::render::palette::Palette;

/// Outline IDs of their own, above the party's, the creatures' and a
/// fight's, and below the buildings'.
const OBJECT_ID_BASE: u16 = 768;
const OBJECT_IDS: usize = 256;

/// One of the props: a body, or what was left for one laid to rest.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DeadProp {
    pub person: PersonId,
    /// `None` for a body nobody has tended.
    pub mark: Option<Rest>,
}

/// Every prop of `world`, and the cell of the road it is nearest.
pub fn props(world: &VarifWorld, gen: &WorldGen) -> Vec<(DeadProp, WorldCell)> {
    let bodies = world.bodies.iter().filter_map(|body| {
        let prop = DeadProp {
            person: body.person,
            mark: None,
        };
        Some((prop, body.at?))
    });
    let marks = world.marks.iter().map(|mark| {
        let prop = DeadProp {
            person: mark.person,
            mark: Some(mark.how),
        };
        (prop, mark.at)
    });
    let on_ground = |(prop, at): (DeadProp, Spot)| Some((prop, spot_cell(world, gen, at)?));
    bodies.chain(marks).filter_map(on_ground).collect()
}

/// The open cell `turn` places round the middle of the road from `near`, so
/// that several who fell together do not lie in one heap.
fn beside(near: WorldCell, turn: usize, stream: &TerrainStream) -> WorldCell {
    let ring = [
        (3, -2),
        (-3, 2),
        (2, 3),
        (-2, -3),
        (4, 1),
        (-4, -1),
        (1, -4),
        (-1, 4),
    ];
    let cells = (0..ring.len()).map(|n| {
        let (x, y): (i32, i32) = ring[(turn + n) % ring.len()];
        let far = (turn / ring.len()) as i32 * 2;
        near.offset(x + far * x.signum(), y + far * y.signum())
    });
    let open = |cell: &WorldCell| {
        let (x, y) = cell.in_chunk();
        let chunk = stream.streamer.chunk(cell.chunk());
        chunk.is_some_and(|chunk| chunk.walkable(x, y))
    };
    let mut cells = cells;
    let first = cells.clone().next().unwrap_or(near);
    cells.find(open).unwrap_or(first)
}

/// The prop, standing on its origin, in metres. PLACEHOLDER.
fn model_mesh(mark: Option<Rest>, palette: &Palette) -> Mesh {
    let block = |size: Vec3, at: Vec3| Mesh::from(Cuboid::from_size(size)).translated_by(at);
    let log = |turn: f32, lift: f32| {
        block(Vec3::new(0.22, 0.2, 1.9), Vec3::Y * lift).rotated_by(Quat::from_rotation_y(turn))
    };
    let (parts, colour) = match mark {
        // Lying on their back under a cloak.
        None => {
            let body = Capsule3d::new(0.24, 1.1).mesh().build();
            let body = body.rotated_by(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2));
            let head = Sphere::new(0.15).mesh().uv(12, 8);
            let parts = vec![
                body.translated_by(Vec3::Y * 0.24),
                head.translated_by(Vec3::new(0.0, 0.17, -0.92)),
            ];
            (parts, "Cloak Mid")
        }
        Some(Rest::Grave) => {
            let mound = Vec3::new(0.9, 0.3, 1.9);
            let stone = Vec3::new(0.6, 0.9, 0.16);
            let parts = vec![
                block(mound, Vec3::Y * 0.15),
                block(stone, Vec3::new(0.0, 0.45, -1.1)),
            ];
            (parts, "Silver Mid")
        }
        Some(Rest::Tomb) => {
            let parts = vec![
                block(Vec3::new(1.8, 0.6, 2.6), Vec3::Y * 0.3),
                block(Vec3::new(1.4, 0.5, 2.1), Vec3::Y * 0.85),
                block(Vec3::new(0.8, 0.4, 1.4), Vec3::Y * 1.3),
            ];
            (parts, "Silver Mid")
        }
        // What the fire left: with an urn, only the burned ground.
        Some(Rest::Pyre) => (vec![log(0.5, 0.1), log(-0.6, 0.25)], "Void Ink"),
        Some(Rest::Urn) => (vec![log(0.5, 0.1)], "Void Ink"),
    };
    let whole = parts.into_iter().reduce(|mut whole, part| {
        whole
            .merge(&part)
            .expect("both have positions, normals and UVs");
        whole
    });
    let whole = whole.expect("every prop has a part");
    painted(whole, palette, palette.swatch(colour))
}

/// Puts a prop on the ground for each of the dead near enough to be drawn,
/// and takes away those that are gone.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_the_dead(
    mut commands: Commands,
    view: GroundView,
    holders: ViewHolders,
    game: Option<Res<GameWorld>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut made: Local<BTreeMap<Option<Rest>, Handle<Mesh>>>,
    mut wanted: Local<Vec<(DeadProp, WorldCell)>>,
    mut models: Query<(Entity, &DeadProp, &mut Transform)>,
) {
    let (Some(game), Some(ground), Some(material), Some(origin), Some(stream)) =
        (game, view.ground, view.material, view.origin, view.stream)
    else {
        return;
    };
    if game.is_changed() || ground.is_changed() {
        *wanted = props(&game.0, &ground.gen);
    }
    let on_map = holders.strategy.is_some_and(|s| s.active);
    let shown = if on_map { &[][..] } else { wanted.as_slice() };
    let mut standing = BTreeMap::new();
    for (n, (prop, near)) in shown.iter().enumerate() {
        if stream.streamer.chunk(near.chunk()).is_none() {
            continue;
        }
        let cell = beside(*near, n, &stream);
        if let Some(height) = cell_height(&stream, cell) {
            let at = cell_position(cell, 0.0, *origin).with_y(height);
            let turned = Quat::from_rotation_y(n as f32 * 0.7);
            let at = Transform::from_translation(at).with_rotation(turned);
            standing.insert(*prop, (n, at));
        }
    }
    for (entity, prop, mut transform) in &mut models {
        match standing.remove(prop) {
            Some((_, at)) => {
                transform.set_if_neq(at);
            }
            None => commands.entity(entity).despawn(),
        }
    }
    for (prop, (n, at)) in standing {
        let mesh = made
            .entry(prop.mark)
            .or_insert_with(|| meshes.add(model_mesh(prop.mark, &ground.palette)));
        commands.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.0.clone()),
            at,
            SurfaceObjectId(OBJECT_ID_BASE + (n % OBJECT_IDS) as u16),
            prop,
            Name::new("The dead"),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::camera::primitives::MeshAabb;

    #[test]
    fn every_prop_stands_on_the_ground() {
        let palette = Palette::bundled();
        let marks = Rest::ALL.map(Some).into_iter().chain([None]);
        for mark in marks {
            let size = model_mesh(mark, &palette).get_aabb().unwrap();
            let feet = size.center.y - size.half_extents.y;
            assert!(feet.abs() < 0.03, "{mark:?}: {feet}");
        }
    }
}
