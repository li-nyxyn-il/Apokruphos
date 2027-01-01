//! Roads in chunks (C2 step 30): road lines laid as road cells across the
//! world grid.

mod common;
use common::FIRST_LEG;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use varif_core::{
    cells_join, gate_cell, generate_chunk, generate_chunk_with_roads, ground_height,
    parse_world_file, water_crossings, BiomeMap, BiomeTable, ChunkCoord, HeightMap, MapGrid,
    RoadLine, RoadNet, WorldCell, WorldMaps, CHUNK_SIZE, ROAD, STAIRS,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");

fn placeholder_maps() -> WorldMaps {
    WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        TABLE,
    )
    .unwrap()
}

fn slice_roads() -> RoadNet {
    RoadNet::of(&parse_world_file(FIRST_LEG).unwrap())
}

/// Test maps at scale 24 (31 cells a pixel), from the world's top left.
fn maps(width: u32, height: u32, metres: impl Fn(u32, u32) -> i32) -> WorldMaps {
    let grid = MapGrid::new("test", Some(24), (0, 0), width, height).unwrap();
    let mut grey = Vec::new();
    for y in 0..height {
        for x in 0..width {
            grey.push(HeightMap::grey_for(0, 8000, metres(x, y)));
        }
    }
    let biomes = vec![Some(0); (width * height) as usize];
    WorldMaps {
        height: HeightMap::new(grid, 0, 8000, grey),
        biome: BiomeMap::new(grid, &biomes),
        table: BiomeTable::from_text(TABLE).unwrap(),
        overlay: None,
        edits: varif_core::TerrainEdits::new(),
        water: Default::default(),
        streams: Default::default(),
        landforms: Default::default(),
    }
}

fn line(points: &[(i32, i32)]) -> RoadLine {
    RoadLine {
        from: "a".into(),
        to: "b".into(),
        points: points.iter().map(|&(x, y)| WorldCell::new(x, y)).collect(),
    }
}

fn net(lines: Vec<RoadLine>) -> RoadNet {
    RoadNet { lines }
}

/// True when every cell of the set can reach every other through cells of
/// the set that share an edge.
fn edge_connected(cells: &BTreeSet<WorldCell>) -> bool {
    let Some(&first) = cells.iter().next() else {
        return true;
    };
    let mut seen = BTreeSet::from([first]);
    let mut queue = VecDeque::from([first]);
    while let Some(c) = queue.pop_front() {
        for n in [
            c.offset(-1, 0),
            c.offset(1, 0),
            c.offset(0, -1),
            c.offset(0, 1),
        ] {
            if cells.contains(&n) && seen.insert(n) {
                queue.push_back(n);
            }
        }
    }
    seen.len() == cells.len()
}

/// A road line is laid as cells that join edge to edge, and a shallow
/// slant stays one cell wide.
#[test]
fn a_road_line_is_laid_as_cells_that_join_edge_to_edge() {
    // Slants of every kind, a perfect diagonal through cell corners, and
    // straight runs, with negative coordinates too.
    let shapes: [&[(i32, i32)]; 6] = [
        &[(0, 0), (37, 11)],
        &[(5, 5), (-20, 40)],
        &[(0, 0), (30, 30)],
        &[(3, 9), (3, -15)],
        &[(-8, 2), (25, 2)],
        &[(0, 0), (10, 3), (12, 40), (-5, 41)],
    ];
    for shape in shapes {
        let road = line(shape);
        let cells: BTreeSet<WorldCell> = road.cells().into_iter().collect();
        assert!(edge_connected(&cells), "{shape:?}");
        assert!(cells.contains(&road.start()) && cells.contains(&road.end()));
        // The cells it lists are exactly the cells it touches.
        let roads = net(vec![road.clone()]);
        let (xs, ys): (Vec<i32>, Vec<i32>) = shape.iter().copied().unzip();
        for y in ys.iter().min().unwrap() - 2..=ys.iter().max().unwrap() + 2 {
            for x in xs.iter().min().unwrap() - 2..=xs.iter().max().unwrap() + 2 {
                let cell = WorldCell::new(x, y);
                assert_eq!(
                    roads.is_road(cell),
                    cells.contains(&cell),
                    "{shape:?} at {cell:?}"
                );
            }
        }
    }
    // A shallow slant, 37 across and 11 down, is one cell wide: each column
    // holds one cell, or two where the line crosses into the next row.
    let mut per_column: BTreeMap<i32, u32> = BTreeMap::new();
    for cell in line(&[(0, 0), (37, 11)]).cells() {
        *per_column.entry(cell.x).or_default() += 1;
    }
    assert!(per_column.values().all(|&n| n <= 2));
    assert_eq!(per_column.len(), 38);
}

