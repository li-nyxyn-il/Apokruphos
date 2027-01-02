//! How deep water is, for the ground that is drawn and for a walker's speed.
//!
//! The core knows a cell of water by its level alone; its bed is the view's
//! own: nothing at the shore, and deeper with every cell from it. It depends
//! on nothing but the world's cells, so two chunks drawn apart agree.

use std::sync::LazyLock;

use varif_core::chunk::{ROAD, STAMP, WATER};
use varif_core::{is_ford, parse_transitions, Transitions, WaterDepth, WorldCell};

/// The built-in `data/render/transitions.ron`.
pub fn bundled_transitions() -> &'static Transitions {
    static READ: LazyLock<Transitions> = LazyLock::new(|| {
        let text = include_str!("../../../data/render/transitions.ron");
        parse_transitions(text).expect("the built-in transitions.ron reads")
    });
    &READ
}

/// How many cells from the shore deep water has all its depth. PLACEHOLDER.
const DEEP_BY: i32 = 5;
/// How many cells from the shore a stream that is waded has all of its.
/// PLACEHOLDER.
const SHALLOW_BY: i32 = 3;
/// How far apart the bed's rises and hollows are, in cells. PLACEHOLDER.
const BED_LATTICE: i32 = 14;

/// The furthest from a corner [`corner_depth`] looks, in cells.
pub const DEPTH_REACH: i32 = DEEP_BY + 1;

/// Whether a cell with these flags is open water: no bridge, and no part of a
/// town's own ground.
pub fn open_water(flags: u8) -> bool {
    flags & WATER != 0 && flags & (ROAD | STAMP) == 0
}

/// A number from 0 to 1 for a point of a lattice.
pub fn hash01(x: i32, y: i32, salt: u32) -> f32 {
    let mut v = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0xc2b2_ae3d) ^ salt;
    v = (v ^ (v >> 16)).wrapping_mul(0x7feb_352d);
    v = (v ^ (v >> 15)).wrapping_mul(0x846c_a68b);
    ((v ^ (v >> 16)) & 0xffff) as f32 / 65_535.0
}

/// Smooth noise from 0 to 1 over the world's cells, with a corner each
/// `lattice` of them: what makes shores, borders and beds wander.
pub fn wander(x: i32, y: i32, lattice: i32, salt: u32) -> f32 {
    let (cx, cy) = (x.div_euclid(lattice), y.div_euclid(lattice));
    let part = |v: i32| {
        let t = v.rem_euclid(lattice) as f32 / lattice as f32;
        t * t * (3.0 - 2.0 * t)
    };
    let (tx, ty) = (part(x), part(y));
    let row = |cy: i32| {
        let a = hash01(cx, cy, salt);
        a + (hash01(cx + 1, cy, salt) - a) * tx
    };
    let north = row(cy);
    north + (row(cy + 1) - north) * ty
}

/// How far below the water the bed is at the corner `(x, y)`, the north-west
/// one of that cell, in metres. Nothing where the corner touches anything but
/// open water. `cell` gives a cell's height and flags, [`DEPTH_REACH`] cells
/// round the corner, and `origin` is the world cell of its `(0, 0)`.
pub fn corner_depth(
    cell: impl Fn(i32, i32) -> (i16, u8),
    (x, y): (i32, i32),
    origin: WorldCell,
    water: &WaterDepth,
) -> f32 {
    let round = [(x - 1, y - 1), (x, y - 1), (x - 1, y), (x, y)].map(|(x, y)| cell(x, y).1);
    if !round.iter().all(|&flags| open_water(flags)) {
        return 0.0;
    }
    let ford = round.iter().any(|&flags| is_ford(flags));
    let by = if ford { SHALLOW_BY } else { DEEP_BY };
    // How far the nearest cell that is not water is from the corner.
    let mut nearest = by * by;
    for cy in y - by..y + by {
        for cx in x - by..x + by {
            let gap = |c: i32, at: i32| (c - at).max(at - c - 1);
            let off = gap(cx, x).pow(2) + gap(cy, y).pow(2);
            if off < nearest && !open_water(cell(cx, cy).1) {
                nearest = off;
            }
        }
    }
    let out = ((nearest as f32).sqrt() - 1.0) / (by - 1) as f32;
    let noise = wander(
        origin.x.wrapping_add(x),
        origin.y.wrapping_add(y),
        BED_LATTICE,
        0xbed,
    );
    let (edge, most) = water.shallow_m;
    let full = if ford {
        edge + (most - edge) * (0.4 + 0.6 * noise)
    } else if noise < 0.5 {
        water.deep_m.0 + (water.deep_bed_m - water.deep_m.0) * noise * 2.0
    } else {
        water.deep_bed_m + (water.deep_m.1 - water.deep_bed_m) * (noise * 2.0 - 1.0)
    };
    edge + (full - edge) * out.clamp(0.0, 1.0)
}

