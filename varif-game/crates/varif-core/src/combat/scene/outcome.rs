//! Playing a round and settling a fight: fates, horses and the end of a fight.

use super::*;

impl World {
    /// Plays a round: the party's `plans`, with `party_planned` when the
    /// planner made them, and every other side planned by [`plan_side`]
    /// from the fight as it stands, before the party's plans are looked at.
    pub(super) fn play_round(
        &mut self,
        plans: BTreeMap<ActorKey, Plan>,
        party_planned: SidePlans,
    ) -> Result<Vec<Event>, CommandError> {
        let daylight = self.is_daylight();
        let active = self.fight.as_mut().ok_or(CommandError::NoFight)?;
        active.fight.ai.daylight = daylight;
        let active = &*active;
        let sides: BTreeSet<Side> = active
            .fight
            .fighters
            .values()
            .filter(|f| f.is_up() && f.side != Side::PARTY)
            .map(|f| f.side)
            .collect();
        let mut planned: Vec<SidePlans> = sides
            .into_iter()
            .map(|side| plan_side(&active.fight, side))
            .collect();
        planned.push(party_planned);
        let mut all = BTreeMap::new();
        let mut reasons = BTreeMap::new();
        for side in &planned {
            all.extend(side.orders());
            reasons.extend(side.reasons());
        }
        all.extend(plans);

        let mut active = self.fight.take().expect("checked");
        let before = active.fight.clone();
        let combat = match active.fight.resolve_round(&all) {
            Ok(combat) => combat,
            Err(error) => {
                self.fight = Some(active);
                return Err(CommandError::BadPlan(error));
            }
        };
        for side in &planned {
            active.fight.ai.apply(side);
        }
        let mut ai = std::mem::take(&mut active.fight.ai);
        ai.observe(&before, &active.fight, &combat);
        active.fight.ai = ai;
        let round = active.fight.round - 1;
        active.seconds += ROUND_SECONDS;
        self.fight = Some(active);
        Ok(self.write_blows(round, combat, reasons))
    }

    /// What `combat` means for the world once the fight has played it, by
    /// rounds or in real time: worn weapons, crimes, haunts, the minutes that
    /// passed, and the end of the fight.
    pub(super) fn write_blows(
        &mut self,
        round: u32,
        combat: Vec<CombatEvent>,
        reasons: BTreeMap<ActorKey, ReasonTag>,
    ) -> Vec<Event> {
        let Some(mut active) = self.fight.take() else {
            return Vec::new();
        };
        self.wear_weapons(&active);
        let mut events = Vec::new();
        let mut crimes = Vec::new();
        for event in &combat {
            if let CombatEvent::AttackResolved {
                attacker, target, ..
            } = event
            {
                let side = |key: ActorKey| active.fight.fighter(key).map(|f| f.side);
                // In real time an arrow can find a friend. That is no crime.
                let astray = active.live.is_some() && side(*attacker) == side(*target);
                if astray || !active.reported.insert((*attacker, *target)) {
                    continue;
                }
                let (Some(by), Some(victim)) =
                    (active.person_of(*attacker), active.person_of(*target))
                else {
                    continue;
                };
                crimes.push((by, victim, active.fight.fighter(*attacker).map(|f| f.side)));
            }
        }
        let rites: Vec<CombatEvent> = combat
            .iter()
            .filter(|e| matches!(e, CombatEvent::RiteResolved { .. }))
            .cloned()
            .collect();
        if !combat.is_empty() {
            events.push(Event::FightRound {
                round,
                events: combat,
                reasons,
            });
        }
        let opened_by = active.cause.opened_by();
        let outcome = active.fight.outcome;
        let minutes = active.seconds / 60;
        active.seconds %= 60;
        self.fight = Some(active);

        events.extend(self.haunts_from_wrong_rites(&rites));
        events.extend(self.rites_in_earnest(&rites));
        for (by, victim, side) in crimes {
            events.push(Event::Attacked {
                person: victim,
                by: Some(by),
            });
            if self.justified(victim, side, opened_by) {
                continue;
            }
            events.extend(self.combat_crime("assault", victim, Some(by)));
        }
        if minutes > 0 {
            events.extend(self.advance(minutes, AdvanceKind::Spend).events);
        }
        if let Some(outcome) = outcome {
            events.extend(self.settle(outcome));
        }
        events
    }

