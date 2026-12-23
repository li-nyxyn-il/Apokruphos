//! The fight screen's model, without Bevy systems: the party's plans
//! ([`PlanBook`]), the field as shown ([`Board`]), the beats a played round
//! is cut into, and the playback state ([`FightScreen`]). Pure data and
//! functions, so they are tested without an app.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use bevy::prelude::*;
use varif_core::combat::{
    preview, ActorKey, Cell, CombatEvent, Fight, Order, Plan, RangeBand, Side, Standing, Struck,
    RITE_REACH, SUB_STEPS,
};
use varif_core::rites::NO_LITANY;
use varif_core::text;
use varif_core::World as VarifWorld;

pub(super) const STEPS: usize = SUB_STEPS as usize;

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
    /// The next companion tapped is warded instead of chosen (the Call name
    /// button).
    pub calling: bool,
}

/// The party's fighters still on their feet, in key order.
pub(super) fn party(fight: &Fight) -> impl Iterator<Item = ActorKey> + '_ {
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
            Some(f) if self.calling && f.side == Side::PARTY && self.selected.is_some() => {
                self.calling = false;
                if self.selected == Some(f.key) {
                    self.note = Some("To ward themself they need only Ward.".into());
                } else {
                    self.call_name(fight, f);
                }
            }
            Some(f) if f.side == Side::PARTY => {
                self.selected = Some(f.key);
                self.note = None;
            }
            Some(_) if self.calling => {
                self.note = Some("Only a companion will answer.".into());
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
                let rite = std::mem::take(&mut self.rite) || !me.can_harm(foe);
                let odds = me.rite_odds(foe);
                if rite && odds.is_none() {
                    self.note = Some(NO_LITANY.into());
                    return;
                }
                let (act, reach) = if !rite {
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
                if rite && self.note.is_none() {
                    self.note = odds.map(|odds| {
                        // Say when even the right words would do nothing.
                        let held = foe.bound.is_some_and(|b| b.by == me.key);
                        let more = match me.rite_unmoved(foe) {
                            Some(why) => why.line(),
                            None if held => "The reversal: it sends the spirit back.",
                            None => "The naming: it holds the spirit for the reversal.",
                        };
                        format!("{odds} {more}")
                    });
                }
            }
            None if fight.grid.walkable(cell) && self.selected.is_some() => {
                self.push(fight, &[Order::MoveToTile { cell }]);
            }
            None => {}
        }
    }

    /// The chosen fighter calls `friend`'s name, going to stand beside them
    /// first if the plan leaves them farther off.
    fn call_name(&mut self, fight: &Fight, friend: &varif_core::combat::Combatant) {
        let Some(me) = self.selected.and_then(|key| fight.fighter(key)) else {
            return;
        };
        let orders = self.orders.get(&me.key).cloned().unwrap_or_default();
        let from = preview(fight, me.key, &orders).map_or(me.cell, |t| t.cells[STEPS]);
        let target = friend.key;
        let call = Order::CallName { target };
        let band = RangeBand::Engaged;
        if band.reaches(from, friend.cell) {
            self.push(fight, &[call]);
        } else {
            self.push(fight, &[Order::MoveToActor { target, band }, call]);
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
        Some(Order::CallName { .. }) => "Call",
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
    /// Held by the naming, the first half of a rite.
    pub bound: bool,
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
    /// The world cell under cell `(0, 0)` when the fight is on the
    /// generated ground (step 52); `None` on the open field.
    pub origin: Option<varif_core::WorldCell>,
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
                    bound: f.bound.is_some(),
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
            origin: fight.grid.origin,
        })
    }

    pub(super) fn name(&self, key: ActorKey) -> &str {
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
        let line = text::combat_line(event, &|key| board.name(key).to_string());
        match event {
            CombatEvent::Moved { actor, cells } => {
                beat.moves.entry(*actor).or_default().extend(cells);
                if let (Some(token), Some(last)) = (board.tokens.get_mut(actor), cells.last()) {
                    token.cell = *last;
                }
            }
            CombatEvent::AttackResolved {
                target,
                damage,
                struck: Struck::Health,
                ..
            } => {
                if let Some(token) = board.tokens.get_mut(target) {
                    token.health = token.health.saturating_sub(*damage);
                }
            }
            CombatEvent::Bound { actor, .. } => set_bound(&mut board, *actor, true),
            CombatEvent::Unbound { actor } => set_bound(&mut board, *actor, false),
            CombatEvent::Banished { actor } => {
                if let Some(token) = board.tokens.get_mut(actor) {
                    token.health = 0;
                    token.bound = false;
                }
            }
            CombatEvent::Downed { actor } => set_standing(&mut board, *actor, Standing::Downed),
            CombatEvent::Fled { actor } => set_standing(&mut board, *actor, Standing::Fled),
            CombatEvent::Yielded { actor } => set_standing(&mut board, *actor, Standing::Yielded),
            CombatEvent::MoveBlocked { actor, cell } => {
                if let Some(token) = board.tokens.get_mut(actor) {
                    token.cell = *cell;
                }
            }
            _ => {}
        }
        beat.lines.extend(line);
        beat.after = board.clone();
    }
    out
}

fn set_bound(board: &mut Board, actor: ActorKey, bound: bool) {
    if let Some(token) = board.tokens.get_mut(&actor) {
        token.bound = bound;
    }
}

fn set_standing(board: &mut Board, actor: ActorKey, standing: Standing) {
    if let Some(token) = board.tokens.get_mut(&actor) {
        token.standing = standing;
    }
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
    pub(super) fn tail(&self) -> Option<&Board> {
        self.queue.back().map(|b| &b.after).or(self.board.as_ref())
    }

    /// Ends the beat being played.
    pub(super) fn finish_beat(&mut self) {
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
