//! The logic of Quests mode, without a screen: reading and writing quest
//! files, making and renaming stages, laying out the branch graph, checking
//! a quest against the world, and the test bench's sandbox.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use varif_core::{
    load_quests, load_world_with, parse_quest_file, quest_file_text, quest_problems,
    quest_warnings, stand_before, Choice, Command, Condition, Event, Node, Outcome, QuestDef,
    QuestDialogue, QuestKind, Stage, Start, Topic, TopicPlace, Transition, Trigger, World, BACK,
};

/// The folder quest files live in, beside the people folder.
pub fn quests_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("quests")
}

/// Where the quest with `key` is saved.
pub fn quest_path(data_dir: &Path, key: &str) -> PathBuf {
    quests_dir(data_dir).join(format!("{key}.ron"))
}

/// What is wrong with a key for a file name, if anything.
pub fn key_problem(key: &str) -> Option<String> {
    let good = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    (!good).then(|| format!("\"{key}\" must be lowercase letters, digits, - and _"))
}

/// Quest files that do not parse, as (file stem, error).
pub type Broken = Vec<(String, String)>;

/// Reads `data/quests/`: the quests that parse, and the files that do not.
/// A missing folder gives neither.
pub fn read_quests(data_dir: &Path) -> io::Result<(Vec<QuestDef>, Broken)> {
    let files = varif_core::read_quests_dir(&quests_dir(data_dir))?;
    let mut quests = Vec::new();
    let mut broken = Vec::new();
    for (stem, text) in files {
        match parse_quest_file(&text) {
            Ok(quest) => quests.push(quest),
            Err(error) => broken.push((stem, error)),
        }
    }
    Ok((quests, broken))
}

/// Writes the quest to `data/quests/<key>.ron` and returns the path.
pub fn write_quest(data_dir: &Path, quest: &QuestDef) -> io::Result<PathBuf> {
    if let Some(message) = key_problem(&quest.key) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, message));
    }
    fs::create_dir_all(quests_dir(data_dir))?;
    let path = quest_path(data_dir, &quest.key);
    fs::write(&path, quest_file_text(quest))?;
    Ok(path)
}

/// Removes `data/quests/<key>.ron`. False when there was none.
pub fn delete_quest(data_dir: &Path, key: &str) -> io::Result<bool> {
    if let Some(message) = key_problem(key) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, message));
    }
    match fs::remove_file(quest_path(data_dir, key)) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// `base` if no key in `taken` has it, otherwise `base-2`, `base-3`...
pub fn unique(base: &str, taken: &[&str]) -> String {
    if !taken.contains(&base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|key| !taken.contains(&key.as_str()))
        .expect("some number is free")
}

/// A new quest: a start stage whose one exit waits for an action, and a
/// successful ending.
pub fn new_quest(key: &str, kind: QuestKind) -> QuestDef {
    let mut start = Stage::new("start");
    start.exits.push(Transition {
        trigger: Trigger::Manual,
        when: Condition::Always,
        actions: Vec::new(),
        to: "done".into(),
    });
    let mut done = Stage::new("done");
    done.ending = Some(Outcome::Succeeded);
    QuestDef {
        key: key.to_string(),
        name: "New quest".into(),
        kind,
        summary: String::new(),
        notes: String::new(),
        start: Start::Manual,
        first: "start".into(),
        stages: vec![start, done],
        dialogue: Vec::new(),
        hidden: false,
        rules: Default::default(),
        layout: BTreeMap::new(),
    }
}

fn stage_keys(quest: &QuestDef) -> Vec<&str> {
    quest.stages.iter().map(|s| s.key.as_str()).collect()
}

/// Adds a stage with a fresh key and returns the key.
pub fn add_stage(quest: &mut QuestDef, base: &str) -> String {
    let key = unique(base, &stage_keys(quest));
    quest.stages.push(Stage::new(key.clone()));
    key
}

