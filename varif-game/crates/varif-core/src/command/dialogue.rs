//! Conversations: attitudes, choices, and the actions dialogue runs.

use super::*;
use crate::calendar::MINUTES_PER_DAY;
use crate::cares::Done;
use crate::combat::Wound;
use crate::dialogue::DEFAULT_START;
use crate::favor::{grave_act_in, Doubt, DOUBT};
use crate::interpret::POINTING;
use crate::rites::LIFT_HAUNT_HOURS;

impl World {
    pub(super) fn set_attitude(
        &mut self,
        id: PersonId,
        index: u32,
    ) -> Result<Vec<Event>, CommandError> {
        if !(MIN_ATTITUDE..=MAX_ATTITUDE).contains(&index) {
            return Err(CommandError::IndexOutOfRange);
        }
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        let Some(follower) = person.sheet.as_ref().and_then(|sheet| match sheet.role {
            Role::Npc { follower, .. } => Some(follower),
            Role::Player => None,
        }) else {
            return Err(CommandError::NoAttitude);
        };
        let sheet = self.people[id.index()]
            .sheet
            .as_mut()
            .expect("checked above");
        sheet.role = Role::Npc {
            follower,
            attitude: index,
        };
        Ok(vec![Event::AttitudeChanged { person: id, index }])
    }

    pub(super) fn interact(&mut self, id: PersonId) -> Result<Vec<Event>, CommandError> {
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        if person.is_player() {
            return Err(CommandError::NotAnNpc);
        }
        self.standing(id).ok_or(CommandError::NotAnNpc)?;
        if !self.nearby_npcs().contains(&id) {
            return Err(CommandError::NotHere);
        }
        let mut events = Vec::from_iter(self.first_meeting(id));
        let standing = self.standing(id).ok_or(CommandError::NotAnNpc)?;
        // However they feel, the law hears someone who gives themselves up,
        // and whoever follows the player has a word for them.
        let follows = self.people[id.index()].in_party;
        if !standing.will_talk() && !follows && !self.takes_surrender(id) {
            events.push(Event::TooHostileToTalk {
                person: id,
                friendliness: standing.friendliness,
            });
            events.extend(self.begin_fight(FightCause::TooHostileToTalk { person: id }, &[id])?);
            return Ok(events);
        }
        events.extend(self.converse(id)?);
        Ok(events)
    }

    /// Opens the conversation with `id`, wherever they are and whatever they
    /// think of the player.
    pub(crate) fn converse(&mut self, id: PersonId) -> Result<Vec<Event>, CommandError> {
        let mut events = Vec::from_iter(self.first_meeting(id));
        let standing = self.standing(id).ok_or(CommandError::NotAnNpc)?;
        // A talk teaches a little first, which can be what makes it one.
        self.opening_of(id).ok_or(CommandError::NothingToSay)?;
        let heard = self.hear_tongue(id);
        let (key, topic) = self.opening_of(id).ok_or(CommandError::NothingToSay)?;
        let node = self.node_of(id, &key).ok_or_else(|| missing_node(&key))?;
        // An opening topic's actions run as the conversation opens.
        let mut more = Vec::new();
        if let Some((topic_id, topic)) = topic {
            more = self.apply_actions(Some(id), &topic.choice.actions)?;
            if topic.once {
                more.extend(self.detach_topic(id, &topic_id));
            }
        }
        self.conversation = Some(id);
        self.conversation_node = Some(key);
        self.conversation_hub = None;
        events.push(Event::ConversationOpened {
            person: id,
            standing,
            opening: node.line,
        });
        events.extend(heard);
        events.extend(more);
        Ok(events)
    }

