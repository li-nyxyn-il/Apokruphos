//! A fight in real time on the ground ([`crate::game::skirmish`]): everyone
//! in it with what they hold, the arrows, and the camera that comes loose
//! when the player pauses.
//!
//! - **Fighters.** The party in blue and the foes in red, on the townsfolk's
//!   own shape ([`super::townsfolk`]); an animal on its own
//!   ([`super::mob_model`]). Each goes smoothly from one tick of the fight
//!   to the next, faces where it strikes, pales as a blow lands, slips aside
//!   from one that misses, and lies down or kneels once out of the fight.
//!   In first person the player sees what they hold, not themselves.
//! - **Weapons.** A plain shape for each kind, that swings, thrusts, draws
//!   and guards with the fight's own timing ([`pose_of`]).
//! - **The free camera.** Pausing brings the view out over the player
//!   ([`FreeCamera`]). WASD fly it, E and Q raise and lower it, the right
//!   button or mouse look turn it, and the wheel goes nearer and farther.
//!   A click on someone follows them. Going on brings it back.
//!
//! PLACEHOLDER shapes: Casimir's models replace them. Everything here only
//! reads the fight.

use std::collections::BTreeMap;
use std::f32::consts::{FRAC_PI_2, PI};

use bevy::camera::primitives::MeshAabb;
use bevy::math::DVec2;
use bevy::prelude::*;
use varif_core::combat::live::{Body, Doing, Spot, CELL};
use varif_core::combat::{ActorKey, Combatant, DamageKind, Side, Standing, Weapon, WeaponClass};
use varif_core::{mob, Material, MobId, Season, WorldCell};

use super::fight_tags::OverHead;
use super::ground::GroundOrigin;
use super::look::PointerMode;
use super::params::{CanvasLayout, GroundView, MouseAndKeys};
use super::party_model::{facing_rotation, BODY_HEIGHT, SURFACE_ID_PARTY};
use super::rig::{feet_height, feet_position, CameraRig, RigMode, RigPose};
use super::rig::{EYE_HEIGHT, PIXELS_PER_LINE};
use super::surface::SurfaceObjectId;
use super::tactical::{canvas_point, painted, painted_as, FighterShape, TapScreen, STRUCK_SECONDS};
use super::terrain::CELL_METRES;
use super::townsfolk::{person_mesh, spot, PERSON_ID_BASE, SEAT_DROP};
use crate::game::level::way_pressed;
use crate::game::skirmish::{is_live, Skirmish};
use crate::game::GameWorld;
use crate::input::PointerGesture;
use crate::render::camera::{CanvasSubPixel, WorldCamera, PERSPECTIVE_FOV_DEGREES};
use crate::render::fight::{Blow, FightScreen};
use crate::render::hud::on_panel;
use crate::render::palette::Palette;

/// Seconds the camera takes to come loose, and to come back: quicker, as the
/// fight goes on meanwhile. PLACEHOLDERS.
const LOOSE_SECONDS: f32 = 0.6;
const BACK_SECONDS: f32 = 0.25;

/// Where the loose camera starts: how far off, in metres, and how far down
/// it looks. PLACEHOLDERS.
const START_DISTANCE: f32 = 11.0;
const START_PITCH: f32 = 38.0;
/// How far aside the player's own camera stands in a fight, in metres.
/// PLACEHOLDER.
const SHOULDER: f32 = 1.1;
/// How near and far the wheel takes it.
const DISTANCES: (f32, f32) = (1.0, 60.0);
/// How fast it flies, in metres a second, and how much faster with Shift.
const FLY: f32 = 14.0;
const FLY_FAST: f32 = 3.0;
/// The height over someone's feet that it looks at, in metres.
const LOOKS_AT: f32 = 1.1;

/// How near a click must come to someone to mean them, in logical pixels.
const CLICK_REACH: f32 = 40.0;

/// How long someone takes to slip aside from a blow that misses, and how far
/// they go, in metres. PLACEHOLDERS.
const SLIP_SECONDS: f32 = 0.3;
const SLIP: f32 = 0.45;

/// How fast someone turns, as the share of the way left after a second.
const TURNING: f32 = 1e-6;

