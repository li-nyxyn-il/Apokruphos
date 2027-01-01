//! Switching levels (Pixel Vista roadmap step 66, old step 38): dropping in
//! from the strategy view into the core's active [`Bubble`] around the party,
//! walking freely on the generated ground ([`FreeWalk`]), and leaving it to
//! travel.
//!
//! Looking at the map does not leave the ground: the player holds it
//! ([`MapOpen`], [`crate::render::view3d::strategy::HeldMap`]) and the bubble
//! stays. Only travelling does, and the party stands on the ground again, map
//! still in hand, as soon as the leg is over.
//!
//! All world mutations stay in `GameSet::Command` here (D11): the 3D view
//! only reads [`ActiveBubble`] and [`GameWorld`].

use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use varif_core::taming::Wild;
use varif_core::{
    back_to_the_road, travel_across, travel_toward, Bubble, BubbleError, Crossed, Event, PlaceId,
    TravelMode, World as VarifWorld, WorldCell, WorldGen,
};

use super::camp_plan::CampPlan;
use super::commands::{apply_commands, CommandRefused, CoreEvent};
use super::marks::SelectedPin;
use super::mode::Mode;
use super::playback::PlaybackQueue;
use super::skirmish::Skirmish;
use super::travel::{
    perform_actions, HudAction, HudNote, MapOpen, OpenPages, SelectedPlace, Watching, LONGEST_ORDER,
};
use super::world_res::{GameWorld, WorldGeneration};
use super::GameSet;
use crate::render::view3d::ground::built_in_ground;
use crate::render::view3d::rig::CameraRig;
use crate::render::view3d::stargaze::Stargaze;
use crate::settings::Settings;
use crate::View;

/// Walking speed on the generated ground with the keyboard, in cells per
/// second (3 cells/s = 6 m/s, matching spec §2.3).
/// PLACEHOLDER.
pub const WALK_CELLS_PER_SECOND: f32 = 3.0;

/// How many times as fast as a walk the party goes: twice when it rides, as
/// on the road ([`TravelMode::pace`]). PLACEHOLDER.
pub(super) fn gait(world: &VarifWorld) -> f32 {
    if world.away() && world.travel_mode == TravelMode::Horse {
        2.0
    } else {
        1.0
    }
}

/// The generated world (`WorldGen`) for the active [`WorldGeneration`], shared
/// between [`LevelPlugin`] (for [`Bubble`] drop-in / stepping / pull-out) and
/// the 3D ground renderer so it is built once per world.
#[derive(Resource, Clone)]
pub struct WorldGround {
    pub gen: Arc<WorldGen>,
    pub generation: u32,
}

/// The active 3 × 3 chunk core bubble when the player has dropped in from the
/// strategy view, or `None` while the party travels or there is no ground
/// where it is.
#[derive(Resource, Default, Clone, Debug)]
pub struct ActiveBubble(pub Option<Bubble>);

impl ActiveBubble {
    /// True while the player is dropped into the 3D ground.
    pub fn is_dropped_in(&self) -> bool {
        self.0.is_some()
    }

    /// The party's current cell in the bubble, if dropped in.
    pub fn party_cell(&self) -> Option<WorldCell> {
        self.0.as_ref().map(|b| b.party)
    }
}

/// Requests to switch between the strategy level and the dropped-in ground,
/// or to walk on the ground while dropped in.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelAction {
    /// Drop in from the strategy view at the party's current position.
    DropIn,
    /// Leave the ground for the strategy view because the party has travelled
    /// on: the bubble no longer says where it is. It drops in again once the
    /// leg is over.
    LeaveGround,
    /// Travel from where the party stands, on a road or off it, by the
    /// quickest way to `PlaceId` ([`travel_toward`]).
    TakeRoad(PlaceId),
    /// Go across country to a point, whether a road leads there or not
    /// ([`travel_across`]).
    CrossTo(WorldCell),
    /// Go from open country to the road on the way to `PlaceId`, and no
    /// further ([`back_to_the_road`]).
    FindRoad(PlaceId),
    /// Set out from the party's current town along the shaped road to `PlaceId`.
    SetOut(PlaceId),
    /// Step the party to an adjacent [`WorldCell`] in the active bubble.
    Step(WorldCell),
    /// Step as [`LevelAction::Step`] does, paying this many quarter-seconds
    /// off the road ([`Bubble::step_paying`]): the free walk's step.
    StepPaying(WorldCell, u32),
    /// Hunt the nearest animal the party can see ([`Bubble::hunt`]).
    Hunt,
    /// Gather what stands on this cell, or fill the flasks there
    /// ([`Bubble::gather`]).
    Gather(WorldCell),
    /// Hold out food to this wild animal ([`Bubble::tame`]).
    Tame(Wild),
    /// Cut up the carcass with this id ([`Bubble::harvest`]).
    Harvest(u32),
}

/// The creature nearest the party that may be hunted, however far off:
/// [`Bubble::hunt`] refuses one out of sight.
fn nearest_game(bubble: &Bubble) -> Option<(varif_core::MobUid, i64)> {
    let far = |cell: WorldCell| {
        let (x, y) = (cell.x - bubble.party.x, cell.y - bubble.party.y);
        i64::from(x).pow(2) + i64::from(y).pow(2)
    };
    let game = bubble
        .mobs
        .iter()
        .filter(|m| varif_core::mob(&m.def).is_some_and(|def| def.huntable()));
    game.map(|m| (m.uid, far(m.cell)))
        .min_by_key(|&(uid, far)| (far, uid))
}

