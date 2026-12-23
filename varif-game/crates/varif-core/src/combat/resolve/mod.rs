//! The round resolver: plans in, events out (combat spec 4.4 to 4.10).

use super::event::{CombatEvent, RiteHalf, Struck, WhiffReason};
use super::fate::accepts_yield;
use super::fighter::{Binding, Combatant, MountState, RiteUnmoved, Side, Standing};
use super::grid::{step_cost, Cell, RangeBand, STEP_COST};
use super::key::ActorKey;
use super::order::{Condition, Order, Plan, PlanError, Trigger, RITE_REACH, SUB_STEPS};
use super::wound::{Severity, DOWNED_SEVERITY};
use super::{Fight, Purpose, OUTSIDE_SUB_STEPS};
use crate::skills::{RIDING_SPARES, WEAPON_SKILL_HIT};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

mod runners;
use runners::*;

/// The chance to hit before modifiers, out of 100. PLACEHOLDER.
pub const BASE_HIT: u32 = 60;
/// What a Defend takes off a strike's chance to hit. PLACEHOLDER.
pub const DEFEND_BONUS: u32 = 20;
/// Fatigue a heavy strike costs when it lands. PLACEHOLDER.
pub const HEAVY_FATIGUE_COST: u32 = 5;
const MIN_HIT: i64 = 5;
const MAX_HIT: i64 = 95;

/// Rounds a ward holds once raised, the one it was raised in included
/// (C7). PLACEHOLDER.
pub const WARD_ROUNDS: u8 = 2;
/// What a ward takes off a spirit's chance to strike the warded fighter.
/// PLACEHOLDER.
pub const WARD_BONUS: u32 = 20;
/// Rounds the naming holds a spirit, the one it was spoken in included: to
/// the end of the next round (Rites and Wards design).
pub const BOUND_ROUNDS: u8 = 2;
/// Out of 100, the chance that a hit on a mounted unit lands on the horse
/// (combat spec 9). PLACEHOLDER: 50% each.
pub const MOUNT_HIT_PCT: u32 = 50;

/// The last level that adds 2 to [`level_bonus`]. PLACEHOLDER.
const STEEP_LEVELS: u32 = 6;

/// Accuracy and defence from level. PLACEHOLDER: +2 a level above 1 up to
/// level 6, then +1 every second level, so level 30 has 22.
pub fn level_bonus(level: u32) -> u32 {
    let steep = level.min(STEEP_LEVELS).saturating_sub(1) * 2;
    steep + level.saturating_sub(STEEP_LEVELS) / 2
}

/// Lost accuracy from fighting tired. PLACEHOLDER: 1 for each 5 fatigue
/// under 50.
pub fn fatigue_penalty(fatigue: u32) -> u32 {
    50u32.saturating_sub(fatigue) / 5
}

pub fn defend_bonus(defending: bool) -> u32 {
    if defending {
        DEFEND_BONUS
    } else {
        0
    }
}

/// The chance out of 100 that a hit on `rider` lands on their horse.
pub fn mount_hit_pct(rider: &Combatant) -> u32 {
    MOUNT_HIT_PCT.saturating_sub(rider.riding * RIDING_SPARES)
}

/// The chance out of 100 that `attacker` hits `defender`, from 5 to 95.
pub fn to_hit(attacker: &Combatant, defender: &Combatant, defending: bool) -> u32 {
    let chance = i64::from(BASE_HIT)
        + i64::from(level_bonus(attacker.level))
        + i64::from(attacker.weapon_rank * WEAPON_SKILL_HIT)
        + i64::from(attacker.first_round_hit)
        - i64::from(level_bonus(defender.level))
        - i64::from(defend_bonus(defending))
        - i64::from(fatigue_penalty(attacker.fatigue));
    chance.clamp(MIN_HIT, MAX_HIT) as u32
}

/// The chance out of 100 that `attacker`'s strike hits `defender`: the
/// ordinary [`to_hit`], less [`WARD_BONUS`] when a spirit strikes a warded
/// fighter (C7).
pub fn strike_chance(attacker: &Combatant, defender: &Combatant, defending: bool) -> u32 {
    let chance = to_hit(attacker, defender, defending);
    if attacker.drains() && defender.ward > 0 {
        chance.saturating_sub(WARD_BONUS).max(MIN_HIT as u32)
    } else {
        chance
    }
}

/// What one hit of `raw` takes off the pool it `struck` on `defender`,
/// after what soaks it: armour and a twentieth of fortitude for health, a
/// twentieth of willpower for resilience (C7, PLACEHOLDER). At least 1.
pub fn soaked(raw: u32, defender: &Combatant, struck: Struck) -> u32 {
    let mount = defender.mount.as_ref();
    let soak = match struck {
        Struck::Health => defender.armour + defender.fortitude() / 20,
        Struck::Resilience => defender.willpower() / 20,
        Struck::MountHealth => mount.map_or(0, |m| m.armour + m.fortitude() / 20),
        Struck::MountResilience => mount.map_or(0, |m| m.willpower() / 20),
    };
    raw.saturating_sub(soak).max(1)
}

