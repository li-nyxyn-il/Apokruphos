//! Watching a journey go by in the world, not on the map (Casimir, 29 Dec
//! 2026): the view rises from the party's shoulder, is carried over the
//! country to where they are going while the sun crosses the sky, and comes
//! down to them there.
//!
//! The rules have the whole journey done at once, and the playback
//! ([`crate::game::playback`]) goes through it a beat at a time. This file
//! only turns what the playback shows into a place to look from:
//!
//! - **Where.** [`TimeLapse::at`] is the point of the way the playback has
//!   come to: on a road along its line, off it on the straight way across.
//!   The bends of a road are rounded off and a jump from one stretch to the
//!   next is taken up over a moment ([`SLIP_SECONDS`]).
//! - **On what ground.** Nothing near can be built at that speed. The
//!   ground the party left stays until coarse ground is built with no hole in
//!   it for the near ground ([`super::far`]), which then follows the view.
//!   Meanwhile the near ground is built at the end of the way
//!   ([`TimeLapse::ground_cell`]) and shown once the view has come there.
//! - **From how high.** [`TimeLapse::lift`] blends the rig's camera
//!   ([`super::rig`]) into one [`HIGH`] over the ground and higher when
//!   faster. The view turns with the way, and the player can still look
//!   round.
//!
//! The map takes over when the player asks for it, and on a road with no
//! drawn shape, where there is nothing to see.

use bevy::math::DVec2;
use bevy::prelude::*;
use varif_core::{ground_height_coarse, World as VarifWorld, WorldCell, WorldGen};
use varif_core::{STEP_METRES, SUB_STEPS};

use super::far::{curvature_drop, FarTerrain};
use super::ground::{party_focus, Ground, GroundOrigin, TerrainChunk, ViewFocus};
use super::rig::{CameraRig, RigPose, START_PITCH};
use super::strategy::StrategyView;
use super::terrain::CELL_METRES;
use super::woods::WoodsTile;
use crate::game::level::ActiveBubble;
use crate::game::playback::{Playback, PlaybackQueue, Spot};
use crate::game::travel::Watching;
use crate::game::GameWorld;

/// How high over the ground the view is carried, in metres, with this many
/// more for every metre a second, up to [`HIGHEST`]. PLACEHOLDER.
pub const HIGH: f32 = 45.0;
pub const HIGHER_BY_SPEED: f32 = 0.05;
pub const HIGHEST: f32 = 160.0;

/// The least height over the ground below, in metres. PLACEHOLDER.
const LOWEST: f32 = 18.0;

/// Seconds the view takes to rise, and to come down. PLACEHOLDER.
pub const RISE_SECONDS: f32 = 1.4;
pub const FALL_SECONDS: f32 = 1.6;

/// How long a jump in the way is taken up over, and how quickly the view
/// turns, changes its height and its speed, in seconds (time constants).
/// PLACEHOLDER.
const SLIP_SECONDS: f32 = 0.35;
const TURN_SECONDS: f32 = 0.5;
const HEIGHT_SECONDS: f32 = 0.35;
const SPEED_SECONDS: f32 = 0.25;

/// A jump longer than this, in cells, is a cut: the way was skipped.
const CUT_CELLS: f64 = 1500.0;

/// A way shorter than this, in cells, is gone over the near ground as it is.
const SHORT_CELLS: f64 = 100.0;

/// How near the end, in cells, the ground there is drawn as soon as it is
/// built. PLACEHOLDER.
const ARRIVING_CELLS: f64 = 800.0;

/// How far down the carried view looks when the rig looks down
/// [`START_PITCH`], in degrees. PLACEHOLDER.
const LEVEL_PITCH: f32 = 7.0;

/// How much of a road on either side of the party its bends are rounded off
/// over, in half cells. PLACEHOLDER.
const BEND_HALF_CELLS: i64 = 500;

/// The ground drawn under the way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Under {
    /// What the party left, near and far.
    #[default]
    Start,
    /// Coarse ground with no hole in it.
    Over,
    /// What lies round the end of the way, near and far.
    End,
}