/// The camera while the fight is paused.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct FreeCamera {
    /// What it looks at, in metres from the world's corner: x east and z
    /// south, and the height.
    at: DVec2,
    height: f32,
    yaw: f32,
    pitch: f32,
    distance: f32,
    /// Whom it stays on.
    pub follows: Option<ActorKey>,
    /// How far it has come loose, 0 to 1.
    pub share: f32,
    /// How far the player's own third-person camera has moved to look over
    /// their shoulder, 0 to 1: straight behind, they hide whom they fight.
    shoulder: f32,
}

impl FreeCamera {
    fn rig(&self) -> CameraRig {
        CameraRig {
            yaw: self.yaw,
            pitch: self.pitch,
            ..default()
        }
    }

    /// Where it stands, from the floating origin; `ground_at` as in
    /// [`super::rig::pose`].
    pub fn pose(&self, origin: GroundOrigin, ground_at: impl Fn(Vec3) -> Option<f32>) -> RigPose {
        let corner = origin.0.origin();
        let corner = DVec2::new(corner.x.into(), corner.y.into()) * f64::from(CELL_METRES);
        let at = (self.at - corner).as_vec2();
        let rotation = self.rig().rotation();
        let mut translation =
            Vec3::new(at.x, self.height, at.y) + rotation * Vec3::Z * self.distance;
        if let Some(ground) = ground_at(translation) {
            translation.y = translation.y.max(ground + super::rig::GROUND_CLEARANCE);
        }
        RigPose {
            translation,
            rotation,
            focus: self.distance.max(1.0),
        }
    }

    /// How far to its right the player's own camera stands, in metres.
    pub fn aside(&self, mode: RigMode) -> f32 {
        let third = mode == RigMode::ThirdPerson;
        SHOULDER * self.shoulder * f32::from(u8::from(third))
    }

    /// The field of view, for a camera that came loose from one of `fov`.
    pub fn fov(&self, fov: f32) -> f32 {
        fov + (PERSPECTIVE_FOV_DEGREES - fov) * self.share
    }
}

/// `at`, in cells from the world's corner, by the cell it is over.
fn over(at: DVec2) -> super::ground::ViewFocus {
    let cell = at.floor();
    spot(
        WorldCell::new(cell.x as i32, cell.y as i32),
        (at - cell).as_vec2() - 0.5,
    )
}

/// Takes the camera loose while the fight is paused, flies it, and brings it
/// back.
#[allow(clippy::too_many_arguments)]
pub(crate) fn steer_free_camera(
    time: Res<Time>,
    input: MouseAndKeys,
    pointer: Option<Res<PointerMode>>,
    (game, skirmish): (Option<Res<GameWorld>>, Option<Res<Skirmish>>),
    rig: Res<CameraRig>,
    ground: GroundView,
    mut free: ResMut<FreeCamera>,
) {
    let fight = game.as_ref().filter(|game| is_live(&game.0));
    let live = fight.and_then(|game| game.0.fight.as_ref()?.live.as_ref());
    let paused = skirmish.as_ref().is_some_and(|skirmish| skirmish.paused);
    let mut next = *free;
    let eased = time.delta_secs() / LOOSE_SECONDS;
    let eased = if live.is_some() { eased } else { -eased };
    next.shoulder = (next.shoulder + eased).clamp(0.0, 1.0);
    let (Some(live), Some(skirmish), true) = (live, skirmish.as_ref(), paused) else {
        next.share = (next.share - time.delta_secs() / BACK_SECONDS).max(0.0);
        free.set_if_neq(next);
        return;
    };
    // Where someone is, in metres, and how high their middle.
    let place = |key: ActorKey| {
        let at = skirmish.place(key, live.bodies.get(&key)?.at);
        let height = feet_height(ground.stream.as_deref()?, &over(at))?;
        Some((at * f64::from(CELL_METRES), height + LOOKS_AT))
    };
    if next.share == 0.0 {
        let player = live.player;
        next = FreeCamera {
            yaw: rig.yaw,
            pitch: START_PITCH,
            distance: START_DISTANCE,
            follows: player,
            ..next
        };
        if let Some((at, height)) = player.and_then(place) {
            (next.at, next.height) = (at, height);
        }
    }
    let seconds = time.delta_secs();
    next.share = (next.share + seconds / LOOSE_SECONDS).min(1.0);
    if let Some(keys) = input.keys.as_deref() {
        let fast = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        let fly = FLY * seconds * if fast { FLY_FAST } else { 1.0 };
        let up = i8::from(keys.pressed(KeyCode::KeyE)) - i8::from(keys.pressed(KeyCode::KeyQ));
        let way = way_pressed(keys, next.yaw);
        if way.is_some() || up != 0 {
            next.follows = None;
            next.at += (way.unwrap_or_default() * fly).as_dvec2();
            next.height += f32::from(up) * fly;
        }
    }
    let held = |button| input.buttons.as_ref().is_some_and(|b| b.pressed(button));
    let looking = pointer.is_some_and(|pointer| *pointer == PointerMode::Look);
    if let (true, Some(motion)) = (looking || held(MouseButton::Right), &input.motion) {
        // First person's reach: it may look up from under the fight.
        let mut turned = CameraRig {
            mode: RigMode::FirstPerson,
            ..next.rig()
        };
        turned.turn(motion.delta);
        (next.yaw, next.pitch) = (turned.yaw, turned.pitch);
    }
    if let Some(scroll) = &input.scroll {
        let lines = match scroll.unit {
            bevy::input::mouse::MouseScrollUnit::Line => scroll.delta.y,
            bevy::input::mouse::MouseScrollUnit::Pixel => scroll.delta.y / PIXELS_PER_LINE,
        };
        next.distance = (next.distance * 0.88f32.powf(lines)).clamp(DISTANCES.0, DISTANCES.1);
    }
    if let Some((at, height)) = next.follows.and_then(place) {
        let near = 1.0 - 0.001f32.powf(seconds);
        next.at = next.at.lerp(at, f64::from(near));
        next.height += (height - next.height) * near;
    }
    free.set_if_neq(next);
}

