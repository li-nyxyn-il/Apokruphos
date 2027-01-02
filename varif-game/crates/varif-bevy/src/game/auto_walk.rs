//! The party walks its planned way by itself, step by step on the ground
//! (Casimir, 30 Dec 2026): to the place or the point picked on the map, as
//! fast as the player likes, up to ten times a walk.
//!
//! - **The same walk.** Its steps are the free walk's own
//!   ([`FreeWalk::stride`]), so each pays the game time of the ground it
//!   covers, tires the party and may meet something. How fast it goes by
//!   changes none of that, only how long the player watches.
//! - **The way** is a [`Trail`]. On a road it keeps to the road's line. Off
//!   it, it makes for the furthest cell of the next [`Stretch`](varif_core::Stretch)
//!   that it can see its way to, so it goes straight where it can and round
//!   what stands in the way.
//! - **What stops it.** The player's own walking keys, a fight, a talk,
//!   something met on the road, a stalker first noticed, a refused order (too
//!   tired to go on), good ground for a camp before dark, and coming there.
//!   While the map or a page is open, or the player looks at the stars, it
//!   waits.
//! - **The view** turns with the way. If the player looks aside, it stays
//!   turned that much from it.

use std::collections::BTreeMap;

use bevy::prelude::*;
use varif_core::chunk::{cells_join, ROAD, STAMP};
use varif_core::{
    Bubble, Chunk, ChunkCoord, Command, CommandError, PlaceId, Trail, TravelMode,
    World as VarifWorld, WorldCell, WorldGen,
};

use super::camp_plan::CampPlan;
use super::commands::CommandRefused;
use super::level::{
    gait, price, send, wading, FreeWalk, LevelAction, LevelState, NEAREST_NOTE,
    WALK_CELLS_PER_SECOND,
};
use super::marks::SelectedPin;
use super::mode::Mode;
use super::travel::{
    stop_before_dark, DuskHalt, HudNote, SelectedPlace, TravelProblem, DUSK_NOTE, LONGEST_ORDER,
};
use super::world_res::WorldGeneration;
use crate::render::view3d::ground::TerrainStream;
use crate::render::view3d::rig::CameraRig;
use crate::render::view3d::stargaze::Stargaze;
use crate::settings::Settings;
use crate::View;

/// What the HUD says when the way is barred. PLACEHOLDER words.
pub const NO_WAY_ON_NOTE: &str = "There is no way on from here.";

/// How far ahead on a road the party makes for, in cells, furthest first: the
/// first it can reach by the road alone.
const ROAD_LOOKS: [i64; 7] = [16, 10, 6, 4, 3, 2, 1];

/// How many cells of a stretch are looked at for one in plain sight.
const SIGHT: usize = 24;

/// How few cells of a stretch are left when the next is looked for: more than
/// the party walks in one frame.
const RUNNING_OUT: usize = 12;

/// How much room the party keeps from what it walks past, in cells.
const ROOM: f32 = 0.3;

/// How near a mark is reached, in cells.
const THERE: f32 = 0.05;

/// How often a step may be refused before the walk gives up, with no headway
/// between.
const REFUSALS: u32 = 4;

/// How long the walk may stay on one cell with nothing to wait for, in
/// seconds.
const STANDS: f32 = 1.5;

/// How fast the view turns with the way: the share of the turn left after a
/// second is e to the minus this. PLACEHOLDER.
const TURNING: f32 = 2.0;

/// Where the party is walking to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    Place(PlaceId),
    Point(WorldCell),
}

impl Goal {
    /// What is picked on the map.
    pub fn picked(world: &VarifWorld, place: &SelectedPlace, pin: &SelectedPin) -> Option<Goal> {
        let point = pin.cell(world).map(Goal::Point);
        point.or(place.0.map(Goal::Place))
    }
}

/// The walk under way, if the party is on one.
#[derive(Resource, Debug, Default)]
pub struct AutoWalk {
    going: Option<Going>,
    moving: bool,
}

impl AutoWalk {
    /// Whether the party is walking its way, or waiting to walk on.
    pub fn is_on(&self) -> bool {
        self.going.is_some()
    }

    /// Whether it walked this frame.
    pub fn is_moving(&self) -> bool {
        self.moving
    }

    pub fn stop(&mut self) {
        *self = AutoWalk::default();
    }

