//! Quests: branching stories made of stages, and what moves them on.
//!
//! A quest ([`QuestDef`]) is a state machine. Each [`Stage`] has ordered
//! exits ([`Transition`]): a [`Trigger`] that must fire, a guard
//! [`Condition`] that must hold, the [`Action`]s it runs, and the stage it
//! leads to. A stage with several exits is a branch: the first exit to fire
//! decides, and the others close because the quest has left the stage. A
//! stage may also hold [`Objective`]s, done in any order, which the trigger
//! [`Trigger::ObjectivesDone`] waits for.
//!
//! Quests move only inside [`World::apply`] and [`World::advance`]: after
//! each, [`World::run_quests`] looks at the events just raised and at the
//! world, in a fixed order, so a replay moves every quest the same way.
//!
//! A quest also carries the dialogue it adds to NPCs ([`QuestDialogue`]):
//! topics, attached to an NPC while a stage lasts, and the nodes they lead
//! to. See "Dialogue topics" in `docs/superpowers/specs/2026-12-06-quest-system-design.md`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::calendar::{Date, DAYS_PER_YEAR, MINUTES_PER_DAY, MINUTES_PER_HOUR};
use crate::command::{CommandError, Event};
use crate::dialogue::{Action, Condition, Node, Topic};
use crate::faction::{FactionId, FactionKind, RoleId};
use crate::ids::PersonId;
use crate::region::RegionId;
use crate::world::World;

/// How many rounds one check may take: a quest that wakes another, which
/// wakes a third, and so on. Past this the check stops and says so.
pub const MAX_QUEST_ROUNDS: usize = 16;

/// The text that, as a choice's `next`, returns to the hub the topic was
/// chosen from.
pub const BACK: &str = "<back>";

/// One quest, as its file in `data/quests/` holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestDef {
    /// Unique; also the file name. Letters, digits and dashes.
    pub key: String,
    pub name: String,
    pub kind: QuestKind,
    /// One or two sentences for the editor and the log.
    #[serde(default)]
    pub summary: String,
    /// Free text the editor shows and keeps.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    #[serde(default)]
    pub start: Start,
    /// The stage the quest is at when it starts.
    pub first: String,
    pub stages: Vec<Stage>,
    /// What the quest adds to NPCs' conversations, by NPC.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dialogue: Vec<QuestDialogue>,
    /// Runs unseen until a stage with `reveal` or [`Action::RevealQuest`].
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// Which of the kind's rules apply.
    #[serde(default, skip_serializing_if = "QuestRules::is_default")]
    pub rules: QuestRules,
    /// Where the editor's graph draws each stage, by stage key.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layout: BTreeMap<String, (i32, i32)>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn yes() -> bool {
    true
}

impl QuestDef {
    /// The stage with this key.
    pub fn stage(&self, key: &str) -> Option<&Stage> {
        self.stages.iter().find(|s| s.key == key)
    }

    /// The dialogue this quest adds to the person with this key.
    pub fn dialogue_for(&self, person: &str) -> Option<&QuestDialogue> {
        self.dialogue.iter().find(|d| d.person == person)
    }

    /// The keys of stages no path from `first` reaches, in file order.
    pub fn unreachable_stages(&self) -> Vec<String> {
        let mut reached: BTreeSet<&str> = BTreeSet::new();
        let mut pending = vec![self.first.as_str()];
        while let Some(key) = pending.pop() {
            if !reached.insert(key) {
                continue;
            }
            if let Some(stage) = self.stage(key) {
                pending.extend(stage.exits.iter().map(|e| e.to.as_str()));
            }
        }
        self.stages
            .iter()
            .filter(|s| !reached.contains(s.key.as_str()))
            .map(|s| s.key.clone())
            .collect()
    }
}

