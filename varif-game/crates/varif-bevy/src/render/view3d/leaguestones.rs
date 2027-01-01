//! The leaguestones ([`varif_core::leaguestones`]), standing where the ground
//! puts them, and offered to be read by walking up to one
//! ([`super::reach`]).
//!
//! The stone is as the book has it: "a weathered block of bluestone standing
//! as thick as a saebylwood tree and twice as tall as a man on horseback,
//! engraved with runes and carved yhlgori script". PLACEHOLDER: the shape,
//! until there is a model, and its runes, which are strokes and no real
//! letters.

use std::f32::consts::{FRAC_PI_4, PI};

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use varif_core::{Command, StandingStone, WorldCell};

use super::effects::cell_height;
use super::ground::{cell_position, ViewFocus};
use super::params::{GroundView, ViewHolders};
use super::reach::{ReachSet, Thing, Use, WithinReach};
use super::surface::SurfaceObjectId;
use super::tactical::painted;
use super::terrain::STEP_HEIGHT;
use crate::game::level::WorldGround;
use crate::game::GameWorld;
use crate::render::palette::Palette;

/// Outline IDs, shared with the dead and the camp: two things with one ID
/// only lose the line between them.
const OBJECT_ID_BASE: u16 = 768;
const OBJECT_IDS: usize = 256;

/// How far off a stone is drawn, in cells: about a kilometre, where it is a
/// few pixels high. PLACEHOLDER.
const SEEN_FROM: i64 = 500;

/// The stone's size, in metres: how high, and half its width at the ground
/// and at the top.
const HIGH: f32 = 5.0;
const FOOT: f32 = 0.72;
const HEAD: f32 = 0.55;

/// How deep it stands in the ground, so that no slope shows its underside.
const SUNK: f32 = 1.2;

/// Adds the offer to the 3D view.
pub(crate) fn build_leaguestones(app: &mut App) {
    app.add_systems(
        Update,
        offer_the_stones
            .in_set(ReachSet::Offer)
            .run_if(resource_exists::<GameWorld>),
    );
}

/// What a stone offers whoever walks up to it.
fn offer_of(stone: &StandingStone) -> Option<Thing> {
    let key = stone.key.clone()?;
    Some(Thing {
        cell: stone.cell,
        offset: Vec2::ZERO,
        radius: FOOT,
        height: HIGH,
        words: "read the leaguestone".to_string(),
        does: Use::Command(Command::ReadLeaguestone { key }),
    })
}

fn is_near(a: WorldCell, b: WorldCell, cells: i64) -> bool {
    let (x, y) = (
        i64::from(a.x) - i64::from(b.x),
        i64::from(a.y) - i64::from(b.y),
    );
    x * x + y * y <= cells * cells
}

fn offer_the_stones(
    ground: Option<Res<WorldGround>>,
    focus: Option<Res<ViewFocus>>,
    mut offered: ResMut<WithinReach>,
) {
    let (Some(ground), Some(focus)) = (ground, focus) else {
        return;
    };
    let stones = ground.gen.stones().iter();
    let near = stones.filter(|stone| is_near(stone.cell, focus.cell, 8));
    offered.0.extend(near.filter_map(offer_of));
}

/// Half the stone's width `high` metres up.
fn half_at(high: f32) -> f32 {
    FOOT + (HEAD - FOOT) * (high / HIGH)
}

