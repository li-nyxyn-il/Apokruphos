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
//!   and guards with the fight's own timing ([`super::arms`]).
//! - **Taking hold.** The player's arms reach out for someone and keep hold of
//!   them ([`super::arms`]); whoever is held rocks to and fro, and lies down once
//!   thrown.
//! - **Aiming.** A mark in the middle of the view turns red when a blow would
//!   land ([`draw_the_mark`]), the view comes nearer while a bow is drawn, and
//!   stays on the foe it is held on ([`keep_on_the_locked`]). A blow that
//!   harms the player shakes it and reddens its edges.
//! - **The free camera.** Pausing brings the view out over the player
//!   ([`FreeCamera`]). WASD fly it, E and Q raise and lower it, the right
//!   button or mouse look turn it, and the wheel goes nearer and farther.
//!   A click on someone follows them ([`super::orders`]). Going on brings it
//!   back.
//!
//! PLACEHOLDER shapes: Casimir's models replace them. Everything here only
//! reads the fight.

use std::collections::BTreeMap;
use std::f32::consts::{FRAC_PI_2, PI};

use bevy::camera::primitives::MeshAabb;
use bevy::math::DVec2;
use bevy::prelude::*;
use varif_core::combat::live::{Body, Doing, Live as LiveFight, CELL};
use varif_core::combat::ActiveFight;
use varif_core::combat::{ActorKey, Combatant, Side, Standing};
use varif_core::{mob, Material, MobId, Season, World as VarifWorld, WorldCell, HORSE};

use super::arms::{arms_of, pose_of, through, Held, ARROW_HEIGHT, DRAW, HAND};
use super::fight_tags::OverHead;
use super::ground::GroundOrigin;
use super::look::PointerMode;
use super::mounts::{mount_kind, saddle_of, Mounts};
use super::params::{GroundView, MouseAndKeys};
use super::party_model::{facing_rotation, BODY_HEIGHT, SURFACE_ID_PARTY};
use super::rig::{feet_height, feet_position, CameraRig, RigMode, RigPose};
use super::rig::{EYE_HEIGHT, PIXELS_PER_LINE, SHOULDER_OFFSET};
use super::surface::SurfaceObjectId;
use super::tactical::{painted, painted_as, FighterShape, STRUCK_SECONDS};
use super::terrain::CELL_METRES;
use super::townsfolk::{
    person_mesh, spot, CREATURE_IDS, PERSON_IDS, PERSON_ID_BASE, SEAT_DROP, SURFACE_ID_MARK,
};
use crate::game::level::way_pressed;
use crate::game::skirmish::{cells_of, is_live, sighted, Skirmish};
use crate::game::GameWorld;
use crate::render::camera::PERSPECTIVE_FOV_DEGREES;
use crate::render::fight::{Blow, FightScreen, Mark, TAKEN as RED};
use crate::render::hud::INK;
use crate::render::palette::Palette;

/// Seconds the camera takes to come loose, and to come back: quicker, as the
/// fight goes on meanwhile. PLACEHOLDERS.
const LOOSE_SECONDS: f32 = 0.6;
const BACK_SECONDS: f32 = 0.25;

