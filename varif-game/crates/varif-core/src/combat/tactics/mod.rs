//! The planner's second stage (NPC Combat AI design 4.3 and 4.4, C3b):
//! reach zones, predicted positions, a side intent, and candidate plans
//! scored by expected damage dealt against damage risked.
//!
//! Orders are hidden and simultaneous, so an enemy that only reacts is a
//! round late, and one that read the party's orders would break a Decided
//! rule. This stage guesses instead, from the fight as it stands:
//!
//! - **Reach zones.** For each opponent, one bounded flood with the
//!   resolver's own step costs says on which sub-step it could first stand
//!   on each cell, and so on which sub-step a strike of its could first land
//!   on each cell. That is the danger map. It says where a strike *can*
//!   land, not where one will.
//! - **Scenarios.** Each opponent is played three ways: it holds, it closes
//!   on the nearest of us, or it backs off to the cell farthest from us. The
//!   step back is as far from us as it can get in 2 sub-steps. The
//!   weights (PLACEHOLDER 25, 50, 25) lean to retreat for an archer and to
//!   holding for someone already engaged, and half the weight comes from
//!   what it actually did in the last 2 rounds (its habit), so a fighter
//!   who keeps stepping back is expected to step back again.
//! - **Candidates.** Each fighter tries a short list of plan templates
//!   against its likely targets, traces each one sub-step by sub-step the
//!   way the resolver would, and scores it in each scenario: expected damage
//!   (in reach at landing × chance to hit × average damage) minus risk
//!   (danger at the cells it stands on, heavier when hurt), plus focus,
//!   finishing, aggression (ground gained, less ground given up), leash, morale and end-cell terms. The scenario scores are
//!   blended with a share of the worst case.
//! - **Side intent.** Before anyone plans, the side picks one focus target,
//!   commits attackers to it until their expected damage passes 130% of
//!   its health as seen (PLACEHOLDER), sends the rest elsewhere, and gives
//!   each committed melee fighter its own cell beside the focus.
//!
//! Every number is integer, every map a BTreeMap, every loop in ActorKey or
//! cell order. Scores are hundredths of a point of damage.

use super::event::Struck;
use super::fighter::{Combatant, Side};
use super::grid::{step_cost, Cell, FightGrid, PathTree, RangeBand, STEP_COST, SUBCELLS};
use super::key::ActorKey;
use super::order::{Order, Plan, SUB_STEPS};
use super::planner::{
    ai_draw, health_band, pool_band, ActorPlan, AiProfile, ArchetypeDef, Coordination, Focus, Move,
    Perception, Prediction, ReasonTag, D_JITTER_BASE, D_RETREAT_BASE,
};
use super::resolve::{soaked, strike_chance};
use super::Fight;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

mod reading;
pub use reading::*;

const STEPS: usize = SUB_STEPS as usize;
/// How far a retreating opponent is expected to go: as far from us as it
/// can get in this many sub-steps. PLACEHOLDER.
pub const RETREAT_SUB_STEPS: u8 = 2;
/// A score no plan should ever take: it leaves the leash.
const FORBIDDEN: i64 = -1_000_000_000;

/// Where a fighter is at the start of the round (index 0) and at the end of
/// each sub-step.
pub type Trajectory = [Cell; STEPS + 1];

/// One opponent's reach this round.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Zone {
    /// The first sub-step on which it could stand on each cell.
    pub arrive: BTreeMap<Cell, u8>,
    /// The first sub-step on which a light strike of its could land on a
    /// fighter standing on each cell.
    pub first_threat: BTreeMap<Cell, u8>,
}

impl Zone {
    /// True when a strike of this opponent could land on `cell` on
    /// sub-step `n`.
    pub fn threatens(&self, cell: Cell, n: u8) -> bool {
        self.first_threat.get(&cell).is_some_and(|&t| t <= n)
    }
}

/// Sub-steps a mover at `speed` needs to cover a path costing `cost`.
fn sub_steps_for(cost: u32, speed: u32) -> u32 {
    (cost * SUBCELLS).div_ceil(speed.max(1) * STEP_COST)
}

/// The sub-steps of a light strike (or a shot) by this fighter.
fn windup(f: &Combatant) -> u8 {
    Order::Attack {
        target: f.key,
        heavy: false,
    }
    .fixed_steps(f.weapon.is_ranged())
    .expect("attacks have a fixed length")
}

