//! The world view's camera: where it looks, and the arithmetic between a
//! point of the picture and a point of the world. No engine types beyond
//! vectors, so it can be tested without a window.
//!
//! World points are in metres: `x` east, `y` up and `z` south of the map's
//! top-left corner. They are `f64`, because the map is over four million
//! metres across and `f32` is out by a quarter of a metre there. What is
//! handed to the engine is measured from [`ViewCamera::anchor`].

use bevy::math::{DMat3, DVec2, DVec3};
use bevy::prelude::{Quat, Transform};
use varif_core::WorldCell;

/// Metres to a world cell.
pub const CELL: f64 = 2.0;

/// The angle the picture spans from top to bottom, in radians.
pub const FIELD_OF_VIEW: f64 = 0.785;

/// How close to and how far from the ground the camera goes, in metres. The
/// far end holds the whole map with room round it.
pub const NEAREST: f64 = 25.0;
pub const FARTHEST: f64 = 7_000_000.0;

/// The lowest the camera tips, in radians above the horizon. Straight down is
/// a quarter turn.
const LOWEST: f64 = 0.12;
const STRAIGHT_DOWN: f64 = std::f64::consts::FRAC_PI_2;

/// The world point at the middle of a cell, at sea level.
pub fn cell_point(cell: WorldCell) -> DVec2 {
    DVec2::new(
        (f64::from(cell.x) + 0.5) * CELL,
        (f64::from(cell.y) + 0.5) * CELL,
    )
}

/// The cell under a world point.
pub fn cell_under(point: DVec2) -> WorldCell {
    WorldCell::new(
        (point.x / CELL).floor() as i32,
        (point.y / CELL).floor() as i32,
    )
}

/// A camera that circles a point on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewCamera {
    /// What it looks at: metres east and south.
    pub focus: DVec2,
    /// The drawn height of the ground there, in metres.
    pub ground: f64,
    /// Metres from the focus to the eye.
    pub distance: f64,
    /// The way it faces, in radians clockwise from north.
    pub yaw: f64,
    /// How far it tips down, in radians: a quarter turn is straight down.
    pub pitch: f64,
    /// The picture's width over its height.
    pub aspect: f64,
}

impl Default for ViewCamera {
    fn default() -> ViewCamera {
        ViewCamera {
            focus: DVec2::ZERO,
            ground: 0.0,
            distance: 1000.0,
            yaw: 0.0,
            pitch: 1.0,
            aspect: 1.5,
        }
    }
}

impl ViewCamera {
    /// Right, up and forward, each a unit long.
    fn axes(&self) -> (DVec3, DVec3, DVec3) {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        let forward = DVec3::new(cos_pitch * sin_yaw, -sin_pitch, -cos_pitch * cos_yaw);
        let right = DVec3::new(cos_yaw, 0.0, sin_yaw);
        (right, right.cross(forward), forward)
    }

    /// The point everything handed to the engine is measured from.
    pub fn anchor(&self) -> DVec3 {
        DVec3::new(self.focus.x, 0.0, self.focus.y)
    }

    pub fn eye(&self) -> DVec3 {
        let look_at = DVec3::new(self.focus.x, self.ground, self.focus.y);
        look_at - self.axes().2 * self.distance
    }

    /// The engine's transform, measured from the anchor.
    pub fn transform(&self) -> Transform {
        let (right, up, forward) = self.axes();
        let turn = DMat3::from_cols(right, up, -forward).as_mat3();
        Transform {
            translation: (self.eye() - self.anchor()).as_vec3(),
            rotation: Quat::from_mat3(&turn),
            ..Default::default()
        }
    }

    /// The direction seen through a point of the picture, `(0, 0)` its top
    /// left and `(1, 1)` its bottom right.
    pub fn ray(&self, at: DVec2) -> DVec3 {
        let (right, up, forward) = self.axes();
        let half = (FIELD_OF_VIEW / 2.0).tan();
        let across = (at.x * 2.0 - 1.0) * half * self.aspect;
        let high = (1.0 - at.y * 2.0) * half;
        (forward + right * across + up * high).normalize()
    }

    /// Where a world point is in the picture, or `None` behind the eye.
    pub fn project(&self, point: DVec3) -> Option<DVec2> {
        let (right, up, forward) = self.axes();
        let from_eye = point - self.eye();
        let depth = from_eye.dot(forward);
        if depth < self.distance * 1e-3 {
            return None;
        }
        let half = (FIELD_OF_VIEW / 2.0).tan();
        let across = from_eye.dot(right) / (depth * half * self.aspect);
        let high = from_eye.dot(up) / (depth * half);
        Some(DVec2::new((across + 1.0) / 2.0, (1.0 - high) / 2.0))
    }

    /// Metres of ground to a pixel, `depth` metres from the eye, in a picture
    /// `height` pixels high.
    pub fn metres_per_pixel(&self, depth: f64, height: f64) -> f64 {
        2.0 * depth * (FIELD_OF_VIEW / 2.0).tan() / height.max(1.0)
    }

    /// Metres of ground from side to side at the focus.
    pub fn across(&self) -> f64 {
        2.0 * self.distance * (FIELD_OF_VIEW / 2.0).tan() * self.aspect
    }

    /// Backs off or closes in until the picture is this many metres across.
    pub fn set_across(&mut self, metres: f64) {
        self.distance *= metres / self.across();
        self.keep_in_bounds();
    }

