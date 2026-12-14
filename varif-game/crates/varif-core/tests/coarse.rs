//! The far terrain's coarse height (Pixel Vista roadmap step 45): the
//! painted height without the local relief, for ground drawn far off.

use varif_core::{
    ground_height, ground_height_coarse, BiomeMap, BiomeTable, HeightMap, MapCell, MapGrid,
    WorldCell, WorldMaps, STEP_METRES, SUB_STEPS,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");

/// The committed placeholder maps of the slice route (step 27).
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
/// from the world's top left, with each pixel's metres given.
fn maps(width: u32, height: u32, metres: impl Fn(u32, u32) -> i32) -> WorldMaps {
    let grid = MapGrid::new("test", Some(24), (0, 0), width, height).unwrap();
    let mut grey = Vec::new();
    let mut biomes = Vec::new();
    for y in 0..height {
        for x in 0..width {
            grey.push(HeightMap::grey_for(0, 8000, metres(x, y)));
            biomes.push(None);
        }
    }
    WorldMaps {
        height: HeightMap::new(grid, 0, 8000, grey),
        biome: BiomeMap::new(grid, &biomes),
        table: BiomeTable::from_text(TABLE).unwrap(),
    }
}

/// The cell at the centre of pixel `(x, y)` of the test maps.
fn pixel_centre(x: i32, y: i32) -> WorldCell {
    WorldCell::new(x * 31 + 15, y * 31 + 15)
}

/// The middle of a strategic-map cell.
fn centre(map_cell: (i32, i32)) -> WorldCell {
    varif_core::map_cell_centre(MapCell::new(map_cell.0, map_cell.1))
}

const ATZHAIM: (i32, i32) = (1386, 1054);
const YHLGRYM: (i32, i32) = (1226, 1161);
const STHEPENHALL: (i32, i32) = (1117, 1303);

/// Sixteenths of a step in `metres`.
fn sub_steps(metres: i32) -> i32 {
    metres * SUB_STEPS / STEP_METRES as i32
}

#[test]
fn at_a_pixel_centre_it_is_the_painted_height() {
    let maps = maps(3, 3, |x, y| 100 * (x + 3 * y) as i32);
    for y in 0..3 {
        for x in 0..3 {
            let painted = maps.height.metres(x as u32, y as u32);
            assert_eq!(
                ground_height_coarse(7, &maps, pixel_centre(x, y), 0),
                sub_steps(painted),
                "pixel ({x}, {y})"
            );
        }
    }
}

#[test]
fn between_pixel_centres_it_blends_smoothly() {
    let maps = maps(2, 1, |x, _| if x == 0 { 100 } else { 200 });
    let (from, to) = (pixel_centre(0, 0), pixel_centre(1, 0));
    let mut last = ground_height_coarse(7, &maps, from, 0);
    assert_eq!(last, sub_steps(100));
    for x in from.x + 1..=to.x {
        let here = ground_height_coarse(7, &maps, WorldCell::new(x, from.y), 0);
        assert!(here >= last, "it climbs toward the higher pixel");
        // 100 m over 31 cells: never a jump of more than a step a cell.
        assert!(here - last <= SUB_STEPS * 4, "a smooth slope at x = {x}");
        last = here;
    }
    assert_eq!(last, sub_steps(200));
}

/// The generated ground is the coarse height plus its local relief of up
/// to 4 steps, rounded to a step, so the two are never further apart than
/// that.
#[test]
fn it_is_the_generated_ground_without_its_relief() {
    let maps = placeholder_maps();
    let mut differ = 0;
    for place in [ATZHAIM, YHLGRYM, STHEPENHALL] {
        let middle = centre(place);
        for dy in (-200..=200).step_by(23) {
            for dx in (-200..=200).step_by(19) {
                let cell = middle.offset(dx, dy);
                let fine = i32::from(ground_height(7, cell, &maps)) * SUB_STEPS;
                let coarse = ground_height_coarse(7, &maps, cell, 0);
                assert!(
                    (fine - coarse).abs() <= 4 * SUB_STEPS + SUB_STEPS / 2,
                    "({}, {}): {fine} and {coarse}",
                    cell.x,
                    cell.y
                );
                differ += usize::from(fine != coarse);
            }
        }
    }
    assert!(differ > 0, "the relief is left out");
}

/// Until the macro relief (step 56), the seed and the level change
/// nothing.
#[test]
fn the_seed_and_the_level_do_not_change_it_yet() {
    let maps = placeholder_maps();
    let cell = centre(YHLGRYM).offset(57, -91);
    let base = ground_height_coarse(0, &maps, cell, 0);
    for seed in [1, 7, u64::MAX] {
        for lod in [0, 1, 6, 11] {
            assert_eq!(ground_height_coarse(seed, &maps, cell, lod), base);
        }
    }
}

/// Pinned, so the desktop and `wasm32` are seen to agree (the wasm32
/// determinism job runs this file too): the coarse heights of a 64 × 64
/// grid of samples 8 cells apart round each slice place, as bytes.
#[test]
fn the_coarse_heights_are_pinned() {
    let maps = placeholder_maps();
    let mut bytes = Vec::new();
    for place in [ATZHAIM, YHLGRYM, STHEPENHALL] {
        let middle = centre(place);
        for y in 0..64 {
            for x in 0..64 {
                let cell = middle.offset((x - 32) * 8, (y - 32) * 8);
                bytes.extend_from_slice(&ground_height_coarse(7, &maps, cell, 3).to_le_bytes());
            }
        }
    }
    assert_eq!(fnv1a(&bytes), PINNED);
}

const PINNED: u64 = 9_670_836_415_036_346_877;

/// FNV-1a, as the chunk digests use it.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}
