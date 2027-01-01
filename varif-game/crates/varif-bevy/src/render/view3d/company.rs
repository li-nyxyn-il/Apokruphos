//! The company on the move with the party (Casimir, 30 Dec 2026): the five
//! who go everywhere with the player walk with them, ride when they ride,
//! and the rest of the company travels in the wagons.
//!
//! - **Minds of their own** (Casimir, 31 Dec 2026). Whoever is on their feet
//!   goes where they like near the party, on the road and in camp
//!   ([`super::mind`]): this file tells them what is around them.
//! - **The trail.** The party leaves a trail behind it ([`Trail`]). Whoever
//!   has lost sight of the party comes after it by that way, and when it goes
//!   faster than anyone runs ([`FAST`]) they all fall in on it, each at
//!   their own distance back ([`slot`]), so they keep up at any pace.
//! - **Setting out.** A trail that starts afresh, after a journey by map or
//!   a night in camp, is laid out behind the party over open ground
//!   ([`lie_behind`]). Whoever already has a model near by walks from there.
//! - **Riding.** On horses everyone has one under them, the player too
//!   ([`super::party_model`]). With wagons, the wagons roll at the end of the
//!   trail behind their oxen. Those who aren't of the five take the seats
//!   first, then those of the five who don't walk beside the player.
//!   Whoever finds no seat walks behind.
//! - **On an errand** ([`varif_core::errands`]) they run off along the way
//!   the ground gave them, are out of sight if they go beyond it, and come
//!   running back to wherever the party is by then ([`Runner`]).
//! - **In a town** the animals and the wagons are left at the gate.
//! - **In camp** their seats are the core's
//!   ([`varif_core::World::camp_seats`]), and they get up from them and come
//!   back. Captives stay in theirs, which [`super::townsfolk`] sees to.
//! - **Not drawn** on the strategy map, in a fight by rounds, and while a
//!   journey goes by.
//!
//! This file works out where they are ([`Travellers`]);
//! [`super::townsfolk`] draws the people, so they can be talked to like
//! anyone else. PLACEHOLDER shapes and distances.

use std::collections::VecDeque;

use bevy::math::DVec2;
use bevy::prelude::*;
use varif_core::{
    cell_walkable, cells_join, mob, Animal, Errand, ErrandLeg, PersonId, TravelMode,
    World as VarifWorld, WorldCell, HORSE, PEOPLE_PER_WAGON,
};

use super::camp::open_wagon_mesh;
use super::ground::{TerrainStream, ViewFocus};
use super::mind::{Camp, Dice, Mind, Other, Scene};
use super::mounts::{kind_of, mount_kind, saddle_of, Mounts};
use super::params::{GroundView, ViewHolders};
use super::party_model::facing_rotation;
use super::rig::{feet_height, feet_position, CameraRig};
use super::surface::SurfaceObjectId;
use super::terrain::CELL_METRES;
use super::townsfolk::{spot, Townsperson, Walker, PERSON_ID_BASE, SEAT_DROP};
use crate::game::level::ActiveBubble;
use crate::game::GameWorld;

/// The same for someone sitting in a wagon.
const WAGON_SEAT: f32 = 0.65;

/// How far apart the trail's points are, in cells.
const POINT_EVERY: f64 = 0.25;
/// The party going farther than this in a frame, in cells, has not walked.
const JUMP: f64 = 40.0;
/// Someone farther than this from their place, in cells, does not walk to it.
const NEAR_BY: f64 = 8.0;
/// How far the party goes while someone takes up most of the way to their
/// place, in cells.
const SETTLES_IN: f64 = 1.5;
/// A party that goes faster than this, in cells a second, is followed along
/// its trail.
const FAST: f64 = 5.0;
/// How long the party's pace is evened out over, in seconds.
const PACE_SECONDS: f64 = 0.4;
/// Someone this far from the party, in cells, is given up and joins it anew.
const LEFT_BEHIND: f64 = 30.0;
/// How near beasts that attack make everyone close up, in cells.
const DANGER_NEAR: f64 = 12.0;
/// How near an animal is worth looking at.
const WATCHED_FROM: f64 = 20.0;
/// Whoever is busy at the end of their errand goes to and fro over so many
/// cells, once in so many seconds.
const BUSY_CELLS: f64 = 3.0;
const BUSY_SECONDS: f64 = 40.0;
/// From one wagon to the next, and from its middle to its oxen, in cells.
const WAGON_LENGTH: f64 = 3.6;
const TO_THE_OXEN: f64 = 1.45;
/// Each ox keeps this far to one side, in cells.
const OX_ASIDE: f64 = 0.24;
/// How many people, and wagons, are drawn at most.
const MOST_PEOPLE: usize = 40;
const MOST_WAGONS: u32 = 6;
/// How many led animals are drawn, two and two, how far one pair keeps behind
/// the next, and how far each to its side, in cells.
const MOST_LED: usize = 8;
const LED_APART: f64 = 1.9;
const LED_ASIDE: f64 = 0.75;
/// Those of the five who stay beside the player when there are seats.
const AT_THE_PLAYERS_SIDE: usize = 2;

/// Where one of the company is, and which way they face.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub id: PersonId,
    pub at: (WorldCell, Vec2),
    /// Clockwise from north, in radians.
    pub heading: f32,
    /// Of their feet, in metres.
    pub height: f32,
    /// In their seat in the camp.
    pub seated: bool,
}

/// Where the company is around the party, this frame.
#[derive(Resource, Clone, Debug, Default)]
pub struct Travellers {
    pub(super) people: Vec<Place>,
    /// Whether the player rides, and the species they ride.
    pub player_rides: bool,
    pub(super) mount: Option<&'static str>,
    /// The party's animals that nobody rides, where they walk behind it.
    pub(super) led: Vec<Led>,
}

/// An animal the party leads.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Led {
    pub name: String,
    /// Its species.
    pub kind: &'static str,
    pub at: (WorldCell, Vec2),
}

impl Travellers {
    pub(super) fn of(&self, id: PersonId) -> Option<&Place> {
        self.people.iter().find(|place| place.id == id)
    }
}

