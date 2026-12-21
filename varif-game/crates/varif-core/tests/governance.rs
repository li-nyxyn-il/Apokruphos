//! The offices of 192 zdy in the real data: who governs what, from the
//! Khronologies tome, Volumes IV-A and IV-B.

use std::collections::BTreeMap;
use varif_core::{load_world_with, FactionId, FactionKind, RoleId, World};

mod common;

fn world() -> World {
    let factions = include_str!("../../../data/factions.ron");
    load_world_with(common::FIRST_LEG, Some(factions), &common::people()).unwrap()
}

/// The keys of everyone holding `role` in `faction`.
fn holders(world: &World, faction: &FactionId, role: &str) -> Vec<String> {
    world
        .holders(faction, &RoleId::new(role))
        .into_iter()
        .map(|id| world.people[id.index()].key.clone())
        .collect()
}

fn held(world: &World, faction: &str, role: &str) -> Vec<String> {
    holders(world, &FactionId::new(faction), role)
}

/// The factions of one kind that nobody holds `role` in.
fn vacant(world: &World, kind: FactionKind, role: &str) -> Vec<String> {
    world
        .factions
        .iter()
        .filter(|f| f.kind == kind && holders(world, &f.id, role).is_empty())
        .map(|f| f.id.key().to_string())
        .collect()
}

#[test]
fn every_seat_of_the_umbara_is_filled() {
    let world = world();
    let none: Vec<String> = Vec::new();
    use FactionKind::*;
    assert_eq!(vacant(&world, Umbara, "grymsol-elohaim"), none);
    assert_eq!(vacant(&world, Pynumbra, "grymsol-pynumbros"), none);
    assert_eq!(vacant(&world, Province, "governor"), none);
    assert_eq!(vacant(&world, County, "prefect"), none);
    assert_eq!(vacant(&world, County, "magistrate"), none);
    // The tome names no right hand for these.
    assert_eq!(
        vacant(&world, Pynumbra, "right-hand"),
        ["pynumbra-shentzlia", "pynumbra-hylwood"]
    );
    assert_eq!(vacant(&world, Province, "right-hand"), ["province-veras"]);
}

#[test]
fn each_unique_role_has_at_most_one_holder_and_each_senate_seat_one() {
    let world = world();
    let mut voices = 0;
    for faction in &world.factions {
        for role in faction.roles.iter().filter(|r| r.unique) {
            let held = world.holders(&faction.id, &role.key);
            assert!(held.len() <= 1, "{}: {:?}", faction.id.key(), role.key);
            if role.key.key() == "senate-voice" {
                assert_eq!(held.len(), 1, "{}", faction.id.key());
                voices += 1;
            }
        }
    }
    assert_eq!(voices, 10);
}

#[test]
fn offices_go_to_the_people_the_tome_names() {
    let world = world();
    for (faction, role, person) in [
        ("umbara", "umbral-legate", "cassior-vaelen"),
        ("umbara", "imperial-treasurer", "pelorus-penhyla"),
        ("pynumbra-hylwood", "grymsol-pynumbros", "hroldar-vornik"),
        ("pynumbra-krysthishi", "magistrate", "callista-shoals"),
        ("province-haimlohk", "governor", "valerian-reilgyn"),
        ("province-elohias", "governor", "drusus-reilgyn-vane"),
        ("province-sekaentia", "magistrate", "marcus-sekaentia"),
        ("county-atzhaim", "prefect", "morveth"),
        ("county-klate", "prefect", "thandor-field"),
        ("county-yhlvyn", "magistrate", "orric"),
    ] {
        assert_eq!(held(&world, faction, role), [person], "{faction} {role}");
    }
}

#[test]
fn nobody_shares_a_name() {
    let world = world();
    let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
    for person in &world.people {
        if let Some(other) = seen.insert(&person.name, &person.key) {
            panic!("{other} and {} are both {}", person.key, person.name);
        }
    }
}