/// The block itself: square with its corners worn off, narrower toward the
/// top, and the top broken at a slant.
fn block_mesh() -> Mesh {
    // How far each corner is worn at each height, as a share of the width.
    let rings = [
        (-SUNK, [0.18, 0.12, 0.2, 0.14]),
        (1.1, [0.24, 0.1, 0.16, 0.2]),
        (2.6, [0.12, 0.2, 0.26, 0.12]),
        (4.0, [0.22, 0.14, 0.18, 0.28]),
        (HIGH, [0.3, 0.24, 0.34, 0.4]),
    ];
    let ring = |(high, worn): (f32, [f32; 4])| -> Vec<Vec3> {
        let half = half_at(high);
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        let points = corners.into_iter().zip(worn).enumerate();
        let points = points.flat_map(|(n, ((x, z), worn))| {
            let cut = 1.0 - 2.0 * worn;
            let (along, across) = (Vec2::new(x * cut, z), Vec2::new(x, z * cut));
            // Clockwise seen from above, from the north-west.
            if n % 2 == 0 {
                [across, along]
            } else {
                [along, across]
            }
        });
        let slant = |x: f32| if high == HIGH { x * 0.22 } else { 0.0 };
        points
            .map(|p| Vec3::new(p.x * half, high + slant(p.x), p.y * half))
            .collect()
    };
    let rings = rings.map(ring);
    let mut faces: Vec<[Vec3; 3]> = Vec::new();
    for pair in rings.windows(2) {
        for n in 0..8 {
            let next = (n + 1) % 8;
            let (low, high) = (&pair[0], &pair[1]);
            faces.push([low[n], high[n], high[next]]);
            faces.push([low[n], high[next], low[next]]);
        }
    }
    let top = &rings[4];
    faces.extend((1..7).map(|n| [top[0], top[n + 1], top[n]]));
    let normals = faces.iter().flat_map(|[a, b, c]| {
        let normal = (*b - *a).cross(*c - *a).normalize();
        [normal; 3]
    });
    let normals: Vec<Vec3> = normals.collect();
    let points: Vec<Vec3> = faces.concat();
    let count = points.len();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, points)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![Vec2::ZERO; count])
    .with_inserted_indices(Indices::U32((0..count as u32).collect()))
}

/// The strokes carved on the face to the north (−Z): rows of runes, each a
/// stem and what branches from it.
fn carving() -> Vec<Mesh> {
    /// The rows, the runes in each, and how high one is, in metres.
    const ROWS: usize = 8;
    const IN_A_ROW: usize = 3;
    const TALL: f32 = 0.28;
    let lean = ((FOOT - HEAD) / HIGH).atan();
    let mut strokes = Vec::new();
    for n in 0..ROWS * IN_A_ROW {
        let (row, place) = (n / IN_A_ROW, n % IN_A_ROW);
        let middle = Vec2::new(
            (place as f32 - 1.0) * 0.27,
            4.25 - row as f32 * (TALL + 0.12),
        );
        let mut stroke = |at: Vec2, long: f32, turn: f32| {
            let at = middle + at;
            let bar = Mesh::from(Cuboid::new(0.055, long, 0.03));
            let bar = bar.rotated_by(Quat::from_rotation_z(turn));
            let bar = bar.rotated_by(Quat::from_rotation_x(lean));
            strokes.push(bar.translated_by(Vec3::new(at.x, at.y, -half_at(at.y))));
        };
        stroke(Vec2::ZERO, TALL, 0.0);
        // Which branches a rune has goes by its place, so that none looks
        // like the one beside it.
        let kind = (n * 5 + row) % 7;
        if kind & 1 != 0 {
            stroke(Vec2::new(0.05, 0.07), 0.14, FRAC_PI_4);
        }
        if kind & 2 != 0 {
            stroke(Vec2::new(0.05, -0.05), 0.14, -FRAC_PI_4);
        }
        if kind & 4 != 0 {
            stroke(Vec2::new(-0.05, 0.02), 0.14, FRAC_PI_4);
        }
    }
    strokes
}

/// The stone, standing on its origin with its carved faces to the north and
/// the south.
fn stone_mesh(palette: &Palette) -> Mesh {
    let mut stone = painted(block_mesh(), palette, palette.swatch("Cold Ashlar"));
    let behind = Quat::from_rotation_y(PI);
    let front = carving().into_iter();
    let back = carving().into_iter().map(|bar| bar.rotated_by(behind));
    for bar in front.chain(back) {
        let bar = painted(bar, palette, palette.swatch("Cliff Teal"));
        stone
            .merge(&bar)
            .expect("both have positions, normals, UVs and colours");
    }
    stone
}

