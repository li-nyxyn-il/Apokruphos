//! The quest check: running each quest's triggers against what just happened.

use super::*;

impl World {
    /// Starts AtStart quests. Called once, when quests are loaded.
    pub(crate) fn start_quests_at_start(&mut self) -> Vec<Event> {
        let keys: Vec<String> = self
            .quests
            .iter()
            .filter(|q| q.start == Start::AtStart && !self.quest_states.contains_key(&q.key))
            .map(|q| q.key.clone())
            .collect();
        let mut events = Vec::new();
        for key in keys {
            events.extend(self.start_quest(&key).unwrap_or_default());
        }
        events
    }

    /// Moves every quest on as far as `events` and the world allow. Returns
    /// the events this raised. See the module notes.
    ///
    /// [`World::apply`] and [`World::advance`] call this themselves. A tool
    /// may call it with events of its own making, as the editor's test bench
    /// does to pretend something happened.
    pub fn run_quests(&mut self, events: &[Event]) -> Vec<Event> {
        if self.quests.is_empty() {
            return Vec::new();
        }
        self.tick_quest_clocks();
        let mut out = Vec::new();
        let mut fresh: Vec<Event> = events.to_vec();
        for _ in 0..MAX_QUEST_ROUNDS {
            let produced = self.quest_round(&fresh);
            if produced.is_empty() {
                return out;
            }
            out.extend(produced.iter().cloned());
            fresh = produced;
        }
        out.push(Event::QuestLoopStopped);
        out
    }

    /// Brings each running quest's clocks up to now. Paused time does not
    /// count.
    pub(super) fn tick_quest_clocks(&mut self) {
        let now = self.absolute_minute();
        let keys: Vec<String> = self.quest_states.keys().cloned().collect();
        for key in keys {
            let hold = self.hold_of(&key);
            let state = self.quest_states.get_mut(&key).expect("listed");
            let passed = now.saturating_sub(state.last_tick);
            state.last_tick = now;
            if state.is_over() || hold == Hold::Paused {
                continue;
            }
            state.stage_minutes += passed;
            state.quest_minutes += passed;
        }
    }

    /// Whether the quest is under way and nothing holds it.
    pub(crate) fn quest_goes_on(&self, key: &str) -> bool {
        self.quest_running(key) && self.hold_of(key) == Hold::Running
    }

    /// Whether the quest's kind holds it now.
    pub(super) fn hold_of(&self, key: &str) -> Hold {
        let Some(def) = self.quest(key) else {
            return Hold::Running;
        };
        let rules = &def.rules;
        let player = self.player_id();
        match &def.kind {
            QuestKind::Follower(person) => {
                let found = self.person_by_key(person).and_then(|id| self.person(id));
                if rules.fail && found.is_some_and(|p| p.dead) {
                    return Hold::Fail("follower died");
                }
                if rules.pause && !found.is_some_and(|p| p.in_party) {
                    return Hold::Paused;
                }
            }
            QuestKind::Between(one, other) => {
                let pair = [one, other].map(|key| {
                    let id = self.person_by_key(key);
                    id.and_then(|id| self.person(id))
                });
                if rules.fail && pair.iter().flatten().any(|p| p.dead) {
                    return Hold::Fail("follower died");
                }
                if rules.pause && !pair.iter().all(|p| p.is_some_and(|p| p.in_party)) {
                    return Hold::Paused;
                }
            }
            QuestKind::Faction(faction) => {
                if rules.fail
                    && rules.members_only
                    && !player.is_some_and(|p| self.is_within(p, faction))
                {
                    return Hold::Fail("not a member of the faction");
                }
                if rules.pause && !self.is_active(faction) {
                    return Hold::Paused;
                }
            }
            QuestKind::Region(region) => {
                let here = self.place(self.party_at).and_then(|p| p.region.as_ref());
                if rules.pause && rules.only_in_region && here != Some(region) {
                    return Hold::Paused;
                }
            }
            QuestKind::Main | QuestKind::Side => {}
        }
        Hold::Running
    }

