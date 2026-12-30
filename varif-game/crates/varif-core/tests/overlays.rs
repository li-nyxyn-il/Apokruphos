//! Farmland and marsh (implementation plan, step N2): the optional overlay
//! map, which changes scatter and the ground's colour and nothing else.

mod common;
use common::FIRST_LEG;
use std::collections::BTreeSet;
use varif_core::chunk::BLOCKED;
use varif_core::{
    generate_chunk, generate_world_chunk, overlay_of, parse_world_file, BiomeTable, Chunk,
    ChunkCoord, RoadNet, ScatterTable, Stamps, WorldCell, WorldMaps, CHUNK_SIZE,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");
const SCATTER: &str = include_str!("../../../data/world/maps/scatter.ron");
const UNPAINTED: [u8; 3] = [0x07, 0x08, 0x0E];
const FARMLAND: [u8; 3] = [0x8C, 0x6F, 0x45];
const MARSH: [u8; 3] = [0x3A, 0x3F, 0x31];

fn maps() -> WorldMaps {
    WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        TABLE,
    )
    .unwrap()
}

fn biomes() -> BiomeTable {
    BiomeTable::from_text(TABLE).unwrap()
}

fn table() -> ScatterTable {
    ScatterTable::from_text(SCATTER, &biomes()).unwrap()
}

/// An indexed PNG of one entry of `palette` a pixel.
fn png_of(width: u32, height: u32, palette: &[[u8; 3]], index: impl Fn(u32, u32) -> u8) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Indexed);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_palette(palette.concat());
    let data: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| index(x, y))
        .collect();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&data).unwrap();
    writer.finish().unwrap();
    out
}

/// The real maps with this colour laid over all of them.
fn covered(colour: [u8; 3]) -> WorldMaps {
    let maps = maps();
    let grid = maps.biome.grid;
    let png = png_of(grid.width, grid.height, &[colour], |_, _| 0);
    maps.with_overlay(Some(&png)).unwrap()
}

/// Chunks of the open country in `biome`, spread over the map.
fn chunks_in(maps: &WorldMaps, biome: &str) -> Vec<ChunkCoord> {
    let grid = maps.biome.grid;
    let found: Vec<ChunkCoord> = (0..grid.width * grid.height)
        .map(|i| {
            let half = grid.cells_per_pixel() / 2;
            grid.pixel_origin(i % grid.width, i / grid.width)
                .offset(half, half)
        })
        .filter(|&cell| maps.biome_at(cell) == Some(biome))
        .map(|cell| cell.chunk())
        .collect();
    let step = (found.len() / 12).max(1);
    let some: Vec<_> = found.into_iter().step_by(step).collect();
    assert!(some.len() >= 5, "{biome} is on the map");
    some
}

fn world_chunks(maps: &WorldMaps, coords: &[ChunkCoord]) -> Vec<Chunk> {
    let file = parse_world_file(FIRST_LEG).unwrap();
    let roads = RoadNet::of(&file);
    let stamps = Stamps::of(192, &file, maps);
    let table = table();
    coords
        .iter()
        .map(|&c| generate_world_chunk(c, maps, &roads, &stamps, &table))
        .collect()
}

fn cells() -> impl Iterator<Item = (u32, u32)> {
    let side = CHUNK_SIZE as u32;
    (0..side).flat_map(move |y| (0..side).map(move |x| (x, y)))
}

/// With no file, and with a file that paints nothing, the world is the one
/// there was before overlays. (The pins of `chunk_golden.rs` hold it to the
/// very same bytes.)
#[test]
fn without_an_overlay_the_world_is_identical() {
    let bare = maps();
    assert_eq!(bare.overlay, None);
    assert_eq!(bare.clone().with_overlay(None).unwrap(), bare);
    let blank = covered(UNPAINTED);
    let coords: Vec<_> = ["shentzlia", "upper_shentz"]
        .into_iter()
        .flat_map(|biome| chunks_in(&bare, biome))
        .collect();
    assert_eq!(world_chunks(&bare, &coords), world_chunks(&blank, &coords));
}

/// An overlay leaves the ground as it was: heights, biome, ramps, cliffs and
/// water.
#[test]
fn an_overlay_changes_neither_the_ground_nor_its_biome() {
    let bare = maps();
    for (colour, key) in [(FARMLAND, "farmland"), (MARSH, "marsh")] {
        let covered = covered(colour);
        let overlay = biomes().find_overlay(key);
        for coord in chunks_in(&bare, "shentzlia") {
            let (a, b) = (
                generate_chunk(192, coord, &bare),
                generate_chunk(192, coord, &covered),
            );
            assert_eq!(a.to_bytes(), b.to_bytes());
            for (x, y) in cells() {
                assert_eq!(a.overlay(x, y), None);
                assert_eq!(b.overlay(x, y), overlay);
                assert_eq!(overlay_of(192, coord.cell(x, y), &covered), overlay);
            }
        }
    }
}

/// Farmland grows the canon crops of the biome under it (Flora 6.1) and none
/// of its wild plants, and marsh is open grass with springs anywhere.
#[test]
fn farmland_grows_crops_and_marsh_grass_in_place_of_the_wild_plants() {
    let (biomes, table) = (biomes(), table());
    let grown = |overlay: &str, biome: &str| -> Vec<&str> {
        let (biome, overlay) = (biomes.find(biome), biomes.find_overlay(overlay));
        assert!(biome.is_some() && overlay.is_some());
        let grown: BTreeSet<&str> = (0..300 * 300)
            .map(|i| WorldCell::new(i % 300, i / 300))
            .filter_map(|cell| table.prop_at(1, cell, biome, overlay, 400))
            .map(|prop| table.props[prop].key.as_str())
            .collect();
        grown.into_iter().collect()
    };
    assert_eq!(
        grown("farmland", "maphlia_piedmont"),
        ["corn", "cotton", "orchard_tree", "vine"]
    );
    assert_eq!(
        grown("farmland", "ptormyk_valley"),
        ["orchard_tree", "vine"]
    );
    assert_eq!(grown("farmland", "yhlvyn_gorge"), Vec::<&str>::new());
    for biome in ["ptormyk_valley", "greenwood"] {
        assert_eq!(
            grown("marsh", biome),
            ["dry_grass", "small_bush", "spring", "tufts"]
        );
    }
}

