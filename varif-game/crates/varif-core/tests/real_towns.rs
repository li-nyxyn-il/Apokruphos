//! The real town layouts of `data/world/towns.ron`. `check-data` checks that
//! they join their roads on the real ground. The other tests play on small
//! towns of their own (`fixtures/small_towns.ron`).

mod common;
use std::collections::BTreeSet;
use std::path::Path;
use varif_core::{load_world, read_world_dir, Command, TownCell, World};

fn real_world() -> World {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/world");
    load_world(&read_world_dir(&dir).unwrap()).unwrap()
}

/// Each town is as big as Casimir asked, its buildings are named for it, and
/// its party can walk from the gate to every site.
#[test]
fn the_towns_are_at_true_scale_and_every_building_is_labelled() {
    let world = real_world();
    // The town, how many metres across and deep, and its buildings besides
    // its houses.
    let towns = [
        (
            "sthepenhall",
            (880, 736),
            ["inn", "palace", "stables", "warehouse"].as_slice(),
        ),
        (
            "yhlgrym",
            (1320, 1320),
            &["court", "hall", "inn", "krypt", "palace", "stables"],
        ),
    ];
    for (key, (across, deep), landmarks) in towns {
        let place = world.place(world.find_place(key).unwrap()).unwrap();
        let grid = place.grid.as_ref().unwrap();
        assert_eq!(
            (grid.width() * 2, grid.depth() * 2),
            (across, deep),
            "{key}"
        );
        let mut seen = BTreeSet::new();
        for y in 0..grid.depth() {
            for x in 0..grid.width() {
                if let Some(mark) = grid.building_at(x, y) {
                    assert_eq!(grid.cell(x, y), Some(TownCell::Blocked));
                    seen.insert(grid.buildings[&mark].label.clone());
                }
            }
        }
        let landmarks = landmarks.iter().chain(&["house"]);
        let named: BTreeSet<String> = landmarks.map(|l| format!("{} {l}", place.name)).collect();
        assert_eq!(seen, named, "{key}");
        let gate = place.site_cell(place.gate_for(None).unwrap()).unwrap();
        for site in &place.sites {
            let cell = grid.site_cell(&site.key).unwrap();
            assert!(grid.path(gate, cell).is_some(), "{key}: {}", site.name);
        }
    }
}

/// A save from before a town was repainted loads into today's: the party
/// stands at the site it was at, or else at the gate.
#[test]
fn an_old_save_stands_in_the_repainted_town() {
    let today = real_world();
    for (cell, site) in [((8, 4), "market"), ((3, 6), "gate")] {
        let mut old = load_world(common::FIRST_LEG).unwrap();
        old.apply(Command::MoveTo { cell }).unwrap();
        assert!(old.take_towns_of(&today));
        let place = old.place(old.party_at).unwrap();
        let now = today.place(today.party_at).unwrap();
        assert_eq!((&place.grid, &place.sites), (&now.grid, &now.sites));
        assert_eq!(old.party_site, place.find_site(site), "{site}");
        assert_eq!(old.party_cell(), now.grid.as_ref().unwrap().site_cell(site));
        assert!(!old.take_towns_of(&today), "it is up to date");
    }
}
