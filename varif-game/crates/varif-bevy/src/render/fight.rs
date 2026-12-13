//! The fight screen (combat spec C4): the planning screen and the playback
//! of each round, as placeholder bevy_ui over whichever view is under it.
//!
//! **Planning.** The field is drawn as a grid of cells. The range bands of
//! the chosen fighter (Engaged, Near, Far) tint the cells around it, and
//! each party fighter's planned path is marked. Below the field, each party
//! fighter has a timeline of the round's 6 sub-steps that says which order
//! runs on each. Tap one of the party to choose them, then tap a cell to
//! move there or a foe to strike it (closing in first when it is out of
//! reach). Defend, Hold, Flee and Yield add those orders; Undo and Clear
//! take them back. Go commits every plan at once ([`Command::SubmitPlans`])
//! and Auto lets the fight play out ([`Command::AutoResolve`]).
//!
//! The preview holds every target still: the enemy's orders are hidden
//! (Decided), so the screen cannot show what will happen, only what the
//! party means to do (combat spec 4.10).
//!
//! **Fates.** Once the party has won, each fallen foe waits for the
//! player's choice, one at a time: Kill, Rob, Capture or Leave
//! ([`Command::ChooseFate`], combat spec 7). The fight ends with the last.
//!
//! **Playback.** A played round arrives as events. The screen plays them
//! back one sub-step at a time, sliding each fighter along the cells it
//! entered, with a line saying what happened. Faster and Skip are view
//! settings; the world is already at the end of the round.
//!
//! The screen only reads the world and writes commands. ASSUMPTION: the
//! layout and colours are placeholders for Iyve's art.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::combat::{
    preview, ActorKey, Cell, CombatEvent, Fate, Fight, Order, Plan, RangeBand, Side, Standing,
    Struck, WhiffReason, RITE_REACH, SUB_STEPS,
};
use varif_core::{Command, Event, World as VarifWorld};

use super::hud::{BlocksTaps, BUTTON, INK};
use crate::game::{CommandRefused, CoreEvent, GameCommand, GameSet, GameWorld, Mode};
use crate::input::PointerGesture;

const STEPS: usize = SUB_STEPS as usize;

/// Real seconds one sub-step takes to play back at normal speed.
/// ASSUMPTION.
pub const BEAT_SECONDS: f32 = 0.5;
/// The playback speeds Faster steps through.
pub const SPEEDS: [f32; 3] = [1.0, 2.0, 4.0];

// ---- what the party means to do ---------------------------------------------

/// The party's plans for the round being planned, and who is chosen.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanBook {
    /// The fight and round these plans are for.
    pub at: Option<(u32, u32)>,
    pub orders: BTreeMap<ActorKey, Vec<Order>>,
    pub selected: Option<ActorKey>,
    /// What the screen says back after a tap or a refusal.
    pub note: Option<String>,
    /// The next foe tapped is spoken a rite at instead of struck (the Rite
    /// button), so a kryptid can be banished rather than its body slain.
    pub rite: bool,
}

/// The party's fighters still on their feet, in key order.
fn party(fight: &Fight) -> impl Iterator<Item = ActorKey> + '_ {
    fight
        .fighters
        .values()
        .filter(|f| f.side == Side::PARTY && f.is_up())
        .map(|f| f.key)
}

impl PlanBook {
    /// Starts afresh for a new fight or round, and keeps the choice on a
    /// fighter who can still act.
    pub fn follow(&mut self, fight: &Fight) {
        let at = (fight.id, fight.round);
        if self.at != Some(at) {
            *self = PlanBook {
                at: Some(at),
                ..PlanBook::default()
            };
        }
        let up = |key: ActorKey| fight.fighter(key).is_some_and(|f| f.is_up());
        if !self.selected.is_some_and(up) {
            self.selected = party(fight).next();
        }
        self.orders.retain(|key, _| up(*key));
    }

    /// The sub-steps the fixed-length orders of `orders` take.
    fn fixed_steps(fight: &Fight, key: ActorKey, orders: &[Order]) -> u32 {
        let ranged = fight.fighter(key).is_some_and(|f| f.weapon.is_ranged());
        orders
            .iter()
            .filter_map(|o| o.fixed_steps(ranged))
            .map(u32::from)
            .sum()
    }

    /// Adds `added` to the chosen fighter's plan, if it still fits in the
    /// round.
    pub fn push(&mut self, fight: &Fight, added: &[Order]) {
        let Some(key) = self.selected else {
            self.note = Some("Choose one of the party first.".into());
            return;
        };
        if added.contains(&Order::Flee) && fight.grid.exits.is_empty() {
            self.note = Some("There is no way out of this field.".into());
            return;
        }
        let mut orders = self.orders.get(&key).cloned().unwrap_or_default();
        orders.extend_from_slice(added);
        if Self::fixed_steps(fight, key, &orders) > u32::from(SUB_STEPS) {
            self.note = Some("That does not fit in the round.".into());
            return;
        }
        // Say so when the round runs out before the last order starts:
        // a windup that cannot land is dropped (combat spec 4.8).
        let ran = preview(fight, key, &orders)
            .map(|t| t.running.iter().flatten().copied().max())
            .unwrap_or_default();
        self.note = match ran {
            Some(last) if usize::from(last) + 1 >= orders.len() => None,
            _ => Some("The round runs out before the last order starts.".into()),
        };
        self.orders.insert(key, orders);
    }

    /// Takes back the chosen fighter's last order.
    pub fn undo(&mut self) {
        if let Some(orders) = self.selected.and_then(|key| self.orders.get_mut(&key)) {
            orders.pop();
        }
        self.note = None;
    }

    /// Takes back all of the chosen fighter's orders.
    pub fn clear(&mut self) {
        if let Some(key) = self.selected {
            self.orders.remove(&key);
        }
        self.note = None;
    }

    /// A tap on `cell`: one of the party chooses them, a foe is struck
    /// (closing in first if it is out of reach where the plan leaves the
    /// chosen fighter), and an open cell is walked to.
    pub fn tap(&mut self, fight: &Fight, cell: Cell) {
        let on = fight
            .fighters
            .values()
            .find(|f| f.is_up() && f.cell == cell);
        match on {
            Some(f) if f.side == Side::PARTY => {
                self.selected = Some(f.key);
                self.note = None;
            }
            Some(foe) => {
                let Some(me) = self.selected.and_then(|key| fight.fighter(key)) else {
                    self.note = Some("Choose one of the party first.".into());
                    return;
                };
                let orders = self.orders.get(&me.key).cloned().unwrap_or_default();
                let from = preview(fight, me.key, &orders).map_or(me.cell, |t| t.cells[STEPS]);
                // A weapon passes through a wraith: tapping one speaks a
                // rite at it instead (C7). After the Rite button any spirit,
                // a kryptid too, is spoken a rite at.
                if self.rite && foe.spirit.is_none() {
                    self.note = Some("A rite only answers a spirit.".into());
                    return;
                }
                let rite = std::mem::take(&mut self.rite);
                let (act, reach) = if me.can_harm(foe) && !rite {
                    let strike = Order::Attack {
                        target: foe.key,
                        heavy: false,
                    };
                    (strike, me.weapon.reach)
                } else {
                    (Order::Rite { target: foe.key }, RITE_REACH)
                };
                if reach.reaches(from, foe.cell) {
                    self.push(fight, &[act]);
                } else {
                    let close = Order::MoveToActor {
                        target: foe.key,
                        band: reach.min(RangeBand::Far),
                    };
                    self.push(fight, &[close, act]);
                }
            }
            None if fight.grid.walkable(cell) && self.selected.is_some() => {
                self.push(fight, &[Order::MoveToTile { cell }]);
            }
            None => {}
        }
    }

