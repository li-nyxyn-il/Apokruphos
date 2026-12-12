//! Road shapes (C2 step 28): the shape field in the world data, its checks,
//! and finding a shape on the strategic map image or the terrain maps.

mod common;
use common::FIRST_LEG;
use std::path::{Path, PathBuf};
use varif_core::road_shape::{shape_cells, simplify};
use varif_core::{
    check_world_file, draft_on_terrain, map_cell_centre, parse_world_file, road_shape_warnings,
    shape_distance, shape_strays, trace_drawn_road, world_part_texts, DataError, DataWarning,
    Distance, MapCell, RoadData, StrategicImage, WorldFile, WorldMaps, CELLS_PER_MAP_CELL,
    SLICE_ROADS,
};

const LAYOUT: &str = include_str!("../../../data/map_layout.ron");

fn file() -> WorldFile {
    parse_world_file(FIRST_LEG).unwrap()
}

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

fn cells(points: &[(i32, i32)]) -> Vec<MapCell> {
    points.iter().map(|&(x, y)| MapCell::new(x, y)).collect()
}

/// A plain field of land with dark strokes painted on it.
fn image(width: u32, height: u32, strokes: &[(i32, i32)]) -> StrategicImage {
    let mut brightness = vec![185u8; width as usize * height as usize];
    for &(x, y) in strokes {
        brightness[y as usize * width as usize + x as usize] = 60;
    }
    StrategicImage::from_brightness(width, height, brightness)
}

// ---- The data ----

#[test]
fn the_slice_roads_have_shapes_from_place_to_place() {
    let file = file();
    for (from, to) in SLICE_ROADS {
        let road = file
            .roads
            .iter()
            .find(|r| r.from == from && r.to == to)
            .unwrap_or_else(|| panic!("no road from {from} to {to}"));
        assert!(road.shape.len() >= 2, "{from} to {to} has no shape");
    }
    let warnings = road_shape_warnings(&file.roads, Some(LAYOUT)).unwrap();
    assert!(
        !warnings
            .iter()
            .any(|w| matches!(w, DataWarning::ShapeEndOffItsPlace { .. })),
        "{warnings:?}"
    );
}

#[test]
fn a_road_with_no_shape_still_loads_and_writes_no_shape() {
    let file = file();
    let road = file.roads.iter().find(|r| r.shape.is_empty()).unwrap();
    let text = world_part_texts(&file)[2].1.clone();
    let line = format!("(from: \"{}\", to: \"{}\"", road.from, road.to);
    let written = text.lines().find(|l| l.contains(&line)).unwrap();
    assert!(!written.contains("shape"), "{written}");
}

#[test]
fn a_shape_writes_each_point_on_its_own_line_and_reads_back() {
    let mut file = file();
    file.roads[0].shape = vec![(10, 20), (30, 40), (50, 60)];
    let parts = world_part_texts(&file);
    let roads = &parts[2].1;
    assert!(roads.contains("        shape: [\n            (10, 20),\n            (30, 40),\n            (50, 60),\n        ],"), "{roads}");
    let back: Vec<RoadData> = ron::Options::default()
        .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
        .from_str(roads)
        .unwrap();
    assert_eq!(back, file.roads);
}

#[test]
fn a_shape_of_one_point_is_refused() {
    let mut file = file();
    file.roads[0].shape = vec![(10, 20)];
    let (from, to) = (file.roads[0].from.clone(), file.roads[0].to.clone());
    let refused = check_world_file(&file, None, &[]);
    assert!(
        matches!(&refused, Err(DataError::BadRoadShape { from: f, to: t, .. }) if *f == from && *t == to),
        "{refused:?}"
    );
}

#[test]
fn a_shape_off_the_map_is_refused() {
    let mut file = file();
    file.roads[0].shape = vec![(10, 20), (2770, 20)];
    let refused = check_world_file(&file, None, &[]).unwrap_err();
    assert!(
        refused.to_string().contains("(2770, 20), off the map"),
        "{refused}"
    );
}

// ---- Lengths and their check ----

#[test]
fn a_shape_is_measured_in_world_cells_between_map_cell_centres() {
    let across = [(0, 0), (100, 0)];
    assert_eq!(shape_cells(&across), 100 * CELLS_PER_MAP_CELL as u64);
    // 74,400 cells at 40 a walk-minute: 1,860 minutes, 31 leagues.
    assert_eq!(shape_distance(&across), Distance::from_leagues(31));
    // A 3-4-5 corner: 5 map cells along the slant.
    assert_eq!(
        shape_cells(&[(0, 0), (3, 4)]),
        5 * CELLS_PER_MAP_CELL as u64
    );
    assert_eq!(shape_cells(&[(7, 7)]), 0);
}