    /// One pass over every quest, in file order. Returns what it raised.
    pub(super) fn quest_round(&mut self, events: &[Event]) -> Vec<Event> {
        let mut out = Vec::new();
        let keys: Vec<String> = self.quests.iter().map(|q| q.key.clone()).collect();
        for key in keys {
            if !self.quest_states.contains_key(&key) {
                let start = self.quest(&key).map(|q| q.start.clone());
                if let Some(Start::On(trigger)) = start {
                    if self.first_stage_is_lost(&key) {
                        continue;
                    }
                    if self.event_matches(&key, &trigger, events) > 0
                        || self.state_holds(&key, &trigger)
                    {
                        out.extend(self.start_quest(&key).unwrap_or_default());
                    }
                }
                continue;
            }
            if self.quest_states[&key].is_over() {
                continue;
            }
            // A death does not wait for a paused quest.
            let lost = self.lost_to(&key);
            match self.hold_of(&key) {
                Hold::Paused if lost.is_none() && !self.parts_a_pair(&key, events) => continue,
                Hold::Fail(reason) => {
                    out.extend(self.end_quest(&key, Outcome::Failed, Some(reason)));
                    continue;
                }
                Hold::Paused | Hold::Running => {}
            }
            // The quest's own way on from a death comes first.
            out.extend(self.step_quest(&key, events));
            if let Some(person) = self.lost_to(&key) {
                out.extend(self.close_for_the_dead(&key, person));
            }
        }
        out
    }

    /// Whether somebody the quest's first stage needs is dead, so that it
    /// never starts by itself.
    fn first_stage_is_lost(&self, key: &str) -> bool {
        self.quest(key)
            .and_then(|quest| quest.stage(&quest.first))
            .is_some_and(|stage| {
                stage.needed().into_iter().any(|person| {
                    self.person_by_key(person)
                        .is_some_and(|id| self.is_lost(id))
                })
            })
    }

    /// The dead or sold person a running quest's stage cannot go on without.
    pub fn lost_to(&self, key: &str) -> Option<PersonId> {
        let state = self.quest_states.get(key).filter(|s| !s.is_over())?;
        let stage = self.quest(key)?.stage(&state.stage)?;
        stage
            .needed()
            .into_iter()
            .filter_map(|person| self.person_by_key(person))
            .find(|id| self.is_lost(*id))
    }

    /// Whether one of the two a [`QuestKind::Between`] is about has just left
    /// the party, which pauses the quest and is also something it answers.
    fn parts_a_pair(&self, key: &str, events: &[Event]) -> bool {
        let Some(QuestKind::Between(one, other)) = self.quest(key).map(|quest| &quest.kind) else {
            return false;
        };
        let left = |who: &String| Trigger::Dismissed(who.clone());
        [one, other]
            .iter()
            .any(|who| self.event_matches(key, &left(who), events) > 0)
    }

    /// Ends a quest that somebody's death, or sale, leaves nothing more to do in, and
    /// says why in the journal when the player knew of it.
    fn close_for_the_dead(&mut self, key: &str, person: PersonId) -> Vec<Event> {
        let name = self.people[person.index()].name.clone();
        // Someone sold can still be bought back, and the quest with them.
        let state = self.quest_states.get(key).cloned();
        let sold = self.people[person.index()].sold.as_mut();
        let gone = match (sold, state) {
            (Some(sold), Some(state)) => {
                sold.quests.insert(key.to_string(), state);
                format!("{name} was sold")
            }
            _ => format!("{name} is dead"),
        };
        let mut events = self.end_quest(key, Outcome::Failed, Some(&gone));
        let known = self.quest_states.get(key).is_some_and(|s| s.known);
        if let Some(quest) = self.quest(key).filter(|_| known) {
            // PLACEHOLDER words.
            let line = format!("{gone}, and {} ends there.", quest.name);
            events.extend(self.journal_line(line));
        }
        events
    }

    /// Ticks off objectives, then takes the first exit that fires.
    pub(super) fn step_quest(&mut self, key: &str, events: &[Event]) -> Vec<Event> {
        let Some(stage) = self
            .quest(key)
            .and_then(|q| q.stage(&self.quest_states[key].stage))
            .cloned()
        else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (index, objective) in stage.objectives.iter().enumerate() {
            if self.quest_states[key].objectives.contains(&objective.key) {
                continue;
            }
            let slot = format!("objective-{index}");
            if !self.fires(key, &slot, &objective.trigger, events) {
                continue;
            }
            if !objective.when.holds_for(self, None) {
                continue;
            }
            let Ok(more) = self.apply_actions(None, &objective.actions) else {
                continue;
            };
            let state = self.quest_states.get_mut(key).expect("started");
            state.objectives.insert(objective.key.clone());
            out.push(Event::ObjectiveDone {
                quest: key.to_string(),
                objective: objective.key.clone(),
                known: state.known,
            });
            out.extend(more);
        }
        for (index, exit) in stage.exits.iter().enumerate() {
            let slot = format!("exit-{index}");
            if !self.fires(key, &slot, &exit.trigger, events) {
                continue;
            }
            if !exit.when.holds_for(self, None) {
                continue;
            }
            let Ok(more) = self.apply_actions(None, &exit.actions) else {
                continue;
            };
            out.extend(more);
            match self.set_quest_stage(key, &exit.to) {
                Ok(more) => out.extend(more),
                Err(_) => continue,
            }
            break;
        }
        out
    }

