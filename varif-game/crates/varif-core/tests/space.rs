//! The one world frame (C2 step 25): world cells, 32 x 32 chunks and map
//! cells, and the check that each town grid stands in its place's map cell.

mod common;
use common::FIRST_LEG;
use varif_core::{
    load_world, map_cell_centre, map_cell_origin, map_layout_warnings, on_the_map, ChunkCoord,
    DataWarning, MapCell, WorldCell, CELLS_PER_MAP_CELL, CHUNK_SIZE, MAP_HEIGHT, MAP_WIDTH,
};

const LAYOUT: &str = include_str!("../../../data/map_layout.ron");

/// Cells spread over the world and around it, negatives and borders included.
fn sample_cells() -> Vec<WorldCell> {
    let mut cells = Vec::new();
    for x in [
        -1_000_000, -745, -744, -33, -32, -31, -1, 0, 1, 31, 32, 743, 744, 912_144,
    ] {
        for y in [
            -1_000_000, -744, -32, -1, 0, 1, 31, 32, 744, 863_784, 1_723_103,
        ] {
            cells.push(WorldCell::new(x, y));
        }
    }
    cells
}

#[test]
fn a_cell_goes_back_to_itself_through_its_chunk() {
    for cell in sample_cells() {
        let (x, y) = cell.in_chunk();
        assert!(x < CHUNK_SIZE as u32 && y < CHUNK_SIZE as u32);
        assert_eq!(cell.chunk().cell(x, y), cell, "{cell:?}");
    }
}

#[test]
fn a_cell_goes_back_to_itself_through_its_map_cell() {
    for cell in sample_cells() {
        let (x, y) = cell.in_map_cell();
        assert!(x < CELLS_PER_MAP_CELL as u32 && y < CELLS_PER_MAP_CELL as u32);
        assert_eq!(
            map_cell_origin(cell.map_cell()).offset(x as i32, y as i32),
            cell,
            "{cell:?}"
        );
    }
}

#[test]
fn a_chunk_and_a_map_cell_go_back_to_themselves() {
    for (x, y) in [(-5, -5), (-1, 0), (0, 0), (1, 1), (28_500, 26_900)] {
        let chunk = ChunkCoord::new(x, y);
        assert_eq!(chunk.origin().chunk(), chunk);
        assert_eq!(chunk.cell(31, 31).chunk(), chunk);
        let map = MapCell::new(x, y);
        assert_eq!(map_cell_origin(map).map_cell(), map);
        assert_eq!(map_cell_centre(map).map_cell(), map);
    }
}

#[test]
fn the_borders_fall_on_the_right_side() {
    assert_eq!(WorldCell::new(31, 0).chunk(), ChunkCoord::new(0, 0));
    assert_eq!(WorldCell::new(32, 0).chunk(), ChunkCoord::new(1, 0));
    assert_eq!(WorldCell::new(-1, -1).chunk(), ChunkCoord::new(-1, -1));
    assert_eq!(WorldCell::new(-1, -1).in_chunk(), (31, 31));
    assert_eq!(WorldCell::new(743, 744).map_cell(), MapCell::new(0, 1));
    assert_eq!(WorldCell::new(-1, 0).map_cell(), MapCell::new(-1, 0));
}

#[test]
fn a_map_cell_is_a_whole_number_of_chunks_and_height_map_pixels() {
    // 744 cells: 23.25 chunks, so chunk borders and map-cell borders do not
    // line up, and nothing may assume they do.
    assert_eq!(CELLS_PER_MAP_CELL, 744);
    assert_eq!(
        CELLS_PER_MAP_CELL % 4,
        0,
        "a 4x map pixel is 186 whole cells"
    );
    assert_eq!(CELLS_PER_MAP_CELL / 4, 186);
}

#[test]
fn the_whole_world_fits_in_i32_cells() {
    let far = map_cell_origin(MapCell::new(MAP_WIDTH as i32, MAP_HEIGHT as i32));
    assert_eq!(far, WorldCell::new(2_060_880, 1_723_104));
    assert!(on_the_map(MapCell::new(0, 0)));
    assert!(on_the_map(MapCell::new(2769, 2315)));
    assert!(!on_the_map(MapCell::new(2770, 0)));
    assert!(!on_the_map(MapCell::new(0, -1)));
}

#[test]
fn every_town_stands_in_its_places_map_cell() {
    let world = load_world(FIRST_LEG).unwrap();
    let warnings = map_layout_warnings(&world, LAYOUT, MAP_WIDTH, MAP_HEIGHT).unwrap();
    assert_eq!(warnings, Vec::new());
    let yhlgrym = world.find_place("yhlgrym").unwrap();
    let grid = world.places[yhlgrym.index()].grid.as_ref().unwrap();
    assert_eq!(grid.origin_cell().map_cell(), MapCell::new(1226, 1161));
    assert_eq!(
        grid.world_cell((3, 2)),
        WorldCell::new(grid.origin.0 + 3, grid.origin.1 + 2)
    );
}

#[test]
fn a_town_away_from_its_places_map_cell_is_a_warning() {
    let world = load_world(FIRST_LEG).unwrap();
    let moved = LAYOUT.replace("\"yhlgrym\": (1226, 1161)", "\"yhlgrym\": (1226, 1162)");
    assert_ne!(moved, LAYOUT);
    let warnings = map_layout_warnings(&world, &moved, MAP_WIDTH, MAP_HEIGHT).unwrap();
    assert_eq!(
        warnings,
        vec![DataWarning::TownOffItsMapCell {
            place: "yhlgrym".to_string(),
            origin: (912_144, 863_784),
            map_cell: (1226, 1161),
            laid_at: (1226, 1162),
        }]
    );
    assert!(warnings[0].to_string().contains("times 744"));
}
