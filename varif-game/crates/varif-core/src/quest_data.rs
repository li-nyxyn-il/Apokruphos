//! Loading quest files and checking them against the world.
//!
//! Quests live one to a file in `data/quests/`, named by their key. They are
//! loaded after the world ([`load_quests`]), since every check needs the
//! world: its people, places, regions, factions and the other quests.
//! [`quest_problems`] gives every hard problem (the loader refuses the first),
//! and [`quest_warnings`] what is allowed but probably a mistake.

use std::collections::BTreeSet;
use std::path::Path;

use crate::command::Event;
use crate::data::{check_choice, check_condition, check_topics, DataError, TreeProblem};
use crate::dialogue::{Action, Choice, Condition, Node, TopicPlace};
use crate::faction::{FactionId, RoleId};
use crate::knowledge::Knowledge;
use crate::quest::{
    minutes_at, parse_quest_file, QuestDef, QuestDialogue, Start, Trigger, Who, BACK,
};
use crate::world::World;

/// Reads every `*.ron` file in `dir` as a quest file: the file name without
/// `.ron` and the text, sorted by name. A missing folder gives none.
pub fn read_quests_dir(dir: &Path) -> std::io::Result<Vec<(String, String)>> {
    crate::data::read_people_dir(dir)
}

/// Parses the quest files, checks them against `world`, and gives the
/// world its quests. Quests that run from the start are started; their
/// events are returned. The world must have no quests yet.
pub fn load_quests(world: &mut World, files: &[(String, String)]) -> Result<Vec<Event>, DataError> {
    let mut quests: Vec<QuestDef> = Vec::new();
    for (file, text) in files {
        let quest = parse_quest_file(text).map_err(|problem| DataError::QuestFile {
            file: file.clone(),
            problem,
        })?;
        if &quest.key != file {
            return Err(DataError::QuestFile {
                file: file.clone(),
                problem: format!(
                    "it holds the quest \"{}\"; the file must be named \"{}.ron\"",
                    quest.key, quest.key
                ),
            });
        }
        quests.push(quest);
    }
    for quest in &quests {
        if let Some(problem) = quest_problems(world, quest, &quests).into_iter().next() {
            return Err(DataError::QuestFile {
                file: quest.key.clone(),
                problem,
            });
        }
    }
    world.quests = quests;
    if let Some((person, problem)) = people_quest_problems(world).into_iter().next() {
        return Err(DataError::BadTree {
            person,
            problem: TreeProblem::BadKnowledge(problem),
        });
    }
    Ok(world.start_quests_at_start())
}

/// Problems in what the people's own trees and topics say about quests:
/// unknown quests, stages and topics. One (person key, problem) each.
pub fn people_quest_problems(world: &World) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for person in &world.people {
        let mut refs = Refs::new(world, &world.quests);
        if let Some(tree) = &person.tree {
            for entry in &tree.entries {
                refs.condition(&entry.when);
            }
            for node in &tree.nodes {
                for choice in &node.choices {
                    refs.choice(choice);
                }
            }
        }
        for topic in &person.topics {
            refs.choice(&topic.choice);
        }
        out.extend(refs.problems.into_iter().map(|p| (person.key.clone(), p)));
    }
    out
}

/// What `talk` names that `world` does not have.
pub(crate) fn talk_references(world: &World, talk: &crate::talks::Talk) -> Vec<String> {
    let mut refs = Refs::new(world, &world.quests);
    refs.condition(&talk.when);
    for choice in talk.nodes.iter().flat_map(|node| &node.choices) {
        refs.choice(choice);
    }
    refs.problems
}