/// The view as it is carried along: see the module's own words.
#[derive(Resource, Clone, Debug, Default)]
pub struct TimeLapse {
    /// The way is being watched in the world now.
    on: bool,
    /// The view is off the rig: on the way, or yet to come down after it.
    aloft: bool,
    /// How far the camera is from the rig's, 0 to 1.
    lift: f32,
    /// Where the way has come to, in cells.
    at: DVec2,
    /// What is left of the last jump, in cells.
    slip: DVec2,
    /// The way gone, in degrees clockwise from north, once it is known.
    heading: Option<f32>,
    /// Metres a second over the ground.
    speed: f32,
    /// The height the camera is carried at, in metres above the sea.
    height: Option<f32>,
    under: Under,
    /// Where the view rose from, and where the way ends.
    from: Option<WorldCell>,
    to: Option<WorldCell>,
}

impl TimeLapse {
    /// The way is being watched in the world now, so the map stays down.
    pub fn is_moving(&self) -> bool {
        self.on
    }

    /// The camera is off the rig.
    pub fn is_aloft(&self) -> bool {
        self.aloft
    }

    /// Where the way has come to, in cells.
    pub fn at(&self) -> DVec2 {
        self.at
    }

    /// Where it ends.
    pub fn to(&self) -> Option<WorldCell> {
        self.to
    }

    /// How fast it goes and which way, in cells a second.
    pub fn velocity(&self) -> DVec2 {
        let turn = f64::from(self.heading.unwrap_or(0.0)).to_radians();
        DVec2::new(turn.sin(), -turn.cos()) * f64::from(self.speed / CELL_METRES)
    }

    /// Whether the ground must be the coarse one with no hole in it. Once
    /// the ground at the end is drawn there is no going back.
    pub fn wants_over(&self) -> bool {
        let Some(to) = self.to.filter(|_| self.aloft && !self.is_short()) else {
            return false;
        };
        match self.under {
            Under::Start => true,
            Under::Over => self.on && self.at.distance(cell_point(to)) > ARRIVING_CELLS,
            Under::End => false,
        }
    }

    fn is_short(&self) -> bool {
        match (self.from, self.to) {
            (Some(from), Some(to)) => cell_point(from).distance(cell_point(to)) < SHORT_CELLS,
            _ => false,
        }
    }

    /// The cell the near ground is built round when it is not where the view
    /// is: the start of the way until the coarse ground is drawn, and its end
    /// from then on.
    pub fn ground_cell(&self) -> Option<WorldCell> {
        if !self.aloft || self.is_short() {
            return None;
        }
        match self.under {
            Under::Start => self.from,
            Under::Over | Under::End => self.to,
        }
    }

    /// The rig's `pose` carried up into the air above `corner`, the origin
    /// the positions are measured from.
    pub fn carry(&self, pose: RigPose, rig: &CameraRig, origin: GroundOrigin) -> RigPose {
        let (true, Some(height)) = (self.aloft, self.height) else {
            return pose;
        };
        let corner = origin.0.origin();
        let from_corner = self.at + 0.5 - DVec2::new(corner.x.into(), corner.y.into());
        let plan = (from_corner * f64::from(CELL_METRES)).as_vec2();
        let pitch = (LEVEL_PITCH + (rig.pitch - START_PITCH) * 0.8).clamp(-35.0, 70.0);
        let over = RigPose {
            translation: Vec3::new(plan.x, height, plan.y),
            rotation: CameraRig { pitch, ..*rig }.rotation(),
            focus: pose.focus.max(HIGH),
        };
        super::tactical::blend_pose(pose, over, self.lift)
    }
}

/// A cell as a point.
fn cell_point(cell: WorldCell) -> DVec2 {
    DVec2::new(cell.x.into(), cell.y.into())
}

/// The nearest cell to a point.
fn point_cell(at: DVec2) -> WorldCell {
    let at = at.round().as_ivec2();
    WorldCell::new(at.x, at.y)
}