/// How deep the water is at `(fx, fy)` inside cell `(x, y)`, each from 0 at
/// its north-west corner to 1, in metres: 0 on dry ground. What splashes and
/// slows a walker. The arguments are as for [`corner_depth`].
pub fn water_depth_at(
    cell: impl Fn(i32, i32) -> (i16, u8),
    (x, y): (i32, i32),
    (fx, fy): (f32, f32),
    origin: WorldCell,
) -> f32 {
    if !open_water(cell(x, y).1) {
        return 0.0;
    }
    let water = &bundled_transitions().water_depth;
    let at = |kx: i32, ky: i32| corner_depth(&cell, (x + kx, y + ky), origin, water);
    let north = at(0, 0) + (at(1, 0) - at(0, 0)) * fx;
    let south = at(0, 1) + (at(1, 1) - at(0, 1)) * fx;
    north + (south - north) * fy
}

#[cfg(test)]
mod tests {
    use super::*;
    use varif_core::BRIDGE;

    const ORIGIN: WorldCell = WorldCell::new(1_000, 2_000);

    /// A river `wide` cells across, running south from x = 0.
    fn river(wide: i32, flags: u8) -> impl Fn(i32, i32) -> (i16, u8) {
        move |x, _| match (0..wide).contains(&x) {
            true => (10, flags),
            false => (11, 0),
        }
    }

    #[test]
    fn the_bed_falls_from_the_shore_to_its_depth() {
        let water = &bundled_transitions().water_depth;
        for y in 0..60 {
            let deep = |x: i32| corner_depth(river(20, WATER), (x, y), ORIGIN, water);
            assert_eq!((deep(0), deep(20), deep(-3)), (0.0, 0.0, 0.0));
            assert!(deep(1) > 0.0 && deep(1) < deep(3) && deep(3) < deep(5));
            assert!((water.deep_m.0..=water.deep_m.1).contains(&deep(10)));
            let ford = |x: i32| corner_depth(river(8, WATER | BRIDGE), (x, y), ORIGIN, water);
            assert_eq!(ford(0), 0.0);
            for x in 1..8 {
                assert!(
                    (water.shallow_m.0..=water.shallow_m.1).contains(&ford(x)),
                    "{}",
                    ford(x)
                );
            }
        }
    }

    #[test]
    fn a_wader_stands_in_it_to_the_shins_or_the_hips() {
        let depth = |x: i32| water_depth_at(river(8, WATER | BRIDGE), (x, 5), (0.5, 0.5), ORIGIN);
        assert_eq!(depth(-1), 0.0);
        for x in 1..7 {
            assert!((0.4..=0.85).contains(&depth(x)), "{}", depth(x));
            let speed = bundled_transitions()
                .water_depth
                .wading_speed(depth(x), false);
            assert!((0.6..=0.8).contains(&speed), "{speed}");
        }
        assert!(depth(0) < depth(4));
    }

    #[test]
    fn a_bridge_and_a_town_hold_no_open_water() {
        assert!(open_water(WATER) && open_water(WATER | BRIDGE));
        assert!(!open_water(WATER | BRIDGE | ROAD) && !open_water(WATER | STAMP));
        assert!(!open_water(0));
    }
}
