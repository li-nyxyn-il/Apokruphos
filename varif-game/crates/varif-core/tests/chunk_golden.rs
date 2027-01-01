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
//! Iyve's temporary biome map v2 (30 Dec 2026) moved every pin on the slice
//! except Atzhaim's, which is still Shentzlia, and the chunk off the maps.
//! The Yhlgrym valley then became a biome of its own (31 Dec 2026), which moved
//! the pins at Yhlgrym by their biome alone, with every height as it was, and
//! what grows gathered into groves, which moved every pin with props but the
//! piedmont's cells.
//! Moving Yhlgrym (1 Jan 2027) moved only its centre, gate and town corner.
//! The lower valley and canyon samples stay on their original chunks.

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

/// Sthepenhall, the falls, Yhlgrym, the lower valley, the
/// piedmont between Sthepenhall and the falls, Atzhaim's butte, and a chunk
/// at negative coordinates off the maps, at assorted seeds.
fn pinned_chunks() -> Vec<(u64, ChunkCoord)> {
    vec![
        (0, chunk((1117, 1303), (0, 0))),
        (1, chunk((1192, 1205), (0, 0))),
        (192, chunk((1245, 1147), (0, 0))),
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

const PINNED_EDITED: [u64; 2] = [0x31F0_E9FA_73C7_B36E, 0x3458_E913_9D79_B3E8];

const PINNED: [u64; 7] = [
    0x7712_437E_5C80_24B4,
    0x005F_DEB3_9712_722A,
    0x484E_D8F7_FFF4_D5E6,
    0xB2A6_7585_9E66_0B15,
    0x5FE1_D008_4E1E_F81B,
    0x3AAF_C6A3_BB33_6DFF,
    0x160C_9936_9D3E_E5DC,
];

/// Chunks with the slice roads laid on them (step 30): the one holding
/// Sthepenhall's gate, the one holding Yhlgrym's, and one on the canyon road.
/// Step 31 changed the first two: a road now leaves its gate straight out
/// through the town's apron before it turns toward its shape. The canyon
/// chunk moved with Iyve's temporary biome map v2, and again on 31 Dec 2026,
/// when the road was wound through its gorge and the ranges rose round it.
#[test]
fn pinned_road_chunks_give_the_same_bytes_on_every_target() {
    let maps = placeholder_maps();
    let file = parse_world_file(common::FIRST_LEG).unwrap();
    let roads = RoadNet::of(&file);
    // Anchor the canyon sample independently of how many bends precede it.
    let canyon = varif_core::WorldCell::new(931082, 843165);
    assert!(roads.line("yhlgrym", "atzhaim").unwrap().touches(canyon));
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
    0x2831_12A9_58BD_4894,
    0xC536_CF4A_288B_E7C8,
    0xF88D_7C8C_97F7_1BA9,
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
    0xA8CF_56BE_FD91_53BF,
    0x66A8_EBB0_8B1E_427F,
    0xE394_2FFC_E799_B116,
    0xEF9F_C5D6_C790_BB47,
    0xCC23_A6EC_97AC_5B63,
    0xCC23_A6EC_97AC_5B63,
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
    0xCB1E_4DF8_3EBC_70AB,
    0x7712_437E_5C80_24B4,
    0xCADA_2025_B913_43E2,
    0x695F_11DB_FDEC_3FAA,
    0xD829_0903_C5D1_57D9,
    0x5E58_70DD_1517_5126,
    0x8835_A6F6_56A5_A884,
    0xB443_9A3B_4C35_B015,
    0x5E4C_DDD3_CE4E_D72D,
    0x5FE1_D008_4E1E_F81B,
];
