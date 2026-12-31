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
//! - **Aiming.** A strike goes to what the middle of the view is over
//!   ([`aimed`]), and a bow stays drawn while the button is held. [`LOCK_KEY`]
//!   holds the view on a foe ([`Lock`]).
//! - **Taking hold.** [`GRAB_KEY`] reaches for whoever is right in front
//!   ([`varif_core::combat::live::Grip`]). With someone in hand the left
//!   button throws them down, the right one held tells them to give up, and
//!   the key lets them go. They go where the player looks.
//! - **Riding.** On horseback the player goes as fast as the horse, and
//!   [`GET_DOWN_KEY`] gets everyone down.
//! - **Spirits.** [`WARD_KEY`] raises a ward, [`NAME_KEY`] calls a friend's
//!   name, which wards them, and [`RITE_KEY`] speaks the rite at the spirit the
//!   view is on ([`Words`]).
//! - **Changing weapons.** [`WEAPON_KEY`] takes the next weapon of the
//!   party's in hand ([`change_weapon`]). The packs, the journal and the other
//!   pages open as they do out of a fight, which waits meanwhile.
//! - **Pausing.** Space stops and starts the time. Everything waits, the
//!   camera comes loose ([`crate::render::view3d::skirmish`]) and the pointer
//!   comes back.
//! - **Orders.** The player's people fight as they were last told
//!   ([`varif_core::combat::live::Style`]). [`STYLE_KEYS`] tell the one that
//!   is chosen, or all of them, how to; [`STRIKE_KEY`] sends them at a foe;
//!   and [`CHOOSE_KEY`] chooses the next. Paused, the mouse does as much
//!   ([`crate::render::view3d::orders`]).
//! - **Letting go.** [`LET_GO_KEY`] calls off the chase of those who run,
//!   once they are far enough off. Nothing else ends it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::math::DVec2;
use bevy::prelude::*;
use varif_core::combat::live::{
    Footing, Hand, Spot, Style, Tell, Way, Words, CELL, TICKS_PER_SECOND,
};
use varif_core::combat::{ActiveFight, ActorKey, Side, Stands};
use varif_core::space::ChunkCoord;
use varif_core::{Bubble, Chunk, Event, World as VarifWorld, WorldCell, WorldGen};

use super::commands::{CommandRefused, CoreEvent, GameCommand};
use super::level::{ActiveBubble, FreeWalk, WorldGround};
use super::playback::PlaybackQueue;
use super::travel::{MapOpen, OpenPages};
use super::world_res::GameWorld;
use crate::render::view3d::ground::party_offset;
use crate::render::view3d::look::PointerMode;
use crate::render::view3d::rig::CameraRig;
use crate::render::view3d::skirmish::FreeCamera;
use crate::render::view3d::terrain::CELL_METRES;
use crate::render::view3d::townsfolk::{Townsperson, Walker};
use crate::settings::Settings;

/// Stops and starts the time in a fight.
pub const PAUSE_KEY: KeyCode = KeyCode::Space;

/// Calls off the chase of those who run.
pub const LET_GO_KEY: KeyCode = KeyCode::KeyL;

/// Holds the view on a foe, or lets it go again.
pub const LOCK_KEY: KeyCode = KeyCode::Tab;

/// Takes hold of someone, or lets go again.
pub const GRAB_KEY: KeyCode = KeyCode::KeyE;

/// Gets down from the horse, with everyone who rides along.
pub const GET_DOWN_KEY: KeyCode = KeyCode::KeyH;

/// Raises a ward against spirits.
pub const WARD_KEY: KeyCode = KeyCode::KeyQ;

/// Speaks the rite at the spirit the view is on.
pub const RITE_KEY: KeyCode = KeyCode::KeyR;

/// Calls the name of whom the player's orders go to, or of the nearest friend.
pub const NAME_KEY: KeyCode = KeyCode::KeyX;