    /// Every party fighter's plan; one with none holds.
    pub fn plans(&self, fight: &Fight) -> BTreeMap<ActorKey, Plan> {
        party(fight)
            .map(|key| {
                let orders = self.orders.get(&key).cloned().unwrap_or_default();
                (key, Plan::of(orders))
            })
            .collect()
    }

    /// Which order runs on each of the round's sub-steps for `key`, as the
    /// preview has it.
    pub fn timeline(&self, fight: &Fight, key: ActorKey) -> [Option<Order>; STEPS] {
        let orders = self.orders.get(&key).cloned().unwrap_or_default();
        let mut out = [None; STEPS];
        if let Some(trace) = preview(fight, key, &orders) {
            for (slot, running) in out.iter_mut().zip(&trace.running[1..]) {
                *slot = running.and_then(|i| orders.get(usize::from(i)).copied());
            }
        }
        out
    }

    /// The cells `key`'s plan walks through, as the preview has it.
    pub fn path(&self, fight: &Fight, key: ActorKey) -> Vec<Cell> {
        let orders = self.orders.get(&key).cloned().unwrap_or_default();
        let Some(trace) = preview(fight, key, &orders) else {
            return Vec::new();
        };
        let mut cells: Vec<Cell> = Vec::new();
        for cell in &trace.cells[1..] {
            if cells.last() != Some(cell) && *cell != trace.cells[0] {
                cells.push(*cell);
            }
        }
        cells
    }
}

/// A short name for an order on a timeline slot.
pub fn order_label(order: Option<Order>) -> &'static str {
    match order {
        None => "",
        Some(Order::MoveToTile { .. }) => "Move",
        Some(Order::MoveToActor { .. }) => "Close",
        Some(Order::Attack { heavy: true, .. }) => "Heavy",
        Some(Order::Attack { .. }) => "Strike",
        Some(Order::Defend) => "Defend",
        Some(Order::Hold) => "Hold",
        Some(Order::Flee) => "Flee",
        Some(Order::Yield) => "Yield",
        Some(Order::Ward) => "Ward",
        Some(Order::Rite { .. }) => "Rite",
        Some(Order::Dismount) => "Dismount",
    }
}

// ---- what is shown --------------------------------------------------------------

/// One fighter as the screen shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub key: ActorKey,
    pub side: Side,
    pub cell: Cell,
    pub health: u32,
    pub max_health: u32,
    pub standing: Standing,
    pub name: String,
}

/// The field as the screen shows it. During playback it runs behind the
/// world, one sub-step at a time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
    pub fight: u32,
    pub width: u32,
    pub height: u32,
    pub blocked: BTreeSet<Cell>,
    pub exits: BTreeSet<Cell>,
    pub tokens: BTreeMap<ActorKey, Token>,
}

impl Board {
    /// The world's fight as it stands, if there is one.
    pub fn of(world: &VarifWorld) -> Option<Board> {
        let active = world.fight.as_ref()?;
        let fight = &active.fight;
        let tokens = fight
            .fighters
            .values()
            .map(|f| {
                let name = match active.mob_of(f.key) {
                    Some(mob) => mob.name().to_string(),
                    None => active
                        .person_of(f.key)
                        .and_then(|id| world.person(id))
                        .map_or_else(|| "?".to_string(), |p| p.name.clone()),
                };
                let token = Token {
                    key: f.key,
                    side: f.side,
                    cell: f.cell,
                    health: f.health,
                    max_health: f.max_health,
                    standing: f.standing,
                    name,
                };
                (f.key, token)
            })
            .collect();
        Some(Board {
            fight: fight.id,
            width: fight.grid.width,
            height: fight.grid.height,
            blocked: fight.grid.blocked.clone(),
            exits: fight.grid.exits.clone(),
            tokens,
        })
    }

    fn name(&self, key: ActorKey) -> &str {
        self.tokens.get(&key).map_or("?", |t| t.name.as_str())
    }
}

/// One sub-step of playback: who walked through which cells, what to say,
/// and the field at its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Beat {
    /// The round and the sub-step, 1 to 6.
    pub round: u32,
    pub n: u8,
    pub moves: BTreeMap<ActorKey, Vec<Cell>>,
    pub lines: Vec<String>,
    pub after: Board,
}

/// The beats of played round `round`, from the field at its start.
pub fn beats(start: &Board, round: u32, events: &[CombatEvent]) -> Vec<Beat> {
    let mut out: Vec<Beat> = Vec::new();
    let mut board = start.clone();
    for event in events {
        if let CombatEvent::SubStepBegan { n } = event {
            out.push(Beat {
                round,
                n: *n,
                moves: BTreeMap::new(),
                lines: Vec::new(),
                after: board.clone(),
            });
            continue;
        }
        let Some(beat) = out.last_mut() else {
            continue;
        };
        let say = |line: String, beat: &mut Beat| beat.lines.push(line);
        match event {
            CombatEvent::Moved { actor, cells } => {
                beat.moves.entry(*actor).or_default().extend(cells);
                if let (Some(token), Some(last)) = (board.tokens.get_mut(actor), cells.last()) {
                    token.cell = *last;
                }
            }
            CombatEvent::AttackResolved {
                attacker,
                target,
                hit,
                damage,
                struck,
            } => {
                let (a, t) = (board.name(*attacker), board.name(*target));
                let line = match (*hit, struck) {
                    (false, _) => format!("{a} misses {t}."),
                    (true, Struck::Health) => format!("{a} hits {t} for {damage}."),
                    (true, Struck::Resilience) => {
                        format!("{a} drains {damage} resilience from {t}.")
                    }
                    (true, Struck::MountHealth) => format!("{a} hits {t}'s horse for {damage}."),
                    (true, Struck::MountResilience) => {
                        format!("{a} drains {damage} resilience from {t}'s horse.")
                    }
                };
                if *struck == Struck::Health {
                    if let Some(token) = board.tokens.get_mut(target) {
                        token.health = token.health.saturating_sub(*damage);
                    }
                }
                say(line, beat);
            }
            CombatEvent::StrikeWhiffed {
                attacker,
                target,
                reason,
            } => {
                let (a, t) = (board.name(*attacker), board.name(*target));
                let line = match reason {
                    WhiffReason::OutOfReach => format!("{a} swings at {t}, who is out of reach."),
                    WhiffReason::PassedThrough => {
                        format!("{a}'s blow passes through {t}.")
                    }
                };
                say(line, beat);
            }
            CombatEvent::RiteResolved {
                actor,
                target,
                correct,
                damage,
            } => {
                let (a, t) = (board.name(*actor), board.name(*target));
                let line = if *correct {
                    format!("{a} speaks the rite over {t}, and it takes {damage}.")
                } else {
                    format!("{a} stumbles over the rite against {t}.")
                };
                if let Some(token) = board.tokens.get_mut(target) {
                    token.health = token.health.saturating_sub(*damage);
                }
                say(line, beat);
            }
            CombatEvent::Warded { actor, .. } => {
                say(format!("{} raises a ward.", board.name(*actor)), beat);
            }
            CombatEvent::Banished { actor } => {
                say(format!("{} is banished.", board.name(*actor)), beat);
            }
            CombatEvent::MountKilled { rider } => {
                say(
                    format!(
                        "{}'s horse is killed, and they are thrown.",
                        board.name(*rider)
                    ),
                    beat,
                );
            }
            CombatEvent::MountBolted { rider } => {
                say(format!("{}'s horse bolts.", board.name(*rider)), beat);
            }
            CombatEvent::Dismounted { actor } => {
                say(
                    format!("{} gets down from the horse.", board.name(*actor)),
                    beat,
                );
            }
            CombatEvent::Downed { actor } => {
                if let Some(token) = board.tokens.get_mut(actor) {
                    token.standing = Standing::Downed;
                }
                say(format!("{} is down.", board.name(*actor)), beat);
            }
            CombatEvent::Fled { actor } => {
                if let Some(token) = board.tokens.get_mut(actor) {
                    token.standing = Standing::Fled;
                }
                say(format!("{} runs from the fight.", board.name(*actor)), beat);
            }
            CombatEvent::Yielded { actor } => {
                if let Some(token) = board.tokens.get_mut(actor) {
                    token.standing = Standing::Yielded;
                }
                say(format!("{} gives up.", board.name(*actor)), beat);
            }
            CombatEvent::YieldRefused { actor, .. } => {
                say(
                    format!("{} tries to give up and is refused.", board.name(*actor)),
                    beat,
                );
            }
            CombatEvent::Wounded { actor, severity } => {
                say(
                    format!("{} takes a {} wound.", board.name(*actor), severity.name()),
                    beat,
                );
            }
            CombatEvent::MoveBlocked { actor, cell } => {
                if let Some(token) = board.tokens.get_mut(actor) {
                    token.cell = *cell;
                }
            }
            _ => {}
        }
        beat.after = board.clone();
    }
    out
}

