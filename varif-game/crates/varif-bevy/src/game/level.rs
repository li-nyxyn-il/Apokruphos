//! Switching levels (Pixel Vista roadmap step 66, old step 38): dropping in
//! from the strategy view into the core's active [`Bubble`] around the party,
//! walking freely on the generated ground ([`FreeWalk`]), and pulling back
//! out.
//!
//! All world mutations stay in `GameSet::Command` here (D11): the 3D view
//! only reads [`ActiveBubble`] and [`GameWorld`].

use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use varif_core::{Bubble, BubbleError, PlaceId, World as VarifWorld, WorldCell, WorldGen};

use super::commands::{apply_commands, CommandRefused, CoreEvent};
use super::mode::Mode;
use super::playback::PlaybackQueue;
use super::travel::{perform_actions, HudAction, HudNote, MapOpen};
use super::world_res::{GameWorld, WorldGeneration};
use super::GameSet;
use crate::render::view3d::ground::built_in_ground;
use crate::render::view3d::rig::CameraRig;
use crate::View;

/// Walking speed on the generated ground with the keyboard, in cells per
/// second (3 cells/s = 6 m/s, matching spec §2.3).
/// PLACEHOLDER.
pub const WALK_CELLS_PER_SECOND: f32 = 3.0;

/// Sprint multiplier when holding Shift while walking on the ground.
/// PLACEHOLDER.
pub const WALK_SPRINT: f32 = 2.0;

/// The generated world (`WorldGen`) for the active [`WorldGeneration`], shared
/// between [`LevelPlugin`] (for [`Bubble`] drop-in / stepping / pull-out) and
/// the 3D ground renderer so it is built once per world.
#[derive(Resource, Clone)]
pub struct WorldGround {
    pub gen: Arc<WorldGen>,
    pub generation: u32,
}

/// The active 3 × 3 chunk core bubble when the player has dropped in from the
/// strategy view, or `None` while viewing the strategy map.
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
    /// Pull back out from the active bubble to the strategy view.
    PullOut,
    /// Set out from the party's current town along the shaped road to `PlaceId`.
    SetOut(PlaceId),
    /// Step the party to an adjacent [`WorldCell`] in the active bubble.
    Step(WorldCell),
    /// Step as [`LevelAction::Step`] does, paying this many quarter-seconds
    /// off the road ([`Bubble::step_paying`]): the free walk's step.
    StepPaying(WorldCell, u32),
}

/// True when [`Bubble::drop_in`] can succeed for `world` on `gen` without
/// blocking on camp, conversation, or combat.
pub fn can_drop_in(world: &VarifWorld, gen: &WorldGen) -> bool {
    if world.camped || world.conversation.is_some() || world.fight.is_some() {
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
/// again until the party moves on or walks back from the edge. In a fight the offset snaps back to the
/// centre, so fights stay on the grid.
#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub struct FreeWalk {
    /// The cell the offset is measured in.
    pub cell: Option<WorldCell>,
    /// From the cell's centre, in cells, x east and y south; each in
    /// `[-0.5, 0.5]`.
    pub offset: Vec2,
    /// How far the party has walked since its last step, in cells.
    walked: f32,
    /// Game time walked and not yet paid, in quarter-seconds: what rounding
    /// each step's cost to whole quarters left over.
    owed: f32,
    /// A step sent and not yet seen.
    pending: Option<Pending>,
    /// The cell the last refused step went to.
    blocked: Option<WorldCell>,
}

/// A step [`FreeWalk`] sent to the core: the cell, the offset there, and
/// what is still owed once it is paid.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pending {
    to: WorldCell,
    offset: Vec2,
    owed: f32,
}

impl FreeWalk {
    /// Catches up with the party's cell after the core has had the step:
    /// taken, refused, or the party moved some other way.
    pub fn settle(&mut self, party: WorldCell) {
        let pending = self.pending.take();
        match (self.cell, pending) {
            (_, Some(step)) if step.to == party => {
                self.cell = Some(step.to);
                self.offset = step.offset;
                self.owed = step.owed;
                self.walked = 0.0;
                self.blocked = None;
            }
            (Some(here), Some(step)) if here == party => {
                if step.to.x != here.x {
                    self.offset.x = self.offset.x.clamp(-FREE_WALK_EDGE, FREE_WALK_EDGE);
                }
                if step.to.y != here.y {
                    self.offset.y = self.offset.y.clamp(-FREE_WALK_EDGE, FREE_WALK_EDGE);
                }
                self.blocked = Some(step.to);
            }
            (here, _) if here != Some(party) => {
                *self = FreeWalk {
                    cell: Some(party),
                    ..default()
                }
            }
            _ => {}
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
        self.pending = Some(Pending {
            to,
            offset: (next - way.as_vec2()).clamp(Vec2::splat(-0.5), Vec2::splat(0.5)),
            owed,
        });
        Some((to, quarters))
    }

    /// Back to the cell's centre, as a fight wants.
    pub fn centre(&mut self) {
        self.offset = Vec2::ZERO;
        self.pending = None;
    }
}

/// Manages [`WorldGround`], [`ActiveBubble`], and [`LevelAction`]s.
pub struct LevelPlugin;

impl Plugin for LevelPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ActiveBubble>()
            .init_resource::<super::save::SavePath>()
            .init_resource::<super::save::PendingGround>()
            .add_message::<super::save::SaveAction>()
            .init_resource::<FreeWalk>()
            .add_message::<LevelAction>()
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
                read_level_keys
                    .in_set(GameSet::Input)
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
                (live_on_the_ground, ground_new_fights)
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

/// A fight that begins while the party is dropped in moves onto the
/// generated ground around the party ([`varif_core::World::lay_fight_on_ground`]),
/// before its first round is planned.
fn ground_new_fights(
    mut events: MessageReader<CoreEvent>,
    bubble: Res<ActiveBubble>,
    mut game: ResMut<GameWorld>,
) {
    let began = events
        .read()
        .any(|CoreEvent(event)| matches!(event, varif_core::Event::FightBegan { .. }));
    if let (true, Some(bubble)) = (began, bubble.0.as_ref()) {
        game.0.lay_fight_on_ground(bubble);
    }
}

/// Where the game stands, as [`read_level_keys`] reads it.
#[derive(SystemParam)]
struct LevelState<'w> {
    view: Option<Res<'w, View>>,
    mode: Option<Res<'w, State<Mode>>>,
    game: Res<'w, GameWorld>,
    queue: Option<Res<'w, PlaybackQueue>>,
    bubble: Res<'w, ActiveBubble>,
    ground: Option<Res<'w, WorldGround>>,
}

