//! Pinned chunks (C2 step 29): the chunk generator gives byte-identical
//! chunks on every run and on every target. CI runs this file natively and
//! on `wasm32-wasip1` (see `.github/workflows/tests.yml`), so the numbers
//! below hold on both. It reads its maps with `include_bytes!`, not from the
//! disk, so it needs no file system on `wasm32`.
//!
//! If a change to the generator moves these numbers on purpose, every
//! chunk of the world changes with it: say so in the pull request.
//! Replacing the placeholder slice maps with the whole-world sculpt
//! (December 2026) moved every pin.
//! The springs then moved the props of two scatter pins, but no cells.
//! The finer pass between the falls and Atzhaim (December 2026) moved every
//! pin there; Sthepenhall's and the piedmont's did not change.
//! Yhlgrym's hyl then went from the map into its town grid, which moved the
//! five pins at Yhlgrym and no other.

mod common;
use varif_core::{
    gate_cell, generate_chunk, generate_chunk_stamped, generate_chunk_with_roads,
    generate_world_chunk, map_cell_centre, parse_world_file, BiomeTable, ChunkCoord, MapCell,
    RoadNet, ScatterTable, Stamps, TerrainEdits, WorldMaps,
};

fn placeholder_maps() -> WorldMaps {
    WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        include_str!("../../../data/world/maps/biome_table.ron"),
    )
    .unwrap()
}

/// The chunk at the middle of a strategic-map cell, nudged by whole chunks.
fn chunk(map_cell: (i32, i32), nudge: (i32, i32)) -> ChunkCoord {
    let c = map_cell_centre(MapCell::new(map_cell.0, map_cell.1)).chunk();
    ChunkCoord::new(c.x + nudge.0, c.y + nudge.1)
}

/// Sthepenhall, the falls, Yhlgrym, the canyon a little past Yhlgrym, the
/// piedmont between Sthepenhall and the falls, Atzhaim's butte, and a chunk
/// at negative coordinates off the maps, at assorted seeds.
fn pinned_chunks() -> Vec<(u64, ChunkCoord)> {
    vec![
        (0, chunk((1117, 1303), (0, 0))),
        (1, chunk((1192, 1205), (0, 0))),
        (192, chunk((1226, 1161), (0, 0))),
        (192, chunk((1228, 1161), (3, -2))),
        (7, chunk((1150, 1250), (0, 0))),
        (u64::MAX, chunk((1386, 1054), (0, 0))),
        (3, ChunkCoord::new(-4, -9)),
    ]
}

#[test]
fn pinned_chunks_give_the_same_bytes_on_every_target() {
    let maps = placeholder_maps();
    let digests: Vec<u64> = pinned_chunks()
        .into_iter()
        .map(|(seed, coord)| generate_chunk(seed, coord, &maps).digest())
        .collect();
    assert_eq!(digests, PINNED, "got {digests:#018X?}");
}

/// The terrain edits fixture (roadmap step 67): Sthepenhall's chunk with a
/// mound, a hollow on its west edge and two painted biome cells, and the
/// chunk west of it, whose edge cell now looks down into the hollow. With
/// no edits every chunk is unchanged ([`PINNED`] above), and an edited
/// chunk moves only by its edits.
#[test]
fn edited_chunks_give_the_same_bytes_on_every_target() {
    let maps = placeholder_maps();
    assert!(maps.edits.is_empty());
    let edits = TerrainEdits::from_files(
        &[(
            "25981_30306".to_string(),
            include_str!("fixtures/edits/25981_30306.ron").to_string(),
        )],
        &maps.table,
    )
    .unwrap();
    let edited = maps.clone().with_edits(edits);
    let here = chunk((1117, 1303), (0, 0));
    assert_eq!(here, ChunkCoord::new(25981, 30306));
    let west = ChunkCoord::new(here.x - 1, here.y);
    let digests = [
        generate_chunk(0, here, &edited).digest(),
        generate_chunk(0, west, &edited).digest(),
    ];
    assert_eq!(digests, PINNED_EDITED, "got {digests:#018X?}");
    // The edits moved both chunks, and nothing past them.
    assert_ne!(digests[0], generate_chunk(0, here, &maps).digest());
    assert_ne!(digests[1], generate_chunk(0, west, &maps).digest());
    for far in [
        ChunkCoord::new(here.x + 1, here.y),
        ChunkCoord::new(here.x, here.y - 2),
    ] {
        assert_eq!(
            generate_chunk(0, far, &edited).digest(),
            generate_chunk(0, far, &maps).digest()
        );
    }
}

const PINNED_EDITED: [u64; 2] = [0x2CC8_394F_F459_B542, 0x3903_6D6C_4781_7680];

