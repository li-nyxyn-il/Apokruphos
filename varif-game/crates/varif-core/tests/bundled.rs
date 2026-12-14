//! The built-in people and quest files are the files in `data/`.
#![cfg(feature = "bundled")]

use std::path::Path;
use varif_core::{bundled, read_people_dir, read_quests_dir};

fn data(folder: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data")
        .join(folder)
}

#[test]
fn the_built_in_people_are_the_people_folder() {
    let mut on_disk = read_people_dir(&data("people")).unwrap();
    on_disk.sort();
    assert!(!on_disk.is_empty());
    assert_eq!(bundled::people(), on_disk);
}

#[test]
fn the_built_in_quests_are_the_quests_folder() {
    let mut on_disk = read_quests_dir(&data("quests")).unwrap();
    on_disk.sort();
    assert_eq!(bundled::quests(), on_disk);
}
