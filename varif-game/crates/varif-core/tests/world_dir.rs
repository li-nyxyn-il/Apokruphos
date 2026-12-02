//! The world data split into files in `data/world`, joined back into one
//! world file at run time (`read_world_dir`) or at compile time
//! (`world_text!`, for the web build and the tests).

use std::path::{Path, PathBuf};
use varif_core::{
    check_world_file, parse_world_file, read_people_dir, read_world_dir, read_world_text,
    world_text,
};

const FACTIONS: &str = include_str!("../../../data/factions.ron");
const OLD_FILE: &str = include_str!("../../../data/first_leg.ron");

const EMBEDDED: &str = world_text!(
    include_str!("../../../data/world/start.ron"),
    include_str!("../../../data/world/places.ron"),
    include_str!("../../../data/world/roads.ron"),
    include_str!("../../../data/world/cast.ron"),
    include_str!("../../../data/world/dialogue.ron"),
);

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

#[test]
fn the_split_files_hold_exactly_the_old_file() {
    let joined = read_world_dir(&data().join("world")).unwrap();
    assert_eq!(
        parse_world_file(&joined).unwrap(),
        parse_world_file(OLD_FILE).unwrap()
    );
}

#[test]
fn compile_time_and_run_time_joins_give_the_same_text() {
    let joined = read_world_dir(&data().join("world")).unwrap();
    assert_eq!(joined, EMBEDDED.replace("\r\n", "\n"));
}

#[test]
fn the_joined_world_passes_the_check() {
    let file = parse_world_file(EMBEDDED).unwrap();
    let people = read_people_dir(&data().join("people")).unwrap();
    assert_eq!(check_world_file(&file, Some(FACTIONS), &people), Ok(()));
}

#[test]
fn the_comments_survive_the_join() {
    let joined = read_world_dir(&data().join("world")).unwrap();
    assert!(joined.contains("// ASSUMPTION: every encounter chance."));
}

#[test]
fn a_folder_is_joined_and_a_file_is_read_as_it_is() {
    let from_folder = read_world_text(&data().join("world")).unwrap();
    assert_eq!(from_folder, read_world_dir(&data().join("world")).unwrap());
    let from_file = read_world_text(&data().join("factions.ron")).unwrap();
    assert_eq!(from_file, std::fs::read_to_string(data().join("factions.ron")).unwrap());
}

#[test]
fn a_missing_part_names_the_file() {
    let dir = std::env::temp_dir().join(format!("varif-world-dir-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("start.ron"), "()").unwrap();
    let error = read_world_dir(&dir).unwrap_err();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert!(error.to_string().contains("places.ron"), "{error}");
}
