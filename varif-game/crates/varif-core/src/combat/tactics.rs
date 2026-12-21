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
                Order::Ward | Order::Rite { .. } | Order::Dismount => {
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
/// 4.10). It cannot show more, because the enemy's orders are hidden.
/// `None` for a fighter not in the fight.
pub fn preview(fight: &Fight, me: ActorKey, orders: &[Order]) -> Option<Trace> {
    let fighter = fight.fighter(me)?;
    let aim = orders
        .iter()
        .find_map(|o| o.target())
        .and_then(|t| fight.fighter(t))
        .map_or(fighter.cell, |t| t.cell);
    Some(trace(&fight.grid, fighter, orders, &[aim; STEPS + 1]))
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

/// What one side reads off the fight before anyone plans.
pub struct Reading<'a> {
    pub fight: &'a Fight,
    pub side: Side,
    pub zones: BTreeMap<ActorKey, Zone>,
    pub scenarios: BTreeMap<ActorKey, Scenarios>,
    pub seen: BTreeMap<ActorKey, Combatant>,
    pub intent: Intent,
    /// Paths already found this planning, which many candidates share.
    paths: RefCell<PathCache>,
}

fn allies(fight: &Fight, side: Side) -> impl Iterator<Item = &Combatant> {
    fight
        .fighters
        .values()
        .filter(move |f| f.is_up() && f.side == side)
}

fn opponents(fight: &Fight, side: Side) -> impl Iterator<Item = &Combatant> {
    fight
        .fighters
        .values()
        .filter(move |f| f.is_up() && f.side != side)
}

/// The ally nearest to `cell`, ties to the lower key.
fn nearest_of(fight: &Fight, side: Side, cell: Cell) -> Option<&Combatant> {
    allies(fight, side).min_by_key(|a| (a.cell.distance(cell), a.key))
}

/// The cells of `route` up to the first one within `band` of `aim`.
fn route_until(grid: &FightGrid, from: Cell, aim: Cell, band: RangeBand) -> Vec<Cell> {
    if band.reaches(from, aim) {
        return Vec::new();
    }
    let mut route = grid.path(from, aim).unwrap_or_default();
    if let Some(i) = route.iter().position(|c| band.reaches(*c, aim)) {
        route.truncate(i + 1);
    }
    route
}

/// The three scenarios for opponent `p` against `side` (AI design 4.4,
/// step 5).
fn scenarios(fight: &Fight, side: Side, p: &Combatant, zone: &Zone) -> Scenarios {
    let speed = p.speed();
    let hold = [p.cell; STEPS + 1];
    let close = match nearest_of(fight, side, p.cell) {
        Some(a) => {
            let band = if p.weapon.is_ranged() {
                p.weapon.reach
            } else {
                RangeBand::Engaged
            };
            walk(
                p.cell,
                speed,
                &route_until(&fight.grid, p.cell, a.cell, band),
            )
        }
        None => hold,
    };
    let far = |cell: Cell| {
        allies(fight, side)
            .map(|a| a.cell.distance(cell))
            .min()
            .unwrap_or(0)
    };
    // Distance counts a diagonal as 1, so many cells tie on it. The
    // shortest step among them is the one straight back, and a keyed draw
    // picks between two just as good (left or right of someone in line with
    // us). The cell's own order must not decide: it prefers the lowest x,
    // and whoever fought from the left won even fights two to one.
    let step = |cell: Cell| (cell.x - p.cell.x).pow(2) + (cell.y - p.cell.y).pow(2);
    // A step back: the cell farthest from us it can reach in
    // RETREAT_SUB_STEPS, not a run for the edge.
    let retreat_to = zone
        .arrive
        .iter()
        .filter(|(_, at)| **at <= RETREAT_SUB_STEPS)
        .max_by_key(|(cell, at)| {
            (
                far(**cell),
                std::cmp::Reverse(**at),
                std::cmp::Reverse(step(**cell)),
                ai_draw(fight, p.key, D_RETREAT_BASE + cell.key()),
                std::cmp::Reverse(**cell),
            )
        })
        .map(|(cell, _)| *cell)
        .unwrap_or(p.cell);
    let retreat = walk(
        p.cell,
        speed,
        &fight.grid.path(p.cell, retreat_to).unwrap_or_default(),
    );
    let engaged = allies(fight, side).any(|a| RangeBand::Engaged.reaches(a.cell, p.cell));
    // PLACEHOLDER weights.
    let (mut h, mut c, mut r) = if engaged {
        (50, 25, 25)
    } else if p.weapon.is_ranged() {
        (25, 25, 50)
    } else {
        (25, 50, 25)
    };
    // Half the weight comes from what it actually did in the last rounds
    // (AI design 4.4, step 5; Decided: a 2-round memory).
    let memory = &fight.ai;
    let habit = memory.habit.get(&p.key).filter(|moves| !moves.is_empty());
    if let (Prediction::ReachHabit, Some(moves)) = (memory.difficulty.prediction, habit) {
        let len = moves.len() as i64;
        let share = |kind: Move| 50 * moves.iter().filter(|m| **m == kind).count() as i64 / len;
        h = h / 2 + share(Move::Held);
        c = c / 2 + share(Move::Closed);
        r = 100 - h - c;
    }
    Scenarios {
        hold: (h, hold),
        close: (c, close),
        retreat: (r, retreat),
    }
}

/// How much `me` wants to go for `o` (AI design 5.3), before the side's
/// intent.
fn target_score(me: &Combatant, def: &ArchetypeDef, seen: &Combatant) -> i64 {
    let distance = i64::from(me.cell.distance(seen.cell));
    let base = match def.focus {
        Focus::Nearest => (100 - 10 * distance).max(0),
        Focus::Weakest => 40 * (3 - i64::from(pool_band(me, seen))) + (60 - 6 * distance).max(0),
    };
    // How dangerous it is to us.
    base + strike_value(seen, me, false) / 100
}

fn eligible(profile: &AiProfile, def: &ArchetypeDef, o: &Combatant) -> bool {
    def.leash
        .is_none_or(|leash| profile.post.distance(o.cell) <= leash)
}

impl<'a> Reading<'a> {
    pub fn new(fight: &'a Fight, side: Side) -> Reading<'a> {
        let mut zones = BTreeMap::new();
        let mut scenario_map = BTreeMap::new();
        let mut seen = BTreeMap::new();
        for p in opponents(fight, side) {
            let z = zone(&fight.grid, p);
            scenario_map.insert(p.key, scenarios(fight, side, p, &z));
            zones.insert(p.key, z);
            seen.insert(p.key, seen_with(fight.ai.difficulty.perception, p));
        }
        let mut reading = Reading {
            fight,
            side,
            zones,
            scenarios: scenario_map,
            seen,
            intent: Intent::default(),
            paths: RefCell::new(BTreeMap::new()),
        };
        if fight.ai.difficulty.coordination != Coordination::Off {
            reading.intent = reading.side_intent();
        }
        reading
    }

    fn side_intent(&self) -> Intent {
        let memory = &self.fight.ai;
        let members: Vec<(&Combatant, AiProfile, ArchetypeDef)> = allies(self.fight, self.side)
            .filter(|m| !memory.broken.contains(&m.key))
            .map(|m| {
                let profile = memory.profile(m);
                (m, profile, memory.def(profile.archetype))
            })
            .collect();
        let mut totals: BTreeMap<ActorKey, i64> = BTreeMap::new();
        for (m, profile, def) in &members {
            for o in self.seen.values() {
                if eligible(profile, def, o) && m.can_harm(o) {
                    *totals.entry(o.key).or_default() += target_score(m, def, o);
                }
            }
        }
        let Some(focus) = totals
            .iter()
            .max_by_key(|(key, total)| (**total, std::cmp::Reverse(**key)))
            .map(|(key, _)| *key)
        else {
            return Intent::default();
        };
        let target = &self.seen[&focus];
        let mut attackers: Vec<&(&Combatant, AiProfile, ArchetypeDef)> = members
            .iter()
            .filter(|(_, profile, def)| eligible(profile, def, target))
            .collect();
        attackers.sort_by_key(|(m, _, _)| (m.cell.distance(target.cell), m.key));
        // Health in hundredths, times the cutoff share out of 100. A side
        // of spirits wears down resilience instead (C7).
        let pool = if members.iter().any(|(m, _, _)| m.drains()) {
            target.resilience
        } else {
            target.health
        };
        let cutoff = i64::from(pool) * i64::from(self.fight.ai.difficulty.overkill_pct);
        let mut intent = Intent {
            focus: Some(focus),
            ..Intent::default()
        };
        let pairs = self.fight.ai.difficulty.coordination == Coordination::Pairs;
        let mut committed = 0i64;
        let mut taken: BTreeSet<Cell> = allies(self.fight, self.side)
            .chain(opponents(self.fight, self.side))
            .map(|f| f.cell)
            .collect();
        for (m, _, _) in attackers {
            if committed >= cutoff || (pairs && intent.committed.len() >= 2) {
                intent.spill.insert(m.key);
                continue;
            }
            // Two strikes a round, in hundredths.
            committed += 2 * strike_value(m, target, false);
            intent.committed.insert(m.key);
            if pairs || m.weapon.is_ranged() || RangeBand::Engaged.reaches(m.cell, target.cell) {
                continue;
            }
            let costs = self.fight.grid.costs_from(m.cell, u32::MAX / 4);
            let slot = neighbours(target.cell)
                .filter(|c| self.fight.grid.walkable(*c) && !taken.contains(c))
                .filter_map(|c| costs.get(&c).map(|cost| (*cost, c)))
                .min();
            if let Some((_, cell)) = slot {
                taken.insert(cell);
                intent.slots.insert(m.key, cell);
            }
        }
        intent
    }

    fn path(&self, from: Cell, to: Cell) -> Option<Vec<Cell>> {
        let grid = &self.fight.grid;
        self.paths
            .borrow_mut()
            .entry(from)
            .or_insert_with(|| grid.paths_from(from))
            .path_to(grid, to)
    }

    /// How likely opponent `p` is to go for `me`, out of 100 (AI design
    /// 4.4, step 4).
    fn likelihood(&self, p: &Combatant, me: &Combatant) -> i64 {
        let nearest = nearest_of(self.fight, self.side, p.cell).map(|a| a.key);
        let engaged = RangeBand::Engaged.reaches(p.cell, me.cell);
        let hurt_by_me = self.fight.ai.hurt_by.get(&p.key) == Some(&me.key);
        if nearest == Some(me.key) || engaged || hurt_by_me {
            100
        } else {
            40
        }
    }

    /// Plans `me` by scoring candidates. `morale` is its morale at planning.
    pub fn plan(&self, me: &Combatant, profile: &AiProfile, morale: i32) -> ActorPlan {
        let def = self.fight.ai.def(profile.archetype);
        let likely: BTreeMap<ActorKey, i64> = self
            .seen
            .values()
            .map(|p| (p.key, self.likelihood(p, me)))
            .collect();
        let candidates = self.candidates(me, profile, &def, &likely);
        let difficulty = &self.fight.ai.difficulty;
        let mut best: Option<(i64, usize)> = None;
        for (i, candidate) in candidates.iter().enumerate() {
            let mut score = self.score(me, profile, &def, morale, candidate, &likely);
            if difficulty.jitter_pct > 0 && score > FORBIDDEN {
                let span = 2 * u64::from(difficulty.jitter_pct) + 1;
                let draw = ai_draw(self.fight, me.key, D_JITTER_BASE + i as u64);
                let j = (draw % span) as i64 - i64::from(difficulty.jitter_pct);
                score += score.abs() * j / 100;
            }
            if best.is_none_or(|(b, _)| score > b) {
                best = Some((score, i));
            }
        }
        let chosen = &candidates[best.map(|(_, i)| i).unwrap_or(0)];
        ActorPlan {
            plan: Plan::of(chosen.orders.clone()),
            reason: chosen.reason,
        }
    }

    fn candidates(
        &self,
        me: &Combatant,
        profile: &AiProfile,
        def: &ArchetypeDef,
        likely: &BTreeMap<ActorKey, i64>,
    ) -> Vec<Candidate> {
        let grid = &self.fight.grid;
        let costs = grid.costs_from(me.cell, u32::MAX / 4);
        let speed = me.speed();
        let arrive = |cell: &Cell| costs.get(cell).map(|c| sub_steps_for(*c, speed));
        let mut targets: Vec<&Combatant> = self
            .seen
            .values()
            .filter(|o| eligible(profile, def, o) && me.can_harm(o))
            .collect();
        targets.sort_by_key(|o| (costs.get(&o.cell).copied().unwrap_or(u32::MAX), o.key));
        let focus = self.intent.focus;
        let mut chosen: Vec<&Combatant> = targets.iter().take(3).copied().collect();
        if let Some(f) = focus.and_then(|f| targets.iter().find(|o| o.key == f)) {
            if !chosen.iter().any(|o| o.key == f.key) {
                chosen.push(f);
            }
        }

        let mut out = Vec::new();
        for t in &chosen {
            let strike = Order::Attack {
                target: t.key,
                heavy: false,
            };
            let band = if me.weapon.is_ranged() {
                me.weapon.reach
            } else {
                RangeBand::Engaged
            };
            let target = Some(t.key);
            out.push(Candidate::new(target, ReasonTag::Strike, vec![strike; 3]));
            // A follow goes wherever the target goes, so a leashed fighter
            // only moves to cells it chose.
            if def.leash.is_none() {
                out.push(Candidate::new(
                    target,
                    ReasonTag::Pursue,
                    vec![
                        Order::MoveToActor {
                            target: t.key,
                            band,
                        },
                        strike,
                        strike,
                    ],
                ));
            }
            out.push(Candidate::new(
                target,
                ReasonTag::Defend,
                vec![Order::Defend, strike, strike, Order::Defend],
            ));
            out.push(Candidate::new(
                target,
                ReasonTag::Defend,
                vec![Order::Defend, Order::Defend, strike, strike],
            ));
            // Intercept: a cell in reach of where the target is predicted to
            // be by sub-step 4, that we can stand on by sub-step 3.
            let mut seen_cells = BTreeSet::new();
            for (_, traj) in [
                &self.scenarios[&t.key].close,
                &self.scenarios[&t.key].retreat,
            ] {
                let predicted = traj[4];
                let cell = costs
                    .iter()
                    .filter(|(c, _)| me.weapon.reach.reaches(**c, predicted) && **c != predicted)
                    .filter(|(c, _)| arrive(c).is_some_and(|a| a <= 3))
                    .min_by_key(|(c, cost)| (**cost, **c))
                    .map(|(c, _)| *c);
                if let Some(cell) = cell.filter(|c| *c != me.cell && seen_cells.insert(*c)) {
                    out.push(Candidate::new(
                        target,
                        ReasonTag::Intercept,
                        vec![Order::MoveToTile { cell }, strike, strike],
                    ));
                }
            }
            if focus == Some(t.key) {
                if let Some(&slot) = self.intent.slots.get(&me.key) {
                    out.push(Candidate::new(
                        target,
                        ReasonTag::Flank,
                        vec![Order::MoveToTile { cell: slot }, strike, strike],
                    ));
                }
            }
            if me.weapon.is_ranged() {
                // Kite: shoot, then step to a cell still in range of the
                // target but as far from everyone as can be.
                let far = |c: Cell| self.seen.values().map(|o| o.cell.distance(c)).min();
                let kite = costs
                    .keys()
                    .filter(|c| arrive(c).is_some_and(|a| a <= 4))
                    .filter(|c| me.weapon.reach.reaches(**c, t.cell))
                    .max_by_key(|c| {
                        (
                            far(**c),
                            std::cmp::Reverse(costs[*c]),
                            std::cmp::Reverse(**c),
                        )
                    })
                    .copied();
                if let Some(cell) = kite.filter(|c| *c != me.cell) {
                    out.push(Candidate::new(
                        target,
                        ReasonTag::Strike,
                        vec![strike, Order::MoveToTile { cell }],
                    ));
                }
            }
        }

        out.push(Candidate::new(
            None,
            ReasonTag::Defend,
            vec![Order::Defend; STEPS],
        ));
        // Break off to the safest cell we can reach this round.
        let danger = |c: Cell| -> i64 {
            self.zones
                .iter()
                .filter(|(_, z)| z.threatens(c, SUB_STEPS))
                .map(|(key, _)| likely[key])
                .sum()
        };
        let far = |c: Cell| {
            self.seen
                .values()
                .map(|o| o.cell.distance(c))
                .min()
                .unwrap_or(0)
        };
        let safe = costs
            .iter()
            .filter(|(c, _)| arrive(c).is_some_and(|a| a <= u32::from(SUB_STEPS)))
            .filter(|(c, _)| {
                def.leash
                    .is_none_or(|leash| profile.post.distance(**c) <= leash)
            })
            .min_by_key(|(c, cost)| (danger(**c), std::cmp::Reverse(far(**c)), **cost, **c))
            .map(|(c, _)| *c);
        if let Some(cell) = safe.filter(|c| *c != me.cell) {
            out.push(Candidate::new(
                None,
                ReasonTag::BreakOff,
                vec![Order::MoveToTile { cell }],
            ));
        }
        if me.cell != profile.post && grid.walkable(profile.post) && def.leash.is_some() {
            out.push(Candidate::new(
                None,
                ReasonTag::Reposition,
                vec![Order::MoveToTile { cell: profile.post }],
            ));
        }
        if chosen.is_empty() {
            out.push(Candidate::new(None, ReasonTag::Hold, vec![Order::Hold]));
        }
        out.truncate(self.fight.ai.difficulty.max_candidates.max(1));
        out
    }

    fn score(
        &self,
        me: &Combatant,
        profile: &AiProfile,
        def: &ArchetypeDef,
        morale: i32,
        c: &Candidate,
        likely: &BTreeMap<ActorKey, i64>,
    ) -> i64 {
        let grid = &self.fight.grid;
        let w = def.weights;
        let still = [me.cell; STEPS + 1];
        let scenarios: Vec<(i64, &Trajectory)> = match c.target {
            Some(t) => self.scenarios[&t]
                .all()
                .iter()
                .map(|(w, tr)| (*w, tr))
                .collect(),
            None => vec![(100, &still)],
        };
        let discipline = i64::from(self.fight.ai.difficulty.focus_discipline).clamp(0, 100);
        let overkill = c.target.is_some()
            && c.target == self.intent.focus
            && self.intent.spill.contains(&me.key);
        let mut per_scenario = Vec::new();
        let mut leaves_leash = false;
        for (weight, traj) in &scenarios {
            let tr = trace_with(grid, me, &c.orders, traj, &|a, b| self.path(a, b));
            if let Some(leash) = def.leash {
                leaves_leash |= tr
                    .cells
                    .iter()
                    .any(|cell| profile.post.distance(*cell) > leash);
            }
            let damage: i64 = match c.target {
                Some(t) => {
                    let seen = &self.seen[&t];
                    tr.landings
                        .iter()
                        .filter(|n| {
                            me.weapon
                                .reach
                                .reaches(tr.cells[**n as usize], traj[**n as usize])
                        })
                        .map(|_| strike_value(me, seen, false))
                        .sum()
                }
                None => 0,
            };
            // Past the overkill cutoff, damage on the focus is mostly
            // wasted: it will likely be down before the strike lands.
            let damage = if overkill {
                damage * (100 - discipline) / 100
            } else {
                damage
            };
            let risk = self.risk(me, &tr, likely, c.target.map(|t| (t, *traj)));
            let band = usize::from(health_band(me));
            let fear = [300, 200, 150, 100][band];
            let score = damage * w.damage / 100 - risk * w.risk * fear / 10_000;
            per_scenario.push((*weight, score, tr));
        }
        if leaves_leash {
            return FORBIDDEN;
        }
        let total: i64 = per_scenario.iter().map(|(w, _, _)| *w).sum::<i64>().max(1);
        let expected = per_scenario.iter().map(|(w, s, _)| w * s).sum::<i64>() / total;
        let worst = per_scenario.iter().map(|(_, s, _)| *s).min().unwrap_or(0);
        let wc = i64::from(self.fight.ai.difficulty.worst_case_pct);
        let mut score = ((100 - wc) * expected + wc * worst) / 100;

        let end = per_scenario
            .first()
            .map(|(_, _, tr)| tr.cells[STEPS])
            .unwrap_or(me.cell);
        if let Some(t) = c.target {
            // Aggression: ground gained on the target, as it stands now.
            let at = self.seen[&t].cell;
            let gained = i64::from(me.cell.distance(at)) - i64::from(end.distance(at));
            score += gained.max(0) * w.aggression;
            if self.intent.focus == Some(t) && self.intent.committed.contains(&me.key) {
                score += discipline * 4;
            }
            let band = i64::from(pool_band(me, &self.seen[&t]));
            if band <= 1 && expected > 0 && !overkill {
                score += (2 - band) * 150 * w.ally / 100;
            }
        }
        if c.reason == ReasonTag::BreakOff {
            // Ground given up costs what ground gained is worth. If giving
            // it up were free, a fighter could close and back off for ever
            // without striking, and be paid for every approach. The worse
            // hurt it is, the less it minds.
            let nearest = self
                .seen
                .values()
                .min_by_key(|o| (me.cell.distance(o.cell), o.key));
            if let Some(o) = nearest {
                let lost = i64::from(end.distance(o.cell)) - i64::from(me.cell.distance(o.cell));
                let band = i64::from(health_band(me));
                score -= lost.max(0) * w.aggression * band / 3;
            }
        }
        if c.target.is_none() {
            let shaken = i64::from((def.break_at + 25 - morale).max(0));
            score += shaken * 20 * w.morale / 100;
        }
        if def.leash.is_some() {
            score -= i64::from(profile.post.distance(end)) * w.position;
        }
        let tile_end = c
            .orders
            .iter()
            .any(|o| matches!(o, Order::MoveToTile { .. }));
        if tile_end && end != me.cell && self.zones.values().any(|z| z.arrive.contains_key(&end)) {
            // Someone else could want that cell, and who keeps it is a draw
            // the planner cannot see (AI design 4.4).
            score -= 50;
        }
        score
    }

    /// Expected damage taken over the round on the cells of `tr`, in
    /// hundredths, weighted by how likely each opponent is to go for us.
    /// Expected damage taken over the round on the cells of `tr`, in
    /// hundredths, weighted by how likely each opponent is to go for us.
    ///
    /// The candidate's own target is played by its scenario: it strikes only
    /// where it stands still for a whole windup within reach of us. Anyone
    /// else is read off its reach zone. Either way an opponent strikes at
    /// most once per windup, from the first sub-step it could.
    fn risk(
        &self,
        me: &Combatant,
        tr: &Trace,
        likely: &BTreeMap<ActorKey, i64>,
        target: Option<(ActorKey, &Trajectory)>,
    ) -> i64 {
        let mut risk = 0;
        for (key, z) in &self.zones {
            let p = &self.seen[key];
            let wind = windup(p);
            let can_land = |n: u8| -> bool {
                let i = usize::from(n);
                match target {
                    Some((t, traj)) if t == *key => {
                        n >= wind
                            && traj[i - usize::from(wind)..=i]
                                .iter()
                                .all(|c| *c == traj[i])
                            && p.weapon.reach.reaches(traj[i], tr.cells[i])
                    }
                    _ => z.threatens(tr.cells[i], n),
                }
            };
            let mut sum = 0;
            let mut n = 1;
            while n <= SUB_STEPS {
                if can_land(n) {
                    sum += strike_value(p, me, tr.defending[usize::from(n)]);
                    n += wind;
                } else {
                    n += 1;
                }
            }
            risk += sum * likely[key] / 100;
        }
        risk
    }
}

fn neighbours(c: Cell) -> impl Iterator<Item = Cell> {
    [
        (0, -1),
        (1, 0),
        (0, 1),
        (-1, 0),
        (1, -1),
        (1, 1),
        (-1, 1),
        (-1, -1),
    ]
    .into_iter()
    .map(move |(dx, dy)| Cell::new(c.x + dx, c.y + dy))
}

/// One candidate plan.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Candidate {
    target: Option<ActorKey>,
    reason: ReasonTag,
    orders: Vec<Order>,
}

impl Candidate {
    fn new(target: Option<ActorKey>, reason: ReasonTag, orders: Vec<Order>) -> Candidate {
        Candidate {
            target,
            reason,
            orders,
        }
    }
}