/// Renames a stage and every reference to it inside the quest: `first`,
/// exits, the graph layout, and the quest's own stage triggers, conditions
/// and actions. Refused for a blank or taken key.
pub fn rename_stage(quest: &mut QuestDef, old: &str, new: &str) -> Result<(), String> {
    let new = new.trim();
    if new.is_empty() {
        return Err("a stage needs a key".into());
    }
    if old == new {
        return Ok(());
    }
    if quest.stage(new).is_some() {
        return Err(format!("there is already a stage \"{new}\""));
    }
    let own = quest.key.clone();
    let Some(stage) = quest.stages.iter_mut().find(|s| s.key == old) else {
        return Err(format!("there is no stage \"{old}\""));
    };
    stage.key = new.to_string();
    if quest.first == old {
        quest.first = new.to_string();
    }
    if let Some(at) = quest.layout.remove(old) {
        quest.layout.insert(new.to_string(), at);
    }
    let fix = |key: &mut String| {
        if key == old {
            *key = new.to_string();
        }
    };
    for stage in &mut quest.stages {
        for exit in &mut stage.exits {
            fix(&mut exit.to);
            own_trigger(&mut exit.trigger, &own, &fix);
            own_condition(&mut exit.when, &own, &fix);
            own_actions(&mut exit.actions, &own, &fix);
        }
        for objective in &mut stage.objectives {
            own_trigger(&mut objective.trigger, &own, &fix);
            own_condition(&mut objective.when, &own, &fix);
            own_actions(&mut objective.actions, &own, &fix);
        }
        own_actions(&mut stage.on_enter, &own, &fix);
    }
    for dialogue in &mut quest.dialogue {
        let choices = dialogue
            .topics
            .iter_mut()
            .map(|t| &mut t.choice)
            .chain(dialogue.nodes.iter_mut().flat_map(|n| n.choices.iter_mut()));
        for choice in choices {
            own_condition(&mut choice.when, &own, &fix);
            own_actions(&mut choice.actions, &own, &fix);
        }
    }
    Ok(())
}

fn own_trigger(trigger: &mut Trigger, own: &str, fix: &impl Fn(&mut String)) {
    match trigger {
        Trigger::QuestStage { quest, stage } if quest == own => fix(stage),
        Trigger::When(condition) => own_condition(condition, own, fix),
        _ => {}
    }
}

fn own_condition(condition: &mut Condition, own: &str, fix: &impl Fn(&mut String)) {
    match condition {
        Condition::All(inner) | Condition::Any(inner) => {
            for c in inner {
                own_condition(c, own, fix);
            }
        }
        Condition::Not(inner) => own_condition(inner, own, fix),
        Condition::About { cond, .. } => own_condition(cond, own, fix),
        Condition::QuestAt { quest, stage } | Condition::QuestVisited { quest, stage }
            if quest == own =>
        {
            fix(stage)
        }
        _ => {}
    }
}

fn own_actions(actions: &mut [varif_core::Action], own: &str, fix: &impl Fn(&mut String)) {
    for action in actions {
        if let varif_core::Action::SetQuestStage { quest, stage } = action {
            if quest == own {
                fix(stage);
            }
        }
    }
}