/// True when [`Bubble::drop_in`] can succeed for `world` on `gen` without
/// blocking on conversation or combat. A fight that can be fought on the
/// ground is what it is dropped in for.
pub fn can_drop_in(world: &VarifWorld, gen: &WorldGen) -> bool {
    let fighting = world.fight.is_some() && !world.may_fight_here();
    if world.conversation.is_some() || fighting {
        return false;
    }
    if world.off_road.is_some() {
        return true;
    }
    if let Some(journey) = world.journey {
        let key = |id: PlaceId| world.place(id).map(|p| p.key.as_str()).unwrap_or("");
        return gen.roads.line(key(journey.from), key(journey.to)).is_some();
    }
    let Some(place) = world.place(world.party_at) else {
        return false;
    };
    if place.grid.is_some() {
        return world.party_cell().is_some();
    }
    gen.roads
        .lines
        .iter()
        .any(|line| line.from == place.key || line.to == place.key)
}

/// The way `(forward, right)` keyboard input walks with the camera heading
/// `yaw_degrees` (clockwise from north), as a unit vector in cells with x
/// east and y south: any heading, not only the four along the grid. `None`
/// when no key is held or the keys cancel out.
pub fn walk_direction(forward: f32, right: f32, yaw_degrees: f32) -> Option<Vec2> {
    let (sin, cos) = yaw_degrees.to_radians().sin_cos();
    // Forward is (sin, -cos); right is (cos, sin).
    let way = Vec2::new(forward * sin + right * cos, -forward * cos + right * sin);
    way.try_normalize()
}

/// How far from its cell's centre the party may stand when the step out
/// is refused, in cells: just short of the edge.
pub const FREE_WALK_EDGE: f32 = 0.45;

/// How far back from a refused edge the party must walk, in cells from the
/// centre, before that cell is tried again.
pub const FREE_WALK_BACK_OFF: f32 = 0.35;

/// Free walking on the ground: where the party stands inside its cell.
///
/// The core still keeps the party on whole cells and walks it there by
/// [`Bubble::step`], so the clock, encounters and saves see what they saw
/// before. The view keeps the rest: an offset from the cell's centre that
/// moves smoothly in any direction, and a step sent to the core each time
/// the offset crosses into a next-door cell. A refused step holds the party
/// against that edge and lets it slide along it; that cell is not tried
/// again until the party moves on or walks back from the edge. In a fight by
/// rounds the offset snaps back to the centre, so those stay on the grid; in
/// one in real time the player walks on ([`super::skirmish`]).
#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub struct FreeWalk {
    /// The cell the offset is measured in.
    pub cell: Option<WorldCell>,
    /// From the cell's centre, in cells, x east and y south; each in
    /// `[-0.5, 0.5]`.
    pub offset: Vec2,
    /// The way the player is walking this frame, as a unit vector in cells,
    /// or `None` when standing. The party faces this way, whatever its
    /// place does at a cell's edge or along a wall.
    pub way: Option<Vec2>,
    /// How far the party has walked since its last step, in cells.
    walked: f32,
    /// Game time walked and not yet paid, in quarter-seconds: what rounding
    /// each step's cost to whole quarters left over.
    owed: f32,
    /// The steps sent and not yet seen, in order.
    pending: Vec<Pending>,
    /// The cell the last refused step went to.
    blocked: Option<WorldCell>,
}

/// A step [`FreeWalk`] sent to the core: the cell, and how the walk stands in
/// it once it is taken, up to the edge that the step after it crosses.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pending {
    to: WorldCell,
    offset: Vec2,
    owed: f32,
    walked: f32,
}

/// The most the walk moves at once in [`FreeWalk::stride`], in cells.
const STRIDE: f32 = 0.25;

impl FreeWalk {
    /// Catches up with the party's cell after the core has had the steps:
    /// taken, refused from one of them on, or the party moved some other way.
    pub fn settle(&mut self, party: WorldCell) {
        let pending = std::mem::take(&mut self.pending);
        // How many of the steps it took.
        let taken = match pending.iter().rposition(|step| step.to == party) {
            Some(last) => last + 1,
            None if self.cell == Some(party) => 0,
            None => {
                *self = FreeWalk {
                    cell: Some(party),
                    ..default()
                };
                return;
            }
        };
        if let Some(step) = taken.checked_sub(1).map(|last| pending[last]) {
            self.cell = Some(step.to);
            self.offset = step.offset;
            self.owed = step.owed;
            self.walked = step.walked;
            self.blocked = None;
        }
        if let Some(refused) = pending.get(taken) {
            if refused.to.x != party.x {
                self.offset.x = self.offset.x.clamp(-FREE_WALK_EDGE, FREE_WALK_EDGE);
            }
            if refused.to.y != party.y {
                self.offset.y = self.offset.y.clamp(-FREE_WALK_EDGE, FREE_WALK_EDGE);
            }
            self.blocked = Some(refused.to);
        }
    }