/// Takes the next weapon in hand.
pub const WEAPON_KEY: KeyCode = KeyCode::KeyZ;

/// Tells the player's people how to fight, in the order of [`Style::ALL`].
pub const STYLE_KEYS: [KeyCode; 4] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
];

/// Sends them at the foe the view is on.
pub const STRIKE_KEY: KeyCode = KeyCode::KeyF;

/// Chooses the next of them to tell, and after the last all of them.
pub const CHOOSE_KEY: KeyCode = KeyCode::KeyG;

/// How far apart those sent to one place stand, in cells.
const ABREAST: i64 = 2;

/// How far the mouse goes sideways in one sweep, in pixels, to pass the lock
/// to the next foe that way, and the seconds a sweep may take. PLACEHOLDERS.
const SWEEP: f32 = 220.0;
const SWEEP_SECONDS: f32 = 0.25;

/// How near the next foe must be for the lock to pass to them when the last
/// one goes down, in cells.
const NEXT_WITHIN: f64 = 8.0;

/// How far off the point is that the player aims at when nobody is under it,
/// in cells.
const AIMS_AT: f64 = 12.0;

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
    grab: bool,
    speak: Option<Words>,
    get_down: bool,
    hold: bool,
    guard: bool,
    sprint: bool,
    let_go: bool,
    /// The foe the view is held on.
    pub lock: Option<ActorKey>,
    /// Whom a blow would strike if it landed now.
    pub in_the_way: Vec<ActorKey>,
    /// Whom the player's orders go to: one of their people, or all.
    pub chosen: Option<ActorKey>,
    /// Orders not yet given.
    tells: Vec<Tell>,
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

    /// The player tells the chosen what to do.
    pub fn tell(&mut self, what: Tell) {
        self.tells.push(what);
    }

    /// Whom an order goes to now, of those in `active` who take any.
    pub fn told(&self, active: &ActiveFight) -> Vec<ActorKey> {
        let live = active.live.iter();
        live.flat_map(|live| {
            let all = live.bodies.keys().copied();
            all.filter(|key| live.takes_orders(&active.fight, *key))
        })
        .filter(|key| self.chosen.is_none_or(|chosen| chosen == *key))
        .collect()
    }

    /// Where `key` is now, between the last tick and the next, in cells from
    /// the world's corner.
    pub fn place(&self, key: ActorKey, at: Spot) -> DVec2 {
        let before = self.before.get(&key).copied().unwrap_or(at);
        cells_of(before).lerp(cells_of(at), f64::from(self.share()))
    }
}

/// `spot` in cells from the world's corner.
pub fn cells_of(spot: Spot) -> DVec2 {
    DVec2::new(spot.x as f64, spot.y as f64) / CELL as f64
}

/// True while a fight in real time is on and nobody has won it.
pub fn is_live(world: &VarifWorld) -> bool {
    world.fight_goes_on_live()
}

/// The way from `from` to `to`, both in cells, clockwise from north in
/// degrees.
pub fn bearing(from: DVec2, to: DVec2) -> f32 {
    let way = to - from;
    way.x.atan2(-way.y).to_degrees().rem_euclid(360.0) as f32
}

/// How far `yaw` must turn to look along `to`, in degrees, -180 to 180.
fn turn_to(yaw: f32, to: f32) -> f32 {
    (to - yaw + 180.0).rem_euclid(360.0) - 180.0
}

/// The heading at which a camera `aside` cells to the right of `player` has
/// `target` in the middle of its view.
pub fn sighted(player: DVec2, target: DVec2, aside: f64) -> f32 {
    let far = player.distance(target).max(aside * 1.5);
    let turn = if far > 0.0 { (aside / far).asin() } else { 0.0 };
    (bearing(player, target) - turn.to_degrees() as f32).rem_euclid(360.0)
}

