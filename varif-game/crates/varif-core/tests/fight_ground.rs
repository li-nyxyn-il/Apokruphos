//! Fights on real ground (Pixel Vista roadmap step 51, spec §5.6): a fight's
//! grid read from the generated chunks, with ledges as walls between cells.

use varif_core::combat::{Cell, FightGrid};
use varif_core::{
    cell_walkable, cells_join, generate_chunk, map_cell_centre, BiomeMap, BiomeTable, Chunk,
    ChunkCoord, HeightMap, MapCell, MapGrid, WorldCell, WorldMaps,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");

/// The committed placeholder maps of the slice route (step 27).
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

/// Steep test maps at scale 24 (31 cells a pixel): 4 by 2 pixels, 100 m on
/// the left half and 300 m on the right: about 6 steps a cell between the
/// centres of the middle two pixels, 46 and 77 cells in (as in the chunk
/// tests).
fn steep_maps() -> WorldMaps {
    let grid = MapGrid::new("test", Some(24), (0, 0), 4, 2).unwrap();
    let grey = (0..8)
        .map(|i| HeightMap::grey_for(0, 8000, if i % 4 < 2 { 100 } else { 300 }))
        .collect();
    WorldMaps {
        height: HeightMap::new(grid, 0, 8000, grey),
        biome: BiomeMap::new(grid, &[Some(0); 8]),
        table: BiomeTable::from_text(TABLE).unwrap(),
        overlay: None,
        edits: varif_core::TerrainEdits::new(),
        water: Default::default(),
        streams: Default::default(),
        landforms: Default::default(),
    }
}

/// Every chunk a `width × height` rectangle from `origin` touches.
fn chunks_under(seed: u64, maps: &WorldMaps, origin: WorldCell, w: i32, h: i32) -> Vec<Chunk> {
    let first = origin.chunk();
    let last = WorldCell::new(origin.x + w - 1, origin.y + h - 1).chunk();
    let mut chunks = Vec::new();
    for y in first.y..=last.y {
        for x in first.x..=last.x {
            chunks.push(generate_chunk(seed, ChunkCoord::new(x, y), maps));
        }
    }
    chunks
}

/// The height and flags of a world cell, from the chunks.
fn ground_at(chunks: &[Chunk], cell: WorldCell) -> (i16, u8) {
    let chunk = chunks.iter().find(|c| c.coord == cell.chunk()).unwrap();
    let (x, y) = cell.in_chunk();
    (chunk.height(x, y), chunk.flags(x, y))
}

const SIZE: i32 = 24;

/// Builds the fight at `origin` and checks it against the ground cell by
/// cell: standing room where a person can stand, a wall exactly where two
/// next-door cells do not join, and no path that crosses one. Returns how
/// many walls the fight has.
fn check_fight(maps: &WorldMaps, origin: WorldCell) -> usize {
    let chunks = chunks_under(7, maps, origin, SIZE, SIZE);
    let grid = FightGrid::from_ground(origin, SIZE as u32, SIZE as u32, &chunks);
    assert_eq!(grid.origin, Some(origin));
    for y in 0..SIZE {
        for x in 0..SIZE {
            let cell = Cell::new(x, y);
            let here = ground_at(&chunks, grid.world_cell(cell).unwrap());
            assert_eq!(grid.walkable(cell), cell_walkable(here.1), "{cell:?}");
            for next in [Cell::new(x + 1, y), Cell::new(x, y + 1)] {
                if !grid.walkable(cell) || !grid.walkable(next) {
                    continue;
                }
                let there = ground_at(&chunks, grid.world_cell(next).unwrap());
                assert_eq!(grid.walled(cell, next), !cells_join(here, there));
            }
        }
    }
    // No path ever steps across a wall or off standing room.
    let from = (0..SIZE)
        .flat_map(|y| (0..SIZE).map(move |x| Cell::new(x, y)))
        .find(|&cell| grid.walkable(cell))
        .unwrap();
    for to in grid.costs_from(from, u32::MAX).into_keys() {
        let mut at = from;
        for step in grid.path(from, to).unwrap() {
            assert!(grid.walkable(step));
            if at.x == step.x || at.y == step.y {
                assert!(!grid.walled(at, step), "{at:?} to {step:?}");
            }
            at = step;
        }
    }
    grid.walls.len()
}

#[test]
fn a_fight_on_the_slice_route_matches_its_ground() {
    // The three towns of the slice route: Atzhaim, Yhlgrym, Sthepenhall.
    let maps = placeholder_maps();
    for place in [(1386, 1054), (1226, 1161), (1117, 1303)] {
        let centre = map_cell_centre(MapCell::new(place.0, place.1));
        check_fight(
            &maps,
            WorldCell::new(centre.x - SIZE / 2, centre.y - SIZE / 2),
        );
    }
}

#[test]
fn a_fight_on_a_steep_slope_is_walled_along_its_ledges() {
    // Cells 50 to 73 across: the middle of the slope.
    let walls = check_fight(&steep_maps(), WorldCell::new(50, 10));
    assert!(walls > 0, "a slope of 6 steps a cell is all ledges");
}

#[test]
fn the_same_ground_gives_the_same_fight() {
    let maps = placeholder_maps();
    let centre = map_cell_centre(MapCell::new(1226, 1161));
    let chunks = chunks_under(7, &maps, centre, 16, 16);
    let a = FightGrid::from_ground(centre, 16, 16, &chunks);
    let b = FightGrid::from_ground(centre, 16, 16, &chunks);
    assert_eq!(a, b);
}
