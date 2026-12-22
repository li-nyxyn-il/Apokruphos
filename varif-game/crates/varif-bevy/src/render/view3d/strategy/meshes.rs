//! The strategy view's meshes: terrain, road ribbons and tokens, in palette.

use super::*;

/// Builds the whole-continent coarse strategy terrain mesh from `gen`,
/// flat (no planet-curvature drop) and centred on [`MAP_CENTRE`].
pub fn mesh_strategy_terrain(gen: &WorldGen, colours: &TerrainColours) -> TerrainMesh {
    let step = STRATEGY_TERRAIN_STEP;
    let cols = MAP_WIDTH.div_ceil(step) as usize;
    let rows = MAP_HEIGHT.div_ceil(step) as usize;
    let nx = cols + 1;
    let ny = rows + 1;

    let mut xs = Vec::with_capacity(nx);
    for i in 0..nx {
        xs.push(((i as u32) * step).min(MAP_WIDTH));
    }
    let mut ys = Vec::with_capacity(ny);
    for j in 0..ny {
        ys.push(((j as u32) * step).min(MAP_HEIGHT));
    }

    let metres = |sub: i32| (sub as f32 / SUB_STEPS as f32 * STEP_METRES as f32).max(0.0);
    let mut heights = Vec::with_capacity(nx * ny);
    for &my in &ys {
        for &mx in &xs {
            let cell = WorldCell::new(
                mx as i32 * CELLS_PER_MAP_CELL,
                my as i32 * CELLS_PER_MAP_CELL,
            );
            let sub = ground_height_coarse(gen.seed, &gen.maps, cell, STRATEGY_HEIGHT_LEVEL);
            heights.push(metres(sub));
        }
    }

    let pos = |i: usize, j: usize| -> [f32; 3] {
        [
            (xs[i] as f32 - MAP_CENTRE.x) * MAP_CELL_METRES,
            heights[j * nx + i],
            (ys[j] as f32 - MAP_CENTRE.y) * MAP_CELL_METRES,
        ]
    };

    let mut mesh = TerrainMesh::default();
    let quad_count = cols * rows;
    mesh.positions.reserve(quad_count * 4);
    mesh.normals.reserve(quad_count * 4);
    mesh.colours.reserve(quad_count * 4);
    mesh.surface_ids.reserve(quad_count * 4);
    mesh.flags.reserve(quad_count * 4);
    mesh.indices.reserve(quad_count * 6);

    for j in 0..rows {
        for i in 0..cols {
            let c = [pos(i, j), pos(i + 1, j), pos(i + 1, j + 1), pos(i, j + 1)];
            let normal = exaggerated_quad_normal(&c, STRATEGY_RELIEF_NORMAL_SCALE);
            let mid_x = (xs[i] + xs[i + 1]) as i32 / 2;
            let mid_y = (ys[j] + ys[j + 1]) as i32 / 2;
            let mid_cell = WorldCell::new(mid_x * CELLS_PER_MAP_CELL, mid_y * CELLS_PER_MAP_CELL);
            let (colour, surface_id) = if ground_height_coarse(
                gen.seed,
                &gen.maps,
                mid_cell,
                STRATEGY_HEIGHT_LEVEL,
            ) <= 0
            {
                (colours.water, SURFACE_ID_WATER)
            } else {
                let colour = biome_of(gen.seed, mid_cell, &gen.maps)
                    .and_then(|biome| colours.biomes.get(biome).copied())
                    .unwrap_or(colours.unpainted);
                (colour, SURFACE_ID_GROUND)
            };
            let base = mesh.positions.len() as u32;
            for corner in c {
                mesh.positions.push(corner);
                mesh.normals.push(normal);
                mesh.colours.push(colour);
                mesh.surface_ids.push(surface_id);
                mesh.flags.push(0);
            }
            mesh.indices
                .extend([base, base + 3, base + 2, base, base + 2, base + 1]);
        }
    }
    mesh
}