/// The reach zone of `f` this round (AI design 4.4, steps 2 and 3).
pub fn zone(grid: &FightGrid, f: &Combatant) -> Zone {
    let speed = f.speed();
    let limit = speed * STEP_COST * u32::from(SUB_STEPS) / SUBCELLS;
    let arrive: BTreeMap<Cell, u8> = grid
        .costs_from(f.cell, limit)
        .into_iter()
        .map(|(cell, cost)| (cell, sub_steps_for(cost, speed) as u8))
        .filter(|(_, n)| *n <= SUB_STEPS)
        .collect();
    let wind = windup(f);
    let radius = f.weapon.reach.max_cells().min(grid.width.max(grid.height)) as i32;
    let mut first_threat: BTreeMap<Cell, u8> = BTreeMap::new();
    for (&q, &at) in &arrive {
        let lands = at + wind;
        if lands > SUB_STEPS {
            continue;
        }
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let c = Cell::new(q.x + dx, q.y + dy);
                if !grid.in_bounds(c) {
                    continue;
                }
                let entry = first_threat.entry(c).or_insert(lands);
                *entry = (*entry).min(lands);
            }
        }
    }
    Zone {
        arrive,
        first_threat,
    }
}

/// Walks `route` from `start` at `speed`, the way the resolver moves a
/// route: credit each sub-step, a step whenever the credit covers it.
pub fn walk(start: Cell, speed: u32, route: &[Cell]) -> Trajectory {
    let mut traj = [start; STEPS + 1];
    let mut here = start;
    let mut credit = 0;
    let mut next = 0;
    for slot in traj.iter_mut().skip(1) {
        credit += speed * STEP_COST;
        while let Some(&cell) = route.get(next) {
            let cost = step_cost(here, cell);
            if credit < cost {
                break;
            }
            credit -= cost;
            here = cell;
            next += 1;
        }
        *slot = here;
    }
    traj
}

/// What a candidate plan would do, traced against one trajectory of its
/// target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace {
    pub cells: Trajectory,
    /// The sub-steps strikes land on.
    pub landings: Vec<u8>,
    /// Sub-steps spent defending, by index 1 to 6.
    pub defending: [bool; STEPS + 1],
    /// Which order (its place in the plan) runs on each sub-step, by index
    /// 1 to 6. `None` where nothing runs: spare sub-steps are holds.
    pub running: [Option<u8>; STEPS + 1],
}

enum Running {
    Route(VecDeque<Cell>),
    Follow(RangeBand),
    Fixed {
        attack: bool,
        defend: bool,
        left: u8,
    },
}

/// Traces `orders` for `me` the way the resolver plays them (combat spec
/// 4.5): a finished move hands over on the next sub-step, a follow aims at
/// where the target stood at the end of the last sub-step, a strike lands
/// at the end of its windup against positions after that sub-step's moves,
/// and a windup that cannot land this round drops the rest of the plan.
/// Other fighters are not in it, and end cells are not settled.
pub fn trace(grid: &FightGrid, me: &Combatant, orders: &[Order], target: &Trajectory) -> Trace {
    trace_with(grid, me, orders, target, &|from, to| grid.path(from, to))
}