/// Where a fighter is drawn a fraction `t` of the way through a beat that
/// starts on `from` and walks `cells`, in cells (x, y).
pub fn position(from: Cell, cells: &[Cell], t: f32) -> Vec2 {
    let mut points = vec![from];
    points.extend_from_slice(cells);
    let legs = (points.len() - 1) as f32;
    if legs == 0.0 {
        return Vec2::new(from.x as f32, from.y as f32);
    }
    let along = t.clamp(0.0, 1.0) * legs;
    let i = (along.floor() as usize).min(points.len() - 2);
    let (a, b) = (points[i], points[i + 1]);
    let f = along - i as f32;
    let a = Vec2::new(a.x as f32, a.y as f32);
    let b = Vec2::new(b.x as f32, b.y as f32);
    a + (b - a) * f
}

/// The fight screen's state: the field shown, the beats still to play,
/// and the playback settings.
#[derive(Resource, Clone, Debug, Default)]
pub struct FightScreen {
    pub board: Option<Board>,
    pub queue: VecDeque<Beat>,
    /// How far through the first beat of the queue, 0 to 1.
    pub t: f32,
    /// Which of [`SPEEDS`] plays.
    pub speed: usize,
    /// The last lines said.
    pub log: Vec<String>,
}

impl FightScreen {
    /// True while a round is being played back.
    pub fn playing(&self) -> bool {
        !self.queue.is_empty()
    }

    /// The field at the end of what is queued.
    fn tail(&self) -> Option<&Board> {
        self.queue.back().map(|b| &b.after).or(self.board.as_ref())
    }

    /// Ends the beat being played.
    fn finish_beat(&mut self) {
        if let Some(beat) = self.queue.pop_front() {
            self.log.extend(beat.lines);
            let keep = self.log.len().saturating_sub(4);
            self.log.drain(..keep);
            self.board = Some(beat.after);
        }
        self.t = 0.0;
    }

    /// Plays every queued beat at once.
    pub fn skip(&mut self) {
        while self.playing() {
            self.finish_beat();
        }
    }
}

/// Keeps the screen in step with the world: queues the beats of each played
/// round, shows the world's field when nothing is playing, and keeps the
/// plans to the round being planned.
fn follow_fight(
    game: Res<GameWorld>,
    mut events: MessageReader<CoreEvent>,
    mut refused: MessageReader<CommandRefused>,
    mut screen: ResMut<FightScreen>,
    mut book: ResMut<PlanBook>,
) {
    let mut played = false;
    for CoreEvent(event) in events.read() {
        match event {
            Event::FightRound { round, events, .. } => {
                let Some(start) = screen.tail().cloned() else {
                    continue;
                };
                let round = beats(&start, *round, events);
                screen.queue.extend(round);
                played = true;
            }
            Event::FightBegan { .. } => {
                screen.log.clear();
            }
            _ => {}
        }
    }
    for CommandRefused(error) in refused.read() {
        if game.0.fight.is_some() {
            book.note = Some(error.to_string());
        }
    }
    if !played && !screen.playing() {
        let board = Board::of(&game.0);
        if screen.board != board {
            screen.board = board;
        }
    }
    if let Some(active) = &game.0.fight {
        book.follow(&active.fight);
    }
}

fn play_beats(time: Res<Time>, mut screen: ResMut<FightScreen>) {
    if !screen.playing() {
        return;
    }
    let speed = SPEEDS[screen.speed.min(SPEEDS.len() - 1)];
    screen.t += time.delta_secs() * speed / BEAT_SECONDS;
    while screen.t >= 1.0 && screen.playing() {
        let left = screen.t - 1.0;
        screen.finish_beat();
        screen.t = left;
    }
}

// ---- the panel -------------------------------------------------------------------

/// The fight screen's panel, over the whole window.
#[derive(Component)]
pub struct FightPanel;

/// The line along the top: a hint, a refusal or what just happened.
#[derive(Component)]
pub struct FightStatus;

/// The box the field is drawn in.
#[derive(Component)]
pub struct FieldBox;

/// One cell of the field.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldCell(pub Cell);

/// One fighter on the field.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldToken(pub ActorKey);

/// A fighter's health bar.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HealthBar(pub ActorKey);

/// The box the timelines are laid out in.
#[derive(Component)]
pub struct TimelineBox;

/// One party fighter's timeline row, its name and its slots.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimelineRow(pub ActorKey);

/// One sub-step of a timeline: the fighter and the sub-step, 0 to 5.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimelineSlot(pub ActorKey, pub usize);

/// A button on the fight screen and what it does.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FightButton {
    Defend,
    Hold,
    Flee,
    Yield,
    /// Raise a ward against spirits (C7).
    Ward,
    /// Speak a rite at the next spirit tapped, a kryptid too (C7).
    Rite,
    /// Get down from the horse (C7).
    Dismount,
    Undo,
    Clear,
    /// Commit every plan.
    Go,
    /// Let the fight play out.
    Auto,
    /// Play the rest of the playback at once.
    Skip,
    /// Step the playback speed.
    Faster,
    /// What happens to the fallen foe whose fate is due.
    Fate(Fate),
}

/// What the fight screen is doing, for which buttons show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    Planning,
    Playing,
    /// The party has won and a fallen foe's fate is due.
    Choosing,
}

impl Moment {
    pub fn of(world: &VarifWorld, screen: &FightScreen) -> Moment {
        if screen.playing() {
            Moment::Playing
        } else if fate_due(world).is_some() {
            Moment::Choosing
        } else {
            Moment::Planning
        }
    }
}

