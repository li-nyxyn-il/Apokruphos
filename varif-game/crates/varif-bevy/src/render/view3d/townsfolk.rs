//! Stand-ins for the people of a town: one capsule for each living person in
//! the bubble the party is dropped into, whom the player walks up to and
//! talks with (Casimir, 23 Dec 2026).
//!
//! - **Shape.** The party's own capsule and face block
//!   ([`super::party_model`]) in another colour, so which way someone faces
//!   reads. Each carries an outline ID of its own.
//! - **Movement.** The core moves people a sixteenth of a cell at a time,
//!   idling or walking over to another site ([`varif_core::idle`]). A model
//!   slides after them over the second between two moves ([`Walker`]) and
//!   turns the way it goes. Whoever the party is talking to turns to it.
//! - **Apart.** Several people may stand on one cell. Each keeps a little to
//!   one side of it ([`keeps_to`]), always the same one.
//! - **In camp** the company sits by its fires, each in the seat the core
//!   gives them ([`varif_core::World::camp_seats`]), sunk to a sitter's
//!   height and facing the flames.
//! - **On the move** the company goes along with the party
//!   ([`super::company`] says where), and is drawn here with everyone else.
//! - **Talking.** Someone within [`TALK_REACH`] is offered on a line at the
//!   foot of the view: [`TALK_KEY`], or a click or tap on them, begins the
//!   talk. Those of the company who follow are always near, so they are named
//!   only when the player looks at them, and after anyone else. The core still has the last word on who is near enough.
//! - **Not drawn** on the strategy map, in a fight, and out on the roads,
//!   where travellers cover a cell a second or more and stop for nobody.
//!
//! PLACEHOLDER: Casimir's models replace the capsules. Everything here only
//! reads the world.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use varif_core::{
    CampSeat, CellPos, Command, Material, PersonId, World as VarifWorld, WorldCell,
    SUBCELLS_PER_CELL,
};

use super::company::{Place, Travellers};
use super::ground::{GroundOrigin, ViewFocus};
use super::look::{LookGate, PointerMode};
use super::params::{CanvasLayout, GroundView, ViewHolders};
use super::party_model::{facing_rotation, BODY_HEIGHT, BODY_RADIUS, FACE_HEIGHT, FACE_SIZE};
use super::reach::{Claim, Picked, ReachSet};
use super::rig::{feet_height, feet_position};
use super::surface::{SurfaceObjectId, SURFACE_ID_OBJECT_BASE};
use super::tactical::{canvas_ray, painted_as, TapScreen};
use super::talk::Looking;
use crate::game::level::ActiveBubble;
use crate::game::playback::PlaybackQueue;
use crate::game::travel::HudNote;
use crate::game::{GameCommand, GameSet, GameWorld};
use crate::input::PointerGesture;
use crate::render::camera::{CanvasSubPixel, WorldCamera};
use crate::render::hud::{on_panel, INK, PANEL};
use crate::render::palette::Palette;

/// The colour of a townsperson, beside the party's "Cloak Bright".
/// PLACEHOLDER.
pub const TOWNSFOLK_SWATCH: &str = "Blue Mid";

/// The key that talks to whoever the prompt names.
pub const TALK_KEY: KeyCode = KeyCode::KeyE;

/// How far from the party's feet someone may stand and be talked to, in
/// cells: the corner of the core's [`varif_core::INTERACTION_RANGE`].
pub const TALK_REACH: f32 = 3.0;

/// How long a model takes to reach where its person has moved to, in
/// seconds: people move once a second. PLACEHOLDER.
pub const EASE_SECONDS: f32 = 1.0;

/// Someone found farther than this from their model, in cells, has not
/// walked there.
pub const JUMP_CELLS: f32 = 8.0;

/// How far to one side of their cell people keep, in cells. PLACEHOLDER.
pub const KEEP_APART: f32 = 0.3;

