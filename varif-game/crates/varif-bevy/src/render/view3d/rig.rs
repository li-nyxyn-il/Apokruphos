//! The camera rig (Pixel Vista roadmap step 47, spec §5.1, §3.2 and §3.3):
//! where the 3D view's camera stands and how it turns.
//!
//! - **Third person.** The camera orbits a point at the party's shoulder:
//!   yaw free, pitch clamped from −35° (below, looking up) to +70° (above,
//!   looking down), 4 m out by default and zoomable from 2.5 to 8 m, with a
//!   0.5 m shoulder offset to the right. The field of view is locked at 60°
//!   across (D18). Collision pulls the camera in where the ground would come
//!   between it and the party.
//! - **First person.** The eye is 1.65 m above the ground, with free look
//!   and a field of view the player sets ([`crate::settings`]). In a talk
//!   the view turns to the speaker ([`super::talk`]). The view-model layer for arms and the held item comes with the humanoid
//!   (step 49).
//! - **Switching.** V switches, as does the wheel: zooming in past 2.5 m
//!   goes to first person, and zooming out of first person comes back at
//!   2.5 m. First person is not allowed in a fight by rounds.
//! - **Turning.** In mouse look ([`super::look`]) moving the mouse turns
//!   the camera (orbit in third person, look in first) with no button held.
//!   With the cursor showing, dragging with the right button still turns it.
//! - **Snapping (§3.2, §3.3).** Translation is snapped, rotation is not.
//!   The camera's position, taken in its own right and up axes, snaps to
//!   the world size of one canvas pixel at the focus distance (the orbit
//!   target in third person). What is left, under a pixel, slides the shown
//!   canvas inside its 2 px guard ([`CanvasSubPixel`]) in whole screen
//!   pixels, so motion stays smooth on the screen while the canvas is drawn
//!   from a camera on a fixed lattice. The lattice is laid in whole-world
//!   metres (`f64`), so moving the floating origin never shifts it.
//!
//! Nothing here reads the clock: the camera is a pure function of the
//! focus, the loaded ground and the rig's angles, so a camera with no input
//! is drawn from exactly the same place every frame (the step's check).

use bevy::input::mouse::MouseScrollUnit;
use bevy::math::DVec3;
use bevy::prelude::*;
use varif_core::WorldCell;

use super::company::SADDLE;
use super::ground::{cell_position, GroundOrigin, TerrainStream, ViewFocus};
use super::params::{CanvasLayout, GroundView, MouseAndKeys, ViewHolders};
use super::terrain::{surface_height, CELL_METRES, STEP_HEIGHT};
use crate::game::GameWorld;
use crate::render::camera::{
    perspective_projection_across, CanvasSubPixel, WorldCamera, PERSPECTIVE_FOV_DEGREES,
};

/// The third-person pitch range, in degrees looking down (spec §5.1).
pub const THIRD_PERSON_PITCH: (f32, f32) = (-35.0, 70.0);

/// The first-person pitch range, in degrees looking down. PLACEHOLDER:
/// short of straight up or down, so the look never flips.
pub const FIRST_PERSON_PITCH: (f32, f32) = (-80.0, 80.0);

/// The third-person orbit distance, in metres: default, nearest, furthest
/// (spec §5.1).
pub const ORBIT_DISTANCE: f32 = 4.0;
pub const ORBIT_NEAREST: f32 = 2.5;
pub const ORBIT_FURTHEST: f32 = 8.0;

/// How far right of the party the third-person camera looks past, in
/// metres (spec §5.1).
pub const SHOULDER_OFFSET: f32 = 0.5;

/// How high above the ground the third-person camera orbits, in metres:
/// about the shoulder of a 1.8 m person. PLACEHOLDER until the humanoid
/// (step 49).
pub const ORBIT_HEIGHT: f32 = 1.6;

/// The first-person eye height, in metres (spec §5.1).
pub const EYE_HEIGHT: f32 = 1.65;

/// The pitch the rig starts at, in degrees looking down. PLACEHOLDER.
pub const START_PITCH: f32 = 20.0;