/// The fallen foe whose fate the player chooses next: the first due.
pub fn fate_due(world: &VarifWorld) -> Option<ActorKey> {
    world.fight.as_ref()?.fates_due.iter().next().copied()
}

/// True when the fate due is an animal's.
fn animal_due(world: &VarifWorld) -> bool {
    let Some(active) = world.fight.as_ref() else {
        return false;
    };
    fate_due(world).is_some_and(|key| active.mobs.contains_key(&key))
}

impl FightButton {
    const ALL: [FightButton; 17] = [
        FightButton::Defend,
        FightButton::Hold,
        FightButton::Flee,
        FightButton::Yield,
        FightButton::Ward,
        FightButton::Rite,
        FightButton::Dismount,
        FightButton::Undo,
        FightButton::Clear,
        FightButton::Go,
        FightButton::Auto,
        FightButton::Skip,
        FightButton::Faster,
        FightButton::Fate(Fate::Kill),
        FightButton::Fate(Fate::Rob),
        FightButton::Fate(Fate::Capture),
        FightButton::Fate(Fate::Leave),
    ];

    fn label(self) -> &'static str {
        match self {
            FightButton::Defend => "Defend",
            FightButton::Hold => "Hold",
            FightButton::Flee => "Flee",
            FightButton::Yield => "Yield",
            FightButton::Ward => "Ward",
            FightButton::Rite => "Rite",
            FightButton::Dismount => "Dismount",
            FightButton::Undo => "Undo",
            FightButton::Clear => "Clear",
            FightButton::Go => "Go",
            FightButton::Auto => "Auto",
            FightButton::Skip => "Skip",
            FightButton::Faster => "Faster",
            FightButton::Fate(fate) => fate.name(),
        }
    }

    /// Whether it shows: the planning buttons while planning, the playback
    /// buttons while playing, the fates while one is due. A beaten animal
    /// can only be killed or left, so Rob and Capture hide for one.
    pub fn shows(self, moment: Moment, world: &VarifWorld) -> bool {
        let wanted = match self {
            FightButton::Skip | FightButton::Faster => Moment::Playing,
            FightButton::Fate(_) => Moment::Choosing,
            _ => Moment::Planning,
        };
        if wanted != moment {
            return false;
        }
        match self {
            FightButton::Fate(Fate::Rob | Fate::Capture) => !animal_due(world),
            _ => true,
        }
    }
}

/// The fight screen's own backdrop: it covers the view under it.
const SCREEN: Color = Color::srgb(0.03, 0.03, 0.06);
const PARTY_INK: Color = Color::srgb(0.35, 0.6, 0.95);
const FOE_INK: Color = Color::srgb(0.85, 0.3, 0.25);
const GROUND: Color = Color::srgb(0.24, 0.27, 0.2);
const WALL: Color = Color::srgb(0.08, 0.08, 0.08);
const EXIT: Color = Color::srgb(0.2, 0.36, 0.24);
const ENGAGED: Color = Color::srgb(0.5, 0.4, 0.22);
const NEAR: Color = Color::srgb(0.38, 0.35, 0.22);
const FAR: Color = Color::srgb(0.3, 0.31, 0.21);
const PATH: Color = Color::srgb(0.3, 0.45, 0.6);
const CHOSEN_PATH: Color = Color::srgb(0.45, 0.65, 0.9);
const SLOT: Color = Color::srgb(0.15, 0.15, 0.2);
const SLOT_FILLED: Color = Color::srgb(0.3, 0.26, 0.4);
const CHOSEN_ROW: Color = Color::srgba(0.35, 0.6, 0.95, 0.25);

/// The fight screen.
pub struct FightScreenPlugin;

impl Plugin for FightScreenPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PointerGesture>()
            .init_resource::<FightScreen>()
            .init_resource::<PlanBook>()
            .add_systems(
                OnExit(Mode::Title),
                spawn_panel.run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                press_fight
                    .in_set(GameSet::Input)
                    .after(crate::input::read_pointer)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                follow_fight
                    .in_set(GameSet::Sync)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                (
                    play_beats,
                    (show_panel, build_field, build_timelines),
                    (size_field, draw_field, draw_timelines, draw_status),
                )
                    .chain()
                    .in_set(GameSet::Presentation)
                    .run_if(resource_exists::<GameWorld>),
            );
    }
}

fn fight_button(button: FightButton) -> impl Bundle {
    (
        Node {
            padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
            ..default()
        },
        BackgroundColor(BUTTON),
        button,
        children![(
            Text::new(button.label()),
            TextFont::from_font_size(16.0),
            TextColor(INK),
        )],
    )
}

/// The panel, hidden until a fight opens.
fn spawn_panel(mut commands: Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(8.0),
                padding: UiRect::all(Val::Px(8.0)),
                display: Display::None,
                ..default()
            },
            BackgroundColor(SCREEN),
            GlobalZIndex(10),
            FightPanel,
            BlocksTaps,
            Name::new("Fight screen"),
        ))
        .with_children(|panel| {
            panel.spawn((
                Text::new(""),
                TextFont::from_font_size(16.0),
                TextColor(INK),
                FightStatus,
            ));
            panel.spawn((
                Node {
                    position_type: PositionType::Relative,
                    width: Val::Px(0.0),
                    height: Val::Px(0.0),
                    flex_shrink: 0.0,
                    ..default()
                },
                BackgroundColor(WALL),
                FieldBox,
            ));
            panel.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(4.0),
                    ..default()
                },
                TimelineBox,
            ));
            panel
                .spawn(Node {
                    flex_direction: FlexDirection::Row,
                    flex_wrap: FlexWrap::Wrap,
                    justify_content: JustifyContent::Center,
                    column_gap: Val::Px(6.0),
                    row_gap: Val::Px(6.0),
                    ..default()
                })
                .with_children(|bar| {
                    for button in FightButton::ALL {
                        bar.spawn(fight_button(button));
                    }
                });
        });
}