    /// Sets out for `goal` from where the party stands in the world
    /// `generation`, or says why it can't.
    pub fn set_out(
        &mut self,
        world: &VarifWorld,
        gen: &WorldGen,
        goal: Goal,
        generation: u32,
    ) -> Result<(), String> {
        let refused = |error: CommandError| Err(format!("Refused: {error}."));
        if world.camped {
            return refused(CommandError::StillCamped);
        }
        if world.ride.is_some() {
            return refused(CommandError::InCaravan);
        }
        if world.travel_mode == TravelMode::Caravan {
            return refused(CommandError::NotOnFoot);
        }
        let there = !world.away() && goal == Goal::Place(world.party_at);
        if there {
            return Err(TravelProblem::AlreadyThere.note().to_string());
        }
        let (trail, none) = match goal {
            Goal::Place(place) => (
                Trail::to_place(world, gen, place),
                TravelProblem::NoWay.note(),
            ),
            Goal::Point(cell) => (Trail::to_point(world, gen, cell), NEAREST_NOTE),
        };
        let trail = trail.ok_or_else(|| none.to_string())?;
        self.going = Some(Going::new(goal, generation, trail));
        Ok(())
    }
}

/// How far a walk has come.
#[derive(Debug)]
struct Going {
    goal: Goal,
    /// The world it is in.
    generation: u32,
    trail: Trail,
    /// How far along the trail the party is, in half cells.
    along: i64,
    /// The cells to walk off the road, how far through them the party is, and
    /// how far along the trail they lead.
    cells: Vec<WorldCell>,
    at: usize,
    leads: i64,
    /// Where the party makes for now: a cell, and where in it.
    mark: Option<(WorldCell, Vec2)>,
    /// Cells that a step was refused to.
    shun: Vec<WorldCell>,
    refusals: u32,
    /// The furthest along the trail it has been.
    furthest: i64,
    /// The cell it last stood on, and for how long.
    stood: Option<WorldCell>,
    still: f32,
    /// Whether a stalker was noticed when last looked. `None` until the
    /// first look, so that one the player knows of doesn't stop a new walk.
    stalked: Option<bool>,
    /// The party has yet to come to the last good ground before dark.
    light: bool,
    /// The hour and the road the ground before dark was last looked for in.
    looked: Option<(u64, PlaceId)>,
    turn: Option<Turn>,
}

/// How the view turns with the way, in degrees from north.
#[derive(Clone, Copy, Debug)]
struct Turn {
    /// The way the party goes, eased.
    heading: f32,
    /// How far the view is turned from it, and whether that is left to go.
    aside: f32,
    eases: bool,
    /// The heading the view was last given.
    given: f32,
}

/// The turn from `a` to `b`, the short way round.
fn turn_to(a: f32, b: f32) -> f32 {
    (b - a + 180.0).rem_euclid(360.0) - 180.0
}

/// From `(a, at)` to `(b, to)`, in cells.
fn between((a, at): (WorldCell, Vec2), (b, to): (WorldCell, Vec2)) -> Vec2 {
    Vec2::new((b.x - a.x) as f32, (b.y - a.y) as f32) + to - at
}

/// What the ground is like at a cell: its height and flags.
type Look<'a> = &'a dyn Fn(WorldCell) -> Option<(i16, u8)>;

/// Whether the straight line `way` from `offset` in `from` crosses only cells
/// that can be stepped between, and only the road's own with `by_road`. It
/// never goes in or out of a town, which only a gate does.
fn is_clear(look: Look, from: WorldCell, offset: Vec2, way: Vec2, by_road: bool) -> bool {
    let (mut cell, Some(mut here)) = (from, look(from)) else {
        return false;
    };
    // How much of the line is walked at each edge it crosses, first and after.
    let first = |at: f32, way: f32| match way == 0.0 {
        true => f32::INFINITY,
        false => (0.5 * way.signum() - at) / way,
    };
    let mut next = Vec2::new(first(offset.x, way.x), first(offset.y, way.y));
    let each = way.abs().recip();
    while next.min_element() < 1.0 {
        let to = if next.x < next.y {
            next.x += each.x;
            cell.offset(way.x.signum() as i32, 0)
        } else {
            next.y += each.y;
            cell.offset(0, way.y.signum() as i32)
        };
        let Some(there) = look(to) else {
            return false;
        };
        // Whatever it stands in, the party can step out of.
        let stands = cell == from;
        let joins = cells_join(here, there) || stands && look_out(here, there);
        let gate = (here.1 ^ there.1) & STAMP != 0;
        if !joins || gate || by_road && there.1 & ROAD == 0 {
            return false;
        }
        (cell, here) = (to, there);
    }
    true
}