fn good_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// Every hard problem with `quest` in `world`, where `all` is every quest
/// (for references between quests). Empty when the quest is sound.
pub fn quest_problems(world: &World, quest: &QuestDef, all: &[QuestDef]) -> Vec<String> {
    let mut out = Vec::new();
    let factions: Vec<FactionId> = world.factions.iter().map(|f| f.id.clone()).collect();
    let all_sites: Vec<String> = world
        .places
        .iter()
        .flat_map(|p| p.sites.iter().map(|s| s.key.clone()))
        .collect();
    if !good_key(&quest.key) {
        out.push(format!(
            "the key \"{}\" must be lowercase letters, digits, - and _",
            quest.key
        ));
    }
    if quest.name.trim().is_empty() {
        out.push("the quest has no name".into());
    }
    if all.iter().filter(|q| q.key == quest.key).count() > 1 {
        out.push(format!("two quests share the key \"{}\"", quest.key));
    }
    let mut refs = Refs::new(world, all);
    refs.quest = Some(quest);
    match &quest.kind {
        crate::quest::QuestKind::Faction(f) => refs.faction(f),
        crate::quest::QuestKind::Follower(p) => refs.person(p),
        crate::quest::QuestKind::Between(one, other) => {
            refs.person(one);
            refs.person(other);
        }
        crate::quest::QuestKind::Region(r) => {
            if world.region(r).is_none() {
                refs.problems
                    .push(format!("there is no region \"{}\"", r.key()));
            }
        }
        crate::quest::QuestKind::Main | crate::quest::QuestKind::Side => {}
    }
    if quest.stages.is_empty() {
        out.push("the quest has no stages".into());
    }
    if quest.stage(&quest.first).is_none() {
        out.push(format!(
            "the first stage \"{}\" is not a stage",
            quest.first
        ));
    }
    if let Start::On(trigger) = &quest.start {
        if matches!(
            trigger,
            Trigger::ObjectivesDone | Trigger::StageAge { .. } | Trigger::QuestAge { .. }
        ) {
            out.push(format!(
                "the start trigger \"{}\" needs a running quest",
                trigger.name()
            ));
        }
        refs.trigger(trigger);
    }
    let check = |problem: Result<(), TreeProblem>, out: &mut Vec<String>, at: &str| {
        if let Err(problem) = problem {
            out.push(format!("{at}: {problem}"));
        }
    };
    for (i, stage) in quest.stages.iter().enumerate() {
        let at = format!("stage \"{}\"", stage.key);
        if stage.key.trim().is_empty() {
            out.push(format!("stage {} has no key", i + 1));
        }
        if quest.stages[..i].iter().any(|s| s.key == stage.key) {
            out.push(format!("two stages share the key \"{}\"", stage.key));
        }
        if stage.ending.is_some() && !stage.exits.is_empty() {
            out.push(format!("{at} is an ending but has exits"));
        }
        for action in &stage.on_enter {
            check(
                crate::data::check_unasked_action(action, &factions),
                &mut out,
                &at,
            );
            refs.action(action);
        }
        for topic in &stage.topics {
            let found = quest
                .dialogue_for(&topic.person)
                .and_then(|d| d.topic(&topic.topic));
            if found.is_none() {
                out.push(format!(
                    "{at} attaches the topic \"{}\" to \"{}\", which the quest's dialogue does not have",
                    topic.topic, topic.person
                ));
            }
        }
        for (i, person) in stage.needs.iter().chain(&stage.without).enumerate() {
            refs.person(person);
            let mut rest = stage.needs.iter().chain(&stage.without).skip(i + 1);
            if rest.any(|other| other == person) {
                out.push(format!(
                    "{at} lists \"{person}\" twice in needs and without"
                ));
            }
        }
        for (i, deed) in stage.evening.iter().enumerate() {
            let at = format!("{at}, evening \"{}\"", deed.key);
            let words = [&deed.key, &deed.label, &deed.says];
            if words.iter().any(|text| text.trim().is_empty()) {
                out.push(format!("{at}: its key, label or words are blank"));
            }
            if stage.evening[..i].iter().any(|d| d.key == deed.key) {
                out.push(format!("{at}: two share this key"));
            }
            check(
                check_condition(&deed.when, &all_sites, &factions),
                &mut out,
                &at,
            );
            refs.condition(&deed.when);
        }
        let mut objective_keys: BTreeSet<&str> = BTreeSet::new();
        for objective in &stage.objectives {
            let at = format!("{at}, objective \"{}\"", objective.key);
            if objective.key.trim().is_empty() {
                out.push(format!("{at}: an objective has no key"));
            }
            if !objective_keys.insert(&objective.key) {
                out.push(format!("{at}: two objectives share this key"));
            }
            if objective.trigger == Trigger::ObjectivesDone {
                out.push(format!("{at}: an objective cannot wait for the objectives"));
            }
            check(
                check_condition(&objective.when, &all_sites, &factions),
                &mut out,
                &at,
            );
            refs.trigger(&objective.trigger);
            refs.condition(&objective.when);
            for action in &objective.actions {
                check(
                    crate::data::check_unasked_action(action, &factions),
                    &mut out,
                    &at,
                );
                refs.action(action);
            }
        }
        for (n, exit) in stage.exits.iter().enumerate() {
            let at = format!("{at}, exit {}", n + 1);
            if quest.stage(&exit.to).is_none() {
                out.push(format!(
                    "{at} leads to \"{}\", which is not a stage",
                    exit.to
                ));
            }
            if exit.trigger == Trigger::ObjectivesDone && stage.objectives.is_empty() {
                out.push(format!("{at} waits for objectives, but the stage has none"));
            }
            check(
                check_condition(&exit.when, &all_sites, &factions),
                &mut out,
                &at,
            );
            refs.trigger(&exit.trigger);
            refs.condition(&exit.when);
            for action in &exit.actions {
                check(
                    crate::data::check_unasked_action(action, &factions),
                    &mut out,
                    &at,
                );
                refs.action(action);
            }
        }
    }
    let mut people: BTreeSet<&str> = BTreeSet::new();
    for dialogue in &quest.dialogue {
        let at = format!("the dialogue for \"{}\"", dialogue.person);
        if !people.insert(&dialogue.person) {
            out.push(format!("{at} is written twice"));
        }
        refs.person(&dialogue.person);
        let sites: Vec<String> = world
            .person_by_key(&dialogue.person)
            .and_then(|id| world.person(id))
            .and_then(|p| world.place(p.at))
            .map(|place| place.sites.iter().map(|s| s.key.clone()).collect())
            .unwrap_or_default();
        check(
            check_topics(&dialogue.topics, &dialogue.nodes, &sites, &factions),
            &mut out,
            &at,
        );
        for topic in &dialogue.topics {
            if let Some(next) = &topic.choice.next {
                if next.contains('/') {
                    out.push(format!(
                        "{at}: the topic \"{}\" leads to \"{next}\"; name a node of this dialogue",
                        topic.key
                    ));
                }
            }
            if topic.at == TopicPlace::Opening && topic.choice.next.as_deref() == Some(BACK) {
                out.push(format!(
                    "{at}: the opening topic \"{}\" cannot lead back, as there is no hub yet",
                    topic.key
                ));
            }
            if topic.at == TopicPlace::Opening && topic.choice.next.is_none() {
                out.push(format!(
                    "{at}: the opening topic \"{}\" must lead to a node",
                    topic.key
                ));
            }
            if topic.while_flag.is_some() {
                out.push(format!(
                    "{at}: the topic \"{}\" is bound to a flag; a quest's topics follow its stages",
                    topic.key
                ));
            }
            refs.choice(&topic.choice);
        }
        for (i, node) in dialogue.nodes.iter().enumerate() {
            check(crate::data::check_speaker(node), &mut out, &at);
            if dialogue.nodes[..i].iter().any(|n| n.key == node.key) {
                out.push(format!("{at}: two nodes share the key \"{}\"", node.key));
            }
            if node.key.contains('/') || node.key == BACK || node.key.trim().is_empty() {
                out.push(format!(
                    "{at}: the node key \"{}\" is not allowed",
                    node.key
                ));
            }
            for choice in &node.choices {
                check(check_choice(choice, &sites, &factions), &mut out, &at);
                if let Some(next) = &choice.next {
                    if next != BACK && !dialogue.nodes.iter().any(|n| &n.key == next) {
                        out.push(format!(
                            "{at}: a choice at \"{}\" leads to \"{next}\", which is not a node here",
                            node.key
                        ));
                    }
                }
                refs.choice(choice);
            }
        }
    }
    out.extend(refs.problems);
    out
}