impl Fight {
    /// Plays one round: checks every plan, then runs the [`SUB_STEPS`]
    /// sub-steps and settles where everyone ends. Fighters on their feet
    /// with no plan hold. On an error nothing changes.
    ///
    /// The caller gives every side's plans. In play the world asks
    /// [`super::plan_side`] for the sides the player does not plan
    /// ([`super::ActiveFight`]).
    pub fn resolve_round(
        &mut self,
        plans: &BTreeMap<ActorKey, Plan>,
    ) -> Result<Vec<CombatEvent>, PlanError> {
        if self.outcome.is_some() {
            return Err(PlanError::FightOver);
        }
        self.check_plans(plans)?;

        let mut runners: BTreeMap<ActorKey, Runner> = self
            .fighters
            .values()
            .filter(|f| f.is_up())
            .map(|f| {
                let plan = plans.get(&f.key).cloned().unwrap_or_default();
                let runner = Runner {
                    queue: plan.orders.into_iter().collect(),
                    active: None,
                    condition: plan.condition,
                    speed: f.speed(),
                    credit: 0,
                    path: vec![f.cell],
                    moved_last: false,
                    arrived_at_exit: false,
                    yielding: false,
                };
                (f.key, runner)
            })
            .collect();

        let mut events = Vec::new();
        let mut last_attacked: BTreeSet<ActorKey> = BTreeSet::new();
        let mut last_downed: BTreeSet<ActorKey> = BTreeSet::new();
        for n in 1..=SUB_STEPS {
            let (attacked, downed) =
                self.sub_step(n, &mut runners, &last_attacked, &last_downed, &mut events);
            last_attacked = attacked;
            last_downed = downed;
        }

        self.settle_end_cells(&runners, &mut events);
        for fighter in self.fighters.values_mut() {
            fighter.ward = fighter.ward.saturating_sub(1);
            if let Some(bound) = &mut fighter.bound {
                bound.rounds = bound.rounds.saturating_sub(1);
                if bound.rounds == 0 {
                    fighter.bound = None;
                    if fighter.is_up() {
                        events.push(CombatEvent::Unbound { actor: fighter.key });
                    }
                }
            }
        }
        events.push(CombatEvent::RoundEnded { round: self.round });
        self.round += 1;
        for fighter in self.fighters.values_mut() {
            fighter.first_round_hit = 0;
        }
        if let Some(outcome) = self.check_outcome() {
            self.outcome = Some(outcome);
            events.push(CombatEvent::FightOver { outcome });
        }
        Ok(events)
    }

    fn check_plans(&self, plans: &BTreeMap<ActorKey, Plan>) -> Result<(), PlanError> {
        for (&actor, plan) in plans {
            let fighter = self
                .fighters
                .get(&actor)
                .ok_or(PlanError::UnknownFighter(actor))?;
            if !fighter.is_up() {
                return Err(PlanError::NotStanding(actor));
            }
            let ranged = fighter.weapon.is_ranged();
            let then = plan.condition.map(|c| c.then);
            for order in plan.orders.iter().chain(then.iter()) {
                if let Some(target) = order.target() {
                    if target == actor {
                        return Err(PlanError::TargetsSelf(actor));
                    }
                    if !self.fighters.contains_key(&target) {
                        return Err(PlanError::UnknownTarget { actor, target });
                    }
                }
                match order {
                    Order::MoveToTile { cell } if !self.grid.walkable(*cell) => {
                        return Err(PlanError::Unwalkable { actor, cell: *cell });
                    }
                    Order::Attack { heavy: true, .. } if ranged => {
                        return Err(PlanError::HeavyShot(actor));
                    }
                    Order::Flee if self.grid.exits.is_empty() => {
                        return Err(PlanError::NoExit(actor));
                    }
                    Order::CallName { target } if self.fighters[target].side != fighter.side => {
                        let target = *target;
                        return Err(PlanError::NotAnAlly { actor, target });
                    }
                    Order::Rite { .. } if !fighter.rites.litany => {
                        return Err(PlanError::NoLitany(actor));
                    }
                    Order::Dismount if fighter.ridden().is_none() => {
                        return Err(PlanError::NotMounted(actor));
                    }
                    _ => {}
                }
            }
            if let Some(Condition {
                trigger: Trigger::TargetInBand { target, .. },
                ..
            }) = plan.condition
            {
                if !self.fighters.contains_key(&target) {
                    return Err(PlanError::UnknownTarget { actor, target });
                }
            }
            let steps: u32 = plan
                .orders
                .iter()
                .filter_map(|o| o.fixed_steps(ranged))
                .map(u32::from)
                .sum();
            if steps > u32::from(SUB_STEPS) {
                return Err(PlanError::TooLong { actor, steps });
            }
        }
        Ok(())
    }