/// Points the quest's references to itself at its new key: actions,
/// conditions and triggers that name the quest, and `quest/...` node and
/// topic ids. Other quests that name it are not changed.
pub fn rekey_self(quest: &mut QuestDef, old: &str) {
    let new = quest.key.clone();
    if old == new {
        return;
    }
    let fix = |key: &mut String| {
        if key == old {
            *key = new.clone();
        } else if let Some(rest) = key.strip_prefix(&format!("{old}/")) {
            *key = format!("{new}/{rest}");
        }
    };
    let triggers = |trigger: &mut Trigger| match trigger {
        Trigger::QuestStage { quest, .. } | Trigger::QuestEnded { quest, .. } => fix(quest),
        Trigger::ReachedNode { node, .. } => fix(node),
        Trigger::When(condition) => rekey_condition(condition, &fix),
        _ => {}
    };
    if let Start::On(trigger) = &mut quest.start {
        triggers(trigger);
    }
    for stage in &mut quest.stages {
        rekey_actions(&mut stage.on_enter, &fix);
        for exit in &mut stage.exits {
            triggers(&mut exit.trigger);
            rekey_condition(&mut exit.when, &fix);
            rekey_actions(&mut exit.actions, &fix);
        }
        for objective in &mut stage.objectives {
            triggers(&mut objective.trigger);
            rekey_condition(&mut objective.when, &fix);
            rekey_actions(&mut objective.actions, &fix);
        }
    }
    for dialogue in &mut quest.dialogue {
        let choices = dialogue
            .topics
            .iter_mut()
            .map(|t| &mut t.choice)
            .chain(dialogue.nodes.iter_mut().flat_map(|n| n.choices.iter_mut()));
        for choice in choices {
            rekey_condition(&mut choice.when, &fix);
            rekey_actions(&mut choice.actions, &fix);
        }
    }
}

fn rekey_condition(condition: &mut Condition, fix: &impl Fn(&mut String)) {
    match condition {
        Condition::All(inner) | Condition::Any(inner) => {
            for c in inner {
                rekey_condition(c, fix);
            }
        }
        Condition::Not(inner) => rekey_condition(inner, fix),
        Condition::About { cond, .. } => rekey_condition(cond, fix),
        Condition::QuestAt { quest, .. }
        | Condition::QuestVisited { quest, .. }
        | Condition::QuestRunning(quest)
        | Condition::QuestEnded { quest, .. }
        | Condition::ObjectiveDone { quest, .. }
        | Condition::HasTopic(quest) => fix(quest),
        _ => {}
    }
}

fn rekey_actions(actions: &mut [varif_core::Action], fix: &impl Fn(&mut String)) {
    use varif_core::Action;
    for action in actions {
        match action {
            Action::StartQuest(quest)
            | Action::RevealQuest(quest)
            | Action::FailQuest(quest)
            | Action::SetQuestStage { quest, .. }
            | Action::Signal { quest, .. }
            | Action::AddTopic { topic: quest, .. }
            | Action::RemoveTopic { topic: quest, .. } => fix(quest),
            _ => {}
        }
    }
}

/// Deletes a stage and every exit that led to it. Returns how many exits
/// went. Refused for the first stage.
pub fn delete_stage(quest: &mut QuestDef, key: &str) -> Result<usize, String> {
    if quest.first == key {
        return Err("the first stage cannot be deleted; make another first".into());
    }
    let before = quest.stages.len();
    quest.stages.retain(|s| s.key != key);
    if quest.stages.len() == before {
        return Err(format!("there is no stage \"{key}\""));
    }
    quest.layout.remove(key);
    let mut removed = 0;
    for stage in &mut quest.stages {
        let n = stage.exits.len();
        stage.exits.retain(|e| e.to != key);
        removed += n - stage.exits.len();
    }
    Ok(removed)
}

/// A new exit from the stage at `from` to the stage `to`, waiting for an
/// action until a trigger is chosen.
#[cfg(test)]
fn add_exit(quest: &mut QuestDef, from: usize, to: &str) {
    if let Some(stage) = quest.stages.get_mut(from) {
        stage.ending = None;
        stage.exits.push(Transition {
            trigger: Trigger::Manual,
            when: Condition::Always,
            actions: Vec::new(),
            to: to.to_string(),
        });
    }
}

/// Moves item `index` of `list` by `by` places, if it stays in the list.
pub fn move_in<T>(list: &mut [T], index: usize, by: isize) -> bool {
    let to = index as isize + by;
    if to < 0 || to as usize >= list.len() || index >= list.len() {
        return false;
    }
    list.swap(index, to as usize);
    true
}

