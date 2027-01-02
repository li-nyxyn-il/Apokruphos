//! The shape of ledges: their edges cut across the corners of the cells, and
//! their faces worn back between a foot and a lip, so that a cliff is no
//! flight of square steps.
//!
//! What is here depends on the world's cells round a corner and on nothing
//! else. Every piece of ground that meets at a corner moves with it, and every
//! face that ends there follows the same [`Column`], so nothing comes apart.

use bevy::math::Vec2;
use varif_core::{cells_join, ROAD};

use super::{Neighbourhood, FLAT};
use crate::wading::hash01;

/// How far a corner of a ledge is drawn toward the two beside it, of the way
/// to both: a quarter makes a flight of steps one straight line. PLACEHOLDER.
const CUT: f32 = 0.22;
/// How far a corner strays besides, in cells: 20 cm. PLACEHOLDER.
const STRAY: f32 = 0.1;
/// A step higher than this, in steps, is worn.
const WORN_FROM: f32 = 1.5;
/// The height between two places a face is worn at, and the most of those.
const WORN_EVERY: f32 = 4.0;
const WORN_MOST: f32 = 5.0;
/// How far back a face is worn at its foot and under its lip, and how much
/// further it may be, in cells. PLACEHOLDER.
const FOOT: f32 = 0.3;
const LIP: f32 = 0.12;
const ROUGH: f32 = 0.14;

/// Whether the edge between two cells is a ledge nobody can walk over.
pub(super) fn is_ledge(a: (i16, u8), b: (i16, u8)) -> bool {
    !cells_join(a, b) && a.0.abs_diff(b.0) > 1
}

/// The four cells round a corner: north-west, north-east, south-east,
/// south-west. `None` where one is a road's or a town's, which keep their
/// shape.
fn round(n: &Neighbourhood, x: i32, y: i32) -> Option<[(i16, u8); 4]> {
    let cells = [(x - 1, y - 1), (x, y - 1), (x, y), (x - 1, y)].map(|(x, y)| n.cell(x, y));
    let kept = |flags: u8| flags & ROAD != 0 || super::flat(flags) && flags & FLAT != 0;
    cells.iter().all(|cell| !kept(cell.1)).then_some(cells)
}

/// How far the corner `(x, y)` is drawn from its place, in cells.
pub(super) fn offset(n: &Neighbourhood, x: i32, y: i32) -> Vec2 {
    let Some(cells) = round(n, x, y) else {
        return Vec2::ZERO;
    };
    // The edges that leave the corner: north, east, south and west.
    const WAYS: [Vec2; 4] = [Vec2::NEG_Y, Vec2::X, Vec2::Y, Vec2::NEG_X];
    let ledges = [0, 1, 2, 3].map(|i| is_ledge(cells[i], cells[(i + 1) % 4]));
    let count = ledges.iter().filter(|ledge| **ledge).count();
    if count == 0 {
        return Vec2::ZERO;
    }
    let sum: Vec2 = (0..4).filter(|&i| ledges[i]).map(|i| WAYS[i]).sum();
    let cut = if count == 2 { sum * CUT } else { Vec2::ZERO };
    let at = n.in_world(x, y);
    let stray = Vec2::new(hash01(at.x, at.y, 0x51de), hash01(at.x, at.y, 0xa11e));
    cut + (stray * 2.0 - 1.0) * STRAY
}

/// The line every face at a corner follows, from the lowest ground there to
/// the highest: heights in steps, rising, and how far from the corner's place
/// each is, in cells.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Column(Vec<(f32, Vec2)>);

impl Column {
    /// The column at the corner `(x, y)`, which is drawn `offset` from its
    /// place and where the cells round it, as [`round`] has them, are
    /// `heights` high.
    pub fn at(n: &Neighbourhood, (x, y): (i32, i32), offset: Vec2, heights: [f32; 4]) -> Column {
        let mut levels = heights;
        levels.sort_unstable_by(f32::total_cmp);
        let worn = levels[3] - levels[0] > WORN_FROM && round(n, x, y).is_some();
        let mut line = vec![(levels[0], offset)];
        for pair in levels.windows(2) {
            let (low, high) = (pair[0], pair[1]);
            if high <= low {
                continue;
            }
            if worn && high - low > WORN_FROM {
                // Back into the cells that stand over it.
                const OUT: [Vec2; 4] = [
                    Vec2::new(-1.0, -1.0),
                    Vec2::new(1.0, -1.0),
                    Vec2::new(1.0, 1.0),
                    Vec2::new(-1.0, 1.0),
                ];
                let into: Vec2 = (0..4).filter(|&i| heights[i] >= high).map(|i| OUT[i]).sum();
                let into = into.normalize_or_zero();
                let at = n.in_world(x, y);
                let all = ((high - low) / WORN_EVERY).ceil().clamp(2.0, WORN_MOST) as u32;
                let deep = ((high - low) / WORN_EVERY).min(1.0);
                line.extend((0..all).map(|i| {
                    let up = (i as f32 + 0.5) / all as f32;
                    let rough = hash01(at.x, at.y, 0xc11f + i) * ROUGH;
                    let back = (FOOT + (LIP - FOOT) * up + rough) * deep;
                    (low + (high - low) * up, offset + into * back)
                }));
            }
            line.push((high, offset));
        }
        Column(line)
    }

    /// How far its foot is from the corner's place, in cells.
    pub fn foot(&self) -> Vec2 {
        self.0.first().map_or(Vec2::ZERO, |foot| foot.1)
    }

    /// The part of it from `low` to `high`, both among its cells' heights.
    pub fn between(&self, low: f32, high: f32) -> impl Iterator<Item = (f32, Vec2)> + '_ {
        let part = move |&&(at, _): &&(f32, Vec2)| (low..=high).contains(&at);
        self.0.iter().filter(part).copied()
    }
}