/// How much lower someone's feet are when they sit by a fire, in metres: a
/// capsule cannot bend. PLACEHOLDER.
pub const SEAT_DROP: f32 = 0.6;

/// Outline IDs, between the creatures' and the marks', lights' and party's.
pub(crate) const PERSON_ID_BASE: u16 = 384;
pub(crate) const PERSON_IDS: u16 = 122;
/// The outline ID of order rings and arrows in flight: none of them is a
/// person, so none joins a fighter's outline.
pub(crate) const SURFACE_ID_MARK: u16 = PERSON_ID_BASE + PERSON_IDS;
const _: () = assert!(SURFACE_ID_MARK < super::strategy::SURFACE_ID_STRATEGY_MARK);
/// How many outline IDs the creatures (and a fight's stand-ins) have,
/// from [`SURFACE_ID_OBJECT_BASE`] up to the townsfolk's.
pub(crate) const CREATURE_IDS: u16 = PERSON_ID_BASE - SURFACE_ID_OBJECT_BASE;

/// Marks the model of a person.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Townsperson(pub PersonId);

/// A model on its way to where its person is.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Walker {
    /// Where the person is: a cell, and how far from its middle in cells.
    cell: WorldCell,
    offset: Vec2,
    /// How far from there the model set out, in cells.
    lag: Vec2,
    /// The share of the way left, 1 to 0.
    left: f32,
    /// Clockwise from north, in radians.
    heading: f32,
    height: f32,
    /// The way they face while they sit, or `None` for someone on their feet.
    pub(super) sits: Option<f32>,
}

/// From `(a, at)` to `(b, to)` in cells, x east and y south.
pub(super) fn way(a: WorldCell, at: Vec2, b: WorldCell, to: Vec2) -> Vec2 {
    Vec2::new((b.x - a.x) as f32, (b.y - a.y) as f32) + to - at
}

impl Walker {
    fn at((cell, offset): (WorldCell, Vec2), heading: f32) -> Walker {
        Walker {
            cell,
            offset,
            lag: Vec2::ZERO,
            left: 0.0,
            heading,
            height: 0.0,
            sits: None,
        }
    }

    /// Someone of the company at their place on the move.
    fn on_the_move(place: &Place) -> Walker {
        Walker {
            height: place.height,
            sits: place.seated.then_some(place.heading),
            ..Walker::at(place.at, place.heading)
        }
    }

    /// Clockwise from north, in radians.
    pub(super) fn heading(&self) -> f32 {
        self.heading
    }

    /// Lets `seconds` pass while the person is at `offset` in `cell`.
    fn follow(&mut self, (cell, offset): (WorldCell, Vec2), seconds: f32) {
        let moved = way(cell, offset, self.cell, self.offset);
        if moved != Vec2::ZERO {
            self.lag = self.lag * self.left + moved;
            self.left = 1.0;
            if self.lag.length() > JUMP_CELLS {
                (self.lag, self.left) = (Vec2::ZERO, 0.0);
            } else if self.lag != Vec2::ZERO {
                // It goes the way its lag points back; north is -y.
                self.heading = (-self.lag.x).atan2(self.lag.y);
            }
            (self.cell, self.offset) = (cell, offset);
        }
        self.left = (self.left - seconds / EASE_SECONDS).max(0.0);
    }

    /// Where the model stands, as the ground's functions take it.
    pub(crate) fn place(&self) -> ViewFocus {
        spot(self.cell, self.offset + self.lag * self.left)
    }

    /// Where it is going, which stays the same while its person does.
    pub fn bound_for(&self) -> ViewFocus {
        spot(self.cell, self.offset)
    }

    /// How far its feet are from `focus`, in cells.
    fn cells_from(&self, focus: &ViewFocus) -> Vec2 {
        let place = self.place();
        way(focus.cell, focus.offset, place.cell, place.offset)
    }

