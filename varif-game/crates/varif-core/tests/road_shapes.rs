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

/// A road with no shape writes no shape; a shape writes each point on its
/// own line and reads back.
#[test]
fn a_shape_writes_each_point_on_its_own_line_and_reads_back() {
    let mut file = file();
    let road = file.roads.iter().find(|r| r.shape.is_empty()).unwrap();
    let text = world_part_texts(&file)[2].1.clone();
    let line = format!("(from: \"{}\", to: \"{}\"", road.from, road.to);
    let written = text.lines().find(|l| l.contains(&line)).unwrap();
    assert!(!written.contains("shape"), "{written}");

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

/// A shape of one point, or with a point off the map, is refused.
#[test]
fn a_bad_shape_is_refused() {
    let mut file = file();
    file.roads[0].shape = vec![(10, 20)];
    let (from, to) = (file.roads[0].from.clone(), file.roads[0].to.clone());
    let refused = check_world_file(&file, None, &[]);
    assert!(
        matches!(&refused, Err(DataError::BadRoadShape { from: f, to: t, .. }) if *f == from && *t == to),
        "{refused:?}"
    );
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
    // Only shape-only roads get the length check. Give this one a long loop.
    road.line.clear();
    road.nodes.clear();
    road.shape = vec![(1192, 1205), (1300, 1205), (1245, 1147)];
    let warnings = road_shape_warnings(&file.roads, Some(LAYOUT)).unwrap();
    assert!(warnings.iter().any(|w| matches!(
        w,
        DataWarning::ShapeLengthDiffers { from, to, leagues_minutes: 1380, .. }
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
        "the shape of the road from \"falls\" to \"yhlgrym\" ends at (1246, 1147), but the map layout puts \"yhlgrym\" at (1245, 1147)"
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
    road.shape = vec![(1192, 1205), (1246, 1147)];
}

// ---- Simplifying ----

/// Simplifying keeps only a straight run's ends, keeps a corner, gives a
/// staircase its slant, and leaves paths of two points or fewer alone.
#[test]
fn simplifying_keeps_only_the_turns() {
    let run: Vec<MapCell> = (0..20).map(|x| MapCell::new(x, 5)).collect();
    let mut corner: Vec<MapCell> = (0..=10).map(|x| MapCell::new(x, 0)).collect();
    corner.extend((1..=10).map(|y| MapCell::new(10, y)));
    let mut staircase = vec![MapCell::new(0, 0)];
    for i in 1..=10 {
        staircase.push(MapCell::new(i, i - 1));
        staircase.push(MapCell::new(i, i));
    }
    let cases = [
        ("straight run", run, cells(&[(0, 5), (19, 5)])),
        ("corner", corner, cells(&[(0, 0), (10, 0), (10, 10)])),
        ("staircase", staircase, cells(&[(0, 0), (10, 10)])),
        ("empty", vec![], vec![]),
        ("one point", cells(&[(1, 1)]), cells(&[(1, 1)])),
        (
            "two points",
            cells(&[(1, 1), (4, 4)]),
            cells(&[(1, 1), (4, 4)]),
        ),
    ];
    for (name, path, expected) in cases {
        assert_eq!(simplify(&path, 1), expected, "{name}");
    }
}

// ---- Tracing the drawn road ----

/// The trace follows the drawn road round its bend, and bridges a gap in
/// the stroke and counts the pixels it took off the stroke.
#[test]
fn the_trace_follows_the_drawn_road_and_bridges_gaps() {
    // An L-shaped road: east along row 10, then south down column 50.
    let mut bend: Vec<(i32, i32)> = (5..=50).map(|x| (x, 10)).collect();
    bend.extend((10..=50).map(|y| (50, y)));
    // A straight road with five pixels missing; the two at each edge of the
    // gap touch it, so three are off the stroke.
    let gap: Vec<(i32, i32)> = (5..=50)
        .filter(|x| !(25..30).contains(x))
        .map(|x| (x, 20))
        .collect();
    let cases = [
        (
            "bend",
            image(80, 80, &bend),
            (5, 10),
            (50, 50),
            cells(&[(5, 10), (50, 10), (50, 50)]),
            0,
        ),
        (
            "gap",
            image(60, 40, &gap),
            (5, 20),
            (50, 20),
            cells(&[(5, 20), (50, 20)]),
            3,
        ),
    ];
    for (name, image, from, to, points, off_stroke) in cases {
        let found = trace_drawn_road(
            &image,
            MapCell::new(from.0, from.1),
            MapCell::new(to.0, to.1),
        )
        .unwrap();
        assert_eq!(found.points, points, "{name}");
        assert_eq!(found.off_stroke, off_stroke, "{name}");
    }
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
fn a_trace_from_off_the_image_finds_nothing() {
    let image = image(10, 10, &[]);
    assert!(trace_drawn_road(&image, MapCell::new(-1, 0), MapCell::new(5, 5)).is_none());
    assert!(trace_drawn_road(&image, MapCell::new(0, 0), MapCell::new(10, 5)).is_none());
}

/// The strategic map image is read as brightness, and tracing on it is
/// repeatable.
#[test]
fn the_strategic_map_image_is_read_as_brightness() {
    let bytes = std::fs::read(data().join("umbara_roads_only.png")).unwrap();
    let image = StrategicImage::from_png(&bytes).unwrap();
    assert_eq!((image.width, image.height), (2770, 2316));
    // Sthepenhall's dot is drawn dark; the land is light.
    assert!(image.on_stroke(MapCell::new(1117, 1303)));
    assert!(!image.on_stroke(MapCell::new(1300, 1200)));
    // The same image gives the same trace.
    let (a, b) = (MapCell::new(1245, 1147), MapCell::new(1386, 1054));
    assert_eq!(
        trace_drawn_road(&image, a, b),
        trace_drawn_road(&image, a, b)
    );
}

// ---- Drafting on the terrain ----

/// The terrain draft finds a way from the falls to Yhlgrym on the sculpt,
/// and a way to Maphlamar now that the maps cover the whole world.
#[test]
fn the_terrain_draft_finds_a_way_across_the_sculpt() {
    let maps = WorldMaps::read(&data().join("world/maps")).unwrap();
    let falls = MapCell::new(1192, 1205);
    let yhlgrym = MapCell::new(1245, 1147);
    let found = draft_on_terrain(&maps, falls, yhlgrym).unwrap();
    assert_eq!(found.points.first(), Some(&falls));
    assert_eq!(found.points.last(), Some(&yhlgrym));
    for p in &found.points {
        assert!(
            maps.biome_at(map_cell_centre(*p)).is_some(),
            "{p:?} is off the land"
        );
    }
    let maphlamar = draft_on_terrain(&maps, falls, MapCell::new(1713, 1140)).unwrap();
    assert_eq!(maphlamar.points.first(), Some(&falls));
    assert_eq!(maphlamar.points.last(), Some(&MapCell::new(1713, 1140)));
}
