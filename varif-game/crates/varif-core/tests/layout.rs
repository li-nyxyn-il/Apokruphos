//! Where places sit on the strategic map: `map_layout.ron`, which only the
//! front ends read.

// The layout is drawn, never ruled on, so measuring it with floats is fine.
#![allow(clippy::disallowed_methods)]

mod common;
use common::FIRST_LEG;
use std::collections::BTreeMap;
use varif_core::layout::{bounds, layout_file_text, MapLayout};
use varif_core::{load_world, World};

const LAYOUT: &str = include_str!("../../../data/map_layout.ron");

fn world() -> World {
    load_world(FIRST_LEG).unwrap()
}

fn spot(world: &World, layout: &MapLayout, key: &str) -> (f32, f32) {
    let index = world.find_place(key).unwrap().index();
    layout.positions(world)[index]
}

#[test]
fn a_place_in_the_file_is_where_the_file_says() {
    let world = world();
    let layout = MapLayout::from_text(LAYOUT).unwrap();
    assert!(layout.has("yhlgrym"));
    assert_eq!(spot(&world, &layout, "yhlgrym"), (1226.0, 1161.0));
    assert_eq!(layout.positions(&world).len(), world.places.len());
}

#[test]
fn a_place_left_out_goes_beside_a_neighbour_as_far_as_its_road_is_long() {
    let world = world();
    let without: String = LAYOUT
        .lines()
        .filter(|line| !line.contains("\"yhlgrym\""))
        .collect::<Vec<_>>()
        .join("\n");
    let layout = MapLayout::from_text(&without).unwrap();
    assert!(!layout.has("yhlgrym"));

    let spots = layout.positions(&world);
    let yhlgrym = world.find_place("yhlgrym").unwrap();
    let at = spots[yhlgrym.index()];

    // Map pixels per league, measured on the roads with both ends in the
    // file.
    let (mut pixels, mut leagues) = (0.0, 0.0);
    for road in &world.roads {
        let (a, b) = (&world.places[road.a.index()], &world.places[road.b.index()]);
        if layout.has(&a.key) && layout.has(&b.key) {
            let (a, b) = (spots[road.a.index()], spots[road.b.index()]);
            pixels += (a.0 - b.0).hypot(a.1 - b.1);
            leagues += road.length.leagues() as f32;
        }
    }
    let per_league = pixels / leagues;

    let beside_one = world.neighbours(yhlgrym).into_iter().any(|(other, road)| {
        let other = spots[other.index()];
        let apart = (at.0 - other.0).hypot(at.1 - other.1);
        let expected = road.length.leagues() as f32 * per_league;
        (apart - expected).abs() < 0.01 * expected
    });
    assert!(beside_one, "{at:?}");
    assert_eq!(layout.positions(&world), layout.positions(&world));
}

#[test]
fn with_no_layout_every_place_is_lined_up_in_one_row() {
    let world = world();
    let spots = MapLayout::default().positions(&world);
    assert_eq!(spots.len(), world.places.len());
    assert!(spots.iter().all(|spot| spot.1 == spots[0].1));
}

#[test]
fn bounds_hold_every_spot() {
    assert_eq!(bounds(&[]), None);
    assert_eq!(
        bounds(&[(3.0, 4.0), (-1.0, 9.0), (2.0, 0.0)]),
        Some(((-1.0, 0.0), (3.0, 9.0)))
    );
}

#[test]
fn a_missing_layout_file_is_an_empty_layout() {
    let layout = MapLayout::read(std::path::Path::new("no/such/map_layout.ron")).unwrap();
    assert!(!layout.has("yhlgrym"));
}

// ---- Writing the layout file (the editor's map tools) ----

fn entries(text: &str) -> BTreeMap<String, (i32, i32)> {
    ron::from_str(text).unwrap()
}

#[test]
fn an_unchanged_layout_writes_the_file_back_as_it_was() {
    let layout = entries(LAYOUT);
    assert_eq!(
        layout_file_text(LAYOUT, &layout),
        LAYOUT.replace("\r\n", "\n")
    );
}

#[test]
fn a_moved_place_keeps_its_line_and_its_comments() {
    let mut layout = entries(LAYOUT);
    layout.insert("atzhaim".to_string(), (1400, 1060));
    let text = layout_file_text(LAYOUT, &layout);
    assert_eq!(entries(&text), layout);
    assert!(text.contains("    // \"Atzchaim Hall\" on the map.\n    \"atzhaim\": (1400, 1060),\n"));
    assert!(text.contains("// ASSUMPTION: Yhlgrym has no name on the map."));
    // Only that line changed.
    let changed = LAYOUT
        .replace("\r\n", "\n")
        .lines()
        .zip(text.lines())
        .filter(|(old, new)| old != new)
        .count();
    assert_eq!(changed, 1);
}

#[test]
fn a_removed_place_takes_the_comments_just_above_it() {
    let mut layout = entries(LAYOUT);
    layout.remove("atzhaim");
    let text = layout_file_text(LAYOUT, &layout);
    assert_eq!(entries(&text), layout);
    assert!(!text.contains("Atzchaim Hall"));
    assert!(text.contains("\"heedhaim\": (1461, 1042),\n    \"atzch-midili\""));
    assert!(text.starts_with("// Where each place sits on the map"));
}

#[test]
fn a_new_place_goes_before_the_closing_brace() {
    let mut layout = entries(LAYOUT);
    layout.insert("new-keep".to_string(), (1300, 1200));
    layout.insert("another".to_string(), (10, 20));
    let text = layout_file_text(LAYOUT, &layout);
    assert_eq!(entries(&text), layout);
    assert!(
        text.ends_with("    \"another\": (10, 20),\n    \"new-keep\": (1300, 1200),\n}\n"),
        "{text}"
    );
}

#[test]
fn a_layout_with_no_file_yet_is_written_whole() {
    let mut layout = BTreeMap::new();
    layout.insert("falls".to_string(), (1, 2));
    let text = layout_file_text("", &layout);
    assert_eq!(text, "{\n    \"falls\": (1, 2),\n}\n");
    assert_eq!(entries(&text), layout);
}

#[test]
fn a_layout_made_from_entries_lays_out_as_the_file_does() {
    let world = world();
    let from_text = MapLayout::from_text(LAYOUT).unwrap();
    let from_entries = MapLayout::new(entries(LAYOUT));
    assert_eq!(from_entries.positions(&world), from_text.positions(&world));
}