/// Width and height of a stage box in the graph, and the gaps between them.
pub const BOX_W: f32 = 150.0;
pub const BOX_H: f32 = 44.0;
const GAP_X: f32 = 70.0;
const GAP_Y: f32 = 26.0;

/// Where the graph draws each stage: the saved position, or else a column
/// by distance from the first stage (unreached stages in a last column) and
/// a row by order within the column.
pub fn graph_positions(quest: &QuestDef) -> BTreeMap<String, (f32, f32)> {
    let mut depth: BTreeMap<&str, usize> = BTreeMap::new();
    let mut queue = std::collections::VecDeque::new();
    if quest.stage(&quest.first).is_some() {
        depth.insert(&quest.first, 0);
        queue.push_back(quest.first.as_str());
    }
    while let Some(key) = queue.pop_front() {
        let d = depth[key];
        if let Some(stage) = quest.stage(key) {
            for exit in &stage.exits {
                if quest.stage(&exit.to).is_some() && !depth.contains_key(exit.to.as_str()) {
                    depth.insert(&exit.to, d + 1);
                    queue.push_back(&exit.to);
                }
            }
        }
    }
    let last = depth.values().copied().max().map_or(0, |d| d + 1);
    let mut rows: BTreeMap<usize, usize> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for stage in &quest.stages {
        let column = depth.get(stage.key.as_str()).copied().unwrap_or(last);
        let row = rows.entry(column).or_insert(0);
        let at = (
            column as f32 * (BOX_W + GAP_X),
            *row as f32 * (BOX_H + GAP_Y),
        );
        *row += 1;
        let at = quest
            .layout
            .get(&stage.key)
            .map(|(x, y)| (*x as f32, *y as f32))
            .unwrap_or(at);
        out.insert(stage.key.clone(), at);
    }
    out
}

/// The errors and warnings of the quest at `index` of `quests`, checked
/// against the world the data and the people files make, with all of
/// `quests` loaded beside it.
pub fn check(
    main: &str,
    factions: Option<&str>,
    people: &[(String, String)],
    quests: &[QuestDef],
    index: usize,
) -> (Vec<String>, Vec<String>) {
    let world = match load_world_with(main, factions, people) {
        Ok(world) => world,
        Err(error) => {
            return (
                vec![format!("the world does not load: {error}")],
                Vec::new(),
            )
        }
    };
    let quest = &quests[index];
    let errors = quest_problems(&world, quest, quests);
    let mut warnings = quest_warnings(&world, quest);
    if let Some(problem) = key_problem(&quest.key) {
        warnings.insert(0, format!("it cannot be saved: {problem}"));
    }
    (errors, warnings)
}

/// A new topic for a quest's dialogue with a person: offered at their
/// hubs, leading to a fresh node of the quest, which returns to the hub.
pub fn add_topic(dialogue: &mut QuestDialogue) -> String {
    let keys: Vec<&str> = dialogue.topics.iter().map(|t| t.key.as_str()).collect();
    let key = unique("topic", &keys);
    let node = add_node(dialogue);
    dialogue.topics.push(Topic {
        key: key.clone(),
        choice: Choice {
            text: String::new(),
            when: Condition::Always,
            actions: Vec::new(),
            next: Some(node),
        },
        at: TopicPlace::Hubs,
        once: false,
        while_flag: None,
    });
    key
}

/// A new node in a quest's dialogue with one choice that returns to the hub.
pub fn add_node(dialogue: &mut QuestDialogue) -> String {
    let keys: Vec<&str> = dialogue.nodes.iter().map(|n| n.key.as_str()).collect();
    let key = unique("node", &keys);
    dialogue.nodes.push(Node {
        key: key.clone(),
        line: String::new(),
        sprite: None,
        choices: vec![Choice {
            text: "(back)".into(),
            when: Condition::Always,
            actions: Vec::new(),
            next: Some(BACK.into()),
        }],
        hub: false,
    });
    key
}

