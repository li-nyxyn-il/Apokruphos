//! Starting, moving and ending quests, and taking their exits and objectives.

use super::*;

impl World {
    /// Starts the quest at its first stage. Refused when it has started
    /// before or the world does not know it.
    pub(crate) fn start_quest(&mut self, key: &str) -> Result<Vec<Event>, CommandError> {
        let def = self
            .quest(key)
            .ok_or_else(|| CommandError::UnknownQuest(key.to_string()))?
            .clone();
        if self.quest_states.contains_key(key) {
            return Err(CommandError::QuestStarted(key.to_string()));
        }
        let now = self.absolute_minute();
        let known = !def.hidden || def.kind == QuestKind::Main;
        self.quest_states.insert(
            key.to_string(),
            QuestState {
                stage: def.first.clone(),
                started: now,
                path: Vec::new(),
                stage_minutes: 0,
                quest_minutes: 0,
                last_tick: now,
                counts: BTreeMap::new(),
                objectives: BTreeSet::new(),
                outcome: None,
                known,
            },
        );
        let mut events = vec![Event::QuestStarted {
            quest: key.to_string(),
            known,
        }];
        events.extend(self.enter_stage(key, &def.first)?);
        Ok(events)
    }

    /// Moves a started quest to `stage`: leaves the current one (detaching
    /// its topics) and enters the new one. Works on an ended quest too, which
    /// starts running again: the editor's test bench needs that.
    pub(crate) fn set_quest_stage(
        &mut self,
        key: &str,
        stage: &str,
    ) -> Result<Vec<Event>, CommandError> {
        let def = self
            .quest(key)
            .ok_or_else(|| CommandError::UnknownQuest(key.to_string()))?;
        if def.stage(stage).is_none() {
            return Err(CommandError::UnknownStage {
                quest: key.to_string(),
                stage: stage.to_string(),
            });
        }
        if !self.quest_states.contains_key(key) {
            // Start it quietly at the stage asked for.
            let first = def.first.clone();
            let mut events = self.start_quest(key)?;
            if first != stage {
                events.extend(self.set_quest_stage(key, stage)?);
            }
            return Ok(events);
        }
        let from = self.quest_states[key].stage.clone();
        let mut events = self.leave_stage(key);
        if let Some(state) = self.quest_states.get_mut(key) {
            state.outcome = None;
        }
        let known = self.quest_states[key].known;
        events.push(Event::QuestStageChanged {
            quest: key.to_string(),
            from,
            to: stage.to_string(),
            known,
        });
        events.extend(self.enter_stage(key, stage)?);
        Ok(events)
    }

    /// Detaches the current stage's topics.
    pub(crate) fn leave_stage(&mut self, key: &str) -> Vec<Event> {
        let Some(def) = self.quest(key) else {
            return Vec::new();
        };
        let Some(state) = self.quest_states.get(key) else {
            return Vec::new();
        };
        let refs: Vec<TopicRef> = def
            .stage(&state.stage)
            .map(|s| s.topics.clone())
            .unwrap_or_default();
        let mut events = Vec::new();
        for topic in refs {
            if let Some(person) = self.person_by_key(&topic.person) {
                events.extend(self.detach_topic(person, &format!("{key}/{}", topic.topic)));
            }
        }
        events
    }

    /// Enters a stage of a started quest: records it, writes its journal
    /// line, attaches its topics, runs its actions, and ends the quest if it
    /// is an ending.
    pub(super) fn enter_stage(
        &mut self,
        key: &str,
        stage_key: &str,
    ) -> Result<Vec<Event>, CommandError> {
        let stage = self
            .quest(key)
            .and_then(|q| q.stage(stage_key))
            .cloned()
            .ok_or_else(|| CommandError::UnknownStage {
                quest: key.to_string(),
                stage: stage_key.to_string(),
            })?;
        let now = self.absolute_minute();
        let mut events = Vec::new();
        let state = self.quest_states.get_mut(key).expect("started");
        state.stage = stage_key.to_string();
        state.path.push((stage_key.to_string(), now));
        state.stage_minutes = 0;
        state.counts.clear();
        state.objectives.clear();
        if stage.reveal && !state.known {
            state.known = true;
            events.push(Event::QuestRevealed {
                quest: key.to_string(),
            });
        }
        let known = state.known;
        if known && !stage.journal.trim().is_empty() {
            events.extend(self.journal_line(stage.journal.clone()));
        }
        for topic in &stage.topics {
            if let Some(person) = self.person_by_key(&topic.person) {
                events.extend(self.attach_topic(person, &format!("{key}/{}", topic.topic)));
            }
        }
        // An action that fails is skipped, not fatal: the stage is entered.
        for action in &stage.on_enter {
            if let Ok(more) = self.apply_actions(None, std::slice::from_ref(action)) {
                events.extend(more);
            }
        }
        if let Some(outcome) = stage.ending {
            events.extend(self.end_quest(key, outcome, None));
        }
        Ok(events)
    }

