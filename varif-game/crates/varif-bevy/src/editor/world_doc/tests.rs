use super::*;
use crate::editor::logic::{data_copy, TEST_MAIN};
use std::path::PathBuf;
use varif_core::{parse_world_file, read_people_dir, read_world_dir, SpanData};

fn doc() -> WorldDoc {
    WorldDoc::new(parse_world_file(TEST_MAIN).unwrap())
}

fn place_index(doc: &WorldDoc, key: &str) -> usize {
    doc.world()
        .places
        .iter()
        .position(|p| p.key == key)
        .unwrap()
}

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

fn person_at(key: &str, place: &str, site: Option<&str>) -> PersonFile {
    PersonFile {
        key: key.to_string(),
        name: key.to_string(),
        at: place.to_string(),
        site: site.map(str::to_string),
        ..PersonFile::default()
    }
}

#[test]
fn a_new_place_is_added_at_the_end_with_a_free_key_and_undo_takes_it_away() {
    let mut doc = doc();
    let count = doc.world().places.len();
    let near = place_index(&doc, "atzhaim");
    let first = doc.new_place(Some(near));
    let second = doc.new_place(None);
    assert_eq!((first, second), (count, count + 1));
    let places = &doc.world().places;
    assert_eq!(places[first].key, "place");
    assert_eq!(places[second].key, "place-2");
    assert_eq!(places[first].region, places[near].region);
    assert!(places[first].sites.is_empty());
    assert!(doc.is_dirty());
    assert_eq!(doc.undo(), Ok(true));
    assert_eq!(doc.undo(), Ok(true));
    assert_eq!(doc.world().places.len(), count);
    assert!(!doc.is_dirty());
    assert_eq!(doc.redo(), Ok(true));
    assert_eq!(doc.world().places.len(), count + 1);
}

/// A place a road or a person names keeps its key and cannot be
/// deleted, though anything else about it may change; a place nothing
/// names can be rekeyed and deleted.
#[test]
fn a_place_something_names_keeps_its_key_and_cannot_be_deleted() {
    let mut doc = doc();
    let at = place_index(&doc, "yhlgrym");
    let users = doc.place_users("yhlgrym", &[]);
    assert!(
        users
            .iter()
            .any(|u| u.contains("road") && u.contains("falls")),
        "{users:?}"
    );
    let mut renamed = doc.world().places[at].clone();
    renamed.key = "yhlgrym-2".to_string();
    assert!(doc.set_place(at, renamed, &[]).is_err());
    assert!(doc.delete_place(at, &[]).is_err());
    assert_eq!(doc.world().places[at].key, "yhlgrym");
    assert!(!doc.is_dirty());

    // Anything but the key may change.
    let mut changed = doc.world().places[at].clone();
    changed.name = "Yhlgrym the Old".to_string();
    changed.notes = "Renamed in the editor.".to_string();
    assert_eq!(doc.set_place(at, changed.clone(), &[]), Ok(()));
    assert_eq!(doc.world().places[at], changed);

    // A person standing in a place, or passing it on their schedule,
    // names it too.
    let mut walker = person_at("walker", "falls", None);
    walker.schedule.spans.push(SpanData {
        hours: 4,
        place: "heedhaim".to_string(),
        ..SpanData::default()
    });
    let people = [person_at("stander", "hylhaim", None), walker];
    assert!(doc
        .place_users("hylhaim", &people)
        .iter()
        .any(|u| u.contains("stander")));
    assert!(doc
        .place_users("heedhaim", &people)
        .iter()
        .any(|u| u.contains("walker")));

    // A place nothing names can be rekeyed and deleted.
    let at = doc.new_place(None);
    assert!(doc.place_users("place", &[]).is_empty());
    let mut renamed = doc.world().places[at].clone();
    renamed.key = "new-keep".to_string();
    assert_eq!(doc.set_place(at, renamed, &[]), Ok(()));
    assert_eq!(doc.world().places[at].key, "new-keep");
    assert_eq!(doc.delete_place(at, &[]), Ok(()));
    assert!(doc.world().places.iter().all(|p| p.key != "new-keep"));
}

#[test]
fn the_first_site_of_a_place_is_a_gate() {
    let mut doc = doc();
    let at = doc.new_place(None);
    let gate = doc.new_site(at).unwrap();
    let next = doc.new_site(at).unwrap();
    let sites = &doc.world().places[at].sites;
    assert_eq!((gate, next), (0, 1));
    assert_eq!(sites[0].kind, SiteKind::Gate);
    assert_ne!(sites[1].kind, SiteKind::Gate);
    assert_ne!(sites[0].key, sites[1].key);
}

