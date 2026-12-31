//! Gorges and buttes laid over the height map.

mod common;
use common::FIRST_LEG;
use varif_core::{
    cells_join, generate_chunk_stamped, ground_height, ground_height_coarse, parse_world_file,
    BiomeMap, BiomeTable, HeightMap, Landforms, MapGrid, RoadNet, Stamps, WorldCell, WorldMaps,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");
const LANDFORMS: &str = include_str!("../../../data/world/maps/landforms.ron");
const SEED: u64 = 1;

/// Level ground at a height, 64 pixels of 31 cells a side.
fn level(metres: i32) -> WorldMaps {
    let grid = MapGrid::new("test", Some(24), (0, 0), 64, 64).unwrap();
    WorldMaps {
        height: HeightMap::new(
            grid,
            0,
            8000,
            vec![HeightMap::grey_for(0, 8000, metres); 64 * 64],
        ),
        biome: BiomeMap::new(grid, &vec![Some(0); 64 * 64]),
        table: BiomeTable::from_text(TABLE).unwrap(),
        overlay: None,
        edits: varif_core::TerrainEdits::new(),
        water: Default::default(),
        landforms: Default::default(),
        streams: Default::default(),
    }
}

fn with(metres: i32, text: &str) -> WorldMaps {
    level(metres).with_landforms(Some(text)).unwrap()
}

fn at(maps: &WorldMaps, x: i32, y: i32) -> i32 {
    i32::from(ground_height(SEED, WorldCell::new(x, y), maps))
}

/// The world as the game makes it.
fn world() -> WorldMaps {
    WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        TABLE,
    )
    .unwrap()
    .with_landforms(Some(LANDFORMS))
    .unwrap()
}

/// A gorge due east through land 1,500 m up, its floor at 900 m.
const GORGE: &str =
    "(gorges: [(key: \"g\", course: [(200, 1000, 900, 40), (1800, 1000, 900, 40)])])";

#[test]
fn a_gorge_has_a_level_floor_between_sheer_walls() {
    let maps = with(1500, GORGE);
    for x in (400..1600).step_by(20) {
        for y in 970..=1030 {
            let floor = at(&maps, x, y);
            assert!((890..=915).contains(&floor), "{floor} at {x}, {y}");
        }
        for wall in [1000 - 120, 1000 + 120] {
            assert!(at(&maps, x, wall) > 1080, "the wall is low at {x}, {wall}");
        }
        assert_eq!(at(&maps, x, 200), at(&level(1500), x, 200), "far from it");
    }
}

#[test]
fn a_gorge_only_ever_cuts() {
    let (bare, cut) = (level(1100), with(1100, GORGE));
    for y in (500..1500).step_by(7) {
        for x in (300..1700).step_by(31) {
            assert!(at(&cut, x, y) <= at(&bare, x, y));
        }
    }
    // Where the land lies under its floor there is no gorge.
    let (bare, cut) = (level(800), with(800, GORGE));
    assert_eq!(at(&cut, 1000, 1000), at(&bare, 1000, 1000));
}

#[test]
fn a_butte_stands_over_the_ground_with_a_level_top_and_a_cliff() {
    let maps = with(900, "(buttes: [(1000, 1000, 60, 100)])");
    let bare = level(900);
    let lift = |x: i32| at(&maps, x, 1000) - at(&bare, x, 1000);
    assert!((-30..=30).all(|x| lift(1000 + x) == 100));
    assert_eq!(lift(1000 + 300), 0);
    // From the top down there is a cliff, and below it a slope to climb.
    let sides: Vec<i32> = (1030..1250).map(lift).collect();
    let steepest = sides.windows(2).map(|p| p[0] - p[1]).max().unwrap();
    assert!(steepest >= 4, "its steepest step is {steepest}");
    assert!(sides.iter().filter(|h| (1..38).contains(*h)).count() > 25);
}

/// The far terrain shows the gorge at each level it is meant to, though its
/// samples are farther apart than the floor is wide.
#[test]
fn a_gorge_can_be_seen_from_far_off() {
    let maps = with(1500, GORGE);
    for lod in 1..=8 {
        let step = 1 << lod;
        let lowest = (0..2000 / step)
            .map(|n| ground_height_coarse(SEED, &maps, WorldCell::new(1000, n * step), lod))
            .min()
            .unwrap()
            / varif_core::SUB_STEPS;
        assert!(lowest < 915, "at level {lod} it is {lowest}");
    }
}