/// What a quest is about. The kind groups quests and brings its rules
/// (see [`QuestRules`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuestKind {
    /// The story of the game. Cannot be abandoned; never hidden once started.
    Main,
    /// Offered by or about a faction. Paused while the faction is inactive.
    Faction(FactionId),
    /// A follower's own story, by person key. Paused while they are out of
    /// the party; failed if they die.
    Follower(String),
    /// About a region.
    Region(RegionId),
    /// Anything else. The player may abandon it.
    Side,
}

impl QuestKind {
    pub fn name(&self) -> &'static str {
        match self {
            QuestKind::Main => "Main",
            QuestKind::Faction(_) => "Faction",
            QuestKind::Follower(_) => "Follower",
            QuestKind::Region(_) => "Region",
            QuestKind::Side => "Side",
        }
    }
}

/// Which of the kind's rules a quest follows. The defaults are the design's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestRules {
    /// The kind may pause the quest (a follower out of the party, an
    /// inactive faction, the party outside the region when
    /// `only_in_region`).
    #[serde(default = "yes")]
    pub pause: bool,
    /// The kind may fail the quest (its follower dies, the player leaves
    /// its faction when `members_only`).
    #[serde(default = "yes")]
    pub fail: bool,
    /// A faction quest fails if the player is not within its faction.
    #[serde(default)]
    pub members_only: bool,
    /// A region quest pauses while the party is outside its region.
    #[serde(default)]
    pub only_in_region: bool,
}

impl Default for QuestRules {
    fn default() -> QuestRules {
        QuestRules {
            pause: true,
            fail: true,
            members_only: false,
            only_in_region: false,
        }
    }
}

impl QuestRules {
    fn is_default(&self) -> bool {
        self == &QuestRules::default()
    }
}

/// How a quest begins.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Start {
    /// Started by [`Action::StartQuest`] or [`crate::Command::StartQuest`].
    #[default]
    Manual,
    /// Starts by itself the first time this trigger fires.
    On(Trigger),
    /// Running from the start of the game.
    AtStart,
}

/// One step of a quest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stage {
    /// Unique within the quest.
    pub key: String,
    /// The journal line written on entering the stage. Blank writes none.
    #[serde(default)]
    pub journal: String,
    /// Short text for the log's current objective.
    #[serde(default)]
    pub objective: String,
    /// Run once on entering the stage.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_enter: Vec<Action>,
    /// Topics attached while the quest is at this stage.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<TopicRef>,
    /// Things to do here, in any order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub objectives: Vec<Objective>,
    /// Entering this stage makes an unseen quest known.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reveal: bool,
    /// The ways out, tried in order. Empty only for an ending.
    #[serde(default)]
    pub exits: Vec<Transition>,
    /// Set on an ending: the quest is over when it gets here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ending: Option<Outcome>,
}

impl Stage {
    /// A stage with only a key.
    pub fn new(key: impl Into<String>) -> Stage {
        Stage {
            key: key.into(),
            journal: String::new(),
            objective: String::new(),
            on_enter: Vec::new(),
            topics: Vec::new(),
            objectives: Vec::new(),
            reveal: false,
            exits: Vec::new(),
            ending: None,
        }
    }
}

/// A topic of this quest, attached to an NPC while a stage lasts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicRef {
    /// The NPC's key.
    pub person: String,
    /// The topic's key in this quest's dialogue for that NPC.
    pub topic: String,
}

/// How a quest ended.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Outcome {
    Succeeded,
    Failed,
    Abandoned,
    /// An ending that is neither, named by the author: "burned the ledger".
    Other(String),
}

impl Outcome {
    pub fn name(&self) -> String {
        match self {
            Outcome::Succeeded => "succeeded".into(),
            Outcome::Failed => "failed".into(),
            Outcome::Abandoned => "abandoned".into(),
            Outcome::Other(name) => name.clone(),
        }
    }
}

/// One way out of a stage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    pub trigger: Trigger,
    /// Must also hold when the trigger fires. Read with no NPC: see
    /// [`Condition::holds_for`].
    #[serde(default)]
    pub when: Condition,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
    pub to: String,
}

