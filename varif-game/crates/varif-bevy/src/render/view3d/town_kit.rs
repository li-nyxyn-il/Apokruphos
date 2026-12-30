//! Towns as stand-in boxes (Pixel Vista roadmap step 63), as Casimir asked
//! (16 Dec): until the CC0 building kit, every blocked cell of a town
//! stamp's footprint is raised into a box on the ground the near terrain
//! draws.
//!
//! - **Buildings.** Those painted by hand and the town kit's house lots
//!   (step 33, [`Stamp::house_lot`]) each become one block: sandstone walls
//!   and a dark roof, with the storeys the grid gives it or else one or two
//!   by a draw from the town and the lot, so a street reads as a row of
//!   separate houses. A building painted by hand has a label that names it
//!   and its town, which shows at the foot of the view beside it
//!   ([`super::town_labels`]).
//! - **Walls.** Other blocked cells become ashlar blocks [`WALL_RISE`] high.
//!
//! The boxes are built into each chunk's own terrain mesh, from the same
//! cell heights, so they stream, move with the floating origin and outline
//! with the ground. They change nothing a person can reach: open cells stay
//! open, so every site stays reachable as the town check makes sure.
//! PLACEHOLDER: the building kit (CC0 pieces on the same footprints)
//! replaces them.

use varif_core::{ChunkCoord, Stamp, TownCell, WorldCell, WorldGen, CHUNK_SIZE};

use super::surface::{SURFACE_ID_BUILDING_BASE, SURFACE_ID_WALL};
use super::terrain::{Neighbourhood, TerrainMesh, CELL_METRES, STEP_HEIGHT};
use crate::render::palette::Palette;

/// A house storey's height, in metres. PLACEHOLDER.
pub const STOREY: f32 = 3.2;

/// How high a hand-painted wall rises, in metres. PLACEHOLDER.
pub const WALL_RISE: f32 = 4.0;

/// What a blocked footprint cell is built as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    /// A building painted by hand or a house of the town kit, by lot.
    House(u32),
    /// A blocked cell painted by hand.
    Wall,
}

/// What `cell` is built as, if it is a blocked cell of a town's footprint.
pub fn block_at(gen: &WorldGen, cell: WorldCell) -> Option<(&Stamp, Block)> {
    let stamp = gen.stamps.footprint(cell)?;
    if stamp.town_cell(cell)? != TownCell::Blocked {
        return None;
    }
    let block = stamp.house_lot(cell).map_or(Block::Wall, Block::House);
    Some((stamp, block))
}

/// How many storeys a house has: one or two, drawn from its town and lot.
pub fn storeys(place: &str, lot: u32) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in place.bytes().chain(lot.to_le_bytes()) {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    1 + (hash >> 16) % 2
}

/// How far above its cell's ground a block's top stands, in metres.
pub fn rise(stamp: &Stamp, block: Block) -> f32 {
    match block {
        Block::House(lot) => {
            let given = stamp.building(lot).and_then(|building| building.storeys);
            STOREY * given.unwrap_or_else(|| storeys(&stamp.place, lot)) as f32
        }
        Block::Wall => WALL_RISE,
    }
}

