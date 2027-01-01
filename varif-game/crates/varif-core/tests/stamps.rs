//! Town stamps on the generated ground (C2 step 31): town grids placed on
//! the world, terraced or draped, with the gate check rerun on the ground.

mod common;
use common::FIRST_LEG;
use varif_core::chunk::{BLOCKED, SUB_STEPS};
use varif_core::{
    gate_exit, generate_chunk, generate_chunk_stamped, ground_height, ground_height_coarse,
    parse_world_file, stamp_problems, BiomeMap, BiomeTable, Building, ChunkCoord, Ground,
    HeightMap, MapGrid, RoadNet, Stamp, StampCell, StampMode, StampProblem, Stamps, TownGrid,
    WorldCell, WorldFile, WorldMaps, APRON, CHUNK_SIZE, GATE_EXIT, ROAD, STAIRS, STAMP, WATER,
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

fn file() -> WorldFile {
    parse_world_file(FIRST_LEG).unwrap()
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

/// A test grid of `rows` heights (digits), all open, with a gate at `gate`.
fn grid(origin: (i32, i32), rows: &[&str], gate: (u32, u32), mode: StampMode) -> TownGrid {
    let width = rows[0].len();
    TownGrid {
        place: "test".into(),
        origin,
        height: rows.iter().map(|r| r.to_string()).collect(),
        walkable: rows.iter().map(|_| ".".repeat(width)).collect(),
        ramp: rows.iter().map(|_| ".".repeat(width)).collect(),
        sites: [("gate".to_string(), gate)].into_iter().collect(),
        notes: String::new(),
        buildings: Default::default(),
        stamp: mode,
        base: 0,
        cliff: None,
    }
}

fn stamps_of(seed: u64, grid: &TownGrid, maps: &WorldMaps) -> Stamps {
    Stamps {
        seed,
        stamps: vec![Stamp::new(seed, grid, vec!["gate".into()], maps)],
    }
}

/// The chunks that cover a stamp's footprint and apron.
fn chunks_over(stamp: &Stamp) -> Vec<ChunkCoord> {
    let (lo, hi) = stamp.reserved_bounds();
    let (a, b) = (lo.chunk(), hi.chunk());
    (a.y..=b.y)
        .flat_map(|y| (a.x..=b.x).map(move |x| ChunkCoord::new(x, y)))
        .collect()
}

#[test]
fn a_terraced_stamp_stands_on_a_flat_base_at_the_middle_of_the_ground() {
    // A slope: 2 m a pixel rising east, so the ground under the grid climbs.
    let maps = maps(40, 40, |x, _| 2 * x as i32);
    let g = grid(
        (300, 300),
        &["0000", "0120", "0000"],
        (0, 1),
        StampMode::Terraced,
    );
    let stamps = stamps_of(5, &g, &maps);
    let stamp = &stamps.stamps[0];
    let mut ground: Vec<i16> = (0..3)
        .flat_map(|y| (0..4).map(move |x| (x, y)))
        .map(|(x, y)| ground_height(5, WorldCell::new(300 + x, 300 + y), &maps))
        .collect();
    ground.sort();
    assert_eq!(stamp.base, ground[(ground.len() - 1) / 2]);
    for y in 0..3u32 {
        for x in 0..4u32 {
            let cell = WorldCell::new(300 + x as i32, 300 + y as i32);
            assert_eq!(
                stamps.height(cell, &maps),
                stamp.base + g.height_at(x, y).unwrap(),
                "({x}, {y})"
            );
            // From far off the town's own ground shows too.
            assert_eq!(
                stamps.height_coarse(cell, &maps, 3),
                i32::from(stamps.height(cell, &maps)) * SUB_STEPS,
            );
        }
    }
    let outside = WorldCell::new(304, 300);
    assert_eq!(
        stamps.height_coarse(outside, &maps, 3),
        ground_height_coarse(5, &maps, outside, 3)
    );
}

#[test]
fn a_terraced_apron_grades_back_to_the_ground_a_step_a_cell() {
    // Flat ground at 0 m, a town lifted 5 steps above it: the apron falls a
    // step a cell and meets the ground before its edge.
    let maps = maps(40, 40, |_, _| 200);
    let g = grid(
        (400, 400),
        &["55555", "55555", "55555"],
        (0, 1),
        StampMode::Terraced,
    );
    let stamps = stamps_of(1, &g, &maps);
    let base = stamps.stamps[0].base;
    for d in 1..=APRON + 1 {
        let cell = WorldCell::new(400 - d, 401);
        let ground = ground_height(1, cell, &maps);
        let h = stamps.height(cell, &maps);
        let limit = (APRON + 1 - d).max(0);
        assert!((i32::from(h) - i32::from(ground)).abs() <= limit, "d {d}");
        let inner = stamps.height(cell.offset(1, 0), &maps);
        if d > 1 {
            assert!(h.abs_diff(inner) <= 1, "apron steps one at a time at d {d}");
        }
        if d == 1 {
            assert_eq!(h, base, "the first apron cell meets the base");
        }
    }
    // The town stands 5 above its base, so the edge from base to town is a
    // retaining wall the stamp itself paints: a cliff.
    let chunk = generate_chunk_stamped(
        WorldCell::new(399, 401).chunk(),
        &maps,
        &RoadNet::default(),
        &stamps,
    );
    let (x, y) = WorldCell::new(399, 401).in_chunk();
    assert!(chunk.cliff(x, y));
}

#[test]
fn a_drop_the_apron_cannot_take_becomes_a_retaining_wall() {
    // A town in a pit: the ground round it is far above the base, so the
    // first apron cell stands more than a step from the footprint's edge.
    let maps = maps(60, 60, |x, y| {
        if (13..=14).contains(&x) && (13..=14).contains(&y) {
            0
        } else {
            60
        }
    });
    let g = grid(
        (13 * 31 + 20, 13 * 31 + 20),
        &["000", "000"],
        (0, 0),
        StampMode::Terraced,
    );
    let stamps = stamps_of(3, &g, &maps);
    let stamp = &stamps.stamps[0];
    let edge = stamp.origin.offset(-1, 0);
    let first = stamps.height(edge, &maps);
    let ground = ground_height(3, edge, &maps);
    if ground - stamp.base > (APRON as i16) {
        assert!(
            first.abs_diff(stamp.base) > 1,
            "a wall at the footprint's edge"
        );
    }
}

#[test]
fn a_draped_stamp_on_a_slope_keeps_its_relative_heights() {
    let maps = maps(40, 40, |x, y| 40 * x as i32 + 20 * y as i32);
    let rows = ["0000000", "0123210", "0000000", "0 0 12 -2 0 0 0"];
    let mut g = grid((350, 330), &rows[..3], (0, 1), StampMode::Draped);
    g.height.push(rows[3].to_string());
    g.walkable.push(".......".into());
    g.ramp.push(".......".into());
    let stamps = stamps_of(11, &g, &maps);
    assert!(
        (0..7).any(|x| ground_height(11, WorldCell::new(350 + x, 330), &maps)
            != ground_height(11, WorldCell::new(350, 330), &maps)),
        "the test ground slopes"
    );
    for y in 0..4u32 {
        for x in 0..7u32 {
            let cell = g.world_cell((x, y));
            assert_eq!(
                stamps.height(cell, &maps) - ground_height(11, cell, &maps),
                g.height_at(x, y).unwrap(),
                "({x}, {y})"
            );
        }
    }
    // The apron of a draped stamp is the ground itself.
    let out = g.world_cell((0, 0)).offset(-3, 0);
    assert_eq!(stamps.height(out, &maps), ground_height(11, out, &maps));
    assert_eq!(
        stamps.stamps[0].cell(out, || ground_height(11, out, &maps)),
        Some(StampCell::Apron {
            height: ground_height(11, out, &maps)
        })
    );
}

/// A town on the ground has no heights of its own, and its copy of them is
/// the ground's.
#[test]
fn a_town_on_the_ground_leaves_it_as_it_is() {
    let maps = maps(40, 40, |x, y| 40 * x as i32 + 20 * y as i32);
    let mut g = grid((350, 330), &["000", "000"], (0, 1), StampMode::Ground);
    g.walkable[0] = "#..".into();
    let stamps = stamps_of(11, &g, &maps);
    for y in -3..5 {
        for x in -3..6 {
            let cell = g.origin_cell().offset(x, y);
            assert_eq!(stamps.height(cell, &maps), ground_height(11, cell, &maps));
        }
    }
    let shed = WorldCell::new(352, 331);
    g.base = 40;
    let copy = g.with_ground(|cell| (ground_height(11, cell, &maps), cell == shed));
    for y in 0..2 {
        for x in 0..3 {
            let ground = ground_height(11, copy.world_cell((x, y)), &maps);
            assert_eq!(copy.base + copy.height_at(x, y).unwrap(), ground);
        }
    }
    // Water in the world is water in the town, and open country when it goes.
    assert_eq!(copy.walkable, ["#..", "..="]);
    let dry = copy.with_ground(|cell| (ground_height(11, cell, &maps), false));
    assert_eq!(dry.walkable, ["#..", "..,"]);
}

#[test]
fn a_stamp_sets_its_own_flags_and_leaves_the_ground_beyond_its_apron() {
    let maps = maps(40, 40, |x, _| x as i32 * 4);
    let mut g = grid(
        (330, 330),
        &["000", "000", "000"],
        (0, 1),
        StampMode::Terraced,
    );
    g.walkable[0] = "#..".into();
    g.ramp[2] = "..r".into();
    let stamps = stamps_of(2, &g, &maps);
    let coord = WorldCell::new(330, 330).chunk();
    let chunk = generate_chunk_stamped(coord, &maps, &RoadNet::default(), &stamps);
    let at = |dx: i32, dy: i32| WorldCell::new(330 + dx, 330 + dy).in_chunk();
    let (x, y) = at(0, 0);
    assert!(chunk.stamped(x, y) && chunk.blocked(x, y) && !chunk.walkable(x, y));
    assert_eq!(chunk.flags(x, y) & BLOCKED, BLOCKED);
    let (x, y) = at(2, 2);
    assert!(chunk.stairs(x, y) && chunk.walkable(x, y));
    let (x, y) = at(1, 1);
    assert!(chunk.stamped(x, y) && chunk.walkable(x, y));
    // Far from the stamp, the chunk is the plain ground.
    let far = ChunkCoord::new(coord.x + 3, coord.y + 3);
    assert_eq!(
        generate_chunk_stamped(far, &maps, &RoadNet::default(), &stamps).to_bytes(),
        generate_chunk(2, far, &maps).to_bytes()
    );
}

/// What a grid paints a cell as is what its chunk holds there, and each
/// building painted by hand is one lot that knows its label.
#[test]
fn a_stamp_paints_water_country_fields_and_labelled_buildings() {
    let maps = maps(40, 40, |_, _| 100);
    let farmland = maps.table.find_overlay("farmland");
    let mut g = grid(
        (330, 330),
        &["0000", "0000", "0000"],
        (0, 0),
        StampMode::Terraced,
    );
    g.walkable = vec!["..,;".into(), "~#ab".into(), "~.aa".into()];
    for (mark, label) in [('a', "Test house"), ('b', "Test inn")] {
        let (label, storeys) = (label.to_string(), None);
        g.buildings.insert(mark, Building { label, storeys });
    }
    let stamps = stamps_of(2, &g, &maps);
    let stamp = &stamps.stamps[0];
    let chunk = generate_chunk_stamped(
        WorldCell::new(330, 330).chunk(),
        &maps,
        &RoadNet::default(),
        &stamps,
    );
    // Each cell's extra flag, whether it is drawn as country, its overlay
    // and its building.
    let rows = [
        ((0, 0), 0, false, None),
        ((2, 0), 0, true, None),
        ((3, 0), 0, true, None),
        ((0, 1), WATER, false, None),
        ((1, 1), BLOCKED, false, None),
        ((2, 1), BLOCKED, false, Some("Test house")),
        ((3, 1), BLOCKED, false, Some("Test inn")),
        ((2, 2), BLOCKED, false, Some("Test house")),
        ((3, 2), BLOCKED, false, Some("Test house")),
    ];
    for ((dx, dy), flag, country, label) in rows {
        let cell = WorldCell::new(330 + dx, 330 + dy);
        let (x, y) = cell.in_chunk();
        assert_eq!(chunk.flags(x, y), STAMP | flag, "({dx}, {dy})");
        assert_eq!(chunk.walkable(x, y), flag == 0, "({dx}, {dy})");
        assert_eq!(chunk.country(x, y), country, "({dx}, {dy})");
        let building = stamp.house_lot(cell).and_then(|lot| stamp.building(lot));
        let named = building.map(|building| building.label.as_str());
        assert_eq!(named, label, "({dx}, {dy})");
    }
    let overlay = |dx: i32| {
        let (x, y) = WorldCell::new(330 + dx, 330).in_chunk();
        chunk.overlay(x, y)
    };
    assert_eq!((overlay(2), overlay(3)), (None, farmland));
}

#[test]
fn a_stamp_on_the_sea_is_dry_ground() {
    let maps = maps(40, 40, |_, _| 0);
    let g = grid((330, 330), &["00", "00"], (0, 0), StampMode::Terraced);
    let stamps = stamps_of(4, &g, &maps);
    let chunk = generate_chunk_stamped(
        WorldCell::new(330, 330).chunk(),
        &maps,
        &RoadNet::default(),
        &stamps,
    );
    let (x, y) = WorldCell::new(330, 330).in_chunk();
    assert_eq!(chunk.flags(x, y) & WATER, 0);
    let (x, y) = WorldCell::new(326, 330).in_chunk();
    assert_ne!(chunk.flags(x, y) & WATER, 0, "the apron is still the sea");
}

#[test]
fn stamped_chunks_agree_with_their_neighbours_and_with_themselves() {
    let maps = placeholder_maps();
    let file = file();
    let roads = RoadNet::of(&file);
    let stamps = Stamps::of(192, &file, &maps);
    for stamp in &stamps.stamps {
        for coord in chunks_over(stamp) {
            let a = generate_chunk_stamped(coord, &maps, &roads, &stamps);
            let b = generate_chunk_stamped(coord, &maps, &roads, &Stamps::of(192, &file, &maps));
            assert_eq!(a, b, "{coord:?}");
            // Every cell's height matches what the stamps give for it, so a
            // chunk's edge cells agree with the chunk next door.
            for y in 0..CHUNK_SIZE as u32 {
                for x in 0..CHUNK_SIZE as u32 {
                    assert_eq!(a.height(x, y), stamps.height(coord.cell(x, y), &maps));
                }
            }
        }
    }
}

#[test]
fn each_road_leaves_its_gate_straight_out_through_the_apron() {
    let file = file();
    let roads = RoadNet::of(&file);
    let line = roads.line("falls", "yhlgrym").unwrap();
    let (gate, exit) = gate_exit(&file, "yhlgrym", "falls").unwrap();
    assert_eq!(line.end(), gate);
    assert_eq!(line.points[line.points.len() - 2], exit);
    // Yhlgrym's gate is on the grid's north side: the road leaves north.
    assert_eq!(exit, gate.offset(0, -GATE_EXIT));
    let (gate, exit) = gate_exit(&file, "sthepenhall", "falls").unwrap();
    assert_eq!(
        exit,
        gate.offset(-GATE_EXIT, 0),
        "Sthepenhall's gate faces west"
    );
    assert_eq!(roads.line("falls", "sthepenhall").unwrap().end(), gate);
}

#[test]
fn the_slice_towns_stamp_into_the_generated_world_and_reach_their_roads() {
    let maps = placeholder_maps();
    let file = file();
    for seed in [0, 1, 7, 192, u64::MAX] {
        assert_eq!(stamp_problems(seed, &file, &maps), vec![], "seed {seed}");
    }
}

#[test]
fn every_site_reaches_a_gate_and_the_gate_reaches_the_road_on_the_ground() {
    let maps = placeholder_maps();
    let file = file();
    let roads = RoadNet::of(&file);
    let stamps = Stamps::of(192, &file, &maps);
    let mut ground = Ground::new(&maps, &roads, &stamps);
    for stamp in &stamps.stamps {
        assert!(["sthepenhall", "yhlgrym", "falls"].contains(&stamp.place.as_str()));
        let (lo, hi) = stamp.reserved_bounds();
        // From the first gate alone, so that every gate joins the others.
        let reached = ground.reach(&stamp.gate_cells()[..1], (lo, hi));
        for (site, &cell) in &stamp.sites {
            assert!(
                reached.contains(&stamp.world_cell(cell)),
                "{} {site}",
                stamp.place
            );
        }
        // From the gate, the walk reaches the road's cell just past the
        // apron, where it leaves the town.
        let other = match stamp.place.as_str() {
            "yhlgrym" => "atzhaim",
            "falls" => "yhlgrym",
            _ => "falls",
        };
        let (_, exit) = gate_exit(&file, &stamp.place, other).unwrap();
        let wide = (lo.offset(-2, -2), hi.offset(2, 2));
        let reached = ground.reach(&stamp.gate_cells(), wide);
        assert!(reached.contains(&exit), "{} reaches its road", stamp.place);
        assert_ne!(ground.cell(exit).1 & ROAD, 0);
        // The footprint holds no road cells: the stamp replaced them.
        for y in 0..stamp.depth {
            for x in 0..stamp.width {
                let flags = ground.cell(stamp.origin.offset(x, y)).1;
                assert_eq!(flags & ROAD, 0);
                assert_ne!(flags & STAMP, 0);
            }
        }
    }
}

#[test]
fn a_road_climbing_out_of_a_lifted_town_takes_stairs() {
    // A town 12 steps above flat ground, more than the apron can take: the
    // road down from its gate grades with stairs and still joins.
    let maps = maps(60, 60, |_, _| 100);
    let mut file = file();
    let yhl = file
        .towns
        .iter_mut()
        .find(|t| t.place == "yhlgrym")
        .unwrap();
    // Move Yhlgrym onto the test maps and lift it.
    yhl.origin = (900, 900);
    yhl.height = yhl
        .height
        .iter()
        .map(|row| {
            let n = row.len();
            vec!["12"; n].join(" ")
        })
        .collect();
    yhl.stamp = StampMode::Draped;
    let roads = RoadNet::of(&file);
    let stamps = Stamps::of(0, &file, &maps);
    let mut ground = Ground::new(&maps, &roads, &stamps);
    let stamp = stamps.stamps.iter().find(|s| s.place == "yhlgrym").unwrap();
    let (gate, exit) = gate_exit(&file, "yhlgrym", "atzhaim").unwrap();
    let wide = {
        let (lo, hi) = stamp.reserved_bounds();
        (lo.offset(-2, -2), hi.offset(2, 2))
    };
    let reached = ground.reach(&[gate], wide);
    assert!(reached.contains(&exit));
    let next = gate.offset(0, -1);
    assert_ne!(ground.cell(next).1 & STAIRS, 0, "stairs off the wall");
}

/// The stamp check reports a town cut off on the ground and a road through
/// a town.
#[test]
fn a_town_cut_off_or_crossed_by_a_road_is_reported() {
    let maps = placeholder_maps();
    // A wall of 9-step cells across Yhlgrym, with no ramp: the south half
    // can no longer be reached from the North Gate.
    let mut cut_off = file();
    let yhl = cut_off
        .towns
        .iter_mut()
        .find(|t| t.place == "yhlgrym")
        .unwrap();
    let width = yhl.width() as usize;
    yhl.height[5] = "9".repeat(width);
    yhl.height[6] = "0".repeat(width);
    // Sthepenhall's grid slid onto the falls road a little way out.
    let mut crossed = file();
    let line = RoadNet::of(&crossed)
        .line("falls", "sthepenhall")
        .unwrap()
        .points[8];
    let st = crossed
        .towns
        .iter_mut()
        .find(|t| t.place == "sthepenhall")
        .unwrap();
    st.origin = (line.x - 5, line.y - 5);

    let problems = stamp_problems(192, &cut_off, &maps);
    assert!(
        problems.iter().any(|p| matches!(p,
            StampProblem::SiteCutOff { place, .. } if place == "yhlgrym")),
        "{problems:?}"
    );
    let problems = stamp_problems(192, &crossed, &maps);
    assert!(
        problems.iter().any(|p| matches!(p,
            StampProblem::RoadCrossesTown { place, .. } if place == "sthepenhall")),
        "{problems:?}"
    );
}