    /// Moves by `motion` cells. When the party crosses into a next-door
    /// cell, gives that cell and what the step pays in quarter-seconds: the
    /// distance walked since the last step at the pace of the cell entered,
    /// from `cost`, its price for one whole cell ([`Bubble::step_cost`]).
    /// So a diagonal pays its straight length, not the two cells it
    /// crosses. Call [`FreeWalk::settle`] first.
    pub fn advance(
        &mut self,
        motion: Vec2,
        cost: impl Fn(WorldCell) -> Option<u32>,
    ) -> Option<(WorldCell, Option<u32>)> {
        let here = self.cell?;
        let before = self.offset;
        let next = before + motion;
        if let Some(blocked) = self.blocked {
            let way = Vec2::new((blocked.x - here.x) as f32, (blocked.y - here.y) as f32);
            if next.dot(way) < FREE_WALK_BACK_OFF {
                self.blocked = None;
            }
        }
        self.offset = next.clamp(Vec2::splat(-0.5), Vec2::splat(0.5));
        let over = next.abs() - Vec2::splat(0.5);
        let mut ways = [
            (over.x, IVec2::new(next.x.signum() as i32, 0)),
            (over.y, IVec2::new(0, next.y.signum() as i32)),
        ];
        if over.y > over.x {
            ways.swap(0, 1);
        }
        let Some((_, way)) = ways
            .into_iter()
            .find(|&(over, way)| over > 0.0 && Some(here.offset(way.x, way.y)) != self.blocked)
        else {
            self.walked += (self.offset - before).length();
            return None;
        };
        self.walked += motion.length();
        let to = here.offset(way.x, way.y);
        let (quarters, owed) = match cost(to) {
            Some(whole) => {
                let due = whole as f32 * self.walked + self.owed;
                let paid = due.round().max(0.0);
                (Some(paid as u32), due - paid)
            }
            None => (None, 0.0),
        };
        self.pending = vec![Pending {
            to,
            offset: (next - way.as_vec2()).clamp(Vec2::splat(-0.5), Vec2::splat(0.5)),
            owed,
            walked: 0.0,
        }];
        Some((to, quarters))
    }

    /// Walks `far` cells, over as many cell edges as that crosses, and gives
    /// the steps for the core as [`FreeWalk::advance`] does. `steer` says
    /// where to from a cell and an offset in it, as the way there in cells,
    /// or `None` to stand.
    ///
    /// The walk goes on as if every step were taken. [`FreeWalk::settle`]
    /// puts it back to the last one that was.
    pub fn stride(
        &mut self,
        far: f32,
        mut steer: impl FnMut(WorldCell, Vec2) -> Option<Vec2>,
        cost: impl Fn(WorldCell) -> Option<u32>,
    ) -> Vec<(WorldCell, Option<u32>)> {
        let mut ahead = self.clone();
        ahead.pending.clear();
        let mut steps = Vec::new();
        let mut pending: Vec<Pending> = Vec::new();
        let mut left = far;
        while left > 1e-4 {
            let Some((way, there)) = ahead
                .cell
                .and_then(|cell| steer(cell, ahead.offset))
                .and_then(|way| Some((way.try_normalize()?, way.length())))
            else {
                break;
            };
            // Over one edge at a time, in the order they come.
            let edge = |at: f32, way: f32| match way == 0.0 {
                true => f32::INFINITY,
                false => ((0.5 * way.signum() - at) / way).max(0.0) + 1e-3,
            };
            let next = edge(ahead.offset.x, way.x).min(edge(ahead.offset.y, way.y));
            let on = left.min(there).min(STRIDE).min(next);
            left -= on;
            let step = ahead.advance(way * on, &cost);
            // What the steps before this one lead to, if this one is refused.
            match pending.last_mut() {
                Some(last) => {
                    last.offset = ahead.offset;
                    last.owed = ahead.owed;
                    last.walked = ahead.walked;
                }
                None => {
                    *self = FreeWalk {
                        way: self.way,
                        ..ahead.clone()
                    }
                }
            }
            if let Some(step) = step {
                steps.push(step);
                pending.push(ahead.pending[0]);
                ahead.settle(step.0);
            }
        }
        self.pending = pending;
        steps
    }

    /// The cell that the last step was refused to, while the party still
    /// stands against it.
    pub fn held_by(&self) -> Option<WorldCell> {
        self.blocked
    }

    /// The offset in `party`'s cell that a step just taken there leads to,
    /// on the frame before [`FreeWalk::settle`] moves the walk there.
    pub fn stepping_to(&self, party: WorldCell) -> Option<Vec2> {
        self.pending
            .iter()
            .rfind(|step| step.to == party)
            .map(|step| step.offset)
    }

    /// Back to the cell's centre, as a fight wants.
    pub fn centre(&mut self) {
        self.offset = Vec2::ZERO;
        self.pending.clear();
    }
}

/// What the HUD says when the party has come as near as it can to a point
/// nobody can stand on. PLACEHOLDER words.
pub const NEAREST_NOTE: &str = "This is as near as you can come.";

/// Manages [`WorldGround`], [`ActiveBubble`], and [`LevelAction`]s.
pub struct LevelPlugin;

