//! The far terrain (Pixel Vista roadmap step 45, spec §2.1): rings of
//! coarser and coarser ground round the near terrain, out to level 6.
//!
//! - **Levels.** Level `k` (1 to [`FAR_LEVELS`]) is a square grid of
//!   [`LEVEL_QUADS`] × [`LEVEL_QUADS`] quads, 2^`k` cells (2^(`k`+1) m)
//!   apart, with a square hole where the finer ground is: the near
//!   terrain's 7 × 7 chunks inside level 1, level `k` − 1 inside level `k`.
//!   Each level is centred on the focus, snapped to twice its own spacing,
//!   so its corners are corners of the next level's grid and every hole is
//!   exactly the square inside it.
//! - **Heights.** The core's [`ground_height_coarse`]: the painted height
//!   and the macro relief, without the local relief. Each level leaves out
//!   the ridges finer than its spacing, so a level's outer edge takes the
//!   next level's heights and the two share it exactly.
//! - **Geomorphing.** On a level's outer edge every other vertex sits on
//!   the straight edge of the coarser level's quad beyond it, and the next
//!   ring in is half way there, so the levels meet with no cracks and no
//!   step.
//! - **Skirts.** Each level hangs a curtain down from the edge of its hole.
//!   The near terrain has the local relief and the far terrain does not,
//!   so their edges can differ by a few metres; looking out from inside,
//!   the curtain fills that gap.
//!
//! Colours are each quad's biome colour, in the same placeholder sun bands
//! as the near terrain, until step 46. A level is rebuilt on a background
//! task when its centre moves, and the old one stays until the new one is
//! ready.

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use varif_core::{
    biome_of, ground_height_coarse, WorldCell, WorldGen, CHUNK_SIZE, STEP_METRES, SUB_STEPS,
};

use super::ground::{to_bevy_mesh, Ground, GroundOrigin, TerrainMaterial, ViewFocus};
use super::stream::VIEW_RADIUS;
use super::surface::{
    SURFACE_FLAG_SHADE_STEP, SURFACE_ID_GROUND, SURFACE_ID_SKIRT, SURFACE_ID_WATER,
};
use super::terrain::{TerrainColours, TerrainMesh, CELL_METRES};
use crate::render::palette::Palette;

/// The coarsest level drawn (the roadmap: out to level 6, about ±16 km).
pub const FAR_LEVELS: u32 = 6;

/// Quads across a level (spec §2.1: 256 × 256 vertices a level).
pub const LEVEL_QUADS: i32 = 256;

/// How far below the edge of level 1's hole its skirt hangs, in metres:
/// more than the near terrain's local relief and its rounding.
pub const NEAR_SKIRT: f32 = 16.0;

/// One level's square, in world cell corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelFrame {
    pub level: u32,
    /// Cells between grid lines: 2^`level`.
    pub spacing: i32,
    /// The centre, a multiple of twice the spacing.
    pub centre: (i32, i32),
    /// The outer square, inclusive of its corners.
    pub outer_min: (i32, i32),
    pub outer_max: (i32, i32),
    /// The hole, where the finer ground is.
    pub hole_min: (i32, i32),
    pub hole_max: (i32, i32),
}

impl LevelFrame {
    /// How far below the hole's edge the skirt hangs, in metres.
    pub fn skirt(&self) -> f32 {
        NEAR_SKIRT.max(2.0 * self.spacing as f32 * CELL_METRES)
    }

    /// True when the quad with its top-left corner at `(x, y)` lies in the
    /// hole.
    fn in_hole(&self, x: i32, y: i32) -> bool {
        let s = self.spacing;
        self.hole_min.0 <= x
            && x + s <= self.hole_max.0
            && self.hole_min.1 <= y
            && y + s <= self.hole_max.1
    }
}

/// `v` rounded to the nearest multiple of `m`.
fn snap(v: i32, m: i32) -> i32 {
    (v + m / 2).div_euclid(m) * m
}

