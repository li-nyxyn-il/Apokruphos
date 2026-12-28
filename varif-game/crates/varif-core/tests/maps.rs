//! The height and biome map loaders (C2 step 26).

use varif_core::{
    BiomeMap, BiomeTable, HeightMap, MapError, MapGrid, WorldCell, WorldMaps, MAP_HEIGHT, MAP_WIDTH,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");

fn table() -> BiomeTable {
    BiomeTable::from_text(TABLE).unwrap()
}

/// A PNG of any kind, for the tests to feed the loaders.
fn png_of(
    width: u32,
    height: u32,
    colour: png::ColorType,
    depth: png::BitDepth,
    palette: Option<Vec<u8>>,
    data: &[u8],
) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(colour);
        encoder.set_depth(depth);
        if let Some(palette) = palette {
            encoder.set_palette(palette);
        }
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(data).unwrap();
    }
    out
}

fn grey16(width: u32, height: u32, value: impl Fn(u32, u32) -> u16) -> Vec<u8> {
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            data.extend_from_slice(&value(x, y).to_be_bytes());
        }
    }
    png_of(
        width,
        height,
        png::ColorType::Grayscale,
        png::BitDepth::Sixteen,
        None,
        &data,
    )
}

fn rgb(hex: &str) -> [u8; 3] {
    let h = hex.trim_start_matches('#');
    let b = |i| u8::from_str_radix(&h[i..i + 2], 16).unwrap();
    [b(0), b(2), b(4)]
}

/// An 8-bit indexed PNG with this palette (hex colours) and these indices.
fn indexed(width: u32, height: u32, palette: &[&str], indices: &[u8]) -> Vec<u8> {
    let palette: Vec<u8> = palette.iter().flat_map(|c| rgb(c)).collect();
    png_of(
        width,
        height,
        png::ColorType::Indexed,
        png::BitDepth::Eight,
        Some(palette),
        indices,
    )
}

const TWO_X_HEIGHT: &str = "(scale: Some(2), offset: (2400, 2200), white_metres: 8000)";
const TWO_X_BIOME: &str = "(scale: Some(2), offset: (2400, 2200))";

#[test]
fn the_biome_table_has_the_twelve_signed_off_biomes() {
    let table = table();
    assert_eq!(table.biomes.len(), 12);
    assert_eq!(table.unpainted, "#07080E");
    let gorge = table.find("yhlvyn_gorge").unwrap();
    assert_eq!(table.biomes[gorge].colour, "#1E465C");
    assert_eq!(
        table.biomes[table.find("kamlor").unwrap()].colour,
        "#555862"
    );
}

#[test]
fn a_two_x_rectangle_loads_at_the_right_scale() {
    let png = grey16(4, 3, |x, y| (x + 10 * y) as u16 * 1000);
    let map = HeightMap::from_png(&png, TWO_X_HEIGHT).unwrap();
    assert_eq!(map.grid.scale, 2);
    assert_eq!(map.grid.cells_per_pixel(), 372);
    assert_eq!((map.grid.width, map.grid.height), (4, 3));
    // Pixel (1, 2) is 2x pixel (2401, 2202), so its world cells start at
    // 2401 * 372 and 2202 * 372.
    let corner = WorldCell::new(2401 * 372, 2202 * 372);
    assert_eq!(map.grid.pixel_origin(1, 2), corner);
    assert_eq!(map.grid.pixel_of(corner), Some((1, 2)));
    assert_eq!(map.grid.pixel_of(corner.offset(371, 371)), Some((1, 2)));
    assert_eq!(map.grid.pixel_of(corner.offset(372, 0)), Some((2, 2)));
    assert_eq!(map.grid.pixel_of(corner.offset(0, 372)), None);
    assert_eq!(map.grey(1, 2), 21_000);
}

#[test]
fn a_map_of_the_whole_world_takes_its_scale_from_its_size() {
    let grid = MapGrid::new("height.png", None, (0, 0), MAP_WIDTH * 2, MAP_HEIGHT * 2).unwrap();
    assert_eq!(grid.scale, 2);
    let grid = MapGrid::new("height.png", None, (0, 0), MAP_WIDTH * 4, MAP_HEIGHT * 4).unwrap();
    assert_eq!(grid.cells_per_pixel(), 186);
}

