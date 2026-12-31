//! Fights in real time on the ground the party walks
//! ([`varif_core::combat::live`]), where the party is dropped in.
//!
//! - **Beginning.** A fight that begins, or a save made in one, is laid out
//!   where everyone stands ([`start_on_the_ground`]). One that cannot be
//!   fought this way yet, or with [`Settings::fights_live`] off, goes by
//!   rounds as before ([`varif_core::World::lay_fight_on_ground`]).
//! - **Playing.** The player walks as they always do
//!   ([`super::level::FreeWalk`]), at the pace the fight leaves them. The
//!   left button strikes or shoots the way they look, the right one guards,
//!   and Shift sprints. The core plays a tick for every twentieth of a second
//!   that passes ([`fight_on`]).
//! - **Pausing.** Space stops and starts the time. Everything waits, and the
//!   camera comes loose ([`crate::render::view3d::skirmish`]).
//! - **Letting go.** [`LET_GO_KEY`] calls off the chase of those who run,
//!   once they are far enough off. Nothing else ends it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use varif_core::combat::live::{Footing, Hand, Spot, Way, CELL, TICKS_PER_SECOND};
use varif_core::combat::{ActorKey, Stands};
use varif_core::space::ChunkCoord;
use varif_core::{Bubble, Chunk, Event, World as VarifWorld, WorldCell, WorldGen};

use super::commands::{CommandRefused, CoreEvent};
use super::level::{ActiveBubble, FreeWalk, WorldGround};
use super::playback::PlaybackQueue;
use super::travel::{MapOpen, OpenPages};
use super::world_res::GameWorld;
use crate::render::view3d::ground::party_offset;
use crate::render::view3d::look::PointerMode;
use crate::render::view3d::rig::CameraRig;
use crate::render::view3d::townsfolk::{Townsperson, Walker};
use crate::settings::Settings;

/// Stops and starts the time in a fight.
pub const PAUSE_KEY: KeyCode = KeyCode::Space;

/// Calls off the chase of those who run.
pub const LET_GO_KEY: KeyCode = KeyCode::KeyL;

/// The most real time one frame plays, in seconds: a frame that took longer
/// is not made up for.
const LONGEST_FRAME: f32 = 0.25;

/// The fight in real time as the player has it.
#[derive(Resource, Clone, Debug, Default)]
pub struct Skirmish {
    pub paused: bool,
    /// Real time not yet played, in seconds: less than a tick.
    spare: f32,
    strike: bool,
    guard: bool,
    sprint: bool,
    let_go: bool,
    /// Where everyone stood a tick ago.
    before: BTreeMap<ActorKey, Spot>,
    /// The fight this is about.
    of: Option<u32>,
}

impl Skirmish {
    /// How far the fight is from the last tick to the next, 0 to 1.
    pub fn share(&self) -> f32 {
        (self.spare * TICKS_PER_SECOND as f32).clamp(0.0, 1.0)
    }

    /// The player lets go those who run ([`LET_GO_KEY`]).
    pub fn call_off(&mut self) {
        self.let_go = true;
    }

    /// Where `key` is now, between the last tick and the next, in cells from
    /// the world's corner.
    pub fn place(&self, key: ActorKey, at: Spot) -> bevy::math::DVec2 {
        let cells = |spot: Spot| bevy::math::DVec2::new(spot.x as f64, spot.y as f64) / CELL as f64;
        let before = self.before.get(&key).copied().unwrap_or(at);
        cells(before).lerp(cells(at), f64::from(self.share()))
    }
}

/// True while a fight in real time is on and nobody has won it.
pub fn is_live(world: &VarifWorld) -> bool {
    world.fights_live()
        && world
            .fight
            .as_ref()
            .is_some_and(|active| active.fight.outcome.is_none())
}

/// Where the player of a party at `cell`, `offset` cells from its middle,
/// stands.
fn spot_of(cell: WorldCell, offset: Vec2) -> Spot {
    let middle = Spot::middle(cell);
    Spot {
        x: middle.x + (f64::from(offset.x) * CELL as f64).round() as i64,
        y: middle.y + (f64::from(offset.y) * CELL as f64).round() as i64,
    }
}

/// The way a camera heading `yaw` degrees clockwise from north looks.
fn way_of(yaw: f32) -> Way {
    let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
    let whole = |part: f64| (part * 65_536.0).round() as i64;
    Way::of(whole(sin), whole(-cos)).unwrap_or(Way::EAST)
}