/// Adds the town blocks standing in chunk `coord` to its terrain `mesh`,
/// with `n` the chunks round it.
pub fn add_town_blocks(
    gen: &WorldGen,
    coord: ChunkCoord,
    n: &Neighbourhood,
    palette: &Palette,
    mesh: &mut TerrainMesh,
) {
    let (sandstone, roof, ashlar, ashlar_top) = (
        palette.swatch("Sandstone"),
        palette.swatch("Bronze Dark"),
        palette.swatch("Cold Ashlar"),
        palette.swatch("Granite Lit"),
    );
    let corner = coord.origin();
    let side = CHUNK_SIZE;
    let top_of = |x: i32, y: i32| -> Option<(Block, f32)> {
        let (stamp, block) = block_at(gen, corner.offset(x, y))?;
        let (height, _) = n.cell(x, y);
        Some((block, f32::from(height) * STEP_HEIGHT + rise(stamp, block)))
    };
    for y in 0..side {
        for x in 0..side {
            let Some((block, top)) = top_of(x, y) else {
                continue;
            };
            let (wall, lid, id) = match block {
                Block::House(lot) => (
                    sandstone,
                    roof,
                    SURFACE_ID_BUILDING_BASE + (lot % 64_000) as u16,
                ),
                Block::Wall => (ashlar, ashlar_top, SURFACE_ID_WALL),
            };
            let (x0, x1) = (x as f32 * CELL_METRES, (x + 1) as f32 * CELL_METRES);
            let (z0, z1) = (y as f32 * CELL_METRES, (y + 1) as f32 * CELL_METRES);
            mesh.triangle(
                [[x0, top, z0], [x0, top, z1], [x1, top, z1]],
                [0.0, 1.0, 0.0],
                lid,
                id,
                0,
            );
            mesh.triangle(
                [[x0, top, z0], [x1, top, z1], [x1, top, z0]],
                [0.0, 1.0, 0.0],
                lid,
                id,
                0,
            );
            // The four sides, down to whatever stands next door: the same
            // block's own top, or else the lower ground.
            let (ground, _) = n.cell(x, y);
            let sides = [
                ((1, 0), [1.0, 0.0, 0.0], [x1, z1], [x1, z0]),
                ((-1, 0), [-1.0, 0.0, 0.0], [x0, z0], [x0, z1]),
                ((0, 1), [0.0, 0.0, 1.0], [x0, z1], [x1, z1]),
                ((0, -1), [0.0, 0.0, -1.0], [x1, z0], [x0, z0]),
            ];
            for ((dx, dy), normal, a, b) in sides {
                let bottom = match top_of(x + dx, y + dy) {
                    Some((next, next_top)) if next == block => next_top,
                    _ => {
                        let (next, _) = n.cell(x + dx, y + dy);
                        f32::from(ground.min(next)) * STEP_HEIGHT
                    }
                };
                if bottom >= top {
                    continue;
                }
                let (pa, pb) = ([a[0], top, a[1]], [b[0], top, b[1]]);
                let (qa, qb) = ([a[0], bottom, a[1]], [b[0], bottom, b[1]]);
                mesh.triangle([pa, qa, qb], normal, wall, id, 0);
                mesh.triangle([pa, qb, pb], normal, wall, id, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::view3d::ground::tests::slice_ground;
    use std::sync::Arc;

    #[test]
    fn a_town_s_blocked_cells_stand_as_blocks_and_its_open_cells_stay_open() {
        let gen = slice_ground();
        let stamp = gen
            .stamps
            .stamps
            .iter()
            .find(|s| s.place == "sthepenhall")
            .expect("Sthepenhall has a stamp");
        // The chunk holding Sthepenhall's middle.
        let middle = stamp.world_cell((stamp.width as u32 / 2, stamp.depth as u32 / 2));
        let coord = middle.chunk();
        let n = Neighbourhood::gather(coord, |c| Some(Arc::new(gen.chunk(c)))).unwrap();
        let palette = crate::render::palette::Palette::bundled();
        let mut mesh = TerrainMesh::default();
        add_town_blocks(&gen, coord, &n, &palette, &mut mesh);

        let corner = coord.origin();
        let mut blocked = 0;
        for y in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                let cell = corner.offset(x, y);
                let Some(open) = stamp.walkable_at(cell) else {
                    continue;
                };
                // A top stands over every blocked cell, none over an open one.
                let (lo, hi) = (x as f32 * CELL_METRES, (x + 1) as f32 * CELL_METRES);
                let (zlo, zhi) = (y as f32 * CELL_METRES, (y + 1) as f32 * CELL_METRES);
                let (ground, _) = n.cell(x, y);
                let roofed = mesh.triangles().any(|t| {
                    t.iter().all(|p| {
                        (lo..=hi).contains(&p[0])
                            && (zlo..=zhi).contains(&p[2])
                            && p[1] > f32::from(ground) * STEP_HEIGHT + 1.0
                    })
                });
                assert_eq!(roofed, !open, "cell {cell:?}");
                blocked += usize::from(!open);
            }
        }
        assert!(blocked > 0, "the chunk has blocks to build");
    }
}