/// The near terrain's square for a focus: the 7 × 7 chunks round its
/// chunk, in cell corners.
pub fn near_square(focus: WorldCell) -> ((i32, i32), (i32, i32)) {
    let c = focus.chunk();
    (
        (
            (c.x - VIEW_RADIUS) * CHUNK_SIZE,
            (c.y - VIEW_RADIUS) * CHUNK_SIZE,
        ),
        (
            (c.x + VIEW_RADIUS + 1) * CHUNK_SIZE,
            (c.y + VIEW_RADIUS + 1) * CHUNK_SIZE,
        ),
    )
}

/// Every level's square for a focus, level 1 first.
pub fn frames(focus: WorldCell) -> Vec<LevelFrame> {
    let mut hole = near_square(focus);
    (1..=FAR_LEVELS)
        .map(|level| {
            let spacing = 1 << level;
            let centre = (snap(focus.x, 2 * spacing), snap(focus.y, 2 * spacing));
            let half = LEVEL_QUADS / 2 * spacing;
            let frame = LevelFrame {
                level,
                spacing,
                centre,
                outer_min: (centre.0 - half, centre.1 - half),
                outer_max: (centre.0 + half, centre.1 + half),
                hole_min: hole.0,
                hole_max: hole.1,
            };
            hole = (frame.outer_min, frame.outer_max);
            frame
        })
        .collect()
}

/// A level's vertex heights in metres, row by row (`LEVEL_QUADS + 1` a
/// row), geomorphed toward the next level on its outer two rings.
pub fn level_heights(frame: &LevelFrame, gen: &WorldGen) -> Vec<f32> {
    let n = (LEVEL_QUADS + 1) as usize;
    let last = n - 1;
    let s = frame.spacing;
    let metres = |sub: i32| sub as f32 / SUB_STEPS as f32 * STEP_METRES as f32;
    let raw: Vec<f32> = (0..n)
        .flat_map(|j| (0..n).map(move |i| (i, j)))
        .map(|(i, j)| {
            let cell = WorldCell::new(
                frame.outer_min.0 + i as i32 * s,
                frame.outer_min.1 + j as i32 * s,
            );
            // The outer edge is the next level's too, and a level leaves
            // out the macro ridges finer than its spacing: take the next
            // level's height there, so both levels have the same edge.
            let outer = i == 0 || j == 0 || i == last || j == last;
            let level = frame.level + u32::from(outer);
            metres(ground_height_coarse(gen.seed, &gen.maps, cell, level))
        })
        .collect();
    let at = |i: usize, j: usize| raw[j * n + i];
    let mut heights = raw.clone();
    for j in 0..n {
        for i in 0..n {
            let edge = i.min(j).min(last - i).min(last - j);
            let weight = match edge {
                0 => 1.0,
                1 => 0.5,
                _ => continue,
            };
            // The coarser grid's vertices are the even ones; between them,
            // the straight edge of its quad (split north-west to south-east).
            let target = match (i % 2, j % 2) {
                (0, 0) => continue,
                (1, 0) => (at(i - 1, j) + at(i + 1, j)) / 2.0,
                (0, 1) => (at(i, j - 1) + at(i, j + 1)) / 2.0,
                _ => (at(i - 1, j - 1) + at(i + 1, j + 1)) / 2.0,
            };
            heights[j * n + i] = at(i, j) + (target - at(i, j)) * weight;
        }
    }
    heights
}