/// Reads the player's hands: see the module.
#[allow(clippy::too_many_arguments)]
pub(super) fn read_hands(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    pointer: Option<Res<PointerMode>>,
    game: Res<GameWorld>,
    pages: OpenPages,
    mut skirmish: ResMut<Skirmish>,
) {
    if !is_live(&game.0) {
        return;
    }
    let shown = !pages.any();
    let pressed = |key| keys.as_ref().is_some_and(|keys| keys.just_pressed(key));
    if shown && pressed(PAUSE_KEY) {
        skirmish.paused = !skirmish.paused;
    }
    skirmish.let_go |= shown && pressed(LET_GO_KEY);
    // The click that takes hold of the view is not a blow.
    let looking = pointer.is_some_and(|p| *p == PointerMode::Look && !p.is_changed());
    let held = |button| buttons.as_ref().is_some_and(|b| b.pressed(button));
    let struck = |button| buttons.as_ref().is_some_and(|b| b.just_pressed(button));
    let fighting = looking && shown && !skirmish.paused;
    // Kept until a tick has seen it, however short the press.
    skirmish.strike |= fighting && struck(MouseButton::Left);
    skirmish.guard = fighting && held(MouseButton::Right);
    skirmish.sprint = keys
        .as_ref()
        .is_some_and(|keys| keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
}

/// How fast the player walks now, of their usual pace: what the fight leaves
/// them, and nothing while it is paused or waits for its fallen. `None` out
/// of a fight in real time.
pub fn pace(world: &VarifWorld, skirmish: Option<&Skirmish>, sprint: bool) -> Option<f32> {
    let active = world.fight.as_ref()?;
    let live = active.live.as_ref()?;
    if !is_live(world) || skirmish.is_some_and(|skirmish| skirmish.paused) {
        return Some(0.0);
    }
    Some(live.pace(&active.fight, sprint) as f32 / 100.0)
}

/// Chunks kept of the ground outside the bubble, for those who run there.
const CHUNKS_KEPT: usize = 64;

/// The ground of a fight: the bubble's, and past it whatever is asked for.
#[derive(Default)]
pub(crate) struct Around {
    chunks: RefCell<BTreeMap<ChunkCoord, Chunk>>,
    generation: u32,
}

struct Ground<'a> {
    bubble: &'a Bubble,
    around: &'a Around,
    gen: &'a WorldGen,
}

impl Around {
    fn on<'a>(&'a mut self, bubble: &'a Bubble, ground: &'a WorldGround) -> Ground<'a> {
        let chunks = self.chunks.get_mut();
        if self.generation != ground.generation || chunks.len() > CHUNKS_KEPT {
            chunks.clear();
            self.generation = ground.generation;
        }
        Ground {
            bubble,
            around: self,
            gen: Arc::as_ref(&ground.gen),
        }
    }
}

impl Footing for Ground<'_> {
    fn at(&self, cell: WorldCell) -> Option<(i16, u8)> {
        if let Some(here) = self.bubble.cell(cell) {
            return Some(here);
        }
        let mut chunks = self.around.chunks.borrow_mut();
        let coord = cell.chunk();
        let chunk = chunks.entry(coord).or_insert_with(|| self.gen.chunk(coord));
        let (x, y) = cell.in_chunk();
        Some((chunk.height(x, y), chunk.flags(x, y)))
    }
}

/// Where the party and everyone round it stand, as they are drawn.
#[derive(SystemParam)]
pub(super) struct WhereTheyStand<'w, 's> {
    walk: Res<'w, FreeWalk>,
    rig: Option<Res<'w, CameraRig>>,
    models: Query<'w, 's, (&'static Townsperson, &'static Walker)>,
}

impl WhereTheyStand<'_, '_> {
    fn player(&self, bubble: &Bubble) -> Spot {
        spot_of(bubble.party, party_offset(&self.walk, bubble.party))
    }

    fn facing(&self) -> Way {
        way_of(self.rig.as_ref().map_or(0.0, |rig| rig.yaw))
    }

    fn stands(&self, bubble: &Bubble) -> Stands {
        let cells = bubble.people.iter();
        let mut people: BTreeMap<_, _> =
            cells.map(|&(id, cell)| (id, Spot::middle(cell))).collect();
        for (person, walker) in &self.models {
            let place = walker.place();
            people.insert(person.0, spot_of(place.cell, place.offset));
        }
        Stands {
            player: self.player(bubble),
            facing: self.facing(),
            people,
        }
    }
}