    /// Runs the `line`-th offered choice: its actions, then on to the next
    /// node, back to the hub, or the end of the conversation.
    ///
    /// A choice with a grave act on it asks again first: the talk waits at
    /// [`DOUBT`], where the player does it or thinks better of it.
    pub(super) fn say(&mut self, line: usize) -> Result<Vec<Event>, CommandError> {
        let person = self.conversation.ok_or(CommandError::NotInConversation)?;
        if self.current_node_key() == DOUBT {
            if line > 1 {
                return Err(CommandError::UnknownLine(line));
            }
            let doubt = self.conversation_doubt.take();
            let Doubt { node, choice, .. } = doubt.ok_or_else(|| missing_node(DOUBT))?;
            self.conversation_node = Some(node);
            // Something put down meanwhile can have taken the choice away.
            let still = |o: &crate::world::Offered| o.choice == choice;
            let at = self.offered(person).iter().position(still);
            return match at {
                Some(at) if line == 0 => self.say_line(person, at),
                _ => Ok(Vec::new()),
            };
        }
        let offered = self.offered(person);
        let chosen = offered.get(line).ok_or(CommandError::UnknownLine(line))?;
        if let Some(act) = grave_act_in(&chosen.choice.actions) {
            let act = act.to_string();
            let choice = chosen.choice.clone();
            self.conversation_doubt = Some(Doubt {
                act: act.clone(),
                node: self.current_node_key().to_string(),
                choice,
            });
            self.conversation_node = Some(DOUBT.to_string());
            return Ok(vec![Event::GraveActWarned { act }]);
        }
        self.say_line(person, line)
    }

    fn say_line(&mut self, person: PersonId, line: usize) -> Result<Vec<Event>, CommandError> {
        let offered = self
            .offered(person)
            .get(line)
            .cloned()
            .ok_or(CommandError::UnknownLine(line))?;
        let choice = offered.choice;
        let current = self.current_node_key().to_string();
        let hub = if self.is_hub(person, &current) {
            // Flat lines come back to the start, whose line is blank, so
            // that they do not repeat their last answer.
            let flat = current != POINTING && self.person(person).is_some_and(|p| p.tree.is_none());
            Some(if flat {
                DEFAULT_START.to_string()
            } else {
                current
            })
        } else {
            self.conversation_hub.clone()
        };
        let next_key = match &choice.next {
            Some(key) if key == BACK => hub.clone(),
            other => other.clone(),
        };
        let next = match &next_key {
            Some(key) => Some(self.node_of(person, key).ok_or_else(|| missing_node(key))?),
            None => None,
        };
        let action_events = self.apply_actions(Some(person), &choice.actions)?;
        let fight = action_events
            .iter()
            .any(|event| matches!(event, Event::CombatStarted { .. }));
        let next = if fight { None } else { next };
        // At the fire, somebody else may answer.
        let replies = next.as_ref().and_then(|node| self.speaker_of(node));
        let mut events = vec![Event::Said {
            person: replies.unwrap_or(person),
            text: choice.text,
            reply: next
                .as_ref()
                .map(|node| node.line.clone())
                .unwrap_or_default(),
        }];
        events.extend(action_events);
        if let Some(topic_id) = &offered.topic {
            if self.topic_of(person, topic_id).is_some_and(|t| t.once) {
                events.extend(self.detach_topic(person, topic_id));
            }
        }
        match (next, next_key) {
            (Some(_), Some(key)) => {
                self.conversation = Some(replies.unwrap_or(person));
                self.conversation_node = Some(key);
                self.conversation_hub = hub;
            }
            _ => {
                self.conversation = None;
                self.conversation_node = None;
                self.conversation_hub = None;
                events.push(Event::ConversationEnded { person });
            }
        }
        // A captive's words start no fight: they have nothing to fight with.
        if fight && !self.people[person.index()].in_party && !self.is_held() {
            events.extend(self.begin_fight(FightCause::Dialogue { person }, &[person])?);
        }
        Ok(events)
    }

    /// Runs the actions of a dialogue choice in order for the NPC `npc`. All
    /// of them take effect, or none: they run on a copy of the world, which
    /// replaces this one only when every action succeeded.
    pub(crate) fn apply_actions(
        &mut self,
        npc: Option<PersonId>,
        actions: &[Action],
    ) -> Result<Vec<Event>, CommandError> {
        let mut trial = self.clone();
        let mut events = Vec::new();
        for action in actions {
            events.extend(
                trial
                    .apply_action(npc, action)
                    .map_err(|error| CommandError::ActionFailed(error.to_string()))?,
            );
        }
        *self = trial;
        Ok(events)
    }