fn flat(cell: WorldCell, offset: Vec2) -> DVec2 {
    DVec2::new(cell.x.into(), cell.y.into()) + offset.as_dvec2()
}

fn on_cells(at: DVec2) -> (WorldCell, Vec2) {
    let cell = at.round();
    (
        WorldCell::new(cell.x as i32, cell.y as i32),
        (at - cell).as_vec2(),
    )
}

/// The way the party has come, the newest point first, each with how far the
/// party had walked by then.
#[derive(Clone, Debug, Default)]
pub(super) struct Trail {
    points: VecDeque<(DVec2, f64)>,
    walked: f64,
}

impl Trail {
    /// A trail through `points`, the oldest first.
    fn through(points: impl IntoIterator<Item = DVec2>) -> Trail {
        let mut trail = Trail::default();
        for point in points {
            trail.go(point);
        }
        trail
    }

    fn head(&self) -> Option<DVec2> {
        Some(self.points.front()?.0)
    }

    /// The party goes to `to`. How far that was, in cells.
    fn go(&mut self, to: DVec2) -> f64 {
        let step = self.head().map_or(0.0, |head| head.distance(to));
        if step == 0.0 && !self.points.is_empty() {
            return 0.0;
        }
        self.walked += step;
        // The front point is always the party's own place.
        if let Some(&(_, before)) = self.points.get(1) {
            if self.walked - before < POINT_EVERY {
                self.points.pop_front();
            }
        }
        self.points.push_front((to, self.walked));
        step
    }

    /// Forgets what is more than `length` back.
    fn keep(&mut self, length: f64) {
        while self.points.len() > 2 && self.walked - self.points[self.points.len() - 2].1 > length {
            self.points.pop_back();
        }
    }

    fn length(&self) -> f64 {
        self.points.back().map_or(0.0, |end| self.walked - end.1)
    }

    /// The point `back` cells behind the party, or the trail's end.
    fn at(&self, back: f64) -> DVec2 {
        let along = self.walked - back;
        let older = self.points.partition_point(|&(_, walked)| walked > along);
        let Some(&(b, walked_b)) = self.points.get(older) else {
            return self.points.back().map_or(DVec2::ZERO, |end| end.0);
        };
        match older.checked_sub(1).map(|newer| self.points[newer]) {
            Some((a, walked_a)) => a.lerp(b, (walked_a - along) / (walked_a - walked_b)),
            None => b,
        }
    }

    /// Which way the trail goes there, a unit long.
    fn way(&self, back: f64) -> DVec2 {
        (self.at((back - 0.75).max(0.0)) - self.at(back + 0.75)).normalize_or(DVec2::NEG_Y)
    }
}

/// How far back along the trail the `index`th to walk there keeps, and how
/// far to its right, in cells.
fn slot(index: usize, mounted: bool) -> (f64, f64) {
    let row = (index / 2) as f64;
    let right = if index.is_multiple_of(2) { -1.0 } else { 1.0 };
    // The two of a row are not quite abreast.
    let back = 0.35 + 1.15 * row + if right > 0.0 { 0.3 } else { 0.0 };
    let aside = right * if row < 1.0 { 1.0 } else { 1.2 };
    if mounted {
        (back * 1.6, aside * 1.3)
    } else {
        (back, aside)
    }
}

/// The ground as the view has it.
struct Footing<'a>(&'a TerrainStream);

impl Footing<'_> {
    fn cell(&self, cell: WorldCell) -> Option<(i16, u8)> {
        let chunk = self.0.streamer.chunk(cell.chunk())?;
        let (x, y) = cell.in_chunk();
        Some((chunk.height(x, y), chunk.flags(x, y)))
    }

    /// Whether one can walk straight from `a` to `b`.
    fn joins(&self, a: DVec2, b: DVec2) -> bool {
        let steps = (a.distance(b) / 0.5).ceil().max(1.0);
        let cells = (0..=steps as u32).map(|i| on_cells(a.lerp(b, f64::from(i) / steps)).0);
        let mut last: Option<(WorldCell, (i16, u8))> = None;
        for cell in cells {
            let Some(here) = self.cell(cell).filter(|here| cell_walkable(here.1)) else {
                return false;
            };
            if last.is_some_and(|(before, there)| before != cell && !cells_join(there, here)) {
                return false;
            }
            last = Some((cell, here));
        }
        true
    }

    fn height(&self, at: DVec2) -> Option<f32> {
        let (cell, offset) = on_cells(at);
        let focus = ViewFocus {
            cell,
            offset,
            walk: None,
        };
        feet_height(self.0, &focus)
    }
}

/// The end of a trail of up to `length` cells that comes to `here` over open
/// ground, where `joins` says one can walk straight between two points: the
/// longest there is, and of those the one most nearly from behind a party
/// going `way`.
fn lie_behind(here: DVec2, way: DVec2, length: f64, joins: impl Fn(DVec2, DVec2) -> bool) -> DVec2 {
    let mut best = (0.0, here);
    // From straight behind, turning to either side.
    for turn in [0, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6, -6, 7, -7, 8] {
        let angle = f64::from(turn) * std::f64::consts::FRAC_PI_8;
        let out = DVec2::from_angle(angle).rotate(-way);
        let mut reach = 0.0;
        while reach < length && joins(here + out * reach, here + out * (reach + 1.0)) {
            reach += 1.0;
        }
        if reach > best.0 {
            best = (reach, here + out * reach);
        }
    }
    best.1
}

/// The animals the party leads, for it to go `mounted` or on foot: those that
/// can be ridden and are not.
fn led_by(world: &VarifWorld, mounted: bool) -> Vec<&Animal> {
    let people = world.company_here();
    let ridden = |animal: &&Animal| {
        let theirs = |&id: &PersonId| world.mount_of(id).is_some_and(|own| own == *animal);
        mounted && people.iter().chain(&world.player_id()).any(theirs)
    };
    world
        .party_mounts()
        .filter(|animal| !ridden(animal))
        .take(MOST_LED)
        .collect()
}

