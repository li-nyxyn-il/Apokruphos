//! The greenery file: the shipped one reads, and a broken one says why not.

use varif_core::{parse_greenery, BiomeTable, GreeneryError};

const FILE: &str = include_str!("../../../data/render/greenery.ron");
const BIOMES: &str = include_str!("../../../data/world/maps/biome_table.ron");

/// The error of a file of one biome's `grass`.
fn refused(grass: &str) -> GreeneryError {
    let text = format!("(format: 1, biomes: {{\"fen\": ({grass})}}, overlays: {{}})");
    parse_greenery(&text).unwrap_err()
}

#[test]
fn the_shipped_file_reads_and_the_valley_is_the_lushest() {
    let greenery = parse_greenery(FILE).unwrap();
    let table = BiomeTable::from_text(BIOMES).unwrap();
    assert_eq!(greenery.biome_problems(&table), Vec::<String>::new());
    let thick = |key: &str| greenery.biomes[key].blades * greenery.biomes[key].cover;
    for key in greenery
        .biomes
        .keys()
        .filter(|key| *key != "yhlgrym_valley")
    {
        assert!(thick("yhlgrym_valley") > thick(key), "{key}");
    }
}

#[test]
fn a_file_out_of_range_is_refused() {
    let key = || "fen".to_string();
    let rest = "cover: 50, colours: [\"Grass Mid\"]";
    assert_eq!(
        refused(&format!("blades: 41, height_cm: (10, 20), {rest}")),
        GreeneryError::Blades(key())
    );
    assert_eq!(
        refused(&format!("blades: 4, height_cm: (20, 10), {rest}")),
        GreeneryError::Height(key())
    );
    assert_eq!(
        refused("blades: 4, height_cm: (10, 20), cover: 0, colours: [\"Grass Mid\"]"),
        GreeneryError::Cover(key())
    );
    assert_eq!(
        refused("blades: 4, height_cm: (10, 20), cover: 50, colours: []"),
        GreeneryError::NoColours(key())
    );
    let text = FILE.replacen("\"yhlgrym_valley\"", "\"yhlgrym_vale\"", 1);
    let table = BiomeTable::from_text(BIOMES).unwrap();
    let problems = parse_greenery(&text).unwrap().biome_problems(&table);
    assert_eq!(problems, ["no biome is called \"yhlgrym_vale\""]);
}