    pub(super) fn apply_action(
        &mut self,
        speaker: Option<PersonId>,
        action: &Action,
    ) -> Result<Vec<Event>, CommandError> {
        let npc = || speaker.ok_or(CommandError::NoSpeaker);
        let someone = |world: &World, key: &Option<String>| match key {
            Some(key) => world
                .person_by_key(key)
                .ok_or_else(|| CommandError::UnknownPersonKey(key.clone())),
            None => npc(),
        };
        match action {
            Action::StartQuest(quest) => self.start_quest(quest),
            Action::SetQuestStage { quest, stage } => self.set_quest_stage(quest, stage),
            Action::RevealQuest(quest) => self.reveal_quest(quest),
            Action::FailQuest(quest) => {
                if !self.quest_running(quest) {
                    return Err(CommandError::QuestNotStarted(quest.clone()));
                }
                let mut events = self.leave_stage(quest);
                events.extend(self.end_quest(quest, Outcome::Failed, None));
                Ok(events)
            }
            Action::Signal { quest, name } => Ok(vec![Event::QuestSignal {
                quest: quest.clone(),
                name: name.clone(),
            }]),
            Action::AddTopic { person, topic } => {
                let id = someone(self, person)?;
                if self.topic_of(id, topic).is_none() {
                    return Err(CommandError::UnknownTopic(topic.clone()));
                }
                Ok(self.attach_topic(id, topic))
            }
            Action::RemoveTopic { person, topic } => {
                let id = someone(self, person)?;
                Ok(self.detach_topic(id, topic))
            }
            Action::JoinFaction { faction, role } => {
                self.join_faction(faction.clone(), role.clone())
            }
            Action::LeaveFaction(faction) => self.leave_faction(faction.clone()),
            Action::ChangeAttitude(by) => {
                let npc = npc()?;
                let current = self.standing(npc).ok_or(CommandError::NoAttitude)?.attitude;
                let index = (i64::from(current) + i64::from(*by))
                    .clamp(i64::from(MIN_ATTITUDE), i64::from(MAX_ATTITUDE));
                self.set_attitude(npc, index as u32)
            }
            Action::SetAttitude(index) => self.set_attitude(npc()?, *index),
            Action::AssignRole { faction, role } => {
                self.assign_role(faction.clone(), role.clone(), npc()?)
            }
            Action::RemoveRole { faction, role } => {
                self.remove_role(faction.clone(), role.clone(), npc()?)
            }
            Action::RecordCrime { kind } => {
                let offender = self.player_id().ok_or(CommandError::NoPlayer)?;
                self.record_crime(CrimeReport {
                    kind: kind.clone(),
                    offender,
                    victim: speaker,
                    place: Some(self.party_at),
                })
            }
            Action::PardonCrimes(faction) => {
                let Some(player) = self.player_id() else {
                    return Ok(Vec::new());
                };
                let tree: std::collections::BTreeSet<FactionId> =
                    self.subtree_of(faction).into_iter().collect();
                let open: Vec<CrimeId> = self
                    .crimes
                    .iter()
                    .filter(|c| {
                        c.status == CrimeStatus::Open
                            && c.offender == player
                            && tree.contains(&c.faction)
                    })
                    .map(|c| c.id)
                    .collect();
                let mut events = Vec::new();
                for id in open {
                    events.extend(self.resolve_crime(id, CrimeStatus::Pardoned)?);
                }
                Ok(events)
            }
            Action::ChangeHostility { from, toward, by } => {
                let current = self.base_hostility_toward(from, toward);
                let index = (i64::from(current) + i64::from(*by))
                    .clamp(i64::from(MIN_HOSTILITY), i64::from(MAX_HOSTILITY));
                self.set_hostility(from.clone(), toward.clone(), index as u32)
            }
            Action::GiveItem { count: 0, .. } | Action::TakeItem { count: 0, .. } => Ok(vec![]),
            Action::GiveItem { item, count } => {
                let npc = npc()?;
                let player = self.player_index()?;
                self.move_item(npc.index(), player, item, *count)?;
                Ok(vec![Event::ItemGiven {
                    person: npc,
                    item: item.clone(),
                    count: *count,
                }])
            }
            Action::TakeItem { item, count } => {
                let npc = npc()?;
                let player = self.player_index()?;
                self.move_item(player, npc.index(), item, *count)?;
                Ok(vec![Event::ItemTaken {
                    person: npc,
                    item: item.clone(),
                    count: *count,
                }])
            }
            Action::RepayDebt => self.repay(npc()?),
            Action::GiveUpCaptive { captive, ransom } => {
                self.give_up_captive(npc()?, captive, *ransom)
            }
            Action::SellCaptive { captive } => self.sell_captive(npc()?, captive),
            Action::BuyBack { person } => self.buy_back(npc()?, person),
            Action::AnswerToLaw { pay } => self.answer_to_law(npc()?, *pay),
            Action::Pay { copper } => {
                let person = npc()?;
                let (paid, spent) = self.party_pays(*copper);
                if !paid {
                    return Err(CommandError::CannotAfford);
                }
                let mut events = vec![Event::CoinsPaid {
                    person,
                    copper: *copper,
                }];
                events.extend(spent);
                Ok(events)
            }
            Action::GrantItem(item) => {
                let player = self.player_index()?;
                let event = Event::ItemGranted {
                    item: item.name.clone(),
                    count: item.count,
                };
                self.sheet_mut(player)?.carry(item.clone());
                Ok(vec![event])
            }
            // The NPC stands where the party does, or they could not be
            // talked to, so only `recruitable` needs setting aside.
            Action::Recruit => self.join(npc()?, true),
            Action::Dismiss => {
                if !self.can_part() {
                    return Err(CommandError::CannotPart);
                }
                self.dismiss(npc()?)
            }
            Action::SetReason { person, reason } => {
                let id = someone(self, person)?;
                self.people[id.index()].follows_for = Some(reason.clone());
                self.measure_road(id);
                Ok(Vec::new())
            }
            Action::SendOut(task) => self.send_out(&[npc()?], *task),
            Action::GoOnAlone { person } => {
                let id = someone(self, person)?;
                self.go_on_alone(id)
            }
            Action::GoHome { person } => {
                let id = someone(self, person)?;
                if !self.can_part() {
                    return Err(CommandError::CannotPart);
                }
                self.dismiss(id)
            }
            Action::SetRecruitable(recruitable) => {
                let npc = npc()?;
                self.people
                    .get_mut(npc.index())
                    .ok_or(CommandError::UnknownPerson(npc))?
                    .recruitable = *recruitable;
                Ok(vec![Event::RecruitableChanged {
                    person: npc,
                    recruitable: *recruitable,
                }])
            }
            Action::SetFlag(flag) => {
                self.flags.insert(flag.clone());
                Ok(vec![Event::FlagSet { flag: flag.clone() }])
            }
            Action::ClearFlag(flag) => {
                self.flags.remove(flag);
                Ok(vec![Event::FlagCleared { flag: flag.clone() }])
            }
            Action::WriteJournal(text) => self.write_journal(text.clone()),
            Action::Reveal(knowledge) => {
                let source = match speaker {
                    Some(person) => RevealSource::Dialogue { person },
                    None => RevealSource::Direct,
                };
                self.learn(knowledge, source)
            }
            Action::Unmark(key) => Ok(self.unmark(key).unwrap_or_default()),
            Action::TeachLitany => {
                let npc = npc()?;
                if !self.knows_litany(npc) {
                    return Err(CommandError::DoesNotKnowLitany(npc));
                }
                let player = self.player_index()?;
                self.sheet_mut(player)?.learn_litany();
                Ok(vec![Event::LitanyTaught { person: npc }])
            }
            Action::ShowWares => {
                let npc = npc()?;
                match self.trade_view(npc) {
                    Ok(_) => Ok(vec![Event::WaresShown { person: npc }]),
                    Err(CommandError::StallShut { person, why }) => {
                        Ok(vec![Event::StallShut { person, why }])
                    }
                    Err(refused) => Err(refused),
                }
            }
            Action::LiftHaunt => {
                let npc = npc()?;
                if !self.is_kraiark(npc) {
                    return Err(CommandError::NotAKraiark(npc));
                }
                if !self.knows_litany(npc) {
                    return Err(CommandError::DoesNotKnowLitany(npc));
                }
                let spirit = self.haunts.first().ok_or(CommandError::NotHaunted)?.spirit;
                let mut events = self.lift_haunt(spirit)?;
                events.extend(self.hear_litany(npc));
                let evening = self.advance(hours_as_minutes(LIFT_HAUNT_HOURS), AdvanceKind::Spend);
                events.extend(evening.events);
                Ok(events)
            }
            Action::JoinCaravan { to, guard } => self.join_caravan(to, *guard),
            Action::WaitUntil { hour } => {
                let day = MINUTES_PER_DAY;
                let now = self.hour * MINUTES_PER_HOUR + self.minute;
                let then = hour * MINUTES_PER_HOUR % day;
                let wait = match (then + day - now) % day {
                    0 => day,
                    wait => wait,
                };
                Ok(self.advance(wait, AdvanceKind::Spend).events)
            }
            Action::WoundPlayer(severity) => {
                let person = self.player_id().ok_or(CommandError::NoPlayer)?;
                let sheet = self.sheet_mut(person.index())?;
                let wound = Wound::new(*severity, sheet.resilience);
                sheet.wounds.push(wound);
                sheet.health = sheet.health.min(sheet.max_health());
                Ok(vec![Event::WoundTaken {
                    person,
                    severity: *severity,
                }])
            }
            Action::StartTale {
                key,
                text,
                at,
                tone,
                size,
            } => {
                let at = match at {
                    Some(place) => self
                        .find_place(place)
                        .ok_or_else(|| CommandError::UnknownPlaceKey(place.clone()))?,
                    None => self.party_at,
                };
                Ok(Vec::from_iter(self.start_tale(key, text, at, *tone, *size)))
            }
            Action::Show(act) => Ok(vec![Event::ActShown {
                done: Done {
                    act: *act,
                    to: npc().ok(),
                },
            }]),
            Action::GraveAct(act) => self.offend(act),
            Action::Insight(insight) => self.understand(insight),
            Action::FindText(text) => self.find_text(text),
            Action::ScholarTask(tongue) => Ok(Vec::from_iter(self.do_scholar_task(*tongue))),
            Action::FindTeaching(beyond) => Ok(self.find_teaching(*beyond)),
            // COMBAT: combat is not built yet, so this only says it began.
            Action::StartCombat => Ok(vec![Event::CombatStarted { person: npc()? }]),
        }
    }

