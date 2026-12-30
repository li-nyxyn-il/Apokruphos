//! Strikes, blows and rites landing within a sub-step.

use super::*;

impl Fight {
    /// Stage 6: strikes and rites that land this sub-step, against the
    /// positions after its moves. Damage is collected, not yet applied.
    pub(super) fn strike(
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
                    if hit && !a.drains() {
                        let a = self.fighters.get_mut(&attacker).expect("attacker");
                        if a.wear_weapon() {
                            events.push(CombatEvent::WeaponWornOut { actor: attacker });
                        }
                    }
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
    pub(super) fn land_blows(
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
    pub(super) fn land_rites(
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
}