/// Degrees turned per screen pixel of mouse drag. PLACEHOLDER.
pub const TURN_PER_PIXEL: f32 = 0.15;

/// Metres zoomed per wheel line. PLACEHOLDER.
pub const ZOOM_PER_LINE: f32 = 0.5;

/// Screen pixels of smooth scrolling (touchpads) per wheel line.
pub const PIXELS_PER_LINE: f32 = 40.0;

/// How far above the ground the third-person camera keeps, in metres.
/// PLACEHOLDER.
pub const GROUND_CLEARANCE: f32 = 0.3;

/// How far apart collision samples the line from the party to the camera,
/// in metres. PLACEHOLDER.
pub const COLLISION_STEP: f32 = 0.25;

/// The distance first-person translation is snapped at, in metres: there
/// is no orbit target, so it is the third-person default. PLACEHOLDER.
pub const FIRST_PERSON_FOCUS: f32 = ORBIT_DISTANCE;

/// The camera's mode while exploring (spec §5.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RigMode {
    #[default]
    ThirdPerson,
    FirstPerson,
}

/// Where the camera looks from, set by the player. Angles in degrees.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct CameraRig {
    pub mode: RigMode,
    /// The heading looked along, clockwise from north: 0 looks north, 90
    /// east. In `[0, 360)`.
    pub yaw: f32,
    /// How far down the camera looks. In third person it is also how high
    /// the camera stands over the orbit target.
    pub pitch: f32,
    /// The third-person orbit distance wanted, before collision.
    pub distance: f32,
}

impl Default for CameraRig {
    fn default() -> Self {
        Self {
            mode: RigMode::ThirdPerson,
            yaw: 0.0,
            pitch: START_PITCH,
            distance: ORBIT_DISTANCE,
        }
    }
}

impl CameraRig {
    /// The field of view across the shown canvas, in degrees, when
    /// `first_person` is the player's setting for first person.
    pub fn fov_degrees(&self, first_person: f32) -> f32 {
        match self.mode {
            RigMode::ThirdPerson => PERSPECTIVE_FOV_DEGREES,
            RigMode::FirstPerson => first_person,
        }
    }

    fn pitch_range(&self) -> (f32, f32) {
        match self.mode {
            RigMode::ThirdPerson => THIRD_PERSON_PITCH,
            RigMode::FirstPerson => FIRST_PERSON_PITCH,
        }
    }

    /// Turns by a mouse drag of `drag` screen pixels: right turns right,
    /// down looks down.
    pub fn turn(&mut self, drag: Vec2) {
        self.yaw = (self.yaw + drag.x * TURN_PER_PIXEL).rem_euclid(360.0);
        let (low, high) = self.pitch_range();
        self.pitch = (self.pitch + drag.y * TURN_PER_PIXEL).clamp(low, high);
    }

    /// Zooms in by `lines` wheel lines (out when negative). Zooming in past
    /// the nearest orbit goes to first person, unless `held` in third by a
    /// fight or a talk; zooming
    /// out of first person comes back at the nearest orbit.
    pub fn zoom(&mut self, lines: f32, held: bool) {
        if lines == 0.0 {
            return;
        }
        match self.mode {
            RigMode::ThirdPerson => {
                if lines > 0.0 && self.distance <= ORBIT_NEAREST && !held {
                    self.set_mode(RigMode::FirstPerson);
                } else {
                    self.distance = (self.distance - lines * ZOOM_PER_LINE)
                        .clamp(ORBIT_NEAREST, ORBIT_FURTHEST);
                }
            }
            RigMode::FirstPerson => {
                if lines < 0.0 {
                    self.distance = ORBIT_NEAREST;
                    self.set_mode(RigMode::ThirdPerson);
                }
            }
        }
    }

    /// Switches to `mode`, keeping the heading and as much of the pitch as
    /// the new mode allows.
    pub fn set_mode(&mut self, mode: RigMode) {
        self.mode = mode;
        let (low, high) = self.pitch_range();
        self.pitch = self.pitch.clamp(low, high);
    }