    /// One sub-step, stage by stage (combat spec 4.5). Every stage reads the
    /// state at the end of the previous sub-step (`prev`). Returns who was
    /// struck at and who went down, for the next sub-step's conditions.
    fn sub_step(
        &mut self,
        n: u8,
        runners: &mut BTreeMap<ActorKey, Runner>,
        last_attacked: &BTreeSet<ActorKey>,
        last_downed: &BTreeSet<ActorKey>,
        events: &mut Vec<CombatEvent>,
    ) -> (BTreeSet<ActorKey>, BTreeSet<ActorKey>) {
        events.push(CombatEvent::SubStepBegan { n });
        let prev = self.fighters.clone();
        fire_conditions(runners, &prev, last_attacked, last_downed, events);
        self.start_orders(n, runners, &prev, events);
        self.move_all(runners, &prev, events);
        let blows = self.strike(n, runners, &prev, events);
        let finishing = tick_windups(runners);
        let (downed, thrown) = self.land_blows(&blows, runners, events);
        throw_riders(runners, thrown);
        self.finish_wards_and_dismounts(finishing, events);
        self.flee(runners, events);
        self.settle_yields(n, runners, events);
        self.break_bindings(events);
        (blows.attacked, downed)
    }

    /// Stage 2: finish moves that are done and start each fighter's next
    /// order.
    fn start_orders(
        &self,
        n: u8,
        runners: &mut BTreeMap<ActorKey, Runner>,
        prev: &BTreeMap<ActorKey, Combatant>,
        events: &mut Vec<CombatEvent>,
    ) {
        // 2. Targets: finish moves that are done and start the next order.
        for (&key, runner) in runners.iter_mut() {
            self.advance_orders(n, key, runner, prev, events);
        }
    }

    /// Stages 3 to 5: trace every move against `prev`, record it, and move
    /// the fighters all at once.
    fn move_all(
        &mut self,
        runners: &mut BTreeMap<ActorKey, Runner>,
        prev: &BTreeMap<ActorKey, Combatant>,
        events: &mut Vec<CombatEvent>,
    ) {
        // 3 to 5. Trace, record and move, all at once.
        let mut traced: BTreeMap<ActorKey, Vec<Cell>> = BTreeMap::new();
        for (&key, runner) in runners.iter_mut() {
            let cells = self.trace(key, runner, prev);
            runner.moved_last = !cells.is_empty();
            if !cells.is_empty() {
                traced.insert(key, cells);
            }
        }
        for (key, cells) in traced {
            let runner = runners.get_mut(&key).expect("traced runner");
            runner.path.extend(cells.iter().copied());
            if let Some(fighter) = self.fighters.get_mut(&key) {
                fighter.cell = *cells.last().expect("non-empty trace");
            }
            events.push(CombatEvent::Moved { actor: key, cells });
        }
    }