/// Where the player at `player` aims, in cells, with a camera `aside` cells
/// to their right that heads along `yaw`: at the nearest of `bodies`, each
/// with its girth, that the middle of the view is over, or at the open ground
/// ahead.
pub fn aimed(
    player: DVec2,
    aside: f64,
    yaw: f32,
    bodies: impl Iterator<Item = (DVec2, f64)>,
) -> DVec2 {
    let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
    let (ahead, right) = (DVec2::new(sin, -cos), DVec2::new(cos, sin));
    let eye = player + right * aside;
    let far = bodies
        .filter_map(|(at, girth)| {
            let far = (at - eye).dot(ahead);
            let off = (at - eye).dot(right).abs();
            (far > 0.0 && off <= girth).then_some(far)
        })
        .min_by(f64::total_cmp);
    eye + ahead * far.unwrap_or(AIMS_AT)
}

/// The foes the lock may go to, with where they are now in cells: those of
/// `active` still on their feet.
fn foes<'a>(
    active: &'a ActiveFight,
    skirmish: &'a Skirmish,
) -> impl Iterator<Item = (ActorKey, DVec2)> + 'a {
    let live = active.live.iter();
    live.flat_map(|live| &live.bodies)
        .filter_map(|(&key, body)| {
            let foe = active.fight.fighter(key)?;
            let up = foe.is_up() && foe.side != Side::PARTY;
            up.then(|| (key, skirmish.place(key, body.at)))
        })
}