/// Whether a party that stands in a tree's cell can step out to `there`.
fn look_out((height, flags): (i16, u8), there: (i16, u8)) -> bool {
    cells_join((height, flags & !varif_core::chunk::BLOCKED), there)
}

impl Going {
    fn new(goal: Goal, generation: u32, trail: Trail) -> Going {
        Going {
            goal,
            generation,
            trail,
            along: 0,
            cells: Vec::new(),
            at: 0,
            leads: 0,
            mark: None,
            shun: Vec::new(),
            refusals: 0,
            furthest: 0,
            stood: None,
            still: 0.0,
            stalked: None,
            light: true,
            looked: None,
            turn: None,
        }
    }

    /// The point `along` half cells along the trail.
    fn spot(&self, along: i64) -> (WorldCell, Vec2) {
        let (cell, (x, y)) = self.trail.spot(along);
        (cell, Vec2::new(x as f32, y as f32) / 1024.0)
    }

    /// Takes in where the party stands now, and that a step to `held` was
    /// refused. False when that has happened too often.
    fn catch_up(&mut self, party: WorldCell, held: Option<WorldCell>) -> bool {
        self.along = self.trail.along(party, self.along);
        if self.along > self.furthest + 8 {
            self.furthest = self.along;
            self.refusals = 0;
        }
        if let Some(held) = held.filter(|held| self.shun.last() != Some(held)) {
            self.shun.push(held);
            self.refusals += 1;
            self.cells.clear();
        }
        self.mark = None;
        self.refusals < REFUSALS
    }

    /// Looks for the next cells to walk when these run out. False when nothing
    /// leads on and there are none left.
    fn look_ahead(&mut self, bubble: &Bubble, gen: &WorldGen) -> bool {
        let party = bubble.party;
        let on = self.cells[self.at.min(self.cells.len())..]
            .iter()
            .position(|&cell| cell == party);
        match on {
            Some(on) => self.at += on,
            None if self.sees(bubble, party).is_none() => self.cells.clear(),
            None => {}
        }
        let left = self.cells.len().saturating_sub(self.at + 1);
        let ends = self.leads >= self.trail.length();
        if left > RUNNING_OUT || left > 0 && ends {
            return true;
        }
        let from = if left > 0 { self.leads } else { self.along };
        // Ground further off than the bubble, made as it is asked for.
        let mut further: BTreeMap<ChunkCoord, Chunk> = BTreeMap::new();
        let ground = |cell: WorldCell| {
            bubble.cell(cell).or_else(|| {
                let coord = cell.chunk();
                let chunk = further.entry(coord).or_insert_with(|| gen.chunk(coord));
                let (x, y) = cell.in_chunk();
                Some((chunk.height(x, y), chunk.flags(x, y)))
            })
        };
        if let Some(next) = self.trail.next_stretch(ground, party, from, &self.shun) {
            self.cells = next.cells;
            self.leads = next.along;
            self.at = 0;
            return true;
        }
        left > 0
    }

    /// The furthest cell of the stretch in plain sight of the middle of
    /// `from`.
    fn sees(&self, bubble: &Bubble, from: WorldCell) -> Option<WorldCell> {
        self.in_sight(&|cell| bubble.cell(cell), from, Vec2::ZERO)
    }

    fn in_sight(&self, look: Look, from: WorldCell, offset: Vec2) -> Option<WorldCell> {
        let ahead = self.cells.get(self.at + 1..)?;
        let near = &ahead[..ahead.len().min(SIGHT)];
        near.iter().rev().copied().find(|&cell| {
            let way = between((from, offset), (cell, Vec2::ZERO));
            let beside = way.perp().normalize_or_zero() * ROOM;
            [way, way + beside, way - beside]
                .into_iter()
                .all(|way| is_clear(look, from, offset, way, false))
        })
    }

    /// Where on the road the party makes for, when the trail runs along one
    /// under its feet.
    fn by_road(&self, look: Look, from: WorldCell, offset: Vec2) -> Option<(WorldCell, Vec2)> {
        let on_road = |cell| look(cell).is_some_and(|(_, flags)| flags & ROAD != 0);
        if !on_road(from) || self.refusals > 0 {
            return None;
        }
        // The party's walk moves on within a frame, and `along` with it.
        let along = self.trail.along(from, self.along);
        ROAD_LOOKS.iter().find_map(|&cells| {
            let ahead = (along + 2 * cells).min(self.trail.length());
            let spot = self.spot(ahead);
            let way = between((from, offset), spot);
            // `along` is where the cell is, and the party may be further on.
            let onward = between(self.spot(ahead - 1), spot);
            (way.length() > THERE
                && way.dot(onward) > 0.0
                && on_road(spot.0)
                && is_clear(look, from, offset, way, true))
            .then_some(spot)
        })
    }

