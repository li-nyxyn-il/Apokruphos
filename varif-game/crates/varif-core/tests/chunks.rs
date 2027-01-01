//! The chunk generator (C2 step 29): each chunk's height and biome.

use varif_core::{
    generate_chunk, ground_height, ground_height_coarse, BiomeMap, BiomeTable, ChunkCoord,
    HeightMap, MapCell, MapGrid, WorldCell, WorldMaps, CHUNK_SIZE, CLIFF, RAMP, SUB_STEPS,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");

/// The committed whole-world sculpt and temporary biome map.
fn placeholder_maps() -> WorldMaps {
    WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        TABLE,
    )
    .unwrap()
}

/// Test maps at scale 24 (31 cells a pixel), `width` by `height` pixels
/// from the world's top left, with each pixel's metres and biome given.
fn maps(
    width: u32,
    height: u32,
    metres: impl Fn(u32, u32) -> i32,
    biome: impl Fn(u32, u32) -> Option<usize>,
) -> WorldMaps {
    maps_at(24, width, height, metres, biome)
}

/// [`maps`] at another scale: at scale 1 a pixel is a whole strategic-map
/// cell, 744 cells (about 1.5 km) across, as on the real maps.
fn maps_at(
    scale: u32,
    width: u32,
    height: u32,
    metres: impl Fn(u32, u32) -> i32,
    biome: impl Fn(u32, u32) -> Option<usize>,
) -> WorldMaps {
    let grid = MapGrid::new("test", Some(scale), (0, 0), width, height).unwrap();
    let mut grey = Vec::new();
    let mut biomes = Vec::new();
    for y in 0..height {
        for x in 0..width {
            grey.push(HeightMap::grey_for(0, 8000, metres(x, y)));
            biomes.push(biome(x, y));
        }
    }
    WorldMaps {
        height: HeightMap::new(grid, 0, 8000, grey),
        biome: BiomeMap::new(grid, &biomes),
        table: BiomeTable::from_text(TABLE).unwrap(),
        overlay: None,
        edits: varif_core::TerrainEdits::new(),
        water: Default::default(),
        streams: Default::default(),
        landforms: Default::default(),
    }
}

/// The chunk that holds the middle of a strategic-map cell.
fn chunk_at(map_cell: (i32, i32)) -> ChunkCoord {
    varif_core::map_cell_centre(MapCell::new(map_cell.0, map_cell.1)).chunk()
}

const ATZHAIM: (i32, i32) = (1386, 1054);
const YHLGRYM: (i32, i32) = (1245, 1147);
const STHEPENHALL: (i32, i32) = (1117, 1303);

#[test]
fn another_seed_gives_other_relief_on_the_same_painted_ground() {
    let maps = placeholder_maps();
    let a = generate_chunk(1, chunk_at(YHLGRYM), &maps);
    let b = generate_chunk(2, chunk_at(YHLGRYM), &maps);
    assert_ne!(a.to_bytes(), b.to_bytes());
    // Below 1,500 m the macro relief is off, so local relief is a few
    // steps at most and the painted height still rules. Sthepenhall and
    // Yhlgrym are both in that band on this sculpt; the check uses
    // Sthepenhall, which stays well below 1,500 m.
    let low_a = generate_chunk(1, chunk_at(STHEPENHALL), &maps);
    let low_b = generate_chunk(2, chunk_at(STHEPENHALL), &maps);
    for y in 0..32 {
        for x in 0..32 {
            assert!(low_a.height(x, y).abs_diff(low_b.height(x, y)) <= 8);
        }
    }
}

#[test]
fn heights_are_absolute_steps_above_sea_level() {
    let maps = placeholder_maps();
    // The sculpt's heights at the slice places, far past the 0 to 7 of a
    // town stamp. Macro relief is off below 1,500 m unless the slope is
    // steep, so Sthepenhall stays near the painted height. Atzhaim on the
    // 1 Jan 2027 sculpt stands above 1,500 m, so mountain macro relief
    // can move it by about 173 m.
    let atzhaim = generate_chunk(3, chunk_at(ATZHAIM), &maps);
    let sthepenhall = generate_chunk(3, chunk_at(STHEPENHALL), &maps);
    let painted = |place: (i32, i32)| {
        maps.metres_at(varif_core::map_cell_centre(MapCell::new(place.0, place.1)))
            .unwrap()
    };
    for (chunk, place, slack) in [(&atzhaim, ATZHAIM, 180), (&sthepenhall, STHEPENHALL, 40)] {
        let h = i32::from(chunk.height(16, 16));
        assert!(
            (h - painted(place)).abs() <= slack,
            "{h} against {}",
            painted(place)
        );
        assert!(h > 7, "{h} is still in a town stamp's 0 to 7");
    }
}