/// Reads [`LOCK_KEY`] and the sweeps of the mouse, and passes the lock on
/// when whoever it is on goes down. While the fight is paused the key takes
/// whomever the camera follows.
#[allow(clippy::too_many_arguments)]
pub(super) fn hold_the_lock(
    time: Res<Time>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    motion: Option<Res<AccumulatedMouseMotion>>,
    (rig, free): (Option<Res<CameraRig>>, Option<Res<FreeCamera>>),
    game: Res<GameWorld>,
    pages: OpenPages,
    mut swept: Local<(f32, f32)>,
    mut skirmish: ResMut<Skirmish>,
) {
    let active = game.0.fight.as_ref().filter(|_| is_live(&game.0));
    let me = active.and_then(|active| {
        let live = active.live.as_ref()?;
        Some(skirmish.place(live.player?, live.bodies.get(&live.player?)?.at))
    });
    let (Some(active), Some(me)) = (active, me) else {
        if skirmish.lock.is_some() {
            skirmish.lock = None;
        }
        return;
    };
    let yaw = rig.map_or(0.0, |rig| rig.yaw);
    let foes: Vec<(ActorKey, DVec2)> = foes(active, &skirmish).collect();
    let mut lock = skirmish.lock;
    let pressed = !pages.any() && keys.as_ref().is_some_and(|k| k.just_pressed(LOCK_KEY));
    // How far off the middle of the view, a cell off counting as 3 degrees.
    let off = |at: DVec2| turn_to(yaw, bearing(me, at)).abs() + 3.0 * me.distance(at) as f32;
    let nearest = |by: &dyn Fn(DVec2) -> f32| {
        foes.iter()
            .min_by(|a, b| by(a.1).total_cmp(&by(b.1)))
            .map(|(key, _)| *key)
    };
    if pressed && skirmish.paused {
        let followed = free.and_then(|free| free.follows);
        lock = followed.filter(|key| foes.iter().any(|(foe, _)| foe == key));
    } else if pressed {
        lock = match lock {
            Some(_) => None,
            None => nearest(&off),
        };
    }
    if let Some(gone) = lock.filter(|key| foes.iter().all(|(foe, _)| foe != key)) {
        // On to the next, if one is near and still means it.
        let far = |at: DVec2| me.distance(at) as f32;
        lock = nearest(&far).filter(|key| {
            let at = foes.iter().find(|(foe, _)| foe == key).map(|(_, at)| *at);
            let near = at.is_some_and(|at| me.distance(at) <= NEXT_WITHIN);
            *key != gone && near && !active.fight.ai.broken.contains(key)
        });
    }
    let (went, since) = *swept;
    let moved = motion.map_or(0.0, |motion| motion.delta.x);
    let since = since + time.delta_secs();
    *swept = if since > SWEEP_SECONDS || moved * went < 0.0 {
        (moved, 0.0)
    } else {
        (went + moved, since)
    };
    if let (Some(from), false) = (lock, skirmish.paused) {
        if swept.0.abs() >= SWEEP {
            let side = swept.0.signum();
            *swept = (0.0, 0.0);
            let at = foes.iter().find(|(foe, _)| *foe == from).map(|(_, at)| *at);
            let from_way = at.map_or(yaw, |at| bearing(me, at));
            let next = foes
                .iter()
                .filter(|(key, _)| *key != from)
                .map(|(key, at)| (turn_to(from_way, bearing(me, *at)) * side, *key))
                .filter(|(turn, _)| *turn > 0.0)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            lock = next.map_or(lock, |(_, key)| Some(key));
        }
    }
    // Someone in hand goes where the player looks, not the other way round.
    let gripped = active.live.as_ref().and_then(|live| live.grip);
    let lock = lock.filter(|key| gripped.is_none_or(|grip| grip.of != *key));
    if skirmish.lock != lock {
        skirmish.lock = lock;
    }
    let pressed = |key| !pages.any() && keys.as_ref().is_some_and(|k| k.just_pressed(key));
    if let Some(foe) = lock
        .or_else(|| nearest(&off))
        .filter(|_| pressed(STRIKE_KEY))
    {
        skirmish.tell(Tell::Strike(foe));
    }
    if pressed(RITE_KEY) && !skirmish.paused {
        let spirit = |key: &ActorKey| active.fight.fighters[key].spirit.is_some();
        let seen = foes.iter().filter(|(key, _)| spirit(key));
        let seen = seen.min_by(|a, b| off(a.1).total_cmp(&off(b.1)));
        let over = lock.filter(spirit).or(seen.map(|(key, _)| *key));
        skirmish.speak = over.map(Words::Rite).or(skirmish.speak);
    }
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

/// The player puts away what they fight with and takes the next weapon.
pub fn change_weapon(
    world: &VarifWorld,
    commands: &mut MessageWriter<GameCommand>,
    refused: &mut MessageWriter<CommandRefused>,
) {
    match world.next_weapon(None) {
        Ok(change) => {
            commands.write_batch(change.into_iter().map(GameCommand));
        }
        Err(error) => {
            refused.write(CommandRefused(error));
        }
    }
}

/// Reads the player's hands: see the module.
#[allow(clippy::too_many_arguments)]
pub(super) fn read_hands(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    mut pointer: Option<ResMut<PointerMode>>,
    game: Res<GameWorld>,
    pages: OpenPages,
    mut read: Local<bool>,
    mut skirmish: ResMut<Skirmish>,
    (mut commands, mut refused): (MessageWriter<GameCommand>, MessageWriter<CommandRefused>),
) {
    let shown = !pages.any();
    let was_read = std::mem::replace(&mut *read, !shown);
    let active = game.0.fight.as_ref().filter(|_| is_live(&game.0));
    let Some(active) = active else {
        return;
    };
    let pressed = |key| keys.as_ref().is_some_and(|keys| keys.just_pressed(key));
    if let Some(pointer) = pointer.as_mut().filter(|_| was_read && shown) {
        // Back from a page, the fight goes on at once.
        if !skirmish.paused {
            pointer.set_if_neq(PointerMode::Look);
        }
    }
    if shown && pressed(WEAPON_KEY) {
        change_weapon(&game.0, &mut commands, &mut refused);
    }
    if shown && pressed(PAUSE_KEY) {
        skirmish.paused = !skirmish.paused;
        if let Some(pointer) = pointer.as_mut() {
            pointer.set_if_neq(if skirmish.paused {
                PointerMode::Cursor
            } else {
                PointerMode::Look
            });
        }
    }
    let chosen = skirmish.chosen;
    if chosen.is_some() && skirmish.told(active).is_empty() {
        skirmish.chosen = None;
    }
    if shown && pressed(CHOOSE_KEY) {
        skirmish.chosen = None;
        let all = skirmish.told(active);
        let next = all.iter().find(|key| chosen.is_none_or(|was| **key > was));
        skirmish.chosen = next.copied();
    }
    for (key, style) in STYLE_KEYS.into_iter().zip(Style::ALL) {
        if shown && pressed(key) {
            skirmish.tell(Tell::Fight(style));
        }
    }
    skirmish.let_go |= shown && pressed(LET_GO_KEY);
    // The click that takes hold of the view is not a blow.
    let looking = pointer.is_some_and(|p| *p == PointerMode::Look && !p.is_changed());
    let held = |button| buttons.as_ref().is_some_and(|b| b.pressed(button));
    let struck = |button| buttons.as_ref().is_some_and(|b| b.just_pressed(button));
    let fighting = looking && shown && !skirmish.paused;
    skirmish.hold = fighting && held(MouseButton::Left);
    // Kept until a tick has seen it, however short the press.
    skirmish.strike |= fighting && struck(MouseButton::Left);
    skirmish.grab |= fighting && pressed(GRAB_KEY);
    let goes_on = shown && !skirmish.paused;
    skirmish.get_down |= goes_on && pressed(GET_DOWN_KEY);
    if goes_on && pressed(WARD_KEY) {
        skirmish.speak = Some(Words::Ward);
    } else if goes_on && pressed(NAME_KEY) {
        let bodies = active.live.as_ref().map(|live| &live.bodies);
        let at = |key: ActorKey| Some(bodies?.get(&key)?.at);
        let me = active.live.as_ref().and_then(|live| at(live.player?));
        let friends = skirmish.told(active).into_iter();
        let nearest = friends.min_by_key(|key| Some(me?.distance(at(*key)?)));
        skirmish.speak = nearest.map(Words::Name).or(skirmish.speak);
    }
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
    free: Option<Res<'w, FreeCamera>>,
    models: Query<'w, 's, (&'static Townsperson, &'static Walker)>,
}

impl WhereTheyStand<'_, '_> {
    fn player(&self, bubble: &Bubble) -> Spot {
        spot_of(bubble.party, party_offset(&self.walk, bubble.party))
    }

    fn facing(&self) -> Way {
        way_of(self.rig.as_ref().map_or(0.0, |rig| rig.yaw))
    }

    /// Where the player's blows go: to whom the view is held on, or to what
    /// is in the middle of it.
    fn aim(&self, bubble: &Bubble, active: &ActiveFight, skirmish: &Skirmish) -> Way {
        let Some(rig) = self.rig.as_deref() else {
            return self.facing();
        };
        if active.live.as_ref().is_some_and(|live| live.grip.is_some()) {
            return self.facing();
        }
        let me = cells_of(self.player(bubble));
        let aside = self.free.as_ref().map_or(0.0, |free| free.aside(rig.mode));
        let aside = f64::from(aside / CELL_METRES);
        let locked = foes(active, skirmish).find(|(key, _)| Some(*key) == skirmish.lock);
        let at = match locked {
            Some((_, at)) => at,
            None => aimed(
                me,
                aside,
                rig.yaw,
                foes(active, skirmish).map(|(key, at)| {
                    let size = active.fight.fighters[&key].size;
                    (at, 0.3 + 0.3 * f64::from(size.saturating_sub(1)))
                }),
            ),
        };
        way_of(bearing(me, at))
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
            pointer.set_if_neq(if saved {
                PointerMode::Cursor
            } else {
                PointerMode::Look
            });
        }
    }
}