    /// The camera's turn: yaw about up, then pitch down about its right.
    pub fn rotation(&self) -> Quat {
        Quat::from_euler(
            EulerRot::YXZ,
            -self.yaw.to_radians(),
            -self.pitch.to_radians(),
            0.0,
        )
    }
}

/// Where the rig puts the camera, before snapping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RigPose {
    pub translation: Vec3,
    pub rotation: Quat,
    /// The distance translation is snapped at (spec §3.2): to the orbit
    /// target in third person.
    pub focus: f32,
}

/// Where `rig` puts the camera for a party standing at `feet`, with the
/// ground's height (in metres, from the same origin) at a point given by
/// `ground_at`, or `None` where no ground is loaded (no collision there).
pub fn pose(rig: &CameraRig, feet: Vec3, ground_at: impl Fn(Vec3) -> Option<f32>) -> RigPose {
    let rotation = rig.rotation();
    match rig.mode {
        RigMode::FirstPerson => RigPose {
            translation: feet + Vec3::Y * EYE_HEIGHT,
            rotation,
            focus: FIRST_PERSON_FOCUS,
        },
        RigMode::ThirdPerson => {
            let pivot = feet + Vec3::Y * ORBIT_HEIGHT;
            // Right of the heading, level.
            let right = Quat::from_rotation_y(-rig.yaw.to_radians()) * Vec3::X;
            let target = pivot + right * SHOULDER_OFFSET;
            let back = rotation * Vec3::Z;
            let wanted = target + back * rig.distance;
            let clear = |at: Vec3| ground_at(at).is_none_or(|h| at.y >= h + GROUND_CLEARANCE);
            // Walk out from the party's head to the wanted spot, and stop
            // at the last sample the ground does not cover.
            let reach = pivot.distance(wanted);
            let steps = (reach / COLLISION_STEP).ceil().max(1.0) as u32;
            let mut free = 0.0;
            for i in 1..=steps {
                let share = i as f32 / steps as f32;
                if !clear(pivot.lerp(wanted, share)) {
                    break;
                }
                free = share;
            }
            let translation = pivot.lerp(wanted, free);
            let focus = (target - translation).dot(rotation * Vec3::NEG_Z);
            RigPose {
                translation,
                rotation,
                focus: focus.max(COLLISION_STEP),
            }
        }
    }
}

/// The world size of one canvas pixel at `focus` metres, for a field of
/// view of `fov_degrees` across `shown_width` pixels.
pub fn pixel_metres(focus: f32, fov_degrees: f32, shown_width: u32) -> f32 {
    2.0 * focus * (fov_degrees.to_radians() / 2.0).tan() / shown_width as f32
}

/// Snaps `translation` (from the floating origin, which is `origin` metres
/// from the world's corner) to the lattice of `pixel` metres in the
/// camera's right and up axes, and returns where the camera goes and the
/// canvas slide that makes up the rest, in whole screen pixels at `scale`.
pub fn snap(
    translation: Vec3,
    rotation: Quat,
    origin: DVec3,
    pixel: f32,
    scale: u32,
) -> (Vec3, Vec2) {
    let world = origin + translation.as_dvec3();
    let rotation = rotation.as_dquat();
    let right = rotation * DVec3::X;
    let up = rotation * DVec3::Y;
    let pixel = f64::from(pixel);
    let (across, high) = (world.dot(right), world.dot(up));
    let (snapped_across, snapped_high) = (
        (across / pixel).round() * pixel,
        (high / pixel).round() * pixel,
    );
    let moved = right * (snapped_across - across) + up * (snapped_high - high);
    let placed = (world + moved - origin).as_vec3();
    // How far the camera was put left of and below where it should be, in
    // canvas pixels, held to whole screen pixels.
    let scale = f64::from(scale.max(1));
    let whole = |pixels: f64| ((pixels * scale).round() / scale) as f32;
    let left = whole((across - snapped_across) / pixel);
    let below = whole((high - snapped_high) / pixel);
    // A camera too far left draws the world too far right, so the canvas
    // is shown from further right; too low draws it too high, so the canvas
    // is shown from further up (y down in the image).
    (placed, Vec2::new(left, -below))
}