#[test]
fn neighbouring_chunks_agree_along_their_shared_edges() {
    let maps = placeholder_maps();
    let seed = 11;
    let centre = chunk_at(YHLGRYM);
    // Every cell's height is the world cell's own height, whichever chunk
    // builds it, and every edge cell's ramp and cliff flags see the cell
    // across the border.
    for dy in -1..=1 {
        for dx in -1..=1 {
            let coord = ChunkCoord::new(centre.x + dx, centre.y + dy);
            let chunk = generate_chunk(seed, coord, &maps);
            for y in 0..32u32 {
                for x in 0..32u32 {
                    let cell = coord.cell(x, y);
                    let here = ground_height(seed, cell, &maps);
                    assert_eq!(chunk.height(x, y), here);
                    let mut flags = 0;
                    for (nx, ny) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                        match here.abs_diff(ground_height(seed, cell.offset(nx, ny), &maps)) {
                            0 => {}
                            1 => flags |= RAMP,
                            _ => flags |= CLIFF,
                        }
                    }
                    assert_eq!(chunk.flags(x, y), flags, "cell {x}, {y} of {coord:?}");
                }
            }
        }
    }
}

#[test]
fn a_chunk_is_the_same_whatever_order_chunks_are_built_in() {
    let maps = placeholder_maps();
    let centre = chunk_at(ATZHAIM);
    let coords: Vec<ChunkCoord> = (-2..=2)
        .flat_map(|dy| (-2..=2).map(move |dx| ChunkCoord::new(centre.x + dx, centre.y + dy)))
        .collect();
    let forward: Vec<_> = coords
        .iter()
        .map(|c| generate_chunk(5, *c, &maps))
        .collect();
    let mut backward: Vec<_> = coords
        .iter()
        .rev()
        .map(|c| generate_chunk(5, *c, &maps))
        .collect();
    backward.reverse();
    assert_eq!(forward, backward);
}

#[test]
fn gentle_painted_ground_has_ramps_but_no_cliffs() {
    // Flat land, then a slope of 10 m a pixel (a third of a step a cell):
    // the relief noise alone never makes a cliff.
    let maps = maps(12, 4, |x, _| 300 + 10 * x as i32, |_, _| Some(0));
    let mut ramps = 0;
    for cy in 0..3 {
        for cx in 0..11 {
            let chunk = generate_chunk(9, ChunkCoord::new(cx, cy), &maps);
            for y in 0..32 {
                for x in 0..32 {
                    assert!(
                        !chunk.cliff(x, y),
                        "a cliff at {x}, {y} of chunk {cx}, {cy}"
                    );
                    ramps += u32::from(chunk.ramp(x, y));
                }
            }
        }
    }
    assert!(ramps > 0);
}

#[test]
fn steep_painted_ground_makes_cliffs_a_person_cannot_cross() {
    // 200 m between two next-door pixels, 31 cells apart: about 6 steps a cell.
    let maps = maps(4, 2, |x, _| if x < 2 { 100 } else { 300 }, |_, _| Some(0));
    // The pixel centres stand 15 and 46 cells in; the slope is between them.
    let chunk = generate_chunk(2, ChunkCoord::new(1, 0), &maps);
    let mut cliffs = 0;
    for y in 0..32 {
        for x in 0..31 {
            if chunk.cliff(x, y) && chunk.cliff(x + 1, y) {
                let joins = chunk.joins((x, y), (x + 1, y));
                assert_eq!(
                    joins,
                    chunk.height(x, y).abs_diff(chunk.height(x + 1, y)) <= 1
                );
                cliffs += u32::from(!joins);
            }
        }
    }
    assert!(cliffs > 0);
}

#[test]
fn the_painted_height_is_blended_between_pixel_centres() {
    // Two whole map cells, 100 m and 200 m: across the 744 cells between
    // their centres the height climbs from about 100 to about 200 steps. (A
    // grade of under 7%, low and gentle, so there is no macro relief.)
    let maps = maps_at(1, 2, 1, |x, _| 100 + 100 * x as i32, |_, _| Some(0));
    let per = 744;
    let centre = |i: i32| per * i + per / 2;
    let h = |x: i32| i32::from(ground_height(4, WorldCell::new(x, 15), &maps));
    assert!((h(centre(0)) - 100).abs() <= 4);
    assert!((h(centre(1)) - 200).abs() <= 4);
    let middle = (centre(0) + centre(1)) / 2;
    assert!((h(middle) - 150).abs() <= 6, "{}", h(middle));
    // Past the last centre, and off the maps, the height stays at the edge's.
    assert!((h(5 * per) - 200).abs() <= 4);
    assert!((h(-400) - 100).abs() <= 4);
}