/// Something to do inside a stage, in any order with the others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Objective {
    /// Unique within the stage.
    pub key: String,
    /// Shown in the log, ticked when done.
    #[serde(default)]
    pub text: String,
    pub trigger: Trigger,
    #[serde(default)]
    pub when: Condition,
    /// Run when it is done.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
    /// Not needed for [`Trigger::ObjectivesDone`].
    #[serde(default, skip_serializing_if = "is_false")]
    pub optional: bool,
    /// Hidden in the log until done.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

/// The NPCs a people trigger counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Who {
    /// One person, by key.
    Person(String),
    /// Anyone within the faction or a faction below it.
    MemberOf(FactionId),
    /// Anyone holding the role in the faction.
    Role {
        faction: FactionId,
        role: RoleId,
    },
    Any,
}

/// What must happen for an exit, an objective or a start to fire.
///
/// **Event** triggers fire on something raised by the command or the
/// advance just run. **State** triggers fire whenever the check finds the
/// world so, however it got there. Each variant says which it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trigger {
    // ---- dialogue
    /// Event: a choice ran [`Action::Signal`] with this quest and name.
    Signal(String),
    /// State: the conversation is at this node of this person. A node of a
    /// quest's own dialogue is written `quest/node`.
    ReachedNode { person: String, node: String },
    /// Event: a conversation with this person ended.
    TalkedTo(String),

    // ---- places
    /// Event: the party arrived at the place, by key.
    EnteredPlace(String),
    /// Event: the party came to the site (by walking, or through its gate).
    EnteredSite { place: String, site: String },
    /// Event: the party arrived at a place of the region.
    EnteredRegion(RegionId),
    /// State: the party is at the place.
    AtPlace(String),

    // ---- people
    /// Event: this many matching people were killed (since the stage began).
    Killed { who: Who, count: u32 },
    /// Event: this many matching people were attacked, or a fight began.
    Attacked { who: Who, count: u32 },
    /// Event: the person joined the party.
    Recruited(String),
    /// Event: the person was sent away from the party.
    Dismissed(String),

    // ---- items
    /// State: the player holds at least this many.
    Has { item: String, count: u32 },
    /// Event: the player was given or granted the item.
    Acquired(String),
    /// Event: the player handed the item to an NPC (to this one, if named).
    HandedOver { item: String, to: Option<String> },

    // ---- time
    /// State: the clock is at or past this date and hour.
    Date { date: Date, hour: u32 },
    /// State: this long at the current stage, not counting paused time.
    StageAge { days: u32, hours: u32 },
    /// State: this long since the quest started, not counting paused time.
    QuestAge { days: u32, hours: u32 },

    // ---- factions
    /// Event: the player joined the faction.
    JoinedFaction(FactionId),
    /// Event: the player left the faction.
    LeftFaction(FactionId),
    /// Event: the player formed a faction (of this kind, when given).
    FormedFaction(Option<FactionKind>),
    /// Event: the player took the role in the faction.
    GainedRole { faction: FactionId, role: RoleId },
    /// Event: a faction (within `by`, when given) recorded a crime by the
    /// player (of this kind, when given).
    CrimeRecorded {
        kind: Option<String>,
        by: Option<FactionId>,
    },
    /// Event: a crime of the player's held within the faction was pardoned.
    Pardoned(FactionId),

    // ---- the story
    /// Event: the flag was set.
    FlagSet(String),
    /// Event: the flag was cleared.
    FlagCleared(String),
    /// State: the other quest has been at this stage.
    QuestStage { quest: String, stage: String },
    /// State: the other quest is over (with this outcome, when given).
    QuestEnded {
        quest: String,
        outcome: Option<Outcome>,
    },
    /// State: every objective of the stage that is not optional is done.
    ObjectivesDone,
    /// State: the condition holds, read with no NPC. The escape hatch.
    When(Condition),
    /// Never fires: only [`Action::SetQuestStage`] moves the quest on.
    Manual,
}