/// Where the loose camera starts: how far off, in metres, and how far down
/// it looks. PLACEHOLDERS.
const START_DISTANCE: f32 = 11.0;
const START_PITCH: f32 = 38.0;
/// How much farther aside the player's own camera stands in a fight than on
/// the road ([`SHOULDER_OFFSET`]), in metres. PLACEHOLDER.
const SHOULDER: f32 = 0.6;
/// How much farther aside again with someone in hand, whom the player hides,
/// and how long it takes to get there. PLACEHOLDERS.
const GRIPPING: f32 = 0.9;
const GRIP_SECONDS: f32 = 0.4;
/// How long the view takes to get up on a horse, and down again. PLACEHOLDER.
const SADDLE_SECONDS: f32 = 0.4;
/// How much narrower the view is with a bow full drawn, and how long it takes
/// to come in and go out. PLACEHOLDERS.
const DRAWN_IN: f32 = 0.25;
const DRAWN_SECONDS: f32 = 0.35;
/// How long a blow that harms the player shakes the view, and how far it
/// rolls, in degrees; and how far back it knocks anyone, in radians.
/// PLACEHOLDERS.
const KNOCK_SECONDS: f32 = 0.3;
const KNOCK_ROLL: f32 = 2.0;
const KNOCK_BACK: f32 = 0.2;
/// What is left after a second of the way the view still has to turn to the
/// foe it is held on.
const LOCKING: f32 = 1e-11;
/// The mark in the middle of the view, across, in logical pixels.
const MARK: f32 = 9.0;
/// How wide the reddened edge is, in logical pixels, and how strong at most.
const EDGE: f32 = 26.0;
const EDGE_STRENGTH: f32 = 0.55;
/// How near and far the wheel takes it.
const DISTANCES: (f32, f32) = (1.0, 60.0);
/// How fast it flies, in metres a second, and how much faster with Shift.
const FLY: f32 = 14.0;
const FLY_FAST: f32 = 3.0;
/// The height over someone's feet that it looks at, in metres.
pub(crate) const LOOKS_AT: f32 = 1.1;

/// How long someone takes to slip aside from a blow that misses, and how far
/// they go, in metres. PLACEHOLDERS.
const SLIP_SECONDS: f32 = 0.3;
const SLIP: f32 = 0.45;

/// How far someone held rocks to and fro, in radians. PLACEHOLDER.
const STRUGGLE: f32 = 0.09;
/// An arm: how thick and how long, how far apart the two are and how high,
/// from the player's feet, in metres.
const ARM: Vec2 = Vec2::new(0.13, 0.62);
const ARMS_AT: Vec2 = Vec2::new(0.3, 1.25);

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
    /// How far it has moved on, to see whom they hold, 0 to 1.
    gripping: f32,
    /// How far the player is up on a horse, 0 to 1.
    pub saddle: f32,
    /// How far the view has come in with a bow drawn, 0 to 1.
    drawn: f32,
    /// How far the last blow still knocks the player, 0 to 1.
    pub knock: f32,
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

    /// How far a fight moves the player's own camera to its right, in metres.
    pub fn moves_aside(&self, mode: RigMode) -> f32 {
        match mode {
            RigMode::ThirdPerson => SHOULDER * self.shoulder + GRIPPING * self.gripping,
            RigMode::FirstPerson => 0.0,
        }
    }

    /// How far to the right of the player it then stands, in metres.
    pub fn aside(&self, mode: RigMode) -> f32 {
        match mode {
            RigMode::ThirdPerson => SHOULDER_OFFSET + self.moves_aside(mode),
            RigMode::FirstPerson => 0.0,
        }
    }

    /// The field of view, for a camera that came loose from one of `fov`.
    pub fn fov(&self, fov: f32) -> f32 {
        fov + (PERSPECTIVE_FOV_DEGREES - fov) * self.share
    }

    /// What drawing a bow and being struck do to the player's own view, whose
    /// field of view is `fov`.
    pub fn unsettle(&self, pose: &mut RigPose, fov: &mut f32) {
        *fov *= 1.0 - DRAWN_IN * self.drawn;
        let roll = KNOCK_ROLL.to_radians() * self.knock * (self.knock * 2.0 * PI).sin();
        pose.rotation *= Quat::from_rotation_z(roll);
    }
}

/// How far the last blow that harmed `key` still knocks them, 1 to 0.
fn knock(marks: &[Mark], key: ActorKey) -> f32 {
    let struck = marks
        .iter()
        .filter(|mark| mark.target == key && mark.blow.harms());
    struck
        .map(|mark| 1.0 - mark.age / KNOCK_SECONDS)
        .fold(0.0, f32::max)
}