/// Marsh grass stands in the generated chunks. Farmland crops are listed
/// only for Maphlia and the Ptormyk valley, which the temporary biome map
/// does not paint; marsh grows in every biome.
#[test]
fn the_generated_marsh_holds_its_grass() {
    let (marshy, table) = (covered(MARSH), table());
    let shentz = marshy.table.find("shentzlia");
    let mut grass = 0;
    for chunk in world_chunks(&marshy, &chunks_in(&marshy, "shentzlia")) {
        for (x, y) in cells() {
            // The border of a biome wanders into its neighbours.
            let Some(prop) = chunk.prop(x, y).filter(|_| chunk.biome(x, y) == shentz) else {
                continue;
            };
            let prop = &table.props[prop];
            let marsh = ["tufts", "dry_grass", "small_bush", "spring"];
            assert!(marsh.contains(&prop.key.as_str()), "{}", prop.key);
            assert_eq!(chunk.flags(x, y) & BLOCKED != 0, prop.blocks);
            grass += 1;
        }
    }
    assert!(grass > 1000, "only {grass}");
}

/// Each field grows one crop, the fields differ, and another seed plants them
/// otherwise.
#[test]
fn a_field_grows_one_crop() {
    let (biomes, table) = (biomes(), table());
    let maphlia = biomes.find("maphlia_piedmont");
    let farmland = biomes.find_overlay("farmland");
    let side = table
        .overlay_rules(farmland.unwrap(), maphlia)
        .unwrap()
        .field_cells;
    let planted = |seed: u64| -> Vec<usize> {
        let mut planted = Vec::new();
        for (fx, fy) in (-4..4).flat_map(|fy| (-4..4).map(move |fx| (fx, fy))) {
            let mut crops = BTreeSet::new();
            for (dx, dy) in (0..side).flat_map(|dy| (0..side).map(move |dx| (dx, dy))) {
                let cell = WorldCell::new(fx * side + dx, fy * side + dy);
                crops.extend(table.prop_at(seed, cell, maphlia, farmland, 400));
            }
            assert_eq!(crops.len(), 1, "field ({fx}, {fy})");
            planted.extend(crops);
        }
        planted
    };
    let first = planted(1);
    assert_eq!(first.iter().collect::<BTreeSet<_>>().len(), 4);
    assert_eq!(first, planted(1));
    assert_ne!(first, planted(2));
}

#[test]
fn a_bad_overlay_map_is_refused_with_the_reason() {
    let grid = maps().biome.grid;
    let refusal = |png: &[u8]| maps().with_overlay(Some(png)).unwrap_err().to_string();
    // An unknown colour is refused where it is used, and only there.
    let palette = [UNPAINTED, FARMLAND, [1, 2, 3]];
    let stray = png_of(grid.width, grid.height, &palette, |x, y| {
        if (x, y) == (5, 7) {
            2
        } else {
            1
        }
    });
    assert_eq!(
        refusal(&stray),
        "overlay.png: the pixel at (5, 7) is #010203, which is no overlay in the biome table"
    );
    let unused = png_of(grid.width, grid.height, &palette, |_, _| 1);
    assert!(maps().with_overlay(Some(&unused)).is_ok());
    let small = png_of(10, 20, &palette, |_, _| 0);
    assert!(refusal(&small).contains("but it is 10 x 20"));
    assert!(refusal(b"not a png").starts_with("overlay.png: not a readable PNG"));
}

#[test]
fn bad_overlays_in_the_tables_are_refused() {
    let table_of = |overlays: &str| {
        let text = format!(r##"(unpainted: "#000000", biomes: [], overlays: [{overlays}])"##);
        BiomeTable::from_text(&text)
            .map(|_| ())
            .unwrap_err()
            .to_string()
    };
    let one = r##"(key: "a", name: "A", colour: "#010101")"##;
    let same_key = r##"(key: "a", name: "B", colour: "#020202")"##;
    let same_colour = r##"(key: "b", name: "B", colour: "#010101")"##;
    assert!(table_of(&format!("{one}, {same_key}")).contains("two overlays"));
    assert!(table_of(&format!("{one}, {same_colour}")).contains("already taken"));

    for (overlays, names) in [
        (r#"(overlay: "bog", scatter: [])"#, "bog"),
        (
            r#"(overlay: "marsh", biomes: ["nowhere"], scatter: [])"#,
            "nowhere",
        ),
        (
            r#"(overlay: "marsh", scatter: [(prop: "reed", per_thousand: 1)])"#,
            "reed",
        ),
        (
            r#"(overlay: "marsh", scatter: []), (overlay: "marsh", scatter: [])"#,
            "twice",
        ),
        (
            r#"(overlay: "marsh", field_cells: -1, scatter: [])"#,
            "0 or more",
        ),
    ] {
        let text = format!("(props: [], biomes: [], overlays: [{overlays}])");
        let error = ScatterTable::from_text(&text, &biomes())
            .unwrap_err()
            .to_string();
        assert!(error.contains(names), "{names}: {error}");
    }
}