#[test]
fn a_site_a_town_grid_or_a_person_names_is_kept() {
    let mut doc = doc();
    let at = place_index(&doc, "yhlgrym");
    let grid_site = doc.world().towns[0].sites.keys().next().unwrap().clone();
    let town_place = place_index(&doc, &doc.world().towns[0].place.clone());
    let index = doc.world().places[town_place]
        .sites
        .iter()
        .position(|s| s.key == grid_site)
        .unwrap();
    assert!(doc.delete_site(town_place, index, &[]).is_err());

    let inn = doc.world().places[at]
        .sites
        .iter()
        .position(|s| s.key == "inn")
        .unwrap();
    let people = [person_at("keeper", "yhlgrym", Some("inn"))];
    assert!(!doc.site_users(at, "inn", &people).is_empty());
    assert!(doc.delete_site(at, inn, &people).is_err());
    let mut renamed = doc.world().places[at].sites[inn].clone();
    renamed.key = "tavern".to_string();
    assert!(doc.set_site(at, inn, renamed, &people).is_err());
}

#[test]
fn a_new_road_starts_at_the_place_given_and_typing_is_one_undo_step() {
    let mut doc = doc();
    let from = place_index(&doc, "atzhaim");
    let index = doc.new_road(Some(from)).unwrap();
    let road = doc.world().roads[index].clone();
    assert_eq!(road.from, "atzhaim");
    assert_ne!(road.to, road.from);
    assert_eq!(road.leagues, Distance::from_leagues(NEW_ROAD_LEAGUES));
    assert_eq!(road.encounter_chance, NEW_ROAD_ENCOUNTER_CHANCE);

    doc.begin_typing();
    for note in ["A", "A n", "A new road"] {
        let mut typed = doc.world().roads[index].clone();
        typed.notes = note.to_string();
        doc.set_road(index, typed).unwrap();
    }
    doc.end_typing();
    assert_eq!(doc.world().roads[index].notes, "A new road");
    assert_eq!(doc.undo(), Ok(true));
    assert_eq!(doc.world().roads[index], road);
    assert_eq!(doc.undo(), Ok(true));
    assert_eq!(doc.world().roads.len(), index);
    assert_eq!(doc.delete_road(0).map(|_| ()), Ok(()));
}

#[test]
fn a_region_a_place_names_keeps_its_key_and_cannot_be_deleted() {
    let mut doc = doc();
    let at = doc
        .world()
        .regions
        .iter()
        .position(|r| r.key == RegionId::new("shentzlia"))
        .unwrap();
    assert!(doc
        .region_users("shentzlia")
        .iter()
        .any(|u| u.contains("yhlgrym")));
    assert!(doc.delete_region(at).is_err());
    let mut renamed = doc.world().regions[at].clone();
    renamed.key = RegionId::new("valley");
    assert!(doc.set_region(at, renamed).is_err());

    let new = doc.new_region();
    assert_eq!(doc.world().regions[new].key, RegionId::new("region"));
    assert_eq!(doc.delete_region(new), Ok(()));
}

#[test]
fn the_problems_are_the_checks_errors_then_its_warnings() {
    let mut doc = doc();
    let people = read_people_dir(&data().join("people")).unwrap();
    let factions = std::fs::read_to_string(data().join("factions.ron")).unwrap();

    // A place with no road is made here so the warning check does not
    // depend on whatever the live world still happens to warn about.
    let lone = doc.new_place(None);
    let problems = doc.problems(Some(&factions), &people);
    assert!(problems.errors.is_empty(), "{problems:?}");
    assert!(
        problems
            .warnings
            .iter()
            .any(|w| w.contains("\"place\"") && w.contains("no road reaches")),
        "{problems:?}"
    );
    doc.delete_place(lone, &[]).unwrap();

    let index = doc.new_road(Some(0)).unwrap();
    let mut road = doc.world().roads[index].clone();
    road.to = "nowhere".to_string();
    doc.set_road(index, road).unwrap();
    let problems = doc.problems(Some(&factions), &people);
    assert!(
        problems.errors.iter().any(|e| e.contains("nowhere")),
        "{problems:?}"
    );

    let at = doc.new_place(None);
    let mut bad = doc.world().places[at].clone();
    bad.key = "Bad Key".to_string();
    doc.set_place(at, bad, &[]).unwrap();
    let problems = doc.problems(Some(&factions), &people);
    assert!(
        problems.errors.iter().any(|e| e.contains("Bad Key")),
        "{problems:?}"
    );
}

