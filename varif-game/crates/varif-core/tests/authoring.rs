//! The authoring document and its edits: what the world editor changes,
//! and how every change is put back exactly (design, "Undo and redo as a
//! command stack").

use std::path::Path;
use varif_core::{
    read_people_dir, AuthoringDoc, EditError, EditOp, ListOp, Place, PlaceKind, RoadData, Site,
    SiteKind,
};

mod common;
use common::FIRST_LEG;
const FACTIONS: &str = include_str!("../../../data/factions.ron");
const LAYOUT: &str = include_str!("../../../data/map_layout.ron");

fn people() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/people");
    read_people_dir(&dir).expect("the people folder should be readable")
}

/// The real data, as the editor opens it.
fn real() -> AuthoringDoc {
    AuthoringDoc::from_texts(FIRST_LEG, &people(), Some(FACTIONS), Some(LAYOUT))
        .expect("the real data reads")
}

fn place(key: &str) -> Place {
    Place {
        key: key.to_string(),
        name: format!("Place {key}"),
        kind: PlaceKind::Landmark,
        region: None,
        temple: None,
        sites: Vec::new(),
        unconnected: true,
        grid: None,
    }
}

fn site(key: &str) -> Site {
    Site {
        key: key.to_string(),
        name: format!("Site {key}"),
        kind: SiteKind::Inn,
        faces: Vec::new(),
    }
}

/// Applies `op`, checks it changed the document, then applies its inverse
/// and checks the document is back as it was.
fn round_trip(doc: &mut AuthoringDoc, op: EditOp) {
    let before = doc.clone();
    doc.apply(&op).expect("the edit applies");
    assert_ne!(*doc, before, "{op:?} changed nothing");
    assert_eq!(op.inverse().inverse(), op);
    doc.apply(&op.inverse()).expect("its inverse applies");
    assert_eq!(*doc, before, "the inverse of {op:?} did not put it back");
}

#[test]
fn the_real_data_reads_into_a_document() {
    let doc = real();
    assert!(doc.world.places.iter().any(|p| p.key == "yhlgrym"));
    assert!(!doc.world.roads.is_empty());
    assert!(!doc.world.regions.is_empty());
    assert!(!doc.world.towns.is_empty());
    assert!(doc.people.contains_key("donold"));
    assert_eq!(doc.people.len(), people().len());
    assert!(doc
        .factions
        .as_ref()
        .is_some_and(|f| !f.factions.is_empty()));
    assert!(doc.layout.contains_key("sthepenhall"));
}

#[test]
fn a_people_file_whose_name_is_not_its_key_is_refused() {
    let mut files = people();
    files[0].0 = "someone-else".to_string();
    assert!(AuthoringDoc::from_texts(FIRST_LEG, &files, Some(FACTIONS), Some(LAYOUT)).is_err());
}

#[test]
fn every_kind_of_edit_is_put_back_by_its_inverse() {
    let mut doc = real();
    let yhlgrym = doc
        .world
        .places
        .iter()
        .position(|p| p.key == "yhlgrym")
        .unwrap();
    let first_place = doc.world.places[0].clone();
    let mut renamed = first_place.clone();
    renamed.name = "Elsewhere".to_string();

    round_trip(
        &mut doc,
        EditOp::Places(ListOp::Insert {
            index: 1,
            item: place("new"),
        }),
    );
    round_trip(
        &mut doc,
        EditOp::Places(ListOp::Remove {
            index: 0,
            item: first_place.clone(),
        }),
    );
    round_trip(
        &mut doc,
        EditOp::Places(ListOp::Set {
            index: 0,
            before: first_place,
            after: renamed,
        }),
    );

    let first_site = doc.world.places[yhlgrym].sites[0].clone();
    let mut moved_site = first_site.clone();
    moved_site.name = "Old Gate".to_string();
    round_trip(
        &mut doc,
        EditOp::Sites {
            place: yhlgrym,
            op: ListOp::Insert {
                index: 0,
                item: site("well"),
            },
        },
    );
    round_trip(
        &mut doc,
        EditOp::Sites {
            place: yhlgrym,
            op: ListOp::Remove {
                index: 0,
                item: first_site.clone(),
            },
        },
    );
    round_trip(
        &mut doc,
        EditOp::Sites {
            place: yhlgrym,
            op: ListOp::Set {
                index: 0,
                before: first_site,
                after: moved_site,
            },
        },
    );

    let road = doc.world.roads[0].clone();
    let longer = RoadData {
        encounter_chance: road.encounter_chance + 1,
        ..road.clone()
    };
    round_trip(
        &mut doc,
        EditOp::Roads(ListOp::Remove {
            index: 0,
            item: road.clone(),
        }),
    );
    round_trip(
        &mut doc,
        EditOp::Roads(ListOp::Set {
            index: 0,
            before: road.clone(),
            after: longer,
        }),
    );
    let len = doc.world.roads.len();
    round_trip(
        &mut doc,
        EditOp::Roads(ListOp::Insert {
            index: len,
            item: road,
        }),
    );

    let region = doc.world.regions[0].clone();
    let mut noted = region.clone();
    noted.notes = "Edited".to_string();
    round_trip(
        &mut doc,
        EditOp::Regions(ListOp::Remove {
            index: 0,
            item: region.clone(),
        }),
    );
    round_trip(
        &mut doc,
        EditOp::Regions(ListOp::Set {
            index: 0,
            before: region,
            after: noted,
        }),
    );

    let town = doc.world.towns[0].clone();
    let mut shifted = town.clone();
    shifted.origin.0 += 3;
    round_trip(
        &mut doc,
        EditOp::Towns(ListOp::Remove {
            index: 0,
            item: town.clone(),
        }),
    );
    round_trip(
        &mut doc,
        EditOp::Towns(ListOp::Set {
            index: 0,
            before: town,
            after: shifted,
        }),
    );

    let start = doc.world.start.clone();
    let mut later = start.clone();
    later.seed += 1;
    round_trip(
        &mut doc,
        EditOp::Start {
            before: start,
            after: later,
        },
    );

    let spot = doc.layout.get("sthepenhall").copied();
    round_trip(
        &mut doc,
        EditOp::Layout {
            place: "sthepenhall".into(),
            before: spot,
            after: Some((1, 2)),
        },
    );
    round_trip(
        &mut doc,
        EditOp::Layout {
            place: "sthepenhall".into(),
            before: spot,
            after: None,
        },
    );
    round_trip(
        &mut doc,
        EditOp::Layout {
            place: "nowhere".into(),
            before: None,
            after: Some((5, 5)),
        },
    );

    let donold = doc.people.get("donold").cloned();
    let mut changed = donold.clone().unwrap();
    changed.title = "The Unifier".to_string();
    round_trip(
        &mut doc,
        EditOp::Person {
            key: "donold".into(),
            before: donold.clone(),
            after: Some(changed.clone()),
        },
    );
    round_trip(
        &mut doc,
        EditOp::Person {
            key: "donold".into(),
            before: donold,
            after: None,
        },
    );
    let mut newcomer = changed;
    newcomer.key = "newcomer".to_string();
    round_trip(
        &mut doc,
        EditOp::Person {
            key: "newcomer".into(),
            before: None,
            after: Some(newcomer),
        },
    );

    let factions = doc.factions.clone();
    let mut softer = factions.clone().unwrap();
    softer.default_hostility += 1;
    round_trip(
        &mut doc,
        EditOp::Factions {
            before: factions.clone(),
            after: Some(softer),
        },
    );
    round_trip(
        &mut doc,
        EditOp::Factions {
            before: factions,
            after: None,
        },
    );

    round_trip(
        &mut doc,
        EditOp::Group(vec![
            EditOp::Places(ListOp::Insert {
                index: 0,
                item: place("a"),
            }),
            EditOp::Places(ListOp::Insert {
                index: 0,
                item: place("b"),
            }),
            EditOp::Layout {
                place: "a".into(),
                before: None,
                after: Some((3, 4)),
            },
        ]),
    );
}

