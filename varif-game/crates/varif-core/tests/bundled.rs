//! The built-in people and quest files are the files in `data/`.
#![cfg(feature = "bundled")]

use std::path::Path;
use varif_core::{bundled, read_people_dir, read_quests_dir};

fn data(folder: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data")
        .join(folder)
}

/// The built-in people and quests are exactly what the `people` and
/// `quests` folders hold.
#[test]
fn the_built_in_people_and_quests_are_the_data_folders() {
    let mut people = read_people_dir(&data("people")).unwrap();
    people.sort();
    assert!(!people.is_empty());
    assert_eq!(bundled::people(), people);

    let mut quests = read_quests_dir(&data("quests")).unwrap();
    quests.sort();
    assert_eq!(bundled::quests(), quests);
}
