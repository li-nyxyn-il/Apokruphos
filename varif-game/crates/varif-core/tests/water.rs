//! Rivers and lakes drawn over the ground.

mod common;
use common::FIRST_LEG;
use varif_core::{
    cell_walkable, check_world_file, downhill_way, far_water, flood, generate_chunk_stamped,
    ground_height, lake_level, lay_river, parse_world_file, world_file_text, BiomeMap, BiomeTable,
    HeightMap, LakeData, MapGrid, RiverData, RiverPoint, RoadGround, RoadNet, Stamps, WaterData,
    WorldCell, WorldMaps,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");
const SEED: u64 = 1;

/// Test maps at scale 24 (31 cells a pixel), from the world's top left.
fn maps(side: u32, metres: impl Fn(i32, i32) -> i32) -> WorldMaps {
    let grid = MapGrid::new("test", Some(24), (0, 0), side, side).unwrap();
    let grey = (0..side * side)
        .map(|n| HeightMap::grey_for(1000, 8000, metres((n % side) as i32, (n / side) as i32)))
        .collect();
    WorldMaps {
        height: HeightMap::new(grid, 1000, 8000, grey),
        biome: BiomeMap::new(grid, &vec![Some(0); (side * side) as usize]),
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

/// A river from `a` to `b`, and the water it makes.
fn river(maps: &WorldMaps, a: WorldCell, b: WorldCell, width: i32) -> (WaterData, u32) {
    let stamps = Stamps::default();
    let ground = RoadGround {
        seed: SEED,
        maps,
        stamps: &stamps,
    };
    let way = downhill_way(&ground, a, b, &|| true).unwrap();
    let nodes = vec![(a.x, a.y, width / 2), (b.x, b.y, width)];
    let (course, bed) = lay_river(&ground, &nodes, &way);
    let river = RiverData {
        key: "test-river".to_string(),
        name: String::new(),
        notes: String::new(),
        nodes,
        course,
    };
    let rivers = vec![river];
    let lakes = Vec::new();
    (WaterData { rivers, lakes }, bed.cut)
}

/// A slope to the south with a valley in it that winds: the river keeps to
/// the valley, never rises, and lies in a bed that can be walked down to.
#[test]
fn a_river_follows_the_valley_and_never_runs_uphill() {
    let bend = |y: i32| 32 + (12 - (y - 32).abs()).max(0);
    let bare = maps(64, |x, y| {
        500 - y * 5 + ((x - bend(y)).abs() - 1).clamp(0, 10) * 12
    });
    let (water, cut) = river(&bare, pixel(32, 4), pixel(32, 60), 12);
    let course = &water.rivers[0].course;
    assert!(cut < 20, "it is cut {cut} steps deep");
    assert!(course.windows(2).all(|p| p[1].level <= p[0].level));
    assert!(course[0].level - course[course.len() - 1].level > 200);
    let bent = course
        .iter()
        .filter(|p| (31..34).contains(&(p.cell.y / 31)));
    for point in bent {
        let column = point.cell.x / 31;
        assert!((40..=46).contains(&column), "out of the valley: {column}");
    }

    let wet = bare.clone().with_water(&water);
    let (stamps, roads) = (Stamps::default(), RoadNet::default());
    let mut shallow = 0;
    for point in course {
        // The next stretch down may already reach it.
        let level = ground_height(SEED, point.cell, &wet);
        assert!((0..=2).contains(&(point.level - level)), "{level}");
        for lod in [0, 2, 4, 6] {
            assert!(far_water(SEED, &wet, point.cell, lod));
        }
        let chunk = generate_chunk_stamped(point.cell.chunk(), &wet, &roads, &stamps);
        let (x, y) = point.cell.in_chunk();
        assert!(chunk.water(x, y) && !cell_walkable(chunk.flags(x, y)));
        // Every dry cell beside water stands over it, and not by much
        // even in a bend, where it holds in water from further up.
        for (x, y) in (0..31).flat_map(|y| (0..31).map(move |x| (x, y))) {
            for (nx, ny) in [(x + 1, y), (x, y + 1)] {
                let (a, b) = ((x, y), (nx, ny));
                let (wet, dry) = match (chunk.water(a.0, a.1), chunk.water(b.0, b.1)) {
                    (true, false) => (a, b),
                    (false, true) => (b, a),
                    _ => continue,
                };
                let up = chunk.height(dry.0, dry.1) - chunk.height(wet.0, wet.1);
                assert!((0..=6).contains(&up), "a bank {up} steps up");
                shallow += u32::from(up == 1);
            }
        }
    }
    assert!(shallow > 100);
    // Far from it nothing has changed.
    let away = pixel(5, 32);
    assert_eq!(
        ground_height(SEED, away, &wet),
        ground_height(SEED, away, &bare)
    );
}

/// Water gathers in a hollow to the height it is given, and runs away from a
/// slope. A lake lies flat, with its shore a step over it.
#[test]
fn a_lake_fills_a_hollow_and_lies_flat() {
    let bowl = maps(64, |x, y| {
        let off = ((x - 32).pow(2) + (y - 32).pow(2)).isqrt();
        if off < 20 {
            200 + off * 5
        } else {
            300 - (off - 20) * 4
        }
    });
    let stamps = Stamps::default();
    let ground = RoadGround {
        seed: SEED,
        maps: &bowl,
        stamps: &stamps,
    };
    let middle = pixel(32, 32);
    assert_eq!(flood(&ground, middle, 320, 900), None, "it spills");
    assert_eq!(flood(&ground, middle, 150, 900), None, "it is under ground");
    let shore = flood(&ground, middle, 250, 900).expect("the bowl holds water");
    assert!((230..=250).contains(&lake_level(&ground, &shore)));
    for &(x, y) in &shore {
        let off = ((x - middle.x).pow(2) + (y - middle.y).pow(2)).isqrt() / 31;
        assert!((8..=12).contains(&off), "the shore is {off} pixels out");
    }
    let lake = LakeData {
        key: "bowl".to_string(),
        name: "The Bowl".to_string(),
        notes: String::new(),
        level: 250,
        shore,
    };
    let (rivers, lakes) = (Vec::new(), vec![lake]);
    let wet = bowl.with_water(&WaterData { rivers, lakes });
    for (x, y) in (24..40).flat_map(|y| (24..40).map(move |x| (x, y))) {
        let near = (x - 32i32).pow(2) + (y - 32i32).pow(2) <= 49;
        let cell = pixel(x, y);
        assert!(!near || far_water(SEED, &wet, cell, 0));
        assert!(!near || ground_height(SEED, cell, &wet) == 250);
    }
    assert!(!far_water(SEED, &wet, pixel(32, 14), 0));
}

/// The water is part of the world file, and a river that runs uphill is
/// refused.
#[test]
fn the_water_reads_back_and_is_checked() {
    let mut file = parse_world_file(FIRST_LEG).unwrap();
    let point = |x, level, width| RiverPoint {
        cell: WorldCell::new(x, 900_000),
        level,
        width,
    };
    file.water.rivers.push(RiverData {
        key: "long-river".to_string(),
        name: "Long River".to_string(),
        notes: String::new(),
        nodes: vec![(900_000, 900_000, 4), (900_100, 900_000, 9)],
        course: vec![
            point(900_000, 40, 4),
            point(900_050, 31, 7),
            point(900_100, 31, 9),
        ],
    });
    assert_eq!(parse_world_file(&world_file_text(&file)).unwrap(), file);
    check_world_file(&file, None, &[]).unwrap();
    file.water.rivers[0].course[2].level = 32;
    let error = check_world_file(&file, None, &[]).unwrap_err().to_string();
    assert!(error.contains("uphill"), "{error}");
}