/// The ground's height in metres at `at` (from the floating origin),
/// erring high: the highest of the four cells round the nearest cell
/// corner, so the camera stays above the drawn ground, which is never
/// higher than the cells it joins. `None` where no chunk is loaded.
pub fn ground_height(stream: &TerrainStream, origin: GroundOrigin, at: Vec3) -> Option<f32> {
    let corner = origin.0.origin();
    let cx = i64::from(corner.x) + (at.x / CELL_METRES).round() as i64;
    let cy = i64::from(corner.y) + (at.z / CELL_METRES).round() as i64;
    let mut highest: Option<i16> = None;
    for (x, y) in [(cx - 1, cy - 1), (cx, cy - 1), (cx - 1, cy), (cx, cy)] {
        let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
            continue;
        };
        let cell = WorldCell::new(x, y);
        let Some(chunk) = stream.streamer.chunk(cell.chunk()) else {
            continue;
        };
        let (ix, iy) = cell.in_chunk();
        let height = chunk.height(ix, iy);
        highest = Some(highest.map_or(height, |h| h.max(height)));
    }
    highest.map(|h| f32::from(h) * STEP_HEIGHT)
}

/// Turns, zooms and switches the rig from the mouse and V.
pub(crate) fn steer_rig(
    input: MouseAndKeys,
    holders: ViewHolders,
    world: Option<Res<GameWorld>>,
    pointer: Option<Res<super::look::PointerMode>>,
    gaze: Option<Res<super::stargaze::Stargaze>>,
    mut rig: ResMut<CameraRig>,
) {
    let MouseAndKeys {
        keys,
        buttons,
        motion,
        scroll,
    } = input;
    let ViewHolders {
        strategy,
        tactical,
        free,
    } = holders;
    if free.is_some_and(|free| free.share > 0.0) || strategy.is_some_and(|s| s.open()) {
        return;
    }
    // The fight camera has the keys and the wheel.
    if tactical.is_some_and(|view| view.engaged()) {
        return;
    }
    // So does the look at the stars, and it leaves the rig alone.
    if gaze.is_some_and(|gaze| gaze.is_open()) {
        return;
    }
    // In real time the player may fight in first person.
    let by_rounds = |world: &varif_core::World| world.fight.is_some() && !world.fights_live();
    let fighting = world.as_ref().is_some_and(|world| by_rounds(&world.0));
    let talking = world.is_some_and(|world| world.0.conversation.is_some());
    let mut next = *rig;
    if fighting && next.mode == RigMode::FirstPerson {
        next.set_mode(RigMode::ThirdPerson);
    }
    // A talk in first person has the view ([`super::talk`]), and no talk
    // changes from one mode to the other.
    if talking && next.mode == RigMode::FirstPerson {
        return;
    }
    let held = fighting || talking;
    if keys.is_some_and(|keys| keys.just_pressed(KeyCode::KeyV)) && !held {
        next.set_mode(match next.mode {
            RigMode::ThirdPerson => RigMode::FirstPerson,
            RigMode::FirstPerson => RigMode::ThirdPerson,
        });
    }
    let dragging = buttons.is_some_and(|buttons| buttons.pressed(MouseButton::Right));
    let looking = pointer.is_some_and(|mode| *mode == super::look::PointerMode::Look);
    if let (true, Some(motion)) = (dragging || looking, motion) {
        if motion.delta != Vec2::ZERO {
            next.turn(motion.delta);
        }
    }
    if let Some(scroll) = scroll {
        let lines = match scroll.unit {
            MouseScrollUnit::Line => scroll.delta.y,
            MouseScrollUnit::Pixel => scroll.delta.y / PIXELS_PER_LINE,
        };
        next.zoom(lines, held);
    }
    rig.set_if_neq(next);
}