#[test]
fn a_shape_strays_past_a_quarter_either_way() {
    let shape = [(0, 0), (100, 0)]; // 31 leagues
    assert!(!shape_strays(&shape, Distance::from_leagues(31)));
    // 31 is 24% over 25 and 24% under 41: not yet.
    assert!(!shape_strays(&shape, Distance::from_leagues(25)));
    assert!(!shape_strays(&shape, Distance::from_leagues(41)));
    // 31 is 29% over 24 and 26% under 42.
    assert!(shape_strays(&shape, Distance::from_leagues(24)));
    assert!(shape_strays(&shape, Distance::from_leagues(42)));
}

#[test]
fn check_data_warns_on_a_long_shape_and_an_end_off_its_place() {
    let mut file = file();
    let road = file
        .roads
        .iter_mut()
        .find(|r| r.from == "falls" && r.to == "yhlgrym")
        .unwrap();
    // The falls (1192, 1205) to Yhlgrym (1226, 1161) by way of a long loop.
    road.shape = vec![(1192, 1205), (1300, 1205), (1226, 1161)];
    let warnings = road_shape_warnings(&file.roads, Some(LAYOUT)).unwrap();
    assert!(warnings.iter().any(|w| matches!(
        w,
        DataWarning::ShapeLengthDiffers { from, to, leagues_minutes: 900, .. }
            if from == "falls" && to == "yhlgrym"
    )));
    road_end_moved(&mut file);
    let warnings = road_shape_warnings(&file.roads, Some(LAYOUT)).unwrap();
    let off: Vec<_> = warnings
        .iter()
        .filter(|w| matches!(w, DataWarning::ShapeEndOffItsPlace { .. }))
        .collect();
    assert_eq!(off.len(), 1, "{warnings:?}");
    assert_eq!(
        off[0].to_string(),
        "the shape of the road from \"falls\" to \"yhlgrym\" ends at (1227, 1161), but the map layout puts \"yhlgrym\" at (1226, 1161)"
    );
    // With no layout, only the lengths are checked.
    let warnings = road_shape_warnings(&file.roads, None).unwrap();
    assert!(warnings
        .iter()
        .all(|w| matches!(w, DataWarning::ShapeLengthDiffers { .. })));
}

fn road_end_moved(file: &mut WorldFile) {
    let road = file
        .roads
        .iter_mut()
        .find(|r| r.from == "falls" && r.to == "yhlgrym")
        .unwrap();
    road.shape = vec![(1192, 1205), (1227, 1161)];
}

// ---- Simplifying ----

#[test]
fn simplifying_a_straight_run_keeps_only_its_ends() {
    let run: Vec<MapCell> = (0..20).map(|x| MapCell::new(x, 5)).collect();
    assert_eq!(simplify(&run, 1), cells(&[(0, 5), (19, 5)]));
}

#[test]
fn simplifying_keeps_a_corner() {
    let mut path: Vec<MapCell> = (0..=10).map(|x| MapCell::new(x, 0)).collect();
    path.extend((1..=10).map(|y| MapCell::new(10, y)));
    assert_eq!(simplify(&path, 1), cells(&[(0, 0), (10, 0), (10, 10)]));
}

#[test]
fn simplifying_a_staircase_gives_its_slant() {
    let mut path = vec![MapCell::new(0, 0)];
    for i in 1..=10 {
        path.push(MapCell::new(i, i - 1));
        path.push(MapCell::new(i, i));
    }
    assert_eq!(simplify(&path, 1), cells(&[(0, 0), (10, 10)]));
}

#[test]
fn short_paths_are_kept_as_they_are() {
    assert_eq!(simplify(&[], 1), Vec::<MapCell>::new());
    assert_eq!(simplify(&cells(&[(1, 1)]), 1), cells(&[(1, 1)]));
    assert_eq!(
        simplify(&cells(&[(1, 1), (4, 4)]), 1),
        cells(&[(1, 1), (4, 4)])
    );
}

// ---- Tracing the drawn road ----

