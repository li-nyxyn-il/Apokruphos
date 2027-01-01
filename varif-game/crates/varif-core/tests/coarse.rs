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

/// Test maps at scale 1, a whole strategic-map cell (744 cells, about
/// 1.5 km) a pixel as on the real maps, `width` by `height` pixels from the
/// world's top left, with each pixel's metres and biome given.
fn maps_with(
    width: u32,
    height: u32,
    metres: impl Fn(u32, u32) -> i32,
    biome: impl Fn(u32, u32) -> Option<usize>,
) -> WorldMaps {
    let grid = MapGrid::new("test", Some(1), (0, 0), width, height).unwrap();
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

/// [`maps_with`] and no biome anywhere.
fn maps(width: u32, height: u32, metres: impl Fn(u32, u32) -> i32) -> WorldMaps {
    maps_with(width, height, metres, |_, _| None)
}

/// Cells a test-map pixel.
const PER: i32 = 744;

/// The cell at the centre of pixel `(x, y)` of the test maps. A pixel is
/// an even number of cells across, so this cell's centre is half a cell
/// past the pixel's each way, and the blend there is off by a few
/// sixteenths of a step on these slopes.
fn pixel_centre(x: i32, y: i32) -> WorldCell {
    WorldCell::new(x * PER + PER / 2, y * PER + PER / 2)
}

/// The middle of a strategic-map cell.
fn centre(map_cell: (i32, i32)) -> WorldCell {
    varif_core::map_cell_centre(MapCell::new(map_cell.0, map_cell.1))
}

const ATZHAIM: (i32, i32) = (1386, 1054);
const YHLGRYM: (i32, i32) = (1245, 1147);
const STHEPENHALL: (i32, i32) = (1117, 1303);

/// Sixteenths of a step in `metres`.
fn sub_steps(metres: i32) -> i32 {
    metres * SUB_STEPS / STEP_METRES as i32
}

/// At a pixel centre it is the painted height, and between pixel centres it
/// blends smoothly.
#[test]
fn it_is_the_painted_height_at_pixel_centres_and_blends_between() {
    // Low ground with a grade of at most 10%: no macro relief.
    let sloped = maps(3, 3, |x, y| 50 * (x + 3 * y) as i32);
    for y in 0..3 {
        for x in 0..3 {
            let painted = sloped.height.metres(x as u32, y as u32);
            let coarse = ground_height_coarse(7, &sloped, pixel_centre(x, y), 0);
            assert!(
                (coarse - sub_steps(painted)).abs() <= 3,
                "pixel ({x}, {y}): {coarse}"
            );
        }
    }

    let maps = maps(2, 1, |x, _| if x == 0 { 100 } else { 200 });
    let (from, to) = (pixel_centre(0, 0), pixel_centre(1, 0));
    let mut last = ground_height_coarse(7, &maps, from, 0);
    assert!((last - sub_steps(100)).abs() <= 1);
    for x in from.x + 1..=to.x {
        let here = ground_height_coarse(7, &maps, WorldCell::new(x, from.y), 0);
        assert!(here >= last, "it climbs toward the higher pixel");
        // 100 m over 744 cells: never a jump of more than a step a cell.
        assert!(here - last <= SUB_STEPS, "a smooth slope at x = {x}");
        last = here;
    }
    assert!((last - sub_steps(200)).abs() <= 1);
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

/// Low, gentle ground (by Sthepenhall, about 442 m on the 1 Jan 2027
/// sculpt) has no macro relief, so neither the seed nor the level changes it.
#[test]
fn low_gentle_ground_has_no_macro_relief() {
    let maps = placeholder_maps();
    let cell = centre(STHEPENHALL).offset(57, -91);
    let base = ground_height_coarse(0, &maps, cell, 0);
    for seed in [1, 7, u64::MAX] {
        for lod in [0, 1, 6, 11] {
            assert_eq!(ground_height_coarse(seed, &maps, cell, lod), base);
        }
    }
}

/// High ground (3,500 m, past the top of the height mask) under each seed:
/// the macro relief of up to about 260 m either way, with crests.
#[test]
fn high_ground_takes_the_macro_relief() {
    let maps = maps(3, 3, |_, _| 3500);
    let painted = sub_steps(3500);
    let mut moved = 0;
    let (mut lowest, mut highest) = (i32::MAX, i32::MIN);
    for y in (PER..2 * PER).step_by(37) {
        for x in (PER..2 * PER).step_by(41) {
            let h = ground_height_coarse(7, &maps, WorldCell::new(x, y), 0) - painted;
            assert!(h.abs() <= sub_steps(270), "({x}, {y}): {h}");
            moved += usize::from(h != 0);
            lowest = lowest.min(h);
            highest = highest.max(h);
        }
    }
    assert!(moved > 300, "the relief is everywhere: {moved}");
    // The near ground has the same ridges: only its local relief and its
    // rounding to a step set the two apart.
    for y in (PER..2 * PER).step_by(53) {
        for x in (PER..2 * PER).step_by(47) {
            let cell = WorldCell::new(x, y);
            let fine = i32::from(ground_height(7, cell, &maps)) * SUB_STEPS;
            let coarse = ground_height_coarse(7, &maps, cell, 0);
            assert!((fine - coarse).abs() <= 4 * SUB_STEPS + SUB_STEPS / 2);
        }
    }
    assert!(highest - lowest > sub_steps(100), "{lowest} to {highest}");
    let cell = pixel_centre(1, 1).offset(100, -50);
    assert_ne!(
        ground_height_coarse(7, &maps, cell, 0),
        ground_height_coarse(8, &maps, cell, 0),
        "the seed moves the ridges"
    );
}

/// A mountain biome takes the full relief even on low, flat ground; any
/// other biome does not.
#[test]
fn a_mountain_biome_takes_the_relief_wherever_it_is_painted() {
    let table = BiomeTable::from_text(TABLE).unwrap();
    let belt = table
        .biomes
        .iter()
        .position(|b| b.key == "shentz_ptormia_belt")
        .unwrap();
    assert!(table.biomes[belt].mountain);
    let meadow = table.biomes.iter().position(|b| !b.mountain).unwrap();
    let flat = |biome: usize| maps_with(3, 3, |_, _| 400, move |_, _| Some(biome));
    let (mountain, lowland) = (flat(belt), flat(meadow));
    let cells: Vec<_> = (0..20)
        .map(|i| pixel_centre(1, 1).offset(i * 31 - 300, i * 17 - 170))
        .collect();
    assert!(cells
        .iter()
        .all(|&c| ground_height_coarse(7, &lowland, c, 0) == sub_steps(400)));
    assert!(cells
        .iter()
        .any(|&c| ground_height_coarse(7, &mountain, c, 0) != sub_steps(400)));
}

/// The relief fades in across a pixel boundary, with no step at the edge:
/// low ground beside high ground climbs a cell at a time.
#[test]
fn the_relief_fades_in_without_a_seam() {
    // 1,000 m then 3,500 m: the mask is off on the left and full on the right.
    let maps = maps(2, 1, |x, _| if x == 0 { 1000 } else { 3500 });
    let y = PER / 2;
    let mut last = ground_height_coarse(3, &maps, WorldCell::new(PER / 2, y), 0);
    for x in PER / 2 + 1..PER + PER / 2 {
        let here = ground_height_coarse(3, &maps, WorldCell::new(x, y), 0);
        // The painted climb is about 3.4 steps a cell; the ridges add at
        // most about 2 more.
        assert!((here - last).abs() <= 6 * SUB_STEPS, "x = {x}");
        last = here;
    }
}

/// A far level leaves out the octaves finer than twice its sample spacing,
/// so it is smoother than the near ground, and from level 10 on (2 km of
/// sample pairs) none is left: the painted height alone.
#[test]
fn a_far_level_drops_the_fine_ridges() {
    let maps = maps(3, 3, |_, _| 3500);
    let painted = sub_steps(3500);
    let row = |lod: u32| -> Vec<i32> {
        (PER..2 * PER)
            .map(|x| ground_height_coarse(7, &maps, WorldCell::new(x, PER + 200), lod))
            .collect()
    };
    let roughness = |heights: &[i32]| -> i64 {
        heights
            .windows(3)
            .map(|w| i64::from((w[0] - 2 * w[1] + w[2]).abs()))
            .sum()
    };
    let near = row(0);
    let far = row(7);
    assert!(roughness(&far) < roughness(&near), "level 7 is smoother");
    assert!(row(10).iter().all(|&h| h == painted));
    assert!(row(11).iter().all(|&h| h == painted));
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

const PINNED: u64 = 17_833_360_346_059_727_495;

/// FNV-1a, as the chunk digests use it.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}