/// Done when (roadmap step 21): a place and a road added in the forms
/// are in the game, with no RON edited by hand. A save is refused while
/// there is an error; then it writes only the changed files of the
/// world folder and leaves nothing unsaved.
#[test]
fn a_place_and_road_added_in_the_forms_load_in_the_game() {
    let dir = data_copy();
    let world_dir = dir.join("world");
    let people = read_people_dir(&dir.join("people")).unwrap();
    let factions = std::fs::read_to_string(dir.join("factions.ron")).unwrap();
    let mut doc = WorldDoc::new(parse_world_file(&read_world_dir(&world_dir).unwrap()).unwrap());
    let at = doc.new_place(Some(0));
    let mut place = doc.world().places[at].clone();
    place.key = "new-keep".to_string();
    place.name = "New Keep".to_string();
    doc.set_place(at, place, &[]).unwrap();
    let road = doc.new_road(Some(at)).unwrap();
    // While the road runs nowhere the save is refused and writes nothing.
    let roads_before = std::fs::read_to_string(world_dir.join("roads.ron")).unwrap();
    let mut nowhere = doc.world().roads[road].clone();
    nowhere.to = "nowhere".to_string();
    doc.set_road(road, nowhere).unwrap();
    assert!(doc
        .save(&world_dir, None, Some(&factions), &people)
        .is_err());
    assert!(doc.is_dirty());
    assert_eq!(
        std::fs::read_to_string(world_dir.join("roads.ron")).unwrap(),
        roads_before
    );
    // The road runs to where a new game starts, so the party can walk it.
    let mut to_start = doc.world().roads[road].clone();
    to_start.to = doc.world().start.party_at.clone();
    doc.set_road(road, to_start).unwrap();
    let written = doc
        .save(&world_dir, None, Some(&factions), &people)
        .unwrap();
    assert_eq!(written, vec!["places.ron", "roads.ron"]);
    assert!(!doc.is_dirty());
    let again = parse_world_file(&read_world_dir(&world_dir).unwrap()).unwrap();
    assert_eq!(&again, doc.world());

    let mut world = crate::load_game_world(world_dir.to_str().unwrap()).unwrap();
    let keep = world
        .find_place("new-keep")
        .expect("the new place is in the game");
    assert_eq!(world.place(keep).unwrap().name, "New Keep");
    let start = world.party_at;
    assert!(world
        .roads
        .iter()
        .any(|r| (r.a, r.b) == (keep, start) || (r.a, r.b) == (start, keep)));
    world
        .apply(varif_core::Command::Travel {
            to: keep,
            time: varif_core::GameMinutes::from_hours(24),
        })
        .expect("the party can set out on the new road");
}

// ---- The map layout (step 22) ----

const LAYOUT: &str = include_str!("../../../../../data/map_layout.ron");

fn doc_with_layout() -> WorldDoc {
    WorldDoc::with_layout(parse_world_file(TEST_MAIN).unwrap(), LAYOUT).unwrap()
}

#[test]
fn a_renamed_place_keeps_its_spot_and_a_deleted_one_loses_it() {
    let mut doc = doc_with_layout();
    let at = doc.new_place(None);
    doc.set_layout("place", Some((10, 20))).unwrap();
    let mut renamed = doc.world().places[at].clone();
    renamed.key = "new-keep".to_string();
    doc.set_place(at, renamed, &[]).unwrap();
    assert_eq!(doc.layout().get("new-keep"), Some(&(10, 20)));
    assert_eq!(doc.layout().get("place"), None);

    // The rename and the move of its spot undo as one step.
    assert_eq!(doc.undo(), Ok(true));
    assert_eq!(doc.world().places[at].key, "place");
    assert_eq!(doc.layout().get("place"), Some(&(10, 20)));
    assert_eq!(doc.redo(), Ok(true));

    doc.delete_place(at, &[]).unwrap();
    assert_eq!(doc.layout().get("new-keep"), None);
    assert_eq!(doc.undo(), Ok(true));
    assert_eq!(doc.layout().get("new-keep"), Some(&(10, 20)));
}

#[test]
fn a_road_drawn_between_two_places_has_the_length_given() {
    let mut doc = doc_with_layout();
    let a = place_index(&doc, "coplahaim");
    let b = place_index(&doc, "khoratzh");
    let index = doc
        .new_road_between(a, b, Distance::from_leagues(37))
        .unwrap();
    let road = &doc.world().roads[index];
    assert_eq!(
        (road.from.as_str(), road.to.as_str()),
        ("coplahaim", "khoratzh")
    );
    assert_eq!(road.leagues, Distance::from_leagues(37));
    assert_eq!(road.encounter_chance, NEW_ROAD_ENCOUNTER_CHANCE);
    assert!(doc
        .new_road_between(a, a, Distance::from_leagues(1))
        .is_err());
}