/// A click on someone while the fight is paused takes the camera to them.
pub(crate) fn follow_the_clicked(
    mut gestures: MessageReader<PointerGesture>,
    skirmish: Option<Res<Skirmish>>,
    screen: TapScreen,
    canvas: (CanvasLayout, Res<CanvasSubPixel>),
    cameras: Query<&Transform, With<WorldCamera>>,
    shapes: Query<(&FighterShape, &Transform), Without<WorldCamera>>,
    mut free: ResMut<FreeCamera>,
) {
    let (Ok(window), Ok(camera)) = (screen.windows.single(), cameras.single()) else {
        return;
    };
    let paused = skirmish.is_some_and(|skirmish| skirmish.paused);
    let scale = window.scale_factor();
    for gesture in gestures.read() {
        let PointerGesture::Tap { at } = gesture else {
            continue;
        };
        if !paused || free.share < 1.0 || on_panel(&screen.panels, *at * scale) {
            continue;
        }
        let (layout, slide) = &canvas;
        let shown = |shape: &Transform| {
            let middle = shape.translation + Vec3::Y * LOOKS_AT;
            (camera.forward().dot(middle - camera.translation) > 0.0).then(|| {
                let fov = PERSPECTIVE_FOV_DEGREES;
                let on_canvas = canvas_point(middle, layout.size.0, slide.0, fov, camera);
                (on_canvas * layout.fit.scale as f32 + layout.fit.offset.as_vec2()) / scale
            })
        };
        let nearest = shapes
            .iter()
            .filter_map(|(shape, there)| Some((shown(there)?.distance(*at), shape.0)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, key)) = nearest.filter(|(far, _)| *far <= CLICK_REACH) {
            free.follows = Some(key);
        }
    }
}

/// What someone holds, as far as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Held {
    Dagger,
    Sword,
    Axe,
    Club,
    Spear,
    Pike,
    Bow,
}

impl Held {
    /// What `fighter` holds, which reaches as far as `body` says.
    fn of(fighter: &Combatant, body: &Body) -> Option<Held> {
        if fighter.mob.is_some() || fighter.weapon == Weapon::FISTS {
            return None;
        }
        let reach = body.handling.reach;
        Some(match (fighter.weapon.class, fighter.weapon.kind) {
            (WeaponClass::Bow, _) => Held::Bow,
            (WeaponClass::Spear, _) if reach > 170 => Held::Pike,
            (WeaponClass::Spear, _) => Held::Spear,
            (WeaponClass::Blade, _) if reach < 90 => Held::Dagger,
            (WeaponClass::Blade, _) => Held::Sword,
            (WeaponClass::Brawl, DamageKind::Cut) => Held::Axe,
            (WeaponClass::Brawl, _) => Held::Club,
        })
    }