    /// Stage 6: strikes and rites that land this sub-step, against the
    /// positions after its moves. Damage is collected, not yet applied.
    fn strike(
        &mut self,
        n: u8,
        runners: &mut BTreeMap<ActorKey, Runner>,
        prev: &BTreeMap<ActorKey, Combatant>,
        events: &mut Vec<CombatEvent>,
    ) -> Blows {
        // 6. Strikes, against the positions after this sub-step's moves.
        // Damage is collected and applied together in the next stage.
        let defending: BTreeSet<ActorKey> = runners
            .iter()
            .filter(|(_, r)| {
                matches!(
                    r.active,
                    Some(Active::Fixed {
                        order: Order::Defend,
                        ..
                    })
                )
            })
            .map(|(&key, _)| key)
            .collect();
        // Strikes and rites both land on the last sub-step of their windup.
        let strikes: Vec<(ActorKey, Order)> = runners
            .iter()
            .filter_map(|(&key, r)| match r.active {
                Some(Active::Fixed {
                    order: order @ (Order::Attack { .. } | Order::Rite { .. }),
                    left: 1,
                }) => Some((key, order)),
                _ => None,
            })
            .collect();
        let mut harm: BTreeMap<(ActorKey, Struck), u32> = BTreeMap::new();
        // Spirits taking harm from a spirit-bane blow this sub-step:
        // brought down now, they are banished.
        let mut spirit_blows: BTreeSet<ActorKey> = BTreeSet::new();
        let mut named: BTreeMap<ActorKey, ActorKey> = BTreeMap::new();
        let mut sent_back: BTreeSet<ActorKey> = BTreeSet::new();
        let mut wounds: Vec<(ActorKey, Severity, bool)> = Vec::new();
        let mut attacked = BTreeSet::new();
        for (attacker, order) in strikes {
            let target = order.target().expect("strikes and rites name a target");
            let target_up = prev.get(&target).is_some_and(Combatant::is_up);
            if !target_up {
                events.push(CombatEvent::TargetGone { attacker, target });
            } else if let Order::Rite { .. } = order {
                let a = &self.fighters[&attacker];
                let t = &self.fighters[&target];
                if !RITE_REACH.reaches(a.cell, t.cell) {
                    events.push(CombatEvent::StrikeWhiffed {
                        attacker,
                        target,
                        reason: WhiffReason::OutOfReach,
                    });
                } else {
                    let correct = crate::rng::roll_chance(
                        self.draw(n, attacker, Purpose::Rite, 0),
                        // The plans were checked: a speaker knows the litany.
                        a.rite_odds(t).map_or(0, |odds| odds.chance),
                    );
                    let half = if t.bound.is_some_and(|b| b.by == attacker) {
                        RiteHalf::Reversal
                    } else {
                        RiteHalf::Naming
                    };
                    attacked.insert(target);
                    events.push(CombatEvent::RiteResolved {
                        actor: attacker,
                        target,
                        half,
                        correct,
                    });
                    if correct && t.spirit.is_some() {
                        // Two speakers may finish a naming together: the
                        // first of them holds the spirit.
                        let taken = named.contains_key(&target);
                        let why = a
                            .rite_unmoved(t)
                            .or(taken.then_some(RiteUnmoved::HeldByAnother));
                        match (why, half) {
                            (Some(why), _) => events.push(CombatEvent::RiteUnmoved {
                                actor: attacker,
                                target,
                                why,
                            }),
                            (None, RiteHalf::Naming) => {
                                named.insert(target, attacker);
                            }
                            (None, RiteHalf::Reversal) => {
                                sent_back.insert(target);
                            }
                        }
                    }
                }
            } else {
                let a = &self.fighters[&attacker];
                let t = &self.fighters[&target];
                if !a.may_strike(target) {
                    // Bound while its strike was on the way.
                    events.push(CombatEvent::StrikeWhiffed {
                        attacker,
                        target,
                        reason: WhiffReason::Bound,
                    });
                } else if !a.weapon.reach.reaches(a.cell, t.cell) {
                    events.push(CombatEvent::StrikeWhiffed {
                        attacker,
                        target,
                        reason: WhiffReason::OutOfReach,
                    });
                } else if !a.can_harm(t) {
                    // An ordinary weapon passes through a wraith (Decided,
                    // 8 Dec 2026).
                    events.push(CombatEvent::StrikeWhiffed {
                        attacker,
                        target,
                        reason: WhiffReason::PassedThrough,
                    });
                } else {
                    let chance = strike_chance(a, t, defending.contains(&target));
                    let hit =
                        crate::rng::roll_chance(self.draw(n, attacker, Purpose::Hit, 0), chance);
                    // A hit on a mounted unit lands on the rider or the
                    // horse (combat spec 9).
                    let on_mount = hit
                        && t.ridden().is_some()
                        && crate::rng::roll_chance(
                            self.draw(n, attacker, Purpose::HitLocation, 0),
                            mount_hit_pct(t),
                        );
                    let struck = match (a.drains(), on_mount) {
                        (false, false) => Struck::Health,
                        (true, false) => Struck::Resilience,
                        (false, true) => Struck::MountHealth,
                        (true, true) => Struck::MountResilience,
                    };
                    let mut dealt = if hit {
                        let raw = crate::rng::roll_range(
                            self.draw(n, attacker, Purpose::Damage, 0),
                            a.weapon.min,
                            a.weapon.max,
                        );
                        // A hit always deals at least 1, so no fight stalls.
                        soaked(raw, t, struck)
                    } else {
                        0
                    };
                    attacked.insert(target);
                    // What a gift spares adds up in hundredths, so that a
                    // fifth off a drain of 2 is not lost to rounding.
                    let mut spared = None;
                    if struck == Struck::Resilience && t.drain_spared > 0 {
                        let hundredths = t.spared_carry + dealt * t.drain_spared;
                        dealt -= (hundredths / 100).min(dealt);
                        spared = Some(hundredths % 100);
                    }
                    if dealt > 0 {
                        let total = harm.entry((target, struck)).or_insert(0);
                        *total = total.saturating_add(dealt);
                        if struck == Struck::Health && t.spirit.is_some() && a.spirit_bane {
                            spirit_blows.insert(target);
                        }
                    }
                    events.push(CombatEvent::AttackResolved {
                        attacker,
                        target,
                        hit,
                        damage: dealt,
                        struck,
                    });
                    if let Some(carry) = spared {
                        let t = self.fighters.get_mut(&target).expect("target");
                        t.spared_carry = carry;
                    }
                    // Only flesh is wounded: a drain leaves none.
                    if !struck.drains() {
                        if let Some(severity) = Severity::for_hit(dealt) {
                            wounds.push((target, severity, on_mount));
                            if !on_mount {
                                events.push(CombatEvent::Wounded {
                                    actor: target,
                                    severity,
                                });
                            }
                        }
                    }
                }
            }
            if matches!(order, Order::Attack { heavy: true, .. }) {
                let a = self.fighters.get_mut(&attacker).expect("attacker");
                a.fatigue = a.fatigue.saturating_sub(HEAVY_FATIGUE_COST);
            }
        }
        Blows {
            harm,
            spirit_blows,
            named,
            sent_back,
            wounds,
            attacked,
        }
    }