/// Reads level-switching and ground-walking keys in `View::ThreeD`:
/// - `M`: toggle between strategy view and dropped-in ground (`HudAction::ToggleMap`).
/// - `Space`: skip playback (`HudAction::Skip`) while playback is busy without a card.
/// - `WASD` / arrows (while dropped in): walk freely along the camera heading
///   ([`FreeWalk`]), sending the core a step at each cell crossed.
fn read_level_keys(
    state: LevelState,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    time: Res<Time>,
    rig: Option<Res<CameraRig>>,
    mut walk: ResMut<FreeWalk>,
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
    } = state;
    if view.as_deref() != Some(&View::ThreeD) {
        return;
    }
    let Some(keys) = keys.as_deref() else {
        return;
    };
    let mode_val = mode.as_deref().map(|m| *m.get());
    if matches!(mode_val, Some(Mode::Title | Mode::Editor)) {
        return;
    }
    if let Some(party) = bubble.party_cell() {
        walk.settle(party);
    }
    if game.0.fight.is_some() && walk.offset != Vec2::ZERO {
        walk.centre();
    }
    let busy = queue.as_deref().is_some_and(|q| q.0.busy());
    let card_open = queue.as_deref().is_some_and(|q| q.0.card().is_some());
    let talking = game.0.conversation.is_some() || game.0.fight.is_some();

    if busy && !card_open && keys.just_pressed(KeyCode::Space) {
        hud_actions.write(HudAction::Skip);
        return;
    }
    if busy || card_open || talking {
        return;
    }

    if keys.just_pressed(KeyCode::KeyM) {
        hud_actions.write(HudAction::ToggleMap);
        return;
    }

    if !bubble.is_dropped_in() {
        return;
    }

    let forward = f32::from(
        i8::from(keys.any_pressed([KeyCode::KeyW, KeyCode::ArrowUp]))
            - i8::from(keys.any_pressed([KeyCode::KeyS, KeyCode::ArrowDown])),
    );
    let right = f32::from(
        i8::from(keys.any_pressed([KeyCode::KeyD, KeyCode::ArrowRight]))
            - i8::from(keys.any_pressed([KeyCode::KeyA, KeyCode::ArrowLeft])),
    );
    let yaw = rig.as_deref().map_or(0.0, |r| r.yaw);
    let Some(way) = walk_direction(forward, right, yaw) else {
        return;
    };
    let sprint = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let rate = WALK_CELLS_PER_SECOND * if sprint { WALK_SPRINT } else { 1.0 };
    let active = bubble.0.as_ref();
    let cost = |cell| {
        active
            .zip(ground.as_deref())
            .and_then(|(active, ground)| active.step_cost(&ground.gen, cell))
    };
    match walk.advance(way * rate * time.delta_secs(), cost) {
        Some((to, Some(quarters))) => {
            level_actions.write(LevelAction::StepPaying(to, quarters));
        }
        Some((to, None)) => {
            level_actions.write(LevelAction::Step(to));
        }
        None => {}
    }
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

/// Gives the world each drawn road's biomes and the biome map from the
/// generated ground, for the encounter tables on and off the road
/// ([`varif_core::encounter`]), whenever the world has none (a new or
/// loaded world: they are not saved).
fn give_road_biomes(ground: Option<Res<WorldGround>>, mut game: ResMut<GameWorld>) {
    if let (Some(ground), true) = (ground, game.0.road_biomes.is_empty()) {
        game.0
            .set_road_biomes(varif_core::encounter::road_biome_profiles(&ground.gen));
        game.0
            .set_field_biomes(varif_core::encounter::FieldBiomes::of(&ground.gen.maps));
    }
}

/// What [`apply_level_actions`] reads: the view, the mode, which world it
/// is and its ground, and the travel being played back.
#[derive(SystemParam)]
struct LevelReads<'w> {
    view: Option<Res<'w, View>>,
    mode: Option<Res<'w, State<Mode>>>,
    generation: Res<'w, WorldGeneration>,
    ground: Option<Res<'w, WorldGround>>,
    queue: Option<Res<'w, PlaybackQueue>>,
}

/// What [`apply_level_actions`] changes: the world, the bubble, the map,
/// the HUD's note and a loaded save's ground waiting to go back.
#[derive(SystemParam)]
struct LevelWrites<'w> {
    game: ResMut<'w, GameWorld>,
    bubble: ResMut<'w, ActiveBubble>,
    map_open: Option<ResMut<'w, MapOpen>>,
    note: Option<ResMut<'w, HudNote>>,
    pending: ResMut<'w, super::save::PendingGround>,
}

/// What the world said to a level action: its events, or its refusal.
#[derive(SystemParam)]
struct LevelOutcome<'w> {
    events: MessageWriter<'w, CoreEvent>,
    refused: MessageWriter<'w, CommandRefused>,
}