#[test]
fn the_trace_follows_the_drawn_road_round_its_bend() {
    // An L-shaped road: east along row 10, then south down column 50.
    let mut stroke: Vec<(i32, i32)> = (5..=50).map(|x| (x, 10)).collect();
    stroke.extend((10..=50).map(|y| (50, y)));
    let image = image(80, 80, &stroke);
    let found = trace_drawn_road(&image, MapCell::new(5, 10), MapCell::new(50, 50)).unwrap();
    assert_eq!(found.points, cells(&[(5, 10), (50, 10), (50, 50)]));
    assert_eq!(found.off_stroke, 0);
}

#[test]
fn the_trace_keeps_to_a_slanting_road_a_pixel_wide() {
    // A diagonal stroke touches only at corners; a path of side-by-side
    // steps must use the pixels beside it.
    let stroke: Vec<(i32, i32)> = (0..30).map(|i| (5 + i, 5 + i)).collect();
    let image = image(60, 60, &stroke);
    let found = trace_drawn_road(&image, MapCell::new(5, 5), MapCell::new(34, 34)).unwrap();
    assert_eq!(found.off_stroke, 0);
    assert_eq!(found.points.first(), Some(&MapCell::new(5, 5)));
    assert_eq!(found.points.last(), Some(&MapCell::new(34, 34)));
    for p in &found.points {
        assert!((p.x - p.y).abs() <= 1, "{p:?} strays from the slant");
    }
}

#[test]
fn the_trace_bridges_a_gap_and_counts_it() {
    let stroke: Vec<(i32, i32)> = (5..=50)
        .filter(|x| !(25..30).contains(x))
        .map(|x| (x, 20))
        .collect();
    let image = image(60, 40, &stroke);
    let found = trace_drawn_road(&image, MapCell::new(5, 20), MapCell::new(50, 20)).unwrap();
    assert_eq!(found.points, cells(&[(5, 20), (50, 20)]));
    // Five pixels are missing; the two at each edge of the gap touch it.
    assert_eq!(found.off_stroke, 3);
}

#[test]
fn a_trace_from_off_the_image_finds_nothing() {
    let image = image(10, 10, &[]);
    assert!(trace_drawn_road(&image, MapCell::new(-1, 0), MapCell::new(5, 5)).is_none());
    assert!(trace_drawn_road(&image, MapCell::new(0, 0), MapCell::new(10, 5)).is_none());
}

#[test]
fn the_strategic_map_image_is_read_as_brightness() {
    let bytes = std::fs::read(data().join("umbara_roads_only.png")).unwrap();
    let image = StrategicImage::from_png(&bytes).unwrap();
    assert_eq!((image.width, image.height), (2770, 2316));
    // Sthepenhall's dot is drawn dark; the land is light.
    assert!(image.on_stroke(MapCell::new(1117, 1303)));
    assert!(!image.on_stroke(MapCell::new(1300, 1200)));
}

#[test]
fn the_same_image_gives_the_same_trace() {
    let bytes = std::fs::read(data().join("umbara_roads_only.png")).unwrap();
    let image = StrategicImage::from_png(&bytes).unwrap();
    let (a, b) = (MapCell::new(1226, 1161), MapCell::new(1386, 1054));
    assert_eq!(
        trace_drawn_road(&image, a, b),
        trace_drawn_road(&image, a, b)
    );
}

// ---- Drafting on the terrain ----

#[test]
fn the_terrain_draft_keeps_the_falls_road_in_the_gorge() {
    let maps = WorldMaps::read(&data().join("world/maps")).unwrap();
    let falls = MapCell::new(1192, 1205);
    let yhlgrym = MapCell::new(1226, 1161);
    let found = draft_on_terrain(&maps, falls, yhlgrym).unwrap();
    assert_eq!(found.points.first(), Some(&falls));
    assert_eq!(found.points.last(), Some(&yhlgrym));
    // The canyon walls rise 120 m a map cell, so the cheapest way keeps to
    // the gorge's floor.
    for p in &found.points {
        assert_eq!(
            maps.biome_at(map_cell_centre(*p)),
            Some("yhlvyn_gorge"),
            "{p:?}"
        );
    }
}

#[test]
fn the_terrain_draft_finds_nothing_off_the_maps() {
    let maps = WorldMaps::read(&data().join("world/maps")).unwrap();
    // Maphlamar is far east of the slice's maps.
    assert!(draft_on_terrain(&maps, MapCell::new(1192, 1205), MapCell::new(1713, 1140)).is_none());
}