    fn standing(&self, origin: GroundOrigin) -> Transform {
        Transform::from_translation(feet_position(&self.place(), self.height, origin))
            .with_rotation(facing_rotation(self.heading))
    }
}

/// `offset` cells from the middle of `cell`, by the cell it is over.
pub(super) fn spot(cell: WorldCell, offset: Vec2) -> ViewFocus {
    let over = (offset + 0.5).floor();
    ViewFocus {
        cell: cell.offset(over.x as i32, over.y as i32),
        offset: offset - over,
        walk: None,
    }
}

/// The side of their cell a person keeps to, in cells from its middle.
pub fn keeps_to(id: PersonId) -> Vec2 {
    // Turning by the golden angle keeps any few people well apart.
    Vec2::from_angle(id.0 as f32 * 2.399_963) * KEEP_APART
}

/// Where the people in the bubble stand, worked out again only when any of
/// them can have moved.
#[derive(Default)]
pub(crate) struct Spots {
    read_at: Option<(u64, u64)>,
    people: Vec<(PersonId, WorldCell)>,
    seats: Vec<CampSeat>,
    spots: Vec<(PersonId, (WorldCell, Vec2))>,
}

impl Spots {
    fn read(&mut self, world: &VarifWorld, people: &[(PersonId, WorldCell)]) {
        let now = Some((world.absolute_minute(), world.idle_clock));
        if self.read_at == now && self.people == people {
            return;
        }
        self.read_at = now;
        self.people = people.to_vec();
        let spot = |&(id, cell): &(PersonId, WorldCell)| {
            // Only someone on a town's grid has a place within their cell.
            let at = world.npc_pos(id)?;
            let middle = CellPos::at_cell(at.cell());
            let within = Vec2::new((at.x - middle.x) as f32, (at.y - middle.y) as f32);
            let offset = within / SUBCELLS_PER_CELL as f32 + keeps_to(id);
            Some((id, (cell, offset)))
        };
        self.spots = people.iter().filter_map(spot).collect();
    }

    /// Where `id` is and, for someone by a fire, the way they face.
    fn of(&self, id: PersonId) -> Option<((WorldCell, Vec2), Option<f32>)> {
        let seat = self.seats.iter().find(|seat| seat.person == id);
        if let Some(seat) = seat {
            let to = way(seat.at, Vec2::ZERO, seat.fire, Vec2::ZERO);
            return Some(((seat.at, Vec2::ZERO), Some(to.x.atan2(-to.y))));
        }
        let found = self.spots.iter().find(|(other, _)| *other == id);
        found.map(|&(_, at)| (at, None))
    }
}

/// The model everyone shares, on its feet and facing north (−Z), dressed in
/// `swatch`.
pub(super) fn person_mesh(palette: &Palette, swatch: &str) -> Mesh {
    let body = Capsule3d::new(BODY_RADIUS, BODY_HEIGHT - 2.0 * BODY_RADIUS)
        .mesh()
        .build()
        .translated_by(Vec3::Y * BODY_HEIGHT / 2.0);
    let front = BODY_RADIUS + FACE_SIZE.z / 2.0 - 0.06;
    let face = Cuboid::from_size(FACE_SIZE)
        .mesh()
        .build()
        .translated_by(Vec3::new(0.0, FACE_HEIGHT, -front));
    let mut model = painted_as(body, palette, palette.swatch(swatch), Material::Cloth);
    model
        .merge(&painted_as(
            face,
            palette,
            palette.swatch("Skin Light"),
            Material::Skin,
        ))
        .expect("both have the same attributes");
    model
}