/// Applies [`LevelAction`]s to [`ActiveBubble`] and [`GameWorld`], and keeps
/// [`ActiveBubble`] consistent with world loads, title exits, and camping.
fn apply_level_actions(
    reads: LevelReads,
    writes: LevelWrites,
    mut actions: MessageReader<LevelAction>,
    outcome: LevelOutcome,
    mut seen_generation: Local<Option<u32>>,
    mut auto_dropped_for_mode: Local<bool>,
) {
    let LevelReads {
        view,
        mode,
        generation,
        ground,
        queue,
    } = reads;
    let LevelWrites {
        mut game,
        mut bubble,
        mut map_open,
        mut note,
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
    }

    // A loaded save's bubble (step 70), once the loaded world's ground is
    // built: the party stands where it stood when it was saved.
    if let Some(ground) = ground.as_deref().filter(|g| g.generation == current_gen) {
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

    // Pull out automatically if the party camped or entered the title/editor.
    let mode_val = mode.as_deref().map(|m| *m.get());
    if game.0.camped || matches!(mode_val, Some(Mode::Title | Mode::Editor)) {
        if bubble.0.is_some() {
            bubble.0 = None;
        }
        if matches!(mode_val, Some(Mode::Title)) {
            *auto_dropped_for_mode = false;
        }
    }

    // In 3D view, automatically drop into a town with a grid when first leaving
    // the title screen so the player starts standing in Sthepenhall.
    if view.as_deref() == Some(&View::ThreeD)
        && !*auto_dropped_for_mode
        && mode_val == Some(Mode::Place)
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

    for action in actions.read() {
        match *action {
            LevelAction::DropIn => {
                if busy || bubble.0.is_some() {
                    continue;
                }
                if game.0.camped || game.0.conversation.is_some() || game.0.fight.is_some() {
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
            LevelAction::PullOut => {
                let Some(active) = bubble.0.take() else {
                    if let Some(open) = map_open.as_mut() {
                        open.set_if_neq(MapOpen(true));
                    }
                    continue;
                };
                match active.pull_out(&mut game.0, &ground.gen) {
                    Ok(()) => {
                        if let Some(open) = map_open.as_mut() {
                            open.set_if_neq(MapOpen(true));
                        }
                        if let Some(note) = note.as_mut() {
                            note.set_if_neq(HudNote(None));
                        }
                    }
                    Err(err) => {
                        if let Some(open) = map_open.as_mut() {
                            open.set_if_neq(MapOpen(true));
                        }
                        if let Some(note) = note.as_mut() {
                            note.0 = Some(format!("Pulled out: {err}."));
                        }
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
            LevelAction::Step(_) | LevelAction::StepPaying(..) => {
                if busy {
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::first_leg;
    use crate::game::travel::SelectedPlace;
    use crate::game::InsertWorld;
    use crate::render::camera::WorldCamera;
    use crate::render::hud::{ButtonLabel, HudButton};
    use crate::render::view3d::ground::ViewFocus;
    use crate::render::view3d::strategy::{StrategyHud, StrategyView};
    use crate::VarifGamePlugins;
    use bevy::camera::Projection;
    use bevy::time::TimeUpdateStrategy;
    use bevy::window::{PrimaryWindow, WindowResolution};
    use std::collections::{BTreeMap, VecDeque};
    use std::time::Duration;
    use varif_core::chunk::cells_join;
    use varif_core::{
        Chunk, ChunkCoord, Command, CommandError, Event, GameMinutes, RoadNet, World as CoreWorld,
    };

    /// Records every `CoreEvent` emitted in order.
    #[derive(Resource, Default)]
    struct SeenEvents(Vec<Event>);

    fn record_events(mut incoming: MessageReader<CoreEvent>, mut seen: ResMut<SeenEvents>) {
        seen.0.extend(incoming.read().map(|e| e.0.clone()));
    }

    fn three_d_app() -> App {
        three_d_app_with(first_leg())
    }

    fn three_d_app_with(world: VarifWorld) -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            VarifGamePlugins { view: View::ThreeD },
        ))
        .init_resource::<SeenEvents>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<ButtonInput<KeyCode>>()
        .add_message::<bevy::input::mouse::MouseWheel>()
        .init_asset::<Image>()
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )))
        .add_systems(Update, record_events.after(GameSet::Command))
        .insert_world(world);
        app.world_mut().spawn((
            Window {
                resolution: WindowResolution::new(1920, 1080).with_scale_factor_override(1.0),
                ..default()
            },
            PrimaryWindow,
        ));
        app.update();
        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Strategic);
        for _ in 0..4 {
            app.update();
        }
        app
    }

    fn press_hud(app: &mut App, action: HudAction) {
        app.world_mut().write_message(action);
        app.update();
    }

    fn send_level(app: &mut App, action: LevelAction) {
        app.world_mut().write_message(action);
        app.update();
    }

    fn refused(app: &App) -> Vec<CommandError> {
        let messages = app.world().resource::<Messages<CommandRefused>>();
        let mut cursor = messages.get_cursor();
        cursor.read(messages).map(|r| r.0.clone()).collect()
    }

    fn hud_string(app: &mut App) -> String {
        let world = app.world_mut();
        world
            .query_filtered::<&Text, With<StrategyHud>>()
            .single(world)
            .expect("one strategy hud")
            .0
            .clone()
    }

    fn toggle_map_button(app: &mut App) -> (bool, String) {
        let world = app.world_mut();
        let (node, children) = world
            .query::<(&HudButton, &Node, &Children)>()
            .iter(world)
            .find(|(btn, _, _)| btn.0 == HudAction::ToggleMap)
            .map(|(_, node, children)| (node.display != Display::None, children.to_vec()))
            .expect("ToggleMap button exists");
        let label = children
            .into_iter()
            .find_map(|c| {
                world
                    .query_filtered::<&Text, With<ButtonLabel>>()
                    .get(world, c)
                    .ok()
                    .map(|t| t.0.clone())
            })
            .unwrap_or_default();
        (node, label)
    }

    /// Shortest walkable cell-by-cell path along the shaped road from `from`
    /// toward `to`, starting at `start`, up to `max_steps` steps forward
    /// (stopping early if `to`'s gate is reached).
    fn road_path_from(
        gen: &WorldGen,
        from: &str,
        to: &str,
        start: WorldCell,
        max_steps: usize,
    ) -> Vec<WorldCell> {
        let line = gen.roads.line(from, to).unwrap().clone();
        let reversed = line.from != from;
        let end = if reversed { line.start() } else { line.end() };
        let track = varif_core::RoadTrack::of(&line);
        let len = track.length();
        let along_of = |c: WorldCell| {
            let s = track.nearest(c);
            if reversed {
                len - s
            } else {
                s
            }
        };
        let min_along = along_of(start) - 12;
        let only = RoadNet { lines: vec![line] };
        let mut chunks: BTreeMap<ChunkCoord, Chunk> = BTreeMap::new();
        let mut cell_of = |c: WorldCell| {
            let (x, y) = c.in_chunk();
            let chunk = chunks
                .entry(c.chunk())
                .or_insert_with(|| gen.chunk(c.chunk()));
            (chunk.height(x, y), chunk.flags(x, y))
        };
        let mut parent: BTreeMap<WorldCell, WorldCell> = BTreeMap::new();
        let mut depth: BTreeMap<WorldCell, usize> = BTreeMap::new();
        let mut queue = VecDeque::from([start]);
        parent.insert(start, start);
        depth.insert(start, 0);
        let mut target = start;
        let mut best_along = along_of(start);
        while let Some(c) = queue.pop_front() {
            let d = depth[&c];
            let a = along_of(c);
            if a > best_along {
                best_along = a;
                target = c;
            }
            if c == end {
                target = end;
                break;
            }
            if d >= max_steps {
                continue;
            }
            for n in [
                c.offset(1, 0),
                c.offset(-1, 0),
                c.offset(0, 1),
                c.offset(0, -1),
            ] {
                if parent.contains_key(&n) || !(only.is_road(n) || n == end) {
                    continue;
                }
                if along_of(n) < min_along {
                    continue;
                }
                if cells_join(cell_of(c), cell_of(n)) {
                    parent.insert(n, c);
                    depth.insert(n, d + 1);
                    queue.push_back(n);
                }
            }
        }
        let mut path = vec![target];
        while *path.last().unwrap() != start {
            path.push(parent[path.last().unwrap()]);
        }
        path.reverse();
        assert!(
            path.len() > 1,
            "road advances from {start:?} toward {end:?}"
        );
        path
    }

    #[test]
    fn a_fight_begun_dropped_in_is_fought_on_the_ground() {
        // At Yhlgrym's market, where someone stands near.
        let mut world = first_leg();
        let at = world.find_place("yhlgrym").unwrap();
        world.party_site = world.place(at).unwrap().find_site("market");
        world.party_at = at;
        world.party_pos = None;
        for member in world.people.iter_mut().filter(|p| p.in_party) {
            member.at = at;
        }
        let mut app = three_d_app_with(world);
        assert!(app.world().resource::<ActiveBubble>().is_dropped_in());
        let world = &app.world().resource::<GameWorld>().0;
        let foe = world
            .nearby_npcs()
            .into_iter()
            .find(|&id| !world.person(id).unwrap().in_party)
            .expect("someone nearby");
        app.world_mut()
            .write_message(crate::game::GameCommand(Command::BeginFight {
                person: foe,
            }));
        app.update();
        let fight = &app.world().resource::<GameWorld>().0.fight;
        assert!(fight.as_ref().unwrap().fight.grid.origin.is_some());

        // The camera eases to the fight view; a click on a free cell of
        // the ground plans a move there.
        use crate::render::view3d::tactical::{canvas_point, TacticalView};
        let world = app.world().resource::<GameWorld>().0.clone();
        let fight = &world.fight.as_ref().unwrap().fight;
        let corner = fight.grid.origin.unwrap();
        let taken: Vec<_> = fight.fighters.values().map(|f| f.cell).collect();
        let lead = fight
            .fighters
            .values()
            .find(|f| f.side == varif_core::combat::Side::PARTY)
            .unwrap()
            .cell;
        let target = [(1, 0), (0, 1), (-1, 0), (0, -1)]
            .map(|(dx, dy)| varif_core::combat::Cell::new(lead.x + dx, lead.y + dy))
            .into_iter()
            .find(|c| fight.grid.walkable(*c) && !taken.contains(c))
            .expect("a free cell next to the party");
        let cell = WorldCell::new(corner.x + target.x, corner.y + target.y);
        // The ground streams in on background tasks: wait for the field's
        // cell, for the camera to finish easing, and for the streaming to
        // finish. The camera stands on the ground (`rig::ground_height`), so
        // a chunk arriving between the aim and the tap would move it and the
        // tap would miss. A deadline, not a count of updates, so a busy test
        // machine gets the same wall-clock time.
        let mut height = None;
        let mut last_camera = None;
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while std::time::Instant::now() < deadline {
            app.update();
            let stream = app
                .world()
                .resource::<crate::render::view3d::ground::TerrainStream>();
            height = stream.streamer.chunk(cell.chunk()).map(|chunk| {
                let (x, y) = cell.in_chunk();
                chunk.height(x, y)
            });
            let streaming = stream.streamer.in_flight() > 0;
            let camera = app
                .world_mut()
                .query_filtered::<&Transform, With<crate::render::camera::WorldCamera>>()
                .single(app.world())
                .ok()
                .copied();
            let settled = !streaming && camera.is_some() && camera == last_camera;
            last_camera = camera;
            if height.is_some() && settled && app.world().resource::<TacticalView>().blend == 1.0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let height = height.expect("the field's ground is built");
        let origin = *app
            .world()
            .resource::<crate::render::view3d::ground::GroundOrigin>();
        let point = crate::render::view3d::ground::cell_position(cell, f32::from(height), origin);
        let camera = *app
            .world_mut()
            .query_filtered::<&Transform, With<crate::render::camera::WorldCamera>>()
            .single(app.world())
            .unwrap();
        let fit = *app.world().resource::<crate::render::camera::CanvasFit>();
        let size = app
            .world()
            .resource::<crate::render::camera::CanvasSize>()
            .0;
        let slide = app
            .world()
            .resource::<crate::render::camera::CanvasSubPixel>()
            .0;
        let on_canvas = canvas_point(
            point,
            size,
            slide,
            crate::render::camera::PERSPECTIVE_FOV_DEGREES,
            &camera,
        );
        let at = on_canvas * fit.scale as f32 + fit.offset.as_vec2();
        app.world_mut()
            .write_message(crate::input::PointerGesture::Tap { at });
        app.update();
        let book = app.world().resource::<crate::render::fight::PlanBook>();
        let chosen = book.selected.unwrap();
        assert_eq!(book.path(fight, chosen).last(), Some(&target));
    }

    #[test]
    fn a_save_reloads_to_the_same_world_and_bubble() {
        let mut app = three_d_app();
        let scratch = std::env::temp_dir().join(format!("varif-save-{}.ron", std::process::id()));
        app.insert_resource(super::super::save::SavePath(scratch.clone()));
        assert!(app.world().resource::<ActiveBubble>().is_dropped_in());
        let world = app.world().resource::<GameWorld>().0.clone();
        let bubble = app.world().resource::<ActiveBubble>().0.clone();
        app.world_mut()
            .write_message(super::super::save::SaveAction::Save);
        app.update();

        // Pull out, so the state differs, then load.
        press_hud(&mut app, HudAction::ToggleMap);
        app.update();
        assert!(!app.world().resource::<ActiveBubble>().is_dropped_in());
        app.world_mut()
            .write_message(super::super::save::SaveAction::Load);
        app.update();
        app.update();
        std::fs::remove_file(&scratch).ok();

        assert_eq!(app.world().resource::<GameWorld>().0, world);
        assert_eq!(app.world().resource::<ActiveBubble>().0, bubble);
        assert!(!app.world().resource::<StrategyView>().active);
    }

    /// Wolves near a party that stands still on the road come at it as the
    /// real-time clock runs, and the fight is on the ground.
    #[test]
    fn creatures_come_at_a_standing_party_in_real_time() {
        let mut world = first_leg();
        let at = |world: &VarifWorld, key| world.find_place(key).unwrap();
        let (from, to) = (at(&world, "yhlgrym"), at(&world, "atzhaim"));
        let road = *world.road_between(from, to).unwrap();
        world.party_at = from;
        world.party_site = None;
        world.party_pos = None;
        world.time_mode = varif_core::TimeMode::RealTime;
        world.journey = Some(varif_core::Journey {
            from,
            to,
            length: road.length,
            walked: varif_core::Distance::from_walk_minutes(60),
            encounter_chance: 0,
            last_encounter_roll: None,
        });
        let mut app = three_d_app_with(world);
        send_level(&mut app, LevelAction::DropIn);
        let mut bubble = app.world_mut().resource_mut::<ActiveBubble>();
        let active = bubble.0.as_mut().expect("dropped in");
        let party = active.party;
        let cell = (4..12)
            .map(|dx| party.offset(dx, 0))
            .find(|&c| {
                active
                    .cell(c)
                    .is_some_and(|(_, f)| varif_core::cell_walkable(f))
            })
            .unwrap();
        active.mobs = vec![varif_core::MobInstance {
            uid: varif_core::MobUid(1),
            def: varif_core::MobId::new("wolf"),
            cell,
            home: active.centre,
            state: varif_core::MobState::Idle,
        }];
        // A game second a real second: a tenth of one each update.
        for _ in 0..600 {
            app.update();
            if app.world().resource::<GameWorld>().0.fight.is_some() {
                break;
            }
        }
        let fight = &app.world().resource::<GameWorld>().0.fight;
        let fight = &fight.as_ref().expect("the wolf attacks").fight;
        assert!(fight.grid.origin.is_some());
    }

    #[test]
    fn can_drop_in_follows_rules() {
        let mut world = first_leg();
        let gen = built_in_ground(world.game_seed());
        assert!(can_drop_in(&world, &gen), "Sthepenhall has a town grid");

        let falls = world.find_place("falls").unwrap();
        world
            .apply(Command::Travel {
                to: falls,
                time: GameMinutes::from_hours(1),
            })
            .unwrap();
        assert!(
            can_drop_in(&world, &gen),
            "Sthepenhall-Falls road is shaped"
        );

        world.apply(Command::MakeCamp).unwrap();
        assert!(!can_drop_in(&world, &gen), "cannot drop in while camped");
    }

    /// Walking goes any way the camera faces, and the core hears one step
    /// per cell crossed: taken, refused (held at the edge, sliding along
    /// it, not retried), or overtaken by the party moving elsewhere. Each
    /// step pays for the distance walked, so a diagonal costs its length.
    #[test]
    fn free_walk_moves_any_way_and_steps_the_core_at_each_cell() {
        assert_eq!(walk_direction(0.0, 0.0, 0.0), None);
        let north_east = walk_direction(1.0, 0.0, 45.0).unwrap();
        assert!((north_east - Vec2::new(1.0, -1.0).normalize()).length() < 1e-5);
        assert!((walk_direction(1.0, 1.0, 0.0).unwrap().length() - 1.0).abs() < 1e-5);

        let cost = |_| Some(8);
        let start = WorldCell::new(10, 10);
        let mut walk = FreeWalk::default();
        walk.settle(start);
        // Inside the cell: moves, no step.
        assert_eq!(walk.advance(Vec2::new(0.3, -0.2), cost), None);
        assert_eq!(walk.offset, Vec2::new(0.3, -0.2));
        // Over the east edge: one step east, taken.
        let east = start.offset(1, 0);
        assert_eq!(walk.advance(Vec2::new(0.3, 0.0), cost).unwrap().0, east);
        walk.settle(east);
        assert_eq!(walk.cell, Some(east));
        assert!((walk.offset - Vec2::new(-0.4, -0.2)).length() < 1e-5);

        // Over the north edge: refused, so held short of it and not tried
        // again while sliding along it, until walking back from it.
        let north = east.offset(0, -1);
        assert_eq!(walk.advance(Vec2::new(0.0, -0.4), cost).unwrap().0, north);
        walk.settle(east);
        assert_eq!(walk.offset.y, -FREE_WALK_EDGE);
        assert_eq!(walk.advance(Vec2::new(0.2, -0.2), cost), None);
        assert!((walk.offset - Vec2::new(-0.2, -0.5)).length() < 1e-5);
        walk.settle(east);
        assert_eq!(walk.advance(Vec2::new(0.0, 0.3), cost), None);
        assert_eq!(walk.advance(Vec2::new(0.0, -0.4), cost).unwrap().0, north);

        // Moved some other way: back to that cell's centre.
        walk.settle(WorldCell::new(50, 50));
        assert_eq!(walk.cell, Some(WorldCell::new(50, 50)));
        assert_eq!(walk.offset, Vec2::ZERO);

        // About 70.7 cells walked diagonally cross about 100 cells, and pay
        // for 70.7 cells, not 100.
        let (mut steps, mut paid) = (0, 0);
        for _ in 0..1000 {
            if let Some((to, quarters)) = walk.advance(Vec2::splat(0.05), cost) {
                steps += 1;
                paid += quarters.unwrap();
                walk.settle(to);
            }
        }
        assert!(steps >= 99, "{steps} cells crossed");
        let length = 1000.0 * Vec2::splat(0.05).length();
        assert!((paid as f32 - 8.0 * length).abs() < 8.0, "{paid} paid");
    }

    #[test]
    fn drop_in_from_strategy_view_on_road_and_pull_out_unchanged() {
        let mut app = three_d_app();
        // Starts auto-dropped into Sthepenhall in 3D view.
        assert!(app.world().resource::<ActiveBubble>().is_dropped_in());
        assert!(!app.world().resource::<StrategyView>().active);
        assert_eq!(toggle_map_button(&mut app), (true, "Map".to_string()));

        // Pull out to strategy view.
        press_hud(&mut app, HudAction::ToggleMap);
        app.update();
        assert!(!app.world().resource::<ActiveBubble>().is_dropped_in());
        assert!(app.world().resource::<StrategyView>().active);
        assert_eq!(toggle_map_button(&mut app), (true, "Drop in".to_string()));

        // Fast-travel partway toward Falls, then Skip playback.
        let falls = app
            .world()
            .resource::<GameWorld>()
            .0
            .find_place("falls")
            .unwrap();
        app.world_mut().resource_mut::<SelectedPlace>().0 = Some(falls);
        press_hud(&mut app, HudAction::Travel);
        assert!(app.world().resource::<PlaybackQueue>().0.busy());
        press_hud(&mut app, HudAction::Skip);
        while app.world().resource::<PlaybackQueue>().0.card().is_some() {
            press_hud(&mut app, HudAction::Continue);
            press_hud(&mut app, HudAction::Skip);
        }
        assert!(!app.world().resource::<PlaybackQueue>().0.busy());
        assert!(app.world().resource::<GameWorld>().0.journey.is_some());

        // HUD time matches the world clock right after Skip.
        let w = &app.world().resource::<GameWorld>().0;
        let expected_time = format!("{}, {:02}:{:02}", w.date, w.hour, w.minute);
        assert!(
            hud_string(&mut app).contains(&expected_time),
            "HUD should show {expected_time}"
        );
        // On the shaped road, the HUD offers "Drop in".
        assert_eq!(toggle_map_button(&mut app), (true, "Drop in".to_string()));

        // Drop in onto the road -> 3D perspective camera at bubble.party.
        let snapshot = app.world().resource::<GameWorld>().0.clone();
        press_hud(&mut app, HudAction::ToggleMap);
        app.update();
        assert!(app.world().resource::<ActiveBubble>().is_dropped_in());
        assert!(!app.world().resource::<StrategyView>().active);
        let party_cell = app.world().resource::<ActiveBubble>().party_cell().unwrap();
        assert_eq!(app.world().resource::<ViewFocus>().cell, party_cell);
        let is_perspective = {
            let world = app.world_mut();
            matches!(
                world
                    .query_filtered::<&Projection, With<WorldCamera>>()
                    .single(world)
                    .unwrap(),
                Projection::Perspective(_)
            )
        };
        assert!(is_perspective);
        assert_eq!(toggle_map_button(&mut app), (true, "Map".to_string()));

        // Pull back out -> orthographic strategy view, GameWorld untouched.
        press_hud(&mut app, HudAction::ToggleMap);
        app.update();
        assert!(!app.world().resource::<ActiveBubble>().is_dropped_in());
        assert!(app.world().resource::<StrategyView>().active);
        assert_eq!(app.world().resource::<GameWorld>().0, snapshot);
    }

    #[test]
    fn space_skips_playback_and_ground_steps_update_hud_time_without_strategy_tweens() {
        let mut app = three_d_app();
        press_hud(&mut app, HudAction::ToggleMap);
        app.update();

        let falls = app
            .world()
            .resource::<GameWorld>()
            .0
            .find_place("falls")
            .unwrap();
        app.world_mut().resource_mut::<SelectedPlace>().0 = Some(falls);
        press_hud(&mut app, HudAction::Travel);
        assert!(app.world().resource::<PlaybackQueue>().0.busy());

        // Pressing Space skips fast-travel playback.
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Space);
        app.update();
        {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.release(KeyCode::Space);
            keys.clear();
        }
        app.update();
        while app.world().resource::<PlaybackQueue>().0.card().is_some() {
            press_hud(&mut app, HudAction::Continue);
        }
        assert!(!app.world().resource::<PlaybackQueue>().0.busy());

        // Drop in and walk 40 cells along the road: time advances live on the HUD
        // and PlaybackQueue never stalls on Beat::Move.
        press_hud(&mut app, HudAction::ToggleMap);
        app.update();
        let gen = app.world().resource::<WorldGround>().gen.clone();
        let start_cell = app.world().resource::<ActiveBubble>().party_cell().unwrap();
        let path = road_path_from(&gen, "sthepenhall", "falls", start_cell, 40);
        let before_minute = app.world().resource::<GameWorld>().0.absolute_minute();

        for &cell in path.iter().skip(1) {
            send_level(&mut app, LevelAction::Step(cell));
            while app.world().resource::<PlaybackQueue>().0.card().is_some() {
                press_hud(&mut app, HudAction::Continue);
            }
            assert!(
                !app.world().resource::<PlaybackQueue>().0.busy(),
                "ground walking must not stall on strategy Beat::Move tweens"
            );
            assert!(!app.world().resource::<StrategyView>().active);
        }

        let after_minute = app.world().resource::<GameWorld>().0.absolute_minute();
        assert!(after_minute > before_minute, "walking advanced game time");
        let w = &app.world().resource::<GameWorld>().0;
        let expected_time = format!("{}, {:02}:{:02}", w.date, w.hour, w.minute);
        assert!(
            hud_string(&mut app).contains(&expected_time),
            "HUD shows updated walk time {expected_time}"
        );
    }

    /// Done when (Pixel Vista roadmap step 66): A trip from Sthepenhall to
    /// Atzhaim mixing walking and fast travel gives the CLI's events for the
    /// same seed.
    #[test]
    fn done_when_sthepenhall_to_atzhaim_mixing_walking_and_fast_travel_matches_cli() {
        let mut app = three_d_app();
        let gen = app.world().resource::<WorldGround>().gen.clone();
        let mut cli = first_leg();
        // The CLI reads the map layout beside the data, as the game does.
        cli.set_map_layout(&crate::render::strategic::GameLayout::default().0);
        cli.set_road_biomes(varif_core::encounter::road_biome_profiles(&gen));
        cli.set_field_biomes(varif_core::encounter::FieldBiomes::of(&gen.maps));
        let mut cli_events: Vec<Event> = Vec::new();
        let mut cli_bubble: Option<Bubble> = None;

        let falls = cli.find_place("falls").unwrap();
        let yhlgrym = cli.find_place("yhlgrym").unwrap();
        let atzhaim = cli.find_place("atzhaim").unwrap();

        // Helper: drain playback & encounter cards in Bevy.
        let settle_queue = |app: &mut App| {
            for _ in 0..32 {
                if app.world().resource::<PlaybackQueue>().0.card().is_some() {
                    press_hud(app, HudAction::Continue);
                } else if app.world().resource::<PlaybackQueue>().0.busy() {
                    press_hud(app, HudAction::Skip);
                } else {
                    break;
                }
            }
        };

        // Helper: camp, rest, pack up in both Bevy and CLI when TooTired.
        let camp_both = |app: &mut App, cli: &mut CoreWorld, cli_events: &mut Vec<Event>| {
            for (hud, cmd) in [
                (HudAction::MakeCamp, Command::MakeCamp),
                (HudAction::Rest, Command::Rest),
                (HudAction::PackUp, Command::PackUp),
            ] {
                settle_queue(app);
                press_hud(app, hud);
                assert!(refused(app).is_empty(), "{hud:?}: {:?}", refused(app));
                cli_events.extend(cli.apply(cmd).unwrap());
            }
        };

        // Helper: issue one fast-travel order toward `dest` in both Bevy and CLI.
        let fast_travel_once =
            |app: &mut App, cli: &mut CoreWorld, cli_events: &mut Vec<Event>, dest: PlaceId| {
                app.world_mut().resource_mut::<SelectedPlace>().0 = Some(dest);
                let mut plan = Vec::new();
                let cmd = crate::game::travel::next_travel(cli, &mut plan, Some(dest)).unwrap();
                press_hud(app, HudAction::Travel);
                if refused(app).contains(&CommandError::TooTired) {
                    assert_eq!(cli.apply(cmd.clone()), Err(CommandError::TooTired));
                    camp_both(app, cli, cli_events);
                    let mut plan2 = Vec::new();
                    let cmd2 =
                        crate::game::travel::next_travel(cli, &mut plan2, Some(dest)).unwrap();
                    press_hud(app, HudAction::Travel);
                    assert!(refused(app).is_empty());
                    cli_events.extend(cli.apply(cmd2).unwrap());
                } else {
                    assert!(refused(app).is_empty());
                    cli_events.extend(cli.apply(cmd).unwrap());
                }
                settle_queue(app);
            };

        // Helper: drop in, walk `max_steps` cells along `from -> to` in both Bevy and CLI.
        let walk_stretch = |app: &mut App,
                            cli: &mut CoreWorld,
                            cli_events: &mut Vec<Event>,
                            cli_bubble: &mut Option<Bubble>,
                            from: &str,
                            to: &str,
                            max_steps: usize| {
            // Drop in from strategy view if not already dropped in.
            if !app.world().resource::<ActiveBubble>().is_dropped_in() {
                press_hud(app, HudAction::ToggleMap);
                app.update();
                assert!(app.world().resource::<ActiveBubble>().is_dropped_in());
                *cli_bubble = Some(Bubble::drop_in(cli, &gen).unwrap());
            }
            let start = app.world().resource::<ActiveBubble>().party_cell().unwrap();
            assert_eq!(start, cli_bubble.as_ref().unwrap().party);
            let path = road_path_from(&gen, from, to, start, max_steps);
            for &cell in path.iter().skip(1) {
                // No roaming creatures: this walk is about the road.
                app.world_mut()
                    .resource_mut::<ActiveBubble>()
                    .0
                    .as_mut()
                    .unwrap()
                    .mobs
                    .clear();
                cli_bubble.as_mut().unwrap().mobs.clear();
                send_level(app, LevelAction::Step(cell));
                if refused(app).contains(&CommandError::TooTired) {
                    assert_eq!(
                        cli_bubble.as_mut().unwrap().step(cli, &gen, cell),
                        Err(BubbleError::Refused(CommandError::TooTired))
                    );
                    // Pull out, camp, rest, pack up, drop back in, and retry the step.
                    press_hud(app, HudAction::ToggleMap);
                    app.update();
                    cli_bubble.take().unwrap().pull_out(cli, &gen).unwrap();
                    camp_both(app, cli, cli_events);
                    press_hud(app, HudAction::ToggleMap);
                    app.update();
                    *cli_bubble = Some(Bubble::drop_in(cli, &gen).unwrap());
                    send_level(app, LevelAction::Step(cell));
                    assert!(refused(app).is_empty());
                    cli_events.extend(cli_bubble.as_mut().unwrap().step(cli, &gen, cell).unwrap());
                } else {
                    assert!(refused(app).is_empty());
                    cli_events.extend(cli_bubble.as_mut().unwrap().step(cli, &gen, cell).unwrap());
                }
                settle_queue(app);
                if cli.journey.is_none() {
                    break;
                }
            }
        };

        // --- Leg 1: Sthepenhall -> Falls (fast travel + drop in + walk + pull out + fast travel)
        press_hud(&mut app, HudAction::ToggleMap); // Pull out of Sthepenhall to strategy view
        app.update();
        fast_travel_once(&mut app, &mut cli, &mut cli_events, falls);
        if cli.journey.is_some() {
            walk_stretch(
                &mut app,
                &mut cli,
                &mut cli_events,
                &mut cli_bubble,
                "sthepenhall",
                "falls",
                80,
            );
            // Pull back out to strategy view.
            press_hud(&mut app, HudAction::ToggleMap);
            app.update();
            cli_bubble.take().unwrap().pull_out(&mut cli, &gen).unwrap();
        }
        while cli.party_at != falls || cli.journey.is_some() {
            fast_travel_once(&mut app, &mut cli, &mut cli_events, falls);
        }
        assert_eq!(app.world().resource::<GameWorld>().0.party_at, falls);

        // --- Leg 2: Falls -> Yhlgrym (fast travel partway, then drop in and walk on foot)
        fast_travel_once(&mut app, &mut cli, &mut cli_events, yhlgrym);
        if cli.journey.is_some() {
            walk_stretch(
                &mut app,
                &mut cli,
                &mut cli_events,
                &mut cli_bubble,
                "falls",
                "yhlgrym",
                120,
            );
            if cli.journey.is_some() {
                press_hud(&mut app, HudAction::ToggleMap);
                app.update();
                cli_bubble.take().unwrap().pull_out(&mut cli, &gen).unwrap();
                while cli.party_at != yhlgrym || cli.journey.is_some() {
                    fast_travel_once(&mut app, &mut cli, &mut cli_events, yhlgrym);
                }
            }
        }
        assert_eq!(app.world().resource::<GameWorld>().0.party_at, yhlgrym);

        // --- Leg 3: Yhlgrym -> Atzhaim (set out on foot from Yhlgrym, walk, pull out, fast travel)
        if !app.world().resource::<ActiveBubble>().is_dropped_in() {
            press_hud(&mut app, HudAction::ToggleMap);
            app.update();
            cli_bubble = Some(Bubble::drop_in(&cli, &gen).unwrap());
        }
        send_level(&mut app, LevelAction::SetOut(atzhaim));
        assert!(refused(&app).is_empty());
        cli_events.extend(
            cli_bubble
                .as_mut()
                .unwrap()
                .set_out(&mut cli, &gen, atzhaim)
                .unwrap(),
        );
        settle_queue(&mut app);

        walk_stretch(
            &mut app,
            &mut cli,
            &mut cli_events,
            &mut cli_bubble,
            "yhlgrym",
            "atzhaim",
            80,
        );
        // Pull back out and fast-travel the rest of the way into Atzhaim.
        press_hud(&mut app, HudAction::ToggleMap);
        app.update();
        cli_bubble.take().unwrap().pull_out(&mut cli, &gen).unwrap();
        while cli.party_at != atzhaim || cli.journey.is_some() {
            fast_travel_once(&mut app, &mut cli, &mut cli_events, atzhaim);
        }

        // Verify arrival, exact event equality with CLI, exact world state, and HUD clock.
        let bevy_world = &app.world().resource::<GameWorld>().0;
        assert_eq!(bevy_world.party_at, atzhaim);
        assert!(bevy_world.journey.is_none());
        let seen = &app.world().resource::<SeenEvents>().0;
        assert_eq!(seen, &cli_events, "Bevy events must match CLI events");
        assert!(bevy_world == &cli, "Bevy final world must match CLI world");

        let final_time = format!("{}, {:02}:{:02}", cli.date, cli.hour, cli.minute);
        let hud = hud_string(&mut app);
        assert!(hud.contains("At Atzhaim"), "{hud}");
        assert!(hud.contains(&final_time), "{hud}");
    }
}