/// The height of the drawn ground under the party's feet at `focus`,
/// blended across the cell, so walking freely glides over gentle ground
/// rather than jumping a step at each cell (playtest of 16 Dec). `None`
/// until the focus's chunk is built.
pub fn feet_height(stream: &TerrainStream, focus: &ViewFocus) -> Option<f32> {
    let n = stream.streamer.neighbourhood(focus.cell.chunk())?;
    let (x, y) = focus.cell.in_chunk();
    Some(surface_height(
        &n,
        x as i32,
        y as i32,
        focus.offset.x + 0.5,
        focus.offset.y + 0.5,
    ))
}

/// Where the party's feet are, from the floating origin, standing on
/// ground `height` at `focus`.
pub fn feet_position(focus: &ViewFocus, height: f32, origin: GroundOrigin) -> Vec3 {
    cell_position(focus.cell, height, origin)
        + Vec3::new(focus.offset.x, 0.0, focus.offset.y) * CELL_METRES
}

/// Puts the world camera where the rig says, snapped, with its field of
/// view, and slides the canvas by what snapping left over.
pub(crate) fn place_camera(
    looking: super::talk::Looking,
    holders: ViewHolders,
    ground: GroundView,
    (canvas, lapse): (CanvasLayout, Option<Res<super::time_lapse::TimeLapse>>),
    mut last_height: Local<Option<f32>>,
    mut shift: ResMut<CanvasSubPixel>,
    mut cameras: Query<(&mut Transform, &mut Projection), With<WorldCamera>>,
) {
    let ViewHolders {
        strategy,
        tactical,
        free,
    } = holders;
    let GroundView {
        focus,
        origin,
        stream,
        ..
    } = ground;
    let CanvasLayout { fit, size, guard } = canvas;
    if strategy.is_some_and(|s| s.active) {
        return;
    }
    let (Some(focus), Some(origin)) = (focus, origin) else {
        return;
    };
    let stream = stream.as_deref();
    // Until the focus's chunk is built, keep the last height.
    let height = stream
        .and_then(|stream| feet_height(stream, &focus))
        .or(*last_height);
    *last_height = height;
    let feet = feet_position(&focus, height.unwrap_or(0.0), *origin);
    let (_, mut fov) = looking.look();
    let pose_of = |rig: &CameraRig| {
        pose(rig, feet, |at| {
            stream.and_then(|stream| ground_height(stream, *origin, at))
        })
    };
    let rig = looking.below().0;
    let mut pose = pose_of(&rig);
    if let Some(free) = free.as_deref() {
        pose.translation += pose.rotation * Vec3::X * free.moves_aside(rig.mode);
        pose.translation.y += free.saddle * SADDLE;
        free.unsettle(&mut pose, &mut fov);
    }
    // The look at the stars is from the party's own eyes.
    if let Some((sky, share)) = looking.gaze().sight() {
        pose = super::tactical::blend_pose(pose, pose_of(&sky), share);
    }
    // A fight on the ground eases the camera to the fight view (step 52).
    if let Some(view) = tactical.as_deref().filter(|view| view.engaged()) {
        let centre = view.centre.unwrap_or(feet);
        pose = super::tactical::blend_pose(
            pose,
            super::tactical::tactical_pose(view, centre),
            view.blend,
        );
        fov = PERSPECTIVE_FOV_DEGREES;
    }
    // A paused fight lets it loose ([`super::skirmish`]).
    if let Some(free) = free.as_deref().filter(|free| free.share > 0.0) {
        let loose = free.pose(*origin, |at| {
            stream.and_then(|stream| ground_height(stream, *origin, at))
        });
        pose = super::tactical::blend_pose(pose, loose, free.share);
        fov = free.fov(fov);
    }
    // The way going by is seen from up in the air.
    if let Some(lapse) = lapse {
        pose = lapse.carry(pose, &looking.below().0, *origin);
    }
    let pixel = pixel_metres(pose.focus, fov, size.0.x);
    let corner = origin.0.origin();
    let origin_metres = DVec3::new(
        f64::from(corner.x) * f64::from(CELL_METRES),
        0.0,
        f64::from(corner.y) * f64::from(CELL_METRES),
    );
    let (translation, slide) = snap(
        pose.translation,
        pose.rotation,
        origin_metres,
        pixel,
        fit.scale,
    );
    shift.set_if_neq(CanvasSubPixel(slide));
    let wanted = Transform {
        translation,
        rotation: pose.rotation,
        ..default()
    };
    let wanted_projection = perspective_projection_across(size.0, *guard, fov);
    for (mut transform, mut projection) in &mut cameras {
        if *transform != wanted {
            *transform = wanted;
        }
        let same = matches!(&*projection, Projection::Perspective(current)
            if current.fov == wanted_projection.fov
                && current.aspect_ratio == wanted_projection.aspect_ratio);
        if !same {
            *projection = Projection::Perspective(wanted_projection.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLAT: fn(Vec3) -> Option<f32> = |_| Some(0.0);

    fn near(a: Vec3, b: Vec3) -> bool {
        a.distance(b) < 1e-4
    }

    /// Third person orbits four metres behind the shoulder; first person
    /// is at eye height.
    #[test]
    fn third_person_orbits_four_metres_behind_the_shoulder() {
        let rig = CameraRig {
            pitch: 0.0,
            ..default()
        };
        let placed = pose(&rig, Vec3::ZERO, FLAT);
        // Heading north, level: the camera is 4 m south of a point 0.5 m
        // east of the party, at shoulder height, looking north.
        assert!(near(
            placed.translation,
            Vec3::new(SHOULDER_OFFSET, ORBIT_HEIGHT, ORBIT_DISTANCE)
        ));
        assert!(near(placed.rotation * Vec3::NEG_Z, Vec3::NEG_Z));
        assert!((placed.focus - ORBIT_DISTANCE).abs() < 1e-4);

        // Heading east, looking 30° down.
        let rig = CameraRig {
            yaw: 90.0,
            pitch: 30.0,
            ..default()
        };
        let placed = pose(&rig, Vec3::ZERO, FLAT);
        let forward = placed.rotation * Vec3::NEG_Z;
        let down = 30f32.to_radians();
        assert!(near(forward, Vec3::new(down.cos(), -down.sin(), 0.0)));
        let target = Vec3::new(0.0, ORBIT_HEIGHT, SHOULDER_OFFSET);
        assert!(near(placed.translation, target - forward * ORBIT_DISTANCE));

        // First person is at eye height, whatever the ground round it.
        let rig = CameraRig {
            mode: RigMode::FirstPerson,
            yaw: 45.0,
            ..default()
        };
        let feet = Vec3::new(10.0, 3.0, -2.0);
        let placed = pose(&rig, feet, |_| Some(100.0));
        assert_eq!(placed.translation, feet + Vec3::Y * EYE_HEIGHT);
    }

    #[test]
    fn pitch_and_zoom_stay_in_the_spec_ranges() {
        let mut rig = CameraRig::default();
        rig.turn(Vec2::new(0.0, 10_000.0));
        assert_eq!(rig.pitch, 70.0);
        rig.turn(Vec2::new(0.0, -10_000.0));
        assert_eq!(rig.pitch, -35.0);
        rig.turn(Vec2::new(-1.0 / TURN_PER_PIXEL, 0.0));
        assert!((rig.yaw - 359.0).abs() < 1e-3, "yaw wraps: {}", rig.yaw);

        let mut rig = CameraRig::default();
        rig.zoom(-100.0, false);
        assert_eq!(rig.distance, ORBIT_FURTHEST);
        rig.zoom(100.0, false);
        assert_eq!(
            (rig.mode, rig.distance),
            (RigMode::ThirdPerson, ORBIT_NEAREST)
        );
        // One more line in, at the nearest orbit: first person.
        rig.zoom(1.0, false);
        assert_eq!(rig.mode, RigMode::FirstPerson);
        assert_eq!(rig.fov_degrees(80.0), 80.0);
        rig.turn(Vec2::new(0.0, 10_000.0));
        assert_eq!(rig.pitch, 80.0);
        // Back out comes to the nearest orbit, pitch clamped to the orbit.
        rig.zoom(-1.0, false);
        assert_eq!(
            (rig.mode, rig.distance),
            (RigMode::ThirdPerson, ORBIT_NEAREST)
        );
        assert_eq!(rig.pitch, 70.0);
        assert_eq!(rig.fov_degrees(80.0), 60.0);
        // Not in a fight.
        rig.zoom(10.0, true);
        assert_eq!(rig.mode, RigMode::ThirdPerson);
    }

    #[test]
    fn rising_ground_pulls_the_camera_in() {
        let rig = CameraRig {
            pitch: 0.0,
            ..default()
        };
        // A wall of ground 2 m behind the party, south of it.
        let ridge = |at: Vec3| Some(if at.z > 2.0 { 10.0 } else { 0.0 });
        let placed = pose(&rig, Vec3::ZERO, ridge);
        assert!(placed.translation.z <= 2.0, "{:?}", placed.translation);
        assert!(placed.translation.z > 2.0 - COLLISION_STEP * 2.0);
        assert!(placed.focus < ORBIT_DISTANCE);
        // Ground under the whole orbit, a little below the wanted spot.
        let rig = CameraRig {
            pitch: -35.0,
            ..default()
        };
        let placed_low = pose(&rig, Vec3::ZERO, FLAT);
        assert!(placed_low.translation.y >= GROUND_CLEARANCE - 1e-4);
    }

    #[test]
    fn snapping_lands_on_the_pixel_lattice_and_the_canvas_makes_up_the_rest() {
        let rotation = CameraRig {
            yaw: 30.0,
            pitch: 20.0,
            ..default()
        }
        .rotation();
        let pixel = pixel_metres(4.0, 60.0, 640);
        let origin = DVec3::new(1_234_560.0, 0.0, 2_345_670.0);
        for scale in [1, 2, 3, 4] {
            for i in 0..50 {
                let at = Vec3::new(i as f32 * 0.0137, 5.0, i as f32 * -0.021);
                let (placed, slide) = snap(at, rotation, origin, pixel, scale);
                let world = origin + placed.as_dvec3();
                let rot = rotation.as_dquat();
                for axis in [rot * DVec3::X, rot * DVec3::Y] {
                    let steps = world.dot(axis) / f64::from(pixel);
                    assert!((steps - steps.round()).abs() < 1e-2, "on the lattice");
                }
                // Only right and up move; depth is kept.
                let forward = rotation * Vec3::NEG_Z;
                assert!(((placed - at).dot(forward)).abs() < 1e-3);
                // The slide is under a pixel and whole screen pixels.
                for part in [slide.x, slide.y] {
                    assert!(part.abs() <= 0.5 + 1e-6);
                    let screen = part * scale as f32;
                    assert!((screen - screen.round()).abs() < 1e-4);
                }
                // The slide puts back what the snap took, to within half a
                // screen pixel.
                let moved = placed - at;
                let left = -moved.dot(rotation * Vec3::X) / pixel;
                let below = -moved.dot(rotation * Vec3::Y) / pixel;
                let tolerance = 0.5 / scale as f32 + 1e-3;
                assert!((slide.x - left).abs() <= tolerance);
                assert!((slide.y + below).abs() <= tolerance);
            }
        }

        // Moving the origin does not move the lattice: the same spot,
        // measured from an origin one chunk east, snaps to the same place.
        let at = Vec3::new(12.25, 6.0, -7.75);
        let origin = DVec3::new(64_000.0, 0.0, 128_000.0);
        let (placed, slide) = snap(at, rotation, origin, pixel, 3);
        let moved = origin + DVec3::new(64.0, 0.0, 0.0);
        let (again, slide_again) = snap(at - Vec3::X * 64.0, rotation, moved, pixel, 3);
        assert!(near(placed, again + Vec3::X * 64.0));
        assert_eq!(slide, slide_again);
    }
}