#[test]
fn a_road_over_the_sea_is_a_bridge_and_the_sea_beside_it_is_not_walkable() {
    // Land at 50 m, with pixel columns 4 and 5 at sea level.
    let maps = maps(10, 3, |x, _| if (4..=5).contains(&x) { 0 } else { 50 });
    let road = line(&[(10, 40), (290, 40)]);
    let roads = net(vec![road.clone()]);
    let sea = WorldCell::new(4 * 31 + 31, 40);
    let chunk = generate_chunk_with_roads(2, sea.chunk(), &maps, &roads);
    let (x, y) = sea.in_chunk();
    assert!(chunk.water(x, y) && chunk.road(x, y) && chunk.bridge(x, y));
    assert!(chunk.walkable(x, y));
    assert!(chunk.water(x, y + 3) && !chunk.road(x, y + 3) && !chunk.walkable(x, y + 3));
    assert!(!chunk.joins((x, y), (x, y + 1)) || chunk.road(x, y + 1));
    // The road meets the sea once: one crossing, a bridge by default.
    let crossings = water_crossings(&road, &maps);
    assert_eq!(crossings.len(), 1);
    let (first, last) = crossings[0];
    assert!(first.x < sea.x && sea.x < last.x);
    // Without the road, the same chunk is plain sea there.
    let bare = generate_chunk(2, sea.chunk(), &maps);
    assert!(bare.water(x, y) && !bare.walkable(x, y));
}

#[test]
fn where_the_road_climbs_more_than_a_step_its_cells_are_stairs() {
    // 200 m between next-door pixels: about 6 steps a cell between their
    // centres, far more than a step.
    let maps = maps(4, 2, |x, _| if x < 2 { 100 } else { 300 });
    let roads = net(vec![line(&[(5, 20), (120, 20)])]);
    let mut stairs = 0;
    for cx in 0..4 {
        let coord = ChunkCoord::new(cx, 0);
        let chunk = generate_chunk_with_roads(3, coord, &maps, &roads);
        for x in 0..31u32 {
            let y = 20;
            if chunk.road(x, y) && chunk.road(x + 1, y) {
                // Every two road cells side by side join, however steep.
                assert!(chunk.joins((x, y), (x + 1, y)), "{x} of chunk {cx}");
                if chunk.height(x, y).abs_diff(chunk.height(x + 1, y)) > 1 {
                    assert!(chunk.stairs(x, y) && chunk.stairs(x + 1, y));
                    stairs += 1;
                }
            }
        }
    }
    assert!(stairs > 0);
}

#[test]
fn road_ends_at_a_town_start_at_its_gate() {
    let file = parse_world_file(FIRST_LEG).unwrap();
    let roads = RoadNet::of(&file);
    // Sthepenhall's gate is cell (0, 5) of its grid; Yhlgrym's is (10, 0).
    let sthepenhall = gate_cell(&file, "sthepenhall", "falls").unwrap();
    assert_eq!(sthepenhall, WorldCell::new(831048, 969437));
    let yhlgrym = gate_cell(&file, "yhlgrym", "atzhaim").unwrap();
    assert_eq!(yhlgrym, WorldCell::new(926290, 853368));
    let falls_sthepenhall = roads.line("falls", "sthepenhall").unwrap();
    assert_eq!(falls_sthepenhall.end(), sthepenhall);
    let falls_yhlgrym = roads.line("falls", "yhlgrym").unwrap();
    assert_eq!(falls_yhlgrym.end(), yhlgrym);
    let yhlgrym_atzhaim = roads.line("yhlgrym", "atzhaim").unwrap();
    assert_eq!(yhlgrym_atzhaim.start(), yhlgrym);
    // The falls' two roads end apart, at the foot of the cliff and its top.
    let foot = gate_cell(&file, "falls", "sthepenhall").unwrap();
    let top = gate_cell(&file, "falls", "yhlgrym").unwrap();
    assert_ne!(foot, top);
    assert_eq!(falls_sthepenhall.start(), foot);
    assert_eq!(falls_yhlgrym.start(), top);
    // Atzhaim has no town grid yet: its road ends at the middle of its map
    // cell.
    assert!(gate_cell(&file, "atzhaim", "yhlgrym").is_none());
}