/// What is allowed in a quest but is probably a mistake: stages that cannot
/// be reached, stages with no way out, dates already past at the start.
pub fn quest_warnings(world: &World, quest: &QuestDef) -> Vec<String> {
    let mut out = Vec::new();
    for key in quest.unreachable_stages() {
        out.push(format!("no exit leads to the stage \"{key}\""));
    }
    for stage in quest.stages.iter().filter(|s| s.ending.is_none()) {
        for person in stage.names() {
            if !stage
                .needs
                .iter()
                .chain(&stage.without)
                .any(|p| p == person)
            {
                out.push(format!(
                    "the stage \"{}\" does not say whether it can go on when \"{person}\" is \
                     dead: list them in needs or in without",
                    stage.key
                ));
            }
        }
        if !stage.exits.is_empty() && !goes_on_without(quest, stage) {
            out.push(format!(
                "the stage \"{}\" has no way out once everyone in its without is dead",
                stage.key
            ));
        }
    }
    for stage in &quest.stages {
        if stage.ending.is_none() && stage.exits.is_empty() {
            out.push(format!(
                "the stage \"{}\" is a dead end: it has no exits and is not an ending",
                stage.key
            ));
        }
        let all_manual =
            !stage.exits.is_empty() && stage.exits.iter().all(|e| e.trigger == Trigger::Manual);
        if all_manual {
            out.push(format!(
                "every exit of the stage \"{}\" is manual; only an action moves it on",
                stage.key
            ));
        }
        for exit in &stage.exits {
            if let Trigger::Date { date, hour } = &exit.trigger {
                if minutes_at(*date, *hour) <= world.absolute_minute() {
                    out.push(format!(
                        "the stage \"{}\" waits for a date that has passed at the start",
                        stage.key
                    ));
                }
            }
        }
    }
    let added: Vec<&str> = quest_actions(quest)
        .filter_map(|action| match action {
            Action::AddTopic { topic, .. } => Some(topic.as_str()),
            _ => None,
        })
        .collect();
    for dialogue in &quest.dialogue {
        for topic in &dialogue.topics {
            let attached = quest.stages.iter().any(|s| {
                s.topics
                    .iter()
                    .any(|t| t.person == dialogue.person && t.topic == topic.key)
            });
            let id = format!("{}/{}", quest.key, topic.key);
            if !attached && !added.contains(&id.as_str()) {
                out.push(format!(
                    "the topic \"{}\" for {} is never attached: no stage lists it and no \
                     action of this quest adds it",
                    topic.key, dialogue.person
                ));
            }
        }
    }
    if let Start::On(trigger) = &quest.start {
        let state_only = matches!(
            trigger,
            Trigger::AtPlace(_)
                | Trigger::ReachedSpot { .. }
                | Trigger::Has { .. }
                | Trigger::When(_)
                | Trigger::Date { .. }
        );
        if state_only && world.clone().quest_start_holds(trigger) {
            out.push("the start trigger holds at the start of the game; use AtStart".into());
        }
    }
    out
}