/// Turns the player's own view to the foe it is held on, in place of the
/// mouse: from side to side always, and up and down in first person.
pub(crate) fn keep_on_the_locked(
    time: Res<Time>,
    (game, skirmish, free): (
        Option<Res<GameWorld>>,
        Option<Res<Skirmish>>,
        Res<FreeCamera>,
    ),
    ground: GroundView,
    mut was: Local<Option<(f32, f32)>>,
    mut rig: ResMut<CameraRig>,
) {
    let sight = || {
        let skirmish = skirmish.as_deref().filter(|skirmish| !skirmish.paused)?;
        let live = game.as_ref()?.0.fight.as_ref()?.live.as_ref()?;
        let at = skirmish.place(skirmish.lock?, live.bodies.get(&skirmish.lock?)?.at);
        let focus = ground.focus.as_deref()?;
        let corner = DVec2::new(focus.cell.x.into(), focus.cell.y.into());
        let me = corner + (focus.offset + 0.5).as_dvec2();
        let aside = f64::from(free.aside(rig.mode) / CELL_METRES);
        // Level with them where the ground is not drawn.
        let rise = ground
            .stream
            .as_deref()
            .and_then(|stream| Some(feet_height(stream, &over(at))? - feet_height(stream, focus)?));
        let down = EYE_HEIGHT - LOOKS_AT - rise.unwrap_or(0.0);
        let far = me.distance(at) as f32 * CELL_METRES;
        let pitch = down.atan2(far.max(1.0)).to_degrees();
        Some((sighted(me, at, aside), pitch))
    };
    let Some((yaw, pitch)) = sight() else {
        *was = None;
        return;
    };
    let (from_yaw, from_pitch) = was.unwrap_or((rig.yaw, rig.pitch));
    let left = LOCKING.powf(time.delta_secs());
    let turn = (yaw - from_yaw + 180.0).rem_euclid(360.0) - 180.0;
    let mut next = *rig;
    next.yaw = (yaw - turn * left).rem_euclid(360.0);
    if next.mode == RigMode::FirstPerson {
        next.pitch = pitch + (from_pitch - pitch) * left;
    }
    *was = Some((next.yaw, next.pitch));
    rig.set_if_neq(next);
}

/// The mark in the middle of the player's view.
#[derive(Component)]
pub struct AimMark;

/// The edges of the view, reddened by a blow.
#[derive(Component)]
pub struct StruckEdge;

pub(crate) fn spawn_the_mark(mut commands: Commands) {
    let over_all = |size: Val, from: Val| Node {
        position_type: PositionType::Absolute,
        left: from,
        top: from,
        width: size,
        height: size,
        display: Display::None,
        ..default()
    };
    commands.spawn((
        Node {
            margin: UiRect {
                left: Val::Px(-MARK / 2.0),
                top: Val::Px(-MARK / 2.0),
                ..default()
            },
            border: UiRect::all(Val::Px(1.0)),
            ..over_all(Val::Px(MARK), Val::Percent(50.0))
        },
        BorderColor::all(Color::BLACK),
        BackgroundColor(INK),
        GlobalZIndex(4),
        AimMark,
        Name::new("Aim mark"),
    ));
    commands.spawn((
        Node {
            border: UiRect::all(Val::Px(EDGE)),
            ..over_all(Val::Percent(100.0), Val::Px(0.0))
        },
        BorderColor::all(Color::NONE),
        GlobalZIndex(3),
        StruckEdge,
        Name::new("Struck edge"),
    ));
}

/// The reddened edges, apart from the mark.
type Edges<'w, 's> = Query<
    'w,
    's,
    (&'static mut Node, &'static mut BorderColor),
    (With<StruckEdge>, Without<AimMark>),
>;

/// Shows the mark while the player fights, red when a blow would land, and
/// the reddened edges as one lands on them.
pub(crate) fn draw_the_mark(
    game: Option<Res<GameWorld>>,
    skirmish: Option<Res<Skirmish>>,
    free: Res<FreeCamera>,
    mut marks: Query<(&mut Node, &mut BackgroundColor), With<AimMark>>,
    mut edges: Edges,
) {
    let fights = game.is_some_and(|game| is_live(&game.0));
    let skirmish = skirmish.filter(|skirmish| fights && !skirmish.paused);
    let shown = |yes: bool| if yes { Display::Flex } else { Display::None };
    for (mut node, mut colour) in &mut marks {
        let display = shown(skirmish.is_some() && free.share == 0.0);
        if node.display != display {
            node.display = display;
        }
        let lands = skirmish.as_ref().is_some_and(|s| !s.in_the_way.is_empty());
        colour.set_if_neq(BackgroundColor(if lands { RED } else { INK }));
    }
    for (mut node, mut colour) in &mut edges {
        let display = shown(fights && free.knock > 0.0);
        if node.display != display {
            node.display = display;
        }
        let red = RED.with_alpha(EDGE_STRENGTH * free.knock);
        colour.set_if_neq(BorderColor::all(red));
    }
}

