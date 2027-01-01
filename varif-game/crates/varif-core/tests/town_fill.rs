//! Town fill from a town kit (C2 step 33): lots (`+`) inside a town grid
//! fill with streets joining every site to a gate, and house blocks.

mod common;
use common::FIRST_LEG;
use std::collections::BTreeMap;
use varif_core::{
    fill_town, load_world, parse_world_file, FillCell, StampMode, Stamps, TownGrid, WorldMaps, LOT,
};

fn placeholder_maps() -> WorldMaps {
    WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        include_str!("../../../data/world/maps/biome_table.ron"),
    )
    .unwrap()
}

const SIZE: usize = 200;

/// A 200 x 200 test town with only walls, gates, sites, a temple block, a
/// painted plaza and a raised terrace with stairs painted; every other cell
/// is a lot.
fn test_town(place: &str) -> (TownGrid, Vec<(u32, u32)>) {
    let mut walk = vec![vec![LOT; SIZE]; SIZE];
    let mut height = vec![vec![0i16; SIZE]; SIZE];
    let mut ramp = vec![vec!['.'; SIZE]; SIZE];
    for i in 0..SIZE {
        walk[0][i] = '#';
        walk[SIZE - 1][i] = '#';
        walk[i][0] = '#';
        walk[i][SIZE - 1] = '#';
    }
    // Gates: west and north.
    let gates = vec![(0u32, 100u32), (120, 0)];
    for &(x, y) in &gates {
        walk[y as usize][x as usize] = '.';
    }
    // A temple block (a landmark) with its door in front.
    for row in walk.iter_mut().take(95).skip(80) {
        for cell in row.iter_mut().take(100).skip(80) {
            *cell = '#';
        }
    }
    // A painted plaza.
    for row in walk.iter_mut().take(150).skip(140) {
        for cell in row.iter_mut().take(50).skip(40) {
            *cell = '.';
        }
    }
    // A terrace four steps up, walled but for its stairs on the south side.
    for row in height.iter_mut().take(80).skip(20) {
        for cell in row.iter_mut().take(190).skip(140) {
            *cell = 4;
        }
    }
    for cell in walk[80].iter_mut().take(190).skip(140) {
        *cell = '#';
    }
    walk[80][165] = LOT;
    walk[80][166] = LOT;
    ramp[80][165] = 'r';
    ramp[80][166] = 'r';
    ramp[79][165] = 'r';
    ramp[79][166] = 'r';
    // An inner wall across the south of the town with one gap.
    for (x, cell) in walk[170].iter_mut().enumerate().take(SIZE - 1).skip(1) {
        if x != 60 {
            *cell = '#';
        }
    }
    let mut sites = BTreeMap::new();
    sites.insert("west-gate".to_string(), (0, 100));
    sites.insert("north-gate".to_string(), (120, 0));
    sites.insert("temple".to_string(), (90, 96));
    sites.insert("market".to_string(), (45, 145));
    sites.insert("krypt".to_string(), (170, 40));
    sites.insert("inn".to_string(), (30, 30));
    sites.insert("smithy".to_string(), (110, 130));
    sites.insert("baths".to_string(), (180, 150));
    sites.insert("docks".to_string(), (100, 190));
    sites.insert("shrine".to_string(), (12, 185));
    sites.insert("tower".to_string(), (195, 5));
    sites.insert("well".to_string(), (60, 60));
    let rows = |layer: &Vec<Vec<char>>| -> Vec<String> {
        layer.iter().map(|r| r.iter().collect()).collect()
    };
    let grid = TownGrid {
        place: place.to_string(),
        origin: (0, 0),
        height: height
            .iter()
            .map(|r| varif_core::write_height_row(r))
            .collect(),
        walkable: rows(&walk),
        ramp: rows(&ramp),
        sites,
        notes: String::new(),
        buildings: Default::default(),
        stamp: StampMode::Terraced,
        base: 0,
        cliff: None,
    };
    (grid, gates)
}