    /// Whether the trigger in `slot` of the current stage fires, counting
    /// matching events toward its count first.
    pub(super) fn fires(
        &mut self,
        key: &str,
        slot: &str,
        trigger: &Trigger,
        events: &[Event],
    ) -> bool {
        let matched = self.event_matches(key, trigger, events);
        let needed = match trigger {
            Trigger::Killed { count, .. } | Trigger::Attacked { count, .. } => (*count).max(1),
            _ => 1,
        };
        if matched > 0 {
            let state = self.quest_states.get_mut(key).expect("started");
            let seen = state.counts.entry(slot.to_string()).or_insert(0);
            *seen = seen.saturating_add(matched);
            if *seen >= needed {
                return true;
            }
            return false;
        }
        self.state_holds(key, trigger)
    }

    /// How many of `events` an event trigger counts. 0 for a state trigger.
    pub(super) fn event_matches(&self, quest: &str, trigger: &Trigger, events: &[Event]) -> u32 {
        let player = self.player_id();
        let place_key = |id: crate::ids::PlaceId| self.place(id).map(|p| p.key.as_str());
        let person_key = |id: PersonId| self.person(id).map(|p| p.key.as_str());
        let count = |f: &dyn Fn(&Event) -> bool| events.iter().filter(|e| f(e)).count() as u32;
        match trigger {
            Trigger::Signal(name) => count(
                &|e| matches!(e, Event::QuestSignal { quest: q, name: n } if q == quest && n == name),
            ),
            Trigger::TalkedTo(who) => count(
                // Greeting someone without a shared tongue is no talk.
                &|e| {
                    matches!(e, Event::ConversationEnded { person }
                    if person_key(*person) == Some(who) && self.understanding(*person).can_talk())
                },
            ),
            Trigger::EnteredPlace(place) => count(&|e| match e {
                Event::Arrived { at, .. } | Event::EnteredBy { at, .. } => {
                    place_key(*at) == Some(place)
                }
                _ => false,
            }),
            Trigger::EnteredSite { place, site } => count(&|e| {
                let (at, to) = match e {
                    Event::Walked { at, to, .. } => (*at, *to),
                    Event::EnteredBy { at, gate, .. } => (*at, *gate),
                    _ => return false,
                };
                place_key(at) == Some(place)
                    && self
                        .place(at)
                        .and_then(|p| p.site(to))
                        .is_some_and(|s| &s.key == site)
            }),
            Trigger::EnteredRegion(region) => count(&|e| match e {
                Event::Arrived { at, .. } => self
                    .place(*at)
                    .is_some_and(|p| p.region.as_ref() == Some(region)),
                _ => false,
            }),
            Trigger::Killed { who, .. } => count(
                &|e| matches!(e, Event::Killed { person, .. } if self.who_matches(who, *person)),
            ),
            Trigger::Attacked { who, .. } => count(&|e| match e {
                Event::Attacked { person, .. } | Event::CombatStarted { person } => {
                    self.who_matches(who, *person)
                }
                _ => false,
            }),
            Trigger::Recruited(who) => count(
                &|e| matches!(e, Event::Recruited { person, .. } if person_key(*person) == Some(who)),
            ),
            Trigger::Dismissed(who) => count(&|e| {
                matches!(e, Event::Dismissed { person, .. } | Event::WentOnAlone { person }
                    if person_key(*person) == Some(who))
            }),
            Trigger::Acquired(item) => count(&|e| match e {
                Event::ItemGiven { item: i, .. } | Event::ItemGranted { item: i, .. } => i == item,
                _ => false,
            }),
            Trigger::HandedOver { item, to } => count(&|e| match e {
                Event::ItemTaken {
                    person, item: i, ..
                } => {
                    i == item
                        && to
                            .as_ref()
                            .is_none_or(|to| person_key(*person) == Some(to.as_str()))
                }
                _ => false,
            }),
            Trigger::JoinedFaction(faction) => {
                count(&|e| matches!(e, Event::JoinedFaction { faction: f, .. } if f == faction))
            }
            Trigger::LeftFaction(faction) => {
                count(&|e| matches!(e, Event::LeftFaction { faction: f } if f == faction))
            }
            Trigger::FormedFaction(kind) => count(&|e| match e {
                Event::FactionFormed { faction } => kind
                    .as_ref()
                    .is_none_or(|k| self.faction(faction).is_some_and(|f| &f.kind == k)),
                _ => false,
            }),
            Trigger::GainedRole { faction, role } => count(&|e| match e {
                Event::RoleAssigned {
                    faction: f,
                    role: r,
                    person,
                } => f == faction && r == role && Some(*person) == player,
                Event::FactionHeadChanged { faction: f, head } => {
                    f == faction
                        && *head == player
                        && head.is_some()
                        && self.faction(f).is_some_and(|d| &d.head_role() == role)
                }
                _ => false,
            }),
            Trigger::CrimeRecorded { kind, by } => count(&|e| match e {
                Event::CrimeRecorded {
                    faction,
                    offender,
                    kind: k,
                    ..
                } => {
                    Some(*offender) == player
                        && kind.as_ref().is_none_or(|kind| kind == k)
                        && by
                            .as_ref()
                            .is_none_or(|by| self.subtree_of(by).contains(faction))
                }
                _ => false,
            }),
            Trigger::Pardoned(faction) => count(&|e| match e {
                Event::CrimeResolved {
                    id,
                    status: crate::crime::CrimeStatus::Pardoned,
                } => self.crimes.iter().find(|c| c.id == *id).is_some_and(|c| {
                    Some(c.offender) == player && self.subtree_of(faction).contains(&c.faction)
                }),
                _ => false,
            }),
            Trigger::FlagSet(flag) => {
                count(&|e| matches!(e, Event::FlagSet { flag: f } if f == flag))
            }
            Trigger::FlagCleared(flag) => {
                count(&|e| matches!(e, Event::FlagCleared { flag: f } if f == flag))
            }
            Trigger::ReachedNode { .. }
            | Trigger::AtPlace(_)
            | Trigger::ReachedSpot { .. }
            | Trigger::Has { .. }
            | Trigger::Date { .. }
            | Trigger::StageAge { .. }
            | Trigger::QuestAge { .. }
            | Trigger::QuestStage { .. }
            | Trigger::QuestEnded { .. }
            | Trigger::ObjectivesDone
            | Trigger::When(_)
            | Trigger::Manual => 0,
        }
    }