impl Trigger {
    /// A short name for the editor's picker.
    pub fn name(&self) -> &'static str {
        match self {
            Trigger::Signal(_) => "Dialogue signal",
            Trigger::ReachedNode { .. } => "Reached dialogue node",
            Trigger::TalkedTo(_) => "Talked to",
            Trigger::EnteredPlace(_) => "Entered place",
            Trigger::EnteredSite { .. } => "Entered site",
            Trigger::EnteredRegion(_) => "Entered region",
            Trigger::AtPlace(_) => "Is at place",
            Trigger::Killed { .. } => "Killed",
            Trigger::Attacked { .. } => "Attacked",
            Trigger::Recruited(_) => "Recruited",
            Trigger::Dismissed(_) => "Dismissed",
            Trigger::Has { .. } => "Has item",
            Trigger::Acquired(_) => "Acquired item",
            Trigger::HandedOver { .. } => "Handed over item",
            Trigger::Date { .. } => "Date reached",
            Trigger::StageAge { .. } => "Time at stage",
            Trigger::QuestAge { .. } => "Time since start",
            Trigger::JoinedFaction(_) => "Joined faction",
            Trigger::LeftFaction(_) => "Left faction",
            Trigger::FormedFaction(_) => "Formed faction",
            Trigger::GainedRole { .. } => "Gained role",
            Trigger::CrimeRecorded { .. } => "Crime recorded",
            Trigger::Pardoned(_) => "Pardoned",
            Trigger::FlagSet(_) => "Flag set",
            Trigger::FlagCleared(_) => "Flag cleared",
            Trigger::QuestStage { .. } => "Other quest reached stage",
            Trigger::QuestEnded { .. } => "Other quest ended",
            Trigger::ObjectivesDone => "Objectives done",
            Trigger::When(_) => "Condition holds",
            Trigger::Manual => "Manual",
        }
    }
}

/// The dialogue a quest adds to one NPC.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestDialogue {
    /// The NPC's key.
    pub person: String,
    /// Choices a stage can attach to the NPC.
    #[serde(default)]
    pub topics: Vec<Topic>,
    /// Nodes the topics lead to. Written `quest/node` from elsewhere.
    #[serde(default)]
    pub nodes: Vec<Node>,
}

impl QuestDialogue {
    pub fn topic(&self, key: &str) -> Option<&Topic> {
        self.topics.iter().find(|t| t.key == key)
    }

    pub fn node(&self, key: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.key == key)
    }
}

/// Where a started quest stands. Saved with the world.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestState {
    /// The current stage; for an ended quest, the one it ended at.
    pub stage: String,
    /// The minute the quest started ([`World::now_minutes`]).
    pub started: u64,
    /// Every stage visited, in order, with the minute it was entered.
    pub path: Vec<(String, u64)>,
    /// Minutes spent at the current stage while not paused.
    #[serde(default)]
    pub stage_minutes: u64,
    /// Minutes since the start while not paused.
    #[serde(default)]
    pub quest_minutes: u64,
    /// The minute the clocks above were last brought up to date.
    #[serde(default)]
    pub last_tick: u64,
    /// Running counts of the current stage's counted triggers, by
    /// `exit-<n>` or `objective-<n>`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub counts: BTreeMap<String, u32>,
    /// Keys of the current stage's objectives that are done.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub objectives: BTreeSet<String>,
    /// Set once the quest is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
    /// False while an unseen quest has not been revealed.
    #[serde(default = "yes")]
    pub known: bool,
}

impl QuestState {
    pub fn is_over(&self) -> bool {
        self.outcome.is_some()
    }

    /// True when the quest has been at the stage.
    pub fn visited(&self, stage: &str) -> bool {
        self.path.iter().any(|(key, _)| key == stage)
    }
}

/// What came of one look at a quest: why the kind holds it, if it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    Running,
    Paused,
    Fail(&'static str),
}

impl World {
    /// Minutes since the start of the calendar, now.
    pub fn now_minutes(&self) -> u64 {
        minutes_at(self.date, self.hour) + u64::from(self.minute)
    }