/// `at`, in cells from the world's corner, by the cell it is over.
pub(super) fn over(at: DVec2) -> super::ground::ViewFocus {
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
    (rig, screen): (Res<CameraRig>, Option<Res<FightScreen>>),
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
    let grips = live.is_some_and(|live| live.grip.is_some());
    let moved = time.delta_secs() / GRIP_SECONDS * if grips { 1.0 } else { -1.0 };
    next.gripping = (next.gripping + moved).clamp(0.0, 1.0);
    let rides = fight.and_then(|game| {
        let active = game.0.fight.as_ref()?;
        let me = active.fight.fighter(active.live.as_ref()?.player?)?;
        me.ridden()
    });
    let moved = time.delta_secs() / SADDLE_SECONDS;
    let moved = if rides.is_some() { moved } else { -moved };
    next.saddle = (next.saddle + moved).clamp(0.0, 1.0);
    let me = live.and_then(|live| Some((live.player?, live.bodies.get(&live.player?)?)));
    let draws = me.is_some_and(|(_, body)| {
        body.handling.shot.is_some() && matches!(body.doing, Doing::Winding { .. })
    });
    let drawing = time.delta_secs() / DRAWN_SECONDS * if draws { 1.0 } else { -1.0 };
    next.drawn = (next.drawn + drawing).clamp(0.0, 1.0);
    let marks = screen.as_deref().map_or(&[][..], |screen| &screen.marks);
    next.knock = me.map_or(0.0, |(key, _)| knock(marks, key));
    let (Some(live), Some(skirmish), true) = (live, skirmish.as_ref(), paused) else {
        next.share = (next.share - time.delta_secs() / BACK_SECONDS).max(0.0);
        free.set_if_neq(next);
        return;
    };
    // Where someone is, in metres, and how high their middle.
    let place = |key: ActorKey| {
        let at = skirmish.place(key, live.bodies.get(&key)?.at);
        // Level where the ground is not drawn yet, as they are.
        let height = feet_height(ground.stream.as_deref()?, &over(at)).unwrap_or(0.0);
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

/// What a fighter holds, drawn as their child.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldShape(pub ActorKey, pub Held);

/// The horse under a fighter, drawn as their child.
#[derive(Component)]
pub struct HorseShape(pub ActorKey);

/// An arrow on its way, or an arm of the player's.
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

/// What fighters hold, as it is drawn.
type HeldParts<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut HeldShape,
        &'static mut Mesh3d,
        &'static mut Transform,
        &'static mut Visibility,
    ),
    Without<ArrowShape>,
>;

/// The shapes made so far, by whose they are.
#[derive(Default)]
pub(crate) struct Shapes {
    bodies: BTreeMap<String, Shape>,
    held: BTreeMap<Held, Handle<Mesh>>,
    mounts: Mounts,
    arrow: Option<Handle<Mesh>>,
    arm: Option<Handle<Mesh>>,
}

impl Shapes {
    fn held(&mut self, kind: Held, palette: &Palette, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
        let made = || meshes.add(kind.mesh(palette));
        self.held.entry(kind).or_insert_with(made).clone()
    }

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

/// The species fighter `key` rides.
fn mount_under(active: &ActiveFight, world: &VarifWorld, key: ActorKey) -> &'static str {
    let rider = active.person_of(key);
    rider.map_or(HORSE, |id| mount_kind(world, id))
}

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
    mut held: HeldParts,
    mut horses: Query<(&HorseShape, &mut Visibility), (Without<HeldShape>, Without<FighterShape>)>,
    arrows: Query<Entity, With<ArrowShape>>,
) {
    for arrow in &arrows {
        commands.entity(arrow).despawn();
    }
    let live = game.as_ref().and_then(|game| {
        let active = game.0.fight.as_ref()?;
        Some((&game.0, active, active.live.as_ref()?))
    });
    let (Some((world, active, live)), Some(skirmish)) = (live, skirmish) else {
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
        if fighter.ridden().is_some() {
            feet.y += saddle_of(mount_under(active, world, *key));
        }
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
        let (lean, lift) = stance(fighter, body, live, *key, hand, share);
        rotation *= lean;
        feet.y += lift;
        // A blow rocks them back on their heels.
        let knocked = knock(marks, *key);
        if fighter.is_up() && knocked > 0.0 {
            rotation *= Quat::from_rotation_x(KNOCK_BACK * (knocked * PI).sin());
        }
        let wanted = Transform::from_translation(feet).with_rotation(rotation);
        transform.set_if_neq(wanted);
        let struck = mine
            .clone()
            .any(|mark| mark.blow.harms() && mark.age < STRUCK_SECONDS);
        let species = active.mob_of(*key);
        let shape = shapes.body(fighter.side, species, season, &ground.palette, &mut meshes);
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
    for (mut shape, mut mesh, mut transform, mut shown) in &mut held {
        let key = &shape.0;
        let (Some(fighter), Some(body)) = (active.fight.fighter(*key), live.bodies.get(key)) else {
            continue;
        };
        // They may take up another weapon as the fight goes on.
        let kind = Held::of(fighter, body).unwrap_or(shape.1);
        if kind != shape.1 {
            mesh.0 = shapes.held(kind, &ground.palette, &mut meshes);
        }
        let eyes = first_person && live.player == Some(*key);
        let doing = if fighter.is_up() {
            body.doing
        } else {
            Doing::Ready
        };
        let share = if body.keeps_drawn() { 1.0 } else { share };
        transform.set_if_neq(pose_of(kind, doing, share, eyes));
        // The player sees it in first person, though not themselves.
        // Their hands are full with someone in them.
        let away = live.player == Some(*key) && arms_of(live, share) > 0.0;
        shown.set_if_neq(if away || fighter.standing == Standing::Fled {
            Visibility::Hidden
        } else {
            Visibility::Visible
        });
        if kind != shape.1 {
            shape.1 = kind;
        }
    }
    for (HorseShape(key), mut shown) in &mut horses {
        let rides = |f: &Combatant| f.ridden().is_some();
        shown.set_if_neq(if active.fight.fighter(*key).is_some_and(rides) {
            Visibility::Visible
        } else {
            Visibility::Hidden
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
            PERSON_ID_BASE + n as u16 % PERSON_IDS
        };
        let holds = Held::of(fighter, body)
            .map(|kind| (kind, shapes.held(kind, &ground.palette, &mut meshes)));
        let horse = fighter.mount.as_ref().map(|_| {
            let kind = mount_under(active, world, key);
            let mesh = shapes.mounts.mesh(kind, &ground.palette, &mut meshes);
            (mesh, saddle_of(kind))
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
                if let Some((mesh, saddle)) = horse {
                    parent.spawn((
                        Mesh3d(mesh),
                        MeshMaterial3d(material.0.clone()),
                        Transform::from_translation(Vec3::NEG_Y * saddle),
                        // From the top of the creatures' own.
                        SurfaceObjectId(PERSON_ID_BASE - 1 - n as u16 % CREATURE_IDS),
                        Visibility::Hidden,
                        HorseShape(key),
                    ));
                }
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
    // Those that fly, and those on a drawn string: whose each is, where, which
    // way it points and how far back it is pulled, in metres.
    let flying = live.arrows.iter().map(|arrow| {
        let gone = arrow.speed() * (share * CELL as f32) as i64 / CELL;
        let at = cells_of(arrow.at.along(arrow.way, gone));
        (arrow.by, at, arrow.way, 0.0)
    });
    let nocked = live.bodies.iter().filter_map(|(&key, body)| {
        let up = active.fight.fighter(key)?.is_up();
        body.handling.shot.filter(|_| up)?;
        let Doing::Winding { .. } = body.doing else {
            return None;
        };
        let share = if body.keeps_drawn() { 1.0 } else { share };
        let back = through(body.doing, share).0 * DRAW;
        Some((key, skirmish.place(key, body.at), body.facing, 0.95 - back))
    });
    for (by, at, way, ahead) in flying.chain(nocked) {
        let mesh = shapes.arrow.get_or_insert_with(|| {
            let shaft = Cuboid::new(0.03, 0.03, 0.8).mesh().build();
            let palette = &ground.palette;
            let pale = palette.swatch("Pearl White");
            meshes.add(painted_as(shaft, palette, pale, Material::Wood))
        });
        let place = over(at);
        let height = feet_height(stream, &place).unwrap_or(0.0);
        let rotation = facing_rotation((way.x as f32).atan2(-way.y as f32));
        let rides = active
            .fight
            .fighter(by)
            .is_some_and(|f| f.ridden().is_some());
        let saddle = || saddle_of(mount_under(active, world, by));
        let height = height + if rides { saddle() } else { 0.0 };
        let feet = feet_position(&place, height + ARROW_HEIGHT, *origin);
        commands.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.0.clone()),
            Transform::from_translation(feet + rotation * Vec3::NEG_Z * ahead)
                .with_rotation(rotation),
            SurfaceObjectId(SURFACE_ID_MARK),
            ArrowShape,
        ));
    }
    let out = arms_of(live, share);
    if out <= 0.0 {
        return;
    }
    let Some(height) = feet_height(stream, focus) else {
        return;
    };
    let arm = shapes.arm.get_or_insert_with(|| {
        let palette = &ground.palette;
        let part = |long: f32, thick: f32, at: f32, swatch: &str, material| {
            let block = Cuboid::new(thick, thick, long).mesh().build();
            let block = block.translated_by(Vec3::NEG_Z * at);
            painted_as(block, palette, palette.swatch(swatch), material)
        };
        let mut arm = part(ARM.y, ARM.x, ARM.y / 2.0, "Zenith Blue", Material::Cloth);
        let hand = part(HAND, ARM.x * 1.1, ARM.y, "Skin Light", Material::Skin);
        arm.merge(&hand).expect("both are blocks");
        meshes.add(arm)
    });
    let rotation = facing_rotation(rig.yaw.to_radians());
    let feet = feet_position(focus, height, *origin);
    for side in [-1.0, 1.0] {
        // Turned in a little, to meet round whoever is held.
        let inward = rotation * Quat::from_rotation_y(0.18 * side);
        let from = Vec3::new(ARMS_AT.x * side, ARMS_AT.y, 0.45 - 0.55 * out);
        commands.spawn((
            Mesh3d(arm.clone()),
            MeshMaterial3d(material.0.clone()),
            Transform::from_translation(feet + rotation * from).with_rotation(inward),
            SurfaceObjectId(SURFACE_ID_PARTY),
            ArrowShape,
        ));
    }
}

/// How someone stands in a fight: the turn to their pose, and how far above
/// (or below) their feet they are, lying on `hand`'s side when down.
fn stance(
    fighter: &Combatant,
    body: &Body,
    live: &LiveFight,
    key: ActorKey,
    hand: f32,
    share: f32,
) -> (Quat, f32) {
    let lying = (Quat::from_rotation_z(FRAC_PI_2 * hand), 0.35);
    match fighter.standing {
        Standing::Up if body.is_floored() => lying,
        Standing::Up if live.grip.is_some_and(|grip| grip.of == key) => {
            let time = (live.tick % 1000) as f32 + share;
            let sway = Quat::from_rotation_z(STRUGGLE * (time * 0.7).sin())
                * Quat::from_rotation_x(STRUGGLE * (time * 0.45).cos());
            (sway, 0.0)
        }
        Standing::Up => (Quat::IDENTITY, 0.0),
        Standing::Yielded => (Quat::IDENTITY, -SEAT_DROP),
        Standing::Downed | Standing::Fled => lying,
    }
}