    /// Stage 7, first part: damage and wounds land together; then who went
    /// down and which riders were thrown.
    fn land_blows(
        &mut self,
        blows: &Blows,
        runners: &mut BTreeMap<ActorKey, Runner>,
        events: &mut Vec<CombatEvent>,
    ) -> (BTreeSet<ActorKey>, BTreeSet<ActorKey>) {
        // 7. Status: damage lands together, then the fallen and the fled.
        for &(target, severity, on_mount) in &blows.wounds {
            let fighter = self.fighters.get_mut(&target).expect("struck fighter");
            match fighter.mount.as_mut().filter(|_| on_mount) {
                Some(mount) => mount.wounds.push(severity),
                None => fighter.wounds.push(severity),
            }
        }
        let mut downed = BTreeSet::new();
        let mut thrown = BTreeSet::new();
        for (&(target, struck), &dealt) in &blows.harm {
            let fighter = self.fighters.get_mut(&target).expect("struck fighter");
            let fell = match struck {
                Struck::Health => {
                    fighter.health = fighter.health.saturating_sub(dealt);
                    fighter.health == 0
                }
                Struck::Resilience => {
                    fighter.resilience = fighter.resilience.saturating_sub(dealt);
                    fighter.resilience == 0
                }
                Struck::MountHealth | Struck::MountResilience => {
                    let mount = fighter.mount.as_mut().expect("a struck horse");
                    let was_ridden = mount.is_ridden();
                    let gone = if struck == Struck::MountHealth {
                        mount.health = mount.health.saturating_sub(dealt);
                        if mount.health == 0 && mount.state != MountState::Killed {
                            mount.state = MountState::Killed;
                            events.push(CombatEvent::MountKilled { rider: target });
                            true
                        } else {
                            false
                        }
                    } else {
                        mount.resilience = mount.resilience.saturating_sub(dealt);
                        if mount.resilience == 0 && was_ridden {
                            mount.state = MountState::Bolted;
                            events.push(CombatEvent::MountBolted { rider: target });
                            true
                        } else {
                            false
                        }
                    };
                    if gone && was_ridden {
                        thrown.insert(target);
                    }
                    false
                }
            };
            if !(fell && fighter.is_up()) {
                continue;
            }
            fighter.standing = Standing::Downed;
            downed.insert(target);
            if let Some(runner) = runners.get_mut(&target) {
                runner.queue.clear();
                runner.active = None;
                runner.condition = None;
            }
            events.push(CombatEvent::Downed { actor: target });
            if struck == Struck::Health {
                // Going down always leaves a wound (combat spec 7). Being
                // drained to nothing leaves none on the body.
                fighter.wounds.push(DOWNED_SEVERITY);
                events.push(CombatEvent::Wounded {
                    actor: target,
                    severity: DOWNED_SEVERITY,
                });
            }
            if fighter.spirit.is_some() && blows.spirit_blows.contains(&target) {
                fighter.banished = true;
                events.push(CombatEvent::Banished { actor: target });
            }
            // A riderless horse bolts (AI design 8.5).
            if let Some(mount) = fighter.mount.as_mut().filter(|m| m.is_ridden()) {
                mount.state = MountState::Bolted;
                events.push(CombatEvent::MountBolted { rider: target });
            }
        }
        self.land_rites(blows, runners, &mut downed, events);
        (downed, thrown)
    }

    /// Stage 7, still with the blows: spirits sent back by a reversal are
    /// banished whatever health they had, and spirits named are held.
    fn land_rites(
        &mut self,
        blows: &Blows,
        runners: &mut BTreeMap<ActorKey, Runner>,
        downed: &mut BTreeSet<ActorKey>,
        events: &mut Vec<CombatEvent>,
    ) {
        for &target in &blows.sent_back {
            let fighter = self.fighters.get_mut(&target).expect("a spirit sent back");
            if fighter.is_up() {
                fighter.standing = Standing::Downed;
                fighter.health = 0;
                downed.insert(target);
                if let Some(runner) = runners.get_mut(&target) {
                    runner.queue.clear();
                    runner.active = None;
                    runner.condition = None;
                }
                events.push(CombatEvent::Downed { actor: target });
            }
            // A blow in the same sub-step may have banished it already.
            if !fighter.banished {
                fighter.banished = true;
                events.push(CombatEvent::Banished { actor: target });
            }
        }
        for (&target, &by) in &blows.named {
            let fighter = self.fighters.get_mut(&target).expect("a named spirit");
            if !fighter.is_up() {
                continue;
            }
            fighter.bound = Some(Binding {
                by,
                rounds: BOUND_ROUNDS,
            });
            events.push(CombatEvent::Bound {
                actor: target,
                by,
                rounds: BOUND_ROUNDS,
            });
        }
    }