    /// The quest with this key.
    pub fn quest(&self, key: &str) -> Option<&QuestDef> {
        self.quests.iter().find(|q| q.key == key)
    }

    /// Where the quest stands, if it has started.
    pub fn quest_state(&self, key: &str) -> Option<&QuestState> {
        self.quest_states.get(key)
    }

    /// True when the quest has started and is not over.
    pub fn quest_running(&self, key: &str) -> bool {
        self.quest_states.get(key).is_some_and(|s| !s.is_over())
    }

    /// The person with this key.
    pub fn person_by_key(&self, key: &str) -> Option<PersonId> {
        self.people
            .iter()
            .position(|p| p.key == key)
            .map(|i| PersonId(i as u32))
    }

    // ---- starting, moving and ending --------------------------------------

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
        let now = self.now_minutes();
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
    fn enter_stage(&mut self, key: &str, stage_key: &str) -> Result<Vec<Event>, CommandError> {
        let stage = self
            .quest(key)
            .and_then(|q| q.stage(stage_key))
            .cloned()
            .ok_or_else(|| CommandError::UnknownStage {
                quest: key.to_string(),
                stage: stage_key.to_string(),
            })?;
        let now = self.now_minutes();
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

    /// Ends a running quest with `outcome`, detaching its topics. `reason`
    /// names the kind rule that ended it, if one did.
    pub(crate) fn end_quest(
        &mut self,
        key: &str,
        outcome: Outcome,
        reason: Option<&'static str>,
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
    fn journal_line(&mut self, text: String) -> Vec<Event> {
        self.apply_actions(None, &[Action::WriteJournal(text)])
            .unwrap_or_default()
    }

    // ---- the check ------------------------------------------------------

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
    fn tick_quest_clocks(&mut self) {
        let now = self.now_minutes();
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

    /// Whether the quest's kind holds it now.
    fn hold_of(&self, key: &str) -> Hold {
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
    fn quest_round(&mut self, events: &[Event]) -> Vec<Event> {
        let mut out = Vec::new();
        let keys: Vec<String> = self.quests.iter().map(|q| q.key.clone()).collect();
        for key in keys {
            if !self.quest_states.contains_key(&key) {
                let start = self.quest(&key).map(|q| q.start.clone());
                if let Some(Start::On(trigger)) = start {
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
            match self.hold_of(&key) {
                Hold::Paused => continue,
                Hold::Fail(reason) => {
                    out.extend(self.end_quest(&key, Outcome::Failed, Some(reason)));
                    continue;
                }
                Hold::Running => {}
            }
            out.extend(self.step_quest(&key, events));
        }
        out
    }

    /// Ticks off objectives, then takes the first exit that fires.
    fn step_quest(&mut self, key: &str, events: &[Event]) -> Vec<Event> {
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
    fn fires(&mut self, key: &str, slot: &str, trigger: &Trigger, events: &[Event]) -> bool {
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
    fn event_matches(&self, quest: &str, trigger: &Trigger, events: &[Event]) -> u32 {
        let player = self.player_id();
        let place_key = |id: crate::ids::PlaceId| self.place(id).map(|p| p.key.as_str());
        let person_key = |id: PersonId| self.person(id).map(|p| p.key.as_str());
        let count = |f: &dyn Fn(&Event) -> bool| events.iter().filter(|e| f(e)).count() as u32;
        match trigger {
            Trigger::Signal(name) => count(
                &|e| matches!(e, Event::QuestSignal { quest: q, name: n } if q == quest && n == name),
            ),
            Trigger::TalkedTo(who) => count(
                &|e| matches!(e, Event::ConversationEnded { person } if person_key(*person) == Some(who)),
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
            Trigger::Dismissed(who) => count(
                &|e| matches!(e, Event::Dismissed { person, .. } if person_key(*person) == Some(who)),
            ),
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
    fn state_holds(&self, quest: &str, trigger: &Trigger) -> bool {
        let state = self.quest_states.get(quest);
        match trigger {
            Trigger::ReachedNode { person, node } => {
                self.conversation
                    .and_then(|id| self.person(id))
                    .is_some_and(|p| &p.key == person)
                    && self.conversation_node.as_deref() == Some(node.as_str())
            }
            Trigger::AtPlace(place) => self.place(self.party_at).is_some_and(|p| &p.key == place),
            Trigger::Has { item, count } => self.player_holds(item) >= *count,
            Trigger::Date { date, hour } => self.now_minutes() >= minutes_at(*date, *hour),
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
    fn who_matches(&self, who: &Who, person: PersonId) -> bool {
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

    // ---- topics -----------------------------------------------------------

    /// Attaches a topic to the person, last in order. Nothing happens when
    /// it is attached already.
    pub(crate) fn attach_topic(&mut self, person: PersonId, topic: &str) -> Vec<Event> {
        let list = self.topics.entry(person).or_default();
        if list.iter().any(|t| t == topic) {
            return Vec::new();
        }
        list.push(topic.to_string());
        vec![Event::TopicAdded {
            person,
            topic: topic.to_string(),
        }]
    }

    /// Detaches a topic from the person, if attached.
    pub(crate) fn detach_topic(&mut self, person: PersonId, topic: &str) -> Vec<Event> {
        let Some(list) = self.topics.get_mut(&person) else {
            return Vec::new();
        };
        let before = list.len();
        list.retain(|t| t != topic);
        if list.len() == before {
            return Vec::new();
        }
        if list.is_empty() {
            self.topics.remove(&person);
        }
        vec![Event::TopicRemoved {
            person,
            topic: topic.to_string(),
        }]
    }

    /// The topic with this id for the person: `quest/key` from a quest's
    /// dialogue for them, or a key of their own topics.
    pub fn topic_of(&self, person: PersonId, id: &str) -> Option<Topic> {
        let who = self.person(person)?;
        match id.split_once('/') {
            Some((quest, key)) => self
                .quest(quest)?
                .dialogue_for(&who.key)?
                .topic(key)
                .cloned(),
            None => who.topics.iter().find(|t| t.key == id).cloned(),
        }
    }

    /// The person's topics in force now, in order: those attached, then
    /// their own flag-bound ones whose flag is set.
    pub fn topics_of(&self, person: PersonId) -> Vec<(String, Topic)> {
        let mut out: Vec<(String, Topic)> = self
            .topics
            .get(&person)
            .into_iter()
            .flatten()
            .filter_map(|id| self.topic_of(person, id).map(|t| (id.clone(), t)))
            .collect();
        if let Some(who) = self.person(person) {
            for topic in &who.topics {
                let bound = topic
                    .while_flag
                    .as_ref()
                    .is_some_and(|flag| self.flags.contains(flag));
                if bound && !out.iter().any(|(id, _)| id == &topic.key) {
                    out.push((topic.key.clone(), topic.clone()));
                }
            }
        }
        out
    }
}

/// Minutes from the start of the calendar to the hour on the date.
pub fn minutes_at(date: Date, hour: u32) -> u64 {
    let days = u64::from(date.year) * u64::from(DAYS_PER_YEAR) + u64::from(date.day_of_year);
    days * u64::from(MINUTES_PER_DAY) + u64::from(hour) * u64::from(MINUTES_PER_HOUR)
}

fn span_minutes(days: u32, hours: u32) -> u64 {
    u64::from(days) * u64::from(MINUTES_PER_DAY) + u64::from(hours) * u64::from(MINUTES_PER_HOUR)
}

/// Reads a quest file. The file name (without `.ron`) must be the key.
pub fn parse_quest_file(text: &str) -> Result<QuestDef, String> {
    ron::from_str(text).map_err(|e| e.to_string())
}

/// Writes a quest the way the editor saves it.
pub fn quest_file_text(quest: &QuestDef) -> String {
    ron::ser::to_string_pretty(quest, ron::ser::PrettyConfig::default())
        .expect("a quest is plain data and always serialises")
}