/// Someone on the trail.
#[derive(Clone, Copy, Debug)]
struct Member {
    id: PersonId,
    /// How far back along the trail, and to its right, they belong.
    slot: (f64, f64),
    /// How far they are from the trail there.
    aside: DVec2,
    at: DVec2,
    heading: f32,
    height: f32,
}

/// Everyone on their feet, from one frame to the next.
#[derive(Default)]
pub(crate) struct March {
    trail: Trail,
    minds: Vec<Mind>,
    /// Those on the trail, while the party goes [`FAST`].
    members: Vec<Member>,
    led: Vec<LedAt>,
    /// How the party moves, evened out, in cells a second.
    going: DVec2,
    /// Which way it went last.
    way: Option<DVec2>,
}

/// Where an animal that is led was last drawn, and which way it went.
struct LedAt {
    name: String,
    at: DVec2,
    way: DVec2,
}

impl March {
    /// The party is at `to` after so many `seconds`. How far it went.
    fn party_goes(&mut self, to: DVec2, seconds: f64) -> f64 {
        let from = self.trail.head().unwrap_or(to);
        let step = self.trail.go(to);
        if seconds > 0.0 {
            let share = 1.0 - (-seconds / PACE_SECONDS).exp();
            self.going += ((to - from) / seconds - self.going) * share;
        }
        if self.going.length() > 0.2 {
            // Nobody swings round the party when it only turns on the spot.
            let share = 1.0 - (-seconds / 1.5).exp();
            let last = self.way.unwrap_or(self.going.normalize());
            self.way = Some(last.lerp(self.going.normalize(), share).normalize_or(last));
        }
        step
    }

    fn is_fast(&self) -> bool {
        let falls_out = if self.members.is_empty() { 1.0 } else { 0.8 };
        self.going.length() > FAST * falls_out
    }

    fn mind_of(&mut self, id: PersonId, new: impl FnOnce() -> Mind) -> Mind {
        let known = self.minds.iter().position(|mind| mind.id == id);
        known.map_or_else(new, |index| self.minds.swap_remove(index))
    }

    /// Lets everyone in `people`, each with where the party is for them, live
    /// through `seconds`.
    fn live(&mut self, people: Vec<(Mind, DVec2)>, around: &Around, seconds: f64) {
        let others: Vec<Other> = { people.iter() }
            .map(|(mind, _)| Other {
                id: mind.id,
                at: mind.at,
                going: mind.going,
                free: mind.is_free(),
            })
            .collect();
        let way = self.way.unwrap_or(around.looks);
        let (trail, going) = (&self.trail, self.going);
        let joins = |a: DVec2, b: DVec2| around.joins(a, b);
        let sight = |from: DVec2, dice: &mut Dice| around.sight(from, dice);
        let lives = |(index, (mut mind, centre)): (usize, (Mind, DVec2))| {
            let others = [&others[..index], &others[index + 1..]].concat();
            let back = around.party.distance(centre);
            let after = |from: DVec2| {
                // The newest of the party's way that they can walk straight to.
                let steps = 0..=trail.length().max(back) as u32;
                let mut points = steps.map(|i| trail.at(back + f64::from(i)));
                points.find(|&at| joins(from, at)).unwrap_or(centre)
            };
            let scene = Scene {
                party: around.party,
                centre,
                going,
                way,
                looks: around.looks,
                talks_to: around.talks_to,
                danger: around.danger,
                mounted: around.mounted,
                others: &others,
                wagons: around.wagons,
                camp: around.camp.as_ref(),
                joins: &joins,
                sight: &sight,
                after: &after,
            };
            if !around.halted {
                mind.live(&scene, seconds);
            }
            mind
        };
        self.minds = people.into_iter().enumerate().map(lives).collect();
    }
}

/// What everyone on their feet has around them.
struct Around<'a> {
    footing: Footing<'a>,
    party: DVec2,
    looks: DVec2,
    talks_to: Option<PersonId>,
    /// The nearest beast that attacks, when it is near.
    danger: Option<DVec2>,
    /// Animals that do not.
    animals: Vec<DVec2>,
    mounted: bool,
    /// Those who do not fight keep still while others do.
    halted: bool,
    wagons: &'a [DVec2],
    camp: Option<Camp>,
    /// What stands in the camp.
    solid: Vec<WorldCell>,
}

impl Around<'_> {
    fn joins(&self, a: DVec2, b: DVec2) -> bool {
        let there = on_cells(b).0;
        let into = self.solid.contains(&there) && on_cells(a).0 != there;
        !into && self.footing.joins(a, b)
    }

    /// Something to look at near `from`: an animal in sight, or what grows
    /// or stands there, which one goes up to.
    fn sight(&self, from: DVec2, dice: &mut Dice) -> Option<(DVec2, bool)> {
        let near = |at: &&DVec2| at.distance(from) < WATCHED_FROM;
        let animals: Vec<DVec2> = self.animals.iter().filter(near).copied().collect();
        if let Some(&animal) = dice.pick(&animals) {
            return Some((animal, false));
        }
        (0..12).find_map(|_| {
            let turn = dice.between(0.0, std::f64::consts::TAU);
            let at = from + DVec2::from_angle(turn) * dice.between(1.0, 6.0);
            let cell = on_cells(at).0;
            let chunk = self.footing.0.streamer.chunk(cell.chunk())?;
            let (x, y) = cell.in_chunk();
            chunk.prop(x, y)?;
            Some((flat(cell, Vec2::ZERO), true))
        })
    }
}

