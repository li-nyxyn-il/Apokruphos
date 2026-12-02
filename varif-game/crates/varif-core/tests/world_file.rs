//! The world file: reading, checking and writing `first_leg.ron` with the
//! loader's own rules, so an editor and the game cannot disagree.

use std::path::Path;
use varif_core::{
    check_world_file, load_world, load_world_with, parse_world_file, read_people_dir,
    world_file_text, DataError,
};

const FIRST_LEG: &str = include_str!("../../../data/first_leg.ron");
const FACTIONS: &str = include_str!("../../../data/factions.ron");

fn people() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/people");
    read_people_dir(&dir).expect("the people folder should be readable")
}

#[test]
fn the_world_file_reads_back_what_it_writes() {
    let file = parse_world_file(FIRST_LEG).expect("first_leg.ron should parse");
    let written = world_file_text(&file);
    let again = parse_world_file(&written).expect("the written file should parse");
    assert_eq!(again, file);
}

#[test]
fn writing_a_written_file_gives_the_same_bytes() {
    let written = world_file_text(&parse_world_file(FIRST_LEG).unwrap());
    let rewritten = world_file_text(&parse_world_file(&written).unwrap());
    assert_eq!(rewritten, written);
}

#[test]
fn the_written_file_loads_to_the_same_world() {
    let written = world_file_text(&parse_world_file(FIRST_LEG).unwrap());
    let original = load_world_with(FIRST_LEG, Some(FACTIONS), &people()).unwrap();
    let from_written = load_world_with(&written, Some(FACTIONS), &people()).unwrap();
    assert_eq!(from_written, original);
}

#[test]
fn the_real_data_passes_the_check() {
    let file = parse_world_file(FIRST_LEG).unwrap();
    assert_eq!(check_world_file(&file, Some(FACTIONS), &people()), Ok(()));
}

#[test]
fn the_check_refuses_a_road_to_itself_as_the_loader_does() {
    let mut file = parse_world_file(FIRST_LEG).unwrap();
    let mut road = file.roads[0].clone();
    road.to = road.from.clone();
    file.roads.push(road);
    let from_check = check_world_file(&file, None, &[]).unwrap_err();
    let from_loader = load_world(&world_file_text(&file)).unwrap_err();
    assert!(matches!(from_check, DataError::RoadToItself(_)));
    assert_eq!(from_check, from_loader);
}

#[test]
fn the_check_refuses_an_unknown_start_place_as_the_loader_does() {
    let mut file = parse_world_file(FIRST_LEG).unwrap();
    file.start.party_at = "nowhere".to_string();
    let from_check = check_world_file(&file, None, &[]).unwrap_err();
    let from_loader = load_world(&world_file_text(&file)).unwrap_err();
    assert_eq!(
        from_check,
        DataError::UnknownPlace {
            key: "nowhere".to_string(),
            used_by: "the start".to_string(),
        }
    );
    assert_eq!(from_check, from_loader);
}

#[test]
fn unreadable_text_is_a_parse_error() {
    let error = parse_world_file("(start: oops").unwrap_err();
    assert!(matches!(error, DataError::Parse(_)));
}