    /// The fight is decided: the winner deals with the fallen (combat spec
    /// 7). When the party has won, the fight waits for the player to choose
    /// each fallen foe's fate; when another side has, it draws them from its
    /// defeat table at once. With nobody left standing, nobody chooses.
    pub(super) fn settle(&mut self, outcome: Outcome) -> Vec<Event> {
        let player = self.player_id();
        let Some(active) = self.fight.as_mut() else {
            return Vec::new();
        };
        let Outcome::Won(winner) = outcome else {
            return self.end_fight(outcome);
        };
        let fallen: Vec<ActorKey> = active
            .fight
            .fighters
            .values()
            .filter(|f| f.side != winner)
            .filter(|f| matches!(f.standing, Standing::Downed | Standing::Yielded))
            .filter(|f| active.people.contains_key(&f.key) || active.mobs.contains_key(&f.key))
            // A spirit that haunts the player is not dealt with by a fate:
            // its haunt is settled when the fight ends (C8).
            .filter(|f| !active.haunters.contains_key(&f.key))
            .map(|f| f.key)
            .collect();
        if winner == Side::PARTY {
            // A banished spirit is ended: no fate is chosen for it (C7).
            let mut events = Vec::new();
            let by = player;
            let fallen: Vec<ActorKey> = fallen
                .into_iter()
                .filter(|key| {
                    let banished = active.fight.fighter(*key).is_some_and(|f| f.banished);
                    if banished {
                        if let Some(mob) = active.mob_of(*key) {
                            events.push(Event::SpiritBanished {
                                mob: mob.clone(),
                                fighter: *key,
                                by,
                            });
                        }
                    }
                    !banished
                })
                .collect();
            if fallen.is_empty() {
                events.extend(self.end_fight(outcome));
                return events;
            }
            active.fates_due = fallen.iter().copied().collect();
            events.push(Event::FatesDue { fighters: fallen });
            return events;
        }
        let active = self.fight.as_ref().expect("checked");
        let table = active.fight.ai.defeat_table(winner);
        let by = winner_person(active, winner);
        // The law takes whoever it wants, and only them.
        let captor = self.captor_kind(by);
        let sentence = self
            .sentence_at(self.party_at)
            .filter(|_| captor == CaptorKind::Law);
        let draw = |key: ActorKey, person: PersonId, taken: Option<bool>| {
            let mut rule = table.rule(Some(person) == player).clone();
            // Guards who want nobody kill nobody.
            if self.perilous_roads && (captor != CaptorKind::Law || sentence.is_some()) {
                rule = rule.on_perilous_roads(captor);
            }
            // Yielding to a family saves whoever does it ([`crate::vengeance`]).
            let yielded = active.fight.fighter(key).map(|f| f.standing) == Some(Standing::Yielded);
            if self.is_essential(person) || (yielded && captor == CaptorKind::Family) {
                rule = rule.without(Fate::Kill);
            }
            match taken {
                Some(true) => return Fate::Capture,
                Some(false) => rule = rule.without(Fate::Capture),
                None if captor != CaptorKind::Law => {}
                None if sentence.is_some() => {
                    rule.default = Fate::Capture;
                    return match pick_fate(&active.fight, key, &rule) {
                        Fate::Kill if self.perilous_roads => Fate::Kill,
                        _ => Fate::Capture,
                    };
                }
                None => rule = rule.without(Fate::Capture),
            }
            pick_fate(&active.fight, key, &rule)
        };
        let people: Vec<(ActorKey, PersonId)> = fallen
            .iter()
            .map(|key| (*key, active.person_of(*key).expect("fallen are people")))
            .collect();
        // The player's fate is drawn first. Whoever takes the player takes
        // every fallen companion, and nobody takes a companion alone.
        let players = people
            .iter()
            .find(|(_, person)| Some(*person) == player)
            .map(|(key, person)| draw(*key, *person, None));
        let taken = players == Some(Fate::Capture);
        let picks: Vec<(PersonId, Fate)> = people
            .iter()
            .map(|(key, person)| {
                let in_party = active
                    .fight
                    .fighter(*key)
                    .is_some_and(|f| f.side == Side::PARTY);
                let fate = match players {
                    Some(fate) if Some(*person) == player => fate,
                    _ => draw(*key, *person, in_party.then_some(taken)),
                };
                (*person, fate)
            })
            .collect();
        let with: Vec<PersonId> = picks
            .iter()
            .filter(|(person, fate)| *fate == Fate::Capture && Some(*person) != player)
            .map(|(person, _)| *person)
            .filter(|person| self.person(*person).is_some_and(|p| p.in_party))
            .collect();
        let mut events = Vec::new();
        for (person, fate) in picks {
            events.extend(self.apply_fate(person, fate, by, winner));
        }
        events.extend(self.end_fight(outcome));
        if taken {
            events.extend(self.hold(captor, by, with, sentence));
        }
        events
    }

