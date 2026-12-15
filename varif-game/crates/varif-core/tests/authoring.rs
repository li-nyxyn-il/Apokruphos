//! The authoring document and its edits: what the world editor changes,
//! and how every change is put back exactly (design, "Undo and redo as a
//! command stack").

use std::path::Path;
use varif_core::{
    read_people_dir, AuthoringDoc, Distance, EditError, EditOp, History, ListOp, Place, PlaceKind,
    Region, RegionId, Rng, RoadData, Site, SiteKind,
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
        county: None,
        temple: None,
        sites: Vec::new(),
        unconnected: true,
        elevation: None,
        notes: String::new(),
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

/// Moves Sthepenhall's spot on the map to `to`, from wherever it is.
fn nudge(doc: &AuthoringDoc, to: (i32, i32)) -> EditOp {
    EditOp::Layout {
        place: "sthepenhall".into(),
        before: doc.layout.get("sthepenhall").copied(),
        after: Some(to),
    }
}

#[test]
fn undo_and_redo_walk_the_states_back_and_forth() {
    let mut doc = real();
    let mut history = History::new();
    let mut states = vec![doc.clone()];
    for to in [(1, 1), (2, 2), (3, 3)] {
        let op = nudge(&doc, to);
        history.apply(&mut doc, op).unwrap();
        states.push(doc.clone());
    }
    for state in states[..3].iter().rev() {
        assert_eq!(history.undo(&mut doc), Ok(true));
        assert_eq!(doc, *state);
    }
    assert_eq!(history.undo(&mut doc), Ok(false));
    assert!(!history.can_undo() && history.can_redo());
    for state in &states[1..] {
        assert_eq!(history.redo(&mut doc), Ok(true));
        assert_eq!(doc, *state);
    }
    assert_eq!(history.redo(&mut doc), Ok(false));
    assert!(history.can_undo() && !history.can_redo());
}

#[test]
fn a_new_edit_clears_what_could_be_redone() {
    let mut doc = real();
    let mut history = History::new();
    {
        let op = nudge(&doc, (1, 1));
        history.apply(&mut doc, op)
    }
    .unwrap();
    history.undo(&mut doc).unwrap();
    assert!(history.can_redo());
    {
        let op = nudge(&doc, (2, 2));
        history.apply(&mut doc, op)
    }
    .unwrap();
    assert!(!history.can_redo());
}

#[test]
fn a_drag_in_an_open_group_is_one_undo_step() {
    let mut doc = real();
    let start = doc.clone();
    let mut history = History::new();
    history.open_group();
    for step in 1..=5 {
        {
            let op = nudge(&doc, (step, step));
            history.apply(&mut doc, op)
        }
        .unwrap();
    }
    history.close_group();
    let dragged = doc.clone();
    assert_eq!(doc.layout["sthepenhall"], (5, 5));

    assert_eq!(history.undo(&mut doc), Ok(true));
    assert_eq!(doc, start);
    assert!(!history.can_undo());
    assert_eq!(history.redo(&mut doc), Ok(true));
    assert_eq!(doc, dragged);
}

#[test]
fn an_empty_group_records_nothing() {
    let mut history = History::new();
    history.open_group();
    history.close_group();
    assert!(!history.can_undo());
}

#[test]
fn undo_closes_a_group_still_open() {
    let mut doc = real();
    let start = doc.clone();
    let mut history = History::new();
    history.open_group();
    {
        let op = nudge(&doc, (1, 1));
        history.apply(&mut doc, op)
    }
    .unwrap();
    {
        let op = nudge(&doc, (2, 2));
        history.apply(&mut doc, op)
    }
    .unwrap();
    assert_eq!(history.undo(&mut doc), Ok(true));
    assert_eq!(doc, start);
}

#[test]
fn a_refused_edit_is_not_recorded() {
    let mut doc = real();
    let mut history = History::new();
    let stale = EditOp::Layout {
        place: "sthepenhall".into(),
        before: None,
        after: Some((1, 1)),
    };
    assert_eq!(history.apply(&mut doc, stale), Err(EditError::Stale));
    assert!(!history.can_undo());
}

#[test]
fn undo_after_the_document_changed_behind_its_back_is_refused() {
    let mut doc = real();
    let mut history = History::new();
    {
        let op = nudge(&doc, (1, 1));
        history.apply(&mut doc, op)
    }
    .unwrap();
    // Changed outside the history.
    doc.layout.insert("sthepenhall".into(), (9, 9));
    let changed = doc.clone();
    assert_eq!(history.undo(&mut doc), Err(EditError::Stale));
    assert_eq!(doc, changed);
    assert!(history.can_undo(), "the step is kept to try again");
}

// The property test: a long random run of edits, undone, gives back the
// original document (roadmap step 20, done when). The runs are seeded with
// the core's own generator, so a failure names a seed that repeats it.

/// A number below `n`.
fn below(rng: &mut Rng, n: usize) -> usize {
    (rng.next_u64() % n as u64) as usize
}

/// A fresh name, so inserted rows differ from each other.
fn fresh(count: &mut u32, prefix: &str) -> String {
    *count += 1;
    format!("{prefix}{count}")
}

/// A random edit to one ordered table, made against `list` as it is now.
fn list_op<T: Clone>(
    rng: &mut Rng,
    list: &[T],
    new: impl FnOnce(&mut Rng) -> T,
    change: impl FnOnce(&mut Rng, &T) -> T,
) -> ListOp<T> {
    let choice = if list.is_empty() { 0 } else { below(rng, 3) };
    match choice {
        0 => ListOp::Insert {
            index: below(rng, list.len() + 1),
            item: new(rng),
        },
        1 => {
            let index = below(rng, list.len());
            ListOp::Remove {
                index,
                item: list[index].clone(),
            }
        }
        _ => {
            let index = below(rng, list.len());
            ListOp::Set {
                index,
                before: list[index].clone(),
                after: change(rng, &list[index]),
            }
        }
    }
}

/// A random edit of any kind but a group, made against `doc` as it is now.
/// `base` is the original document, for whole files to put back.
fn random_edit(doc: &AuthoringDoc, base: &AuthoringDoc, rng: &mut Rng, count: &mut u32) -> EditOp {
    let places = &doc.world.places;
    let some_place_key = |rng: &mut Rng| match places.len() {
        0 => "nowhere".to_string(),
        len => places[below(rng, len)].key.clone(),
    };
    match below(rng, 9) {
        0 => {
            let key = fresh(count, "place");
            let regions = doc.world.regions.clone();
            EditOp::Places(list_op(
                rng,
                places,
                |rng| Place {
                    region: (!regions.is_empty())
                        .then(|| regions[below(rng, regions.len())].key.clone()),
                    ..place(&key)
                },
                |rng, before| Place {
                    name: format!("{} {}", before.name, below(rng, 100)),
                    unconnected: !before.unconnected,
                    ..before.clone()
                },
            ))
        }
        1 if !places.is_empty() => {
            let at = below(rng, places.len());
            let key = fresh(count, "site");
            let faced = some_place_key(rng);
            EditOp::Sites {
                place: at,
                op: list_op(
                    rng,
                    &places[at].sites,
                    |_| site(&key),
                    |_, before| {
                        let mut after = before.clone();
                        after.faces.push(faced);
                        after
                    },
                ),
            }
        }
        2 => {
            let (from, to) = (some_place_key(rng), some_place_key(rng));
            EditOp::Roads(list_op(
                rng,
                &doc.world.roads,
                |rng| RoadData {
                    from,
                    to,
                    leagues: Distance::from_walk_minutes(1 + below(rng, 600) as u32),
                    encounter_chance: below(rng, 101) as u32,
                    crossings: Vec::new(),
                    notes: String::new(),
                    shape: Vec::new(),
                },
                |rng, before| RoadData {
                    encounter_chance: below(rng, 101) as u32,
                    ..before.clone()
                },
            ))
        }
        3 => {
            let key = fresh(count, "region");
            EditOp::Regions(list_op(
                rng,
                &doc.world.regions,
                |_| Region {
                    key: RegionId::new(key.clone()),
                    name: key.clone(),
                    notes: String::new(),
                    latitude_mdeg: None,
                    sun_colour: None,
                    climate: None,
                },
                |rng, before| Region {
                    notes: format!("note {}", below(rng, 1000)),
                    ..before.clone()
                },
            ))
        }
        4 if !base.world.towns.is_empty() => {
            let template = base.world.towns[below(rng, base.world.towns.len())].clone();
            EditOp::Towns(list_op(
                rng,
                &doc.world.towns,
                |rng| {
                    let mut town = template;
                    town.origin.1 += below(rng, 50) as i32;
                    town
                },
                |rng, before| {
                    let mut after = before.clone();
                    after.origin.0 += 1 + below(rng, 9) as i32;
                    after
                },
            ))
        }
        5 => {
            let mut after = doc.world.start.clone();
            after.seed = rng.next_u64();
            after.hour = below(rng, 24) as u32;
            EditOp::Start {
                before: doc.world.start.clone(),
                after,
            }
        }
        6 => {
            let place = if below(rng, 4) == 0 {
                fresh(count, "spot")
            } else {
                some_place_key(rng)
            };
            let after =
                (below(rng, 3) != 0).then(|| (below(rng, 3000) as i32, below(rng, 2000) as i32));
            EditOp::Layout {
                before: doc.layout.get(&place).copied(),
                place,
                after,
            }
        }
        7 => {
            let keys: Vec<&String> = doc.people.keys().collect();
            let key = if keys.is_empty() || below(rng, 4) == 0 {
                fresh(count, "person")
            } else {
                keys[below(rng, keys.len())].clone()
            };
            let template = base
                .people
                .values()
                .next()
                .expect("the data has people files");
            let after = (below(rng, 4) != 0).then(|| {
                let mut file = doc.people.get(&key).unwrap_or(template).clone();
                file.key = key.clone();
                file.title = format!("title {}", below(rng, 1000));
                file
            });
            EditOp::Person {
                before: doc.people.get(&key).cloned(),
                key,
                after,
            }
        }
        _ => {
            let after = (below(rng, 5) != 0).then(|| {
                let mut file = doc
                    .factions
                    .clone()
                    .or(base.factions.clone())
                    .expect("the data has factions");
                file.default_hostility = below(rng, 101) as u32;
                file
            });
            EditOp::Factions {
                before: doc.factions.clone(),
                after,
            }
        }
    }
}

/// A random edit, sometimes a group of two to four made one after another.
fn random_op(doc: &AuthoringDoc, base: &AuthoringDoc, rng: &mut Rng, count: &mut u32) -> EditOp {
    if below(rng, 8) != 0 {
        return random_edit(doc, base, rng, count);
    }
    let mut scratch = doc.clone();
    let ops = (0..2 + below(rng, 3))
        .map(|_| {
            let op = random_edit(&scratch, base, rng, count);
            scratch
                .apply(&op)
                .expect("a random edit fits the document it was made for");
            op
        })
        .collect();
    EditOp::Group(ops)
}

#[test]
fn a_long_random_run_of_edits_undoes_to_the_original() {
    let original = real();
    for seed in 0..20 {
        let mut rng = Rng::new(seed);
        let mut count = 0;
        let mut doc = original.clone();
        let mut history = History::new();
        // The document after each step that can be undone, and after each
        // step undone that can be redone.
        let mut states = vec![doc.clone()];
        let mut redone: Vec<AuthoringDoc> = Vec::new();
        for _ in 0..400 {
            match below(&mut rng, 12) {
                0 => {
                    if history.undo(&mut doc).unwrap() {
                        redone.push(states.pop().unwrap());
                    }
                    assert_eq!(&doc, states.last().unwrap(), "seed {seed}: undo");
                }
                1 => {
                    if history.redo(&mut doc).unwrap() {
                        states.push(redone.pop().unwrap());
                    }
                    assert_eq!(&doc, states.last().unwrap(), "seed {seed}: redo");
                }
                2 => {
                    // A drag: several edits in an open group, one step.
                    history.open_group();
                    for _ in 0..2 + below(&mut rng, 4) {
                        let op = random_edit(&doc, &original, &mut rng, &mut count);
                        history.apply(&mut doc, op).unwrap();
                    }
                    history.close_group();
                    states.push(doc.clone());
                    redone.clear();
                }
                _ => {
                    let op = random_op(&doc, &original, &mut rng, &mut count);
                    history.apply(&mut doc, op).unwrap();
                    states.push(doc.clone());
                    redone.clear();
                }
            }
        }
        // Redoing everything goes past where the run stopped to the furthest
        // step not since replaced: the first state on the redo stack.
        let furthest = redone.first().unwrap_or(&doc).clone();
        let mut undone = 0;
        while history.undo(&mut doc).unwrap() {
            undone += 1;
        }
        assert_eq!(doc, original, "seed {seed}: undoing everything");
        assert_eq!(undone, states.len() - 1, "seed {seed}");
        assert!(undone > 150, "seed {seed}: only {undone} steps");
        while history.redo(&mut doc).unwrap() {}
        assert_eq!(doc, furthest, "seed {seed}: redoing everything");
    }
}
