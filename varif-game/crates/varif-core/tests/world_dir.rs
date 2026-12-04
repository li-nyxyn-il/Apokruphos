//! The world data split into files in `data/world`, joined back into one
//! world file at run time (`read_world_dir`) or at compile time
//! (`world_text!`, for the web build and the tests).

use std::path::{Path, PathBuf};
use varif_core::{
    check_world_file, parse_world_file, read_people_dir, read_world_dir, read_world_text,
    save_world_dir, world_part_texts, world_text_from_parts, WORLD_FILES,
};

const FACTIONS: &str = include_str!("../../../data/factions.ron");

mod common;
use common::FIRST_LEG as EMBEDDED;

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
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
    assert_eq!(
        from_file,
        std::fs::read_to_string(data().join("factions.ron")).unwrap()
    );
}

/// A copy of `data/world` in a fresh temporary folder named after `name`.
fn world_copy(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("varif-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for file in WORLD_FILES {
        std::fs::copy(data().join("world").join(file), dir.join(file)).unwrap();
    }
    dir
}

fn on_disk(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file)).unwrap()
}

#[test]
fn the_part_texts_join_back_into_the_same_world() {
    let file = parse_world_file(EMBEDDED).unwrap();
    let parts = world_part_texts(&file);
    let part = |name: &str| {
        parts
            .iter()
            .find(|(file, _)| *file == name)
            .map(|(_, text)| text.clone())
            .unwrap_or_else(|| on_disk(&data().join("world"), name))
    };
    let joined = world_text_from_parts(
        &part("start.ron"),
        &part("regions.ron"),
        &part("places.ron"),
        &part("roads.ron"),
        &part("cast.ron"),
        &part("dialogue.ron"),
        &part("towns.ron"),
    );
    assert_eq!(parse_world_file(&joined).unwrap(), file);
}

#[test]
fn notes_are_written_plainly_and_read_back_exactly() {
    let mut file = parse_world_file(EMBEDDED).unwrap();
    let notes = "Hylhaim-Shentzli's road.\n\"Quoted\", a back\\slash and ' alone.";
    file.roads[0].notes = notes.to_string();
    let roads = world_part_texts(&file)
        .into_iter()
        .find(|(name, _)| *name == "roads.ron")
        .unwrap()
        .1;
    assert!(roads.contains("Hylhaim-Shentzli's road."), "{roads}");
    let back: Vec<varif_core::RoadData> = ron::from_str(&roads).unwrap();
    assert_eq!(back[0].notes, notes);
}

/// Saving from the world forms must not reformat the data: every file they
/// write is already exactly as they write it, below its opening comments.
/// Comments on single entries live in their `notes`, where the forms show
/// and keep them.
#[test]
fn the_edited_files_are_as_the_forms_write_them() {
    let dir = data().join("world");
    let file = parse_world_file(&read_world_dir(&dir).unwrap()).unwrap();
    for (name, body) in world_part_texts(&file) {
        let text = on_disk(&dir, name).replace("\r\n", "\n");
        let header_lines = text
            .lines()
            .take_while(|line| line.trim().is_empty() || line.trim().starts_with("//"))
            .count();
        let below: String = text.split_inclusive('\n').skip(header_lines).collect();
        assert_eq!(below, body, "{name} is not as the world forms write it");
    }
}

#[test]
fn saving_writes_only_the_parts_that_changed_and_keeps_their_headers() {
    let dir = world_copy("save-parts");
    let before = parse_world_file(&read_world_dir(&dir).unwrap()).unwrap();
    let mut after = before.clone();
    let mut place = after.places[1].clone();
    place.key = "new-keep".to_string();
    place.name = "New Keep".to_string();
    place.notes = "Added in the editor.".to_string();
    after.places.push(place);
    let mut road = after.roads[0].clone();
    road.to = "new-keep".to_string();
    road.notes = "A new road.".to_string();
    after.roads.push(road);
    let regions_before = on_disk(&dir, "regions.ron");
    let places_header: String = on_disk(&dir, "places.ron")
        .lines()
        .take_while(|line| line.starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");

    let written = save_world_dir(&dir, &before, &after).unwrap();

    let again = parse_world_file(&read_world_dir(&dir).unwrap()).unwrap();
    let places_after = on_disk(&dir, "places.ron").replace("\r\n", "\n");
    let regions_after = on_disk(&dir, "regions.ron");
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(written, vec!["places.ron", "roads.ron"]);
    assert_eq!(again, after);
    assert!(!places_header.is_empty());
    assert!(places_after.starts_with(&places_header), "{places_after}");
    assert_eq!(regions_before, regions_after);
}

#[test]
fn saving_writes_a_changed_town_grid_and_keeps_its_header() {
    let dir = world_copy("save-town");
    let before = parse_world_file(&read_world_dir(&dir).unwrap()).unwrap();
    let mut after = before.clone();
    let town = &mut after.towns[0];
    let row = town.walkable[1].clone();
    town.walkable[1] = format!("#{}", &row[1..]);
    town.notes = "Painted in the editor.".to_string();
    let header: String = on_disk(&dir, "towns.ron")
        .replace("\r\n", "\n")
        .lines()
        .take_while(|line| line.starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");

    let written = save_world_dir(&dir, &before, &after).unwrap();

    let again = parse_world_file(&read_world_dir(&dir).unwrap()).unwrap();
    let towns = on_disk(&dir, "towns.ron").replace("\r\n", "\n");
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(written, vec!["towns.ron"]);
    assert_eq!(again, after);
    assert!(!header.is_empty());
    assert!(towns.starts_with(&header), "{towns}");
}

#[test]
fn saving_an_unchanged_world_writes_nothing() {
    let dir = world_copy("save-nothing");
    let before = parse_world_file(&read_world_dir(&dir).unwrap()).unwrap();
    let texts: Vec<String> = WORLD_FILES.iter().map(|f| on_disk(&dir, f)).collect();
    let written = save_world_dir(&dir, &before, &before).unwrap();
    let after: Vec<String> = WORLD_FILES.iter().map(|f| on_disk(&dir, f)).collect();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(written.is_empty());
    assert_eq!(texts, after);
}

#[test]
fn saving_refuses_a_change_to_a_part_it_does_not_write() {
    let dir = world_copy("save-refused");
    let before = parse_world_file(&read_world_dir(&dir).unwrap()).unwrap();
    let mut after = before.clone();
    after.start.hour += 1;
    after.places[0].notes = "Changed too.".to_string();
    let places_before = on_disk(&dir, "places.ron");
    let error = save_world_dir(&dir, &before, &after).unwrap_err();
    let places_after = on_disk(&dir, "places.ron");
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("start"), "{error}");
    assert_eq!(places_before, places_after);
}

#[test]
fn a_missing_part_names_the_file() {
    let dir = std::env::temp_dir().join(format!("varif-world-dir-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("start.ron"), "()").unwrap();
    let error = read_world_dir(&dir).unwrap_err();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert!(error.to_string().contains("regions.ron"), "{error}");
}