/// Where on the ground the playback shows the party, in cells. `None` on a
/// road with no drawn shape.
pub fn way_point(playback: &Playback, world: &VarifWorld, gen: &WorldGen) -> Option<DVec2> {
    let key = |id| world.place(id).map(|place| place.key.as_str());
    match playback.shown.spot {
        Spot::Field(cell) => Some(playback.between().unwrap_or(cell_point(cell))),
        Spot::Road { from, to, fraction } => {
            let from = key(from)?;
            let track = gen.track(from, key(to)?)?;
            let whole = track.length();
            let share = if track.from == from {
                f64::from(fraction)
            } else {
                1.0 - f64::from(fraction)
            };
            let along = share * whole as f64;
            let near = along.round() as i64;
            let bend = BEND_HALF_CELLS.min(near).min(whole - near).max(0);
            // A road's cells are whole ones: between two of them, the
            // average over the stretch still moves evenly.
            let (mut sum, mut count) = (DVec2::ZERO, 0.0);
            for i in -8..=8 {
                sum += cell_point(track.cell_at((near + bend * i / 8).clamp(0, whole)));
                count += 1.0;
            }
            Some(sum / count)
        }
        Spot::Place(place) => {
            if !world.away() && world.party_at == place {
                return party_focus(world, gen).map(cell_point);
            }
            let key = key(place)?;
            let end = gen.roads.lines.iter().find_map(|line| {
                (line.from == key)
                    .then(|| line.start())
                    .or_else(|| (line.to == key).then(|| line.end()))
            })?;
            Some(cell_point(end))
        }
    }
}

/// `value` drawn toward `goal` for `dt` seconds with a time constant.
fn ease(value: f32, goal: f32, dt: f32, seconds: f32) -> f32 {
    value + (goal - value) * (1.0 - (-dt / seconds).exp())
}

/// The turn from `from` to `to`, in degrees, the short way.
fn turn_between(from: f32, to: f32) -> f32 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}

/// The height of the coarse ground at `cell`, in metres, as it is drawn.
pub(super) fn drawn_height(gen: &WorldGen, far: &FarTerrain, cell: WorldCell) -> f32 {
    let (level, drop_origin) = far.level_at(cell).unwrap_or((1, (cell.x, cell.y)));
    let sub = ground_height_coarse(gen.seed, &gen.maps, cell, level);
    let high = sub as f32 / SUB_STEPS as f32 * STEP_METRES as f32;
    high.max(0.0) - curvature_drop((cell.x, cell.y), drop_origin)
}