#[test]
fn a_place_with_no_spot_is_a_warning_when_there_is_a_layout() {
    let mut doc = doc_with_layout();
    doc.new_place(Some(0));
    doc.new_road(Some(doc.world().places.len() - 1)).unwrap();
    let problems = data_problems(&doc);
    assert!(
        problems
            .warnings
            .iter()
            .any(|w| w.contains("\"place\"") && w.contains("no position")),
        "{problems:?}"
    );
    doc.set_layout("place", Some((1300, 1200))).unwrap();
    let problems = data_problems(&doc);
    assert!(
        !problems.warnings.iter().any(|w| w.contains("\"place\"")),
        "{problems:?}"
    );
}

#[test]
fn a_save_writes_the_layout_beside_the_world_folder_keeping_its_comments() {
    let dir = data_copy();
    let world_dir = dir.join("world");
    let people = read_people_dir(&dir.join("people")).unwrap();
    let factions = std::fs::read_to_string(dir.join("factions.ron")).unwrap();
    let text = std::fs::read_to_string(dir.join("map_layout.ron")).unwrap();
    let world = parse_world_file(&read_world_dir(&world_dir).unwrap()).unwrap();
    let mut doc = WorldDoc::with_layout(world, &text).unwrap();
    doc.set_layout("atzhaim", Some((1400, 1060))).unwrap();
    let written = doc
        .save(&world_dir, None, Some(&factions), &people)
        .unwrap();
    assert_eq!(written, vec!["map_layout.ron"]);
    assert!(!doc.is_dirty());
    let saved = std::fs::read_to_string(dir.join("map_layout.ron")).unwrap();
    assert!(saved.contains("Atzchaim Hall"));
    let layout = varif_core::layout::MapLayout::read(&dir.join("map_layout.ron")).unwrap();
    let world = crate::load_game_world(world_dir.to_str().unwrap()).unwrap();
    let atzhaim = world.find_place("atzhaim").unwrap().index();
    assert_eq!(layout.positions(&world)[atzhaim], (1400.0, 1060.0));
}

// ---- Town grids (step 24) ----

fn data_problems(doc: &WorldDoc) -> WorldProblems {
    let people = read_people_dir(&data().join("people")).unwrap();
    let factions = std::fs::read_to_string(data().join("factions.ron")).unwrap();
    doc.problems(Some(&factions), &people)
}

#[test]
fn a_new_town_grid_is_blank_loads_and_undoes() {
    let mut doc = doc_with_layout();
    let at = place_index(&doc, "atzhaim");
    assert_eq!(doc.town_of("atzhaim"), None);
    let town = doc.new_town(at).unwrap();
    let grid = &doc.world().towns[town];
    assert_eq!(grid.place, "atzhaim");
    assert_eq!(grid.origin, (1386 * 744, 1054 * 744));
    assert_eq!(doc.town_of("atzhaim"), Some(town));
    let problems = data_problems(&doc);
    assert!(problems.errors.is_empty(), "{problems:?}");

    assert!(doc.new_town(at).is_err(), "one grid a place");
    let siteless = place_index(&doc, "falls");
    assert!(doc.new_town(siteless).is_err());

    assert_eq!(doc.undo(), Ok(true));
    assert_eq!(doc.town_of("atzhaim"), None);
    assert!(!doc.is_dirty());
}

#[test]
fn a_site_added_to_a_gridded_place_stands_on_a_free_cell() {
    let mut doc = doc_with_layout();
    let at = place_index(&doc, "sthepenhall");
    let town = doc.town_of("sthepenhall").unwrap();
    let site = doc.new_site(at).unwrap();
    let key = doc.world().places[at].sites[site].key.clone();
    let cell = doc.world().towns[town].site_cell(&key).expect("placed");
    assert!(doc.world().towns[town].walkable(cell.0, cell.1));
    let problems = data_problems(&doc);
    assert!(problems.errors.is_empty(), "{problems:?}");
    // The site and its cell undo together.
    assert_eq!(doc.undo(), Ok(true));
    assert!(!doc.is_dirty());
}

#[test]
fn a_painted_grid_is_one_edit_and_a_deleted_one_comes_back() {
    let mut doc = doc_with_layout();
    let town = doc.town_of("yhlgrym").unwrap();
    let before = doc.world().towns[town].clone();
    let mut after = before.clone();
    after.notes = "Laid out by Casimir.".to_string();
    doc.set_town(town, after.clone()).unwrap();
    assert_eq!(doc.world().towns[town], after);
    doc.delete_town(town).unwrap();
    assert_eq!(doc.town_of("yhlgrym"), None);
    assert_eq!(doc.undo(), Ok(true));
    assert_eq!(doc.undo(), Ok(true));
    assert_eq!(doc.world().towns[town], before);
}