/// Lays a fight that has just begun on the ground round a party that is
/// dropped in: in real time where that can be, else by rounds.
#[allow(clippy::too_many_arguments)]
pub(super) fn start_on_the_ground(
    mut events: MessageReader<CoreEvent>,
    bubble: Res<ActiveBubble>,
    ground: Option<Res<WorldGround>>,
    settings: Option<Res<Settings>>,
    stand: WhereTheyStand,
    mut around: Local<Around>,
    mut map_open: Option<ResMut<MapOpen>>,
    mut pointer: Option<ResMut<PointerMode>>,
    mut skirmish: ResMut<Skirmish>,
    mut game: ResMut<GameWorld>,
) {
    let began = events
        .read()
        .any(|CoreEvent(event)| matches!(event, Event::FightBegan { .. }));
    let id = game.0.fight.as_ref().map(|active| active.fight.id);
    if id.is_none() {
        if skirmish.of.is_some() {
            *skirmish = Skirmish::default();
        }
        return;
    }
    if skirmish.of == id {
        return;
    }
    let (Some(bubble), Some(ground)) = (bubble.0.as_ref(), ground) else {
        return;
    };
    let saved = game.0.fights_live();
    // Met on the way, the fight began before the party stood on the ground.
    let wanted = settings.is_none_or(|settings| settings.fights_live());
    if wanted && game.0.may_fight_here() {
        let footing = around.on(bubble, &ground);
        game.0.fight_here(&footing, &stand.stands(bubble));
    } else if began {
        game.0.lay_fight_on_ground(bubble);
    }
    *skirmish = Skirmish {
        // A fight from a save waits for the player.
        paused: saved,
        of: id,
        ..default()
    };
    if game.0.fights_live() {
        if let Some(open) = map_open.as_mut() {
            open.set_if_neq(MapOpen(false));
        }
        if let Some(pointer) = pointer.as_mut() {
            pointer.set_if_neq(PointerMode::Look);
        }
    }
}

/// Plays the fight on by the time that has passed.
#[allow(clippy::too_many_arguments)]
pub(super) fn fight_on(
    time: Res<Time>,
    bubble: Res<ActiveBubble>,
    ground: Option<Res<WorldGround>>,
    pages: OpenPages,
    stand: WhereTheyStand,
    mut around: Local<Around>,
    mut queue: Option<ResMut<PlaybackQueue>>,
    mut skirmish: ResMut<Skirmish>,
    mut game: ResMut<GameWorld>,
    mut events: MessageWriter<CoreEvent>,
    mut refused: MessageWriter<CommandRefused>,
) {
    if !is_live(&game.0) {
        return;
    }
    // The card that says something was met would hold the party still.
    if let Some(queue) = queue.as_mut().filter(|queue| queue.0.busy()) {
        queue.0.settle();
    }
    let (Some(bubble), Some(ground)) = (bubble.0.as_ref(), ground) else {
        return;
    };
    if std::mem::take(&mut skirmish.let_go) {
        match game.0.let_them_go() {
            Ok(over) => {
                events.write_batch(over.into_iter().map(CoreEvent));
                return;
            }
            Err(error) => {
                refused.write(CommandRefused(error));
            }
        }
    }
    if skirmish.paused || pages.any() {
        return;
    }
    let hand = |strike| Hand {
        at: stand.player(bubble),
        facing: stand.facing(),
        strike,
        guard: skirmish.guard,
        sprint: skirmish.sprint,
    };
    let (press, rest) = (hand(true), hand(false));
    skirmish.spare += time.delta_secs().min(LONGEST_FRAME);
    let footing = around.on(bubble, &ground);
    while skirmish.spare >= 1.0 / TICKS_PER_SECOND as f32 && is_live(&game.0) {
        skirmish.spare -= 1.0 / TICKS_PER_SECOND as f32;
        let live = game.0.fight.as_ref().and_then(|a| a.live.as_ref());
        skirmish.before = live
            .map(|live| live.bodies.iter().map(|(k, b)| (*k, b.at)).collect())
            .unwrap_or_default();
        let hand = if std::mem::take(&mut skirmish.strike) {
            press
        } else {
            rest
        };
        match game.0.fight_on(&footing, &[hand]) {
            Ok(done) => {
                events.write_batch(done.into_iter().map(CoreEvent));
            }
            Err(error) => {
                refused.write(CommandRefused(error));
                return;
            }
        }
    }
}
