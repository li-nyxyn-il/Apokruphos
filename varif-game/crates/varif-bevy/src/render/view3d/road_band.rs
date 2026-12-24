//! The road as it is drawn: one unbroken band along each road's line, cut
//! into the ground's mesh.
//!
//! The simulation keeps a road as whole cells ([`varif_core::RoadNet`]), two
//! metres across. Drawn that way, a road that runs at an angle is a row of
//! squares that meet only at their corners. Here the band's edge is worked
//! out from the line itself, and each triangle it crosses is cut there.
//!
//! Points are in world cells, so two triangles that share a side, in one
//! chunk or in two, cut it at the same place and leave no gap.

use bevy::math::DVec2;
use varif_core::{ChunkCoord, RoadNet, WorldCell, CHUNK_SIZE};

/// Half the width of a road as drawn, in cells: 1.5 m. PLACEHOLDER.
///
/// Twice this is longer than a cell's diagonal, so a straight band crosses
/// each side of a triangle once at most.
pub const HALF_WIDTH: f64 = 0.75;

/// The pieces of road that a chunk's mesh may meet.
#[derive(Clone, Debug, Default)]
pub struct RoadBand {
    pieces: Vec<(DVec2, DVec2)>,
}

impl RoadBand {
    /// The band over chunk `coord` and the cells next to it.
    pub fn near(roads: &RoadNet, coord: ChunkCoord) -> RoadBand {
        let middle = |cell: WorldCell| DVec2::new(f64::from(cell.x), f64::from(cell.y)) + 0.5;
        let origin = coord.origin();
        let low = DVec2::new(f64::from(origin.x), f64::from(origin.y));
        let high = low + f64::from(CHUNK_SIZE);
        let margin = HALF_WIDTH + 1.0;
        let pieces = roads
            .lines
            .iter()
            .flat_map(|line| line.points.windows(2))
            .map(|ends| (middle(ends[0]), middle(ends[1])))
            .filter(|(a, b)| {
                a.min(*b).cmple(high + margin).all() && a.max(*b).cmpge(low - margin).all()
            })
            .collect();
        RoadBand { pieces }
    }

    /// True when the point `at`, in world cells, is on the road.
    pub fn covers(&self, at: DVec2) -> bool {
        self.pieces.iter().any(|&(a, b)| {
            let along = b - a;
            let t = ((at - a).dot(along) / along.length_squared()).clamp(0.0, 1.0);
            at.distance_squared(a + along * t) < HALF_WIDTH * HALF_WIDTH
        })
    }

    /// How far from `a` to `b` the band's edge crosses, from 0 to 1, when
    /// one of the two is on the road and the other is not.
    fn crossing(&self, a: DVec2, b: DVec2) -> f64 {
        let a_on = self.covers(a);
        let (mut near, mut far) = (0.0, 1.0);
        for _ in 0..24 {
            let middle = (near + far) / 2.0;
            if self.covers(a.lerp(b, middle)) == a_on {
                near = middle;
            } else {
                far = middle;
            }
        }
        (near + far) / 2.0
    }

    /// Cuts a triangle along the band's edge. Its corners are given in world
    /// cells. Each piece is three points as shares of those corners, wound as
    /// the triangle is, and whether it is on the road.
    pub fn cut(&self, corners: [DVec2; 3]) -> Vec<([[f32; 3]; 3], bool)> {
        const WHOLE: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let on = corners.map(|corner| self.covers(corner));
        // The corner that is alone on its side of the edge.
        let Some(alone) = (0..3).find(|&i| on[i] != on[(i + 1) % 3] && on[i] != on[(i + 2) % 3])
        else {
            return vec![(WHOLE, on[0])];
        };
        let (next, last) = ((alone + 1) % 3, (alone + 2) % 3);
        let edge = |to: usize| {
            // Always worked out from the same end, whichever triangle asks.
            let (a, b) = (corners[alone], corners[to]);
            let share = if (a.x, a.y) <= (b.x, b.y) {
                self.crossing(a, b)
            } else {
                1.0 - self.crossing(b, a)
            } as f32;
            let mut point = [0.0; 3];
            point[alone] = 1.0 - share;
            point[to] = share;
            point
        };
        let (first, second) = (edge(next), edge(last));
        vec![
            ([WHOLE[alone], first, second], on[alone]),
            ([first, WHOLE[next], WHOLE[last]], on[next]),
            ([first, WHOLE[last], second], on[next]),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::view3d::ground::tests::slice_ground;
    use varif_core::RoadTrack;

    /// Walking a road's line, or a step to either side of it, never leaves
    /// the band, whichever way the road runs and across chunks' borders.
    #[test]
    fn the_band_is_unbroken_along_every_road() {
        let roads = slice_ground().roads;
        let mut slanted = 0;
        for line in &roads.lines {
            for ends in line.points.windows(2) {
                let [a, b] = [ends[0], ends[1]]
                    .map(|cell| DVec2::new(f64::from(cell.x), f64::from(cell.y)) + 0.5);
                slanted += i32::from(a.x != b.x && a.y != b.y);
                let side = (b - a).normalize().perp() * (HALF_WIDTH * 0.99);
                let steps = (a.distance(b) * 2.0) as i32;
                // A stretch of each piece is enough, and quick.
                for i in 0..=steps.min(200) {
                    let on_line = a.lerp(b, f64::from(i) / f64::from(steps));
                    let cell = WorldCell::new(on_line.x.floor() as i32, on_line.y.floor() as i32);
                    let band = RoadBand::near(&roads, cell.chunk());
                    for at in [on_line, on_line + side, on_line - side] {
                        assert!(band.covers(at), "{} to {} at {at}", line.from, line.to);
                    }
                }
            }
        }
        assert!(slanted > 0, "some road runs at an angle");
    }

    /// A cut triangle's pieces cover all of it, once.
    #[test]
    fn a_cut_triangle_keeps_its_area() {
        let roads = slice_ground().roads;
        let cell = RoadTrack::of(&roads.lines[0]).cell_at(40);
        let band = RoadBand::near(&roads, cell.chunk());
        let mut cut = 0;
        for (dx, dy) in (-3..=3).flat_map(|dy| (-3..=3).map(move |dx| (dx, dy))) {
            let nw = DVec2::new(f64::from(cell.x + dx), f64::from(cell.y + dy));
            let corners = [nw, nw + DVec2::Y, nw + DVec2::ONE];
            let pieces = band.cut(corners);
            cut += i32::from(pieces.len() > 1);
            let area: f64 = pieces
                .iter()
                .map(|(points, _)| {
                    let [a, b, c] = points.map(|share| {
                        (0..3)
                            .map(|i| (corners[i] - nw) * f64::from(share[i]))
                            .sum::<DVec2>()
                    });
                    (b - a).perp_dot(c - a) / 2.0
                })
                .sum();
            let whole = (corners[1] - corners[0]).perp_dot(corners[2] - corners[0]) / 2.0;
            assert!((area - whole).abs() < 1e-5, "{area} of {whole}");
        }
        assert!(cut > 0, "the road's edge crosses some of them");
    }
}