    /// Its shape, pointing up from the hand at the origin.
    fn mesh(self, palette: &Palette) -> Mesh {
        let part = |size: Vec3, middle: Vec3, swatch: &str, material: Material| {
            let block = Cuboid::from_size(size).mesh().build();
            painted_as(
                block.translated_by(middle),
                palette,
                palette.swatch(swatch),
                material,
            )
        };
        let steel = |size, middle| part(size, middle, "Pearl White", Material::Steel);
        let wood = |size, middle| part(size, middle, "Bronze Dark", Material::Wood);
        let pole = |long: f32, below: f32| {
            let middle = Vec3::Y * (long / 2.0 - below);
            wood(Vec3::new(0.05, long, 0.05), middle)
        };
        let (mut mesh, more) = match self {
            Held::Dagger | Held::Sword => {
                let long = if self == Held::Dagger { 0.35 } else { 0.9 };
                let blade = Vec3::new(0.035, long, 0.08);
                let guard = Vec3::new(0.05, 0.04, 0.22);
                (
                    wood(Vec3::new(0.05, 0.18, 0.05), Vec3::ZERO),
                    vec![
                        steel(guard, Vec3::Y * 0.1),
                        steel(blade, Vec3::Y * (0.1 + long / 2.0)),
                    ],
                )
            }
            Held::Axe => (
                pole(0.85, 0.1),
                vec![steel(
                    Vec3::new(0.05, 0.22, 0.26),
                    Vec3::new(0.0, 0.62, -0.12),
                )],
            ),
            Held::Club => (
                pole(0.75, 0.1),
                vec![wood(Vec3::new(0.12, 0.35, 0.12), Vec3::Y * 0.5)],
            ),
            Held::Spear | Held::Pike => {
                let long = if self == Held::Spear { 2.1 } else { 3.6 };
                let below = long * 0.35;
                let tip = Vec3::Y * (long - below + 0.1);
                (
                    pole(long, below),
                    vec![steel(Vec3::new(0.04, 0.26, 0.09), tip)],
                )
            }
            Held::Bow => {
                // Three straight limbs and the string.
                let limb = |up: f32, lean: f32| {
                    let limb = Cuboid::new(0.045, 0.55, 0.05).mesh().build();
                    let limb = limb.rotated_by(Quat::from_rotation_x(lean));
                    let brown = palette.swatch("Bronze Dark");
                    painted_as(
                        limb.translated_by(Vec3::new(0.0, up, 0.08)),
                        palette,
                        brown,
                        Material::Wood,
                    )
                };
                let string = Vec3::new(0.012, 1.4, 0.012);
                (
                    wood(Vec3::new(0.05, 0.4, 0.06), Vec3::ZERO),
                    vec![
                        limb(0.43, 0.3),
                        limb(-0.43, -0.3),
                        part(string, Vec3::Z * 0.17, "Pearl White", Material::Cloth),
                    ],
                )
            }
        };
        for part in more {
            mesh.merge(&part).expect("both have the same attributes");
        }
        mesh
    }
}

/// How far through `doing` is, `share` of the way into its next tick: how far
/// wound up, how far struck out, and how far back after, each 0 to 1.
fn through(doing: Doing, share: f32) -> (f32, f32, f32) {
    let done = |left: u32, of: u32| ((of - left) as f32 + share) / of.max(1) as f32;
    match doing {
        Doing::Winding { left, of } => (done(left, of).min(1.0), 0.0, 0.0),
        Doing::Recovering { left, of } => {
            // The blow itself is the first third.
            let done = done(left, of);
            let back = ((done - 0.33) / 0.67).clamp(0.0, 1.0);
            (1.0, (done / 0.33).min(1.0), back)
        }
        Doing::Ready | Doing::Guarding => (0.0, 0.0, 0.0),
    }
}