/// Carries the view along: before the map is shown or not.
#[allow(clippy::too_many_arguments)]
pub(crate) fn carry_the_view(
    time: Res<Time>,
    game: Option<Res<GameWorld>>,
    queue: Option<Res<PlaybackQueue>>,
    watching: Option<Res<Watching>>,
    bubble: Option<Res<ActiveBubble>>,
    strategy: Option<Res<StrategyView>>,
    (ground, far): (Option<Res<Ground>>, Option<Res<FarTerrain>>),
    focus: Option<Res<ViewFocus>>,
    mut lapse: ResMut<TimeLapse>,
    mut rig: ResMut<CameraRig>,
) {
    let (Some(game), Some(queue), Some(watching), Some(ground), Some(far), Some(focus)) =
        (game, queue, watching, ground, far, focus)
    else {
        return;
    };
    let gen = &*ground.gen;
    let world = &game.0;
    let dropped_in = bubble.is_some_and(|bubble| bubble.is_dropped_in());
    let watched = watching.wanted && watching.under_way && !dropped_in;
    // A card stops the way, but not the watching of it.
    let point = watched
        .then(|| way_point(&queue.0, world, gen))
        .flatten()
        .or_else(|| {
            let there = cell_point(focus.cell) + focus.offset.as_dvec2();
            (lapse.aloft && dropped_in).then_some(there)
        });
    let Some(point) = point else {
        if lapse.on || lapse.aloft {
            *lapse = TimeLapse::default();
        }
        return;
    };
    let dt = time.delta_secs();
    // The map is put down or taken up after this, for this frame.
    let on_the_map = strategy.is_some_and(|strategy| strategy.active);
    if watched && !lapse.aloft {
        *lapse = TimeLapse {
            aloft: true,
            at: cell_point(focus.cell) + focus.offset.as_dvec2(),
            from: Some(focus.cell),
            under: if far.is_over() {
                Under::Over
            } else {
                Under::Start
            },
            // Coming back from the map, the view is up already.
            lift: if on_the_map { 1.0 } else { 0.0 },
            ..default()
        };
    }
    lapse.on = watched;
    lapse.to = party_focus(world, gen).or(lapse.to);

    let before = lapse.at;
    let whole = point + lapse.slip;
    // What the way itself did since the last frame, against a jump.
    let far_off = whole.distance(before);
    let stride = f64::from((lapse.speed / CELL_METRES).max(60.0) * dt * 3.0) + 2.0;
    if far_off > CUT_CELLS.max(stride) {
        lapse.slip = DVec2::ZERO;
        lapse.speed = 0.0;
        lapse.height = None;
        lapse.at = point;
    } else {
        if far_off > stride {
            // Such as from where they stood to where the road begins.
            lapse.slip = before - point;
        }
        lapse.slip *= f64::from((-dt / SLIP_SECONDS).exp());
        lapse.at = point + lapse.slip;
        let gone = lapse.at - before;
        if dt > 0.0 {
            let now = gone.length() as f32 * CELL_METRES / dt;
            lapse.speed = ease(lapse.speed, now, dt, SPEED_SECONDS);
        }
        if gone.length() > 0.05 && lapse.on {
            let way = (gone.x.atan2(-gone.y) as f32).to_degrees();
            if lapse.heading.is_none() && lapse.lift >= 1.0 {
                rig.yaw = way.rem_euclid(360.0);
            }
            let was = lapse.heading.unwrap_or(way);
            let turned = ease(0.0, turn_between(was, way), dt, TURN_SECONDS);
            lapse.heading = Some(was + turned);
            // The rig turns with the way, and on the rise to face it.
            let face = if lapse.lift < 1.0 {
                ease(0.0, turn_between(rig.yaw, was), dt, RISE_SECONDS * 0.4)
            } else {
                0.0
            };
            rig.yaw = (rig.yaw + turned + face).rem_euclid(360.0);
        }
    }

    // The highest of the ground here and a little ahead.
    let ahead = lapse.velocity();
    let below = drawn_height(gen, &far, point_cell(lapse.at));
    let high = [0.15, 0.35, 0.7]
        .map(|seconds| drawn_height(gen, &far, point_cell(lapse.at + ahead * seconds)))
        .into_iter()
        .fold(below, f32::max);
    let wanted = high + (HIGH + lapse.speed * HIGHER_BY_SPEED).min(HIGHEST);
    let height = match lapse.height {
        Some(height) => ease(height, wanted, dt, HEIGHT_SECONDS),
        None => wanted,
    };
    lapse.height = Some(height.max(below + LOWEST));

    lapse.under = match (lapse.under, far.is_over()) {
        (Under::Start, true) => Under::Over,
        (Under::Over, false) => Under::End,
        (under, _) => under,
    };
    let grounded = !lapse.on && (lapse.under == Under::End || lapse.is_short());
    let step = if grounded {
        -dt / FALL_SECONDS
    } else {
        dt / RISE_SECONDS
    };
    lapse.lift = (lapse.lift + step).clamp(0.0, 1.0);
    if grounded && lapse.lift <= 0.0 {
        *lapse = TimeLapse::default();
    }
}

/// Puts the view's focus where the way has come to while the party stands
/// nowhere.
pub(crate) fn lead_the_focus(lapse: Res<TimeLapse>, focus: Option<ResMut<ViewFocus>>) {
    let Some(mut focus) = focus.filter(|_| lapse.on) else {
        return;
    };
    let cell = point_cell(lapse.at);
    let next = ViewFocus {
        cell,
        offset: (lapse.at - cell_point(cell)).as_vec2(),
        walk: focus.walk.clone(),
    };
    focus.set_if_neq(next);
}

/// What stands on the ground close by, which a fast view leaves out.
type NearGround = Or<(With<TerrainChunk>, With<WoodsTile>)>;

/// Hides the near ground while the coarse ground lies over all of it.
pub(crate) fn hide_the_near_ground(
    far: Option<Res<FarTerrain>>,
    strategy: Option<Res<StrategyView>>,
    mut chunks: Query<&mut Visibility, NearGround>,
) {
    if strategy.is_some_and(|strategy| strategy.active) {
        return;
    }
    let seen = if far.is_some_and(|far| far.is_over()) {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    for mut visibility in &mut chunks {
        visibility.set_if_neq(seen);
    }
}
