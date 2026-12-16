//! Cell, world and tilemap coordinates of the 32 × 16 isometric grid
//! (design, "Projection and 32×16 isometric coordinates").
//!
//! - **Cell space** `(tx, ty, h)`: whole cells and height steps, as maps,
//!   input and pathing use them. Map +X runs `se`, map +Y runs `sw`.
//! - **World space**: Bevy's 2D world, Y up, one unit to one art pixel.
//!   A cell's point is the centre of its floor diamond.

use bevy::math::{IVec2, UVec2, Vec2};

/// The width of a cell's floor diamond, in pixels.
pub const TILE_W: f32 = 32.0;
/// The height of a cell's floor diamond, in pixels.
pub const TILE_H: f32 = 16.0;
/// How far up one height step lifts a surface, in pixels.
pub const STEP_PX: f32 = 16.0;

/// The highest step a hand-made map may have (design, "Height steps").
pub const MAX_STEPS: u8 = 7;

/// The draw band of floor tiles and cliff faces at the ground.
pub const GROUND_BAND: f32 = 0.0;
/// The draw band of raised blocks, props and characters: one band, so a
/// character can stand behind a wall.
pub const OBJECTS_BAND: f32 = 2.0;

/// How much one step of `tx + ty` adds to a key.
const K: f32 = 0.001;

/// The draw order (`Transform` z) of something whose feet stand at
/// `(tx, ty)` on a surface `h` steps up, in `band` (design, "Depth-sort key
/// for a character between cells"). A cell nearer the camera has a larger
/// `tx + ty` and draws later. The height term stays below one cell's worth,
/// so height never outranks a cell; fractional cells need no special case.
pub fn depth_z(band: f32, tx: f32, ty: f32, h: f32) -> f32 {
    band + (tx + ty) * K + h * (K / 8.0)
}

/// The heights of a map's surfaces, as [`cell_at`] needs them.
pub trait Heights {
    /// The highest surface on the map.
    fn max_height(&self) -> u8;
    /// The surface height of `cell`, or `None` off the map.
    fn height_at(&self, cell: IVec2) -> Option<u8>;
}

/// The world point of a cell's floor-diamond centre at height `h`. `tx` and
/// `ty` may be fractional, for someone between cells.
pub fn cell_to_world(tx: f32, ty: f32, h: f32) -> Vec2 {
    Vec2::new(
        (tx - ty) * TILE_W / 2.0,
        -(tx + ty) * TILE_H / 2.0 + h * STEP_PX,
    )
}

/// The fractional cell under world point `p`, on a surface at height `h`.
pub fn world_to_cell(p: Vec2, h: f32) -> Vec2 {
    let y = p.y - h * STEP_PX;
    Vec2::new(p.x / TILE_W - y / TILE_H, -y / TILE_H - p.x / TILE_W)
}

/// The cell under `cursor` and its height. A raised surface hides what is
/// behind it, so the highest surface is tried first.
///
/// Cell centres sit on whole numbers and each cell is a unit square in cell
/// space, which is exactly its diamond on screen, so rounding finds it.
pub fn cell_at(cursor: Vec2, map: &impl Heights) -> Option<(IVec2, u8)> {
    (0..=map.max_height()).rev().find_map(|h| {
        let t = world_to_cell(cursor, f32::from(h));
        let cell = IVec2::new(t.x.round() as i32, t.y.round() as i32);
        (map.height_at(cell) == Some(h)).then_some((cell, h))
    })
}

/// The tile position bevy_ecs_tilemap uses for `cell` on a map of
/// `map_size` cells, or `None` off the map. The crate's diamond +Y runs
/// `ne` and ours runs `sw`, so its rows are ours in reverse.
pub fn tilemap_pos(cell: IVec2, map_size: UVec2) -> Option<UVec2> {
    let x = u32::try_from(cell.x).ok().filter(|x| *x < map_size.x)?;
    let y = u32::try_from(cell.y).ok().filter(|y| *y < map_size.y)?;
    Some(UVec2::new(x, map_size.y - 1 - y))
}