/// Gives everyone in the bubble a model, slides it after them, and takes
/// away those of people who are gone.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_townsfolk(
    mut commands: Commands,
    time: Res<Time>,
    view: GroundView,
    holders: ViewHolders,
    (game, company): (Option<Res<GameWorld>>, Res<Travellers>),
    bubble: Option<Res<ActiveBubble>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut made: Local<Option<Handle<Mesh>>>,
    mut spots: Local<Spots>,
    mut models: Query<(
        Entity,
        &Townsperson,
        &mut Walker,
        &mut Transform,
        &SurfaceObjectId,
    )>,
) {
    let (Some(ground), Some(material), Some(origin), Some(game)) =
        (view.ground, view.material, view.origin, game)
    else {
        return;
    };
    let world = &game.0;
    let on_map = holders.strategy.is_some_and(|s| s.active);
    let bubble = bubble.as_deref().and_then(|b| b.0.as_ref());
    // Those in a fight in real time are drawn with it ([`super::skirmish`]).
    let live = world.fight.as_ref().filter(|a| a.live.is_some());
    let fights = |id| live.is_some_and(|a| a.people.values().any(|&who| who == id));
    let bubble = bubble.filter(|_| !on_map && (world.fight.is_none() || live.is_some()));
    spots.read(world, bubble.map_or(&[], |bubble| &bubble.people));
    if bubble.is_none() {
        spots.seats.clear();
    } else if game.is_changed() || spots.seats.is_empty() {
        // The player has the party's own model.
        spots.seats = world.camp_seats();
        spots.seats.retain(|s| Some(s.person) != world.player_id());
    }
    let sits = |id: PersonId| spots.seats.iter().any(|seat| seat.person == id);
    let shown = |id: PersonId| {
        world
            .person(id)
            .is_some_and(|p| !p.dead && (sits(id) || !p.in_party && p.captive.is_none()))
            && !fights(id)
    };
    let stream = view.stream.as_deref();
    let height_under = |walker: &Walker| {
        let sunk = walker.sits.map_or(0.0, |_| SEAT_DROP);
        Some(feet_height(stream?, &walker.place())? - sunk)
    };
    let mut drawn = Vec::new();
    let mut taken = Vec::new();
    for (entity, person, mut walker, mut transform, outline) in &mut models {
        let id = person.0;
        let mut now = *walker;
        if let Some(place) = company.of(id) {
            now = Walker::on_the_move(place);
        } else if let Some((spot, sits)) = spots.of(id).filter(|_| shown(id)) {
            now.follow(spot, time.delta_secs());
            now.sits = sits;
            now.heading = sits.unwrap_or(now.heading);
            now.height = height_under(&now).unwrap_or(now.height);
        } else {
            commands.entity(entity).despawn();
            continue;
        }
        drawn.push(id);
        taken.push(outline.0);
        if let (true, Some(focus)) = (world.conversation == Some(id), view.focus.as_deref()) {
            let to_party = -now.cells_from(focus);
            if to_party != Vec2::ZERO {
                now.heading = to_party.x.atan2(-to_party.y);
            }
        }
        walker.set_if_neq(now);
        transform.set_if_neq(now.standing(*origin));
    }
    let moving = company.people.iter().map(|place| place.id);
    let seated = spots.seats.iter().map(|seat| seat.person);
    for id in moving
        .chain(seated)
        .chain(spots.spots.iter().map(|&(id, _)| id))
    {
        if drawn.contains(&id) {
            continue;
        }
        let walker = if let Some(place) = company.of(id) {
            Walker::on_the_move(place)
        } else if let Some((spot, sits)) = spots.of(id).filter(|_| shown(id)) {
            let heading = (id.0 % 8) as f32 * std::f32::consts::FRAC_PI_4;
            let mut walker = Walker::at(spot, sits.unwrap_or(heading));
            walker.sits = sits;
            // Nobody stands on ground that is not drawn yet.
            let Some(height) = height_under(&walker) else {
                continue;
            };
            walker.height = height;
            walker
        } else {
            continue;
        };
        drawn.push(id);
        let mesh =
            made.get_or_insert_with(|| meshes.add(person_mesh(&ground.palette, TOWNSFOLK_SWATCH)));
        // The first outline ID nobody in the bubble has; past that many,
        // people share.
        let outline = (PERSON_ID_BASE..PERSON_ID_BASE + PERSON_IDS)
            .find(|o| !taken.contains(o))
            .unwrap_or(PERSON_ID_BASE + (id.0 % u32::from(PERSON_IDS)) as u16);
        taken.push(outline);
        commands.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.0.clone()),
            walker.standing(*origin),
            SurfaceObjectId(outline),
            walker,
            Townsperson(id),
            Name::new(format!("Townsperson: {}", world.people[id.0 as usize].name)),
        ));
    }
}

