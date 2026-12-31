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
        let mut blows = Blows::default();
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
                    blows.attacked.insert(target);
                    events.push(CombatEvent::RiteResolved {
                        actor: attacker,
                        target,
                        half,
                        correct,
                    });
                    if correct && t.spirit.is_some() {
                        // Two speakers may finish a naming together: the
                        // first of them holds the spirit.
                        let taken = blows.named.contains_key(&target);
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
                                blows.named.insert(target, attacker);
                            }
                            (None, RiteHalf::Reversal) => {
                                blows.sent_back.insert(target);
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
                    let contact = hit.then_some(Contact::Clean);
                    self.deal((n, 0), attacker, target, contact, &mut blows, events);
                }
            }
            if matches!(order, Order::Attack { heavy: true, .. }) {
                let a = self.fighters.get_mut(&attacker).expect("attacker");
                a.fatigue = a.fatigue.saturating_sub(HEAVY_FATIGUE_COST);
            }
        }
        blows
    }

    /// One blow of `attacker` at `target` that found them as `contact` says,
    /// `None` for a miss: what it does is added to `blows`, to be landed with
    /// the rest of the moment's. `at` is the sub-step of its draws and which
    /// blow of `attacker`'s it is in that sub-step.
    pub(in crate::combat) fn deal(
        &mut self,
        at: (u8, u64),
        attacker: ActorKey,
        target: ActorKey,
        contact: Option<Contact>,
        blows: &mut Blows,
        events: &mut Vec<CombatEvent>,
    ) {
        let (n, index) = at;
        let hit = contact.is_some();
        let a = &self.fighters[&attacker];
        let t = &self.fighters[&target];
        // A hit on a mounted unit lands on the rider or the horse (combat
        // spec 9).
        let on_mount = hit
            && t.ridden().is_some()
            && crate::rng::roll_chance(
                self.draw(n, attacker, Purpose::HitLocation, index),
                mount_hit_pct(t),
            );
        let struck = match (a.drains(), on_mount) {
            (false, false) => Struck::Health,
            (true, false) => Struck::Resilience,
            (false, true) => Struck::MountHealth,
            (true, true) => Struck::MountResilience,
        };
        let mut dealt = contact.map_or(0, |contact| {
            let raw = crate::rng::roll_range(
                self.draw(n, attacker, Purpose::Damage, index),
                a.weapon.min,
                a.weapon.max,
            );
            // A hit always deals at least 1, so no fight stalls.
            soaked(contact.share_of(raw), t, struck)
        });
        blows.attacked.insert(target);
        // What a gift spares adds up in hundredths, so that a fifth off a
        // drain of 2 is not lost to rounding.
        let mut spared = None;
        if struck == Struck::Resilience && t.drain_spared > 0 {
            let hundredths = t.spared_carry + dealt * t.drain_spared;
            dealt -= (hundredths / 100).min(dealt);
            spared = Some(hundredths % 100);
        }
        if dealt > 0 {
            let total = blows.harm.entry((target, struck)).or_insert(0);
            *total = total.saturating_add(dealt);
            if struck == Struck::Health && t.spirit.is_some() && a.spirit_bane {
                blows.spirit_blows.insert(target);
            }
        }
        events.push(CombatEvent::AttackResolved {
            attacker,
            target,
            hit,
            damage: dealt,
            struck,
            contact: contact.unwrap_or_default(),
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
                blows.wounds.push((target, severity, on_mount));
                if !on_mount {
                    events.push(CombatEvent::Wounded {
                        actor: target,
                        severity,
                    });
                }
            }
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