    /// The first point where the ray through `at` meets the ground, whose
    /// drawn height `ground` gives. `None` where it meets only sky.
    pub fn pick(&self, at: DVec2, ground: impl Fn(DVec2) -> f64, highest: f64) -> Option<DVec2> {
        let (eye, ray) = (self.eye(), self.ray(at));
        let point = |t: f64| eye + ray * t;
        let clearance = |t: f64| {
            let p = point(t);
            p.y - ground(DVec2::new(p.x, p.z))
        };
        // Nothing is met above the highest ground.
        let mut t = if eye.y > highest {
            if ray.y >= 0.0 {
                return None;
            }
            (eye.y - highest) / -ray.y
        } else {
            0.0
        };
        let end = self.distance * 40.0 + 1000.0;
        let mut before = t;
        while t < end {
            let above = clearance(t);
            if above <= 0.0 {
                // Halve the stretch the ground is somewhere in.
                let (mut lo, mut hi) = (before, t);
                for _ in 0..24 {
                    let mid = (lo + hi) / 2.0;
                    if clearance(mid) > 0.0 {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let p = point(hi);
                return Some(DVec2::new(p.x, p.z));
            }
            before = t;
            t += (above * 0.5).max(t * 0.004).max(0.25);
        }
        None
    }

    /// Slides so that the ground under one point of the picture moves to
    /// another, as if dragged. Works on a flat plane at the focus.
    pub fn drag(&mut self, from: DVec2, to: DVec2) {
        let plane = |at: DVec2| {
            let (eye, ray) = (self.eye(), self.ray(at));
            let t = (eye.y - self.ground) / -ray.y.min(-0.05);
            DVec2::new(eye.x + ray.x * t, eye.z + ray.z * t)
        };
        self.focus += plane(from) - plane(to);
        self.keep_in_bounds();
    }

    /// Moves by a share of what is in view: `right` and `ahead` are in the
    /// camera's own directions.
    pub fn slide(&mut self, right: f64, ahead: f64) {
        let (sin, cos) = self.yaw.sin_cos();
        self.focus +=
            (DVec2::new(cos, sin) * right + DVec2::new(sin, -cos) * ahead) * self.distance;
        self.keep_in_bounds();
    }

    /// Turns and tips, in radians.
    pub fn turn(&mut self, yaw: f64, pitch: f64) {
        self.yaw = (self.yaw + yaw).rem_euclid(std::f64::consts::TAU);
        self.pitch += pitch;
        self.keep_in_bounds();
    }

    /// Closes in (`factor` below 1) or backs off, keeping `towards` where it
    /// is in the picture.
    pub fn zoom(&mut self, factor: f64, towards: Option<DVec2>) {
        let distance = (self.distance * factor).clamp(NEAREST, FARTHEST);
        if let Some(point) = towards {
            self.focus = point + (self.focus - point) * (distance / self.distance);
        }
        self.distance = distance;
        self.keep_in_bounds();
    }

    fn keep_in_bounds(&mut self) {
        self.pitch = self.pitch.clamp(LOWEST, STRAIGHT_DOWN);
        self.distance = self.distance.clamp(NEAREST, FARTHEST);
        self.focus = self.focus.clamp(DVec2::ZERO, world_size());
    }
}

/// The map's size in metres.
pub fn world_size() -> DVec2 {
    let side = f64::from(varif_core::CELLS_PER_MAP_CELL) * CELL;
    DVec2::new(
        f64::from(varif_core::MAP_WIDTH) * side,
        f64::from(varif_core::MAP_HEIGHT) * side,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> ViewCamera {
        ViewCamera {
            focus: DVec2::new(1_800_000.0, 2_000_000.0),
            ground: 300.0,
            distance: 5_000.0,
            yaw: 0.7,
            pitch: 0.6,
            aspect: 1.6,
        }
    }

    #[test]
    fn a_picked_point_is_drawn_where_it_was_picked() {
        let camera = camera();
        // Rolling hills, up to 400 m.
        let ground = |p: DVec2| 300.0 + 100.0 * (p.x / 900.0).sin() * (p.y / 700.0).cos();
        for at in [(0.5, 0.5), (0.1, 0.9), (0.9, 0.35)] {
            let at = DVec2::from(at);
            let hit = camera.pick(at, ground, 400.0).unwrap();
            let drawn = camera
                .project(DVec3::new(hit.x, ground(hit), hit.y))
                .unwrap();
            assert!(drawn.distance(at) < 1e-3, "{at} came back as {drawn}");
        }
    }

    #[test]
    fn the_sky_is_not_ground() {
        let mut camera = camera();
        camera.pitch = 0.12;
        assert_eq!(camera.pick(DVec2::new(0.5, 0.0), |_| 0.0, 0.0), None);
    }

    #[test]
    fn north_is_up_and_east_is_right() {
        let mut camera = camera();
        camera.yaw = 0.0;
        let seen = |dx: f64, dz: f64| {
            let at = camera.focus + DVec2::new(dx, dz);
            camera
                .project(DVec3::new(at.x, camera.ground, at.y))
                .unwrap()
        };
        assert!(seen(100.0, 0.0).x > 0.5);
        assert!(seen(0.0, -100.0).y < 0.5);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let mut camera = camera();
        camera.pitch = STRAIGHT_DOWN;
        let at = DVec2::new(0.8, 0.3);
        let ground = |_: DVec2| 300.0;
        let before = camera.pick(at, ground, 300.0).unwrap();
        camera.zoom(0.5, Some(before));
        let after = camera.pick(at, ground, 300.0).unwrap();
        assert!(before.distance(after) < 0.01);
    }

    #[test]
    fn dragging_carries_the_ground_along() {
        let mut camera = camera();
        let (from, to) = (DVec2::new(0.4, 0.6), DVec2::new(0.7, 0.5));
        let ground = |_: DVec2| 300.0;
        let held = camera.pick(from, ground, 300.0).unwrap();
        camera.drag(from, to);
        let now = camera.pick(to, ground, 300.0).unwrap();
        assert!(held.distance(now) < 0.5, "{}", held.distance(now));
    }
}