impl Plugin for LevelPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ActiveBubble>()
            .init_resource::<super::save::SavePath>()
            .init_resource::<super::save::PendingGround>()
            .init_resource::<super::save::Autosaves>()
            .add_message::<super::save::SaveAction>()
            .init_resource::<FreeWalk>()
            .init_resource::<super::skirmish::Skirmish>()
            .init_resource::<super::auto_walk::AutoWalk>()
            .add_message::<LevelAction>()
            .add_systems(
                Startup,
                super::save::keep_the_fresh_world.run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                super::save::remember_the_world
                    .in_set(GameSet::Command)
                    .after(super::commands::load_worlds)
                    .before(apply_commands)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                super::save::read_save_keys
                    .in_set(GameSet::Input)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                super::save::run_save_actions
                    .in_set(GameSet::Command)
                    .before(super::commands::load_worlds)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                (
                    super::skirmish::read_hands,
                    super::skirmish::hold_the_lock,
                    read_level_keys,
                )
                    .chain()
                    .in_set(GameSet::Input)
                    .before(perform_actions)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                super::auto_walk::walk_the_way
                    .in_set(GameSet::Input)
                    .after(read_level_keys)
                    .before(perform_actions)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                (ensure_world_ground, apply_level_actions, give_road_biomes)
                    .chain()
                    .in_set(GameSet::Command)
                    .after(apply_commands)
                    .before(super::clock::pump_clock)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                (
                    live_on_the_ground,
                    place_people_on_the_ground,
                    run_errands,
                    super::skirmish::start_on_the_ground,
                    super::skirmish::fight_on,
                    super::save::autosave,
                )
                    .chain()
                    .in_set(GameSet::Command)
                    .after(super::clock::pump_clock)
                    .run_if(resource_exists::<GameWorld>),
            );
    }
}

/// While the clock runs in real time, the creatures around a party that is
/// dropped in live through the seconds it moved, and may come at the party
/// ([`Bubble::pass_time`]). A step pays its own time in [`Bubble::step`].
fn live_on_the_ground(
    seconds: Option<ResMut<super::clock::GroundSeconds>>,
    ground: Option<Res<WorldGround>>,
    mut bubble: ResMut<ActiveBubble>,
    mut game: ResMut<GameWorld>,
    mut events: MessageWriter<CoreEvent>,
    mut refused: MessageWriter<CommandRefused>,
) {
    let Some(mut seconds) = seconds.filter(|s| s.0 > 0) else {
        return;
    };
    let quarters = std::mem::take(&mut seconds.0).saturating_mul(4);
    let (Some(ground), true) = (ground, bubble.is_dropped_in()) else {
        return;
    };
    let Some(active) = bubble.0.as_mut() else {
        return;
    };
    match active.pass_time(&mut game.0, &ground.gen, quarters) {
        Ok(began) => {
            events.write_batch(began.into_iter().map(CoreEvent));
        }
        Err(BubbleError::Refused(error)) => {
            refused.write(CommandRefused(error));
        }
        Err(_) => {}
    }
}

/// Puts the people round a party that is dropped in where they are now,
/// each second they idle through ([`varif_core::idle`]).
fn place_people_on_the_ground(
    game: Res<GameWorld>,
    ground: Option<Res<WorldGround>>,
    mut bubble: ResMut<ActiveBubble>,
    mut placed: Local<Option<u64>>,
) {
    if !bubble.is_dropped_in() || *placed == Some(game.0.idle_clock) {
        return;
    }
    if let (Some(ground), Some(active)) = (ground, bubble.0.as_mut()) {
        active.place_people(&game.0, &ground.gen);
        *placed = Some(game.0.idle_clock);
    }
}

/// Asks the ground what those who were just sent out will find
/// ([`varif_core::errands`]), and lets those who are done come up to a party
/// that stands still.
fn run_errands(
    ground: Option<Res<WorldGround>>,
    queue: Option<Res<PlaybackQueue>>,
    mut bubble: ResMut<ActiveBubble>,
    mut game: ResMut<GameWorld>,
    mut events: MessageWriter<CoreEvent>,
) {
    if game.0.errands.is_empty() || queue.is_some_and(|queue| queue.0.busy()) {
        return;
    }
    if let (Some(ground), Some(active)) = (ground, bubble.0.as_ref()) {
        let unplanned = game.0.errands.iter().filter(|errand| errand.plan.is_none());
        let leaders: Vec<_> = unplanned.map(|errand| errand.people[0]).collect();
        for leader in leaders {
            if let Some(plan) = active.plan_errand(&game.0, &ground.gen, leader) {
                let planned = game
                    .0
                    .apply(varif_core::Command::PlanErrand { leader, plan });
                events.write_batch(planned.unwrap_or_default().into_iter().map(CoreEvent));
            }
        }
    }
    if game.0.errands_due() {
        let back = game.0.apply(varif_core::Command::MeetErrands);
        events.write_batch(back.unwrap_or_default().into_iter().map(CoreEvent));
        // What they hunted down is not there any more.
        if let Some(active) = bubble.0.as_mut() {
            active.drop_the_cleared(&game.0);
        }
    }
}

/// Where the game stands, as [`read_level_keys`] reads it.
#[derive(SystemParam)]
pub(super) struct LevelState<'w> {
    pub view: Option<Res<'w, View>>,
    pub mode: Option<Res<'w, State<Mode>>>,
    pub game: Res<'w, GameWorld>,
    pub queue: Option<Res<'w, PlaybackQueue>>,
    pub bubble: Res<'w, ActiveBubble>,
    pub ground: Option<Res<'w, WorldGround>>,
    pub map_open: Option<Res<'w, MapOpen>>,
    pub pages: OpenPages<'w>,
}