/// Shows the panel while there is a field to show, and the buttons that
/// fit the moment.
fn show_panel(
    game: Res<GameWorld>,
    screen: Res<FightScreen>,
    mut panels: Query<&mut Node, (With<FightPanel>, Without<FightButton>)>,
    mut buttons: Query<(&FightButton, &mut Node), Without<FightPanel>>,
) {
    let display = if screen.board.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut panels {
        if node.display != display {
            node.display = display;
        }
    }
    let moment = Moment::of(&game.0, &screen);
    for (button, mut node) in &mut buttons {
        let display = if button.shows(moment, &game.0) {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
}

/// What a laid-out field was built for: the fight, its size and its
/// fighters.
type FieldShape = (u32, u32, u32, Vec<ActorKey>);

/// Lays out the cells and tokens of a new field.
fn build_field(
    mut commands: Commands,
    screen: Res<FightScreen>,
    mut built: Local<Option<FieldShape>>,
    boxes: Query<(Entity, Option<&Children>), With<FieldBox>>,
) {
    let Some(board) = &screen.board else {
        return;
    };
    let shape = (
        board.fight,
        board.width,
        board.height,
        board.tokens.keys().copied().collect::<Vec<_>>(),
    );
    if built.as_ref() == Some(&shape) && boxes.iter().all(|(_, c)| c.is_some()) {
        return;
    }
    let (w, h) = (board.width.max(1) as f32, board.height.max(1) as f32);
    for (field, children) in &boxes {
        for child in children.into_iter().flatten() {
            commands.entity(*child).despawn();
        }
        commands.entity(field).with_children(|field| {
            for y in 0..board.height as i32 {
                for x in 0..board.width as i32 {
                    field.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Percent(x as f32 * 100.0 / w),
                            top: Val::Percent(y as f32 * 100.0 / h),
                            width: Val::Percent(100.0 / w * 0.94),
                            height: Val::Percent(100.0 / h * 0.94),
                            ..default()
                        },
                        BackgroundColor(GROUND),
                        FieldCell(Cell::new(x, y)),
                    ));
                }
            }
            for token in board.tokens.values() {
                let ink = if token.side == Side::PARTY {
                    PARTY_INK
                } else {
                    FOE_INK
                };
                let initials: String = token.name.chars().take(2).collect();
                field
                    .spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            width: Val::Percent(100.0 / w * 0.8),
                            height: Val::Percent(100.0 / h * 0.8),
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::SpaceBetween,
                            border_radius: BorderRadius::all(Val::Percent(50.0)),
                            ..default()
                        },
                        BackgroundColor(ink),
                        FieldToken(token.key),
                    ))
                    .with_children(|t| {
                        t.spawn((
                            Text::new(initials),
                            TextFont::from_font_size(12.0),
                            TextColor(INK),
                        ));
                        t.spawn((
                            Node {
                                width: Val::Percent(100.0),
                                height: Val::Percent(12.0),
                                ..default()
                            },
                            BackgroundColor(Color::srgb(0.3, 0.85, 0.35)),
                            HealthBar(token.key),
                        ));
                    });
            }
        });
    }
    *built = Some(shape);
}

/// Lays out a timeline row for each party fighter.
fn build_timelines(
    mut commands: Commands,
    screen: Res<FightScreen>,
    mut built: Local<Option<Vec<ActorKey>>>,
    boxes: Query<(Entity, Option<&Children>), With<TimelineBox>>,
) {
    let Some(board) = &screen.board else {
        return;
    };
    let keys: Vec<ActorKey> = board
        .tokens
        .values()
        .filter(|t| t.side == Side::PARTY)
        .map(|t| t.key)
        .collect();
    if built.as_ref() == Some(&keys) {
        return;
    }
    for (rows, children) in &boxes {
        for child in children.into_iter().flatten() {
            commands.entity(*child).despawn();
        }
        commands.entity(rows).with_children(|rows| {
            for key in &keys {
                let name = board.name(*key).to_string();
                rows.spawn((
                    Node {
                        flex_direction: FlexDirection::Row,
                        column_gap: Val::Px(3.0),
                        align_items: AlignItems::Center,
                        padding: UiRect::all(Val::Px(2.0)),
                        ..default()
                    },
                    BackgroundColor(Color::NONE),
                    TimelineRow(*key),
                ))
                .with_children(|row| {
                    row.spawn((
                        Node {
                            width: Val::Px(72.0),
                            ..default()
                        },
                        children![(
                            Text::new(name),
                            TextFont::from_font_size(14.0),
                            TextColor(INK),
                        )],
                    ));
                    for n in 0..STEPS {
                        row.spawn((
                            Node {
                                width: Val::Px(48.0),
                                height: Val::Px(22.0),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                ..default()
                            },
                            BackgroundColor(SLOT),
                            TimelineSlot(*key, n),
                            children![(
                                Text::new(""),
                                TextFont::from_font_size(12.0),
                                TextColor(INK),
                            )],
                        ));
                    }
                });
            }
        });
    }
    *built = Some(keys);
}

/// The size of the field box in logical pixels: as large as fits in the
/// window's width and a little over half its height, cells kept square.
pub fn field_size(window: Vec2, width: u32, height: u32) -> Vec2 {
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    let cell = (window.x * 0.96 / w).min(window.y * 0.55 / h).max(4.0);
    Vec2::new(cell * w, cell * h)
}

fn size_field(
    screen: Res<FightScreen>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut boxes: Query<&mut Node, With<FieldBox>>,
) {
    let (Some(board), Ok(window)) = (&screen.board, windows.single()) else {
        return;
    };
    let size = field_size(window.size(), board.width, board.height);
    for mut node in &mut boxes {
        let (width, height) = (Val::Px(size.x), Val::Px(size.y));
        if node.width != width || node.height != height {
            node.width = width;
            node.height = height;
        }
    }
}

/// The colour of a cell while planning: walls and exits, the chosen
/// fighter's range bands, and the party's planned paths.
pub fn cell_colour(
    board: &Board,
    cell: Cell,
    chosen: Option<Cell>,
    paths: &BTreeMap<Cell, bool>,
) -> Color {
    if board.blocked.contains(&cell) {
        return WALL;
    }
    match paths.get(&cell) {
        Some(true) => return CHOSEN_PATH,
        Some(false) => return PATH,
        None => {}
    }
    let band = chosen.map(|from| (from == cell, RangeBand::between(from, cell)));
    match band {
        Some((false, RangeBand::Engaged)) => ENGAGED,
        _ if board.exits.contains(&cell) => EXIT,
        Some((_, RangeBand::Near)) => NEAR,
        Some((_, RangeBand::Far)) => FAR,
        _ => GROUND,
    }
}