/// The camp as those in it see it, and what stands in it.
fn camp_of(world: &VarifWorld) -> Option<(Camp, Vec<WorldCell>)> {
    let layout = world.camp.as_ref().filter(|_| world.camped)?;
    let middle = |cell: WorldCell| flat(cell, Vec2::ZERO);
    let fires: Vec<DVec2> = layout.fires.iter().map(|fire| middle(fire.at)).collect();
    let hearth = *fires.first()?;
    let chores = layout.beasts.iter().chain(&layout.bedrolls);
    let chores = chores.chain(layout.supplies.as_ref());
    let chores: Vec<DVec2> = chores.map(|&cell| middle(cell)).collect();
    let far = chores.iter().chain(&fires).map(|at| at.distance(hearth));
    let reach = far.fold(5.0, f64::max) + 2.0;
    let seats = world.camp_seats().into_iter();
    let seats = seats.map(|seat| (seat.person, middle(seat.at), middle(seat.fire)));
    let work = world.party_ids().into_iter();
    let work = work.filter_map(|id| Some((id, world.person(id)?.camp_job?)));
    let camp = Camp {
        seats: seats.collect(),
        chores,
        work: work.collect(),
        reach,
        late: !(5..21).contains(&world.hour),
        fires,
    };
    Some((camp, layout.solid().collect()))
}

/// Someone out on an errand, as they were last drawn.
#[derive(Clone, Copy, Debug)]
struct Runner {
    id: PersonId,
    /// How far they are from the errand's way: they set out from where they
    /// stood.
    aside: DVec2,
    at: DVec2,
    heading: f32,
}

/// Those out on errands, and the idle clock they go by, run smoothly between
/// its seconds.
#[derive(Default)]
pub(crate) struct Runners {
    clock: f64,
    all: Vec<Runner>,
}

impl Runners {
    /// Lets `seconds` pass, up to a second behind the world's clock.
    fn pass(&mut self, idle_clock: u64, seconds: f64) {
        let now = idle_clock as f64;
        self.clock = (self.clock + seconds).clamp(now - 1.0, now);
    }
}

fn way_length(way: &[WorldCell]) -> f64 {
    let points = way.iter().map(|&cell| flat(cell, Vec2::ZERO));
    let next = points.clone().skip(1);
    points.zip(next).map(|(a, b)| a.distance(b)).sum()
}

/// The point `share` of the way along `way`, from its start.
fn along(way: &[WorldCell], share: f64) -> DVec2 {
    let points: Vec<DVec2> = way.iter().map(|&cell| flat(cell, Vec2::ZERO)).collect();
    let mut left = way_length(way) * share;
    for pair in points.windows(2) {
        let step = pair[0].distance(pair[1]);
        if left < step {
            return pair[0].lerp(pair[1], left / step);
        }
        left -= step;
    }
    points.last().copied().unwrap_or_default()
}

/// Where the people of `errand` are at `clock`, but for their own places
/// beside one another, with the party at `party`. `None` out of sight.
fn on_errand(errand: &Errand, clock: f64, party: DVec2) -> Option<DVec2> {
    let plan = errand.plan.as_ref()?;
    let start = flat(*plan.way.first()?, Vec2::ZERO);
    match errand.whereabouts(clock) {
        ErrandLeg::Going(share) => Some(along(&plan.way, share.into())),
        ErrandLeg::There(seconds) if plan.beyond == 0 => {
            // To and fro at the end of the way, busy.
            let turn = f64::from(seconds) * std::f64::consts::TAU / BUSY_SECONDS;
            let back = BUSY_CELLS * 0.5 * (1.0 - turn.cos());
            let length = way_length(&plan.way).max(BUSY_CELLS);
            Some(along(&plan.way, 1.0 - back / length))
        }
        ErrandLeg::There(_) => None,
        ErrandLeg::Returning(left) => {
            // The party may have gone on since: they come the way they went,
            // but to where it is now.
            let left = f64::from(left);
            let behind = ((party - start) * left).clamp_length_max(NEAR_BY);
            Some(along(&plan.way, left) + (party - start) - behind)
        }
    }
}

/// Which of the company walk, in order, and who sits in which seat, for so
/// many `wagons`: the rest of the company before the `five`, and two of
/// those always walk.
fn seated(
    five: &[PersonId],
    rest: &[PersonId],
    wagons: u32,
) -> (Vec<PersonId>, Vec<PersonId>, Vec<PersonId>) {
    let seats = (wagons * PEOPLE_PER_WAGON) as usize;
    let (beside, others) = five.split_at(five.len().min(AT_THE_PLAYERS_SIDE));
    let mut sit: Vec<PersonId> = rest.iter().chain(others).copied().collect();
    let on_foot = sit.split_off(sit.len().min(seats));
    // Those of the five without a seat walk with the player, the others
    // behind the wagons.
    let (near, behind): (Vec<_>, Vec<_>) = on_foot.into_iter().partition(|id| others.contains(id));
    (beside.iter().copied().chain(near).collect(), behind, sit)
}

/// The company with the party: those who go with the player, and the others
/// who are there. Those in a fight in real time are drawn with it
/// ([`super::skirmish`]).
fn company_of(world: &VarifWorld) -> (Vec<PersonId>, Vec<PersonId>) {
    let player = world.player_id();
    let live = world.fight.as_ref().filter(|active| active.live.is_some());
    let fights = |id| live.is_some_and(|active| active.people.values().any(|&who| who == id));
    let mut five = world.going();
    five.retain(|id| Some(*id) != player && !fights(*id));
    let mut rest = world.company_here();
    rest.retain(|id| Some(*id) != player && !five.contains(id) && !fights(*id));
    rest.truncate(MOST_PEOPLE - five.len());
    (five, rest)
}