/// Builds a level's mesh, its positions from its centre.
pub fn mesh_level(
    frame: &LevelFrame,
    gen: &WorldGen,
    _palette: &Palette,
    colours: &TerrainColours,
) -> TerrainMesh {
    let n = (LEVEL_QUADS + 1) as usize;
    let s = frame.spacing;
    let heights = level_heights(frame, gen);
    let h = |i: i32, j: i32| heights[j as usize * n + i as usize];
    let at = |i: i32, j: i32, height: f32| {
        [
            ((frame.outer_min.0 + i * s - frame.centre.0) as f32) * CELL_METRES,
            height,
            ((frame.outer_min.1 + j * s - frame.centre.1) as f32) * CELL_METRES,
        ]
    };
    let mut mesh = TerrainMesh::default();
    let quad = |mesh: &mut TerrainMesh,
                corners: [[f32; 3]; 4],
                normal: [f32; 3],
                colour: u8,
                surface_id: u16,
                flags: u8| {
        let base = mesh.positions.len() as u32;
        for corner in corners {
            mesh.positions.push(corner);
            mesh.normals.push(normal);
            mesh.colours.push(colour);
            mesh.surface_ids.push(surface_id);
            mesh.flags.push(flags);
        }
        mesh.indices
            .extend([base, base + 3, base + 2, base, base + 2, base + 1]);
    };
    for j in 0..LEVEL_QUADS {
        for i in 0..LEVEL_QUADS {
            let (x, y) = (frame.outer_min.0 + i * s, frame.outer_min.1 + j * s);
            if frame.in_hole(x, y) {
                continue;
            }
            let corners = [
                at(i, j, h(i, j)),
                at(i + 1, j, h(i + 1, j)),
                at(i + 1, j + 1, h(i + 1, j + 1)),
                at(i, j + 1, h(i, j + 1)),
            ];
            let normal = quad_normal(&corners);
            let middle = WorldCell::new(x + s / 2, y + s / 2);
            let (base, surface_id) =
                if ground_height_coarse(gen.seed, &gen.maps, middle, frame.level) <= 0 {
                    (colours.water, SURFACE_ID_WATER)
                } else {
                    let colour = biome_of(gen.seed, middle, &gen.maps)
                        .and_then(|biome| colours.biomes.get(biome).copied())
                        .unwrap_or(colours.unpainted);
                    (colour, SURFACE_ID_GROUND)
                };
            quad(&mut mesh, corners, normal, base, surface_id, 0);
        }
    }
    // The skirt round the hole: along each grid edge on the hole's border.
    let skirt = frame.skirt();
    let index = |v: i32, min: i32| (v - min) / s;
    let (hx0, hy0) = frame.hole_min;
    let (hx1, hy1) = frame.hole_max;
    let hang = |mesh: &mut TerrainMesh, a: (i32, i32), b: (i32, i32), normal: [f32; 3]| {
        let (ai, aj) = (index(a.0, frame.outer_min.0), index(a.1, frame.outer_min.1));
        let (bi, bj) = (index(b.0, frame.outer_min.0), index(b.1, frame.outer_min.1));
        let (ha, hb) = (h(ai, aj), h(bi, bj));
        quad(
            mesh,
            [
                at(ai, aj, ha),
                at(bi, bj, hb),
                at(bi, bj, hb - skirt),
                at(ai, aj, ha - skirt),
            ],
            normal,
            colours.rock,
            SURFACE_ID_SKIRT,
            SURFACE_FLAG_SHADE_STEP,
        );
    };
    let mut x = hx0;
    while x < hx1 {
        hang(&mut mesh, (x, hy0), (x + s, hy0), [0.0, 0.0, 1.0]);
        hang(&mut mesh, (x, hy1), (x + s, hy1), [0.0, 0.0, -1.0]);
        x += s;
    }
    let mut y = hy0;
    while y < hy1 {
        hang(&mut mesh, (hx0, y), (hx0, y + s), [1.0, 0.0, 0.0]);
        hang(&mut mesh, (hx1, y), (hx1, y + s), [-1.0, 0.0, 0.0]);
        y += s;
    }
    mesh
}