/// Reads level-switching and ground-walking keys in `View::ThreeD`:
/// - `M`: take out the map or put it away, or drop in where there is only the
///   map (`HudAction::ToggleMap`). `Esc` puts a held map away too.
/// - `H` (while dropped in): hunt the nearest animal in sight, or some of a great herd
///   ([`LevelAction::Hunt`]).
/// - `Space`: skip playback (`HudAction::Skip`) while playback is busy without a card.
/// - `WASD` / arrows (while dropped in): walk freely along the camera heading
///   ([`FreeWalk`]), sending the core a step at each cell crossed. While a
///   camp's outline shows, they shift it instead ([`CampPlan`]). With Shift the
///   party goes at the pace the player has set ([`Settings::walk_pace`]).
/// - `R`: walk the way to what is picked on the map, or stop
///   ([`HudAction::AutoWalk`]). `-` and `=` set the pace.
#[allow(clippy::too_many_arguments)]
fn read_level_keys(
    state: LevelState,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    time: Res<Time>,
    (rig, gaze): (Option<Res<CameraRig>>, Option<Res<Stargaze>>),
    (mut walk, plan): (ResMut<FreeWalk>, Option<ResMut<CampPlan>>),
    (settings, skirmish): (Option<Res<Settings>>, Option<Res<Skirmish>>),
    mut hud_actions: MessageWriter<HudAction>,
    mut level_actions: MessageWriter<LevelAction>,
) {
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
    if view.as_deref() != Some(&View::ThreeD) {
        return;
    }
    let Some(keys) = keys.as_deref() else {
        return;
    };
    let mode_val = mode.as_deref().map(|m| *m.get());
    walk.way = None;
    if matches!(mode_val, Some(Mode::Title | Mode::Editor)) {
        return;
    }
    if let Some(party) = bubble.party_cell() {
        walk.settle(party);
    }
    let sprint = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if let Some(pace) = super::skirmish::pace(&game.0, skirmish.as_deref(), sprint) {
        let yaw = rig.as_deref().map_or(0.0, |r| r.yaw);
        if let Some(way) = way_pressed(keys, yaw).filter(|_| pace > 0.0 && !pages.any()) {
            let far = WALK_CELLS_PER_SECOND * pace * time.delta_secs();
            walk.way = Some(way);
            // The fight's own clock runs, so the steps cost nothing.
            let steps = walk.stride(far, |_, _| Some(way * far), |_| Some(0));
            send(steps, &mut level_actions);
        }
        return;
    }
    if game.0.fight.is_some() && walk.offset != Vec2::ZERO {
        walk.centre();
    }
    let busy = queue.as_deref().is_some_and(|q| q.0.busy());
    let card_open = queue.as_deref().is_some_and(|q| q.0.card().is_some());
    let talking = game.0.conversation.is_some() || game.0.fight.is_some() || game.0.pylgrym_dead();

    if busy && !card_open && keys.just_pressed(KeyCode::Space) {
        hud_actions.write(HudAction::Skip);
        return;
    }
    if card_open || talking {
        return;
    }

    // On the way too: the map and the world take turns.
    if keys.just_pressed(KeyCode::KeyM) {
        hud_actions.write(HudAction::ToggleMap);
        return;
    }
    if busy {
        return;
    }
    if bubble.is_dropped_in() && keys.just_pressed(KeyCode::KeyR) && !pages.any() {
        hud_actions.write(HudAction::AutoWalk);
        return;
    }

    // A party reading the map stands still: the walking keys pan it. An open page has Esc.
    if bubble.is_dropped_in() && map_open.is_some_and(|open| open.0) {
        if keys.just_pressed(KeyCode::Escape) && !pages.any() {
            hud_actions.write(HudAction::ToggleMap);
        }
        return;
    }

    // A party looking up at the stars stands still.
    if !bubble.is_dropped_in() || gaze.is_some_and(|gaze| gaze.is_open()) {
        return;
    }

    if keys.just_pressed(KeyCode::KeyX) {
        hud_actions.write(HudAction::Sight);
        return;
    }

    if keys.just_pressed(KeyCode::KeyH) {
        level_actions.write(LevelAction::Hunt);
        return;
    }

    if keys.any_just_pressed([KeyCode::Minus, KeyCode::NumpadSubtract]) {
        hud_actions.write(HudAction::SlowerWalk);
    }
    if keys.any_just_pressed([KeyCode::Equal, KeyCode::NumpadAdd]) {
        hud_actions.write(HudAction::FasterWalk);
    }

    let yaw = rig.as_deref().map_or(0.0, |r| r.yaw);
    let Some(way) = way_pressed(keys, yaw) else {
        return;
    };
    let pace = settings.as_deref().copied().unwrap_or_default().walk_pace();
    let rate = WALK_CELLS_PER_SECOND * gait(&game.0) * if sprint { pace as f32 } else { 1.0 };
    let far = rate * time.delta_secs();
    if let Some(mut plan) = plan.filter(|plan| plan.is_showing()) {
        plan.shift(way * far);
        return;
    }
    walk.way = Some(way);
    let steps = walk.stride(
        far,
        |_, _| Some(way * far),
        price(&bubble, ground.as_deref()),
    );
    send(steps, &mut level_actions);
}

/// Which way WASD or the arrows walk with the camera heading `yaw`.
pub(crate) fn way_pressed(keys: &ButtonInput<KeyCode>, yaw: f32) -> Option<Vec2> {
    let forward = f32::from(
        i8::from(keys.any_pressed([KeyCode::KeyW, KeyCode::ArrowUp]))
            - i8::from(keys.any_pressed([KeyCode::KeyS, KeyCode::ArrowDown])),
    );
    let right = f32::from(
        i8::from(keys.any_pressed([KeyCode::KeyD, KeyCode::ArrowRight]))
            - i8::from(keys.any_pressed([KeyCode::KeyA, KeyCode::ArrowLeft])),
    );
    walk_direction(forward, right, yaw)
}