/// A map grid of the wrong size, a scale that does not divide 744, or a
/// rectangle past the edge of the world is refused with a clear error.
#[test]
fn a_bad_map_grid_is_refused_with_a_clear_error() {
    let error = MapGrid::new("height.png", None, (0, 0), 5541, 4632).unwrap_err();
    assert_eq!(
        error,
        MapError::WrongSize {
            file: "height.png".to_string(),
            width: 5541,
            height: 4632
        }
    );
    assert!(error.to_string().contains("2770 x 2316"));
    // 2x across and 4x down is no whole multiple either.
    assert!(MapGrid::new("height.png", None, (0, 0), 5540, 9264).is_err());

    let png = grey16(3, 3, |_, _| 0);
    let error = HeightMap::from_png(&png, "(white_metres: 8000)").unwrap_err();
    assert!(matches!(
        error,
        MapError::WrongSize {
            width: 3,
            height: 3,
            ..
        }
    ));

    let error = MapGrid::new("biome.png", Some(5), (0, 0), 10, 10).unwrap_err();
    assert_eq!(
        error,
        MapError::ScaleOffCells {
            file: "biome.png".to_string(),
            scale: 5
        }
    );
    assert!(error.to_string().contains("744"));
    for scale in [1, 2, 3, 4, 6, 8, 12, 24] {
        assert!(MapGrid::new("biome.png", Some(scale), (0, 0), 1, 1).is_ok());
    }

    let error = MapGrid::new("height.png", Some(2), (5539, 0), 2, 1).unwrap_err();
    assert!(matches!(error, MapError::OffTheWorld { .. }));
    assert!(MapGrid::new("height.png", Some(2), (5538, 0), 2, 1).is_ok());
}

#[test]
fn a_height_map_that_is_not_16_bit_grey_or_has_a_bad_sidecar_is_refused() {
    let png = png_of(
        2,
        2,
        png::ColorType::Grayscale,
        png::BitDepth::Eight,
        None,
        &[0, 1, 2, 3],
    );
    let error = HeightMap::from_png(&png, TWO_X_HEIGHT).unwrap_err();
    assert_eq!(
        error,
        MapError::NotGrey16 {
            file: "height.png".to_string(),
            found: "8-bit greyscale".to_string()
        }
    );
    let error = HeightMap::from_png(b"not a png", TWO_X_HEIGHT).unwrap_err();
    assert!(matches!(error, MapError::Png { .. }));

    // A bad sidecar is refused too.
    let png = grey16(1, 1, |_, _| 0);
    let error = HeightMap::from_png(&png, "(scale: Some(2), white_metres: 0)").unwrap_err();
    assert!(matches!(error, MapError::BadHeightSidecar { .. }));
    let error = HeightMap::from_png(&png, "(scale: Some(2))").unwrap_err();
    assert!(matches!(error, MapError::Parse { .. }));
}

#[test]
fn heights_come_from_sea_level_and_the_height_of_white() {
    // Black at sea level, white at 8,000 m.
    let png = grey16(3, 1, |x, _| [0, 32768, 65535][x as usize]);
    let map = HeightMap::from_png(&png, TWO_X_HEIGHT).unwrap();
    assert_eq!(map.metres(0, 0), 0);
    assert_eq!(map.metres(1, 0), 4000);
    assert_eq!(map.metres(2, 0), 8000);
    assert_eq!(map.steps(2, 0), 8000);

    // Sea level at grey 1000: darker is below the sea.
    let sidecar = "(scale: Some(2), offset: (2400, 2200), sea_level: 1000, white_metres: 6453)";
    let png = grey16(2, 1, |x, _| [0, 1000][x as usize]);
    let map = HeightMap::from_png(&png, sidecar).unwrap();
    assert_eq!(map.metres(0, 0), -100);
    assert_eq!(map.metres(1, 0), 0);

    for metres in [0, 1, 350, 1234, 7999, 8000] {
        let grey = HeightMap::grey_for(0, 8000, metres);
        let png = grey16(1, 1, |_, _| grey);
        let map = HeightMap::from_png(&png, TWO_X_HEIGHT).unwrap();
        assert_eq!(map.metres(0, 0), metres, "grey {grey}");
    }
}

#[test]
fn biomes_are_found_by_colour_not_by_palette_index() {
    let table = table();
    // A palette in an order of its own: gorge, unpainted, piedmont.
    let png = indexed(3, 1, &["#1E465C", "#07080E", "#AA885C"], &[0, 1, 2]);
    let map = BiomeMap::from_png(&png, TWO_X_BIOME, &table).unwrap();
    assert_eq!(map.biome(0, 0), table.find("yhlvyn_gorge"));
    assert_eq!(map.biome(1, 0), None);
    assert_eq!(map.biome(2, 0), table.find("maphlia_piedmont"));
}

#[test]
fn a_biome_map_with_an_unknown_colour_or_not_indexed_is_refused() {
    let png = indexed(2, 2, &["#D7CB75", "#FF00FF"], &[0, 0, 0, 1]);
    let error = BiomeMap::from_png(&png, TWO_X_BIOME, &table()).unwrap_err();
    assert_eq!(
        error,
        MapError::UnknownColour {
            file: "biome.png".to_string(),
            colour: "#FF00FF".to_string(),
            x: 1,
            y: 1
        }
    );
    assert!(error.to_string().contains("(1, 1)"));

    // A stray colour no pixel uses is fine.
    let png = indexed(1, 1, &["#D7CB75", "#FF00FF"], &[0]);
    assert!(BiomeMap::from_png(&png, TWO_X_BIOME, &table()).is_ok());

    // A biome map that is not indexed is refused.
    let png = png_of(
        1,
        1,
        png::ColorType::Rgb,
        png::BitDepth::Eight,
        None,
        &[0xD7, 0xCB, 0x75],
    );
    let error = BiomeMap::from_png(&png, TWO_X_BIOME, &table()).unwrap_err();
    assert!(matches!(error, MapError::NotIndexed { .. }));
    assert!(error.to_string().contains("8-bit RGB"));
}