fn trace_with(
    grid: &FightGrid,
    me: &Combatant,
    orders: &[Order],
    target: &Trajectory,
    path: &dyn Fn(Cell, Cell) -> Option<Vec<Cell>>,
) -> Trace {
    let ranged = me.weapon.is_ranged();
    let speed = me.speed();
    let mut queue: VecDeque<Order> = orders.iter().copied().collect();
    let mut running: Option<Running> = None;
    let mut credit = 0;
    let mut here = me.cell;
    let mut out = Trace {
        cells: [here; STEPS + 1],
        landings: Vec::new(),
        defending: [false; STEPS + 1],
        running: [None; STEPS + 1],
    };
    // Orders taken from the queue so far, and the one running.
    let mut taken: u8 = 0;
    let mut current: Option<u8> = None;
    for n in 1..=SUB_STEPS {
        let i = usize::from(n);
        let aim = target[i - 1];
        let done = match &running {
            Some(Running::Route(route)) => route.is_empty(),
            Some(Running::Follow(band)) => band.reaches(here, aim),
            _ => false,
        };
        if done {
            running = None;
        }
        while running.is_none() {
            let Some(order) = queue.pop_front() else {
                break;
            };
            current = Some(taken);
            taken += 1;
            credit = 0;
            match order {
                Order::MoveToTile { cell } => {
                    if let Some(route) = path(here, cell).filter(|p| !p.is_empty()) {
                        running = Some(Running::Route(route.into()));
                    }
                }
                Order::MoveToActor { band, .. } => {
                    if !band.reaches(here, aim) {
                        running = Some(Running::Follow(band));
                    }
                }
                Order::Attack { .. } => {
                    let steps = order.fixed_steps(ranged).expect("fixed");
                    if n + steps - 1 > SUB_STEPS {
                        queue.clear();
                        break;
                    }
                    running = Some(Running::Fixed {
                        attack: true,
                        defend: false,
                        left: steps,
                    });
                }
                Order::Defend | Order::Hold | Order::Yield => {
                    running = Some(Running::Fixed {
                        attack: false,
                        defend: order == Order::Defend,
                        left: 1,
                    });
                }
                Order::Ward | Order::CallName { .. } | Order::Rite { .. } | Order::Dismount => {
                    let steps = order.fixed_steps(ranged).expect("fixed");
                    if n + steps - 1 > SUB_STEPS {
                        queue.clear();
                        break;
                    }
                    running = Some(Running::Fixed {
                        attack: false,
                        defend: false,
                        left: steps,
                    });
                }
                Order::Flee => {
                    if let Some((_, path)) = grid.nearest_exit(here) {
                        running = Some(Running::Route(path.into()));
                    }
                }
            }
        }
        match &mut running {
            Some(Running::Route(route)) => {
                credit += speed * STEP_COST;
                while let Some(&next) = route.front() {
                    let cost = step_cost(here, next);
                    if credit < cost {
                        break;
                    }
                    credit -= cost;
                    route.pop_front();
                    here = next;
                }
            }
            Some(Running::Follow(band)) => {
                credit += speed * STEP_COST;
                while !band.reaches(here, aim) {
                    let Some(&next) = path(here, aim).as_ref().and_then(|p| p.first()) else {
                        break;
                    };
                    let cost = step_cost(here, next);
                    if credit < cost {
                        break;
                    }
                    credit -= cost;
                    here = next;
                }
            }
            _ => {}
        }
        out.cells[i] = here;
        out.running[i] = running.as_ref().and(current);
        if let Some(Running::Fixed {
            attack,
            defend,
            left,
        }) = &mut running
        {
            if *attack && *left == 1 {
                out.landings.push(n);
            }
            out.defending[i] = *defend;
            *left -= 1;
            if *left == 0 {
                running = None;
            }
        }
    }
    out
}

/// What `orders` would do for fighter `me` if every target stood still:
/// the planning screen's path preview and order timeline (combat spec
/// 4.10). It cannot show more, because the enemy's orders are hidden. What
/// they [`follow_through`] with counts as the last of `orders`.
/// `None` for a fighter not in the fight.
pub fn preview(fight: &Fight, me: ActorKey, orders: &[Order]) -> Option<Trace> {
    let fighter = fight.fighter(me)?;
    let aim = orders
        .iter()
        .find_map(|o| o.target())
        .and_then(|t| fight.fighter(t))
        .map_or(fighter.cell, |t| t.cell);
    let all = follow_through(fighter, orders);
    let mut trace = trace(&fight.grid, fighter, &all, &[aim; STEPS + 1]);
    let last = orders.len().saturating_sub(1) as u8;
    for running in trace.running.iter_mut().flatten() {
        *running = (*running).min(last);
    }
    Some(trace)
}

/// The player's `orders` for `me` as they are carried out: whoever is told
/// last to strike goes on striking that foe, staying on them if they step
/// away, for as many strikes as the round has room for. Only what is spare
/// is used, so an order put after the strike (a hold will do) keeps it to
/// one. The planner fills its own rounds.
pub fn follow_through(me: &Combatant, orders: &[Order]) -> Vec<Order> {
    let mut all = orders.to_vec();
    let Some(Order::Attack { target, .. }) = orders.last().copied() else {
        return all;
    };
    let ranged = me.weapon.is_ranged();
    let steps = orders.iter().filter_map(|o| o.fixed_steps(ranged));
    let spare = SUB_STEPS.saturating_sub(steps.fold(0, u8::saturating_add));
    let strike = Order::Attack {
        target,
        heavy: false,
    };
    for _ in 0..spare / windup(me) {
        let band = me.weapon.reach.min(RangeBand::Far);
        all.extend([Order::MoveToActor { target, band }, strike]);
    }
    all
}

/// The opponent as the AI side sees it: health is known only as a band
/// (fair perception, Decided 8 Dec 2026), so it is taken at the middle of
/// its band.
pub fn as_seen(o: &Combatant) -> Combatant {
    let mut seen = o.clone();
    let band = u32::from(health_band(o));
    seen.health = (o.max_health * (2 * band + 1) / 8).max(1);
    seen
}