/// Where the hand holds `held` and how it points, from the feet of someone
/// facing north, or from the eye of the player in first person.
pub fn pose_of(held: Held, doing: Doing, share: f32, first_person: bool) -> Transform {
    let (wound, out, back) = through(doing, share);
    let hand = if first_person {
        Vec3::new(0.32, EYE_HEIGHT - 0.32, -0.6)
    } else {
        Vec3::new(0.42, 1.05, -0.25)
    };
    // Leaning forward from upright by so much.
    let lean = |angle: f32| Quat::from_rotation_x(-angle);
    let turn = Quat::from_rotation_y;
    let rest = match held {
        Held::Spear | Held::Pike => (hand, lean(1.35)),
        Held::Bow => (Vec3::new(-0.3, hand.y + 0.1, -0.45), lean(0.1)),
        _ => (hand, lean(0.7)),
    };
    let guard = (Vec3::new(0.25, hand.y + 0.15, -0.5), {
        Quat::from_rotation_z(1.1) * lean(0.2)
    });
    let (drawn, struck) = match held {
        Held::Spear | Held::Pike | Held::Dagger => (
            (hand + Vec3::Z * 0.45, lean(1.5)),
            (hand + Vec3::new(-0.2, 0.15, -0.85), lean(1.57)),
        ),
        Held::Bow => (
            (Vec3::new(-0.05, 1.4, -0.6), lean(0.0)),
            (Vec3::new(-0.05, 1.4, -0.55), lean(0.15)),
        ),
        _ => (
            (hand + Vec3::new(0.15, 0.4, 0.15), turn(0.9) * lean(-0.5)),
            (hand + Vec3::new(-0.55, -0.1, -0.25), turn(1.0) * lean(1.6)),
        ),
    };
    let between = |a: (Vec3, Quat), b: (Vec3, Quat), t: f32| (a.0.lerp(b.0, t), a.1.slerp(b.1, t));
    let (at, rotation) = match doing {
        Doing::Guarding => guard,
        Doing::Ready => rest,
        Doing::Winding { .. } => between(rest, drawn, wound * (2.0 - wound)),
        Doing::Recovering { .. } if back > 0.0 => between(struck, rest, back),
        Doing::Recovering { .. } => between(drawn, struck, out),
    };
    Transform::from_translation(at).with_rotation(rotation)
}

/// What a fighter holds, drawn as their child.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldShape(pub ActorKey, pub Held);

/// An arrow on its way.
#[derive(Component)]
pub struct ArrowShape;

/// How a fighter was last drawn.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Drawn {
    /// Clockwise from north, in radians.
    heading: f32,
    height: f32,
}

/// A body's meshes, as it is and as a blow lands on it, and how tall it is in
/// metres.
#[derive(Clone)]
struct Shape {
    body: Handle<Mesh>,
    pale: Handle<Mesh>,
    tall: f32,
}

/// The shapes made so far, by whose they are.
#[derive(Default)]
pub(crate) struct Shapes {
    bodies: BTreeMap<String, Shape>,
    held: BTreeMap<Held, Handle<Mesh>>,
    arrow: Option<Handle<Mesh>>,
}

impl Shapes {
    fn body(
        &mut self,
        side: Side,
        species: Option<&MobId>,
        season: Season,
        palette: &Palette,
        meshes: &mut Assets<Mesh>,
    ) -> Shape {
        let swatch = if side == Side::PARTY {
            "Zenith Blue"
        } else {
            "Signal Red"
        };
        let key = species.map_or(swatch, |id| id.as_str());
        if let Some(made) = self.bodies.get(key) {
            return made.clone();
        }
        let body = match species.and_then(mob) {
            Some(def) => super::mob_model::model_mesh(def, palette, season),
            None => person_mesh(palette, swatch),
        };
        let pale = painted(body.clone(), palette, palette.swatch("Ivory"));
        let tall = body
            .get_aabb()
            .map_or(BODY_HEIGHT, |all| all.center.y + all.half_extents.y);
        let made = Shape {
            body: meshes.add(body),
            pale: meshes.add(pale),
            tall,
        };
        self.bodies.insert(key.to_string(), made.clone());
        made
    }
}

/// The fighters and arrows [`draw_the_fight`] has spawned.
type FighterParts<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static FighterShape,
        &'static mut Drawn,
        &'static mut Transform,
        &'static mut Mesh3d,
        &'static mut Visibility,
    ),
    Without<HeldShape>,
>;