const PINNED: [u64; 7] = [
    0xA7D0_15F1_0047_0E84,
    0x4D52_3789_620D_EA7E,
    0xBE49_61DA_49AB_6B6C,
    0x973A_074F_62F2_A81D,
    0x394D_4B2B_9AB5_3A93,
    0x3AAF_C6A3_BB33_6DFF,
    0x160C_9936_9D3E_E5DC,
];

/// Chunks with the slice roads laid on them (step 30): the one holding
/// Sthepenhall's gate, the one holding Yhlgrym's, and one on the canyon road.
/// Step 31 changed the first two: a road now leaves its gate straight out
/// through the town's apron before it turns toward its shape. The canyon
/// chunk (the same chunk as before; the line has one more point) did not
/// change.
#[test]
fn pinned_road_chunks_give_the_same_bytes_on_every_target() {
    let maps = placeholder_maps();
    let file = parse_world_file(common::FIRST_LEG).unwrap();
    let roads = RoadNet::of(&file);
    let canyon = roads.line("yhlgrym", "atzhaim").unwrap().points[11];
    let coords = [
        gate_cell(&file, "sthepenhall", "falls").unwrap().chunk(),
        gate_cell(&file, "yhlgrym", "atzhaim").unwrap().chunk(),
        canyon.chunk(),
    ];
    let digests: Vec<u64> = coords
        .iter()
        .map(|&coord| generate_chunk_with_roads(192, coord, &maps, &roads).digest())
        .collect();
    assert_eq!(digests, PINNED_ROADS, "got {digests:#018X?}");
}

const PINNED_ROADS: [u64; 3] = [
    0xCEE1_1648_B20D_95C0,
    0x1FF5_C85C_C3E8_A7AC,
    0x46BD_E96A_DB7A_6D46,
];

/// Chunks with the slice towns stamped on them (step 31): the ones holding
/// each town's gate and each town's far corner. The falls fit in one chunk,
/// so theirs is pinned twice.
#[test]
fn pinned_stamped_chunks_give_the_same_bytes_on_every_target() {
    let maps = placeholder_maps();
    let file = parse_world_file(common::FIRST_LEG).unwrap();
    let roads = RoadNet::of(&file);
    let stamps = Stamps::of(192, &file, &maps);
    let mut coords = Vec::new();
    for stamp in &stamps.stamps {
        coords.push(stamp.gate_cells()[0].chunk());
        coords.push(
            stamp
                .origin
                .offset(stamp.width - 1, stamp.depth - 1)
                .chunk(),
        );
    }
    let digests: Vec<u64> = coords
        .iter()
        .map(|&coord| generate_chunk_stamped(coord, &maps, &roads, &stamps).digest())
        .collect();
    assert_eq!(digests, PINNED_STAMPS, "got {digests:#018X?}");
}

const PINNED_STAMPS: [u64; 6] = [
    0xDCEB_AC24_2D91_F1AB,
    0xCC75_5AD8_1916_E127,
    0x5862_ECF6_E325_52B1,
    0xFE17_425B_DF0C_F83F,
    0x03B6_D4C0_8276_0E8B,
    0x03B6_D4C0_8276_0E8B,
];

/// Chunks with props scattered on them (step 32): for each of the first
/// five pinned chunks, its props and the whole chunk (blocking props show
/// as blocked cells). The second holds the falls, whose digests changed when
/// they got a town grid (trade plan, Q7).
#[test]
fn pinned_scatter_gives_the_same_props_on_every_target() {
    let maps = placeholder_maps();
    let file = parse_world_file(common::FIRST_LEG).unwrap();
    let roads = RoadNet::of(&file);
    let table = ScatterTable::from_text(
        include_str!("../../../data/world/maps/scatter.ron"),
        &BiomeTable::from_text(include_str!("../../../data/world/maps/biome_table.ron")).unwrap(),
    )
    .unwrap();
    let digests: Vec<u64> = pinned_chunks()
        .into_iter()
        .take(5)
        .flat_map(|(seed, coord)| {
            let stamps = Stamps::of(seed, &file, &maps);
            let chunk = generate_world_chunk(coord, &maps, &roads, &stamps, &table);
            [chunk.props_digest(), chunk.digest()]
        })
        .collect();
    assert_eq!(digests, PINNED_SCATTER, "got {digests:#018X?}");
}

const PINNED_SCATTER: [u64; 10] = [
    0x531D_BA9C_0602_2B50,
    0xF567_7E78_1E74_0384,
    0x33AD_C5AD_7EFC_EC2A,
    0x445A_7EAF_2C2B_9BBE,
    0xF162_9660_213E_4653,
    0x00F7_0856_FE41_596C,
    0x9FAB_73A0_B078_3A27,
    0x22B0_672F_E191_D75D,
    0x23DE_D481_DEDE_B8FC,
    0xA6C6_E58F_680B_5BD3,
];
