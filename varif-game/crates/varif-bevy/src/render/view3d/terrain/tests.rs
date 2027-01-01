use super::*;
use crate::render::view3d::ground::tests::slice_ground;
use bevy::math::Vec3;
use varif_core::{RoadTrack, WorldGen};

/// The triangles of the 2 × 2 chunks whose top-left one is `corner`,
/// each meshed on its own, in metres from `corner`'s top-left, and how
/// many of them are faces closing a step.
fn block(gen: &WorldGen, corner: ChunkCoord) -> (Vec<[[f32; 3]; 3]>, usize) {
    let palette = Palette::bundled();
    let colours = TerrainColours::new(&palette, &gen.maps.table);
    let mut chunks = std::collections::BTreeMap::new();
    let mut triangles = Vec::new();
    let mut ledges = 0;
    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let coord = ChunkCoord::new(corner.x + dx, corner.y + dy);
        let n = Neighbourhood::gather(coord, |c| {
            Some(
                chunks
                    .entry(c)
                    .or_insert_with(|| Arc::new(gen.chunk(c)))
                    .clone(),
            )
        })
        .unwrap();
        let mesh = mesh_chunk(&n, &colours, &RoadBand::near(&gen.roads, coord));
        // Faces are the triangles with a level normal.
        ledges += mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| mesh.normals[t[0] as usize][1] == 0.0)
            .count();
        let offset = [dx as f32 * CHUNK_METRES, 0.0, dy as f32 * CHUNK_METRES];
        triangles.extend(
            mesh.triangles()
                .map(|t| t.map(|p| [p[0] + offset[0], p[1], p[2] + offset[2]])),
        );
    }
    (triangles, ledges)
}

/// How many times the segment from `a` to `b` passes through the
/// triangles (Möller–Trumbore, flat triangles left out).
fn crossings(triangles: &[[[f32; 3]; 3]], a: [f32; 3], b: [f32; 3]) -> usize {
    let dir = sub(b, a);
    let dot = |u: [f32; 3], v: [f32; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
    triangles
        .iter()
        .filter(|[p0, p1, p2]| {
            let (e1, e2) = (sub(*p1, *p0), sub(*p2, *p0));
            let h = cross(dir, e2);
            let det = dot(e1, h);
            if det.abs() < 1e-9 {
                return false;
            }
            let s = sub(a, *p0);
            let u = dot(s, h) / det;
            if !(0.0..=1.0).contains(&u) {
                return false;
            }
            let q = cross(s, e1);
            let v = dot(dir, q) / det;
            if v < 0.0 || u + v > 1.0 {
                return false;
            }
            let t = dot(e2, q) / det;
            (0.0..=1.0).contains(&t)
        })
        .count()
}

/// Done when (Pixel Vista roadmap step 44), for the mesh half: no
/// holes at chunk edges. Blocks of 2 × 2 chunks along every shaped road
/// of the slice, each chunk meshed on its own, are watertight: a line
/// of sight from above the ground to below it, slanted as a camera's
/// is, crosses the surface an odd number of times. Through a hole it
/// would cross it an even number. The lines cluster on the chunk
/// borders, and the blocks hold faces closing steps (at least round
/// the towns the roads start from), so those are tested too.
#[test]
fn chunks_meshed_apart_meet_with_no_holes() {
    let gen = slice_ground();
    let mut ledges = 0;
    let mut seed: u64 = 0x5EED;
    let mut draw = move |below: f32| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 40) as f32 / (1u64 << 24) as f32 * below
    };
    for line in &gen.roads.lines {
        let track = RoadTrack::of(line);
        for share in [0, 1, 4, 7] {
            let cell = track.cell_at(track.length() * share / 9);
            // The 2 × 2 block whose middle corner is nearest the cell.
            let corner = cell.offset(-CHUNK_SIZE / 2, -CHUNK_SIZE / 2).chunk();
            let (triangles, block_ledges) = block(&gen, corner);
            ledges += block_ledges;
            let (low, high) = triangles
                .iter()
                .flatten()
                .fold((f32::MAX, f32::MIN), |(low, high), p| {
                    (low.min(p[1]), high.max(p[1]))
                });
            for i in 0..200 {
                // Half the lines near the border between the columns
                // of chunks, half near the border between the rows.
                let across = CHUNK_METRES + draw(12.0) - 6.0;
                let along = 8.0 + draw(2.0 * CHUNK_METRES - 16.0);
                let (x, z) = if i % 2 == 0 {
                    (across, along)
                } else {
                    (along, across)
                };
                let (dx, dz) = (draw(10.0) - 5.0, draw(10.0) - 5.0);
                let a = [x, high + 20.0, z];
                let b = [x + dx, low - 20.0, z + dz];
                let count = crossings(&triangles, a, b);
                assert!(
                    count % 2 == 1,
                    "a line of sight at ({x}, {z}) near chunk ({}, {}) crosses the ground {count} times",
                    corner.x,
                    corner.y
                );
            }
        }
    }
    assert!(ledges > 0, "the blocks hold faces closing steps");
}