#[test]
fn the_slice_route_is_walkable_on_road_cells_from_sthepenhall_to_atzhaim() {
    let file = parse_world_file(FIRST_LEG).unwrap();
    let roads = RoadNet::of(&file);
    let maps = placeholder_maps();
    let seed = 192;
    let route: Vec<&RoadLine> = [
        ("falls", "sthepenhall"),
        ("falls", "yhlgrym"),
        ("yhlgrym", "atzhaim"),
    ]
    .iter()
    .map(|(a, b)| roads.line(a, b).unwrap())
    .collect();
    let cells: BTreeSet<WorldCell> = route.iter().flat_map(|l| l.cells()).collect();
    let start = gate_cell(&file, "sthepenhall", "falls").unwrap();
    let goal = roads.line("yhlgrym", "atzhaim").unwrap().end();
    assert!(cells.contains(&start) && cells.contains(&goal));

    // Walk from Sthepenhall's gate over road cells only, stepping between
    // cells the way a person can (the height rule, with the road's stairs).
    let mut heights: BTreeMap<WorldCell, (i16, u8)> = BTreeMap::new();
    let mut look = |cell: WorldCell| {
        *heights.entry(cell).or_insert_with(|| {
            let h = ground_height(seed, cell, &maps);
            (h, ROAD)
        })
    };
    // A road cell is stairs when a road cell beside it is more than a step
    // away (as RoadNet::lay marks it).
    let stairs: BTreeSet<WorldCell> = cells
        .iter()
        .copied()
        .filter(|&c| {
            let here = look(c).0;
            [
                c.offset(-1, 0),
                c.offset(1, 0),
                c.offset(0, -1),
                c.offset(0, 1),
            ]
            .into_iter()
            .any(|n| cells.contains(&n) && here.abs_diff(look(n).0) > 1)
        })
        .collect();
    let state = |cell: WorldCell, heights: &mut BTreeMap<WorldCell, (i16, u8)>| {
        let (h, f) = heights[&cell];
        (
            h,
            if stairs.contains(&cell) {
                f | STAIRS
            } else {
                f
            },
        )
    };
    // The way between the falls' two gates is through the town, which
    // `tests/stamps.rs` walks.
    let foot = gate_cell(&file, "falls", "sthepenhall").unwrap();
    let top = gate_cell(&file, "falls", "yhlgrym").unwrap();
    let mut seen = BTreeSet::from([start]);
    let mut queue = VecDeque::from([start]);
    while let Some(c) = queue.pop_front() {
        let here = state(c, &mut heights);
        if c == foot && seen.insert(top) {
            queue.push_back(top);
        }
        for n in [
            c.offset(-1, 0),
            c.offset(1, 0),
            c.offset(0, -1),
            c.offset(0, 1),
        ] {
            if cells.contains(&n) && !seen.contains(&n) && cells_join(here, state(n, &mut heights))
            {
                seen.insert(n);
                queue.push_back(n);
            }
        }
    }
    assert!(
        seen.contains(&goal),
        "Atzhaim's end is not reached on road cells"
    );
    // Every road cell of the route joins the rest: one walkable road.
    assert_eq!(seen.len(), cells.len());
}

/// A chunk marks as road exactly the cells the road lines touch, and a road
/// cell is walkable.
#[test]
fn chunks_along_the_slice_route_agree_with_the_road_lines() {
    let roads = slice_roads();
    let maps = placeholder_maps();
    let seed = 192;
    // A chunk every so often along each road, and its neighbours.
    let mut coords = BTreeSet::new();
    for line in &roads.lines {
        for (i, cell) in line.cells().into_iter().enumerate() {
            if i % 4000 == 0 {
                let c = cell.chunk();
                for (dx, dy) in [(0, 0), (1, 0), (0, 1)] {
                    coords.insert(ChunkCoord::new(c.x + dx, c.y + dy));
                }
            }
        }
    }
    assert!(coords.len() > 50);
    for coord in coords {
        let chunk = generate_chunk_with_roads(seed, coord, &maps, &roads);
        for y in 0..CHUNK_SIZE as u32 {
            for x in 0..CHUNK_SIZE as u32 {
                let cell = coord.cell(x, y);
                assert_eq!(chunk.road(x, y), roads.is_road(cell));
                if chunk.road(x, y) {
                    assert!(chunk.walkable(x, y), "{cell:?}");
                }
                // Laying roads leaves the ground's height and biome alone.
                assert_eq!(chunk.height(x, y), ground_height(seed, cell, &maps));
            }
        }
    }
}

#[test]
fn the_slice_route_crosses_no_water_on_the_placeholder_maps() {
    let roads = slice_roads();
    let maps = placeholder_maps();
    for line in &roads.lines {
        assert!(
            water_crossings(line, &maps).is_empty(),
            "{} to {}",
            line.from,
            line.to
        );
    }
}