/// The line at the foot of the view that says who [`TALK_KEY`] talks to.
#[derive(Component)]
pub struct TalkPrompt;

/// Adds the talk key, the taps and the prompt to the 3D view.
pub(crate) fn build_talking(app: &mut App) {
    app.add_systems(Startup, spawn_prompt).add_systems(
        Update,
        offer_talks
            .in_set(ReachSet::Talk)
            .run_if(resource_exists::<Messages<GameCommand>>),
    );
    // What came of a talk that did not open is said as in the town view.
    app.init_resource::<HudNote>().add_systems(
        Update,
        crate::render::view2d::people::note_talks
            .in_set(GameSet::Sync)
            .after(crate::game::travel::note_outcomes)
            .run_if(resource_exists::<GameWorld>)
            .run_if(resource_exists::<Messages<crate::game::CoreEvent>>),
    );
}

fn spawn_prompt(mut commands: Commands) {
    prompt_at_the_foot(&mut commands, "Talk prompt", TalkPrompt);
}

/// A line at the foot of the view, hidden until it has something to say.
pub(super) fn prompt_at_the_foot(
    commands: &mut Commands,
    name: &'static str,
    prompt: impl Component,
) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                bottom: Val::Percent(18.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            Name::new(name),
        ))
        .with_child((
            Text::default(),
            TextFont::from_font_size(18.0),
            TextColor(INK),
            BackgroundColor(PANEL),
            Node {
                padding: UiRect::all(Val::Px(6.0)),
                display: Display::None,
                ..default()
            },
            prompt,
        ));
}

/// The nearest of `near`, each with their way from the party in cells, but
/// anyone ahead (`yaw` in degrees from north) before anyone behind.
fn addressed(
    near: impl IntoIterator<Item = (PersonId, Vec2)>,
    yaw: f32,
) -> Option<(Claim, PersonId)> {
    near.into_iter()
        .map(|(id, way)| (Claim::of(way, yaw), id))
        .min_by(|a, b| a.0.order(&b.0))
}

/// How far along `ray` it meets something standing at `feet`, this wide and
/// high in metres, if it does.
pub(super) fn hits(ray: Ray3d, feet: Vec3, radius: f32, height: f32) -> Option<f32> {
    let along = ray.direction.xz();
    let to = (feet - ray.origin).xz();
    let distance = to.dot(along) / along.length_squared();
    if !distance.is_finite() || distance <= 0.0 {
        return None;
    }
    let point = ray.get_point(distance);
    let aside = (point - feet).xz().length();
    let up = point.y - feet.y;
    // A little slack for a fingertip.
    (aside <= radius * 1.25 && (0.0..=height).contains(&up)).then_some(distance)
}

/// What a tap is read with: the pointer, the camera and the canvas.
#[derive(SystemParam)]
pub(crate) struct Tapped<'w, 's> {
    gestures: MessageReader<'w, 's, PointerGesture>,
    buttons: Option<Res<'w, ButtonInput<MouseButton>>>,
    pointer: Option<Res<'w, PointerMode>>,
    /// What the pointer did when the button last went down. A click while
    /// looking round points at nothing.
    pressed_in: Local<'s, PointerMode>,
    screen: TapScreen<'w, 's>,
    cameras: Query<'w, 's, &'static Transform, With<WorldCamera>>,
    canvas: CanvasLayout<'w>,
    slide: Res<'w, CanvasSubPixel>,
}