#[test]
fn a_biome_map_packed_at_four_bits_reads_the_same() {
    let palette: Vec<u8> = ["#07080E", "#D7CB75", "#1E465C"]
        .iter()
        .flat_map(|c| rgb(c))
        .collect();
    // Three pixels, indices 1, 2, 0, packed two to a byte, high bits first.
    let png = png_of(
        3,
        1,
        png::ColorType::Indexed,
        png::BitDepth::Four,
        Some(palette),
        &[0x12, 0x00],
    );
    let table = table();
    let map = BiomeMap::from_png(&png, TWO_X_BIOME, &table).unwrap();
    assert_eq!(map.biome(0, 0), table.find("shentzlia"));
    assert_eq!(map.biome(1, 0), table.find("yhlvyn_gorge"));
    assert_eq!(map.biome(2, 0), None);
}

#[test]
fn a_bad_biome_table_is_refused() {
    let shared = r##"(unpainted: "#07080E", biomes: [
        (key: "a", name: "A", colour: "#D7CB75"),
        (key: "b", name: "B", colour: "#d7cb75"),
    ])"##;
    assert!(matches!(
        BiomeTable::from_text(shared),
        Err(MapError::BadTable { .. })
    ));
    let twice = r##"(unpainted: "#07080E", biomes: [
        (key: "a", name: "A", colour: "#D7CB75"),
        (key: "a", name: "B", colour: "#1E465C"),
    ])"##;
    assert!(BiomeTable::from_text(twice).is_err());
    let not_hex = r##"(unpainted: "black", biomes: [])"##;
    assert!(BiomeTable::from_text(not_hex).is_err());
}

/// The committed sculpt covers the whole world, and its highest pixel is
/// 40,000 feet (12,192 m) after the unused 16-bit range is taken into
/// account. white_metres is the height of white, not of that peak.
#[test]
fn the_sculpt_peak_is_forty_thousand_feet() {
    let maps = WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        TABLE,
    )
    .unwrap();
    assert_eq!(maps.height.grid.scale, 4);
    assert_eq!(maps.height.grid.offset, (0, 0));
    assert_eq!(
        (maps.height.grid.width, maps.height.grid.height),
        (MAP_WIDTH * 4, MAP_HEIGHT * 4)
    );
    assert_eq!(maps.height.sea_level, 0);
    let mut peak = 0u16;
    let mut at = (0, 0);
    for y in 0..maps.height.grid.height {
        for x in 0..maps.height.grid.width {
            let grey = maps.height.grey(x, y);
            if grey > peak {
                peak = grey;
                at = (x, y);
            }
        }
    }
    assert_eq!(peak, 25_596);
    assert_eq!(at, (5119, 5031));
    assert_eq!(maps.height.metres(at.0, at.1), 12_192);
    assert_eq!(maps.height.white_metres, 31_216);
}

#[test]
fn the_two_maps_must_be_on_one_grid() {
    let height = grey16(2, 2, |_, _| 0);
    let biome = indexed(2, 2, &["#D7CB75"], &[0, 0, 0, 0]);
    let maps = WorldMaps::from_parts(&height, TWO_X_HEIGHT, &biome, TWO_X_BIOME, TABLE).unwrap();
    let cell = maps.height.grid.pixel_origin(1, 1);
    assert_eq!(maps.biome_at(cell), Some("shentzlia"));
    assert_eq!(maps.metres_at(cell), Some(0));
    assert_eq!(maps.biome_at(cell.offset(744, 0)), None);

    let moved = "(scale: Some(2), offset: (2401, 2200))";
    let error = WorldMaps::from_parts(&height, TWO_X_HEIGHT, &biome, moved, TABLE).unwrap_err();
    assert!(matches!(error, MapError::GridsDiffer { .. }));
}

#[test]
fn a_map_written_out_reads_back_the_same() {
    let grid = MapGrid::new("height.png", Some(4), (100, 200), 3, 2).unwrap();
    let height = HeightMap::new(grid, 0, 8000, vec![0, 1, 2, 300, 40_000, 65_535]);
    let back = HeightMap::from_png(
        &height.to_png(),
        "(scale: Some(4), offset: (100, 200), white_metres: 8000)",
    )
    .unwrap();
    assert_eq!(back, height);

    let table = table();
    let biomes = [None, Some(0), Some(2), Some(11), Some(3), None];
    let biome = BiomeMap::new(grid, &biomes);
    let back = BiomeMap::from_png(
        &biome.to_png(&table).unwrap(),
        "(scale: Some(4), offset: (100, 200))",
        &table,
    )
    .unwrap();
    assert_eq!(back, biome);
}