/// The upward normal of a quad, from its two triangles.
fn quad_normal(c: &[[f32; 3]; 4]) -> [f32; 3] {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let a = cross(sub(c[3], c[0]), sub(c[2], c[0]));
    let b = cross(sub(c[2], c[0]), sub(c[1], c[0]));
    let v = [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length == 0.0 {
        [0.0, 1.0, 0.0]
    } else {
        [v[0] / length, v[1] / length, v[2] / length]
    }
}

/// Marks a drawn level of the far terrain.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FarLevel(pub LevelFrame);

/// The far terrain's levels: what is drawn and what is being built.
#[derive(Resource, Default)]
pub struct FarTerrain {
    drawn: Vec<Option<(LevelFrame, Entity)>>,
    building: Vec<Option<(LevelFrame, Task<TerrainMesh>)>>,
}

/// Where a level is placed: its centre, from the origin.
pub fn level_position(frame: &LevelFrame, origin: GroundOrigin) -> Vec3 {
    let corner = origin.0.origin();
    Vec3::new(
        (i64::from(frame.centre.0) - i64::from(corner.x)) as f32 * CELL_METRES,
        0.0,
        (i64::from(frame.centre.1) - i64::from(corner.y)) as f32 * CELL_METRES,
    )
}

/// Rebuilds the levels whose square has moved, one new build a frame, and
/// swaps each in when it is ready.
pub(crate) fn stream_far_terrain(
    mut commands: Commands,
    ground: Option<Res<Ground>>,
    focus: Option<Res<ViewFocus>>,
    origin: Option<Res<GroundOrigin>>,
    far: Option<ResMut<FarTerrain>>,
    material: Option<Res<TerrainMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let (Some(ground), Some(focus), Some(origin), Some(mut far), Some(material)) =
        (ground, focus, origin, far, material)
    else {
        return;
    };
    let far = &mut *far;
    let levels = FAR_LEVELS as usize;
    far.drawn.resize_with(levels, || None);
    far.building.resize_with(levels, || None);
    for level in 0..levels {
        let Some((frame, task)) = far.building[level].as_mut() else {
            continue;
        };
        let Some(mesh) = check_ready(task) else {
            continue;
        };
        let frame = *frame;
        far.building[level] = None;
        let entity = commands
            .spawn((
                Mesh3d(meshes.add(to_bevy_mesh(&mesh, &ground.palette))),
                MeshMaterial3d(material.0.clone()),
                Transform::from_translation(level_position(&frame, *origin)),
                FarLevel(frame),
            ))
            .id();
        if let Some((_, old)) = far.drawn[level].replace((frame, entity)) {
            commands.entity(old).despawn();
        }
    }
    let wanted = frames(focus.cell);
    for (level, frame) in wanted.into_iter().enumerate() {
        let drawn = far.drawn[level].map(|(f, _)| f);
        let building = far.building[level].as_ref().map(|(f, _)| *f);
        if drawn == Some(frame) || building == Some(frame) {
            continue;
        }
        let (gen, palette, colours) = (
            ground.gen.clone(),
            ground.palette.clone(),
            ground.colours.clone(),
        );
        let task = AsyncComputeTaskPool::get()
            .spawn(async move { mesh_level(&frame, &gen, &palette, &colours) });
        far.building[level] = Some((frame, task));
        break;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::view3d::ground::tests::slice_ground;
    use varif_core::{BiomeMap, HeightMap, RoadTrack};

    fn foci(gen: &WorldGen) -> Vec<WorldCell> {
        gen.roads
            .lines
            .iter()
            .flat_map(|line| {
                let track = RoadTrack::of(line);
                [1, 5].map(|share| track.cell_at(track.length() * share / 7))
            })
            .chain([
                WorldCell::new(0, 0),
                WorldCell::new(-7, 12345),
                WorldCell::new(1_000_003, -999),
            ])
            .collect()
    }

    /// Each level's hole is the square inside it, on its own grid, and
    /// well inside its outer square.
    #[test]
    fn the_levels_nest_on_each_others_grids() {
        let gen = slice_ground();
        for focus in foci(&gen) {
            let frames = frames(focus);
            assert_eq!(frames.len(), FAR_LEVELS as usize);
            let mut inner = near_square(focus);
            for frame in &frames {
                assert_eq!((frame.hole_min, frame.hole_max), inner);
                let s = frame.spacing;
                for v in [
                    frame.hole_min.0,
                    frame.hole_min.1,
                    frame.hole_max.0,
                    frame.hole_max.1,
                ] {
                    assert_eq!(
                        v.rem_euclid(s),
                        0,
                        "the hole is on level {}'s grid",
                        frame.level
                    );
                }
                for v in [
                    frame.outer_min.0,
                    frame.outer_min.1,
                    frame.outer_max.0,
                    frame.outer_max.1,
                ] {
                    assert_eq!(
                        v.rem_euclid(2 * s),
                        0,
                        "the outer square is on the next level's grid"
                    );
                }
                assert!(
                    frame.outer_min.0 + 2 * s <= frame.hole_min.0
                        && frame.hole_max.0 + 2 * s <= frame.outer_max.0
                );
                assert!(
                    frame.outer_min.1 + 2 * s <= frame.hole_min.1
                        && frame.hole_max.1 + 2 * s <= frame.outer_max.1
                );
                inner = (frame.outer_min, frame.outer_max);
            }
        }
    }

    /// Done when (Pixel Vista roadmap step 45), between far levels: where
    /// a level's outer edge meets the next level's hole, every vertex of
    /// the finer level lies on the coarser level's edge: no cracks.
    #[test]
    fn each_level_meets_the_next_with_no_crack() {
        let gen = slice_ground();
        let focus = RoadTrack::of(&gen.roads.lines[0]).cell_at(40);
        assert_no_cracks(&gen, focus, 3);
    }

    /// The same on mountains (step 56), where every far level has macro
    /// ridges and each drops the octave finer than its spacing: the levels
    /// still share their edges.
    #[test]
    fn levels_meet_with_no_crack_on_mountains() {
        let mut gen = slice_ground();
        let grid = gen.maps.height.grid;
        let pixels = (grid.width * grid.height) as usize;
        gen.maps.height = HeightMap::new(
            grid,
            0,
            8000,
            vec![HeightMap::grey_for(0, 8000, 3500); pixels],
        );
        gen.maps.biome = BiomeMap::new(grid, &vec![None; pixels]);
        let focus = RoadTrack::of(&gen.roads.lines[0]).cell_at(40);
        assert_no_cracks(&gen, focus, FAR_LEVELS as usize - 1);
    }

    /// Checks the first `pairs` pairs of next-door levels round `focus`.
    fn assert_no_cracks(gen: &WorldGen, focus: WorldCell, pairs: usize) {
        let frames = frames(focus);
        let n = (LEVEL_QUADS + 1) as usize;
        for pair in frames.windows(2).take(pairs) {
            let (fine, coarse) = (&pair[0], &pair[1]);
            let (hf, hc) = (level_heights(fine, gen), level_heights(coarse, gen));
            // The coarse level's height at a cell corner on one of its grid
            // edges, along that edge.
            let coarse_at = |x: i32, y: i32| {
                let s = coarse.spacing;
                let (fx, fy) = (
                    (x - coarse.outer_min.0) as f32 / s as f32,
                    (y - coarse.outer_min.1) as f32 / s as f32,
                );
                let (i0, j0) = (fx.floor() as usize, fy.floor() as usize);
                let (tx, ty) = (fx - i0 as f32, fy - j0 as f32);
                let h = |i: usize, j: usize| hc[j * n + i];
                if ty == 0.0 {
                    h(i0, j0) + (h((i0 + 1).min(n - 1), j0) - h(i0, j0)) * tx
                } else {
                    h(i0, j0) + (h(i0, (j0 + 1).min(n - 1)) - h(i0, j0)) * ty
                }
            };
            let last = n - 1;
            let mut checked = 0;
            for j in 0..n {
                for i in 0..n {
                    if !(i == 0 || j == 0 || i == last || j == last) {
                        continue;
                    }
                    let x = fine.outer_min.0 + i as i32 * fine.spacing;
                    let y = fine.outer_min.1 + j as i32 * fine.spacing;
                    let gap = (hf[j * n + i] - coarse_at(x, y)).abs();
                    assert!(
                        gap < 1e-3,
                        "level {} at ({x}, {y}) is {gap} m off level {}",
                        fine.level,
                        coarse.level
                    );
                    checked += 1;
                }
            }
            assert_eq!(checked, 4 * (n - 1));
        }
    }

    /// Done when (Pixel Vista roadmap step 45), against the near terrain:
    /// level 1's skirt hangs below the near terrain's edge all the way
    /// round, at every cell corner of the edge, round the start of every
    /// shaped road. Looking out from inside, no gap shows between them.
    #[test]
    fn level_one_meets_the_near_terrain_with_no_gap() {
        use std::collections::BTreeMap;
        let gen = slice_ground();
        for line in &gen.roads.lines {
            let focus = line.start();
            let frame = frames(focus)[0];
            let heights = level_heights(&frame, &gen);
            let n = (LEVEL_QUADS + 1) as usize;
            let s = frame.spacing;
            let mut chunks = BTreeMap::new();
            let mut cell_height = |x: i32, y: i32| {
                let cell = WorldCell::new(x, y);
                let chunk = chunks
                    .entry(cell.chunk())
                    .or_insert_with(|| gen.chunk(cell.chunk()));
                let (cx, cy) = cell.in_chunk();
                f32::from(chunk.height(cx, cy)) * STEP_METRES as f32
            };
            let (min, max) = (frame.hole_min, frame.hole_max);
            let mut border = Vec::new();
            for x in min.0..=max.0 {
                border.push((x, min.1));
                border.push((x, max.1));
            }
            for y in min.1..=max.1 {
                border.push((min.0, y));
                border.push((max.0, y));
            }
            for (x, y) in border {
                // Level 1's edge here, along its grid line.
                let (fx, fy) = (
                    (x - frame.outer_min.0) as f32 / s as f32,
                    (y - frame.outer_min.1) as f32 / s as f32,
                );
                let (i0, j0) = (fx.floor() as usize, fy.floor() as usize);
                let h = |i: usize, j: usize| heights[j * n + i];
                let edge = if fx.fract() != 0.0 {
                    h(i0, j0) + (h(i0 + 1, j0) - h(i0, j0)) * fx.fract()
                } else if fy.fract() != 0.0 {
                    h(i0, j0) + (h(i0, j0 + 1) - h(i0, j0)) * fy.fract()
                } else {
                    h(i0, j0)
                };
                // The near terrain's corner here is at least the lowest of
                // the four cells round it.
                let lowest = [(x - 1, y - 1), (x, y - 1), (x - 1, y), (x, y)]
                    .into_iter()
                    .map(|(cx, cy)| cell_height(cx, cy))
                    .fold(f32::MAX, f32::min);
                assert!(
                    edge - frame.skirt() <= lowest,
                    "near {} to {}: the skirt at ({x}, {y}) stops at {} m, above the near ground at {lowest} m",
                    line.from,
                    line.to,
                    edge - frame.skirt()
                );
            }
        }
    }

    #[test]
    fn a_level_mesh_leaves_its_hole_open_and_hangs_a_skirt() {
        let gen = slice_ground();
        let palette = Palette::bundled();
        let colours = TerrainColours::new(&palette, &gen.maps.table);
        let frame = frames(gen.roads.lines[0].start())[1];
        let mesh = mesh_level(&frame, &gen, &palette, &colours);
        let hole_quads = ((frame.hole_max.0 - frame.hole_min.0) / frame.spacing).pow(2);
        let skirt_quads = 4 * (frame.hole_max.0 - frame.hole_min.0) / frame.spacing;
        assert_eq!(
            mesh.indices.len() as i32,
            6 * (LEVEL_QUADS * LEVEL_QUADS - hole_quads + skirt_quads)
        );
        assert!(mesh
            .colours
            .iter()
            .all(|&c| usize::from(c) < palette.swatches.len()));
    }
}