pub(super) fn exaggerated_quad_normal(c: &[[f32; 3]; 4], relief_scale: f32) -> [f32; 3] {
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
    let v = [
        (a[0] + b[0]) * relief_scale,
        a[1] + b[1],
        (a[2] + b[2]) * relief_scale,
    ];
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len <= f32::EPSILON {
        [0.0, 1.0, 0.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

/// Builds one merged 3D horizontal ribbon mesh for every road polyline,
/// centred on [`MAP_CENTRE`], at `width_metres` width.
pub fn build_road_ribbon_mesh(
    polylines: &[(bool, Vec<Vec2>)],
    width_metres: f32,
    shaped_colour: u8,
    fallback_colour: u8,
) -> TerrainMesh {
    let half = width_metres * 0.5;
    let mut mesh = TerrainMesh::default();
    let to_xz = |p: Vec2| (p - MAP_CENTRE) * MAP_CELL_METRES;

    let mut push_quad = |corners: [[f32; 3]; 4], colour: u8| {
        let base = mesh.positions.len() as u32;
        for corner in corners {
            mesh.positions.push(corner);
            mesh.normals.push([0.0, 1.0, 0.0]);
            mesh.colours.push(colour);
            mesh.surface_ids.push(SURFACE_ID_ROAD);
            mesh.flags.push(0);
        }
        mesh.indices
            .extend([base, base + 3, base + 2, base, base + 2, base + 1]);
    };

    for (shaped, points) in polylines {
        let colour = if *shaped {
            shaped_colour
        } else {
            fallback_colour
        };
        for pair in points.windows(2) {
            let a = to_xz(pair[0]);
            let b = to_xz(pair[1]);
            let d = b - a;
            let len = d.length();
            if len <= f32::EPSILON {
                continue;
            }
            // Perpendicular in XZ so winding faces +Y.
            let n = Vec2::new(-d.y, d.x) / len * half;
            let c0 = a - n;
            let c1 = b - n;
            let c2 = b + n;
            let c3 = a + n;
            push_quad(
                [
                    [c0.x, 0.0, c0.y],
                    [c1.x, 0.0, c1.y],
                    [c2.x, 0.0, c2.y],
                    [c3.x, 0.0, c3.y],
                ],
                colour,
            );
        }
        // Small joint caps so curved `road_raster` polylines leave no wedge gaps.
        for &pt in points.iter().skip(1).take(points.len().saturating_sub(2)) {
            let c = to_xz(pt);
            push_quad(
                [
                    [c.x - half, 0.0, c.y - half],
                    [c.x + half, 0.0, c.y - half],
                    [c.x + half, 0.0, c.y + half],
                    [c.x - half, 0.0, c.y + half],
                ],
                colour,
            );
        }
    }
    mesh
}

/// Builds a small faceted 4-sided diamond pyramid mesh for a place or party
/// token, in `SurfaceMaterial` packed vertex format.
pub fn build_token_mesh(palette: &Palette, colour: u8, radius: f32, height: f32) -> Mesh {
    let apex = [0.0, height, 0.0];
    let ring = [
        [0.0, 0.0, -radius], // N
        [radius, 0.0, 0.0],  // E
        [0.0, 0.0, radius],  // S
        [-radius, 0.0, 0.0], // W
    ];
    let packed = pack_surface_vertex(palette, colour, SURFACE_ID_GROUND, 0);
    let mut positions = Vec::with_capacity(12);
    let mut normals = Vec::with_capacity(12);
    let mut colours = Vec::with_capacity(12);
    let mut indices = Vec::with_capacity(12);
    for side in 0..4 {
        let a = ring[side];
        let b = ring[(side + 1) % 4];
        let va = Vec3::from_array(a);
        let vb = Vec3::from_array(b);
        let vt = Vec3::from_array(apex);
        // Outward-facing normal (CCW seen from above).
        let n = (vb - vt).cross(va - vt).normalize_or(Vec3::Y).to_array();
        let base = positions.len() as u32;
        positions.extend([apex, b, a]);
        normals.extend([n, n, n]);
        colours.extend([packed, packed, packed]);
        indices.extend([base, base + 1, base + 2]);
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colours)
    .with_inserted_indices(Indices::U32(indices))
}