/// An animal or a wagon, counted from the head of the trail.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Train {
    /// Under one of the company, and its species.
    Horse(usize, &'static str),
    /// One that is led.
    Led(usize, &'static str),
    Ox(usize),
    Wagon(usize),
}

/// Works out where the company is, and draws its horses, wagons and oxen.
#[allow(clippy::too_many_arguments)]
pub(crate) fn move_the_company(
    mut commands: Commands,
    view: GroundView,
    holders: ViewHolders,
    lapse: Option<Res<super::time_lapse::TimeLapse>>,
    (game, rig): (Option<Res<GameWorld>>, Option<Res<CameraRig>>),
    mut meshes: ResMut<Assets<Mesh>>,
    (mut made, mut mounts): (Local<Option<Handle<Mesh>>>, Local<Mounts>),
    (mut march, mut runners): (Local<March>, Local<Runners>),
    time: Res<Time>,
    (mut travellers, bubble): (ResMut<Travellers>, Option<Res<ActiveBubble>>),
    models: Query<(&Townsperson, &Walker)>,
    mut train: Query<(Entity, &Train, &mut Transform)>,
) {
    let mut wanted: Vec<(Train, Transform)> = Vec::new();
    travellers.people.clear();
    travellers.player_rides = false;
    travellers.led.clear();
    let world = game.as_ref().map(|game| &game.0);
    let elsewhere = holders.strategy.is_some_and(|s| s.active)
        || holders.tactical.is_some_and(|view| view.engaged())
        || lapse.is_some_and(|lapse| lapse.is_moving());
    if world.is_none() {
        *march = March::default();
    }
    let seen = world.filter(|world| {
        let by_rounds = world.fight.is_some() && !world.fights_live();
        !elsewhere && !by_rounds && !world.is_held()
    });
    let standing = |id: PersonId| {
        let model = models.iter().find(|(who, _)| who.0 == id)?;
        let place = model.1.place();
        Some((flat(place.cell, place.offset), model.1.heading()))
    };
    if let (Some(world), Some(focus), Some(stream)) =
        (seen, view.focus.as_deref(), view.stream.as_deref())
    {
        runners.pass(world.idle_clock, time.delta_secs_f64());
        let party = flat(focus.cell, focus.offset);
        let run = Run {
            footing: Footing(stream),
            party,
            seconds: time.delta_secs_f64(),
        };
        travellers
            .people
            .extend(run.everyone(world, &mut runners, standing));
    }
    if let (Some(world), Some(focus), Some(stream), Some(origin)) = (
        seen,
        view.focus.as_deref(),
        view.stream.as_deref(),
        view.origin.as_deref(),
    ) {
        let footing = Footing(stream);
        let yaw = rig.map_or(0.0, |rig| f64::from(rig.yaw).to_radians());
        let looks = DVec2::new(yaw.sin(), -yaw.cos());
        let in_town = !world.away() && world.party_cell().is_some();
        let camp = camp_of(world);
        let in_camp = camp.is_some();
        let mounted = !in_town && !in_camp && world.travel_mode == TravelMode::Horse;
        let (five, rest) = company_of(world);
        let wagons = match world.ride {
            _ if in_town || in_camp => 0,
            Some(_) => world.company().people.div_ceil(PEOPLE_PER_WAGON),
            None => world.wagons_driven(),
        }
        .min(MOST_WAGONS);
        travellers.player_rides = mounted;
        let player = world.player_id();
        travellers.mount = player.map(|id| mount_kind(world, id));

        let (front, behind, sit) = seated(&five, &rest, wagons);
        let end_of_front = front
            .len()
            .checked_sub(1)
            .map_or(0.0, |i| slot(i, mounted).0);
        let first_wagon = end_of_front + WAGON_LENGTH;
        let end_of_train = match wagons {
            0 => end_of_front + 0.8,
            _ => first_wagon + WAGON_LENGTH * (f64::from(wagons) - 0.25),
        };
        let fronts = front
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, slot(i, mounted)));
        let behinds = behind.iter().enumerate().map(|(i, &id)| {
            let (back, aside) = slot(i, mounted);
            (id, (end_of_train + back, aside))
        });
        let slots: Vec<(PersonId, (f64, f64))> = fronts.chain(behinds).collect();
        let longest = slots.iter().map(|(_, slot)| slot.0);
        let last = longest.fold(end_of_train, f64::max);
        let led = if in_town || world.ride.is_some() {
            Vec::new()
        } else {
            led_by(world, mounted)
        };
        let length = last + LED_APART * led.len().div_ceil(2) as f64 + 2.0;

        // The wagons stand where the fight found them.
        let stands = march.trail.head().filter(|_| world.fights_live());
        let party = stands.unwrap_or(flat(focus.cell, focus.offset));
        let jumped = march
            .trail
            .head()
            .is_none_or(|head| head.distance(party) > JUMP);
        let ready = footing.height(party).is_some();
        if jumped && ready {
            let end = lie_behind(party, looks, length, |a, b| footing.joins(a, b));
            let steps = (end.distance(party) / POINT_EVERY).ceil().max(1.0);
            march.trail =
                Trail::through((0..=steps as u32).map(|i| end.lerp(party, f64::from(i) / steps)));
            (march.minds, march.members) = Default::default();
            march.led.clear();
            (march.going, march.way) = Default::default();
        }
        if ready || !jumped {
            let seconds = time.delta_secs_f64();
            let step = march.party_goes(party, seconds);
            march.trail.keep(length.max(LEFT_BEHIND) + 4.0);
            let fast = march.is_fast() && !in_camp;
            let seats = camp.iter().flat_map(|(camp, _)| camp.seats.iter());
            let seats: Vec<(PersonId, DVec2, DVec2)> = seats.copied().collect();
            let members: Vec<Member> = slots
                .iter()
                .map(|&(id, slot)| {
                    let last = march.members.iter().find(|m| m.id == id).copied();
                    let stood = march.minds.iter().find(|mind| mind.id == id);
                    let stood = stood.map(|mind| (mind.at, mind.heading as f32));
                    let from = |id| stood.or_else(|| standing(id));
                    march_on(&march.trail, (id, slot), last, step, &footing, from)
                })
                .collect();
            let mut people = Vec::new();
            for member in &members {
                let back = member.slot.0;
                let centre = if back > end_of_train && !in_camp {
                    march.trail.at(end_of_train + 1.0)
                } else {
                    party
                };
                let new = || {
                    let from = standing(member.id);
                    let from = from.filter(|(at, _)| at.distance(centre) < LEFT_BEHIND);
                    let (at, heading) = from.unwrap_or((member.at, member.heading));
                    let mut mind = Mind::new(member.id, at, heading.into());
                    let seat = seats.iter().find(|(who, ..)| *who == member.id);
                    if let (None, Some(&(_, seat, fire))) = (from, seat) {
                        mind.sat_down(seat, fire);
                    }
                    mind
                };
                let mut mind = march.mind_of(member.id, new);
                if mind.is_lost() || mind.at.distance(centre) > LEFT_BEHIND {
                    mind = Mind::new(member.id, member.at, member.heading.into());
                }
                if fast {
                    (mind.at, mind.heading) = (member.at, member.heading.into());
                    (mind.going, mind.seated) = (march.going, false);
                }
                people.push((mind, centre));
            }
            let wagons: Vec<DVec2> = (0..wagons)
                .map(|i| march.trail.at(first_wagon + WAGON_LENGTH * f64::from(i)))
                .collect();
            if fast {
                march.members.clone_from(&members);
                march.minds = people.into_iter().map(|(mind, _)| mind).collect();
            } else {
                march.members.clear();
                let bubble = bubble.as_deref().and_then(|bubble| bubble.0.as_ref());
                let near = bubble.iter().flat_map(|bubble| &bubble.mobs);
                let near = near.map(|creature| {
                    let attacks = mob(&creature.def).is_some_and(|def| def.hostile);
                    (attacks, flat(creature.cell, Vec2::ZERO))
                });
                let (beasts, animals): (Vec<_>, Vec<_>) = near.partition(|(attacks, _)| *attacks);
                let beasts = beasts.into_iter().map(|(_, at)| at);
                let danger = beasts
                    .filter(|at| at.distance(party) < DANGER_NEAR)
                    .min_by(|a, b| a.distance(party).total_cmp(&b.distance(party)));
                let (camp, solid) = camp.unzip();
                let around = Around {
                    footing: Footing(stream),
                    party,
                    looks,
                    talks_to: world.conversation,
                    danger,
                    animals: animals.into_iter().map(|(_, at)| at).collect(),
                    mounted,
                    halted: world.fights_live(),
                    wagons: &wagons,
                    camp,
                    solid: solid.unwrap_or_default(),
                };
                march.live(people, &around, seconds);
            }
            for (index, mind) in march.minds.iter().enumerate() {
                let at = on_cells(mind.at);
                let ground = footing.height(mind.at).or_else(|| {
                    let last = members.iter().find(|member| member.id == mind.id);
                    last.map(|member| member.height)
                });
                let ground = ground.unwrap_or(0.0);
                let kind = mount_kind(world, mind.id);
                let raised = match (mounted, mind.seated) {
                    (true, _) => saddle_of(kind),
                    (_, true) => -SEAT_DROP,
                    _ => 0.0,
                };
                let heading = mind.heading as f32;
                travellers.people.push(Place {
                    id: mind.id,
                    at,
                    heading,
                    height: ground + raised,
                    seated: mind.seated,
                });
                if mounted {
                    let foot = feet_position(&spot(at.0, at.1), ground, *origin);
                    let turned = facing_rotation(heading);
                    let horse = Transform::from_translation(foot).with_rotation(turned);
                    wanted.push((Train::Horse(index, kind), horse));
                }
            }
            let March {
                trail, led: led_at, ..
            } = &mut *march;
            let stood = std::mem::take(led_at);
            for (index, &animal) in led.iter().enumerate() {
                let back = last + LED_APART * (1.0 + (index / 2) as f64);
                let way = trail.way(back);
                let right = DVec2::new(-way.y, way.x);
                let side = if index.is_multiple_of(2) { -1.0 } else { 1.0 };
                let middle = trail.at(back);
                let beside = middle + right * side * LED_ASIDE;
                let behind = if footing.joins(middle, beside) {
                    beside
                } else {
                    middle
                };
                // It stands while the party is no farther off than it would
                // walk behind, so that the player can go up to it.
                let before = stood.iter().find(|led| led.name == animal.name);
                let (at, way) = match before {
                    Some(led) if led.at.distance(party) <= back + LED_APART => (led.at, led.way),
                    Some(led) => {
                        let nearer = 1.0 - (-3.0 * seconds).exp();
                        let at = led.at.lerp(behind, nearer);
                        (at, (behind - led.at).normalize_or(way))
                    }
                    None => (behind, way),
                };
                let Some(ground) = footing.height(at) else {
                    continue;
                };
                let name = animal.name.clone();
                led_at.push(LedAt { name, at, way });
                let at = on_cells(at);
                let foot = feet_position(&spot(at.0, at.1), ground, *origin);
                let turned = facing_rotation(heading_of(way));
                let kind = kind_of(&animal.mob);
                let stands = Transform::from_translation(foot).with_rotation(turned);
                wanted.push((Train::Led(index, kind), stands));
                travellers.led.push(Led {
                    name: animal.name.clone(),
                    kind,
                    at,
                });
            }
            let wagons = wagons.len();
            let mut sitters = sit.iter();
            for wagon in 0..wagons {
                let back = first_wagon + WAGON_LENGTH * wagon as f64;
                let there = back + 1.0 <= trail.length();
                let middle = trail.at(back);
                let Some(ground) = footing.height(middle).filter(|_| there) else {
                    continue;
                };
                let ahead = trail.at(back - TO_THE_OXEN);
                let way = (ahead - middle).normalize_or(trail.way(back));
                let right = DVec2::new(-way.y, way.x);
                let heading = heading_of(way);
                let standing = |at: DVec2, height: f32| {
                    let (cell, offset) = on_cells(at);
                    let foot = feet_position(&spot(cell, offset), height, *origin);
                    Transform::from_translation(foot).with_rotation(facing_rotation(heading))
                };
                wanted.push((Train::Wagon(wagon), standing(middle, ground)));
                for (i, side) in [-OX_ASIDE, OX_ASIDE].into_iter().enumerate() {
                    let at = ahead + right * side;
                    let height = footing.height(at).unwrap_or(ground);
                    wanted.push((Train::Ox(2 * wagon + i), standing(at, height)));
                }
                for (seat, &id) in sitters.by_ref().take(PEOPLE_PER_WAGON as usize).enumerate() {
                    let at = middle + seat_in_wagon(seat, way, right);
                    travellers.people.push(Place {
                        id,
                        at: on_cells(at),
                        heading,
                        height: ground + WAGON_SEAT,
                        seated: false,
                    });
                }
            }
        }
    }

    let (Some(ground), Some(material)) = (view.ground, view.material) else {
        return;
    };
    for (entity, thing, mut transform) in &mut train {
        match wanted.iter().position(|(other, _)| other == thing) {
            Some(index) => {
                transform.set_if_neq(wanted.swap_remove(index).1);
            }
            None => commands.entity(entity).despawn(),
        }
    }
    for (thing, transform) in wanted {
        let mut beast = |kind| mounts.mesh(kind, &ground.palette, &mut meshes);
        let (mesh, index) = match thing {
            Train::Horse(index, kind) => (beast(kind), index),
            Train::Led(index, kind) => (beast(kind), 50 + index),
            Train::Ox(index) => (beast(HORSE), 60 + index),
            Train::Wagon(index) => {
                let new = || meshes.add(open_wagon_mesh(&ground.palette));
                (made.get_or_insert_with(new).clone(), 80 + index)
            }
        };
        commands.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(material.0.clone()),
            transform,
            // From the top of the creatures' own, which they seldom reach.
            SurfaceObjectId(PERSON_ID_BASE - 1 - index as u16),
            thing,
            Name::new("Company's train"),
        ));
    }
}