    /// Stage 7, last: a spirit whose speaker is no longer on their feet is
    /// held no more.
    fn break_bindings(&mut self, events: &mut Vec<CombatEvent>) {
        let up: BTreeSet<ActorKey> = self
            .fighters
            .values()
            .filter(|f| f.is_up())
            .map(|f| f.key)
            .collect();
        for fighter in self.fighters.values_mut() {
            if fighter.bound.is_some_and(|b| !up.contains(&b.by)) {
                fighter.bound = None;
                if fighter.is_up() {
                    events.push(CombatEvent::Unbound { actor: fighter.key });
                }
            }
        }
    }

    /// Stage 7: wards and dismounts whose windup ended this sub-step.
    fn finish_wards_and_dismounts(
        &mut self,
        finishing: Vec<(ActorKey, Order)>,
        events: &mut Vec<CombatEvent>,
    ) {
        for (key, order) in finishing {
            let Some(fighter) = self.fighters.get_mut(&key).filter(|f| f.is_up()) else {
                continue;
            };
            match order {
                Order::CallName { target } => {
                    let from = fighter.cell;
                    // They must be there to answer.
                    let friend = self
                        .fighters
                        .get_mut(&target)
                        .filter(|t| t.is_up() && RangeBand::Engaged.reaches(from, t.cell));
                    events.push(match friend {
                        Some(friend) => {
                            friend.ward = WARD_ROUNDS;
                            CombatEvent::NameCalled {
                                actor: key,
                                target,
                                rounds: WARD_ROUNDS,
                            }
                        }
                        None => CombatEvent::NameUnanswered { actor: key, target },
                    });
                }
                Order::Ward => {
                    fighter.ward = WARD_ROUNDS;
                    events.push(CombatEvent::Warded {
                        actor: key,
                        rounds: WARD_ROUNDS,
                    });
                }
                _ => {
                    if let Some(mount) = fighter.mount.as_mut().filter(|m| m.is_ridden()) {
                        mount.state = MountState::Dismounted;
                        events.push(CombatEvent::Dismounted { actor: key });
                    }
                }
            }
        }
    }

    /// Stage 7: fighters who reached an exit leave the field.
    fn flee(&mut self, runners: &mut BTreeMap<ActorKey, Runner>, events: &mut Vec<CombatEvent>) {
        for (&key, runner) in runners.iter_mut() {
            if !runner.arrived_at_exit {
                continue;
            }
            runner.arrived_at_exit = false;
            let fighter = self.fighters.get_mut(&key).expect("fleeing fighter");
            // A spirit held by the naming cannot leave.
            if fighter.is_up() && fighter.bound.is_none() {
                fighter.standing = Standing::Fled;
                runner.queue.clear();
                runner.active = None;
                runner.condition = None;
                events.push(CombatEvent::Fled { actor: key });
            }
        }
    }

    /// Stage 7, last: yields are accepted or refused.
    fn settle_yields(
        &mut self,
        n: u8,
        runners: &mut BTreeMap<ActorKey, Runner>,
        events: &mut Vec<CombatEvent>,
    ) {
        // Yields, each decided on the state before any of this sub-step's
        // yields, so the order fighters are taken in does not matter.
        let mut decided: Vec<(ActorKey, Option<Side>)> = Vec::new();
        for (&key, runner) in runners.iter_mut() {
            if !std::mem::take(&mut runner.yielding) {
                continue;
            }
            // A strike this sub-step that Downed it comes first.
            let Some(side) = self
                .fighters
                .get(&key)
                .filter(|f| f.is_up())
                .map(|f| f.side)
            else {
                continue;
            };
            // Every other side still standing must take the yield (C6).
            let sides: BTreeSet<Side> = self
                .fighters
                .values()
                .filter(|f| f.is_up() && f.side != side)
                .map(|f| f.side)
                .collect();
            let refused_by = sides
                .into_iter()
                .find(|by| !accepts_yield(self, *by, key, n));
            decided.push((key, refused_by));
        }
        for (key, refused_by) in decided {
            if let Some(by) = refused_by {
                events.push(CombatEvent::YieldRefused { actor: key, by });
                continue;
            }
            let fighter = self.fighters.get_mut(&key).expect("yielding fighter");
            fighter.standing = Standing::Yielded;
            let runner = runners.get_mut(&key).expect("yielding runner");
            runner.queue.clear();
            runner.active = None;
            runner.condition = None;
            events.push(CombatEvent::Yielded { actor: key });
        }
    }

