//! The quest journal: which quests it lists, in what order, and what it
//! tells of each.

use varif_core::{load_quests, load_world, Command, JournalQuest, Outcome, World};

mod common;
use common::FIRST_LEG;

/// The first leg with these quests, given as (key, text), in file order.
fn with_quests(quests: &[(&str, &str)]) -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg loads");
    let files: Vec<(String, String)> = quests
        .iter()
        .map(|(k, t)| (k.to_string(), t.to_string()))
        .collect();
    load_quests(&mut world, &files).unwrap_or_else(|e| panic!("the quests should load: {e}"));
    world
}

/// Sets a flag and lets the quests notice.
fn flag(world: &mut World, name: &str) {
    world.flags.insert(name.into());
    world.apply(Command::Step).unwrap();
}

fn texts(quest: &JournalQuest) -> Vec<&str> {
    quest.lines.iter().map(|line| line.text.as_str()).collect()
}

/// The objectives as (text, done).
fn ticks(quest: &JournalQuest) -> Vec<(&str, bool)> {
    quest
        .objectives
        .iter()
        .map(|o| (o.text.as_str(), o.done))
        .collect()
}

/// Three stages in a row, the middle one with a blank journal line. The
/// first has a plain, an optional and a hidden objective.
const BELL: &str = r#"(
    key: "bell",
    name: "The Cracked Bell",
    kind: Side,
    summary: "A bell that will not ring.",
    start: AtStart,
    first: "look",
    stages: [
        (
            key: "look",
            journal: "The bell is cracked.",
            objective: "Find out who cracked it.",
            objectives: [
                (key: "ask", text: "Ask the ringer.", trigger: When(Flag("asked"))),
                (key: "climb", text: "Climb the tower.", trigger: When(Flag("climbed")), optional: true),
                (key: "note", text: "Find the note.", trigger: When(Flag("noted")), optional: true, hidden: true),
            ],
            exits: [(trigger: When(Flag("looked")), to: "wait")],
        ),
        (key: "wait", journal: "  ", exits: [(trigger: When(Flag("waited")), to: "mended")]),
        (key: "mended", journal: "It rings again.", objective: "Nothing.", ending: Some(Succeeded)),
    ],
)"#;

/// Runs unseen until its second stage.
const SCHEME: &str = r#"(
    key: "scheme",
    name: "A Quiet Scheme",
    kind: Side,
    start: AtStart,
    hidden: true,
    first: "unseen",
    stages: [
        (key: "unseen", journal: "Letters have been going north.", exits: [(trigger: When(Flag("found-out")), to: "seen")]),
        (key: "seen", reveal: true, journal: "I read one of the letters.", exits: [(trigger: Manual, to: "seen")]),
    ],
)"#;

/// Not started by anything here.
const LATER: &str = r#"(
    key: "later",
    name: "Another Day",
    kind: Side,
    first: "only",
    stages: [(key: "only", journal: "It begins.", exits: [(trigger: Manual, to: "only")])],
)"#;

#[test]
fn a_world_without_quests_has_an_empty_journal() {
    assert!(with_quests(&[]).journal().is_empty());
}

/// An unseen quest and one that has not started are both left out. Once
/// revealed, the quest shows with the stages it had already passed.
#[test]
fn an_unrevealed_quest_does_not_show() {
    let mut world = with_quests(&[("later", LATER), ("scheme", SCHEME)]);
    assert!(world.quest_running("scheme"));
    assert!(world.journal().is_empty());

    flag(&mut world, "found-out");
    let journal = world.journal();
    assert_eq!(journal.len(), 1);
    assert_eq!(journal[0].title, "A Quiet Scheme");
    assert_eq!(
        texts(&journal[0]),
        [
            "Letters have been going north.",
            "I read one of the letters."
        ]
    );
}

#[test]
fn a_hidden_objective_shows_only_once_done() {
    let mut world = with_quests(&[("bell", BELL)]);
    let open = [("Ask the ringer.", false), ("Climb the tower.", false)];
    let quest = &world.journal()[0];
    assert_eq!(quest.objective.as_deref(), Some("Find out who cracked it."));
    assert_eq!(ticks(quest), open);
    assert!(!quest.objectives[0].optional && quest.objectives[1].optional);

    flag(&mut world, "noted");
    flag(&mut world, "asked");
    assert_eq!(
        ticks(&world.journal()[0]),
        [
            ("Ask the ringer.", true),
            ("Climb the tower.", false),
            ("Find the note.", true)
        ]
    );
}

/// Each line has the day its stage was entered, a blank line is passed
/// over, and a finished quest has nothing left to do.
#[test]
fn lines_are_dated_and_blank_ones_are_skipped() {
    let mut world = with_quests(&[("bell", BELL)]);
    let began = world.date;
    flag(&mut world, "looked");
    let quest = &world.journal()[0];
    assert_eq!(texts(quest), ["The bell is cracked."]);
    assert_eq!((&quest.objective, quest.objectives.len()), (&None, 0));

    for _ in 0..3 {
        world.apply(Command::Wait { hours: 24 }).unwrap();
    }
    flag(&mut world, "waited");
    let quest = &world.journal()[0];
    assert_eq!(quest.outcome, Some(Outcome::Succeeded));
    assert_eq!(texts(quest), ["The bell is cracked.", "It rings again."]);
    assert_eq!(quest.lines[0].date, began);
    assert_eq!(quest.lines[1].date, world.date);
    assert_eq!(world.date.days_since(began), 3);
    assert_eq!((&quest.objective, quest.objectives.len()), (&None, 0));
}

/// Open quests come before finished ones, and the last to move is first.
#[test]
fn open_quests_come_first_and_the_last_to_move_leads() {
    let mut world = with_quests(&[("bell", BELL), ("later", LATER), ("scheme", SCHEME)]);
    let keys = |world: &World| -> Vec<String> {
        world.journal().into_iter().map(|quest| quest.key).collect()
    };
    world.apply(Command::Wait { hours: 1 }).unwrap();
    let quest = "later".to_string();
    world.apply(Command::StartQuest { quest }).unwrap();
    assert_eq!(keys(&world), ["later", "bell"]);

    world.apply(Command::Wait { hours: 1 }).unwrap();
    flag(&mut world, "looked");
    assert_eq!(keys(&world), ["bell", "later"]);

    world.apply(Command::Wait { hours: 1 }).unwrap();
    flag(&mut world, "waited");
    assert_eq!(keys(&world), ["later", "bell"]);
    world.apply(Command::Wait { hours: 1 }).unwrap();
    flag(&mut world, "found-out");
    assert_eq!(keys(&world), ["scheme", "later", "bell"]);
}
