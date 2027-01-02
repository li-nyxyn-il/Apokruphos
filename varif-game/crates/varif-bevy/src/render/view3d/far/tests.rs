use super::*;
use crate::render::palette::Palette;
use crate::render::view3d::ground::tests::slice_ground;
use crate::render::view3d::stream::VIEW_RADIUS;
use varif_core::{ground_height_coarse, BiomeMap, HeightMap, RoadTrack};

/// Every level's square, with the near terrain drawn in full.
fn frames(focus: WorldCell) -> Vec<LevelFrame> {
    super::frames(focus, VIEW_RADIUS, FAR_LEVELS)
}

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
/// well inside its outer square, however much near terrain is drawn.
#[test]
fn the_levels_nest_on_each_others_grids() {
    let gen = slice_ground();
    let views = foci(&gen)
        .into_iter()
        .flat_map(|focus| (1..=VIEW_RADIUS).map(move |radius| (focus, radius)));
    for (focus, radius) in views {
        let frames = super::frames(focus, radius, FAR_LEVELS);
        assert_eq!(frames.len(), FAR_LEVELS as usize);
        let mut inner = near_square(focus, radius);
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
/// the finer level lies on the coarser level's edge: no cracks. The
/// same holds on mountains (step 56), where every far level has macro
/// ridges and each drops the octave finer than its spacing.
#[test]
fn each_level_meets_the_next_with_no_crack() {
    let gen = slice_ground();
    let focus = RoadTrack::of(&gen.roads.lines[0]).cell_at(40);
    assert_no_cracks(&gen, focus, 3);

    let mut gen = gen;
    let grid = gen.maps.height.grid;
    let pixels = (grid.width * grid.height) as usize;
    gen.maps.height = HeightMap::new(
        grid,
        0,
        8000,
        vec![HeightMap::grey_for(0, 8000, 3500); pixels],
    );
    gen.maps.biome = BiomeMap::new(grid, &vec![None; pixels]);
    assert_no_cracks(&gen, focus, FAR_LEVELS as usize - 1);
}

/// The cache gives the heights the core does, whatever its budget:
/// with room for every tile, and with room for one at a time.
#[test]
fn cached_heights_are_the_cores_heights() {
    let gen = slice_ground();
    let focus = RoadTrack::of(&gen.roads.lines[0]).cell_at(40);
    let frame = frames(focus)[2];
    let roomy = Mutex::new(HeightCache::default());
    let tight = Mutex::new(HeightCache::new(1));
    let a = level_ground(&frame, &gen, &roomy);
    let b = level_ground(&frame, &gen, &tight);
    assert_eq!(a.flat, b.flat);
    assert_eq!(a.shown, b.shown);
    // Built again from a warm cache: the same.
    assert_eq!(level_ground(&frame, &gen, &roomy).shown, a.shown);
    let tight = tight.into_inner().unwrap();
    assert_eq!(tight.len(), 1, "a one-byte budget keeps only the last tile");
    let roomy = roomy.into_inner().unwrap();
    assert!(roomy.len() > 1 && roomy.bytes() <= HEIGHT_CACHE_BYTES);
    // Away from the geomorphed rings, a flat height is the core's own.
    let n = LEVEL_QUADS + 1;
    let metres = |sub: i32| sub as f32 / SUB_STEPS as f32 * STEP_METRES as f32;
    for (i, j) in [(2, 2), (40, 77), (128, 128), (254, 3), (200, 254)] {
        let (x, y) = frame.cell(i, j);
        let core = ground_height_coarse(gen.seed, &gen.maps, WorldCell::new(x, y), frame.level);
        let v = (j * n + i) as usize;
        assert_eq!(a.flat[v], metres(core));
        assert_eq!(
            a.shown[v],
            metres(core) - curvature_drop((x, y), frame.drop_origin)
        );
    }
}

/// The cache holds to its budget, dropping the least recently used.
#[test]
fn the_cache_drops_the_least_recently_used_tile() {
    let gen = slice_ground();
    let tile = (TILE_VERTICES * TILE_VERTICES) as usize * std::mem::size_of::<i32>();
    let cache = Mutex::new(HeightCache::new(2 * tile));
    let (a, b, c) = ((1, 0, 0), (1, 1, 0), (1, 2, 0));
    cached_tile(&cache, &gen, a);
    cached_tile(&cache, &gen, b);
    cached_tile(&cache, &gen, a);
    cached_tile(&cache, &gen, c);
    let mut cache = cache.into_inner().unwrap();
    assert_eq!(cache.bytes(), 2 * tile);
    assert!(cache.get(a).is_some() && cache.get(c).is_some());
    assert!(cache.get(b).is_none(), "b was the least recently used");
}

/// Done when (roadmap step 57), the spec's curvature: d²/2R sinks an
/// 8 km peak at about 320 km.
#[test]
fn the_curvature_drop_sinks_an_8_km_peak_at_320_km() {
    let km = |k: i32| k * 500; // cells
    assert_eq!(curvature_drop((7, -3), (7, -3)), 0.0);
    let drop = curvature_drop((km(320), 0), (0, 0));
    assert!((8000.0..8100.0).contains(&drop), "{drop} m at 320 km");
    assert_eq!(curvature_drop((0, km(320)), (0, 0)), drop);
    assert_eq!(curvature_drop((-km(320), 0), (0, 0)), drop);
    // Every level shares one drop origin, near the focus.
    for focus in [WorldCell::new(0, 0), WorldCell::new(1_000_003, -999)] {
        let frames = frames(focus);
        let origin = frames[0].drop_origin;
        assert!(frames.iter().all(|f| f.drop_origin == origin));
        assert!((origin.0 - focus.x).abs() <= DROP_SNAP / 2);
        assert!((origin.1 - focus.y).abs() <= DROP_SNAP / 2);
        assert!(curvature_drop((focus.x, focus.y), origin) < 0.02);
    }
    // The last level reaches past 1,000 km either way.
    let last = frames(WorldCell::new(0, 0))[FAR_LEVELS as usize - 1];
    assert_eq!(last.level, 12);
    assert!(last.outer_max.0 as f32 * CELL_METRES > 1_000_000.0);
}

/// A ridge shades the ground on its far side from a low sun, and not
/// from a high one or from the other side.
#[test]
fn a_ridge_casts_a_far_shadow() {
    let frame = frames(WorldCell::new(0, 0))[0];
    let n = LEVEL_QUADS + 1;
    // A wall 200 m high along column 150, on flat ground.
    let flat: Vec<f32> = (0..n * n)
        .map(|v| if v % n == 150 { 200.0 } else { 0.0 })
        .collect();
    let horizons = horizons(&frame, &flat);
    let quad = frame.spacing as f32 * CELL_METRES;
    // Eight quads west of the wall, looking east: 200 m over 8 quads.
    let west = horizons[(100 * n + 142) as usize];
    let rise = 200.0 / (8.0 * quad);
    assert!((west[0] - rise).abs() < 1e-3, "{} vs {rise}", west[0]);
    let low_east = Vec3::new(1.0, 0.5 * rise, 0.0).normalize();
    let high_east = Vec3::new(1.0, 2.0 * rise, 0.0).normalize();
    let low_west = Vec3::new(-1.0, 0.5 * rise, 0.0).normalize();
    let in_shadow = |horizon, sun| sun_clearance(horizon, sun) < 0.0;
    assert!(in_shadow(&west, low_east));
    assert!(!in_shadow(&west, high_east));
    assert!(!in_shadow(&west, low_west));
    assert!(!in_shadow(&west, Vec3::Y));
    assert!(in_shadow(&west, Vec3::new(0.0, -1.0, 0.0)));
    // Past the last sample (64 quads), the wall is out of reach.
    let far_west = horizons[(100 * n + 50) as usize];
    assert!(!in_shadow(&far_west, low_east));
    // East of the wall, the low east sun is clear.
    assert!(!in_shadow(&horizons[(100 * n + 160) as usize], low_east));
    // On flat ground the planet's curve drops the horizon below level.
    assert!(horizons[(100 * n + 20) as usize].iter().all(|&h| h <= 0.0));
}

/// The shadows reach the mesh: with the sun below the horizon every ground
/// vertex is in far shadow, with it overhead none is.
#[test]
fn far_shadows_are_baked_into_the_level_mesh() {
    let gen = slice_ground();
    let palette = Palette::bundled();
    let stands = Stands::new(&gen, &palette);
    let colours = TerrainColours::new(&palette, &gen.maps.table);
    let frame = frames(gen.roads.lines[0].start())[0];
    let cache = Mutex::new(HeightCache::default());
    let shadowed = |sun: Vec3| {
        let mesh = mesh_level(&frame, &gen, (&stands, [false; 2]), &colours, &cache, sun);
        let ground: Vec<f32> = mesh
            .far
            .iter()
            .zip(&mesh.surface_ids)
            .filter(|(_, &id)| id != SURFACE_ID_SKIRT)
            .map(|(far, _)| far.clearance)
            .collect();
        let dark = ground.iter().filter(|&&clearance| clearance < 0.0).count();
        (dark, ground.len())
    };
    let (dark, all) = shadowed(Vec3::new(0.3, -0.2, 0.1).normalize());
    assert_eq!(dark, all);
    assert_eq!(shadowed(Vec3::Y).0, 0);
}

/// The drawn levels' drop origin changes only all at once.
#[test]
fn a_new_drop_origin_swaps_in_all_levels_together() {
    use Swap::{Discard, Draw, Hold};
    let (old, new, older) = (Some((0, 0)), (256, 0), (512, 0));
    // Before anything is drawn, each level is drawn as it comes.
    assert_eq!(swaps(None, &[Some(new), None], new), [Draw, Hold]);
    // With the drawn origin, at once.
    assert_eq!(swaps(old, &[None, Some((0, 0))], new), [Hold, Draw]);
    // A new origin waits for every level, then all go in together.
    assert_eq!(swaps(old, &[Some(new), None, Some(new)], new), [Hold; 3]);
    assert_eq!(swaps(old, &[Some(new); 3], new), [Draw; 3]);
    // An origin left behind is thrown away.
    assert_eq!(swaps(old, &[Some(older), Some(new)], new), [Discard, Hold]);
    // Once drawn, a level for the new origin goes in at once.
    assert_eq!(swaps(Some(new), &[Some(new), None], new), [Draw, Hold]);
}

/// Roadmap step 57's budget, checked where it can be without a GPU:
/// every level drawn at once stays under the minimum spec's 2 M
/// triangles a frame (spec §7). The frame time is for the machine.
#[test]
fn the_far_terrain_fits_the_triangle_budget() {
    let mut total = 0;
    for frame in frames(WorldCell::new(0, 0)) {
        let span = (frame.hole_max.0 - frame.hole_min.0) / frame.spacing;
        let quads = LEVEL_QUADS * LEVEL_QUADS - span * span + 4 * span;
        total += 2 * quads;
    }
    println!("far terrain: {total} triangles over {FAR_LEVELS} levels");
    assert!(total <= 1_300_000, "{total} triangles");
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
    let stands = Stands::new(&gen, &palette);
    let colours = TerrainColours::new(&palette, &gen.maps.table);
    let frame = frames(gen.roads.lines[0].start())[1];
    let mesh = mesh_level(
        &frame,
        &gen,
        (&stands, [false; 2]),
        &colours,
        &Mutex::new(HeightCache::default()),
        PLACEHOLDER_SUN_DIR.normalize(),
    );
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

/// The levels under a fast view leave no hole, nest like the others and meet
/// without a crack, and the finest is coarser the faster the view goes.
#[test]
fn the_ground_under_a_fast_view_is_whole() {
    let gen = slice_ground();
    let centre = foci(&gen)[0];
    let over = over_frames(centre, 3, 6);
    assert_eq!(
        over.iter().map(|f| f.level).collect::<Vec<_>>(),
        [3, 4, 5, 6]
    );
    assert_eq!(over[0].hole_min, over[0].hole_max);
    for pair in over.windows(2) {
        assert_eq!(pair[1].hole_min, pair[0].outer_min);
        assert_eq!(pair[1].hole_max, pair[0].outer_max);
        assert_eq!(pair[1].drop_origin, pair[0].drop_origin);
    }
    let palette = Palette::bundled();
    let stands = Stands::new(&gen, &palette);
    let colours = TerrainColours::new(&palette, &gen.maps.table);
    let cache = Mutex::new(HeightCache::default());
    let mesh = mesh_level(
        &over[0],
        &gen,
        (&stands, [false; 2]),
        &colours,
        &cache,
        Vec3::Y,
    );
    let quads = (LEVEL_QUADS * LEVEL_QUADS) as usize;
    assert_eq!(mesh.positions.len(), quads * 4, "no hole and no skirt");

    assert_eq!(over_level(50.0, 1.0, 11), 3);
    assert_eq!(over_level(5_000.0, 1.0, 11), 6);
    assert!(over_level(1_500.0, 1.0, 11) > over_level(300.0, 1.0, 11));
    assert_eq!(over_level(5_000.0, 1.0, 4), 4, "no coarser than is drawn");
}

/// Mountains keep their height however far off they are: at every level the
/// tallest sample round the highest peak is within a hundredth of it, and no
/// sample stands over it.
#[test]
fn the_highest_peak_keeps_its_height_at_every_level() {
    let gen = slice_ground();
    let map = &gen.maps.height;
    let (mut top, mut at) = (0, (0, 0));
    for y in 0..map.grid.height {
        for x in 0..map.grid.width {
            if map.grey(x, y) > top {
                (top, at) = (map.grey(x, y), (x, y));
            }
        }
    }
    let metres = map.metres(at.0, at.1) as f32;
    let corner = map.grid.pixel_origin(at.0, at.1);
    let half = map.grid.cells_per_pixel() / 2;
    let peak = corner.offset(half, half);
    let cache = Mutex::new(HeightCache::default());
    for level in 1..=FAR_LEVELS {
        let s = 1 << level;
        let mut memo = BTreeMap::new();
        let round = (-2..=2).flat_map(|dy| (-2..=2).map(move |dx| (dx, dy)));
        let highest = round
            .map(|(dx, dy)| {
                let cell = ((snap(peak.x, s) + dx * s), (snap(peak.y, s) + dy * s));
                coarse_height(&cache, &mut memo, &gen, level, cell)
            })
            .max()
            .unwrap() as f32
            / SUB_STEPS as f32
            * STEP_METRES as f32;
        assert!(
            (highest / metres - 1.0).abs() < 0.01,
            "level {level}: {highest} m of {metres} m"
        );
    }
}

/// Lifting the peaks moves no shore and no water, lowers nothing, and leaves
/// the floor of a valley between mountains where it was.
#[test]
fn lifting_the_peaks_leaves_shores_and_valleys_alone() {
    let gen = slice_ground();
    let map = &gen.maps.height;
    let cache = Mutex::new(HeightCache::default());
    let level = 9;
    let s = 1 << level;
    let cells = map.grid.cells_per_pixel();
    let first = map.grid.pixel_origin(0, 0);
    let (wide, high) = (map.grid.width as i32, map.grid.height as i32);
    let mut memo = BTreeMap::new();
    let (mut lifted, mut wet) = (0, 0);
    for j in 0..60 {
        for i in 0..60 {
            let on = |v: i32, origin: i32| snap(origin + v * cells, s);
            let cell = (on(i * (wide / 60), first.x), on(j * (high / 60), first.y));
            let at = WorldCell::new(cell.0, cell.1);
            let plain = gen.stamps.height_coarse(at, &gen.maps, level);
            let drawn = coarse_height(&cache, &mut memo, &gen, level, cell);
            assert!(drawn >= plain);
            lifted += i32::from(drawn > plain);
            if plain <= 0 || gen.maps.wet(at, far_width(level)) {
                wet += 1;
                assert_eq!(drawn, plain, "{cell:?}");
            }
        }
    }
    assert!(lifted > 0 && wet > 0, "{lifted} lifted, {wet} wet");

    // Two ridges of 3,000 m with a floor of 1,000 m between them, in columns.
    let grid = map.grid;
    let grey = (0..grid.width * grid.height)
        .map(|v| match v % grid.width % 20 {
            8..=12 => HeightMap::grey_for(0, 8_000, 1_000),
            _ => HeightMap::grey_for(0, 8_000, 3_000),
        })
        .collect();
    let map = HeightMap::new(grid, 0, 8_000, grey);
    let peaks = Peaks::of(&map);
    let floor = map
        .grid
        .pixel_origin(1_010, 1_000)
        .offset(cells / 2, cells / 2);
    let here = 1_000 * SUB_STEPS / STEP_METRES as i32;
    assert_eq!(peaks.lift(&map, floor, 8 * cells, here), here);
}
