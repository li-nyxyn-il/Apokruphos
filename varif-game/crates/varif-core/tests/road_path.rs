//! Roads by hand: the most walkable way between two nodes, and the road laid
//! along it.

mod common;
use common::FIRST_LEG;
use varif_core::{
    crossed, lay_by_hand, parse_world_file, stretches, walkable_way, world_file_text, BiomeMap,
    BiomeTable, HeightMap, MapGrid, OnTheWay, RoadGround, RoadLine, Stamps, WorldCell, WorldMaps,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");

/// Test maps at scale 24 (31 cells a pixel), from the world's top left.
fn maps(width: u32, height: u32, metres: impl Fn(u32, u32) -> i32) -> WorldMaps {
    let grid = MapGrid::new("test", Some(24), (0, 0), width, height).unwrap();
    let mut grey = Vec::new();
    for y in 0..height {
        for x in 0..width {
            grey.push(HeightMap::grey_for(1000, 8000, metres(x, y)));
        }
    }
    let biomes = vec![Some(0); (width * height) as usize];
    WorldMaps {
        height: HeightMap::new(grid, 1000, 8000, grey),
        biome: BiomeMap::new(grid, &biomes),
        table: BiomeTable::from_text(TABLE).unwrap(),
        overlay: None,
        edits: varif_core::TerrainEdits::new(),
        water: Default::default(),
        streams: Default::default(),
        landforms: Default::default(),
    }
}

fn pixel(x: i32, y: i32) -> WorldCell {
    WorldCell::new(x * 31 + 15, y * 31 + 15)
}

fn path(maps: &WorldMaps, a: WorldCell, b: WorldCell) -> (Vec<WorldCell>, OnTheWay) {
    let stamps = Stamps::default();
    let ground = RoadGround {
        seed: 1,
        maps,
        stamps: &stamps,
    };
    let way = walkable_way(&ground, a, b, &|| true).unwrap();
    assert_eq!((way[0], way[way.len() - 1]), (a, b));
    let crossed = crossed(&ground, &way);
    (way, crossed)
}

/// Over a ridge as high as a hill, with one low pass, the road goes through
/// the pass; over a strait with a way round, it goes round.
#[test]
fn a_road_goes_through_the_pass_and_round_the_water() {
    // The pass is two pixels wide, well to the south of the straight way.
    let ridge = maps(64, 64, |x, y| {
        let off = (x as i32 - 32).abs();
        let pass = (44..=46).contains(&y);
        if pass {
            100
        } else {
            100 + (12 - off).max(0) * 25
        }
    });
    let (way, over) = path(&ridge, pixel(12, 32), pixel(52, 32));
    let middle = way
        .windows(2)
        .find(|pair| pair[0].x <= pixel(32, 0).x && pair[1].x >= pixel(32, 0).x)
        .expect("it crosses the ridge");
    let row = middle[0].y / 31;
    assert!((42..=48).contains(&row), "it crosses at row {row}");
    assert_eq!((over.water, over.ledges), (0, 0), "{over:?}");

    let strait = maps(64, 64, |x, y| {
        if (30..=34).contains(&x) && y < 45 {
            -20
        } else {
            60
        }
    });
    let (_, over) = path(&strait, pixel(12, 32), pixel(52, 32));
    assert_eq!(over.water, 0, "it goes round: {over:?}");
}

/// Off the maps there is no road, and one asked to stop stops.
#[test]
fn a_road_keeps_to_the_maps_and_stops_when_told() {
    let flat = maps(64, 64, |_, _| 50);
    let stamps = Stamps::default();
    let ground = RoadGround {
        seed: 1,
        maps: &flat,
        stamps: &stamps,
    };
    let away = WorldCell::new(-5, 10);
    assert_eq!(walkable_way(&ground, pixel(2, 2), away, &|| true), None);
    assert_eq!(
        walkable_way(&ground, pixel(2, 2), pixel(60, 60), &|| false),
        None
    );
}

/// A road drawn by hand runs along its line, is as long as it, keeps its
/// nodes and reads back the same.
#[test]
fn a_road_laid_by_hand_follows_its_line_and_reads_back() {
    let mut file = parse_world_file(FIRST_LEG).unwrap();
    let at = file.roads.iter().position(|r| r.to == "atzhaim").unwrap();
    let cell = |x, y| WorldCell::new(x, y);
    // 78 leagues before; 2,400 cells to a league.
    let line = [
        cell(900_000, 860_000),
        cell(912_000, 860_000),
        cell(912_000, 872_000),
    ];
    let before = file.roads[at].leaguestones[0].at;
    let ends = [Some((1245, 1147)), None];
    lay_by_hand(&mut file.roads[at], vec![line[1]], &line, ends);
    let road = &file.roads[at];
    assert_eq!(road.leagues.whole_leagues(), Some(10));
    assert!(road.leaguestones[0].at < before && road.leaguestones[0].at < road.leagues);
    assert_eq!(road.shape[0], (1245, 1147));
    let parts = stretches(road).unwrap();
    assert_eq!(parts, vec![line[..2].to_vec(), line[1..].to_vec()]);
    let laid = RoadLine::of(road, &file).unwrap();
    assert!(laid.points.contains(&line[1]) && laid.end() == line[2]);

    let again = parse_world_file(&world_file_text(&file)).unwrap();
    assert_eq!(again, file);
}