    /// Ends a move that is done and starts orders until one is running or
    /// the plan is spent. A move that needs no step ends at once and the
    /// next order starts in the same sub-step.
    fn advance_orders(
        &self,
        n: u8,
        key: ActorKey,
        runner: &mut Runner,
        prev: &BTreeMap<ActorKey, Combatant>,
        events: &mut Vec<CombatEvent>,
    ) {
        let Some(me) = prev.get(&key).filter(|f| f.is_up()) else {
            return;
        };
        let here = me.cell;
        if me.bound.is_some() && matches!(runner.active, Some(Active::Route { flee: true, .. })) {
            runner.active = None;
        }
        let done = match &runner.active {
            Some(Active::Route { route, flee }) => route.is_empty() && !flee,
            Some(Active::Follow { target, band }) => prev
                .get(target)
                .is_none_or(|t| !t.is_up() || band.reaches(here, t.cell)),
            _ => false,
        };
        if done {
            runner.active = None;
        }
        while runner.active.is_none() {
            let Some(order) = runner.queue.pop_front() else {
                return;
            };
            runner.credit = 0;
            // A bound spirit turns on the one who named it, and cannot run.
            let order = match (me.bound, order) {
                (Some(_), Order::Flee) => continue,
                (Some(bound), Order::Attack { heavy, .. }) => Order::Attack {
                    target: bound.by,
                    heavy,
                },
                (Some(bound), Order::MoveToActor { band, .. }) => Order::MoveToActor {
                    target: bound.by,
                    band,
                },
                (_, order) => order,
            };
            match order {
                Order::MoveToTile { cell } => {
                    if let Some(path) = self.grid.path(here, cell).filter(|p| !p.is_empty()) {
                        runner.active = Some(Active::Route {
                            route: path.into(),
                            flee: false,
                        });
                    }
                }
                Order::Flee => {
                    if let Some((_, path)) = self.grid.nearest_exit(here) {
                        runner.active = Some(Active::Route {
                            route: path.into(),
                            flee: true,
                        });
                    }
                }
                Order::MoveToActor { target, band } => {
                    let still_far = prev
                        .get(&target)
                        .is_some_and(|t| t.is_up() && !band.reaches(here, t.cell));
                    if still_far {
                        runner.active = Some(Active::Follow { target, band });
                    }
                }
                Order::Attack { target, heavy } => {
                    let steps = order
                        .fixed_steps(me.weapon.is_ranged())
                        .expect("attacks have a fixed length");
                    let lands_on = n + steps - 1;
                    if lands_on > SUB_STEPS {
                        // ASSUMPTION: a windup that cannot land this round is
                        // dropped, with the rest of the plan; orders never
                        // carry into the next round.
                        runner.queue.clear();
                        return;
                    }
                    runner.active = Some(Active::Fixed { order, left: steps });
                    events.push(CombatEvent::AttackStarted {
                        actor: key,
                        target,
                        heavy,
                        lands_on,
                    });
                }
                Order::Rite { target } => {
                    let steps = order.fixed_steps(false).expect("rites have a fixed length");
                    let lands_on = n + steps - 1;
                    if lands_on > SUB_STEPS {
                        // Like a windup: a rite that cannot land this
                        // round is dropped, with the rest of the plan.
                        runner.queue.clear();
                        return;
                    }
                    runner.active = Some(Active::Fixed { order, left: steps });
                    events.push(CombatEvent::RiteStarted {
                        actor: key,
                        target,
                        lands_on,
                    });
                }
                Order::Ward | Order::CallName { .. } | Order::Dismount => {
                    let steps = order.fixed_steps(false).expect("fixed length");
                    if n + steps - 1 > SUB_STEPS {
                        runner.queue.clear();
                        return;
                    }
                    runner.active = Some(Active::Fixed { order, left: steps });
                }
                Order::Defend | Order::Hold => {
                    runner.active = Some(Active::Fixed { order, left: 1 });
                }
                Order::Yield => {
                    runner.active = Some(Active::Fixed { order, left: 1 });
                    runner.yielding = true;
                }
            }
        }
    }

