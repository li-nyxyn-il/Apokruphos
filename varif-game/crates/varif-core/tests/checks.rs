//! The data checks of the design's section 9: new errors the loader refuses,
//! and warnings it reports without refusing the data.

mod common;
use common::FIRST_LEG;
use varif_core::{
    check_world_file, load_world, map_layout_warnings, parse_world_file, world_file_text,
    world_warnings, DataError, DataWarning, Place, PlaceKind, RoadData, Site, SiteKind, World,
    WorldFile,
};

const LAYOUT: &str = include_str!("../../../data/map_layout.ron");

fn file() -> WorldFile {
    parse_world_file(FIRST_LEG).unwrap()
}

fn world_of(file: &WorldFile) -> World {
    load_world(&world_file_text(file)).unwrap()
}

fn lone_place(key: &str) -> Place {
    Place {
        key: key.to_string(),
        name: "Lone Keep".to_string(),
        kind: PlaceKind::Landmark,
        region: None,
        county: None,
        temple: None,
        sites: Vec::new(),
        unconnected: false,
        elevation: None,
        notes: String::new(),
        grid: None,
    }
}

// ---- Errors ----

#[test]
fn a_road_of_no_leagues_is_refused() {
    let mut file = file();
    file.roads[0].leagues = varif_core::Distance::ZERO;
    let RoadData { from, to, .. } = file.roads[0].clone();
    assert_eq!(
        check_world_file(&file, None, &[]),
        Err(DataError::NoLeagues { from, to })
    );
}

#[test]
fn an_encounter_chance_over_a_hundred_is_refused() {
    let mut file = file();
    file.roads[0].encounter_chance = 101;
    let RoadData { from, to, .. } = file.roads[0].clone();
    assert_eq!(
        check_world_file(&file, None, &[]),
        Err(DataError::BadEncounterChance {
            from,
            to,
            chance: 101
        })
    );
}

#[test]
fn a_place_key_must_be_lower_case_letters_digits_and_dashes() {
    for bad in ["Lone-Keep", "lone keep", "lone_keep", ""] {
        let mut file = file();
        file.places.push(lone_place(bad));
        assert_eq!(
            check_world_file(&file, None, &[]),
            Err(DataError::BadPlaceKey(bad.to_string())),
            "{bad:?}"
        );
    }
}

#[test]
fn a_site_key_follows_the_same_rule() {
    let mut file = file();
    let yhlgrym = file.places.iter_mut().find(|p| p.key == "yhlgrym").unwrap();
    yhlgrym.sites[1].key = "Krypt".to_string();
    assert_eq!(
        check_world_file(&file, None, &[]),
        Err(DataError::BadSiteKey {
            place: "yhlgrym".to_string(),
            site: "Krypt".to_string(),
        })
    );
}

#[test]
fn a_travel_span_must_follow_a_real_road() {
    let mut file = file();
    let courier = file
        .people
        .iter_mut()
        .find(|p| p.schedule.spans.iter().any(|s| s.road_from.is_some()))
        .unwrap();
    let key = courier.key.clone();
    let leg = courier
        .schedule
        .spans
        .iter_mut()
        .find(|s| s.road_from.is_some())
        .unwrap();
    // There is no road straight from Sthepenhall to Atzhaim.
    leg.road_from = Some("sthepenhall".to_string());
    leg.road_to = Some("atzhaim".to_string());
    leg.place = "atzhaim".to_string();
    leg.site = None;
    assert_eq!(
        check_world_file(&file, None, &[]),
        Err(DataError::NoRoadForLeg {
            person: courier_name(&file, &key),
            from: "sthepenhall".to_string(),
            to: "atzhaim".to_string(),
        })
    );
}

#[test]
fn a_travel_span_is_in_the_place_it_walks_to() {
    let mut file = file();
    let courier = file
        .people
        .iter_mut()
        .find(|p| p.schedule.spans.iter().any(|s| s.road_from.is_some()))
        .unwrap();
    let key = courier.key.clone();
    let leg = courier
        .schedule
        .spans
        .iter_mut()
        .find(|s| s.road_from.is_some())
        .unwrap();
    // The span names the road's start as its place, not its destination.
    leg.place = leg.road_from.clone().unwrap();
    leg.site = None;
    assert_eq!(
        check_world_file(&file, None, &[]),
        Err(DataError::LegNotToPlace {
            person: courier_name(&file, &key),
        })
    );
}

fn courier_name(file: &WorldFile, key: &str) -> String {
    file.people
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .name
        .clone()
}

// ---- Warnings ----