#[test]
fn biomes_follow_the_map_away_from_borders_and_dither_along_them() {
    // Biome 0 west of the middle, biome 2 east of it, 10 pixels each.
    let maps = maps(20, 4, |_, _| 400, |x, _| Some(if x < 10 { 0 } else { 2 }));
    let per = 31;
    let border = 10 * per;
    let seed = 6;
    let biome = |x: i32, y: i32| varif_core::biome_of(seed, WorldCell::new(x, y), &maps);
    // Well away from the border (past the warp and the jitter), the map rules.
    for y in 0..4 * per {
        assert_eq!(biome(border - 40, y), Some(0));
        assert_eq!(biome(border + 40, y), Some(2));
    }
    // Along the border the line wanders: on the same column, some rows are
    // one biome and some the other.
    for column in [border - 8, border, border + 8] {
        let east = (0..4 * per)
            .filter(|&y| biome(column, y) == Some(2))
            .count();
        assert!(
            east > 0 && east < 4 * per as usize,
            "column {column}: {east}"
        );
    }
    // A chunk reads the same biome as the cell function.
    let chunk = generate_chunk(seed, WorldCell::new(border, 40).chunk(), &maps);
    let origin = chunk.coord.origin();
    for y in 0..CHUNK_SIZE as u32 {
        for x in 0..CHUNK_SIZE as u32 {
            let cell = origin.offset(x as i32, y as i32);
            assert_eq!(chunk.biome(x, y), varif_core::biome_of(seed, cell, &maps));
        }
    }
}

#[test]
fn off_the_maps_and_unpainted_land_have_no_biome() {
    let maps = maps(4, 4, |_, _| 400, |x, _| if x == 3 { None } else { Some(1) });
    let chunk = generate_chunk(1, ChunkCoord::new(-5, -5), &maps);
    assert_eq!(chunk.biome(10, 10), None);
    let unpainted = WorldCell::new(3 * 31 + 15, 40);
    assert_eq!(varif_core::biome_of(1, unpainted, &maps), None);
    assert_eq!(
        varif_core::biome_of(1, WorldCell::new(31 + 15, 40), &maps),
        Some(1)
    );
}

/// The sculpt peak is 12,192 m. Local relief is at most 4 m, and mountain
/// macro relief can raise a crest by about 173 m. The generated height
/// stays well inside `i16` and is not clamped. The mountain belt is a
/// mountain biome, so that macro relief is on at the peak.
#[test]
fn the_generated_peak_stays_near_forty_thousand_feet() {
    let maps = placeholder_maps();
    let peak = maps.height.grid.pixel_origin(6568, 2799).offset(
        maps.height.grid.cells_per_pixel() / 2,
        maps.height.grid.cells_per_pixel() / 2,
    );
    assert_eq!(maps.metres_at(peak), Some(12_192));
    assert_eq!(maps.biome_at(peak), Some("shentz_ptormia_belt"));
    let generated = i32::from(ground_height(192, peak, &maps));
    assert!(
        (12_192 - 90..=12_192 + 180).contains(&generated),
        "generated {generated} m at the peak"
    );
    assert!(generated < i32::from(i16::MAX));
    let coarse = ground_height_coarse(192, &maps, peak, 0) / SUB_STEPS;
    assert!(
        (12_192 - 90..=12_192 + 180).contains(&coarse),
        "coarse {coarse} m at the peak"
    );
    // The peak pixel and its neighbours: relief may raise a crest above
    // the painted 12,192 m, but nothing here may hit the i16 ceiling.
    let per = maps.height.grid.cells_per_pixel();
    let origin = maps.height.grid.pixel_origin(6567, 2798);
    let mut highest = i16::MIN;
    let mut lowest = i16::MAX;
    for y in 0..(per * 3) {
        for x in 0..(per * 3) {
            let h = ground_height(192, origin.offset(x, y), &maps);
            highest = highest.max(h);
            lowest = lowest.min(h);
        }
    }
    assert!(
        highest >= 12_192,
        "generated ground round the peak only reached {highest} m"
    );
    assert!(
        highest < i16::MAX - 1000,
        "generated peak {highest} m is near the i16 ceiling"
    );
    assert!(
        lowest > 12_192 - 200,
        "generated ground round the peak fell to {lowest} m"
    );
}

#[test]
fn chunk_bytes_hold_the_coordinates_and_every_cell() {
    let maps = placeholder_maps();
    let chunk = generate_chunk(1, chunk_at(YHLGRYM), &maps);
    let bytes = chunk.to_bytes();
    assert_eq!(bytes.len(), 8 + 32 * 32 * 4);
    assert_eq!(&bytes[0..4], &chunk.coord.x.to_le_bytes());
    assert_eq!(&bytes[8..10], &chunk.height(0, 0).to_le_bytes());
}