    /// The way to where the party makes for next from `offset` in `from`.
    fn steer(&mut self, look: Look, from: WorldCell, offset: Vec2) -> Option<Vec2> {
        let to = |mark: (WorldCell, Vec2)| between((from, offset), mark);
        if let Some(mark) = self.mark {
            if to(mark).length() > THERE {
                return Some(to(mark));
            }
        }
        if let Some(on) = self.cells.iter().skip(self.at).position(|&c| c == from) {
            self.at += on;
        }
        self.mark = self.by_road(look, from, offset).or_else(|| {
            // Where nothing is in plain sight, the next cell always is: the
            // stretch can be walked cell by cell.
            let next = self.cells.get(self.at + 1).copied();
            let beside = next
                .filter(|next| next.x.abs_diff(from.x) <= 1)
                .filter(|next| next.y.abs_diff(from.y) <= 1);
            let cell = self.in_sight(look, from, offset).or(beside)?;
            Some((cell, Vec2::ZERO))
        });
        self.mark.map(to)
    }

    /// Whether the party has come to the good ground it should stop at before
    /// dark.
    fn dusk_falls(&mut self, world: &VarifWorld, gen: &WorldGen, dusk: &mut DuskHalt) -> bool {
        let now = world.world_time();
        if dusk.reached(now) {
            return std::mem::take(&mut self.light);
        }
        self.light = true;
        if let Some(journey) = world.journey {
            let hour = world.absolute_minute() / 60;
            if self.looked != Some((hour, journey.to)) {
                self.looked = Some((hour, journey.to));
                let order = Command::Travel {
                    to: journey.to,
                    time: LONGEST_ORDER,
                };
                stop_before_dark(world, Some(gen), order, dusk);
            }
        }
        false
    }

    /// Turns the view with the way, `seconds` on.
    fn turn_the_view(&mut self, rig: &mut CameraRig, party: (WorldCell, Vec2), seconds: f32) {
        let Some(mark) = self.mark else {
            return;
        };
        let way = between(party, mark);
        if way.length() < 1.0 {
            return;
        }
        let goes = way.x.atan2(-way.y).to_degrees();
        let turn = self.turn.get_or_insert(Turn {
            heading: goes,
            aside: turn_to(goes, rig.yaw),
            eases: true,
            given: rig.yaw,
        });
        let left = (-TURNING * seconds).exp();
        turn.heading += turn_to(turn.heading, goes) * (1.0 - left);
        if rig.yaw != turn.given {
            // The player looks where they like.
            turn.aside += turn_to(turn.given, rig.yaw);
            turn.eases = false;
        }
        if turn.eases {
            turn.aside *= left;
        }
        let yaw = (turn.heading + turn.aside).rem_euclid(360.0);
        if (turn_to(rig.yaw, yaw)).abs() > 0.01 {
            rig.yaw = yaw;
        }
        turn.given = rig.yaw;
    }
}

/// What the walk takes from the player: what is picked on the map and how
/// fast to go.
type Wishes<'w> = (
    Option<Res<'w, SelectedPlace>>,
    Option<ResMut<'w, SelectedPin>>,
    Option<Res<'w, Settings>>,
);

