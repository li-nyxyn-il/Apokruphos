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

/// The first span of the courier (the first person whose schedule walks a
/// road): the person's key and the span.
fn courier_leg(file: &mut WorldFile) -> (String, &mut varif_core::SpanData) {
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
    (key, leg)
}

fn courier_name(file: &WorldFile, key: &str) -> String {
    file.people
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .name
        .clone()
}

/// Breaks one rule in a world file and gives the error it should be refused
/// with.
type Spoil = fn(&mut WorldFile) -> DataError;

/// Makes one doubtful change to a world file and gives the warning it should
/// raise.
type Doubt = fn(&mut WorldFile) -> DataWarning;

// ---- Errors ----

/// Each broken rule is refused with its own error: an encounter chance over
/// a hundred, a bad place or site key, and a travel span that does not
/// follow a real road, is not in the place it walks to, or names a site.
/// (A road of no leagues is in `distance.rs`.)
#[test]
fn a_world_file_that_breaks_a_rule_is_refused() {
    for bad in ["Lone-Keep", "lone keep", "lone_keep", ""] {
        let mut file = file();
        file.places.push(lone_place(bad));
        assert_eq!(
            check_world_file(&file, None, &[]),
            Err(DataError::BadPlaceKey(bad.to_string())),
            "{bad:?}"
        );
    }

    let cases: [(&str, Spoil); 5] = [
        ("an encounter chance over a hundred", |file| {
            file.roads[0].encounter_chance = 101;
            let RoadData { from, to, .. } = file.roads[0].clone();
            DataError::BadEncounterChance {
                from,
                to,
                chance: 101,
            }
        }),
        ("a site key with a capital", |file| {
            let yhlgrym = file.places.iter_mut().find(|p| p.key == "yhlgrym").unwrap();
            yhlgrym.sites[1].key = "Krypt".to_string();
            DataError::BadSiteKey {
                place: "yhlgrym".to_string(),
                site: "Krypt".to_string(),
            }
        }),
        ("a travel span off any road", |file| {
            // There is no road straight from Sthepenhall to Atzhaim.
            let (key, leg) = courier_leg(file);
            leg.road_from = Some("sthepenhall".to_string());
            leg.road_to = Some("atzhaim".to_string());
            leg.place = "atzhaim".to_string();
            leg.site = None;
            DataError::NoRoadForLeg {
                person: courier_name(file, &key),
                from: "sthepenhall".to_string(),
                to: "atzhaim".to_string(),
            }
        }),
        ("a travel span in the road's start", |file| {
            // The span names the road's start as its place, not its
            // destination.
            let (key, leg) = courier_leg(file);
            leg.place = leg.road_from.clone().unwrap();
            leg.site = None;
            DataError::LegNotToPlace {
                person: courier_name(file, &key),
            }
        }),
        ("a travel span that names a site", |file| {
            let (key, leg) = courier_leg(file);
            let place = leg.place.clone();
            let site = file
                .places
                .iter()
                .find(|p| p.key == place)
                .and_then(|p| p.sites.first())
                .map(|s| s.key.clone())
                .unwrap();
            courier_leg(file).1.site = Some(site);
            DataError::SiteOnTheRoad {
                person: courier_name(file, &key),
            }
        }),
    ];
    for (case, spoil) in cases {
        let mut file = file();
        let error = spoil(&mut file);
        assert_eq!(check_world_file(&file, None, &[]), Err(error), "{case}");
    }
}

// ---- Warnings ----

/// A place no road reaches, a gate that faces a place with no road here, and
/// a post that disagrees with the schedule are each a warning. A place marked
/// unconnected is not warned about.
#[test]
fn doubtful_data_is_a_warning() {
    let cases: [(&str, Doubt); 3] = [
        ("a place no road reaches", |file| {
            file.places.push(lone_place("lone-keep"));
            DataWarning::Unreachable {
                place: "lone-keep".to_string(),
            }
        }),
        ("a gate facing a place with no road here", |file| {
            // Made here so the check does not depend on whatever the live
            // world still happens to warn about. There is no road straight
            // from Sthepenhall.
            let atzhaim = file.places.iter_mut().find(|p| p.key == "atzhaim").unwrap();
            atzhaim.sites.push(Site {
                key: "east-gate".to_string(),
                name: "East Gate".to_string(),
                kind: SiteKind::Gate,
                faces: vec!["sthepenhall".to_string()],
            });
            DataWarning::GateFacesNoRoad {
                place: "atzhaim".to_string(),
                gate: "east-gate".to_string(),
                faces: "sthepenhall".to_string(),
            }
        }),
        ("a post that disagrees with the schedule", |file| {
            let person = file
                .people
                .iter_mut()
                .find(|p| {
                    !p.in_party
                        && !p.schedule.spans.is_empty()
                        && p.schedule.spans[0].site.is_some()
                })
                .unwrap();
            let key = person.key.clone();
            // Stand them somewhere their schedule never puts them at the
            // start.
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
            DataWarning::PostDiffersFromSchedule { person: key }
        }),
    ];
    for (case, doubt) in cases {
        let mut file = file();
        let warning = doubt(&mut file);
        assert!(
            world_warnings(&world_of(&file)).contains(&warning),
            "{case}"
        );
    }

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
fn every_place_has_a_spot_on_the_map() {
    let world = load_world(FIRST_LEG).unwrap();
    let warnings = map_layout_warnings(&world, LAYOUT, 2770, 2316).unwrap();
    assert_eq!(warnings, Vec::new());
}

/// A place missing from the layout or off the map is a warning, and a layout
/// that cannot be read is an error.
#[test]
fn a_bad_map_layout_is_reported() {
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
    assert!(matches!(
        map_layout_warnings(&world, "{ oops", 2770, 2316),
        Err(DataError::LayoutParse(_))
    ));
}