impl Tapped<'_, '_> {
    /// The rays into the world under this frame's taps.
    pub(super) fn rays(&mut self, fov_across: f32) -> Vec<Ray3d> {
        let mut buttons = self.buttons.iter();
        if buttons.any(|buttons| buttons.just_pressed(MouseButton::Left)) {
            *self.pressed_in = self.pointer.as_deref().copied().unwrap_or_default();
        }
        let (Ok(window), Ok(camera)) = (self.screen.windows.single(), self.cameras.single()) else {
            self.gestures.clear();
            return Vec::new();
        };
        let mut rays = Vec::new();
        for gesture in self.gestures.read() {
            let PointerGesture::Tap { at } = gesture else {
                continue;
            };
            let physical = *at * window.scale_factor();
            if *self.pressed_in == PointerMode::Look || on_panel(&self.screen.panels, physical) {
                continue;
            }
            let size = self.canvas.size.0;
            if let Some(at) = self.canvas.fit.window_to_canvas(physical, size) {
                rays.push(canvas_ray(at, size, self.slide.0, fov_across, camera));
            }
        }
        rays
    }
}

/// Names whoever is near enough to talk to, and begins the talk on
/// [`TALK_KEY`] or a tap on them.
#[allow(clippy::too_many_arguments)]
fn offer_talks(
    gate: LookGate,
    (game, queue): (Option<Res<GameWorld>>, Option<Res<PlaybackQueue>>),
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut tapped: Tapped,
    looking: Looking,
    (focus, company): (Option<Res<ViewFocus>>, Res<Travellers>),
    models: Query<(&Townsperson, &Walker, &Transform)>,
    mut prompts: Query<(&mut Text, &mut Node), With<TalkPrompt>>,
    mut note: Option<ResMut<HudNote>>,
    mut picked: ResMut<Picked>,
    mut commands: MessageWriter<GameCommand>,
) {
    let (rig, fov) = looking.look();
    let rays = tapped.rays(fov);
    let busy = queue.is_some_and(|queue| queue.0.busy());
    let free = gate.may_reach() && !busy && !looking.gaze().is_open();
    let mut offered = None;
    if let (Some(game), Some(focus), true) = (&game, focus, free && !models.is_empty()) {
        let world = &game.0;
        let near = world.nearby_npcs();
        let in_reach = |id: PersonId, way: Vec2| way.length() <= TALK_REACH && near.contains(&id);
        let ways = models
            .iter()
            .map(|(who, walker, _)| (who.0, walker.cells_from(&focus)))
            .filter(|&(id, way)| in_reach(id, way));
        // On the way they are always near: whoever is looked at is meant.
        let follows = |id| world.camp.is_none() && company.of(id).is_some();
        let (following, others): (Vec<_>, Vec<_>) = ways.partition(|w| follows(w.0));
        let looked_at = || addressed(following, rig.yaw).filter(|(claim, _)| !claim.behind);
        offered = addressed(others, rig.yaw)
            .or_else(looked_at)
            .filter(|(claim, _)| !matches!(&picked.thing, Some((thing, _)) if thing.beats(claim)))
            .map(|(_, id)| id);
        let under = rays.iter().find_map(|&ray| {
            models
                .iter()
                .filter_map(|(who, _, at)| {
                    Some((hits(ray, at.translation, BODY_RADIUS, BODY_HEIGHT)?, who.0))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, id)| id)
        });
        let key = keys.is_some_and(|keys| keys.just_pressed(TALK_KEY));
        picked.person = offered.is_some();
        if let Some(person) = under.or(offered.filter(|_| key)) {
            picked.talked = true;
            let within = models.iter().any(|(who, walker, _)| {
                who.0 == person && in_reach(person, walker.cells_from(&focus))
            });
            if within {
                commands.write(GameCommand(Command::Interact { person }));
                offered = None;
            } else if let (Some(note), Some(them)) = (note.as_mut(), world.person(person)) {
                note.0 = Some(format!("{} is too far away to talk to.", them.name));
            }
        }
    }
    let name = offered.and_then(|id| game.as_ref()?.0.person(id).map(|p| p.name.clone()));
    let display = if name.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    for (mut text, mut node) in &mut prompts {
        if node.display != display {
            node.display = display;
        }
        if let Some(name) = &name {
            let line = format!("E: talk to {name}");
            if text.0 != line {
                text.0 = line;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::terrain::CELL_METRES;
    use super::*;

    #[test]
    fn a_model_slides_after_its_person_and_turns_that_way() {
        let here = WorldCell::new(5, 5);
        let mut walker = Walker::at((here, Vec2::ZERO), 0.0);
        // A third of a cell east each second, over the edge of the cell.
        walker.follow((here, Vec2::new(0.4, 0.0)), 0.0);
        walker.follow((here, Vec2::new(0.4, 0.0)), EASE_SECONDS / 2.0);
        assert!((walker.place().offset - Vec2::new(0.2, 0.0)).length() < 1e-5);
        assert!((walker.heading - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        let next = (WorldCell::new(6, 5), Vec2::new(-0.2, 0.0));
        walker.follow(next, 0.0);
        let on_the_way = walker.place();
        assert!((on_the_way.offset - Vec2::new(0.2, 0.0)).length() < 1e-5);
        walker.follow(next, EASE_SECONDS);
        assert_eq!(walker.place().cell, next.0);
        assert_eq!(walker.place(), walker.bound_for());

        walker.follow((WorldCell::new(60, 5), Vec2::ZERO), 0.0);
        assert_eq!(walker.place().cell, WorldCell::new(60, 5), "not slid");
    }

    #[test]
    fn whoever_is_ahead_and_nearest_is_addressed() {
        let [near, far, behind] = [1, 2, 3].map(PersonId);
        let people = [
            (far, Vec2::new(0.0, -2.0)),
            (near, Vec2::new(0.5, -1.0)),
            (behind, Vec2::new(0.0, 0.5)),
        ];
        let addressed = |people: &[(PersonId, Vec2)], yaw| {
            addressed(people.iter().copied(), yaw).map(|(_, id)| id)
        };
        assert_eq!(addressed(&people, 0.0), Some(near), "looking north");
        assert_eq!(addressed(&people, 180.0), Some(behind), "looking south");
        assert_eq!(addressed(&people[..1], 180.0), Some(far));
        assert_eq!(addressed(&[], 0.0), None);
    }

    #[test]
    fn a_ray_meets_a_body_between_its_feet_and_its_head() {
        let feet = Vec3::new(0.0, 1.0, -4.0);
        let from = Vec3::new(0.0, 1.0 + BODY_HEIGHT / 2.0, 0.0);
        let ray = |x: f32, y: f32| Ray3d::new(from, Dir3::new(Vec3::new(x, y, -4.0)).unwrap());
        let hits = |ray, feet| hits(ray, feet, BODY_RADIUS, BODY_HEIGHT);
        assert!(hits(ray(0.0, 0.0), feet).is_some());
        assert!(hits(ray(BODY_RADIUS * 2.0, 0.0), feet).is_none(), "beside");
        assert!(hits(ray(0.0, BODY_HEIGHT), feet).is_none(), "overhead");
        let behind = Ray3d::new(from, Dir3::Z);
        assert!(hits(behind, feet).is_none());
    }

    #[test]
    fn people_on_one_cell_stand_apart() {
        for a in 0..5 {
            for b in 0..a {
                let apart = keeps_to(PersonId(a)).distance(keeps_to(PersonId(b)));
                assert!(apart * CELL_METRES > 0.5, "{a} and {b}: {apart}");
            }
        }
    }
}
