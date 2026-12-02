//! Where places sit on the strategic map: `map_layout.ron`, which only the
//! front ends read.

mod common;
use common::FIRST_LEG;
use varif_core::layout::{bounds, MapLayout};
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