    /// Puts back a quest that closed when someone was sold, as it stood
    /// then. The days between do not count.
    pub(crate) fn reopen_quest(&mut self, key: &str, mut state: QuestState) -> Vec<Event> {
        let stage = self.quest(key).and_then(|quest| quest.stage(&state.stage));
        let Some(topics) = stage.map(|stage| stage.topics.clone()) else {
            return Vec::new();
        };
        state.last_tick = self.absolute_minute();
        let known = state.known;
        self.quest_states.insert(key.to_string(), state);
        let mut events = vec![Event::QuestReopened {
            quest: key.to_string(),
            known,
        }];
        for topic in topics {
            if let Some(person) = self.person_by_key(&topic.person) {
                events.extend(self.attach_topic(person, &format!("{key}/{}", topic.topic)));
            }
        }
        events
    }

    /// Ends a running quest with `outcome`, detaching its topics. `reason`
    /// names the kind rule that ended it, if one did.
    pub(crate) fn end_quest(
        &mut self,
        key: &str,
        outcome: Outcome,
        reason: Option<&str>,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        if reason.is_some() {
            // A rule ended it mid-stage: the stage's topics go now. An
            // ending stage keeps its own topics (a parting line).
            events.extend(self.leave_stage(key));
        }
        let Some(state) = self.quest_states.get_mut(key) else {
            return events;
        };
        if state.is_over() {
            return events;
        }
        state.outcome = Some(outcome.clone());
        events.push(Event::QuestEnded {
            quest: key.to_string(),
            outcome,
            reason: reason.map(str::to_string),
            known: state.known,
        });
        events
    }

    /// Makes an unseen quest known.
    pub(crate) fn reveal_quest(&mut self, key: &str) -> Result<Vec<Event>, CommandError> {
        if self.quest(key).is_none() {
            return Err(CommandError::UnknownQuest(key.to_string()));
        }
        match self.quest_states.get_mut(key) {
            Some(state) if !state.known => {
                state.known = true;
                Ok(vec![Event::QuestRevealed {
                    quest: key.to_string(),
                }])
            }
            Some(_) => Ok(Vec::new()),
            None => Err(CommandError::QuestNotStarted(key.to_string())),
        }
    }

    /// Ends a running quest as abandoned, when its kind allows it.
    pub(crate) fn abandon_quest(&mut self, key: &str) -> Result<Vec<Event>, CommandError> {
        let def = self
            .quest(key)
            .ok_or_else(|| CommandError::UnknownQuest(key.to_string()))?;
        if def.kind != QuestKind::Side {
            return Err(CommandError::CannotAbandon(key.to_string()));
        }
        if !self.quest_running(key) {
            return Err(CommandError::QuestNotStarted(key.to_string()));
        }
        let mut events = self.leave_stage(key);
        events.extend(self.end_quest(key, Outcome::Abandoned, None));
        Ok(events)
    }

    /// Takes exit `index` of the quest's current stage at once, whatever its
    /// trigger and guard say: runs its actions and moves on, then lets the
    /// quests react. For the editor's test bench.
    pub fn take_exit(&mut self, key: &str, index: usize) -> Result<Vec<Event>, CommandError> {
        if !self.quest_running(key) {
            return Err(CommandError::QuestNotStarted(key.to_string()));
        }
        let stage = self.quest_states[key].stage.clone();
        let exit = self
            .quest(key)
            .and_then(|q| q.stage(&stage))
            .and_then(|s| s.exits.get(index))
            .cloned()
            .ok_or_else(|| CommandError::UnknownStage {
                quest: key.to_string(),
                stage: format!("{stage}, exit {}", index + 1),
            })?;
        let mut events = self.apply_actions(None, &exit.actions)?;
        events.extend(self.set_quest_stage(key, &exit.to)?);
        let more = self.run_quests(&events);
        events.extend(more);
        Ok(events)
    }

    /// Marks an objective of the quest's current stage done, running its
    /// actions, then lets the quests react. For the editor's test bench.
    pub fn complete_objective(
        &mut self,
        key: &str,
        objective: &str,
    ) -> Result<Vec<Event>, CommandError> {
        if !self.quest_running(key) {
            return Err(CommandError::QuestNotStarted(key.to_string()));
        }
        let stage = self.quest_states[key].stage.clone();
        let found = self
            .quest(key)
            .and_then(|q| q.stage(&stage))
            .and_then(|s| s.objectives.iter().find(|o| o.key == objective))
            .cloned()
            .ok_or_else(|| CommandError::UnknownStage {
                quest: key.to_string(),
                stage: format!("{stage}, objective {objective}"),
            })?;
        let mut events = self.apply_actions(None, &found.actions)?;
        let state = self.quest_states.get_mut(key).expect("running");
        if state.objectives.insert(found.key.clone()) {
            events.push(Event::ObjectiveDone {
                quest: key.to_string(),
                objective: found.key,
                known: state.known,
            });
        }
        let more = self.run_quests(&events);
        events.extend(more);
        Ok(events)
    }

    /// Writes a journal line, ignoring a blank one.
    pub(crate) fn journal_line(&mut self, text: String) -> Vec<Event> {
        self.apply_actions(None, &[Action::WriteJournal(text)])
            .unwrap_or_default()
    }
}