/// The opponent as seen with the difficulty's perception.
fn seen_with(perception: Perception, o: &Combatant) -> Combatant {
    match perception {
        Perception::Fair => as_seen(o),
        Perception::Omniscient => o.clone(),
    }
}

/// Whether a fighter's way to the nearest exit is open this round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WayOut {
    /// No exit can be reached at all.
    None,
    /// Nobody can strike it on its way, as far as it gets this round.
    Free,
    /// An opponent could strike it on the way, first on this sub-step.
    Cut(u8),
}

/// Walks `me`'s flee path the way the resolver would and checks each cell
/// it enters this round against every opponent's reach zone (AI design
/// 6.2: a run an opponent can cut is no run).
pub fn way_out(fight: &Fight, me: &Combatant) -> WayOut {
    let Some((_, path)) = fight.grid.nearest_exit(me.cell) else {
        return WayOut::None;
    };
    let zones: Vec<Zone> = opponents(fight, me.side)
        .map(|o| zone(&fight.grid, o))
        .collect();
    let speed = me.speed();
    let mut credit = 0;
    let mut here = me.cell;
    let mut next = 0;
    for n in 1..=SUB_STEPS {
        credit += speed * STEP_COST;
        while let Some(&cell) = path.get(next) {
            let cost = step_cost(here, cell);
            if credit < cost {
                break;
            }
            credit -= cost;
            here = cell;
            next += 1;
            if zones.iter().any(|z| z.threatens(cell, n)) {
                return WayOut::Cut(n);
            }
        }
        if next == path.len() {
            break;
        }
    }
    WayOut::Free
}

/// The cell `me` can reach this round where the fewest opponents could
/// strike it by the round's end, then the farthest from them, then the
/// cheapest to reach.
pub fn safest_cell(fight: &Fight, me: &Combatant) -> Option<Cell> {
    let zones: Vec<Zone> = opponents(fight, me.side)
        .map(|o| zone(&fight.grid, o))
        .collect();
    let speed = me.speed();
    let limit = speed * STEP_COST * u32::from(SUB_STEPS) / SUBCELLS;
    let far = |c: Cell| {
        opponents(fight, me.side)
            .map(|o| o.cell.distance(c))
            .min()
            .unwrap_or(0)
    };
    fight
        .grid
        .costs_from(me.cell, limit)
        .into_iter()
        .filter(|(_, cost)| sub_steps_for(*cost, speed) <= u32::from(SUB_STEPS))
        .min_by_key(|(c, cost)| {
            let danger = zones.iter().filter(|z| z.threatens(*c, SUB_STEPS)).count();
            (danger, std::cmp::Reverse(far(*c)), *cost, *c)
        })
        .map(|(c, _)| c)
}

/// Average damage of a hit by `a` on `d`, as the resolver deals it.
/// Nothing when the strike cannot harm `d` (a weapon through a wraith);
/// for a spirit's strike, what it drains from resilience (C7).
fn average_damage(a: &Combatant, d: &Combatant) -> u32 {
    if !a.can_harm(d) {
        return 0;
    }
    let struck = if a.drains() {
        Struck::Resilience
    } else {
        Struck::Health
    };
    soaked((a.weapon.min + a.weapon.max) / 2, d, struck)
}

/// Expected damage of one strike, in hundredths: chance to hit times the
/// average damage.
pub fn strike_value(a: &Combatant, d: &Combatant, defending: bool) -> i64 {
    i64::from(strike_chance(a, d, defending)) * i64::from(average_damage(a, d))
}

/// The three ways an opponent may play the round, with weights out of 100.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scenarios {
    pub hold: (i64, Trajectory),
    pub close: (i64, Trajectory),
    pub retreat: (i64, Trajectory),
}

impl Scenarios {
    pub fn all(&self) -> [&(i64, Trajectory); 3] {
        [&self.hold, &self.close, &self.retreat]
    }
}

/// The side intent (AI design 4.4, step 1, and 6.5).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Intent {
    pub focus: Option<ActorKey>,
    /// Committed to the focus, nearest first.
    pub committed: BTreeSet<ActorKey>,
    /// Would overkill the focus, so look elsewhere.
    pub spill: BTreeSet<ActorKey>,
    /// Each committed melee fighter's own cell beside the focus.
    pub slots: BTreeMap<ActorKey, Cell>,
}

/// One search's worth of paths for each cell they start from.
type PathCache = BTreeMap<Cell, PathTree>;