    /// See [`crate::Command::ChooseFate`].
    pub(crate) fn choose_fate(
        &mut self,
        fighter: ActorKey,
        fate: Fate,
    ) -> Result<Vec<Event>, CommandError> {
        let by = self.player_id();
        let active = self.fight.as_ref().ok_or(CommandError::NoFight)?;
        if !active.fates_due.contains(&fighter) {
            return Err(CommandError::NoFateDue(fighter));
        }
        if fate == Fate::Haunt {
            return Err(CommandError::HauntIsNotAChoice);
        }
        let mob = active.mob_of(fighter).cloned();
        let person = active.person_of(fighter);
        // Killing someone who yielded is a grave act: the first time it is
        // chosen only warns, and the second does it.
        let yielded = active.fight.fighter(fighter).map(|f| f.standing) == Some(Standing::Yielded);
        let grave = fate == Fate::Kill && yielded && mob.is_none();
        if grave && active.warned != Some(fighter) {
            if let Some(active) = self.fight.as_mut() {
                active.warned = Some(fighter);
            }
            return Ok(vec![Event::GraveActWarned {
                act: KILL_THE_YIELDED.to_string(),
            }]);
        }
        let mut events = match mob {
            Some(mob) => {
                if !matches!(fate, Fate::Kill | Fate::Leave) {
                    return Err(CommandError::FateNotForAnimals(fate));
                }
                self.apply_mob_fate(fighter, &mob, fate, by)
            }
            None => {
                let person = person.expect("fates are due for people");
                if fate == Fate::Kill && self.is_essential(person) {
                    return Err(CommandError::Essential(person));
                }
                let guard = match fate {
                    Fate::Capture => Some(self.can_take_captive(person)?),
                    _ => None,
                };
                let began_it = active.cause.opened_by() != Side::PARTY;
                let events = self.apply_fate(person, fate, by, Side::PARTY);
                if let Some(guard) = guard {
                    self.bind(person, guard, began_it);
                }
                events
            }
        };
        if grave {
            events.extend(self.offend(KILL_THE_YIELDED)?);
        }
        if let Some(active) = self.fight.as_mut() {
            active.fates_due.remove(&fighter);
            active.warned = None;
        }
        let active = self.fight.as_ref().expect("checked");
        if active.fates_due.is_empty() {
            let outcome = active.fight.outcome.expect("fates come after the end");
            events.extend(self.end_fight(outcome));
        }
        Ok(events)
    }

    /// Does `fate` to `person`, at the hands of `by` on the winning side
    /// `winner`, and records any crime: killing is murder and robbing is
    /// theft when the player does it, except that killing someone whose side
    /// opened the fight is self-defence, and harming a bandit is no crime
    /// (Decided, 8 Dec 2026).
    pub(crate) fn apply_fate(
        &mut self,
        person: PersonId,
        fate: Fate,
        by: Option<PersonId>,
        winner: Side,
    ) -> Vec<Event> {
        let opened_by = self
            .fight
            .as_ref()
            .map(|a| a.cause.opened_by())
            .unwrap_or(winner);
        let mut events = Vec::new();
        match fate {
            Fate::Kill => {
                let is_player = Some(person) == self.player_id();
                if is_player {
                    self.fallen = Some(self.how_the_pylgrym_fell(by, winner));
                }
                if is_player {
                    // They stay the party's: their death ends the telling
                    // ([`crate::ending`]).
                    self.people[person.index()].dead = true;
                    self.people[person.index()].died_on = Some(self.date);
                    events.push(Event::Killed { person, by });
                } else {
                    let a_crime = !self.justified(person, Some(winner), opened_by);
                    events.extend(self.die(person, by, a_crime));
                }
            }
            Fate::Rob => {
                let mut copper = 0;
                let mut loot = Vec::new();
                if let Some(sheet) = self.people[person.index()].sheet.as_mut() {
                    copper = sheet.purse();
                    loot.extend(
                        ItemType::COINS.map(|coin| Item::supply(coin, sheet.take(coin, u32::MAX))),
                    );
                    // Worn gear is not in the pack, and food and water are
                    // left, so nobody is robbed to death.
                    let (goods, kept) = std::mem::take(&mut sheet.inventory)
                        .into_iter()
                        .partition(|item| item.item_type == ItemType::Goods && !item.story);
                    sheet.inventory = kept;
                    loot.extend::<Vec<Item>>(goods);
                }
                let goods = loot
                    .iter()
                    .filter(|item| item.item_type == ItemType::Goods)
                    .map(|item| (item.name.clone(), item.count))
                    .collect();
                let horses = self.lead_off_horses(person, by);
                if let Some(sheet) = by
                    .and_then(|by| self.people.get_mut(by.index()))
                    .and_then(|p| p.sheet.as_mut())
                {
                    for item in loot {
                        sheet.carry(item);
                    }
                }
                events.push(Event::Robbed {
                    person,
                    by,
                    copper,
                    goods,
                    horses,
                });
                if !self.justified(person, None, opened_by) {
                    events.extend(self.combat_crime("theft", person, by));
                }
            }
            Fate::Capture => events.push(Event::Captured { person, by }),
            Fate::Leave => events.push(Event::Spared { person, by }),
            // A spirit won: the player is left alive, and the spirit
            // follows (combat spec 9.1). Anyone else is only left.
            Fate::Haunt => {
                events.push(Event::Spared { person, by });
                if Some(person) == self.player_id() {
                    if let Some((key, mob)) = self.haunting_winner(winner) {
                        events.extend(self.start_haunt(
                            mob,
                            super::super::HauntSource::WraithDefeat,
                            Some(key),
                        ));
                    }
                }
            }
        }
        events
    }