/// What moves those on errands this frame.
struct Run<'a> {
    footing: Footing<'a>,
    party: DVec2,
    seconds: f64,
}

impl Run<'_> {
    /// Moves everyone who is out, and says where those in sight are.
    fn everyone(
        &self,
        world: &VarifWorld,
        runners: &mut Runners,
        standing: impl Fn(PersonId) -> Option<(DVec2, f32)>,
    ) -> Vec<Place> {
        let mut places = Vec::new();
        let last = std::mem::take(&mut runners.all);
        for errand in &world.errands {
            let Some(point) = on_errand(errand, runners.clock, self.party) else {
                continue;
            };
            for (index, &id) in errand.people.iter().enumerate() {
                // Each to their own side of the way.
                let side = DVec2::from_angle(index as f64 * 2.4) * 0.3 * (index as f64).sqrt();
                let point = point + side;
                let before = last.iter().find(|runner| runner.id == id);
                let (mut aside, was, heading) = match (before, standing(id)) {
                    (Some(runner), _) => {
                        // From what they were busy with they turn back
                        // where they are.
                        let jump = runner.at - runner.aside - point;
                        let turns = (1.0..NEAR_BY).contains(&jump.length());
                        let aside = runner.aside + if turns { jump } else { DVec2::ZERO };
                        (aside, runner.at, runner.heading)
                    }
                    (None, Some((at, heading))) if at.distance(point) < NEAR_BY => {
                        (at - point, at, heading)
                    }
                    _ => (DVec2::ZERO, point, 0.0),
                };
                aside *= (-self.seconds).exp();
                let at = point + aside;
                let gone = at - was;
                let turned = gone.length() > 0.004;
                let heading = if turned { heading_of(gone) } else { heading };
                runners.all.push(Runner {
                    id,
                    aside,
                    at,
                    heading,
                });
                if let Some(height) = self.footing.height(at) {
                    places.push(Place {
                        id,
                        at: on_cells(at),
                        heading,
                        height,
                        seated: false,
                    });
                }
            }
        }
        places
    }
}