#[test]
fn a_place_no_road_reaches_is_a_warning() {
    let mut file = file();
    file.places.push(lone_place("lone-keep"));
    let warnings = world_warnings(&world_of(&file));
    assert!(warnings.contains(&DataWarning::Unreachable {
        place: "lone-keep".to_string()
    }));
}

#[test]
fn a_place_marked_unconnected_is_not_warned_about() {
    let mut file = file();
    let mut keep = lone_place("lone-keep");
    keep.unconnected = true;
    file.places.push(keep);
    let warnings = world_warnings(&world_of(&file));
    assert!(!warnings
        .iter()
        .any(|w| matches!(w, DataWarning::Unreachable { place } if place == "lone-keep")));
}

#[test]
fn a_gate_that_faces_a_place_with_no_road_here_is_a_warning() {
    let mut file = file();
    // Made here so the check does not depend on whatever the live world still
    // happens to warn about. There is no road straight from Sthepenhall.
    let atzhaim = file.places.iter_mut().find(|p| p.key == "atzhaim").unwrap();
    atzhaim.sites.push(Site {
        key: "east-gate".to_string(),
        name: "East Gate".to_string(),
        kind: SiteKind::Gate,
        faces: vec!["sthepenhall".to_string()],
    });
    let warnings = world_warnings(&world_of(&file));
    assert!(warnings.contains(&DataWarning::GateFacesNoRoad {
        place: "atzhaim".to_string(),
        gate: "east-gate".to_string(),
        faces: "sthepenhall".to_string(),
    }));
}

#[test]
fn a_post_that_disagrees_with_the_schedule_is_a_warning() {
    let mut file = file();
    let person = file
        .people
        .iter_mut()
        .find(|p| !p.in_party && !p.schedule.spans.is_empty() && p.schedule.spans[0].site.is_some())
        .unwrap();
    let key = person.key.clone();
    // Stand them somewhere their schedule never puts them at the start.
    let place = person.at.clone();
    let first_site = person.schedule.spans[0].site.clone().unwrap();
    let elsewhere = file
        .places
        .iter()
        .find(|p| p.key == place)
        .unwrap()
        .sites
        .iter()
        .map(|s| s.key.clone())
        .find(|s| *s != first_site)
        .unwrap();
    let person = file.people.iter_mut().find(|p| p.key == key).unwrap();
    person.site = Some(elsewhere);
    person.schedule.spans.truncate(1);
    let warnings = world_warnings(&world_of(&file));
    assert!(warnings.contains(&DataWarning::PostDiffersFromSchedule { person: key }));
}

#[test]
fn every_place_has_a_spot_on_the_map() {
    let world = load_world(FIRST_LEG).unwrap();
    let warnings = map_layout_warnings(&world, LAYOUT, 2770, 2316).unwrap();
    assert_eq!(warnings, Vec::new());
}

#[test]
fn a_place_missing_from_the_layout_or_off_the_map_is_a_warning() {
    let world = load_world(FIRST_LEG).unwrap();
    let layout = r#"{ "yhlgrym": (5000, 10) }"#;
    let warnings = map_layout_warnings(&world, layout, 2770, 2316).unwrap();
    assert!(warnings.contains(&DataWarning::OffTheMap {
        place: "yhlgrym".to_string(),
        x: 5000,
        y: 10,
    }));
    assert!(warnings.contains(&DataWarning::NoMapPosition {
        place: "atzhaim".to_string()
    }));
}

#[test]
fn an_unreadable_layout_is_an_error() {
    let world = load_world(FIRST_LEG).unwrap();
    assert!(matches!(
        map_layout_warnings(&world, "{ oops", 2770, 2316),
        Err(DataError::LayoutParse(_))
    ));
}

#[test]
fn a_travel_span_names_no_site() {
    let mut file = file();
    let courier = file
        .people
        .iter_mut()
        .find(|p| p.schedule.spans.iter().any(|s| s.road_from.is_some()))
        .unwrap();
    let key = courier.key.clone();
    let leg = courier
        .schedule
        .spans
        .iter_mut()
        .find(|s| s.road_from.is_some())
        .unwrap();
    let place = leg.place.clone();
    let site = file
        .places
        .iter()
        .find(|p| p.key == place)
        .and_then(|p| p.sites.first())
        .map(|s| s.key.clone())
        .unwrap();
    let leg = file
        .people
        .iter_mut()
        .find(|p| p.key == key)
        .unwrap()
        .schedule
        .spans
        .iter_mut()
        .find(|s| s.road_from.is_some())
        .unwrap();
    leg.site = Some(site);
    assert_eq!(
        check_world_file(&file, None, &[]),
        Err(DataError::SiteOnTheRoad {
            person: courier_name(&file, &key),
        })
    );
}