#[test]
fn flat_tops_are_flat_and_smooth_ground_is_shared() {
    let gen = slice_ground();
    let line = &gen.roads.lines[0];
    let coord = line.start().chunk();
    let n = Neighbourhood::gather(coord, |c| Some(Arc::new(gen.chunk(c)))).unwrap();
    let mut roads = 0;
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (height, flags) = n.cell(x, y);
            let here = corners(&n, x, y);
            if flat(flags) {
                roads += 1;
                assert_eq!(here, [f32::from(height); 4]);
            }
            // Next-door ground that joins smoothly on both sides of an
            // edge shares its corners there.
            let east = n.cell(x + 1, y);
            if !flat(flags) && !flat(east.1) && height == east.0 {
                let there = corners(&n, x + 1, y);
                let (top, bottom) = (n.cell(x, y - 1), n.cell(x + 1, y - 1));
                if [top, bottom].iter().all(|c| !flat(c.1) && c.0 == height) {
                    assert_eq!(here[1], there[0], "({x}, {y})");
                }
            }
        }
    }
    assert!(roads > 0, "the chunk at the road's start has road cells");
}

/// Two chunks meshed apart light the gentle ground on their border alike,
/// so that no seam shows; flat cells keep one normal.
#[test]
fn gentle_ground_is_lit_smoothly_over_a_chunks_border() {
    let palette = Palette::bundled();
    let gen = slice_ground();
    let west = gen.roads.lines[0].start().chunk();
    let east = ChunkCoord {
        x: west.x + 1,
        ..west
    };
    let [(a, near), (b, far)] = [west, east].map(|coord| {
        let n = Neighbourhood::gather(coord, |c| Some(Arc::new(gen.chunk(c)))).unwrap();
        // Without the road, so that a cell is always two triangles.
        let mesh = mesh_chunk(
            &n,
            &TerrainColours::new(&palette, &gen.maps.table),
            &RoadBand::default(),
        );
        (n, mesh)
    });
    // A cell's six vertices are its corners nw, sw, se, nw, se, ne.
    let normal = |mesh: &TerrainMesh, x: i32, y: i32, corner: usize| {
        Vec3::from(mesh.normals[(y * SIDE + x) as usize * 6 + corner])
    };
    let (mut met, mut curved) = (0, 0);
    for y in 0..SIDE {
        let (here, there) = (a.cell(SIDE - 1, y), a.cell(SIDE, y));
        assert_eq!(there, b.cell(0, y));
        if smooth(here, there) && !flat(here.1) && !flat(there.1) {
            met += 1;
            for (e, w) in [(5, 0), (2, 1)] {
                let gap = normal(&near, SIDE - 1, y, e).distance(normal(&far, 0, y, w));
                assert!(gap < 1e-4, "row {y}");
            }
        }
        for x in 0..SIDE {
            let corners = [0, 1, 2, 5].map(|corner| normal(&near, x, y, corner));
            assert!(corners.iter().all(|n| (n.length() - 1.0).abs() < 1e-3));
            let is_one = corners.iter().all(|n| *n == corners[0]);
            assert!(is_one || !flat(a.cell(x, y).1), "({x}, {y})");
            curved += i32::from(!is_one);
        }
    }
    assert!(
        met > 0 && curved > 0,
        "{met} rows meet, {curved} cells curve"
    );
}