/// The quest test bench: a sandbox world with the quests as they are being
/// edited, and a log of what happened.
pub struct Bench {
    pub world: World,
    pub log: Vec<String>,
    /// The quest the bench was opened for.
    pub quest: String,
}

impl Bench {
    /// Builds the sandbox from the data, the people files on disk and the
    /// quests in memory.
    pub fn new(
        main: &str,
        factions: Option<&str>,
        people: &[(String, String)],
        quests: &[QuestDef],
        quest: &str,
    ) -> Result<Bench, String> {
        let mut world = load_world_with(main, factions, people).map_err(|e| e.to_string())?;
        let files: Vec<(String, String)> = quests
            .iter()
            .map(|q| (q.key.clone(), quest_file_text(q)))
            .collect();
        let events = load_quests(&mut world, &files).map_err(|e| e.to_string())?;
        let mut bench = Bench {
            world,
            log: Vec::new(),
            quest: quest.to_string(),
        };
        bench.note(&events);
        bench.log.push("Sandbox ready.".into());
        Ok(bench)
    }

    /// Runs a command and logs what came of it.
    pub fn run(&mut self, command: Command) {
        match self.world.apply(command) {
            Ok(events) => self.note(&events),
            Err(error) => self.log.push(format!("Refused: {error}")),
        }
    }

    /// Logs the result of a bench call that returns events.
    pub fn result(&mut self, result: Result<Vec<Event>, varif_core::CommandError>) {
        match result {
            Ok(events) => self.note(&events),
            Err(error) => self.log.push(format!("Refused: {error}")),
        }
    }

    /// Sets or clears a flag, then lets the quests react.
    pub fn set_flag(&mut self, flag: &str, on: bool) {
        let flag = flag.trim().to_string();
        if flag.is_empty() {
            return;
        }
        let event = if on {
            self.world.flags.insert(flag.clone());
            Event::FlagSet { flag }
        } else {
            self.world.flags.remove(&flag);
            Event::FlagCleared { flag }
        };
        self.note(std::slice::from_ref(&event));
        let events = self.world.run_quests(&[event]);
        self.note(&events);
    }

    /// Stands the party in front of a person and opens a conversation.
    pub fn talk_to(&mut self, key: &str) {
        let Some(id) = self.world.person_by_key(key) else {
            self.log.push(format!("There is no {key}."));
            return;
        };
        stand_before(&mut self.world, id);
        self.run(Command::Interact { person: id });
    }

    /// Keeps the log readable: one line per event, quest events in words.
    fn note(&mut self, events: &[Event]) {
        for event in events {
            self.log.push(describe(event, &self.world));
        }
    }
}