/// Draws everyone in the fight, what they hold and the arrows, each frame
/// between the last tick and the next.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn draw_the_fight(
    mut commands: Commands,
    time: Res<Time>,
    view: GroundView,
    (game, skirmish, screen, rig, free): (
        Option<Res<GameWorld>>,
        Option<Res<Skirmish>>,
        Option<Res<FightScreen>>,
        Res<CameraRig>,
        Res<FreeCamera>,
    ),
    mut meshes: ResMut<Assets<Mesh>>,
    mut shapes: Local<Shapes>,
    mut fighters: FighterParts,
    mut held: Query<(&HeldShape, &mut Transform, &mut Visibility), Without<ArrowShape>>,
    arrows: Query<Entity, With<ArrowShape>>,
) {
    for arrow in &arrows {
        commands.entity(arrow).despawn();
    }
    let active = game.as_ref().and_then(|game| game.0.fight.as_ref());
    let live = active.and_then(|active| Some((active, active.live.as_ref()?)));
    let (Some((active, live)), Some(skirmish)) = (live, skirmish) else {
        for (entity, ..) in &fighters {
            commands.entity(entity).despawn();
        }
        return;
    };
    let (Some(ground), Some(material), Some(origin), Some(stream), Some(focus)) = (
        view.ground.as_deref(),
        view.material.as_deref(),
        view.origin.as_deref(),
        view.stream.as_deref(),
        view.focus.as_deref(),
    ) else {
        return;
    };
    let today = game.as_ref().map_or(0, |game| game.0.date.day_of_year);
    let season = Season::of_day(today);
    let first_person = rig.mode == RigMode::FirstPerson && free.share < 0.5;
    let share = skirmish.share();
    let left = TURNING.powf(time.delta_secs());
    let marks = screen.as_deref().map_or(&[][..], |screen| &screen.marks);
    let mut drawn = Vec::new();
    for (entity, FighterShape(key), mut last, mut transform, mut mesh, mut shown) in &mut fighters {
        let fighter = active.fight.fighter(*key);
        let (Some(fighter), Some(body)) = (fighter, live.bodies.get(key)) else {
            commands.entity(entity).despawn();
            continue;
        };
        drawn.push(*key);
        let player = live.player == Some(*key) && fighter.is_up();
        let place = if player {
            focus.clone()
        } else {
            over(skirmish.place(*key, body.at))
        };
        last.height = feet_height(stream, &place).unwrap_or(last.height);
        let facing = (body.facing.x as f32).atan2(-body.facing.y as f32);
        last.heading = if player {
            rig.yaw.to_radians()
        } else {
            let turn = (facing - last.heading + PI).rem_euclid(2.0 * PI) - PI;
            facing - turn * left
        };
        let mut feet = feet_position(&place, last.height, *origin);
        let mut rotation = facing_rotation(last.heading);
        let mine = marks.iter().filter(|mark| mark.target == *key);
        let slip = mine
            .clone()
            .filter(|mark| mark.blow == Blow::Miss && mark.age < SLIP_SECONDS)
            .map(|mark| (mark.age / SLIP_SECONDS * PI).sin())
            .fold(0.0, f32::max);
        // Each to their own hand.
        let hand = if key.0.is_multiple_of(2) { 1.0 } else { -1.0 };
        feet += rotation * Vec3::X * slip * SLIP * hand;
        match fighter.standing {
            Standing::Up => {}
            Standing::Yielded => feet.y -= SEAT_DROP,
            Standing::Downed | Standing::Fled => {
                rotation *= Quat::from_rotation_z(FRAC_PI_2 * hand);
                feet.y += 0.35;
            }
        }
        let wanted = Transform::from_translation(feet).with_rotation(rotation);
        transform.set_if_neq(wanted);
        let struck = mine
            .clone()
            .any(|mark| mark.blow.harms() && mark.age < STRUCK_SECONDS);
        let species = active.mob_of(*key);
        let shape = shapes.body(
            fighter.side,
            species,
            season,
            &ground.palette,
            &mut meshes,
        );
        let body = if struck { shape.pale } else { shape.body };
        if mesh.0 != body {
            mesh.0 = body;
        }
        let gone = fighter.standing == Standing::Fled;
        let seen = if gone || player && first_person {
            Visibility::Hidden
        } else {
            Visibility::Visible
        };
        shown.set_if_neq(seen);
    }
    for (HeldShape(key, held), mut transform, mut shown) in &mut held {
        let (Some(fighter), Some(body)) = (active.fight.fighter(*key), live.bodies.get(key)) else {
            continue;
        };
        let eyes = first_person && live.player == Some(*key);
        let doing = if fighter.is_up() {
            body.doing
        } else {
            Doing::Ready
        };
        transform.set_if_neq(pose_of(*held, doing, share, eyes));
        // The player sees it in first person, though not themselves.
        shown.set_if_neq(if fighter.standing == Standing::Fled {
            Visibility::Hidden
        } else {
            Visibility::Visible
        });
    }
    for (n, (&key, body)) in live.bodies.iter().enumerate() {
        let (Some(fighter), false) = (active.fight.fighter(key), drawn.contains(&key)) else {
            continue;
        };
        let shape = shapes.body(
            fighter.side,
            active.mob_of(key),
            season,
            &ground.palette,
            &mut meshes,
        );
        // Each outlined apart, and none as the party or a light is.
        let id = if live.player == Some(key) {
            SURFACE_ID_PARTY
        } else {
            PERSON_ID_BASE + n as u16
        };
        let holds = Held::of(fighter, body).map(|kind| {
            let mesh = shapes
                .held
                .entry(kind)
                .or_insert_with(|| meshes.add(kind.mesh(&ground.palette)));
            (kind, mesh.clone())
        });
        commands
            .spawn((
                Mesh3d(shape.body),
                MeshMaterial3d(material.0.clone()),
                Transform::default(),
                Visibility::Hidden,
                SurfaceObjectId(id),
                FighterShape(key),
                OverHead(shape.tall + 0.25),
                Drawn {
                    heading: (body.facing.x as f32).atan2(-body.facing.y as f32),
                    height: 0.0,
                },
                Name::new("Fighter"),
            ))
            .with_children(|parent| {
                if let Some((kind, mesh)) = holds {
                    parent.spawn((
                        Mesh3d(mesh),
                        MeshMaterial3d(material.0.clone()),
                        pose_of(kind, Doing::Ready, 0.0, false),
                        SurfaceObjectId(id),
                        Visibility::Inherited,
                        HeldShape(key, kind),
                    ));
                }
            });
    }
    for arrow in &live.arrows {
        let mesh = shapes.arrow.get_or_insert_with(|| {
            let shaft = Cuboid::new(0.03, 0.03, 0.8).mesh().build();
            let palette = &ground.palette;
            let pale = palette.swatch("Pearl White");
            meshes.add(painted_as(shaft, palette, pale, Material::Wood))
        });
        let ahead = arrow.at.along(
            arrow.way,
            arrow.speed() * (share * CELL as f32) as i64 / CELL,
        );
        let place = over(cells_of(ahead));
        let height = feet_height(stream, &place).unwrap_or(0.0);
        let heading = (arrow.way.x as f32).atan2(-arrow.way.y as f32);
        commands.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.0.clone()),
            Transform::from_translation(feet_position(&place, height + 1.35, *origin))
                .with_rotation(facing_rotation(heading)),
            SurfaceObjectId(PERSON_ID_BASE),
            ArrowShape,
        ));
    }
}

