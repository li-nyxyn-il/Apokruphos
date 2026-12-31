//! The people and quest files and the terrain edits, built into the program
//! for front ends that have no files to read (the web build, and the 3D
//! view's built-in ground). Turned on by the `bundled` feature; `build.rs`
//! writes the slices from `data/people`, `data/quests` and
//! `data/world/edits/heights`.

/// Every `data/people/*.ron` file: (file stem, text), sorted by stem.
pub const PEOPLE: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/people.rs"));

/// Every `data/quests/*.ron` file: (file stem, text), sorted by stem.
pub const QUESTS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/quests.rs"));

/// Every `data/world/edits/heights/*.ron` file (roadmap step 67): (file
/// stem, text), sorted by stem. Empty while the world has no terrain edits.
pub const EDITS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/edits.rs"));

/// The overlay map, `data/world/maps/overlay.png`, if the data has one.
pub const OVERLAY: Option<&[u8]> = include!(concat!(env!("OUT_DIR"), "/overlay.rs"));

/// The gorges and buttes, `data/world/maps/landforms.ron`, if the data has
/// them.
pub const LANDFORMS: Option<&str> = include!(concat!(env!("OUT_DIR"), "/landforms.rs"));

/// The height map, `data/world/maps/height.png`, as
/// [`crate::maps::HeightMap::from_packed`] reads it. Only the web build has
/// it, where a third of the PNG's size is worth a longer read; the desktop
/// game embeds the PNG itself.
#[cfg(target_arch = "wasm32")]
pub const PACKED_HEIGHT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/height.packed"));

/// [`EDITS`] as owned pairs, the form [`crate::TerrainEdits::from_files`]
/// takes.
pub fn edits() -> Vec<(String, String)> {
    owned(EDITS)
}

/// [`PEOPLE`] as owned pairs, the form the loaders take.
pub fn people() -> Vec<(String, String)> {
    owned(PEOPLE)
}

/// [`QUESTS`] as owned pairs, the form the loaders take.
pub fn quests() -> Vec<(String, String)> {
    owned(QUESTS)
}

fn owned(files: &[(&str, &str)]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|(key, text)| (key.to_string(), text.to_string()))
        .collect()
}