    /// Whether a state trigger holds now. False for an event trigger.
    pub(super) fn state_holds(&self, quest: &str, trigger: &Trigger) -> bool {
        let state = self.quest_states.get(quest);
        match trigger {
            Trigger::ReachedNode { person, node } => {
                self.conversation
                    .and_then(|id| self.person(id))
                    .is_some_and(|p| &p.key == person)
                    && self.conversation_node.as_deref() == Some(node.as_str())
            }
            Trigger::AtPlace(place) => self.place(self.party_at).is_some_and(|p| &p.key == place),
            Trigger::ReachedSpot { at, cells } => self.near_spot(*at, *cells),
            Trigger::Has { item, count } => self.player_holds(item) >= *count,
            Trigger::Date { date, hour } => self.absolute_minute() >= minutes_at(*date, *hour),
            Trigger::StageAge { days, hours } => {
                state.is_some_and(|s| s.stage_minutes >= span_minutes(*days, *hours))
            }
            Trigger::QuestAge { days, hours } => {
                state.is_some_and(|s| s.quest_minutes >= span_minutes(*days, *hours))
            }
            Trigger::QuestStage {
                quest: other,
                stage,
            } => self
                .quest_states
                .get(other)
                .is_some_and(|s| s.visited(stage)),
            Trigger::QuestEnded {
                quest: other,
                outcome,
            } => self.quest_states.get(other).is_some_and(|s| match outcome {
                Some(outcome) => s.outcome.as_ref() == Some(outcome),
                None => s.is_over(),
            }),
            Trigger::ObjectivesDone => {
                let Some(state) = state else {
                    return false;
                };
                let Some(stage) = self.quest(quest).and_then(|q| q.stage(&state.stage)) else {
                    return false;
                };
                !stage.objectives.is_empty()
                    && stage
                        .objectives
                        .iter()
                        .filter(|o| !o.optional)
                        .all(|o| state.objectives.contains(&o.key))
            }
            Trigger::When(condition) => condition.holds_for(self, None),
            _ => false,
        }
    }

    /// Whether the person is one the people trigger counts.
    pub(super) fn who_matches(&self, who: &Who, person: PersonId) -> bool {
        match who {
            Who::Person(key) => self.person(person).is_some_and(|p| &p.key == key),
            Who::MemberOf(faction) => self.is_within(person, faction),
            Who::Role { faction, role } => self.has_role(person, faction, role),
            Who::Any => true,
        }
    }

    /// How many of the named item the player carries.
    pub fn player_holds(&self, item: &str) -> u32 {
        self.player()
            .and_then(|p| p.sheet.as_ref())
            .map_or(0, |sheet| {
                sheet
                    .inventory
                    .iter()
                    .filter(|i| i.name == item)
                    .fold(0u32, |sum, i| sum.saturating_add(i.count))
            })
    }
}