    /// A robber leads off the living horses `person` owns, all but the one
    /// they ride. Returns their names.
    pub(super) fn lead_off_horses(
        &mut self,
        person: PersonId,
        by: Option<PersonId>,
    ) -> Vec<String> {
        let ridden = self.horse_of(person).map(|i| self.animals[i].name.clone());
        let taken: Vec<String> = self
            .animals
            .iter()
            .filter(|a| a.owner == person && a.mob.as_str() == HORSE && !a.condition.dead)
            .filter(|a| Some(&a.name) != ridden.as_ref())
            .map(|a| a.name.clone())
            .collect();
        match by {
            Some(by) => {
                for animal in &mut self.animals {
                    if taken.contains(&animal.name) {
                        animal.owner = by;
                    }
                }
            }
            None => self.animals.retain(|a| !taken.contains(&a.name)),
        }
        taken
    }

    /// See [`crate::Command::AutoResolve`]. The planner plays the party
    /// too, the same as any other side (AI design 8.6).
    pub(crate) fn auto_resolve(&mut self) -> Result<Vec<Event>, CommandError> {
        if self.fight.is_none() {
            return Err(CommandError::NoFight);
        }
        let mut events = Vec::new();
        for _ in 0..MAX_AUTO_ROUNDS {
            let daylight = self.is_daylight();
            let Some(active) = self.fight.as_mut().filter(|a| a.fight.outcome.is_none()) else {
                break;
            };
            active.fight.ai.daylight = daylight;
            let planned = plan_side(&active.fight, Side::PARTY);
            events.extend(self.play_round(planned.orders(), planned)?);
        }
        Ok(events)
    }

    /// True when harming `victim` is no crime (Decided, 8 Dec 2026):
    /// fighting back against the side that opened the fight, or harming a
    /// bandit.
    pub(super) fn justified(
        &self,
        victim: PersonId,
        attacker_side: Option<Side>,
        opened_by: Side,
    ) -> bool {
        if attacker_side.is_some_and(|side| side != opened_by) {
            return true;
        }
        self.person(victim)
            .and_then(|p| p.sheet.as_ref())
            .is_some_and(|sheet| sheet.primary == FactionId::BANDIT)
    }