/// A true-scale town fills its lots with streets joining every site to a
/// gate and with house lots, leaving painted cells as they were.
#[test]
fn a_true_scale_town_fills_with_streets_joining_every_site_to_a_gate() {
    let (grid, gates) = test_town("testburg");
    let fill = fill_town(&grid, &gates);
    let filled = &fill.grid;
    assert!(filled.walkable.iter().all(|row| !row.contains(LOT)));
    let reached = filled.reachable_from(&gates);
    for (site, &(x, y)) in &grid.sites {
        assert!(reached[y as usize][x as usize], "{site} cut off");
    }
    // Every street the kit made is reached from a gate: no dead pieces.
    for y in 0..SIZE as u32 {
        for x in 0..SIZE as u32 {
            if fill.cell(x, y) == FillCell::Street {
                assert!(reached[y as usize][x as usize], "street ({x}, {y}) cut off");
            }
        }
    }
    // The terrace's site is reached up its stairs.
    assert_eq!(filled.height_at(170, 40), Some(4));

    // Painted cells stay as they were.
    assert_eq!(fill.grid.height, grid.height);
    assert_eq!(fill.grid.ramp, grid.ramp);
    assert_eq!(fill.grid.sites, grid.sites);
    for y in 0..SIZE {
        let raw: Vec<char> = grid.walkable[y].chars().collect();
        let out: Vec<char> = fill.grid.walkable[y].chars().collect();
        for x in 0..SIZE {
            if raw[x] != LOT {
                assert_eq!(raw[x], out[x], "({x}, {y})");
                assert_eq!(fill.cell(x as u32, y as u32), FillCell::Painted);
            }
        }
    }

    // Most lots become houses, in lots of about four cells by four.
    let (mut street, mut house) = (0u32, 0u32);
    let mut per_lot: BTreeMap<u32, u32> = BTreeMap::new();
    for y in 0..SIZE as u32 {
        for x in 0..SIZE as u32 {
            match fill.cell(x, y) {
                FillCell::Street => street += 1,
                FillCell::House(n) => {
                    house += 1;
                    *per_lot.entry(n).or_default() += 1;
                }
                FillCell::Painted => {}
            }
        }
    }
    assert!(house > street, "{house} house cells, {street} street cells");
    assert!(street > 4000, "streets cover the town: {street}");
    assert_eq!(per_lot.len() as u32, fill.house_lots());
    assert!(
        per_lot.values().all(|&n| n <= 16),
        "a house lot is at most 4 x 4"
    );
}

#[test]
fn the_fill_is_the_same_on_every_run_and_differs_by_town() {
    let (grid, gates) = test_town("testburg");
    let a = fill_town(&grid, &gates);
    let b = fill_town(&grid, &gates);
    assert_eq!(a, b);
    let (other, gates) = test_town("otherburg");
    let c = fill_town(&other, &gates);
    assert_ne!(
        a.grid.walkable, c.grid.walkable,
        "another town, another plan"
    );
}

#[test]
fn a_grid_with_no_lots_is_left_alone() {
    let file = parse_world_file(FIRST_LEG).unwrap();
    for grid in &file.towns {
        let fill = fill_town(grid, &[]);
        assert_eq!(&fill.grid, grid);
        assert!(fill.cells.iter().all(|c| *c == FillCell::Painted));
    }
}

/// Yhlgrym with its open cells, but its sites, made into lots.
fn yhlgrym_with_lots() -> varif_core::WorldFile {
    let mut file = parse_world_file(FIRST_LEG).unwrap();
    let grid = file
        .towns
        .iter_mut()
        .find(|t| t.place == "yhlgrym")
        .unwrap();
    let sites: Vec<(u32, u32)> = grid.sites.values().copied().collect();
    for (y, row) in grid.walkable.iter_mut().enumerate() {
        *row = row
            .chars()
            .enumerate()
            .map(|(x, c)| {
                if c == '.' && !sites.contains(&(x as u32, y as u32)) {
                    LOT
                } else {
                    c
                }
            })
            .collect();
    }
    file
}

#[test]
fn a_town_with_lots_loads_filled_and_every_site_is_reached() {
    let file = yhlgrym_with_lots();
    let text = varif_core::world_file_text(&file);
    assert!(text.contains('+'));
    let world = load_world(&text).unwrap();
    let place = world.place(world.find_place("yhlgrym").unwrap()).unwrap();
    let grid = place.grid.as_ref().unwrap();
    assert!(grid.walkable.iter().all(|row| !row.contains(LOT)));
}

#[test]
fn a_stamp_stands_on_its_filled_grid() {
    let maps = placeholder_maps();
    let file = yhlgrym_with_lots();
    let stamps = Stamps::of(192, &file, &maps);
    assert!(varif_core::stamp_problems(192, &file, &maps).is_empty());
    let raw = file.towns.iter().find(|t| t.place == "yhlgrym").unwrap();
    let stamp = stamps.stamps.iter().find(|s| s.place == "yhlgrym").unwrap();
    let gates: Vec<(u32, u32)> = vec![raw.site_cell("gate").unwrap()];
    let fill = fill_town(raw, &gates);
    for y in 0..raw.depth() {
        for x in 0..raw.width() {
            let cell = stamp.world_cell((x, y));
            let Some(varif_core::StampCell::Footprint { walkable, .. }) = stamp.cell(cell, || 0)
            else {
                panic!("in the footprint");
            };
            assert_eq!(walkable, fill.grid.walkable(x, y), "({x}, {y})");
            // The view builds its houses on the kit's lots (step 63).
            let lot = match fill.cell(x, y) {
                FillCell::House(n) => Some(n),
                _ => None,
            };
            assert_eq!(stamp.house_lot(cell), lot, "({x}, {y})");
        }
    }
}