/// Gives the chosen the orders the player has for them. Those sent to one
/// place stand abreast there.
fn give_the_orders(world: &mut VarifWorld, skirmish: &mut Skirmish) -> Vec<CommandRefused> {
    let mut refused = Vec::new();
    for what in std::mem::take(&mut skirmish.tells) {
        let Some(active) = &world.fight else {
            break;
        };
        let told = skirmish.told(active);
        let player = active.live.as_ref().and_then(|live| {
            let player = live.bodies.get(&live.player?)?;
            Some(player.at)
        });
        let last = told.len() as i64 - 1;
        for (n, key) in told.into_iter().enumerate() {
            let what = match what {
                Tell::Go(to) => {
                    let way = player.and_then(|from| Way::between(from, to));
                    let aside = (2 * n as i64 - last) * ABREAST * CELL / 2;
                    Tell::Go(way.map_or(to, |way| to.along(way.turned(2), aside)))
                }
                what => what,
            };
            if let Err(error) = world.tell(key, what) {
                refused.push(CommandRefused(error));
            }
        }
    }
    refused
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
    refused.write_batch(give_the_orders(&mut game.0, &mut skirmish));
    if skirmish.paused || pages.any() {
        return;
    }
    let facing = game
        .0
        .fight
        .as_ref()
        .map_or(Way::EAST, |active| stand.aim(bubble, active, &skirmish));
    let hand = |strike, grab| Hand {
        at: stand.player(bubble),
        facing,
        strike,
        grab,
        speak: None,
        get_down: false,
        hold: skirmish.hold,
        guard: skirmish.guard,
        sprint: skirmish.sprint,
    };
    // A press counts for one tick.
    let hands = [false, true].map(|grab| [false, true].map(|strike| hand(strike, grab)));
    skirmish.spare += time.delta_secs().min(LONGEST_FRAME);
    let footing = around.on(bubble, &ground);
    while skirmish.spare >= 1.0 / TICKS_PER_SECOND as f32 && is_live(&game.0) {
        skirmish.spare -= 1.0 / TICKS_PER_SECOND as f32;
        let live = game.0.fight.as_ref().and_then(|a| a.live.as_ref());
        skirmish.before = live
            .map(|live| live.bodies.iter().map(|(k, b)| (*k, b.at)).collect())
            .unwrap_or_default();
        let strike = std::mem::take(&mut skirmish.strike);
        let grab = std::mem::take(&mut skirmish.grab);
        let hand = Hand {
            speak: skirmish.speak.take(),
            get_down: std::mem::take(&mut skirmish.get_down),
            ..hands[usize::from(grab)][usize::from(strike)]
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
    let active = game.0.fight.as_ref();
    let live = active.and_then(|active| Some((active, active.live.as_ref()?)));
    let in_the_way = live.map_or_else(Vec::new, |(active, live)| live.in_the_way(&active.fight));
    if skirmish.in_the_way != in_the_way {
        skirmish.in_the_way = in_the_way;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Over the shoulder too, a blow goes to what the middle of the view is
    /// over, and a view held on someone has them there.
    #[test]
    fn the_middle_of_the_view_is_what_the_player_strikes_at() {
        let me = DVec2::new(850_000.5, 940_000.5);
        let foe = me + DVec2::new(2.0, -6.0);
        let behind = me - DVec2::new(2.0, -6.0);
        for aside in [0.0, 0.55] {
            let yaw = sighted(me, foe, aside);
            let bodies = [(behind, 0.3), (foe, 0.3)];
            let at = aimed(me, aside, yaw, bodies.into_iter());
            assert!(at.distance(foe) < 0.01, "{at} for {foe}");
            // Looking past them is not looking at them.
            let past = aimed(me, aside, yaw + 10.0, bodies.into_iter());
            assert!(past.distance(foe) > 1.0);
        }
    }
}