    /// Writes the fight back to the sheets and goes back to the earlier
    /// time mode. Everyone still living keeps the wounds the fight gave
    /// them, and a Downed fighter gets up at 1 health, whichever side won
    /// (combat spec 7).
    pub(super) fn end_fight(&mut self, outcome: Outcome) -> Vec<Event> {
        let Some(active) = self.fight.take() else {
            return Vec::new();
        };
        for (key, id) in &active.people {
            let Some(fighter) = active.fight.fighter(*key) else {
                continue;
            };
            let Some(sheet) = self
                .people
                .get_mut(id.index())
                .filter(|p| !p.dead)
                .and_then(|p| p.sheet.as_mut())
            else {
                continue;
            };
            for severity in &fighter.wounds {
                let wound = Wound::new(*severity, sheet.resilience);
                sheet.wounds.push(wound);
            }
            // Equipment health is counted in the fight's health but is not
            // stored on the sheet, so only what was lost below it comes off.
            let bonus = sheet.effective_health() - sheet.health;
            let after = fighter.health.saturating_sub(bonus);
            let after = after.min(sheet.max_health());
            sheet.health = if fighter.standing == Standing::Downed {
                after.max(1)
            } else {
                after
            };
            sheet.fatigue = fighter.fatigue;
            // Resilience a spirit drained stays drained (combat spec 9:
            // lost resilience is saved state). One drained to nothing gets
            // up with 1, as a Downed fighter does with health. A night's rest
            // restores it.
            sheet.resilience = fighter.resilience.max(1).min(sheet.resilience);
        }
        self.gate_fight_over(&outcome);
        self.robbers_fight_over(&outcome);
        let mut events = Vec::new();
        events.extend(self.write_back_horses(&active));
        events.extend(self.settle_haunters(&active));
        self.time_mode = active.resume_mode;
        if let (Outcome::Won(Side::PARTY), Some(chunk)) = (&outcome, active.roamed_from) {
            self.cleared
                .insert(chunk, crate::roam::day_number(self.date));
        }
        let won = outcome == Outcome::Won(Side::PARTY);
        self.feel_fight(won);
        if !won {
            self.lose_captives(&mut events);
        }
        events.push(Event::FightEnded {
            fight: active.fight.id,
            outcome,
        });
        events.extend(self.foes_faced(&active, won));
        if won {
            let foes: Vec<(PersonId, Archetype)> = active
                .people
                .iter()
                .filter(|(key, _)| {
                    let side = active.fight.fighter(**key).map(|f| f.side);
                    side.is_some_and(|side| side != Side::PARTY)
                })
                .filter_map(|(key, id)| Some((*id, active.fight.ai.profiles.get(key)?.archetype)))
                .collect();
            events.extend(self.tales_of_fight(&foes));
            if crate::cares::took_courage(&active.fight) {
                events.push(Event::ActShown {
                    done: crate::cares::Act::Courage.into(),
                });
            }
        }
        events
    }

    /// The kinds of foe the party came through a fight with, each a deed the
    /// first time ([`crate::deeds`]): for everyone in it when the party won,
    /// and otherwise for those who got away.
    pub(super) fn foes_faced(&mut self, active: &ActiveFight, won: bool) -> Vec<Event> {
        let mut through = Vec::new();
        let mut kinds = BTreeSet::new();
        for (key, fighter) in &active.fight.fighters {
            if fighter.side == Side::PARTY {
                if won || fighter.standing == Standing::Fled {
                    through.extend(active.person_of(*key));
                }
            } else if let Some(mob) = active.mob_of(*key) {
                kinds.insert(FoeKind::Mob(mob.clone()));
            } else if let Some(profile) = active.fight.ai.profiles.get(key) {
                kinds.insert(FoeKind::Person(profile.archetype));
            }
        }
        // Those who hung back came through it too.
        if won {
            let hung_back = self.going();
            through.extend(hung_back.iter().filter(|id| {
                self.people[id.index()].noncombatant && !active.people.values().any(|p| p == *id)
            }));
        }
        kinds
            .into_iter()
            .filter_map(|kind| self.do_deed(&through, Deed::Foe(kind), 1))
            .collect()
    }

    /// Writes each party horse back from the fight (C7): its health,
    /// fatigue, resilience and new wounds. A horse that bolted or was led
    /// off comes back after. A killed one is dead, and a party that was
    /// riding goes on foot (combat spec 9), unless it has a horse to spare.
    pub(super) fn write_back_horses(&mut self, active: &ActiveFight) -> Vec<Event> {
        let mut events = Vec::new();
        for (key, id) in &active.people {
            let Some(mount) = active.fight.fighter(*key).and_then(|f| f.mount.as_ref()) else {
                continue;
            };
            let Some(horse) = self.horse_of(*id) else {
                continue;
            };
            let animal = &mut self.animals[horse];
            let horse = &mut animal.condition;
            let resilience = horse.resilience;
            for severity in &mount.wounds {
                horse.wounds.push(Wound::new(*severity, resilience));
            }
            horse.fatigue = mount.fatigue;
            horse.resilience = mount.resilience.max(1).min(resilience);
            if mount.state == MountState::Killed {
                horse.dead = true;
                horse.health = 0;
                events.push(Event::HorseKilled {
                    rider: *id,
                    name: animal.name.clone(),
                });
            } else {
                horse.health = mount.health.max(1).min(mount.max_health);
            }
        }
        for (key, id) in &active.people {
            let ours = active.fight.fighter(*key).map(|f| f.side) == Some(Side::PARTY);
            if ours && self.people.get(id.index()).is_some_and(|p| p.dead) {
                self.keep_animals_of(*id, false);
            }
        }
        events.extend(self.settle_animals());
        events
    }
}
