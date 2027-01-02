//! Peaks that do not sink with distance. A level whose samples are further
//! apart than the height map's pixels steps over most summits, so a mountain
//! would lose height as it is left behind. Here each sample is lifted toward
//! the highest pixel of the ground it stands for, but only where that ground is
//! steep and the sample is no valley, lake or coast.

use varif_core::{HeightMap, WorldCell, STEP_METRES, SUB_STEPS};

/// Ground with less relief than the first under a sample, in metres, is left as
/// it is, and with more than the second its peaks stand in full. PLACEHOLDER.
const RELIEF: (f32, f32) = (150.0, 500.0);
/// Pixels along a side of the blocks the whole map's highest are kept for.
const BLOCK: i32 = 4;
/// Ground wider than this, in pixels, is looked up by blocks.
const BY_BLOCKS: i32 = 9;

/// The highest and the lowest pixel of every block of the height map, in its own
/// grey. Made once for a map.
#[derive(Debug)]
pub struct Peaks {
    across: i32,
    down: i32,
    blocks: Vec<(u16, u16)>,
}

impl Peaks {
    pub fn of(map: &HeightMap) -> Peaks {
        let (width, height) = (map.grid.width, map.grid.height);
        let (across, down) = (width.div_ceil(BLOCK as u32), height.div_ceil(BLOCK as u32));
        let mut blocks = vec![(0, u16::MAX); (across * down) as usize];
        for y in 0..height {
            for x in 0..width {
                let block = &mut blocks[(y / BLOCK as u32 * across + x / BLOCK as u32) as usize];
                let grey = map.grey(x, y);
                *block = (block.0.max(grey), block.1.min(grey));
            }
        }
        Peaks {
            across: across as i32,
            down: down as i32,
            blocks,
        }
    }

    /// The highest and lowest grey of the pixels whose middles lie within
    /// `half` cells of `cell`, either way. `None` where there is none.
    fn over(&self, map: &HeightMap, cell: WorldCell, half: i32) -> Option<(u16, u16)> {
        let pixel = map.grid.cells_per_pixel();
        let first = map.grid.pixel_origin(0, 0);
        // The first and last of the pieces, `size` cells each, whose middles
        // are in reach.
        let span = |v: i32, origin: i32, size: i32, count: i32| {
            let from = i64::from(v) - i64::from(origin) - i64::from(size / 2);
            let place = |at: i64| -(-at).div_euclid(i64::from(size));
            let low = place(from - i64::from(half)).max(0);
            let high = place(from + i64::from(half)).min(i64::from(count));
            low as i32..high as i32
        };
        let most = |all: &mut dyn Iterator<Item = (u16, u16)>| {
            all.reduce(|a, b| (a.0.max(b.0), a.1.min(b.1)))
        };
        if 2 * half > BY_BLOCKS * pixel {
            let size = pixel * BLOCK;
            let across = span(cell.x, first.x, size, self.across);
            let mut all = span(cell.y, first.y, size, self.down).flat_map(|y| {
                across
                    .clone()
                    .map(move |x| self.blocks[(y * self.across + x) as usize])
            });
            return most(&mut all);
        }
        let across = span(cell.x, first.x, pixel, map.grid.width as i32);
        let mut all = span(cell.y, first.y, pixel, map.grid.height as i32).flat_map(|y| {
            across.clone().map(move |x| {
                let grey = map.grey(x as u32, y as u32);
                (grey, grey)
            })
        });
        most(&mut all)
    }

    /// `height` (in sub-steps), the coarse height at a `cell` whose level's
    /// samples are `spacing` cells apart, lifted toward the highest pixel round
    /// it.
    pub fn lift(&self, map: &HeightMap, cell: WorldCell, spacing: i32, height: i32) -> i32 {
        let Some((high, low)) = self.over(map, cell, spacing / 2) else {
            return height;
        };
        // A shore stays where it is.
        if low <= map.sea_level {
            return height;
        }
        let metres = |grey: u16| {
            f32::from(grey - map.sea_level) * map.white_metres as f32
                / f32::from(u16::MAX - map.sea_level)
        };
        let (top, foot) = (metres(high), metres(low));
        let relief = ((top - foot - RELIEF.0) / (RELIEF.1 - RELIEF.0)).clamp(0.0, 1.0);
        let here = height as f32 * STEP_METRES as f32 / SUB_STEPS as f32;
        if relief <= 0.0 || here >= top {
            return height;
        }
        // A summit stands whole: no ground round it is higher. Any other slope
        // goes up the more the higher on it the sample is, and a valley floor
        // not at all.
        let round = self.over(map, cell, spacing / 2 * 3);
        let part = if round.is_none_or(|(most, _)| high >= most) {
            1.0
        } else {
            ((here - foot) / (top - foot)).clamp(0.0, 1.0).powi(2)
        };
        let lifted = here + (top - here) * relief * part;
        (lifted * SUB_STEPS as f32 / STEP_METRES as f32).round() as i32
    }
}
