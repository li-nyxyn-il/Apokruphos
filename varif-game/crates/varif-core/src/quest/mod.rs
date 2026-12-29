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
use crate::marks::MarkedSpot;
use crate::region::RegionId;
use crate::world::World;

mod check;
mod progress;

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
    /// A story between two followers, by person key. Paused while either is
    /// out of the party, but for a [`Trigger::Dismissed`] at their parting;
    /// failed if either dies. Until it has succeeded, the two never sit at
    /// one fire ([`crate::camp_seats`]).
    Between(String, String),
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
            QuestKind::Between(..) => "Between two",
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
    /// The people the stage cannot go on without, by key. When one of them
    /// is dead and no exit of its own answers that, the quest closes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    /// The people the stage names but can go on without.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without: Vec<String>,
    /// What the player could spend an evening on while the quest is here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evening: Vec<NightDeed>,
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
            needs: Vec::new(),
            without: Vec::new(),
            evening: Vec::new(),
            objectives: Vec::new(),
            reveal: false,
            exits: Vec::new(),
            ending: None,
        }
    }

    /// Everyone the stage's topics, objectives and exits name and would wait
    /// for, by key.
    pub fn names(&self) -> BTreeSet<&str> {
        let mut out: BTreeSet<&str> = self.topics.iter().map(|t| t.person.as_str()).collect();
        for objective in self.objectives.iter().filter(|o| !o.optional) {
            objective.trigger.names(&mut out);
            objective.when.names(&mut out);
        }
        for exit in &self.exits {
            exit.trigger.names(&mut out);
            exit.when.names(&mut out);
        }
        out
    }

    /// Everyone who must be alive for the stage to go on: those it lists,
    /// and anyone else it names and does not say it can do without. An
    /// ending needs nobody.
    pub fn needed(&self) -> BTreeSet<&str> {
        if self.ending.is_some() {
            return BTreeSet::new();
        }
        let mut out = self.names();
        out.retain(|key| !self.without.iter().any(|w| w == key));
        out.extend(self.needs.iter().map(String::as_str));
        out
    }
}

/// Something a quest lets the player spend an evening on
/// ([`crate::evening`]), once each.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NightDeed {
    /// Unique within the stage, and the name of the [`Trigger::Signal`] it
    /// fires.
    pub key: String,
    /// The choice on the evening's page.
    pub label: String,
    /// Offered only while this holds, read with no NPC.
    #[serde(default)]
    pub when: Condition,
    /// What the player is told of it when it is done.
    pub says: String,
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
    /// Event: the person was sent away from the party, or left it.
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
    /// State: the party is in open country within `cells` of the spot (2 m
    /// each), marked on the map or not ([`crate::World::near_spot`]).
    ReachedSpot { at: MarkedSpot, cells: u32 },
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
    /// Adds the people, by key, this cannot fire without. Their death may
    /// be what a [`Trigger::Killed`] waits for, so it names nobody.
    pub(crate) fn names<'a>(&'a self, out: &mut BTreeSet<&'a str>) {
        match self {
            Trigger::ReachedNode { person, .. }
            | Trigger::TalkedTo(person)
            | Trigger::Recruited(person)
            | Trigger::Dismissed(person)
            | Trigger::HandedOver {
                to: Some(person), ..
            }
            | Trigger::Attacked {
                who: Who::Person(person),
                ..
            } => {
                out.insert(person);
            }
            Trigger::When(condition) => condition.names(out),
            _ => {}
        }
    }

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
            Trigger::ReachedSpot { .. } => "Is near spot in the wild",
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
    /// The minute the quest started ([`World::absolute_minute`]).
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