#[test]
fn no_landforms_change_nothing_and_bad_ones_are_named() {
    assert_eq!(with(900, "()"), level(900));
    let refusal = |text: &str| {
        let bad = level(900).with_landforms(Some(text)).unwrap_err();
        bad.to_string()
    };
    let one = refusal("(gorges: [(key: \"short\", course: [(1, 1, 1, 1)])])");
    assert!(one.contains("landforms.ron: gorge \"short\""), "{one}");
    assert!(refusal("(buttes: [(5, 6, 0, 10)])").contains("(5, 6)"));
    assert!(refusal("(buttes: [(5, 6, 10, 5000)])").contains("(5, 6)"));
}

/// Every part of the committed low road's pass: the road stays on the
/// gorge's floor beside the river, can be walked, and has cliffs over it.
#[test]
fn the_low_road_runs_along_the_river_between_cliffs() {
    let file = parse_world_file(FIRST_LEG).unwrap();
    let maps = world().with_water(&file.water);
    let data = Landforms::from_text(LANDFORMS).unwrap();
    let gorge = &data.data().unwrap().gorges[0].course;
    let (mut walled, mut looked) = (0, 0);
    for n in (30..gorge.len() - 30).step_by(29) {
        let (x, y, floor, half) = gorge[n];
        let (dx, dy) = (
            gorge[n + 1].0 - gorge[n - 1].0,
            gorge[n + 1].1 - gorge[n - 1].1,
        );
        let long = f64::from(dx * dx + dy * dy).sqrt();
        let across = |cells: i32| {
            let by = f64::from(cells) / long;
            WorldCell::new(
                x + (-f64::from(dy) * by).round() as i32,
                y + (f64::from(dx) * by).round() as i32,
            )
        };
        let ground = |cells| i32::from(ground_height(SEED, across(cells), &maps));
        let road = ground(-17);
        assert!(
            (road - floor).abs() <= 8,
            "the road's ground is {road} at {x}, {y}"
        );
        assert!(maps.water.wet(across(13), 0), "no river at {x}, {y}");
        looked += 1;
        let over = |cells| ground(cells) - floor;
        walled += i32::from(over(half + 60) > 80 && over(-half - 60) > 80);
    }
    assert!(looked > 40);
    assert!(
        walled * 10 >= looked * 8,
        "{walled} of {looked} places have walls"
    );
}

/// Stretches of the road through the gorge, cell by cell on the ground the
/// player walks: each joins the road cells beside it, and none is under water.
#[test]
fn the_low_road_can_be_walked_through_the_gorge() {
    let file = parse_world_file(FIRST_LEG).unwrap();
    let maps = world().with_water(&file.water);
    let (roads, stamps) = (RoadNet::of(&file), Stamps::default());
    let data = Landforms::from_text(LANDFORMS).unwrap();
    let course = &data.data().unwrap().gorges[0].course;
    let (first, last) = (course[0], course[course.len() - 1]);
    let line = roads
        .lines()
        .iter()
        .find(|line| {
            let far =
                |p: WorldCell, q: (i32, i32, i32, i32)| (p.x - q.0).abs().max((p.y - q.1).abs());
            line.cells().iter().any(|c| far(*c, first) < 60)
                && line.cells().iter().any(|c| far(*c, last) < 60)
        })
        .expect("the road through the gorge");
    assert!(
        varif_core::water_crossings(line, &maps).is_empty(),
        "it needs a bridge"
    );
    let cells = line.cells();
    let mut chunks = std::collections::BTreeMap::new();
    for stretch in cells.chunks(400).step_by(23) {
        let mut look = |cell: WorldCell| {
            let chunk = chunks
                .entry(cell.chunk())
                .or_insert_with(|| generate_chunk_stamped(cell.chunk(), &maps, &roads, &stamps));
            let (x, y) = cell.in_chunk();
            (chunk.height(x, y), chunk.flags(x, y))
        };
        for &cell in stretch {
            let here = look(cell);
            for next in [cell.offset(1, 0), cell.offset(0, 1)] {
                let there = look(next);
                if there.1 & varif_core::ROAD != 0 {
                    assert!(cells_join(here, there), "{cell:?} {here:?} to {there:?}");
                }
            }
        }
    }
}

/// No butte stands on a road of the committed world.
#[test]
fn buttes_leave_the_roads_clear() {
    let maps = world();
    let bare = maps.clone().with_landforms(None).unwrap();
    let file = parse_world_file(FIRST_LEG).unwrap();
    for road in &file.roads {
        for pair in road.line.windows(2) {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            for n in 0..8 {
                let cell = WorldCell::new(ax + (bx - ax) * n / 8, ay + (by - ay) * n / 8);
                assert!(ground_height(SEED, cell, &maps) <= ground_height(SEED, cell, &bare));
            }
        }
    }
}