/// Walks the party on along its way.
#[allow(clippy::too_many_arguments)]
pub(super) fn walk_the_way(
    state: LevelState,
    generation: Res<WorldGeneration>,
    time: Res<Time>,
    (mut auto, mut walk): (ResMut<AutoWalk>, ResMut<FreeWalk>),
    (selected, mut pin, settings): Wishes,
    (plan, gaze): (Option<Res<CampPlan>>, Option<Res<Stargaze>>),
    (stream, rig): (Option<Res<TerrainStream>>, Option<ResMut<CameraRig>>),
    (mut note, dusk): (Option<ResMut<HudNote>>, Option<ResMut<DuskHalt>>),
    mut refused: MessageReader<CommandRefused>,
    mut level_actions: MessageWriter<LevelAction>,
) {
    let refused = refused.read().count() > 0;
    if !auto.is_on() {
        return;
    }
    let mut going = auto.going.take();
    auto.moving = false;
    let LevelState {
        view,
        mode,
        game,
        queue,
        bubble,
        ground,
        map_open,
        pages,
    } = state;
    let world = &game.0;
    let Some(on) = going.as_mut() else {
        return;
    };
    let mut say = |words: &str| {
        if let Some(note) = note.as_mut() {
            note.0 = Some(words.to_string());
        }
    };

    // What ends it. The party has stopped, and what it says stays.
    let mode = mode.as_deref().map(State::get);
    let card = queue.as_deref().is_some_and(|q| q.0.card().is_some());
    let busy = queue.as_deref().is_some_and(|q| q.0.busy());
    let (Some(ground), Some(active)) = (ground.as_deref(), bubble.0.as_ref()) else {
        return;
    };
    let ended = view.as_deref() != Some(&View::ThreeD)
        || matches!(mode, Some(Mode::Title | Mode::Editor))
        || on.generation != generation.0
        || ground.generation != generation.0
        || world.camped
        || world.fight.is_some()
        || world.conversation.is_some()
        || world.pylgrym_dead()
        || card
        || refused
        || walk.way.is_some()
        || plan.is_some_and(|plan| plan.is_showing());
    let arrived = !world.away() && on.goal == Goal::Place(world.party_at);
    if ended || arrived {
        return;
    }

    // The player changed their mind on the map.
    let picked = selected
        .as_deref()
        .zip(pin.as_deref())
        .map(|(place, pin)| Goal::picked(world, place, pin));
    match picked {
        Some(None) => return,
        Some(Some(goal)) if goal != on.goal => {
            if let Err(why) = auto.set_out(world, &ground.gen, goal, generation.0) {
                say(&why);
            }
            return;
        }
        _ => {}
    }

    // What it waits for.
    let waits = busy
        || map_open.is_some_and(|open| open.0)
        || pages.any()
        || gaze.is_some_and(|gaze| gaze.is_open());
    if waits {
        auto.going = going;
        return;
    }

    let stalked = active.stalker(world).is_some();
    if on.stalked.replace(stalked) == Some(false) && stalked {
        return;
    }
    if let Some(mut dusk) = dusk {
        if on.dusk_falls(world, &ground.gen, &mut dusk) {
            say(DUSK_NOTE);
            return;
        }
    }

    let party = active.party;
    let look = |cell: WorldCell| active.cell(cell);
    let end = on.trail.end();
    let near_end = |on: &Going| on.trail.length() - on.along <= 2 * 16;
    if !on.catch_up(party, walk.held_by()) {
        say(NO_WAY_ON_NOTE);
        return;
    }
    let by_road = on.by_road(&look, party, walk.offset).is_some();
    if by_road {
        on.cells.clear();
    }
    let leads_on = by_road || on.look_ahead(active, &ground.gen);
    let at_a_point = matches!(on.goal, Goal::Point(_));
    if at_a_point && (party == end || !leads_on && near_end(on)) {
        if on.trail.short || party != end {
            say(NEAREST_NOTE);
        }
        if let Some(pin) = pin.as_mut() {
            pin.0 = None;
        }
        return;
    }
    if !leads_on {
        say(NO_WAY_ON_NOTE);
        return;
    }

    // Never faster than the ground can be drawn.
    let pace = settings.as_deref().copied().unwrap_or_default().walk_pace();
    let rate = WALK_CELLS_PER_SECOND * gait(&game.0) * wading(&game.0, &bubble, walk.offset);
    let far = rate * pace as f32 * time.delta_secs();
    let from = walk.offset;
    if let (Some(way), Some(stream)) = (on.steer(&look, party, from), stream) {
        let ahead = from + way.clamp_length_max(far + 4.0);
        let next = party.offset(ahead.x.round() as i32, ahead.y.round() as i32);
        let drawn = |cell: WorldCell| stream.streamer.neighbourhood(cell.chunk()).is_some();
        if drawn(party) && !drawn(next) {
            auto.going = going;
            return;
        }
    }
    let steps = walk.stride(
        far,
        |cell, offset| on.steer(&look, cell, offset),
        price(&bubble, Some(ground)),
    );
    let way = on.mark.map(|mark| between((party, from), mark));
    walk.way = way.and_then(Vec2::try_normalize);
    if let Some(mut rig) = rig {
        on.turn_the_view(&mut rig, (party, from), time.delta_secs());
    }
    let moves = !steps.is_empty() || walk.offset != from;
    on.still = if on.stood == Some(party) {
        on.still + time.delta_secs()
    } else {
        0.0
    };
    on.stood = Some(party);
    if on.still > STANDS {
        say(NO_WAY_ON_NOTE);
        return;
    }
    send(steps, &mut level_actions);
    auto.moving = moves;
    auto.going = going;
}