/// Whether some exit of `stage` can still fire when everyone in its
/// `without` is dead: a signal needs somebody left who can send it.
fn goes_on_without(quest: &QuestDef, stage: &crate::quest::Stage) -> bool {
    let gone = |person: &str| stage.without.iter().any(|w| w == person);
    stage.exits.iter().any(|exit| {
        let mut names = BTreeSet::new();
        exit.trigger.names(&mut names);
        exit.when.names(&mut names);
        if names.into_iter().any(gone) {
            return false;
        }
        let Trigger::Signal(name) = &exit.trigger else {
            return true;
        };
        let mut senders = quest
            .dialogue
            .iter()
            .filter(|d| {
                dialogue_actions(d).any(|action| {
                    matches!(action, Action::Signal { quest: q, name: n }
                        if q == &quest.key && n == name)
                })
            })
            .peekable();
        senders.peek().is_none() || senders.any(|d| !gone(&d.person))
    })
}

/// Every action in what the quest adds to one person's conversation.
fn dialogue_actions(dialogue: &QuestDialogue) -> impl Iterator<Item = &Action> {
    dialogue
        .topics
        .iter()
        .flat_map(|t| &t.choice.actions)
        .chain(
            dialogue
                .nodes
                .iter()
                .flat_map(|n| n.choices.iter().flat_map(|c| &c.actions)),
        )
}

