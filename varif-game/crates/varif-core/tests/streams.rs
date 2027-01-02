//! Streams, rivers and ponds worked out from the height map.

mod common;
use common::FIRST_LEG;
use std::collections::BTreeSet;
use std::path::Path;
use varif_core::{
    cell_walkable, generate_chunk, ground_height, is_ford, is_water, parse_world_file,
    read_world_dir, survey_base, survey_water, BiomeMap, BiomeTable, ChunkCoord, Found, HeightMap,
    MapGrid, WorldCell, WorldFile, WorldMaps, CHUNK_SIZE, WATER,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");
/// Green country, where rain is plentiful, and the desert.
const GREENWOOD: usize = 4;
const DESERT: usize = 8;
/// Cells to a pixel of the test maps, as on the real ones.
const PER: i32 = 186;

/// Maps at the real height map's scale, all of one biome.
fn maps(side: u32, biome: usize, metres: impl Fn(i32, i32) -> i32) -> WorldMaps {
    let grid = MapGrid::new("test", Some(4), (0, 0), side, side).unwrap();
    let grey = (0..side * side)
        .map(|n| HeightMap::grey_for(0, 8000, metres((n % side) as i32, (n / side) as i32)))
        .collect();
    WorldMaps {
        height: HeightMap::new(grid, 0, 8000, grey),
        biome: BiomeMap::new(grid, &vec![Some(biome); (side * side) as usize]),
        table: BiomeTable::from_text(TABLE).unwrap(),
        overlay: None,
        edits: varif_core::TerrainEdits::new(),
        water: Default::default(),
        streams: Default::default(),
        landforms: Default::default(),
    }
}

/// A world file with no roads, towns or water in the way.
fn empty() -> WorldFile {
    let mut file = parse_world_file(FIRST_LEG).unwrap();
    file.roads.clear();
    file.towns.clear();
    file.water = Default::default();
    file
}

fn surveyed(maps: &WorldMaps) -> (WorldMaps, Vec<u8>, Found) {
    let (bytes, found) = survey_water(&empty(), maps.clone(), "sha256:test", |_| false);
    let maps = maps.clone().with_streams(Some(&bytes)).unwrap();
    (maps, bytes, found)
}

/// A slope to the sea in the south, with a wide valley down the middle.
fn valley(x: i32, y: i32) -> i32 {
    match y {
        90.. => 0,
        _ => 40 + (90 - y) * 3 + (x - 48).abs() * 4,
    }
}

fn real() -> (WorldFile, WorldMaps) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/world");
    let file = parse_world_file(&read_world_dir(&dir).unwrap()).unwrap();
    let maps = WorldMaps::read(&dir.join("maps")).unwrap();
    let base = survey_base(&dir.join("maps")).unwrap();
    assert_eq!(
        maps.streams.base(),
        Some(base.as_str()),
        "survey them again"
    );
    let maps = maps.with_world(&file);
    (file, maps)
}

/// The rain of the valley gathers into a river down its middle, which runs
/// into the sea and never rises on its way.
#[test]
fn rain_gathers_into_a_river_that_reaches_the_sea() {
    let (maps, _, found) = surveyed(&maps(96, GREENWOOD, valley));
    assert!(found.streams > 300, "{found:?}");
    let rivers = maps.streams.rivers(12, &maps);
    let river = rivers.iter().max_by_key(|line| line.len()).unwrap();
    assert!(river.len() > 30, "{} pixels long", river.len());
    let (first, last) = (river[0], river[river.len() - 1]);
    assert!((last.y / PER) >= 89, "it ends at {last:?}");
    assert!((last.x / PER - 48).abs() < 12);
    assert!(first.y < last.y);

    // Along the river, the lowest water of each row of cells.
    let row = |y: i32| {
        (30 * PER..66 * PER)
            .map(|x| WorldCell::new(x, y))
            .filter(|&cell| maps.streams.wet(cell, 0, &maps))
            .map(|cell| ground_height(empty().start.seed, cell, &maps))
            .min()
    };
    let levels: Vec<i32> = (50..88)
        .filter_map(|y| row(y * PER))
        .map(i32::from)
        .collect();
    assert!(levels.len() > 30);
    assert!(
        levels.windows(2).all(|pair| pair[1] <= pair[0] + 1),
        "{levels:?}"
    );
}