/// Where to put a tilemap (its `Transform` translation, with
/// `TilemapAnchor::None`) so that its tile centres fall on
/// [`cell_to_world`]: its tile (0, 0) is our cell (0, `map_height` − 1).
pub fn tilemap_origin(map_height: u32) -> Vec2 {
    cell_to_world(0.0, map_height.saturating_sub(1) as f32, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map of `width` × `rows` cells, all at height 0 except `raised`.
    struct Grid {
        width: i32,
        rows: i32,
        raised: Vec<(IVec2, u8)>,
    }

    impl Heights for Grid {
        fn max_height(&self) -> u8 {
            self.raised.iter().map(|(_, h)| *h).max().unwrap_or(0)
        }

        fn height_at(&self, cell: IVec2) -> Option<u8> {
            if cell.x < 0 || cell.y < 0 || cell.x >= self.width || cell.y >= self.rows {
                return None;
            }
            let raised = self.raised.iter().find(|(at, _)| *at == cell);
            Some(raised.map_or(0, |(_, h)| *h))
        }
    }

    fn flat(width: i32, rows: i32) -> Grid {
        Grid {
            width,
            rows,
            raised: Vec::new(),
        }
    }

    /// Cell (5, 2) two steps up, on an 8 × 8 floor.
    fn one_raised() -> Grid {
        Grid {
            width: 8,
            rows: 8,
            raised: vec![(IVec2::new(5, 2), 2)],
        }
    }

    /// The pinned points of the design: cell (5, 2) and back, a height
    /// step, and which way each map axis runs on screen.
    #[test]
    fn cell_to_world_and_back_on_the_design_s_points() {
        assert_eq!(cell_to_world(5.0, 2.0, 0.0), Vec2::new(48.0, -56.0));
        assert_eq!(
            world_to_cell(Vec2::new(48.0, -56.0), 0.0),
            Vec2::new(5.0, 2.0)
        );
        // A cursor at (50, -60) is over cell (5, 2).
        assert_eq!(
            world_to_cell(Vec2::new(50.0, -60.0), 0.0),
            Vec2::new(5.3125, 2.1875)
        );
        // A height step lifts a cell 16 pixels.
        assert_eq!(cell_to_world(5.0, 2.0, 2.0), Vec2::new(48.0, -24.0));
        // Map x runs south-east and map y south-west.
        let origin = cell_to_world(0.0, 0.0, 0.0);
        assert_eq!(cell_to_world(1.0, 0.0, 0.0) - origin, Vec2::new(16.0, -8.0));
        assert_eq!(
            cell_to_world(0.0, 1.0, 0.0) - origin,
            Vec2::new(-16.0, -8.0)
        );
    }

    #[test]
    fn a_raised_top_hides_the_floor_behind_it() {
        // (48, -24) is also the floor centre of cell (3, 0), but the raised
        // top of (5, 2) is drawn over it.
        assert_eq!(cell_to_world(3.0, 0.0, 0.0), Vec2::new(48.0, -24.0));
        assert_eq!(
            cell_at(Vec2::new(48.0, -24.0), &flat(8, 8)),
            Some((IVec2::new(3, 0), 0))
        );
        assert_eq!(
            cell_at(Vec2::new(48.0, -24.0), &one_raised()),
            Some((IVec2::new(5, 2), 2))
        );
    }

    /// Every point of a floor diamond is that cell's, and a point off the
    /// map is no cell.
    #[test]
    fn every_point_of_a_diamond_belongs_to_its_cell() {
        let map = flat(6, 6);
        for tx in 0..6 {
            for ty in 0..6 {
                let centre = cell_to_world(tx as f32, ty as f32, 0.0);
                // Just inside each of the four corners of the diamond.
                for corner in [
                    Vec2::new(15.0, 0.0),
                    Vec2::new(-15.0, 0.0),
                    Vec2::new(0.0, 7.0),
                    Vec2::new(0.0, -7.0),
                ] {
                    assert_eq!(
                        cell_at(centre + corner, &map),
                        Some((IVec2::new(tx, ty), 0)),
                        "cell ({tx}, {ty}), corner {corner}"
                    );
                }
            }
        }
        assert_eq!(
            cell_at(Vec2::new(50.0, -60.0), &flat(8, 8)),
            Some((IVec2::new(5, 2), 0))
        );
        assert_eq!(cell_at(cell_to_world(-3.0, 1.0, 0.0), &flat(4, 4)), None);
        assert_eq!(cell_at(cell_to_world(1.0, 9.0, 0.0), &flat(4, 4)), None);
    }

    /// A cell nearer the camera draws later; height orders things on one
    /// cell but never outranks a cell; someone between cells sorts between
    /// them; and a town-sized map stays inside its band.
    #[test]
    fn depth_sorts_by_cell_then_height_inside_its_band() {
        let back = depth_z(OBJECTS_BAND, 3.0, 2.0, 0.0);
        let front = depth_z(OBJECTS_BAND, 3.0, 3.0, 0.0);
        assert!(front > back);
        // Cells side by side on one row of the screen tie.
        assert_eq!(depth_z(OBJECTS_BAND, 4.0, 2.0, 0.0), front);

        let tall_behind = depth_z(OBJECTS_BAND, 3.0, 2.0, f32::from(MAX_STEPS));
        assert!(front > tall_behind);
        assert!(depth_z(OBJECTS_BAND, 3.0, 2.0, 1.0) > back);

        let walking = depth_z(OBJECTS_BAND, 3.5, 2.0, 0.0);
        assert!(walking > back);
        assert!(walking < depth_z(OBJECTS_BAND, 4.0, 2.0, 0.0) + 1e-6);
        assert!(walking < front);

        // A 256 × 256 map at the top height stays inside its band.
        let last = depth_z(GROUND_BAND, 255.0, 255.0, f32::from(MAX_STEPS));
        assert!(last < OBJECTS_BAND);
    }

    #[test]
    fn fractional_cells_round_trip() {
        for (tx, ty, h) in [(0.25, 3.5, 0.0), (7.0, -2.0, 1.0), (-4.75, 0.5, 3.0)] {
            let back = world_to_cell(cell_to_world(tx, ty, h), h);
            assert!(
                (back - Vec2::new(tx, ty)).length() < 1e-5,
                "{tx}, {ty}, {h}"
            );
        }
    }
}

/// The 4 × 4 tilemap axis check (design, "bevy_ecs_tilemap conventions"):
/// our cells and the tilemap crate's tiles land on the same points.
#[cfg(test)]
mod tilemap_axes {
    use super::*;
    use bevy_ecs_tilemap::prelude::*;

    const MAP: UVec2 = UVec2::new(4, 4);

    /// Where the tilemap crate puts the centre of tile `pos` on a 4 × 4
    /// diamond map of 32 × 16 tiles placed at `tilemap_origin`.
    fn tile_centre(pos: UVec2) -> Vec2 {
        let tile = TilePos::new(pos.x, pos.y);
        tilemap_origin(MAP.y)
            + tile.center_in_world(
                &TilemapSize::new(MAP.x, MAP.y),
                &TilemapGridSize::new(TILE_W, TILE_H),
                &TilemapTileSize::new(TILE_W, TILE_H),
                &TilemapType::Isometric(IsoCoordSystem::Diamond),
                &TilemapAnchor::None,
            )
    }

    /// The tile the tilemap crate finds under world point `p`.
    fn tile_under(p: Vec2) -> Option<UVec2> {
        TilePos::from_world_pos(
            &(p - tilemap_origin(MAP.y)),
            &TilemapSize::new(MAP.x, MAP.y),
            &TilemapGridSize::new(TILE_W, TILE_H),
            &TilemapTileSize::new(TILE_W, TILE_H),
            &TilemapType::Isometric(IsoCoordSystem::Diamond),
            &TilemapAnchor::None,
        )
        .map(|tile| UVec2::new(tile.x, tile.y))
    }

    /// Every cell of the map lands on its tile both ways (cell (3, 0) is
    /// tile (3, 3)), and cells off the map have no tile.
    #[test]
    fn every_cell_of_a_4_by_4_map_lands_on_its_tile() {
        assert_eq!(tilemap_pos(IVec2::new(3, 0), MAP), Some(UVec2::new(3, 3)));
        for tx in 0..4 {
            for ty in 0..4 {
                let cell = IVec2::new(tx, ty);
                let pos = tilemap_pos(cell, MAP).unwrap();
                let centre = cell_to_world(tx as f32, ty as f32, 0.0);
                assert_eq!(tile_centre(pos), centre, "cell {cell}");
                assert_eq!(tile_under(centre), Some(pos), "cell {cell}");
            }
        }
        for cell in [
            IVec2::new(-1, 0),
            IVec2::new(0, -1),
            IVec2::new(4, 0),
            IVec2::new(0, 4),
        ] {
            assert_eq!(tilemap_pos(cell, MAP), None, "cell {cell}");
        }
    }
}
