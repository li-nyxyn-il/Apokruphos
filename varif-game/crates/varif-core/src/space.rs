//! One world frame: the cells of the whole world, the 32 x 32 chunks they
//! are generated in, and the map cells (one pixel of the strategic map) that
//! the height and biome maps are painted on.
//!
//! Every position in the generated world is a [`WorldCell`], two `i32`s. The
//! world is the strategic map, 2770 x 2316 map cells, at
//! [`CELLS_PER_MAP_CELL`] cells to a map cell, so about 2.1 million by 1.7
//! million cells: well inside `i32`. A town grid sits in this frame at its
//! `origin` ([`crate::TownGrid::origin`]), so cell `(x, y)` of a town is world
//! cell `origin + (x, y)`.
//!
//! Conversions floor, so a negative cell (west of or above the map) still
//! lands in the chunk and map cell that hold it.

use crate::knowledge::MapCell;
use serde::{Deserialize, Serialize};

/// The width of the strategic map, in map cells (`umbara_roads_only.png`,
/// see the header of `map_layout.ron`).
pub const MAP_WIDTH: u32 = 2770;
/// The height of the strategic map, in map cells.
pub const MAP_HEIGHT: u32 = 2316;

/// World cells to one map cell (one pixel of the strategic map), along each
/// side. Casimir, 10 Dec 2026: 744, so that a pixel of the 4x height and
/// biome maps is 186 whole cells. At 2,400 cells a league that is about 3.23
/// map cells a league.
pub const CELLS_PER_MAP_CELL: i32 = 744;

/// The side of a chunk, in cells. Game chunks are 32 x 32 cells, the size of
/// the road chunk sets (Bevy world page, Chunk streaming, 1 Dec 2026).
pub const CHUNK_SIZE: i32 = 32;

/// One cell of the world, by column and row, in the one world frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WorldCell {
    pub x: i32,
    pub y: i32,
}

impl WorldCell {
    pub const fn new(x: i32, y: i32) -> WorldCell {
        WorldCell { x, y }
    }

    /// The chunk that holds this cell.
    pub fn chunk(self) -> ChunkCoord {
        ChunkCoord::new(
            self.x.div_euclid(CHUNK_SIZE),
            self.y.div_euclid(CHUNK_SIZE),
        )
    }

    /// Where this cell sits inside its chunk: `0..CHUNK_SIZE` each way.
    pub fn in_chunk(self) -> (u32, u32) {
        (
            self.x.rem_euclid(CHUNK_SIZE) as u32,
            self.y.rem_euclid(CHUNK_SIZE) as u32,
        )
    }

    /// The map cell (strategic-map pixel) that holds this cell.
    pub fn map_cell(self) -> MapCell {
        MapCell::new(
            self.x.div_euclid(CELLS_PER_MAP_CELL),
            self.y.div_euclid(CELLS_PER_MAP_CELL),
        )
    }

    /// Where this cell sits inside its map cell: `0..CELLS_PER_MAP_CELL`
    /// each way.
    pub fn in_map_cell(self) -> (u32, u32) {
        (
            self.x.rem_euclid(CELLS_PER_MAP_CELL) as u32,
            self.y.rem_euclid(CELLS_PER_MAP_CELL) as u32,
        )
    }

    /// The cell `dx` columns and `dy` rows away.
    pub fn offset(self, dx: i32, dy: i32) -> WorldCell {
        WorldCell::new(self.x + dx, self.y + dy)
    }
}

/// One 32 x 32 chunk of the world, by column and row of chunks. Chunk
/// `(0, 0)` holds cells `0..32` each way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ChunkCoord {
    pub x: i32,
    pub y: i32,
}

impl ChunkCoord {
    pub const fn new(x: i32, y: i32) -> ChunkCoord {
        ChunkCoord { x, y }
    }

    /// The chunk's top-left cell, its cell `(0, 0)`.
    pub fn origin(self) -> WorldCell {
        WorldCell::new(self.x * CHUNK_SIZE, self.y * CHUNK_SIZE)
    }

    /// The world cell at `(x, y)` inside this chunk.
    pub fn cell(self, x: u32, y: u32) -> WorldCell {
        self.origin().offset(x as i32, y as i32)
    }
}

/// The top-left world cell of a map cell.
pub fn map_cell_origin(cell: MapCell) -> WorldCell {
    WorldCell::new(cell.x * CELLS_PER_MAP_CELL, cell.y * CELLS_PER_MAP_CELL)
}

/// The world cell at the middle of a map cell (rounded toward its top-left,
/// as 744 is even).
pub fn map_cell_centre(cell: MapCell) -> WorldCell {
    map_cell_origin(cell).offset(CELLS_PER_MAP_CELL / 2, CELLS_PER_MAP_CELL / 2)
}

/// True if the map cell lies on the strategic map.
pub fn on_the_map(cell: MapCell) -> bool {
    cell.x >= 0 && cell.y >= 0 && (cell.x as u32) < MAP_WIDTH && (cell.y as u32) < MAP_HEIGHT
}