/// One of the stones drawn, by its place in the ground's list.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeaguestoneModel(usize);

/// Stands every stone near enough to be seen on its ground.
pub(crate) fn draw_leaguestones(
    mut commands: Commands,
    view: GroundView,
    holders: ViewHolders,
    mut meshes: ResMut<Assets<Mesh>>,
    mut made: Local<Option<Handle<Mesh>>>,
    mut models: Query<(Entity, &LeaguestoneModel, &mut Transform)>,
) {
    let (Some(ground), Some(material), Some(origin), Some(stream), Some(focus)) = (
        view.ground,
        view.material,
        view.origin,
        view.stream,
        view.focus,
    ) else {
        return;
    };
    let on_map = holders.strategy.is_some_and(|s| s.active);
    let gen = &ground.gen;
    let place = |n: usize| {
        let stone = gen.stones().get(n)?;
        if on_map || !is_near(stone.cell, focus.cell, SEEN_FROM) {
            return None;
        }
        let height = cell_height(&stream, stone.cell)
            .unwrap_or_else(|| f32::from(gen.stamps.height(stone.cell, &gen.maps)) * STEP_HEIGHT);
        let at = cell_position(stone.cell, 0.0, *origin).with_y(height);
        let (x, z) = (stone.faces.x - stone.cell.x, stone.faces.y - stone.cell.y);
        let way = Vec3::new(x as f32, 0.0, z as f32);
        Some(Transform::from_translation(at).looking_to(way, Vec3::Y))
    };
    let mut drawn = vec![false; gen.stones().len()];
    for (entity, model, mut transform) in &mut models {
        match place(model.0) {
            Some(at) => {
                drawn[model.0] = true;
                transform.set_if_neq(at);
            }
            None => commands.entity(entity).despawn(),
        }
    }
    for n in (0..drawn.len()).filter(|&n| !drawn[n]) {
        let Some(at) = place(n) else {
            continue;
        };
        let mesh = made.get_or_insert_with(|| meshes.add(stone_mesh(&ground.palette)));
        commands.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.0.clone()),
            at,
            SurfaceObjectId(OBJECT_ID_BASE + (n % OBJECT_IDS) as u16),
            LeaguestoneModel(n),
            Name::new("Leaguestone"),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::view3d::ground::tests::slice_ground;
    use bevy::camera::primitives::MeshAabb;
    use bevy::mesh::VertexAttributeValues;

    /// Twice a rider's height, and as thick as a tree. Every face of the
    /// block looks outward.
    #[test]
    fn the_stone_is_as_the_book_has_it() {
        let size = stone_mesh(&Palette::bundled()).get_aabb().unwrap();
        let top = size.center.y + size.half_extents.y;
        assert!((4.8..5.4).contains(&top), "{top}");
        assert!((0.6..0.9).contains(&size.half_extents.x));

        let block = block_mesh();
        let read = |attribute| match block.attribute(attribute) {
            Some(VertexAttributeValues::Float32x3(values)) => values.clone(),
            _ => panic!("three numbers each"),
        };
        let points = read(Mesh::ATTRIBUTE_POSITION);
        let normals = read(Mesh::ATTRIBUTE_NORMAL);
        for (point, normal) in points.iter().zip(&normals) {
            let out = Vec3::from(*point) - Vec3::Y * 2.0;
            assert!(out.dot(Vec3::from(*normal)) > 0.0, "{point:?} {normal:?}");
        }
    }

    #[test]
    fn a_stone_with_words_on_it_is_offered_to_be_read() {
        let gen = slice_ground();
        let keys: Vec<_> = gen.stones().iter().filter_map(offer_of).collect();
        assert_eq!(keys.len(), 3);
        let first = Command::ReadLeaguestone {
            key: "yhlvyn".to_string(),
        };
        assert!(keys
            .iter()
            .any(|thing| thing.does == Use::Command(first.clone())));
        let mut blank = gen.stones()[0].clone();
        blank.key = None;
        assert_eq!(offer_of(&blank), None);
    }
}