fn cells_of(spot: Spot) -> DVec2 {
    DVec2::new(spot.x as f64, spot.y as f64) / CELL as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A blow goes back, out and home again without a jump, whatever is held,
    /// and a sword strikes from one side to the other.
    #[test]
    fn a_weapon_moves_with_the_blow() {
        let (wind, recover) = (6, 10);
        let stages = (0..wind)
            .map(|gone| Doing::Winding {
                left: wind - gone,
                of: wind,
            })
            .chain((0..recover).map(|gone| Doing::Recovering {
                left: recover - gone,
                of: recover,
            }));
        for held in [Held::Dagger, Held::Sword, Held::Axe, Held::Spear, Held::Bow] {
            let mut last = pose_of(held, Doing::Ready, 0.0, false);
            let mut sides = Vec::new();
            for doing in stages.clone() {
                for share in [0.0, 0.25, 0.5, 0.75] {
                    let now = pose_of(held, doing, share, false);
                    let tip = |pose: &Transform| pose.transform_point(Vec3::Y);
                    let moved = tip(&now).distance(tip(&last));
                    assert!(moved < 0.7, "{held:?} jumps {moved} at {doing:?}");
                    sides.push(tip(&now).x);
                    last = now;
                }
            }
            if held == Held::Sword {
                assert!(sides.iter().any(|x| *x > 0.6) && sides.iter().any(|x| *x < -0.6));
            }
            let rest = pose_of(held, Doing::Ready, 0.0, false);
            assert!(rest.translation.distance(last.translation) < 0.1);
        }
    }
}