/// The same maps give the same water, and dry country less of it.
#[test]
fn the_survey_is_the_same_every_time_and_the_desert_is_dry() {
    let green = maps(96, GREENWOOD, valley);
    let (_, bytes, found) = surveyed(&green);
    let (_, again, _) = surveyed(&green);
    assert!(bytes == again);
    let (_, _, dry) = surveyed(&maps(96, DESERT, valley));
    assert!(dry.streams * 4 < found.streams, "{dry:?} {found:?}");
}

/// A deep hollow that no stream can leave keeps its water in a lake.
#[test]
fn a_deep_hollow_holds_a_lake() {
    let bowl = |x: i32, y: i32| {
        let (dx, dy) = (x - 32, y - 32);
        300 + (((dx * dx + dy * dy) as u32).isqrt() as i32 * 8).min(160)
            - (((dx * dx + dy * dy) as u32).isqrt() as i32 - 22).max(0) * 30
    };
    let (maps, _, found) = surveyed(&maps(64, GREENWOOD, bowl));
    assert!(found.closed >= 1, "{found:?}");
    let seed = empty().start.seed;
    let wet: Vec<i16> = (0..64 * 64)
        .map(|n| WorldCell::new(30 * PER + n % 64 * 12, 30 * PER + n / 64 * 12))
        .filter(|&cell| maps.streams.wet(cell, 0, &maps))
        .map(|cell| ground_height(seed, cell, &maps))
        .collect();
    assert!(wet.len() > 20, "{} samples are wet", wet.len());
}

/// Streams that were made for another map, or are cut short, are refused.
#[test]
fn a_file_for_another_map_is_refused() {
    let small = maps(64, GREENWOOD, valley);
    let (_, bytes, _) = surveyed(&small);
    let big = maps(96, GREENWOOD, valley);
    assert!(big.with_streams(Some(&bytes)).is_err());
    let half = &bytes[..bytes.len() / 2];
    assert!(small.clone().with_streams(Some(half)).is_err());
    assert!(small.with_streams(Some(b"nothing")).is_err());
}

/// The chunks of a stretch of the real world with a stream in it are the same
/// whichever is made first, and as the ground is cell by cell.
#[test]
fn a_stream_runs_on_from_chunk_to_chunk_whatever_is_made_first() {
    let (file, maps) = real();
    let seed = file.start.seed;
    // A brook stretch north-east of Yhlgrym on the 1 Jan 2027 sculpt.
    let from = varif_core::map_cell_centre(varif_core::MapCell::new(1283, 1144)).chunk();
    let coords: Vec<ChunkCoord> = (0..24 * 24)
        .map(|n| ChunkCoord::new(from.x - 12 + n % 24, from.y - 12 + n / 24))
        .collect();
    let there: Vec<_> = coords
        .iter()
        .map(|&at| generate_chunk(seed, at, &maps))
        .collect();
    let (_, afresh) = real();
    let mut wet = BTreeSet::new();
    for (chunk, &at) in there.iter().zip(&coords).rev() {
        assert!(*chunk == generate_chunk(seed, at, &afresh), "{at:?}");
        let corner = at.origin();
        for y in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                let flags = chunk.flags(x as u32, y as u32);
                let cell = corner.offset(x, y);
                assert_eq!(flags & WATER != 0, is_water(cell, &afresh), "{cell:?}");
                if flags & WATER != 0 {
                    wet.insert((cell.x, cell.y));
                    // They are brooks here, and all are waded.
                    assert!(is_ford(flags) && cell_walkable(flags), "{cell:?}");
                }
            }
        }
    }
    assert!(wet.len() > 1000, "{} cells are wet", wet.len());
    // Every wet cell joins on to another, corners too, over chunks' edges.
    let alone = wet.iter().filter(|&&(x, y)| {
        !(-1..=1).any(|dy| (-1..=1).any(|dx| (dx, dy) != (0, 0) && wet.contains(&(x + dx, y + dy))))
    });
    assert_eq!(alone.count(), 0);
}

/// No stream runs through a town.
#[test]
fn streams_keep_out_of_towns() {
    let (file, maps) = real();
    for grid in &file.towns {
        let origin = grid.origin_cell();
        for y in (0..grid.depth() as i32).step_by(4) {
            for x in (0..grid.width() as i32).step_by(4) {
                assert!(!maps.streams.wet(origin.offset(x, y), 0, &maps));
            }
        }
    }
}
