//! Terrain edits (Pixel Vista roadmap step 67, spec §10.4): hand-made
//! height and biome corrections, read from `data/world/edits/heights` and
//! added to the generated ground.

use varif_core::{
    biome_of, edits_file_stem, generate_chunk, ground_height, ground_height_coarse, height_base,
    is_water, BiomeMap, BiomeTable, ChunkCoord, ChunkEdits, HeightMap, MapGrid, TerrainEdits,
    WorldCell, WorldMaps, CHUNK_SIZE, CLIFF, RAMP, SUB_STEPS,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");

/// Test maps at scale 24 (31 cells a pixel), from the world's top left,
/// with each pixel's metres given and every pixel the table's first biome.
fn maps(width: u32, height: u32, metres: impl Fn(u32, u32) -> i32) -> WorldMaps {
    let grid = MapGrid::new("test", Some(24), (0, 0), width, height).unwrap();
    let mut grey = Vec::new();
    let mut biomes = Vec::new();
    for y in 0..height {
        for x in 0..width {
            grey.push(HeightMap::grey_for(0, 8000, metres(x, y)));
            biomes.push(Some(0));
        }
    }
    WorldMaps {
        height: HeightMap::new(grid, 0, 8000, grey),
        biome: BiomeMap::new(grid, &biomes),
        table: BiomeTable::from_text(TABLE).unwrap(),
        overlay: None,
        edits: TerrainEdits::new(),
        water: Default::default(),
        streams: Default::default(),
        landforms: Default::default(),
    }
}

fn table() -> BiomeTable {
    BiomeTable::from_text(TABLE).unwrap()
}

/// Edits read from one file's text for `coord`.
fn edits(coord: ChunkCoord, body: &str) -> TerrainEdits {
    let text = format!(
        "(format: 1, chunk: (cx: {}, cy: {}), {body})",
        coord.x, coord.y
    );
    TerrainEdits::from_files(&[(edits_file_stem(coord), text)], &table()).unwrap()
}

/// A chunk well inside the test maps.
const HERE: ChunkCoord = ChunkCoord { x: 2, y: 2 };

/// No edits change nothing; an edit adds whole steps to its own cell only.
#[test]
fn an_edit_adds_whole_steps_to_its_cell_only() {
    let sloped = maps(12, 12, |x, y| 100 + 7 * x as i32 + 3 * y as i32);
    let unedited = sloped.clone().with_edits(TerrainEdits::new());
    for coord in [HERE, ChunkCoord::new(0, 0), ChunkCoord::new(-3, 5)] {
        assert_eq!(
            generate_chunk(9, coord, &sloped).digest(),
            generate_chunk(9, coord, &unedited).digest()
        );
    }

    let plain = maps(12, 12, |_, _| 100);
    let edited = plain.clone().with_edits(edits(
        HERE,
        "cells: [(x: 4, y: 7, dh: 3), (x: 5, y: 7, dh: -2)]",
    ));
    let before = generate_chunk(5, HERE, &plain);
    let after = generate_chunk(5, HERE, &edited);
    for y in 0..CHUNK_SIZE as u32 {
        for x in 0..CHUNK_SIZE as u32 {
            let dh = match (x, y) {
                (4, 7) => 3,
                (5, 7) => -2,
                _ => 0,
            };
            assert_eq!(
                after.height(x, y),
                before.height(x, y) + dh,
                "cell ({x}, {y})"
            );
            let cell = HERE.cell(x, y);
            assert_eq!(ground_height(5, cell, &edited), after.height(x, y));
        }
    }
}

#[test]
fn flags_follow_the_edited_heights() {
    let plain = maps(12, 12, |_, _| 100);
    // A cell raised 5 steps out of flat ground is a cliff on every side; a
    // cell raised 1 step is a ramp.
    let edited = plain.clone().with_edits(edits(
        HERE,
        "cells: [(x: 10, y: 10, dh: 5), (x: 20, y: 20, dh: 1)]",
    ));
    let flat = generate_chunk(0, HERE, &plain);
    let chunk = generate_chunk(0, HERE, &edited);
    // The flat maps have only the local relief's gentle slopes.
    assert_eq!(flat.flags(10, 10) & CLIFF, 0);
    assert_ne!(chunk.flags(10, 10) & CLIFF, 0);
    for (x, y) in [(9, 10), (11, 10), (10, 9), (10, 11)] {
        assert_ne!(chunk.flags(x, y) & CLIFF, 0, "({x}, {y})");
        assert!(!chunk.joins((10, 10), (x, y)));
    }
    assert_ne!(chunk.flags(20, 20) & (RAMP | CLIFF), 0);
}

#[test]
fn an_edit_on_a_chunk_edge_reaches_the_chunk_next_door() {
    let plain = maps(12, 12, |_, _| 100);
    let edited = plain
        .clone()
        .with_edits(edits(HERE, "cells: [(x: 0, y: 5, dh: -6)]"));
    let west = ChunkCoord::new(HERE.x - 1, HERE.y);
    let before = generate_chunk(0, west, &plain);
    let after = generate_chunk(0, west, &edited);
    let last = CHUNK_SIZE as u32 - 1;
    // Its heights are its own, but its edge cell now looks down a cliff.
    for y in 0..CHUNK_SIZE as u32 {
        for x in 0..CHUNK_SIZE as u32 {
            assert_eq!(after.height(x, y), before.height(x, y));
        }
    }
    assert_eq!(before.flags(last, 5) & CLIFF, 0);
    assert_ne!(after.flags(last, 5) & CLIFF, 0);
}

#[test]
fn an_edit_moves_the_shore() {
    // A pixel column of sea (0 m) beside land (40 m).
    let plain = maps(12, 12, |x, _| if x < 3 { 0 } else { 40 });
    let sea = ChunkCoord::new(0, 2);
    assert!(is_water(sea.cell(3, 3), &plain));
    let edited = plain
        .clone()
        .with_edits(edits(sea, "cells: [(x: 3, y: 3, dh: 2)]"));
    assert!(!is_water(sea.cell(3, 3), &edited));
    assert!(is_water(sea.cell(4, 3), &edited));
}

#[test]
fn a_painted_biome_wins() {
    let plain = maps(12, 12, |_, _| 100);
    let table = table();
    let upper = table.find("upper_shentz").unwrap();
    let edited = plain.clone().with_edits(edits(
        HERE,
        "biome: [(x: 1, y: 2, biome: \"upper_shentz\")]",
    ));
    assert_eq!(biome_of(3, HERE.cell(1, 2), &edited), Some(upper));
    assert_eq!(generate_chunk(3, HERE, &edited).biome(1, 2), Some(upper));
    assert_eq!(
        biome_of(3, HERE.cell(2, 2), &edited),
        biome_of(3, HERE.cell(2, 2), &plain)
    );
}

#[test]
fn far_ground_carries_the_edit_too() {
    let plain = maps(12, 12, |_, _| 100);
    let edited = plain
        .clone()
        .with_edits(edits(HERE, "cells: [(x: 8, y: 8, dh: 40)]"));
    let cell = HERE.cell(8, 8);
    for lod in [0, 3, 6] {
        assert_eq!(
            ground_height_coarse(1, &edited, cell, lod)
                - ground_height_coarse(1, &plain, cell, lod),
            40 * SUB_STEPS
        );
    }
}

#[test]
fn a_file_reads_back_from_its_own_text() {
    let table = table();
    let coord = ChunkCoord::new(-12, 30_401);
    let text = "(
        format: 1,
        chunk: (cx: -12, cy: 30401),
        base: \"sha256:00\",
        cells: [(x: 31, y: 0, dh: -1), (x: 0, y: 1, dh: 7)],
        biome: [(x: 4, y: 7, biome: \"greenwood\")],
    )";
    let (read, chunk) = ChunkEdits::parse(&edits_file_stem(coord), text, &table).unwrap();
    assert_eq!(read, coord);
    assert_eq!(chunk.height_at(31, 0), Some(-1));
    assert_eq!(chunk.height_at(0, 1), Some(7));
    assert_eq!(chunk.height_at(1, 1), None);
    assert_eq!(chunk.biome_at(4, 7), table.find("greenwood"));
    let written = chunk.to_text(coord);
    let (again, back) = ChunkEdits::parse(&edits_file_stem(coord), &written, &table).unwrap();
    assert_eq!((again, back), (coord, chunk));
}

/// A chunk with most of its cells edited is written in rows, and says the same.
#[test]
fn a_chunk_edited_all_over_reads_back_from_its_rows() {
    let coord = ChunkCoord::new(3, -4);
    let cells: Vec<String> = (0..CHUNK_SIZE)
        .flat_map(|y| (0..CHUNK_SIZE).map(move |x| (x, y)))
        .filter(|(x, y)| (x + y) % 7 != 0)
        .map(|(x, y)| (x, y, x / 2 - y))
        .filter(|&(_, _, dh)| dh != 0)
        .map(|(x, y, dh)| format!("(x: {x}, y: {y}, dh: {dh})"))
        .collect();
    let all = edits(coord, &format!("cells: [{}]", cells.join(", ")));
    let chunk = all.chunk(coord).unwrap();
    let text = chunk.to_text(coord);
    assert!(text.contains("format: 2"));
    let (_, back) = ChunkEdits::parse(&edits_file_stem(coord), &text, &table()).unwrap();
    assert_eq!(&back, chunk);
}

/// A bad file, or a chunk edited in two files, is refused with the reason.
#[test]
fn bad_files_are_refused_with_the_reason() {
    let table = table();
    let refuse = |stem: &str, body: &str| {
        let text = format!("(format: 1, chunk: (cx: 1, cy: 2), {body})");
        ChunkEdits::parse(stem, &text, &table).unwrap_err().message
    };
    assert!(refuse("1_3", "cells: [(x: 0, y: 0, dh: 1)]").contains("must be called 1_2.ron"));
    assert!(refuse("1_2", "").contains("no edits"));
    assert!(refuse("1_2", "cells: [(x: 32, y: 0, dh: 1)]").contains("outside the chunk"));
    assert!(refuse("1_2", "cells: [(x: 0, y: 0, dh: 0)]").contains("dh 0"));
    assert!(
        refuse("1_2", "cells: [(x: 5, y: 1, dh: 1), (x: 4, y: 1, dh: 1)]").contains("out of order")
    );
    assert!(
        refuse("1_2", "cells: [(x: 4, y: 1, dh: 1), (x: 4, y: 1, dh: 2)]")
            .contains("out of order or repeated")
    );
    assert!(refuse("1_2", "biome: [(x: 0, y: 0, biome: \"atlantis\")]").contains("atlantis"));
    assert!(refuse("1_2", "cells: [], colour: 3").contains("colour"));
    let format = ChunkEdits::parse(
        "1_2",
        "(format: 3, chunk: (cx: 1, cy: 2), cells: [(x: 0, y: 0, dh: 1)])",
        &table,
    )
    .unwrap_err();
    assert!(format.message.contains("format 3"));
    assert_eq!(format.file, "1_2.ron");

    // A chunk cannot be edited twice.
    let text = "(format: 1, chunk: (cx: 1, cy: 2), cells: [(x: 0, y: 0, dh: 1)])".to_string();
    let files = vec![("1_2".to_string(), text.clone()), ("1_2".to_string(), text)];
    let error = TerrainEdits::from_files(&files, &table).unwrap_err();
    assert!(error.message.contains("edited twice"));
}

/// Edits are found by world cell, across negative chunks too, and clearing
/// a chunk removes it.
#[test]
fn edits_are_found_by_world_cell_and_clearing_a_chunk_removes_it() {
    let mut all = edits(HERE, "cells: [(x: 1, y: 1, dh: 2)]");
    assert_eq!(all.height_delta(HERE.cell(1, 1)), 2);
    all.set_chunk(HERE, ChunkEdits::default());
    assert!(all.is_empty());
    assert_eq!(all.height_delta(HERE.cell(1, 1)), 0);

    // Edits are found by world cell across negative chunks too.
    let all = edits(ChunkCoord::new(-1, -1), "cells: [(x: 31, y: 31, dh: 4)]");
    assert_eq!(all.height_delta(WorldCell::new(-1, -1)), 4);
    assert_eq!(all.height_delta(WorldCell::new(0, 0)), 0);
}

#[test]
fn the_base_is_the_height_maps_sha256() {
    // FIPS 180-4 test vectors.
    assert_eq!(
        height_base(b""),
        "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        height_base(b"abc"),
        "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        height_base(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "sha256:248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
}