/// What a step onto a cell of the bubble costs ([`Bubble::step_cost`]).
pub(super) fn price<'a>(
    bubble: &'a ActiveBubble,
    ground: Option<&'a WorldGround>,
) -> impl Fn(WorldCell) -> Option<u32> + 'a {
    let known = bubble.0.as_ref().zip(ground);
    move |cell| known.and_then(|(bubble, ground)| bubble.step_cost(&ground.gen, cell))
}

/// Asks for the steps of a walk.
pub(super) fn send(
    steps: Vec<(WorldCell, Option<u32>)>,
    level_actions: &mut MessageWriter<LevelAction>,
) {
    level_actions.write_batch(steps.into_iter().map(|(to, quarters)| match quarters {
        Some(quarters) => LevelAction::StepPaying(to, quarters),
        None => LevelAction::Step(to),
    }));
}

/// Ensures [`WorldGround`] exists for the active [`WorldGeneration`] whenever
/// `View::ThreeD` is running or a [`LevelAction`] is queued.
fn ensure_world_ground(
    mut commands: Commands,
    view: Option<Res<View>>,
    game: Res<GameWorld>,
    generation: Res<WorldGeneration>,
    ground: Option<Res<WorldGround>>,
    actions: MessageReader<LevelAction>,
) {
    let needed = view.as_deref() == Some(&View::ThreeD) || !actions.is_empty();
    if !needed {
        return;
    }
    if ground.is_some_and(|g| g.generation == generation.0) {
        return;
    }
    commands.insert_resource(WorldGround {
        gen: Arc::new(built_in_ground(game.0.game_seed())),
        generation: generation.0,
    });
}

/// Gives the world each drawn road's biomes, the leaguestones' cells and the biome map from the
/// generated ground, for the encounter tables on and off the road
/// ([`varif_core::encounter`]), whenever the world has none (a new or
/// loaded world: they are not saved).
fn give_road_biomes(ground: Option<Res<WorldGround>>, mut game: ResMut<GameWorld>) {
    if let (Some(ground), true) = (ground, game.0.road_biomes.is_empty()) {
        game.0
            .set_road_biomes(varif_core::encounter::road_biome_profiles(&ground.gen));
        game.0.set_stones(ground.gen.stones());
        game.0
            .set_field_biomes(varif_core::encounter::FieldBiomes::of(&ground.gen.maps));
    }
}

/// What [`apply_level_actions`] reads: the view, the mode, which world it
/// is and its ground, the travel being played back and where it is going.
#[derive(SystemParam)]
struct LevelReads<'w> {
    view: Option<Res<'w, View>>,
    mode: Option<Res<'w, State<Mode>>>,
    generation: Res<'w, WorldGeneration>,
    ground: Option<Res<'w, WorldGround>>,
    queue: Option<Res<'w, PlaybackQueue>>,
    selected: Option<Res<'w, SelectedPlace>>,
}

/// What [`apply_level_actions`] changes: the world, the bubble, the map,
/// the HUD's note and a loaded save's ground waiting to go back.
#[derive(SystemParam)]
struct LevelWrites<'w> {
    game: ResMut<'w, GameWorld>,
    bubble: ResMut<'w, ActiveBubble>,
    map_open: Option<ResMut<'w, MapOpen>>,
    note: Option<ResMut<'w, HudNote>>,
    pin: Option<ResMut<'w, SelectedPin>>,
    watching: Option<ResMut<'w, Watching>>,
    pending: ResMut<'w, super::save::PendingGround>,
}

/// What the world said to a level action: its events, or its refusal.
#[derive(SystemParam)]
struct LevelOutcome<'w> {
    events: MessageWriter<'w, CoreEvent>,
    refused: MessageWriter<'w, CommandRefused>,
}