/// Every action the quest can run: on entering stages, on exits and
/// objectives, and in its dialogue.
fn quest_actions(quest: &QuestDef) -> impl Iterator<Item = &Action> {
    let stages = quest.stages.iter().flat_map(|stage| {
        stage
            .on_enter
            .iter()
            .chain(stage.exits.iter().flat_map(|e| &e.actions))
            .chain(stage.objectives.iter().flat_map(|o| &o.actions))
    });
    stages.chain(quest.dialogue.iter().flat_map(dialogue_actions))
}

impl World {
    /// Whether a state trigger holds now, for a quest's start.
    fn quest_start_holds(&self, trigger: &Trigger) -> bool {
        match trigger {
            Trigger::AtPlace(place) => self.place(self.party_at).is_some_and(|p| &p.key == place),
            Trigger::ReachedSpot { at, cells } => self.near_spot(*at, *cells),
            Trigger::Has { item, count } => self.player_holds(item) >= *count,
            Trigger::When(condition) => condition.holds_for(self, None),
            Trigger::Date { date, hour } => self.absolute_minute() >= minutes_at(*date, *hour),
            _ => false,
        }
    }
}

/// Walks triggers, conditions and actions and collects every reference to
/// something the world or the quests do not have.
struct Refs<'a> {
    world: &'a World,
    all: &'a [QuestDef],
    /// The quest being checked, for its own signals and nodes.
    quest: Option<&'a QuestDef>,
    problems: Vec<String>,
}