/// One line for the bench log. Quest machinery is shown in the author's
/// terms (keys, signals, topics, unseen quests); every other event reads as
/// the game says it, from [`varif_core::text::event_line`].
pub fn describe(event: &Event, world: &World) -> String {
    let unseen = |known: &bool| if *known { "" } else { " (unseen)" };
    let name = |id: varif_core::PersonId| {
        world
            .person(id)
            .map_or_else(|| format!("#{}", id.0), |p| p.name.clone())
    };
    match event {
        Event::QuestStarted { quest, known } => format!("Quest {quest} started{}", unseen(known)),
        Event::QuestStageChanged {
            quest,
            from,
            to,
            known,
        } => format!("Quest {quest}: {from} -> {to}{}", unseen(known)),
        Event::ObjectiveDone {
            quest, objective, ..
        } => format!("Quest {quest}: objective {objective} done"),
        Event::QuestEnded {
            quest,
            outcome,
            reason,
            ..
        } => match reason {
            Some(reason) => format!("Quest {quest} ended: {} ({reason})", outcome.name()),
            None => format!("Quest {quest} ended: {}", outcome.name()),
        },
        Event::QuestRevealed { quest } => format!("Quest {quest} revealed"),
        Event::QuestSignal { quest, name } => format!("Signal {name} to {quest}"),
        Event::TopicAdded { person, topic } => format!("{} gains topic {topic}", name(*person)),
        Event::TopicRemoved { person, topic } => format!("{} loses topic {topic}", name(*person)),
        Event::QuestLoopStopped => "Quests kept waking each other; the check stopped".into(),
        Event::ConversationOpened {
            person, opening, ..
        } => format!("{}: \"{opening}\"", name(*person)),
        Event::Said { text, reply, .. } => format!("You: \"{text}\" / \"{reply}\""),
        Event::JournalWritten { .. } => format!(
            "Journal: {}",
            world.journal.last().map_or("", |e| e.text.as_str())
        ),
        other => varif_core::text::event_line(world, other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quest() -> QuestDef {
        let mut quest = new_quest("q", QuestKind::Side);
        let middle = add_stage(&mut quest, "middle");
        let start = quest.stages.iter().position(|s| s.key == "start").unwrap();
        add_exit(&mut quest, start, &middle);
        let middle_at = quest.stages.iter().position(|s| s.key == middle).unwrap();
        add_exit(&mut quest, middle_at, "done");
        quest
    }

    #[test]
    fn a_new_quest_has_a_start_and_an_ending() {
        let quest = new_quest("q", QuestKind::Main);
        assert_eq!(quest.first, "start");
        assert_eq!(
            quest.stage("done").unwrap().ending,
            Some(Outcome::Succeeded)
        );
        assert!(quest.unreachable_stages().is_empty());
    }

    #[test]
    fn renaming_a_stage_follows_every_reference() {
        let mut quest = quest();
        quest.stages[0].exits[0].when = Condition::QuestAt {
            quest: "q".into(),
            stage: "middle".into(),
        };
        rename_stage(&mut quest, "middle", "halfway").unwrap();
        assert!(quest.stage("halfway").is_some());
        assert!(quest.stages[0].exits.iter().any(|e| e.to == "halfway"));
        assert_eq!(
            quest.stages[0].exits[0].when,
            Condition::QuestAt {
                quest: "q".into(),
                stage: "halfway".into()
            }
        );
        rename_stage(&mut quest, "start", "begin").unwrap();
        assert_eq!(quest.first, "begin");
        assert!(rename_stage(&mut quest, "begin", "done").is_err());
    }

    #[test]
    fn deleting_a_stage_drops_the_exits_to_it() {
        let mut quest = quest();
        assert_eq!(delete_stage(&mut quest, "middle"), Ok(1));
        assert!(quest.stage("middle").is_none());
        assert!(delete_stage(&mut quest, "start").is_err());
    }

    #[test]
    fn the_graph_puts_stages_in_columns_by_distance() {
        let quest = quest();
        let at = graph_positions(&quest);
        assert_eq!(at["start"].0, 0.0);
        assert!(at["middle"].0 > at["start"].0);
        // "done" is reached straight from start too, so it is one column on.
        assert_eq!(at["done"].0, at["middle"].0);
        let mut moved = quest.clone();
        moved.layout.insert("done".into(), (500, 300));
        assert_eq!(graph_positions(&moved)["done"], (500.0, 300.0));
    }

    #[test]
    fn a_new_topic_leads_to_a_node_that_goes_back() {
        let mut dialogue = QuestDialogue {
            person: "hest".into(),
            topics: Vec::new(),
            nodes: Vec::new(),
        };
        let key = add_topic(&mut dialogue);
        let topic = dialogue.topic(&key).unwrap();
        let node = dialogue
            .node(topic.choice.next.as_deref().unwrap())
            .unwrap();
        assert_eq!(node.choices[0].next.as_deref(), Some(BACK));
    }
}