    /// The sheet of the person at `index`.
    pub(super) fn sheet_mut(&mut self, index: usize) -> Result<&mut Character, CommandError> {
        self.people
            .get_mut(index)
            .and_then(|person| person.sheet.as_mut())
            .ok_or(CommandError::NoAttitude)
    }

    /// Moves `count` of the item called `name` from the pack of the person
    /// at `from` to the pack of the person at `to`. The moved items keep
    /// the stack's weight, value and effects.
    pub(super) fn move_item(
        &mut self,
        from: usize,
        to: usize,
        name: &str,
        count: u32,
    ) -> Result<(), CommandError> {
        let giver = self.sheet_mut(from)?;
        let held = giver
            .inventory
            .iter()
            .filter(|item| item.name == name)
            .fold(0u32, |sum, item| sum.saturating_add(item.count));
        if held < count {
            return Err(CommandError::NotCarrying(name.to_string()));
        }
        let Some(mut moved) = giver
            .inventory
            .iter()
            .find(|item| item.name == name)
            .cloned()
        else {
            // A count of zero of something the pack does not hold moves nothing.
            return Ok(());
        };
        moved.count = count;
        let mut left = count;
        for stack in giver.inventory.iter_mut().filter(|item| item.name == name) {
            let taken = stack.count.min(left);
            stack.count -= taken;
            left -= taken;
        }
        giver.inventory.retain(|item| item.count > 0);
        self.sheet_mut(to)?.carry(moved);
        Ok(())
    }

    /// The player leaves. Someone talking through flat lines says their
    /// farewell first, if they have one ([`World::farewell_of`]).
    pub(super) fn end_conversation(&mut self) -> Result<Vec<Event>, CommandError> {
        let fireside = self.at_fireside();
        let person = self
            .conversation
            .take()
            .ok_or(CommandError::NotInConversation)?;
        self.conversation_node = None;
        self.conversation_hub = None;
        let mut events: Vec<Event> = self
            .farewell_of(person)
            .filter(|_| !fireside)
            .map(|line| Event::Said {
                person,
                text: line.text.clone(),
                reply: line.reply.clone(),
            })
            .into_iter()
            .collect();
        events.push(Event::ConversationEnded { person });
        Ok(events)
    }
}