impl<'a> Refs<'a> {
    fn new(world: &'a World, all: &'a [QuestDef]) -> Refs<'a> {
        Refs {
            world,
            all,
            quest: None,
            problems: Vec::new(),
        }
    }

    fn find_quest(&self, key: &str) -> Option<&'a QuestDef> {
        self.all.iter().find(|q| q.key == key)
    }

    fn quest_key(&mut self, key: &str) {
        if self.find_quest(key).is_none() {
            self.problems.push(format!("there is no quest \"{key}\""));
        }
    }

    fn stage(&mut self, quest: &str, stage: &str) {
        match self.find_quest(quest) {
            None => self.problems.push(format!("there is no quest \"{quest}\"")),
            Some(q) if q.stage(stage).is_none() => self
                .problems
                .push(format!("the quest \"{quest}\" has no stage \"{stage}\"")),
            Some(_) => {}
        }
    }

    fn person(&mut self, key: &str) {
        if self.world.person_by_key(key).is_none() {
            self.problems.push(format!("there is no person \"{key}\""));
        }
    }

    fn place(&mut self, key: &str) {
        if !self.world.places.iter().any(|p| p.key == key) {
            self.problems.push(format!("there is no place \"{key}\""));
        }
    }

    fn faction(&mut self, faction: &FactionId) {
        if self.world.faction(faction).is_none() {
            self.problems
                .push(format!("there is no faction \"{}\"", faction.key()));
        }
    }

    fn role(&mut self, faction: &FactionId, role: &RoleId) {
        match self.world.faction(faction) {
            None => self.faction(faction),
            Some(f) if f.role(role).is_none() => self.problems.push(format!(
                "the faction \"{}\" has no role \"{}\"",
                faction.key(),
                role.key()
            )),
            Some(_) => {}
        }
    }

    fn who(&mut self, who: &Who) {
        match who {
            Who::Person(key) => self.person(key),
            Who::MemberOf(faction) => self.faction(faction),
            Who::Role { faction, role } => self.role(faction, role),
            Who::Any => {}
        }
    }

    fn blank(&mut self, text: &str, what: &str) {
        if text.trim().is_empty() {
            self.problems.push(format!("{what} is blank"));
        }
    }

    fn trigger(&mut self, trigger: &Trigger) {
        match trigger {
            Trigger::Signal(name) => self.blank(name, "a signal's name"),
            Trigger::ReachedNode { person, node } => {
                self.person(person);
                self.node(person, node);
            }
            Trigger::TalkedTo(person) | Trigger::Recruited(person) | Trigger::Dismissed(person) => {
                self.person(person)
            }
            Trigger::EnteredPlace(place) | Trigger::AtPlace(place) => self.place(place),
            Trigger::EnteredSite { place, site } => {
                match self.world.places.iter().find(|p| &p.key == place) {
                    None => self.place(place),
                    Some(p) if !p.sites.iter().any(|s| &s.key == site) => self
                        .problems
                        .push(format!("the place \"{place}\" has no site \"{site}\"")),
                    Some(_) => {}
                }
            }
            Trigger::EnteredRegion(region) => {
                if self.world.region(region).is_none() {
                    self.problems
                        .push(format!("there is no region \"{}\"", region.key()));
                }
            }
            Trigger::Killed { who, .. } | Trigger::Attacked { who, .. } => self.who(who),
            Trigger::ReachedSpot { at, .. } => {
                if !crate::space::on_the_map(at.cell().map_cell()) {
                    self.problems.push("a spot to reach is off the map".into());
                }
            }
            Trigger::Has { item, .. } | Trigger::Acquired(item) => {
                self.blank(item, "an item's name")
            }
            Trigger::HandedOver { item, to } => {
                self.blank(item, "an item's name");
                if let Some(to) = to {
                    self.person(to);
                }
            }
            Trigger::Date { hour, .. } => {
                if *hour >= crate::calendar::HOURS_PER_DAY {
                    self.problems
                        .push(format!("the hour {hour} is not from 0 to 23"));
                }
            }
            Trigger::JoinedFaction(f) | Trigger::LeftFaction(f) | Trigger::Pardoned(f) => {
                self.faction(f)
            }
            Trigger::GainedRole { faction, role } => self.role(faction, role),
            Trigger::CrimeRecorded { kind, by } => {
                if let Some(kind) = kind {
                    if !self.world.crime_kinds.iter().any(|k| &k.key == kind) {
                        self.problems
                            .push(format!("there is no crime kind \"{kind}\""));
                    }
                }
                if let Some(by) = by {
                    self.faction(by);
                }
            }
            Trigger::FlagSet(flag) | Trigger::FlagCleared(flag) => self.blank(flag, "a flag"),
            Trigger::QuestStage { quest, stage } => self.stage(quest, stage),
            Trigger::QuestEnded { quest, .. } => self.quest_key(quest),
            Trigger::When(condition) => self.condition(condition),
            Trigger::FormedFaction(_)
            | Trigger::StageAge { .. }
            | Trigger::QuestAge { .. }
            | Trigger::ObjectivesDone
            | Trigger::Manual => {}
        }
    }

    /// A node of the person's tree, or `quest/node` of a quest's dialogue
    /// for them.
    fn node(&mut self, person: &str, node: &str) {
        let found = match node.split_once('/') {
            Some((quest, key)) => self
                .find_quest(quest)
                .and_then(|q| q.dialogue_for(person))
                .is_some_and(|d| d.node(key).is_some()),
            None => self
                .world
                .person_by_key(person)
                .and_then(|id| self.world.tree_of(id))
                .is_some_and(|t| t.node(node).is_some()),
        };
        if !found {
            self.problems
                .push(format!("\"{person}\" has no dialogue node \"{node}\""));
        }
    }

    fn choice(&mut self, choice: &Choice) {
        self.condition(&choice.when);
        for action in &choice.actions {
            self.action(action);
        }
    }

    fn condition(&mut self, condition: &Condition) {
        match condition {
            Condition::All(inner) | Condition::Any(inner) => {
                for c in inner {
                    self.condition(c);
                }
            }
            Condition::Not(inner) => self.condition(inner),
            Condition::QuestAt { quest, stage } | Condition::QuestVisited { quest, stage } => {
                self.stage(quest, stage)
            }
            Condition::QuestRunning(quest) | Condition::QuestEnded { quest, .. } => {
                self.quest_key(quest)
            }
            Condition::ObjectiveDone { quest, objective } => match self.find_quest(quest) {
                None => self.quest_key(quest),
                Some(q) => {
                    let found = q
                        .stages
                        .iter()
                        .any(|s| s.objectives.iter().any(|o| &o.key == objective));
                    if !found {
                        self.problems.push(format!(
                            "the quest \"{quest}\" has no objective \"{objective}\""
                        ));
                    }
                }
            },
            Condition::PersonDead(person) | Condition::Interpreted { by: Some(person) } => {
                self.person(person)
            }
            Condition::About { person, cond } => {
                self.person(person);
                self.condition(cond);
            }
            Condition::TalkTold(key) => {
                if self.world.talks().talk(key).is_none() {
                    self.problems.push(format!("there is no talk \"{key}\""));
                }
            }
            Condition::Camp(setting) => {
                if let Some(place) = setting.place() {
                    self.place(place);
                }
            }
            _ => {}
        }
    }

    fn action(&mut self, action: &Action) {
        match action {
            Action::StartQuest(quest) | Action::RevealQuest(quest) | Action::FailQuest(quest) => {
                self.quest_key(quest)
            }
            Action::SetQuestStage { quest, stage } => self.stage(quest, stage),
            Action::Signal { quest, .. } => self.quest_key(quest),
            Action::AddTopic { person, topic } | Action::RemoveTopic { person, topic } => {
                if let Some(person) = person {
                    self.person(person);
                }
                // A topic of a quest is `quest/key`; check it when the
                // person is named.
                if let (Some(person), Some((quest, key))) = (person, topic.split_once('/')) {
                    let found = self
                        .find_quest(quest)
                        .and_then(|q| q.dialogue_for(person))
                        .is_some_and(|d| d.topic(key).is_some());
                    if !found {
                        self.problems.push(format!(
                            "\"{person}\" has no topic \"{topic}\" in the quest \"{quest}\""
                        ));
                    }
                }
            }
            Action::Reveal(Knowledge::Mark(mark)) => {
                if !crate::space::on_the_map(mark.at.cell().map_cell()) {
                    self.problems
                        .push(format!("the mark \"{}\" is off the map", mark.key));
                }
            }
            Action::StartTale {
                at: Some(place), ..
            } => self.place(place),
            Action::SetReason { person, reason } => {
                if let Some(person) = person {
                    self.person(person);
                }
                if let crate::staying::Reason::OwnRoad { to } = reason {
                    self.place(to);
                }
            }
            Action::GoOnAlone {
                person: Some(person),
            }
            | Action::GoHome {
                person: Some(person),
            } => self.person(person),
            Action::JoinFaction {
                faction,
                role: Some(role),
            } => self.role(faction, role),
            _ => {}
        }
    }
}

/// The nodes of a quest's dialogue for a person, for the editor.
pub fn quest_nodes<'a>(quest: &'a QuestDef, person: &str) -> &'a [Node] {
    quest.dialogue_for(person).map_or(&[][..], |d| &d.nodes[..])
}