    /// The cells a mover enters this sub-step, from where everyone stood at
    /// the end of the last one.
    fn trace(
        &self,
        key: ActorKey,
        runner: &mut Runner,
        prev: &BTreeMap<ActorKey, Combatant>,
    ) -> Vec<Cell> {
        let Some(me) = prev.get(&key).filter(|f| f.is_up()) else {
            return Vec::new();
        };
        let mut here = me.cell;
        let mut entered = Vec::new();
        match &mut runner.active {
            Some(Active::Route { route, flee }) => {
                runner.credit += runner.speed * STEP_COST;
                while let Some(&next) = route.front() {
                    let cost = step_cost(here, next);
                    if runner.credit < cost {
                        break;
                    }
                    runner.credit -= cost;
                    route.pop_front();
                    entered.push(next);
                    here = next;
                }
                if *flee && route.is_empty() {
                    runner.arrived_at_exit = true;
                }
            }
            Some(Active::Follow { target, band }) => {
                runner.credit += runner.speed * STEP_COST;
                // Aim at where the target stood at the end of the last
                // sub-step: a follower reacts one sub-step late.
                let aim = prev.get(target).map(|t| t.cell);
                while let Some(aim) = aim {
                    if band.reaches(here, aim) {
                        break;
                    }
                    let Some(&next) = self.grid.path(here, aim).as_ref().and_then(|p| p.first())
                    else {
                        break;
                    };
                    let cost = step_cost(here, next);
                    if runner.credit < cost {
                        break;
                    }
                    runner.credit -= cost;
                    entered.push(next);
                    here = next;
                }
            }
            _ => {}
        }
        entered
    }

    /// Settles where everyone ends the round (combat spec 4.7). Fighters
    /// may pass through each other mid-move, but no two end on one cell.
    ///
    /// Each fighter's candidate starts as the last cell of its path. While
    /// any cell has more than one candidate, the contenders for it are
    /// ranked and every loser walks back one cell along its own path:
    ///
    /// 1. a fighter on its own start cell always keeps it (this is how a
    ///    mover's reserved start is honoured, and why a fighter that did not
    ///    move never loses);
    /// 2. then momentum: moving in the last sub-step;
    /// 3. then the larger size class;
    /// 4. then the higher keyed draw ([`Purpose::TieBreak`], keyed by the
    ///    cell), and on equal draws the lower [`ActorKey`].
    ///
    /// Every pass moves at least one loser back and nobody moves forward,
    /// so it ends. A fighter pushed all the way back stands on its own
    /// start, which no one else can win from it. Swaps and rotations need no
    /// rule of their own, because only end cells are compared.
    fn settle_end_cells(
        &mut self,
        runners: &BTreeMap<ActorKey, Runner>,
        events: &mut Vec<CombatEvent>,
    ) {
        // Fighters who were down from the start have no runner and keep
        // their cell. Those who fled hold no cell.
        let mut paths: BTreeMap<ActorKey, (&[Cell], bool)> = BTreeMap::new();
        let still: Vec<(ActorKey, Cell)> = self
            .fighters
            .values()
            .filter(|f| f.standing != Standing::Fled && !runners.contains_key(&f.key))
            .map(|f| (f.key, f.cell))
            .collect();
        let still_paths: Vec<[Cell; 1]> = still.iter().map(|(_, c)| [*c]).collect();
        for ((key, _), path) in still.iter().zip(still_paths.iter()) {
            paths.insert(*key, (path.as_slice(), false));
        }
        for (&key, runner) in runners {
            if self.fighters[&key].standing == Standing::Fled {
                continue;
            }
            paths.insert(key, (runner.path.as_slice(), runner.moved_last));
        }
        let mut at: BTreeMap<ActorKey, usize> =
            paths.iter().map(|(&k, (p, _))| (k, p.len() - 1)).collect();

        loop {
            let mut by_cell: BTreeMap<Cell, Vec<ActorKey>> = BTreeMap::new();
            for (&key, &i) in &at {
                by_cell.entry(paths[&key].0[i]).or_default().push(key);
            }
            let mut losers = Vec::new();
            for (cell, contenders) in by_cell {
                if contenders.len() < 2 {
                    continue;
                }
                let winner = *contenders
                    .iter()
                    .max_by_key(|&&key| {
                        let (path, momentum) = paths[&key];
                        let owner = path[0] == cell;
                        let size = self.fighters[&key].bulk();
                        let draw = self.draw(OUTSIDE_SUB_STEPS, key, Purpose::TieBreak, cell.key());
                        (owner, momentum, size, draw, std::cmp::Reverse(key))
                    })
                    .expect("contested cell has contenders");
                losers.extend(contenders.into_iter().filter(|&k| k != winner));
            }
            // A loser steps back one cell along its path. One already on its
            // own start cannot: that only happens when two fighters began
            // the round on one cell, which a sound fight never does, and
            // they are left sharing it rather than looping for ever.
            let mut stepped_back = false;
            for key in losers {
                let i = at.get_mut(&key).expect("loser");
                if *i > 0 {
                    *i -= 1;
                    stepped_back = true;
                }
            }
            if !stepped_back {
                break;
            }
        }

        for (&key, &i) in &at {
            let (path, _) = paths[&key];
            let end = path[i];
            if i + 1 < path.len() {
                events.push(CombatEvent::MoveBlocked {
                    actor: key,
                    cell: end,
                });
            }
            if let Some(fighter) = self.fighters.get_mut(&key) {
                fighter.cell = end;
            }
        }
    }
}