/// Cut into tiles, a mesh has the same triangles, each in one tile.
#[test]
fn tiles_hold_every_triangle_once() {
    let palette = Palette::bundled();
    let gen = slice_ground();
    let coord = gen.roads.lines[0].start().chunk();
    let n = Neighbourhood::gather(coord, |c| Some(Arc::new(gen.chunk(c)))).unwrap();
    let mesh = mesh_chunk(
        &n,
        &TerrainColours::new(&palette, &gen.maps.table),
        &RoadBand::near(&gen.roads, coord),
    );
    let tiles = mesh.tiles(16.0);
    assert!(tiles.len() >= 16, "{} tiles", tiles.len());
    let sorted = |mut all: Vec<[[u32; 3]; 3]>| {
        all.sort_unstable();
        all
    };
    let bits = |mesh: &TerrainMesh| -> Vec<[[u32; 3]; 3]> {
        mesh.triangles()
            .map(|t| t.map(|p| p.map(f32::to_bits)))
            .collect()
    };
    assert_eq!(
        sorted(tiles.iter().flat_map(bits).collect()),
        sorted(bits(&mesh))
    );
    for tile in &tiles {
        for axis in [0, 2] {
            let along = || tile.positions.iter().map(|p| p[axis]);
            let wide = along().fold(f32::MIN, f32::max) - along().fold(f32::MAX, f32::min);
            assert!(wide <= 16.0 + 2.0 * CELL_METRES, "{wide} m across");
        }
    }
}

/// Walking across gentle ground, the height stood on meets at each
/// edge it crosses and lands on the corners.
#[test]
fn the_height_stood_on_is_smooth_across_gentle_ground() {
    let gen = slice_ground();
    let coord = gen.roads.lines[0].start().chunk();
    let n = Neighbourhood::gather(coord, |c| Some(Arc::new(gen.chunk(c)))).unwrap();
    let mut edges = 0;
    for y in 0..SIDE {
        for x in 0..SIDE {
            let here = corners(&n, x, y);
            assert!((surface_height(&n, x, y, 0.0, 0.0) - here[0]).abs() < 1e-4);
            assert!((surface_height(&n, x, y, 1.0, 1.0) - here[2]).abs() < 1e-4);
            if here[1] == corners(&n, x + 1, y)[0] && here[2] == corners(&n, x + 1, y)[3] {
                edges += 1;
                let (a, b) = (
                    surface_height(&n, x, y, 1.0, 0.3),
                    surface_height(&n, x + 1, y, 0.0, 0.3),
                );
                assert!((a - b).abs() < 1e-4, "({x}, {y}): {a} and {b}");
            }
        }
    }
    assert!(edges > 0, "the chunk holds shared edges");
}

/// A biome is drawn in its colour on the map, or in the ground colour
/// `biome_grounds` gives it, and both are in the palette.
#[test]
fn every_biome_is_drawn_in_its_own_palette_colour() {
    let gen = slice_ground();
    let grounds = bundled_terrain_textures().biome_grounds;
    let palette = Palette::bundled();
    let colours = TerrainColours::new(&palette, &gen.maps.table);
    for (biome, &index) in gen.maps.table.biomes.iter().zip(&colours.biomes) {
        assert_eq!(
            palette.swatches[usize::from(index)].rgb,
            hex_rgb(grounds.get(&biome.key).unwrap_or(&biome.colour))
        );
    }
    for (overlay, &index) in gen.maps.table.overlays.iter().zip(&colours.overlays) {
        assert_eq!(
            palette.swatches[usize::from(index)].rgb,
            hex_rgb(&overlay.colour)
        );
    }
}

#[test]
fn an_overlay_colours_the_ground_in_place_of_its_biome() {
    let table = slice_ground().maps.table;
    let colours = TerrainColours::new(&Palette::bundled(), &table);
    let farmland = table.find_overlay("farmland");
    let maphlia = table.find("maphlia_piedmont");
    let farmed = colours.overlays[farmland.unwrap()];
    assert_eq!(colours.ground(maphlia, farmland), farmed);
    assert_eq!(colours.ground(None, farmland), farmed);
    assert_eq!(
        colours.ground(maphlia, None),
        colours.biomes[maphlia.unwrap()]
    );
    assert_eq!(colours.ground(None, None), colours.unpainted);
}