/// Applies `op`, expecting it refused with `error` and the document untouched.
fn refused(doc: &mut AuthoringDoc, op: EditOp, error: EditError) {
    let before = doc.clone();
    assert_eq!(doc.apply(&op), Err(error), "{op:?}");
    assert_eq!(*doc, before, "a refused {op:?} changed the document");
}

#[test]
fn an_edit_made_against_another_state_is_refused_and_changes_nothing() {
    let mut doc = real();
    let len = doc.world.places.len();
    let first = doc.world.places[0].clone();
    let second = doc.world.places[1].clone();

    refused(
        &mut doc,
        EditOp::Places(ListOp::Insert {
            index: len + 1,
            item: place("x"),
        }),
        EditError::OutOfRange {
            index: len + 1,
            len,
        },
    );
    refused(
        &mut doc,
        EditOp::Places(ListOp::Remove {
            index: len,
            item: first.clone(),
        }),
        EditError::OutOfRange { index: len, len },
    );
    refused(
        &mut doc,
        EditOp::Places(ListOp::Remove {
            index: 0,
            item: second.clone(),
        }),
        EditError::Stale,
    );
    refused(
        &mut doc,
        EditOp::Places(ListOp::Set {
            index: 0,
            before: second,
            after: first.clone(),
        }),
        EditError::Stale,
    );
    refused(
        &mut doc,
        EditOp::Sites {
            place: len,
            op: ListOp::Insert {
                index: 0,
                item: site("x"),
            },
        },
        EditError::OutOfRange { index: len, len },
    );

    let start = doc.world.start.clone();
    let mut wrong = start.clone();
    wrong.seed += 7;
    refused(
        &mut doc,
        EditOp::Start {
            before: wrong,
            after: start,
        },
        EditError::Stale,
    );
    refused(
        &mut doc,
        EditOp::Layout {
            place: "sthepenhall".into(),
            before: None,
            after: Some((0, 0)),
        },
        EditError::Stale,
    );
    let donold = doc.people.get("donold").cloned();
    let mut nobody = donold.clone().unwrap();
    nobody.key = "nobody".to_string();
    refused(
        &mut doc,
        EditOp::Person {
            key: "nobody".into(),
            before: Some(nobody),
            after: None,
        },
        EditError::Stale,
    );

    let mut mislabelled = donold.clone().unwrap();
    mislabelled.key = "someone-else".to_string();
    refused(
        &mut doc,
        EditOp::Person {
            key: "donold".into(),
            before: donold,
            after: Some(mislabelled),
        },
        EditError::KeyMismatch,
    );
    refused(
        &mut doc,
        EditOp::Factions {
            before: None,
            after: None,
        },
        EditError::Stale,
    );
}

#[test]
fn a_group_with_a_refused_edit_changes_nothing() {
    let mut doc = real();
    let first = doc.world.places[0].clone();
    refused(
        &mut doc,
        EditOp::Group(vec![
            EditOp::Places(ListOp::Insert {
                index: 0,
                item: place("a"),
            }),
            EditOp::Layout {
                place: "a".into(),
                before: None,
                after: Some((3, 4)),
            },
            // `first` is at index 1 now, so this is stale.
            EditOp::Places(ListOp::Remove {
                index: 0,
                item: first,
            }),
        ]),
        EditError::Stale,
    );
}
