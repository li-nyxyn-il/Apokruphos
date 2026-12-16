//! The world file: reading, checking and writing the world file (`data/world`) with the
//! loader's own rules, so an editor and the game cannot disagree.

use std::path::Path;
use varif_core::{
    check_world_file, load_world, load_world_with, parse_world_file, read_people_dir,
    world_file_text, DataError, WorldFile,
};

mod common;
use common::FIRST_LEG;
const FACTIONS: &str = include_str!("../../../data/factions.ron");

fn people() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/people");
    read_people_dir(&dir).expect("the people folder should be readable")
}

/// The world file reads back what it writes, writing a written file gives
/// the same bytes, and the written file loads to the same world.
#[test]
fn the_world_file_reads_back_what_it_writes() {
    let file = parse_world_file(FIRST_LEG).expect("the world file should parse");
    let written = world_file_text(&file);
    let again = parse_world_file(&written).expect("the written file should parse");
    assert_eq!(again, file);
    assert_eq!(world_file_text(&again), written);
    let original = load_world_with(FIRST_LEG, Some(FACTIONS), &people()).unwrap();
    let from_written = load_world_with(&written, Some(FACTIONS), &people()).unwrap();
    assert_eq!(from_written, original);
}

#[test]
fn the_real_data_passes_the_check() {
    let file = parse_world_file(FIRST_LEG).unwrap();
    assert_eq!(check_world_file(&file, Some(FACTIONS), &people()), Ok(()));
}

/// The check refuses a road to itself and an unknown start place with the
/// same error as the loader; unreadable text is a parse error.
#[test]
fn the_check_refuses_what_the_loader_does() {
    let road_to_itself = |file: &mut WorldFile| {
        let mut road = file.roads[0].clone();
        road.to = road.from.clone();
        file.roads.push(road);
    };
    let unknown_start = |file: &mut WorldFile| file.start.party_at = "nowhere".to_string();
    // Each case: its name, the change to the file and a test of the error.
    type Case<'a> = (&'a str, &'a dyn Fn(&mut WorldFile), fn(&DataError) -> bool);
    let cases: [Case; 2] = [
        ("road to itself", &road_to_itself, |e| {
            matches!(e, DataError::RoadToItself(_))
        }),
        ("unknown start place", &unknown_start, |e| {
            *e == DataError::UnknownPlace {
                key: "nowhere".to_string(),
                used_by: "the start".to_string(),
            }
        }),
    ];
    for (name, change, expected) in cases {
        let mut file = parse_world_file(FIRST_LEG).unwrap();
        change(&mut file);
        let from_check = check_world_file(&file, None, &[]).unwrap_err();
        let from_loader = load_world(&world_file_text(&file)).unwrap_err();
        assert!(expected(&from_check), "{name}: {from_check:?}");
        assert_eq!(from_check, from_loader, "{name}");
    }
    let error = parse_world_file("(start: oops").unwrap_err();
    assert!(matches!(error, DataError::Parse(_)));
}

/// Notes on a place and a road are written and read back, and a place or
/// road with no notes writes none.
#[test]
fn notes_on_a_place_and_a_road_are_written_and_read_back() {
    let mut file = parse_world_file(FIRST_LEG).unwrap();
    file.places[0].notes = "Burned by Felydian.\nNot yet restored.".to_string();
    file.roads[0].notes = "The road up the canyon of the Yhl.".to_string();
    let written = world_file_text(&file);
    let again = parse_world_file(&written).unwrap();
    assert_eq!(again.places[0].notes, file.places[0].notes);
    assert_eq!(again.roads[0].notes, file.roads[0].notes);
    assert!(load_world_with(&written, Some(FACTIONS), &people()).is_ok());

    for place in &mut file.places {
        place.notes.clear();
    }
    for road in &mut file.roads {
        road.notes.clear();
    }
    let places = ron::to_string(&file.places).unwrap();
    let roads = ron::to_string(&file.roads).unwrap();
    assert!(!places.contains("notes") && !roads.contains("notes"));
}