/// Applies [`LevelAction`]s to [`ActiveBubble`] and [`GameWorld`], and keeps
/// [`ActiveBubble`] consistent with world loads, title exits, and camping: a
/// party that pitches camp on the ground stays there, at its own fire.
fn apply_level_actions(
    reads: LevelReads,
    writes: LevelWrites,
    mut actions: MessageReader<LevelAction>,
    outcome: LevelOutcome,
    mut seen_generation: Local<Option<u32>>,
    mut auto_dropped_for_mode: Local<bool>,
    // The second: the party left the ground to travel, and has yet to stand
    // on it again.
    // The third: it came to the point it was going to across country.
    (mut was_camped, mut travelling, mut reached): (
        Local<bool>,
        Local<bool>,
        Local<Option<Crossed>>,
    ),
) {
    let LevelReads {
        view,
        mode,
        generation,
        ground,
        queue,
        selected,
    } = reads;
    let LevelWrites {
        mut game,
        mut bubble,
        mut map_open,
        mut note,
        mut pin,
        mut watching,
        mut pending,
    } = writes;
    let LevelOutcome {
        mut events,
        mut refused,
    } = outcome;
    let current_gen = generation.0;
    if *seen_generation != Some(current_gen) {
        *seen_generation = Some(current_gen);
        bubble.0 = None;
        *auto_dropped_for_mode = false;
        *was_camped = game.0.camped;
        *travelling = false;
        *reached = None;
    }

    // A loaded save's bubble (step 70), once the loaded world's ground is
    // built: the party stands where it stood when it was saved. A save loaded
    // from the title waits until the title is left, which pulls a party out.
    let on_title = mode.as_deref().is_some_and(|m| *m.get() == Mode::Title);
    let ready = ground
        .as_deref()
        .filter(|g| g.generation == current_gen && !on_title);
    if let Some(ground) = ready {
        if let Some(save) = pending.0.take() {
            match save.restore(&ground.gen) {
                Ok((_, restored, edited)) => {
                    bubble.0 = restored;
                    *auto_dropped_for_mode = true;
                    if let Some(open) = map_open.as_mut() {
                        open.set_if_neq(MapOpen(false));
                    }
                    if let (Some(text), Some(note)) = (edited, note.as_mut()) {
                        note.0 = Some(text);
                    }
                }
                Err(error) => {
                    if let Some(note) = note.as_mut() {
                        note.0 = Some(format!("The save's ground could not be restored: {error}."));
                    }
                }
            }
        }
    }

    // Pitching a camp puts the player at their seat in it, and packing up
    // puts the party back where it halted.
    let pitched_or_packed = std::mem::replace(&mut *was_camped, game.0.camped) != game.0.camped;
    if let (true, Some(active), Some(ground)) = (pitched_or_packed, bubble.0.as_mut(), ready) {
        if let Ok(there) = Bubble::drop_in(&game.0, &ground.gen) {
            *active = there;
        }
    }

    // Pull out automatically if the party entered the title/editor.
    let mode_val = mode.as_deref().map(|m| *m.get());
    if matches!(mode_val, Some(Mode::Title | Mode::Editor)) {
        if bubble.0.is_some() {
            bubble.0 = None;
        }
        if matches!(mode_val, Some(Mode::Title)) {
            *auto_dropped_for_mode = false;
        }
        *travelling = false;
    }

    // In 3D view, automatically drop into a town with a grid when first leaving
    // the title screen so the player starts standing in Sthepenhall, or into a
    // camp that a save was made in.
    if view.as_deref() == Some(&View::ThreeD)
        && !*auto_dropped_for_mode
        && matches!(mode_val, Some(Mode::Place | Mode::Camp))
        && !map_open.as_deref().is_some_and(|m| m.0)
        && bubble.0.is_none()
    {
        if let Some(ground) = ground.as_deref() {
            if can_drop_in(&game.0, &ground.gen) {
                if let Ok(dropped) = Bubble::drop_in(&game.0, &ground.gen) {
                    bubble.0 = Some(dropped);
                    *auto_dropped_for_mode = true;
                }
            }
        }
    }

    let busy = queue.as_deref().is_some_and(|q| q.0.busy());
    let Some(ground) = ground.as_deref() else {
        actions.clear();
        return;
    };

    // On a road with no drawn shape there is only the map to see it on.
    if *travelling && !busy && !can_drop_in(&game.0, &ground.gen) {
        if let Some(watching) = watching.as_mut().filter(|watching| watching.wanted) {
            watching.wanted = false;
        }
    }

    // The leg is over: the party stands on the ground again, still holding
    // the map unless it is where it was going. A road with no drawn shape has
    // no ground, and there the map stays up close until the next leg.
    if *travelling && bubble.0.is_some() {
        *travelling = false;
    }
    if *travelling && !busy && can_drop_in(&game.0, &ground.gen) {
        *travelling = false;
        if let Ok(there) = Bubble::drop_in(&game.0, &ground.gen) {
            bubble.0 = Some(there);
            let wanted = selected.and_then(|selected| selected.0);
            let reached = reached.take();
            if let (Some(reached), Some(pin)) = (&reached, pin.as_mut()) {
                pin.0 = None;
                if let Some(note) = note.as_mut().filter(|_| reached.short) {
                    note.0 = Some(NEAREST_NOTE.to_string());
                }
            }
            let arrived = reached.is_some()
                || !game.0.away() && wanted.is_none_or(|to| to == game.0.party_at);
            if let Some(open) = map_open.as_mut().filter(|_| arrived || game.0.camped) {
                open.set_if_neq(MapOpen(false));
            }
        }
    }

    let watched = watching.as_ref().is_some_and(|watching| watching.wanted);
    // Something stopped the party on one of the steps it took this frame, and
    // the rest of them start from where it is not.
    let mut held_up = false;
    for action in actions.read() {
        match *action {
            LevelAction::DropIn => {
                if busy || bubble.0.is_some() {
                    continue;
                }
                if game.0.conversation.is_some() || game.0.fight.is_some() {
                    if let Some(note) = note.as_mut() {
                        note.0 = Some("Cannot drop in right now.".to_string());
                    }
                    continue;
                }
                match Bubble::drop_in(&game.0, &ground.gen) {
                    Ok(dropped) => {
                        bubble.0 = Some(dropped);
                        if let Some(open) = map_open.as_mut() {
                            open.set_if_neq(MapOpen(false));
                        }
                        if let Some(note) = note.as_mut() {
                            note.set_if_neq(HudNote(None));
                        }
                    }
                    Err(err) => {
                        if let Some(note) = note.as_mut() {
                            note.0 = Some(format!("Cannot drop in: {err}."));
                        }
                    }
                }
            }
            LevelAction::CrossTo(to) => {
                if busy {
                    continue;
                }
                match travel_across(&mut game.0, &ground.gen, to, LONGEST_ORDER) {
                    Ok(crossed) => {
                        events.write_batch(crossed.events.iter().cloned().map(CoreEvent));
                        bubble.0 = None;
                        *travelling = true;
                        *reached = crossed.arrived.then_some(crossed);
                        if let Some(open) = map_open.as_mut() {
                            open.set_if_neq(MapOpen(!watched));
                        }
                    }
                    Err(err) => {
                        refused.write(CommandRefused(err));
                    }
                }
            }
            LevelAction::LeaveGround => {
                bubble.0 = None;
                *travelling = true;
                if let Some(open) = map_open.as_mut() {
                    open.set_if_neq(MapOpen(!watched));
                }
            }
            LevelAction::TakeRoad(dest) | LevelAction::FindRoad(dest) => {
                if busy {
                    continue;
                }
                let go = match *action {
                    LevelAction::FindRoad(_) => back_to_the_road,
                    _ => travel_toward,
                };
                match go(&mut game.0, &ground.gen, dest, LONGEST_ORDER) {
                    Ok(ev) => {
                        events.write_batch(ev.into_iter().map(CoreEvent));
                        bubble.0 = None;
                        *travelling = true;
                        if let Some(open) = map_open.as_mut() {
                            open.set_if_neq(MapOpen(!watched));
                        }
                    }
                    Err(err) => {
                        refused.write(CommandRefused(err));
                    }
                }
            }
            LevelAction::SetOut(toward) => {
                if busy {
                    continue;
                }
                let Some(active) = bubble.0.as_mut() else {
                    continue;
                };
                match active.set_out(&mut game.0, &ground.gen, toward) {
                    Ok(ev) => {
                        events.write_batch(ev.into_iter().map(CoreEvent));
                    }
                    Err(BubbleError::Refused(err)) => {
                        refused.write(CommandRefused(err));
                    }
                    Err(err) => {
                        if let Some(note) = note.as_mut() {
                            note.0 = Some(format!("{err}."));
                        }
                    }
                }
            }
            LevelAction::Hunt => {
                if busy {
                    continue;
                }
                let Some(active) = bubble.0.as_mut() else {
                    continue;
                };
                // One of a great herd, where the herd is nearer.
                let herd = active
                    .herd_in_sight(&game.0, &ground.gen)
                    .map(|(_, far)| far);
                let hunted = match (nearest_game(active), herd) {
                    (Some((prey, far)), herd) if herd.is_none_or(|herd| far <= herd) => {
                        active.hunt(&mut game.0, prey)
                    }
                    (_, Some(_)) => active.hunt_herd(&mut game.0, &ground.gen),
                    (_, None) => Err(BubbleError::OutOfSight),
                };
                match hunted {
                    Ok(ev) => {
                        events.write_batch(ev.into_iter().map(CoreEvent));
                    }
                    Err(BubbleError::Refused(err)) => {
                        refused.write(CommandRefused(err));
                    }
                    Err(err) => {
                        if let Some(note) = note.as_mut() {
                            note.0 = Some(if err == BubbleError::OutOfSight {
                                "There is nothing to hunt in sight.".to_string()
                            } else {
                                format!("{err}.")
                            });
                        }
                    }
                }
            }
            LevelAction::Gather(_) | LevelAction::Harvest(_) | LevelAction::Tame(_) => {
                if busy {
                    continue;
                }
                let Some(active) = bubble.0.as_mut() else {
                    continue;
                };
                let gathered = match *action {
                    LevelAction::Gather(cell) => active.gather(&mut game.0, &ground.gen, cell),
                    LevelAction::Harvest(id) => active.harvest(&mut game.0, id),
                    LevelAction::Tame(wild) => active.tame(&mut game.0, &ground.gen, wild),
                    _ => continue,
                };
                match gathered {
                    Ok(ev) => {
                        events.write_batch(ev.into_iter().map(CoreEvent));
                    }
                    Err(BubbleError::Refused(err)) => {
                        refused.write(CommandRefused(err));
                    }
                    Err(err) => {
                        if let Some(note) = note.as_mut() {
                            note.0 = Some(format!("{err}."));
                        }
                    }
                }
            }
            LevelAction::Step(_) | LevelAction::StepPaying(..) => {
                if busy || held_up {
                    continue;
                }
                let Some(active) = bubble.0.as_mut() else {
                    continue;
                };
                let (to, quarters) = match *action {
                    LevelAction::StepPaying(to, quarters) => (to, Some(quarters)),
                    LevelAction::Step(to) => (to, None),
                    _ => unreachable!(),
                };
                match active.step_paying(&mut game.0, &ground.gen, to, quarters) {
                    Ok(ev) => {
                        held_up = active.party != to
                            || ev.iter().any(|event| {
                                matches!(
                                    event,
                                    Event::RoadEncounter { .. } | Event::FightBegan { .. }
                                )
                            });
                        events.write_batch(ev.into_iter().map(CoreEvent));
                    }
                    Err(BubbleError::Refused(err)) => {
                        held_up = true;
                        refused.write(CommandRefused(err));
                    }
                    Err(err) => {
                        held_up = true;
                        if let Some(note) = note.as_mut() {
                            note.0 = Some(format!("{err}."));
                        }
                    }
                }
            }
        }
    }
    if let Some(watching) = watching.as_mut() {
        if watching.under_way != *travelling {
            watching.under_way = *travelling;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