#[allow(clippy::type_complexity)]
fn draw_field(
    game: Res<GameWorld>,
    screen: Res<FightScreen>,
    book: Res<PlanBook>,
    mut cells: Query<(&FieldCell, &mut BackgroundColor), Without<FieldToken>>,
    mut tokens: Query<(&FieldToken, &mut Node, &mut BackgroundColor), Without<FieldCell>>,
    mut bars: Query<(&HealthBar, &mut Node), Without<FieldToken>>,
) {
    let Some(board) = &screen.board else {
        return;
    };
    let fight = game.0.fight.as_ref().map(|a| &a.fight);
    let planning = !screen.playing() && fight.is_some();
    let mut paths: BTreeMap<Cell, bool> = BTreeMap::new();
    let mut chosen = None;
    if let (true, Some(fight)) = (planning, fight) {
        for key in party(fight) {
            let mine = book.selected == Some(key);
            for cell in book.path(fight, key) {
                let entry = paths.entry(cell).or_insert(mine);
                *entry |= mine;
            }
        }
        chosen = book
            .selected
            .and_then(|key| board.tokens.get(&key))
            .map(|t| t.cell);
    }
    for (FieldCell(cell), mut colour) in &mut cells {
        let wanted = cell_colour(board, *cell, chosen, &paths);
        if colour.0 != wanted {
            colour.0 = wanted;
        }
    }
    let (w, h) = (board.width.max(1) as f32, board.height.max(1) as f32);
    let beat = screen.queue.front();
    for (FieldToken(key), mut node, mut colour) in &mut tokens {
        let Some(token) = board.tokens.get(key) else {
            node.display = Display::None;
            continue;
        };
        let at = match beat.and_then(|b| b.moves.get(key)) {
            Some(cells) => position(token.cell, cells, screen.t),
            None => Vec2::new(token.cell.x as f32, token.cell.y as f32),
        };
        // The token sits in the middle of its cell, at 80% of it.
        let left = Val::Percent((at.x + 0.1) * 100.0 / w);
        let top = Val::Percent((at.y + 0.1) * 100.0 / h);
        if node.left != left || node.top != top {
            node.left = left;
            node.top = top;
        }
        let display = if token.standing == Standing::Fled {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
        let base = if token.side == Side::PARTY {
            PARTY_INK
        } else {
            FOE_INK
        };
        let wanted = match token.standing {
            Standing::Up if planning && book.selected == Some(*key) => Color::srgb(0.55, 0.8, 1.0),
            Standing::Up => base,
            _ => base.with_alpha(0.35),
        };
        if colour.0 != wanted {
            colour.0 = wanted;
        }
    }
    for (HealthBar(key), mut node) in &mut bars {
        let share = board.tokens.get(key).map_or(0.0, |t| {
            t.health.min(t.max_health) as f32 / t.max_health.max(1) as f32
        });
        let width = Val::Percent(share * 100.0);
        if node.width != width {
            node.width = width;
        }
    }
}

#[allow(clippy::type_complexity)]
fn draw_timelines(
    game: Res<GameWorld>,
    screen: Res<FightScreen>,
    book: Res<PlanBook>,
    mut rows: Query<(&TimelineRow, &mut BackgroundColor), Without<TimelineSlot>>,
    mut slots: Query<(&TimelineSlot, &mut BackgroundColor, &Children), Without<TimelineRow>>,
    mut texts: Query<&mut Text>,
) {
    let Some(fight) = game.0.fight.as_ref().map(|a| &a.fight) else {
        return;
    };
    let planning = !screen.playing();
    for (TimelineRow(key), mut colour) in &mut rows {
        let wanted = if planning && book.selected == Some(*key) {
            CHOSEN_ROW
        } else {
            Color::NONE
        };
        if colour.0 != wanted {
            colour.0 = wanted;
        }
    }
    let mut lines: BTreeMap<ActorKey, [Option<Order>; STEPS]> = BTreeMap::new();
    for (TimelineSlot(key, n), mut colour, children) in &mut slots {
        let line = lines
            .entry(*key)
            .or_insert_with(|| book.timeline(fight, *key));
        let order = if planning { line[*n] } else { None };
        let wanted = if order.is_some() { SLOT_FILLED } else { SLOT };
        if colour.0 != wanted {
            colour.0 = wanted;
        }
        for child in children {
            if let Ok(mut text) = texts.get_mut(*child) {
                let label = order_label(order);
                if text.0 != label {
                    text.0 = label.to_string();
                }
            }
        }
    }
}

/// What the line along the top says.
pub fn status_line(world: &VarifWorld, screen: &FightScreen, book: &PlanBook) -> String {
    if let Some(beat) = screen.queue.front() {
        let mut lines: Vec<&str> = screen.log.iter().map(String::as_str).collect();
        lines.extend(beat.lines.iter().map(String::as_str));
        let keep = lines.len().saturating_sub(2);
        return format!(
            "Round {}, second {} of {STEPS}. {}",
            beat.round,
            beat.n,
            lines[keep..].join(" ")
        );
    }
    let Some(active) = &world.fight else {
        return screen.log.last().cloned().unwrap_or_default();
    };
    if let Some(due) = fate_due(world) {
        let name = screen.board.as_ref().map_or("?", |b| b.name(due));
        return format!("The fight is won. What becomes of {name}?");
    }
    if let Some(note) = &book.note {
        return note.clone();
    }
    let who = book
        .selected
        .and_then(|key| screen.board.as_ref().map(|b| b.name(key).to_string()))
        .unwrap_or_default();
    format!(
        "Round {}. {who}: tap a cell to move, a foe to strike. Go when all are ready.",
        active.fight.round
    )
}

fn draw_status(
    game: Res<GameWorld>,
    screen: Res<FightScreen>,
    book: Res<PlanBook>,
    mut texts: Query<&mut Text, With<FightStatus>>,
) {
    let line = status_line(&game.0, &screen, &book);
    for mut text in &mut texts {
        if text.0 != line {
            text.0.clone_from(&line);
        }
    }
}

/// The cell under `point` in a field box centred on `centre` and `size`
/// across (both in physical pixels), if any.
pub fn cell_at(centre: Vec2, size: Vec2, width: u32, height: u32, point: Vec2) -> Option<Cell> {
    if size.x <= 0.0 || size.y <= 0.0 {
        return None;
    }
    let local = point - (centre - size / 2.0);
    if local.x < 0.0 || local.y < 0.0 || local.x >= size.x || local.y >= size.y {
        return None;
    }
    let x = (local.x / size.x * width as f32).floor() as i32;
    let y = (local.y / size.y * height as f32).floor() as i32;
    Some(Cell::new(x, y))
}

/// A tap presses a button, or plans on the field.
#[allow(clippy::too_many_arguments)]
fn press_fight(
    mut gestures: MessageReader<PointerGesture>,
    game: Res<GameWorld>,
    mut screen: ResMut<FightScreen>,
    mut book: ResMut<PlanBook>,
    windows: Query<&Window, With<PrimaryWindow>>,
    buttons: Query<(
        &FightButton,
        &ComputedNode,
        &UiGlobalTransform,
        &InheritedVisibility,
    )>,
    fields: Query<(&ComputedNode, &UiGlobalTransform), With<FieldBox>>,
    mut commands: MessageWriter<GameCommand>,
) {
    let Ok(window) = windows.single() else {
        gestures.clear();
        return;
    };
    if screen.board.is_none() {
        gestures.clear();
        return;
    }
    for gesture in gestures.read() {
        let PointerGesture::Tap { at } = gesture else {
            continue;
        };
        let point = *at * window.scale_factor();
        let moment = Moment::of(&game.0, &screen);
        let pressed = buttons
            .iter()
            .find(|(button, node, transform, visible)| {
                visible.get()
                    && button.shows(moment, &game.0)
                    && node.contains_point(**transform, point)
            })
            .map(|(button, ..)| *button);
        if let Some(button) = pressed {
            press(button, &game.0, &mut screen, &mut book, &mut commands);
            continue;
        }
        let Some(fight) = game.0.fight.as_ref().map(|a| &a.fight) else {
            continue;
        };
        if moment != Moment::Planning {
            continue;
        }
        for (node, transform) in &fields {
            if let Some(cell) = cell_at(
                transform.translation,
                node.size(),
                fight.grid.width,
                fight.grid.height,
                point,
            ) {
                book.tap(fight, cell);
            }
        }
    }
}

/// What a button does.
pub fn press(
    button: FightButton,
    world: &VarifWorld,
    screen: &mut FightScreen,
    book: &mut PlanBook,
    commands: &mut MessageWriter<GameCommand>,
) {
    if let Some(command) = press_command(button, world, screen, book) {
        commands.write(GameCommand(command));
    }
}

/// What a button does to the screen and the plans, and the command it
/// sends, if any.
pub fn press_command(
    button: FightButton,
    world: &VarifWorld,
    screen: &mut FightScreen,
    book: &mut PlanBook,
) -> Option<Command> {
    match button {
        FightButton::Skip => {
            screen.skip();
            return None;
        }
        FightButton::Faster => {
            screen.speed = (screen.speed + 1) % SPEEDS.len();
            return None;
        }
        _ => {}
    }
    let fight = &world.fight.as_ref()?.fight;
    match button {
        FightButton::Defend => book.push(fight, &[Order::Defend]),
        FightButton::Hold => book.push(fight, &[Order::Hold]),
        FightButton::Flee => book.push(fight, &[Order::Flee]),
        FightButton::Yield => book.push(fight, &[Order::Yield]),
        FightButton::Ward => book.push(fight, &[Order::Ward]),
        FightButton::Rite => {
            book.rite = !book.rite;
            book.note = book
                .rite
                .then(|| "Tap a spirit to speak a rite at it.".into());
        }
        FightButton::Dismount => {
            let mounted = book
                .selected
                .and_then(|key| fight.fighter(key))
                .is_some_and(|f| f.ridden().is_some());
            if mounted {
                book.push(fight, &[Order::Dismount]);
            } else {
                book.note = Some("They ride nothing.".into());
            }
        }
        FightButton::Undo => book.undo(),
        FightButton::Clear => book.clear(),
        FightButton::Go => {
            return Some(Command::SubmitPlans {
                plans: book.plans(fight),
            })
        }
        FightButton::Auto => return Some(Command::AutoResolve),
        FightButton::Fate(fate) => {
            return fate_due(world).map(|fighter| Command::ChooseFate { fighter, fate });
        }
        FightButton::Skip | FightButton::Faster => {}
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::messages;
    use varif_core::combat::{Combatant, FightGrid};
    use varif_core::PersonId;

    const A: ActorKey = ActorKey(1);
    const B: ActorKey = ActorKey(2);
    const F: ActorKey = ActorKey(9);

    /// A 12 by 9 field, party A and B on the left, foe F on the right,
    /// with the left column as the way out.
    fn field() -> Fight {
        let mut grid = FightGrid::open(12, 9);
        for y in 0..9 {
            grid.exits.insert(Cell::new(0, y));
        }
        Fight::new(
            0,
            1,
            grid,
            [
                Combatant::new(A, Side::PARTY, Cell::new(2, 4)),
                Combatant::new(B, Side::PARTY, Cell::new(2, 6)),
                Combatant::new(F, Side(1), Cell::new(9, 4)),
            ],
        )
    }

    #[test]
    fn the_first_of_the_party_is_chosen_and_a_new_round_starts_afresh() {
        let mut fight = field();
        let mut book = PlanBook::default();
        book.follow(&fight);
        assert_eq!(book.selected, Some(A));
        book.push(&fight, &[Order::Defend]);
        book.follow(&fight);
        assert_eq!(book.orders[&A], vec![Order::Defend]);
        fight.round += 1;
        book.follow(&fight);
        assert!(book.orders.is_empty());
    }

    #[test]
    fn taps_choose_move_and_strike() {
        let fight = field();
        let mut book = PlanBook::default();
        book.follow(&fight);
        book.tap(&fight, Cell::new(2, 6));
        assert_eq!(book.selected, Some(B));
        book.tap(&fight, Cell::new(4, 6));
        assert_eq!(
            book.orders[&B],
            vec![Order::MoveToTile {
                cell: Cell::new(4, 6)
            }]
        );
        // F is out of reach: close in, then strike.
        book.tap(&fight, Cell::new(9, 4));
        assert_eq!(
            book.orders[&B][1..],
            [
                Order::MoveToActor {
                    target: F,
                    band: RangeBand::Engaged
                },
                Order::Attack {
                    target: F,
                    heavy: false
                }
            ]
        );
    }

    #[test]
    fn the_rite_button_speaks_a_rite_at_the_next_spirit_tapped() {
        let mut fight = field();
        let mut book = PlanBook::default();
        book.follow(&fight);
        // A plain foe answers no rite: nothing is queued.
        book.rite = true;
        book.tap(&fight, Cell::new(9, 4));
        assert!(book.orders.get(&A).is_none_or(|o| o.is_empty()));
        assert!(book.note.is_some());
        assert!(book.rite, "still waiting for a spirit");
        book.rite = false;
        // A kryptid can be struck, but after Rite it is spoken a rite at.
        fight.fighters.get_mut(&F).unwrap().spirit = Some(varif_core::mob::Spirit::Daemon);
        book.tap(&fight, Cell::new(9, 4));
        assert!(matches!(book.orders[&A].last(), Some(Order::Attack { .. })));
        book.clear();
        book.rite = true;
        book.tap(&fight, Cell::new(9, 4));
        assert_eq!(book.orders[&A].last(), Some(&Order::Rite { target: F }));
        assert!(!book.rite, "the rite is for one tap");
    }

    #[test]
    fn a_plan_that_runs_out_of_round_says_so() {
        let fight = field();
        let mut book = PlanBook::default();
        book.follow(&fight);
        // Three sub-steps of walking, then a close and a strike that never
        // start.
        book.tap(&fight, Cell::new(5, 4));
        assert_eq!(book.note, None);
        book.tap(&fight, Cell::new(9, 4));
        assert!(book.note.as_deref().unwrap().contains("runs out"));
    }

    #[test]
    fn a_strike_in_reach_needs_no_closing() {
        let mut fight = field();
        fight.fighters.get_mut(&F).unwrap().cell = Cell::new(3, 4);
        let mut book = PlanBook::default();
        book.follow(&fight);
        book.tap(&fight, Cell::new(3, 4));
        assert_eq!(
            book.orders[&A],
            vec![Order::Attack {
                target: F,
                heavy: false
            }]
        );
    }

    #[test]
    fn a_plan_never_outgrows_the_round() {
        let fight = field();
        let mut book = PlanBook::default();
        book.follow(&fight);
        for _ in 0..8 {
            book.push(&fight, &[Order::Defend]);
        }
        assert_eq!(book.orders[&A].len(), 6);
        assert!(book.note.is_some());
        book.undo();
        assert_eq!(book.orders[&A].len(), 5);
        book.clear();
        assert!(!book.orders.contains_key(&A));
    }

    #[test]
    fn the_timeline_says_what_runs_on_each_sub_step() {
        let fight = field();
        let mut book = PlanBook::default();
        book.follow(&fight);
        book.push(
            &fight,
            &[
                Order::Defend,
                Order::MoveToTile {
                    cell: Cell::new(4, 4),
                },
            ],
        );
        let line = book.timeline(&fight, A);
        assert_eq!(order_label(line[0]), "Defend");
        assert_eq!(order_label(line[1]), "Move");
        assert_eq!(order_label(line[5]), "");
        assert_eq!(book.path(&fight, A), vec![Cell::new(3, 4), Cell::new(4, 4)]);
        let plans = book.plans(&fight);
        assert_eq!(plans.len(), 2);
        assert!(plans[&B].orders.is_empty());
    }

    #[test]
    fn a_tap_finds_its_cell() {
        let centre = Vec2::new(600.0, 300.0);
        let size = Vec2::new(1200.0, 900.0);
        assert_eq!(
            cell_at(centre, size, 12, 9, Vec2::new(1.0, -149.0)),
            Some(Cell::new(0, 0))
        );
        assert_eq!(
            cell_at(centre, size, 12, 9, Vec2::new(1199.0, 749.0)),
            Some(Cell::new(11, 8))
        );
        assert_eq!(cell_at(centre, size, 12, 9, Vec2::new(-1.0, 0.0)), None);
    }

    #[test]
    fn the_field_fits_a_phone_and_a_desktop() {
        let phone = field_size(Vec2::new(390.0, 844.0), 12, 9);
        assert!(phone.x <= 390.0 && phone.y <= 844.0 * 0.55 + 0.1);
        assert!((phone.x / 12.0 - phone.y / 9.0).abs() < 0.01);
        let desk = field_size(Vec2::new(1920.0, 1080.0), 12, 9);
        assert!(desk.y <= 1080.0 * 0.55 + 0.1);
    }

    #[test]
    fn a_fighter_slides_along_the_cells_it_entered() {
        let from = Cell::new(0, 0);
        let cells = [Cell::new(1, 0), Cell::new(2, 0)];
        assert_eq!(position(from, &cells, 0.0), Vec2::new(0.0, 0.0));
        assert_eq!(position(from, &cells, 0.5), Vec2::new(1.0, 0.0));
        assert_eq!(position(from, &cells, 1.0), Vec2::new(2.0, 0.0));
        assert_eq!(position(from, &[], 0.7), Vec2::new(0.0, 0.0));
    }

    fn board_of(fight: &Fight) -> Board {
        Board {
            fight: fight.id,
            width: fight.grid.width,
            height: fight.grid.height,
            blocked: fight.grid.blocked.clone(),
            exits: fight.grid.exits.clone(),
            tokens: fight
                .fighters
                .values()
                .map(|f| {
                    let token = Token {
                        key: f.key,
                        side: f.side,
                        cell: f.cell,
                        health: f.health,
                        max_health: f.max_health,
                        standing: f.standing,
                        name: format!("{}", f.key.0),
                    };
                    (f.key, token)
                })
                .collect(),
        }
    }

    #[test]
    fn a_played_round_becomes_one_beat_a_sub_step_ending_where_the_world_is() {
        let mut fight = field();
        let start = board_of(&fight);
        let plans: BTreeMap<ActorKey, Plan> = [
            (
                A,
                Plan::of([Order::MoveToActor {
                    target: F,
                    band: RangeBand::Engaged,
                }]),
            ),
            (B, Plan::of([Order::Flee])),
            (
                F,
                Plan::of([Order::MoveToTile {
                    cell: Cell::new(7, 4),
                }]),
            ),
        ]
        .into_iter()
        .collect();
        let events = fight.resolve_round(&plans).unwrap();
        let beats = beats(&start, 1, &events);
        assert_eq!(beats.len(), STEPS);
        let end = &beats.last().unwrap().after;
        for f in fight.fighters.values() {
            assert_eq!(end.tokens[&f.key].cell, f.cell, "{:?}", f.key);
            assert_eq!(end.tokens[&f.key].standing, f.standing, "{:?}", f.key);
            assert_eq!(end.tokens[&f.key].health, f.health, "{:?}", f.key);
        }
        assert!(beats
            .iter()
            .flat_map(|b| &b.lines)
            .any(|l| l.contains("runs from the fight")));
    }

    #[test]
    fn skipping_plays_the_rest_at_once() {
        let fight = field();
        let start = board_of(&fight);
        let mut moved = start.clone();
        moved.tokens.get_mut(&A).unwrap().cell = Cell::new(3, 4);
        let mut screen = FightScreen {
            board: Some(start),
            ..FightScreen::default()
        };
        for _ in 0..3 {
            screen.queue.push_back(Beat {
                round: 1,
                n: 1,
                moves: BTreeMap::new(),
                lines: vec!["a line".into()],
                after: moved.clone(),
            });
        }
        assert!(screen.playing());
        screen.skip();
        assert!(!screen.playing());
        assert_eq!(screen.board, Some(moved));
        assert_eq!(screen.log.len(), 3);
    }

    // ---- in the app ------------------------------------------------------------

    /// Yhlgrym with the fight screen, the party beside Bren, and Bren to
    /// pick a fight with.
    fn fight_app() -> (App, PersonId) {
        use crate::render::people::tests::{into_yhlgrym, person, put_party, short_of_bren};
        use crate::render::town::view::{core, town_app_with};
        let mut app = town_app_with(|app| {
            app.add_plugins(FightScreenPlugin);
        });
        into_yhlgrym(&mut app);
        let beside = short_of_bren(&app, 1);
        put_party(&mut app, beside);
        let bren = person(core(&app), "bren");
        (app, bren)
    }

    #[test]
    fn a_fight_waits_for_the_party_s_plans_and_plays_each_round_back() {
        let (mut app, foe) = fight_app();
        app.world_mut()
            .write_message(GameCommand(Command::BeginFight { person: foe }));
        app.update();
        app.update();
        let world = &app.world().resource::<GameWorld>().0;
        let round = world.fight.as_ref().expect("the fight waits").fight.round;
        assert_eq!(round, 1);
        let screen = app.world().resource::<FightScreen>();
        assert!(screen.board.is_some());
        assert!(!screen.playing());
        assert!(app.world().resource::<PlanBook>().selected.is_some());

        // Go with no orders: everyone of the party holds.
        let plans = {
            let world = &app.world().resource::<GameWorld>().0;
            let book = app.world().resource::<PlanBook>();
            book.plans(&world.fight.as_ref().unwrap().fight)
        };
        app.world_mut()
            .write_message(GameCommand(Command::SubmitPlans { plans }));
        app.update();
        assert!(messages::<CommandRefused>(&app).is_empty());
        let screen = app.world().resource::<FightScreen>();
        assert_eq!(screen.queue.len(), STEPS);
        let world = &app.world().resource::<GameWorld>().0;
        if let Some(active) = &world.fight {
            assert_eq!(active.fight.round, 2);
            assert_eq!(
                app.world().resource::<PlanBook>().at,
                Some((active.fight.id, 2))
            );
        }
        app.world_mut().resource_mut::<FightScreen>().skip();
        app.update();
        let screen = app.world().resource::<FightScreen>();
        assert!(!screen.playing());
        assert_eq!(
            screen.board,
            Board::of(&app.world().resource::<GameWorld>().0)
        );
    }

    #[test]
    fn auto_plays_every_round_back_and_then_the_screen_closes() {
        let (mut app, foe) = fight_app();
        app.world_mut()
            .write_message(GameCommand(Command::BeginFight { person: foe }));
        app.update();
        app.update();
        let command = {
            let world = app.world().resource::<GameWorld>().0.clone();
            let mut screen = app.world().resource::<FightScreen>().clone();
            let mut book = app.world().resource::<PlanBook>().clone();
            press_command(FightButton::Auto, &world, &mut screen, &mut book)
        };
        assert_eq!(command, Some(Command::AutoResolve));
        app.world_mut()
            .write_message(GameCommand(Command::AutoResolve));
        app.update();
        // A won fight waits for each fallen foe's fate; leave them all.
        while let Some(fighter) = fate_due(&app.world().resource::<GameWorld>().0) {
            let command = {
                let world = app.world().resource::<GameWorld>().0.clone();
                let mut screen = app.world().resource::<FightScreen>().clone();
                let mut book = app.world().resource::<PlanBook>().clone();
                screen.skip();
                assert_eq!(Moment::of(&world, &screen), Moment::Choosing);
                press_command(
                    FightButton::Fate(Fate::Leave),
                    &world,
                    &mut screen,
                    &mut book,
                )
            };
            assert_eq!(
                command,
                Some(Command::ChooseFate {
                    fighter,
                    fate: Fate::Leave
                })
            );
            app.world_mut().write_message(GameCommand(command.unwrap()));
            app.update();
        }
        assert!(app.world().resource::<GameWorld>().0.fight.is_none());
        let screen = app.world().resource::<FightScreen>();
        assert!(screen.playing());
        assert!(
            screen.board.is_some(),
            "the field stays up for the playback"
        );
        app.world_mut().resource_mut::<FightScreen>().skip();
        app.update();
        assert!(app.world().resource::<FightScreen>().board.is_none());
    }
}