/// Where the `seat`th sits, from the middle of a wagon going `way`, in cells:
/// two abreast, from the front.
fn seat_in_wagon(seat: usize, way: DVec2, right: DVec2) -> DVec2 {
    let side = if seat.is_multiple_of(2) { -0.36 } else { 0.36 };
    let along = 1.35 - 0.54 * (seat / 2) as f64;
    (way * along + right * side) / f64::from(CELL_METRES)
}

fn heading_of(way: DVec2) -> f32 {
    way.x.atan2(-way.y) as f32
}

/// Moves one of the company on after the party has gone `step` cells: along
/// the trail, and nearer to their own side of it. Someone new to their place
/// sets out from where they were, or from where their model is `standing`.
fn march_on(
    trail: &Trail,
    (id, slot): (PersonId, (f64, f64)),
    last: Option<Member>,
    step: f64,
    footing: &Footing,
    standing: impl Fn(PersonId) -> Option<(DVec2, f32)>,
) -> Member {
    let base = trail.at(slot.0);
    let way = trail.way(slot.0);
    let side = DVec2::new(-way.y, way.x) * slot.1;
    // Past the end of the trail they wait round it, each to a side.
    let room = |side: DVec2| footing.joins(base, base + side);
    let side = [side, side * 0.5]
        .into_iter()
        .find(|&side| room(side))
        .unwrap_or(side * 0.15);
    let from = match last {
        Some(last) => Some((last.at, last.heading)),
        None => standing(id),
    };
    let from = from.filter(|(at, _)| at.distance(base) < 2.0 * NEAR_BY + slot.0);
    let (mut aside, before) = match (last, from) {
        (Some(last), _) if last.slot == slot => (last.aside, Some((last.at, last.heading))),
        (_, Some((at, heading))) => (at - base, Some((at, heading))),
        _ => (side, None),
    };
    aside += (side - aside) * (1.0 - (-step / SETTLES_IN).exp());
    let at = base + aside;
    let gone = before.map_or(DVec2::ZERO, |(before, _)| at - before);
    let heading = match before {
        // Too small a move to turn for.
        Some((_, heading)) if gone.length() < 0.004 => heading,
        Some(_) => heading_of(gone),
        None => heading_of(way),
    };
    let height = footing.height(at).or(last.map(|last| last.height));
    Member {
        id,
        slot,
        aside,
        at,
        heading,
        height: height.unwrap_or(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn east(cells: f64) -> DVec2 {
        DVec2::new(cells, 0.0)
    }

    /// Everyone is as far back along the way as they were, however fast the
    /// party goes, and stops when it stops.
    #[test]
    fn a_trail_is_followed_at_any_pace() {
        for step in [0.03, 0.4, 7.0] {
            let mut trail = Trail::through([east(-10.0), east(0.0)]);
            let mut gone = 0.0;
            while gone < 30.0 {
                gone += step;
                trail.go(east(gone));
                trail.keep(12.0);
                for back in [0.0, 0.35, 2.6, 10.0] {
                    let at = trail.at(back);
                    assert!((at.x - (gone - back)).abs() < 1e-9, "{step}: {at}");
                }
                assert!(trail.length() >= 10.0);
            }
            let there = trail.at(2.6);
            trail.go(east(gone));
            assert_eq!(trail.at(2.6), there);
            assert!(trail.points.len() < 80, "{}", trail.points.len());
        }
    }

    #[test]
    fn a_trail_goes_round_the_corner_the_party_went_round() {
        let mut trail = Trail::through([east(-5.0), east(0.0)]);
        for i in 1..=8 {
            trail.go(DVec2::new(0.0, f64::from(i) * 0.25));
        }
        assert!(trail.at(1.0).distance(DVec2::new(0.0, 1.0)) < 1e-9);
        assert!(trail.at(3.0).distance(east(-1.0)) < 1e-9);
        assert!(trail.way(4.0).distance(DVec2::X) < 1e-9);
        assert_eq!(trail.at(100.0), east(-5.0), "no farther than its end");
    }

    #[test]
    fn a_new_trail_lies_behind_the_party_or_where_there_is_room() {
        let open = |_: DVec2, _: DVec2| true;
        let end = lie_behind(DVec2::ZERO, DVec2::X, 6.0, open);
        assert!(end.distance(east(-6.0)) < 1e-9, "{end}");
        // A wall close behind: it lies along it or to the front.
        let walled = |_: DVec2, to: DVec2| to.x > -1.5;
        let end = lie_behind(DVec2::ZERO, DVec2::X, 6.0, walled);
        assert!((end.length() - 6.0).abs() < 1e-9 && end.x > -1.5, "{end}");
        let shut = |_: DVec2, _: DVec2| false;
        assert_eq!(lie_behind(DVec2::ZERO, DVec2::X, 6.0, shut), DVec2::ZERO);
    }

    #[test]
    fn the_five_keep_clear_of_the_player_and_of_each_other() {
        for mounted in [false, true] {
            let places: Vec<DVec2> = (0..5)
                .map(|i| slot(i, mounted))
                .map(|(back, aside)| DVec2::new(aside, back))
                .collect();
            for (i, a) in places.iter().enumerate() {
                assert!(a.length() * f64::from(CELL_METRES) > 1.5, "{a}");
                for b in &places[..i] {
                    assert!(a.distance(*b) * f64::from(CELL_METRES) > 1.5, "{a} {b}");
                }
            }
        }
    }

    /// They run out, are gone or busy for a while, and come back to where
    /// the party has gone meanwhile.
    #[test]
    fn an_errand_is_seen_to_go_and_to_come_back() {
        let cells = |xs: [i32; 3]| xs.map(|x| WorldCell::new(x, 0)).to_vec();
        let mut errand = Errand {
            people: vec![PersonId(1)],
            task: varif_core::Task::Forage,
            left_at: 100,
            set_out: 0,
            done: 30,
            in_sight: None,
            plan: Some(varif_core::ErrandPlan {
                way: cells([0, 4, 10]),
                ..Default::default()
            }),
        };
        let party = DVec2::new(0.0, 6.0);
        let at = |errand: &Errand, clock: f64| on_errand(errand, clock, party);
        assert_eq!(at(&errand, 100.0), Some(DVec2::ZERO));
        let out = at(&errand, 102.0).unwrap();
        assert!(out.distance(east(5.0)) < 1e-3, "{out}");
        // Busy about the end of the way, for as long as it takes.
        for clock in 104..400 {
            let busy = at(&errand, clock.into()).unwrap();
            assert!(busy.distance(east(8.5)) < 1.51, "{busy}");
        }
        errand.in_sight = Some(900);
        assert!(at(&errand, 900.0).unwrap().distance(east(10.0)) < 1e-3);
        assert!(at(&errand, 904.0).unwrap().distance(party) < 1e-3);
        // However far the party is by then, they run in close by.
        let far = DVec2::new(0.0, 4000.0);
        let seen = on_errand(&errand, 900.0, far).unwrap();
        assert!(seen.distance(far) < 20.0, "{seen}");
        errand.in_sight = None;
        errand.plan.as_mut().unwrap().beyond = 30;
        assert_eq!(at(&errand, 200.0), None);
        errand.plan = None;
        assert_eq!(at(&errand, 100.0), None);
        // The clock runs on between its seconds, but not past them.
        let mut runners = Runners::default();
        runners.pass(50, 0.1);
        assert_eq!(runners.clock, 49.0);
        runners.pass(50, 0.25);
        assert_eq!(runners.clock, 49.25);
        runners.pass(50, 3.0);
        assert_eq!(runners.clock, 50.0);
    }

    /// Those who aren't of the five have the first claim to a seat.
    #[test]
    fn seats_go_to_the_rest_first_and_then_to_the_five() {
        let ids = |ids: std::ops::Range<u32>| ids.map(PersonId).collect::<Vec<_>>();
        let (five, rest) = (ids(1..6), ids(6..9));
        assert_eq!(
            seated(&five, &rest, 0),
            (five.clone(), rest.clone(), vec![])
        );
        let (walk, behind, sit) = seated(&five, &rest, 1);
        assert_eq!((walk, behind), (ids(1..3), vec![]));
        assert_eq!(sit, [ids(6..9), ids(3..6)].concat());
        let many = ids(6..20);
        let (walk, behind, sit) = seated(&five, &many, 1);
        assert_eq!((walk, behind, sit), (five, ids(18..20), ids(6..18)));
    }

    #[test]
    fn the_seats_of_a_wagon_are_in_it() {
        for seat in 0..PEOPLE_PER_WAGON as usize {
            let at = seat_in_wagon(seat, DVec2::NEG_Y, DVec2::X) * f64::from(CELL_METRES);
            assert!(at.x.abs() < 0.75 && at.y.abs() < 1.65, "{seat}: {at}");
        }
    }
}
