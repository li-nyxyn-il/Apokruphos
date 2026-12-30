//! Quests: loading and checking quest files, stages and branches, every
//! kind of trigger, objectives, kind rules, unseen quests, and the topics a
//! quest attaches to NPCs.

use varif_core::{
    load_quests, load_world, quest_file_text, quest_warnings, time_on_foot, Command, CommandError,
    Event, FactionId, FactionKind, GameMinutes, Outcome, PersonId, QuestDef, World,
};

mod common;
use common::FIRST_LEG;

fn person(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).expect("the person should exist")
}

fn walk(world: &mut World, stop: &str) -> Vec<Event> {
    let to = world.find_place(stop).unwrap();
    let mut events = Vec::new();
    while world.party_at != to || world.journey.is_some() {
        let left = world
            .journey
            .map(|journey| journey.left())
            .unwrap_or_else(|| world.road_between(world.party_at, to).unwrap().length);
        events.extend(
            world
                .apply(Command::Travel {
                    to,
                    time: time_on_foot(left).min(GameMinutes::from_hours(8)),
                })
                .unwrap(),
        );
    }
    events
}

/// The first leg with these quests, given as (key, text).
fn with_quests(quests: &[(&str, &str)]) -> Result<World, String> {
    let mut world = load_world(FIRST_LEG).expect("the first leg loads");
    let files: Vec<(String, String)> = quests
        .iter()
        .map(|(k, t)| (k.to_string(), t.to_string()))
        .collect();
    load_quests(&mut world, &files).map_err(|e| e.to_string())?;
    Ok(world)
}

fn one(key: &str, text: &str) -> World {
    with_quests(&[(key, text)]).unwrap_or_else(|e| panic!("the quest should load: {e}"))
}

fn stage(world: &World, quest: &str) -> String {
    world.quest_state(quest).expect("started").stage.clone()
}

fn outcome(world: &World, quest: &str) -> Option<Outcome> {
    world.quest_state(quest).and_then(|s| s.outcome.clone())
}

/// A quest that branches on two flags and a deadline.
const LEDGER: &str = r#"(
    key: "ledger",
    name: "The Ledger",
    kind: Side,
    summary: "A ledger that someone wants burned.",
    start: AtStart,
    first: "choose",
    stages: [
        (
            key: "choose",
            journal: "Someone asked me to burn a ledger.",
            exits: [
                (trigger: When(Flag("burned")), to: "burned"),
                (trigger: When(Flag("kept")), actions: [SetFlag("keeper")], to: "kept"),
                (trigger: StageAge(days: 2, hours: 0), to: "too-late"),
            ],
        ),
        (key: "burned", journal: "I burned it.", ending: Some(Other("burned"))),
        (key: "kept", ending: Some(Succeeded)),
        (key: "too-late", ending: Some(Failed)),
    ],
)"#;

#[test]
fn a_quest_file_round_trips() {
    let quest: QuestDef = varif_core::parse_quest_file(LEDGER).unwrap();
    let again = varif_core::parse_quest_file(&quest_file_text(&quest)).unwrap();
    assert_eq!(quest, again);
}

/// An at-start quest runs from the start and writes its journal; the first
/// exit to fire decides the branch, and an exit runs its actions.
#[test]
fn the_first_exit_to_fire_decides_the_branch_and_runs_its_actions() {
    let mut world = one("ledger", LEDGER);
    assert_eq!(stage(&world, "ledger"), "choose");
    assert!(world
        .journal
        .iter()
        .any(|e| e.text == "Someone asked me to burn a ledger."));
    world.flags.insert("kept".into());
    world.flags.insert("burned".into());
    let events = world.apply(Command::Step).unwrap();
    // Both flags hold, but "burned" is listed first.
    assert_eq!(stage(&world, "ledger"), "burned");
    assert_eq!(
        outcome(&world, "ledger"),
        Some(Outcome::Other("burned".into()))
    );
    assert!(events.iter().any(|e| matches!(
        e,
        Event::QuestEnded { quest, outcome: Outcome::Other(o), .. } if quest == "ledger" && o == "burned"
    )));
    // The other branch closed: setting more flags changes nothing.
    world.flags.insert("kept".into());
    world.apply(Command::Step).unwrap();
    assert_eq!(stage(&world, "ledger"), "burned");
    assert!(!world.flags.contains("keeper"));

    // With only "kept" set, that exit fires and runs its action.
    let mut world = one("ledger", LEDGER);
    world.flags.insert("kept".into());
    world.apply(Command::Step).unwrap();
    assert_eq!(outcome(&world, "ledger"), Some(Outcome::Succeeded));
    assert!(world.flags.contains("keeper"));
}

#[test]
fn time_at_a_stage_can_end_it() {
    let mut world = one("ledger", LEDGER);
    for _ in 0..2 {
        world.apply(Command::Wait { hours: 24 }).unwrap();
    }
    assert_eq!(outcome(&world, "ledger"), Some(Outcome::Failed));
}

const ROAD: &str = r#"(
    key: "road",
    name: "On the Road",
    kind: Main,
    first: "set-out",
    stages: [
        (
            key: "set-out",
            objective: "Reach the falls, then Yhlgrym.",
            exits: [(trigger: EnteredPlace("falls"), to: "falls")],
        ),
        (key: "falls", exits: [(trigger: EnteredSite(place: "yhlgrym", site: "west-gate"), to: "gate")]),
        (key: "gate", ending: Some(Succeeded)),
    ],
)"#;

#[test]
fn a_manual_quest_waits_for_a_start_and_follows_places() {
    let mut world = one("road", ROAD);
    assert!(world.quest_state("road").is_none());
    let events = world
        .apply(Command::StartQuest {
            quest: "road".into(),
        })
        .unwrap();
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::QuestStarted { quest, known: true } if quest == "road")));
    assert_eq!(
        world.apply(Command::StartQuest {
            quest: "road".into()
        }),
        Err(CommandError::QuestStarted("road".into()))
    );
    walk(&mut world, "falls");
    assert_eq!(stage(&world, "road"), "falls");
    walk(&mut world, "yhlgrym");
    assert_eq!(outcome(&world, "road"), Some(Outcome::Succeeded));
    let path: Vec<&str> = world
        .quest_state("road")
        .unwrap()
        .path
        .iter()
        .map(|(s, _)| s.as_str())
        .collect();
    assert_eq!(path, ["set-out", "falls", "gate"]);
}

#[test]
fn only_side_quests_can_be_abandoned() {
    let mut world = with_quests(&[("road", ROAD), ("ledger", LEDGER)]).unwrap();
    world
        .apply(Command::StartQuest {
            quest: "road".into(),
        })
        .unwrap();
    assert_eq!(
        world.apply(Command::AbandonQuest {
            quest: "road".into()
        }),
        Err(CommandError::CannotAbandon("road".into()))
    );
    world
        .apply(Command::AbandonQuest {
            quest: "ledger".into(),
        })
        .unwrap();
    assert_eq!(outcome(&world, "ledger"), Some(Outcome::Abandoned));
}

const ERRANDS: &str = r#"(
    key: "errands",
    name: "Errands",
    kind: Side,
    start: On(EnteredPlace("falls")),
    first: "both",
    stages: [
        (
            key: "both",
            objectives: [
                (key: "yhlgrym", text: "Go to Yhlgrym", trigger: AtPlace("yhlgrym")),
                (key: "wine", text: "Find wine", trigger: Has(item: "Wine", count: 1), optional: true),
                (key: "stone", text: "Keep the stone", trigger: Has(item: "Hearth Stone", count: 1)),
            ],
            exits: [(trigger: ObjectivesDone, to: "done")],
        ),
        (key: "done", ending: Some(Succeeded)),
    ],
)"#;

#[test]
fn a_quest_can_start_itself_and_wait_for_its_objectives() {
    let mut world = one("errands", ERRANDS);
    assert!(world.quest_state("errands").is_none());
    let events = walk(&mut world, "falls");
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::QuestStarted { quest, .. } if quest == "errands")));
    // The stone is carried from the start, so that objective is done at once.
    let state = world.quest_state("errands").unwrap();
    assert!(state.objectives.contains("stone"));
    assert!(!state.objectives.contains("yhlgrym"));
    assert_eq!(state.stage, "both");
    walk(&mut world, "yhlgrym");
    // The optional one is not needed.
    assert_eq!(outcome(&world, "errands"), Some(Outcome::Succeeded));
}

const FOLLOWER: &str = r#"(
    key: "hests-debt",
    name: "Hest's Debt",
    kind: Follower("hest"),
    start: AtStart,
    first: "owed",
    stages: [
        (key: "owed", exits: [(trigger: QuestAge(days: 1, hours: 0), to: "paid")]),
        (key: "paid", ending: Some(Succeeded)),
    ],
)"#;

#[test]
fn a_follower_quest_pauses_while_they_are_away_and_fails_if_they_die() {
    let mut world = one("hests-debt", FOLLOWER);
    // Hest is not in the party, so the quest's clock does not run.
    world.apply(Command::Wait { hours: 24 }).unwrap();
    world.apply(Command::Wait { hours: 24 }).unwrap();
    assert_eq!(stage(&world, "hests-debt"), "owed");
    assert_eq!(world.quest_state("hests-debt").unwrap().quest_minutes, 0);
    let hest = person(&world, "hest");
    let events = world
        .apply(Command::Kill {
            person: hest,
            by: None,
        })
        .unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::QuestEnded { quest, outcome: Outcome::Failed, reason: Some(_), .. } if quest == "hests-debt"
    )));
    assert!(world.people[hest.index()].dead);
}

const BOUNTY: &str = r#"(
    key: "bounty",
    name: "Bounty",
    kind: Side,
    start: AtStart,
    first: "hunt",
    stages: [
        (key: "hunt", exits: [(trigger: Killed(who: MemberOf("ecumenci"), count: 2), to: "done")]),
        (key: "done", ending: Some(Succeeded)),
    ],
)"#;

#[test]
fn a_kill_trigger_counts_and_a_kill_by_the_player_is_a_murder() {
    let mut world = one("bounty", BOUNTY);
    walk(&mut world, "falls");
    walk(&mut world, "yhlgrym");
    let player = world.player_id();
    let hest = person(&world, "hest");
    let syla = person(&world, "syla");
    let events = world
        .apply(Command::Kill {
            person: hest,
            by: player,
        })
        .unwrap();
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::CrimeRecorded { kind, .. } if kind == "murder")));
    assert_eq!(stage(&world, "bounty"), "hunt");
    assert_eq!(
        world.apply(Command::Kill {
            person: hest,
            by: player
        }),
        Err(CommandError::Dead(hest))
    );
    assert_eq!(
        world.apply(Command::Interact { person: hest }),
        Err(CommandError::NotHere)
    );
    world
        .apply(Command::Kill {
            person: syla,
            by: None,
        })
        .unwrap();
    assert_eq!(outcome(&world, "bounty"), Some(Outcome::Succeeded));
}

const UNSEEN: &str = r#"(
    key: "scheme",
    name: "The Audsen Scheme",
    kind: Faction("audsen"),
    hidden: true,
    start: AtStart,
    first: "plotting",
    stages: [
        (key: "plotting", journal: "The Audsens plot.", exits: [(trigger: When(Flag("leak")), to: "known")]),
        (key: "known", journal: "I learned of the plot.", reveal: true, exits: [(trigger: When(Flag("foiled")), to: "foiled")]),
        (key: "foiled", ending: Some(Succeeded)),
    ],
)"#;

#[test]
fn an_unseen_quest_runs_without_journal_lines_until_revealed() {
    let mut world = one("scheme", UNSEEN);
    let state = world.quest_state("scheme").unwrap();
    assert!(!state.known);
    assert!(!world.journal.iter().any(|e| e.text.contains("plot")));
    world.flags.insert("leak".into());
    let events = world.apply(Command::Step).unwrap();
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::QuestRevealed { quest } if quest == "scheme")));
    assert!(world.quest_state("scheme").unwrap().known);
    assert!(world
        .journal
        .iter()
        .any(|e| e.text == "I learned of the plot."));
}

#[test]
fn a_faction_quest_pauses_while_its_faction_is_out_of_play() {
    let mut world = one("scheme", UNSEEN);
    world
        .apply(Command::SetFactionActive {
            faction: FactionId::AUDSEN,
            active: false,
        })
        .unwrap();
    world.flags.insert("leak".into());
    world.apply(Command::Step).unwrap();
    assert_eq!(stage(&world, "scheme"), "plotting");
    world
        .apply(Command::SetFactionActive {
            faction: FactionId::AUDSEN,
            active: true,
        })
        .unwrap();
    world.apply(Command::Step).unwrap();
    assert_eq!(stage(&world, "scheme"), "known");
}

const JOINING: &str = r#"(
    key: "joining",
    name: "Joining",
    kind: Side,
    start: AtStart,
    first: "outsider",
    stages: [
        (key: "outsider", exits: [(trigger: JoinedFaction("bandit"), to: "insider")]),
        (key: "insider", exits: [(trigger: FormedFaction(None), to: "founder")]),
        (key: "founder", ending: Some(Succeeded)),
    ],
)"#;

#[test]
fn joining_and_forming_factions_move_quests() {
    let mut world = one("joining", JOINING);
    world
        .apply(Command::JoinFaction {
            faction: FactionId::BANDIT,
            role: None,
        })
        .unwrap();
    assert_eq!(stage(&world, "joining"), "insider");
    let player = world.player_id().unwrap();
    assert!(world.is_within(player, &FactionId::BANDIT));
    assert_eq!(
        world.apply(Command::JoinFaction {
            faction: FactionId::BANDIT,
            role: None
        }),
        Err(CommandError::AlreadyMember(FactionId::BANDIT))
    );
    world
        .apply(Command::FormFaction {
            key: "free-company".into(),
            name: "The Free Company".into(),
            kind: FactionKind::Other,
            parent: None,
        })
        .unwrap();
    assert_eq!(outcome(&world, "joining"), Some(Outcome::Succeeded));
    let company = FactionId::new("free-company");
    assert_eq!(world.head_of(&company), Some(player));
    world
        .apply(Command::LeaveFaction {
            faction: FactionId::BANDIT,
        })
        .unwrap();
    assert!(!world.is_within(player, &FactionId::BANDIT));
}

/// A quest that adds a line to Hest, with its own two nodes, one of which
/// returns to Hest's own talk.
const ASK_HEST: &str = r#"(
    key: "ask-hest",
    name: "Ask Hest",
    kind: Side,
    start: AtStart,
    first: "ask",
    stages: [
        (
            key: "ask",
            topics: [(person: "hest", topic: "about-gate")],
            exits: [(trigger: Signal("told"), to: "told")],
        ),
        (key: "told", ending: Some(Succeeded)),
    ],
    dialogue: [
        (
            person: "hest",
            topics: [
                (
                    key: "about-gate",
                    choice: (text: "Who passed the gate last night?", next: Some("answer")),
                ),
            ],
            nodes: [
                (
                    key: "answer",
                    line: "A cart from Hylhaim. Nobody else.",
                    choices: [
                        (text: "Thank you.", actions: [Signal(quest: "ask-hest", name: "told")], next: Some("<back>")),
                    ],
                ),
            ],
        ),
    ],
)"#;

fn at_hest(world: &mut World) -> PersonId {
    walk(world, "falls");
    walk(world, "yhlgrym");
    // The road from the falls comes in by the West Gate, and Hest keeps the
    // North Gate.
    let hest = person(world, "hest");
    varif_core::stand_before(world, hest);
    hest
}

#[test]
fn a_stage_attaches_a_topic_that_leads_into_the_quests_nodes_and_back() {
    let mut world = one("ask-hest", ASK_HEST);
    let hest = at_hest(&mut world);
    world.apply(Command::Interact { person: hest }).unwrap();
    let options = world.dialogue_options(hest);
    let ask = options
        .iter()
        .position(|o| o.text == "Who passed the gate last night?")
        .expect("the quest's topic is offered at Hest's opening");
    let hub = world.conversation_node.clone().unwrap();
    world.apply(Command::Say { line: ask }).unwrap();
    assert_eq!(world.conversation_node.as_deref(), Some("ask-hest/answer"));
    assert_eq!(
        world.npc_line().as_deref(),
        Some("A cart from Hylhaim. Nobody else.")
    );
    let events = world.apply(Command::Say { line: 0 }).unwrap();
    // Back at Hest's own opening, and the quest moved on.
    assert_eq!(world.conversation, Some(hest));
    assert_eq!(world.conversation_node, Some(hub));
    assert_eq!(outcome(&world, "ask-hest"), Some(Outcome::Succeeded));
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::TopicRemoved { .. })));
    // The stage is over, so its topic is gone.
    assert!(!world
        .dialogue_options(hest)
        .iter()
        .any(|o| o.text == "Who passed the gate last night?"));
}

#[test]
fn an_action_can_add_and_remove_a_topic() {
    let mut world = one("ask-hest", ASK_HEST);
    let hest = at_hest(&mut world);
    world
        .apply(Command::SetQuestStage {
            quest: "ask-hest".into(),
            stage: "told".into(),
        })
        .unwrap();
    assert!(!world.topics.contains_key(&hest));
    world.people[hest.index()].topics.push(varif_core::Topic {
        key: "weather".into(),
        choice: varif_core::Choice {
            text: "Fine weather.".into(),
            when: varif_core::Condition::Always,
            actions: vec![],
            next: None,
        },
        at: varif_core::TopicPlace::Hubs,
        once: true,
        while_flag: Some("sunny".into()),
    });
    world.apply(Command::Interact { person: hest }).unwrap();
    assert!(!world
        .dialogue_options(hest)
        .iter()
        .any(|o| o.text == "Fine weather."));
    world.apply(Command::EndConversation).unwrap();
    world.flags.insert("sunny".into());
    world.apply(Command::Interact { person: hest }).unwrap();
    assert!(world
        .dialogue_options(hest)
        .iter()
        .any(|o| o.text == "Fine weather."));
}

#[test]
fn a_saved_world_keeps_its_quests() {
    let mut world = one("ledger", LEDGER);
    world.flags.insert("kept".into());
    world.apply(Command::Step).unwrap();
    let again = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(again.quest_states, world.quest_states);
    assert_eq!(again.quests, world.quests);
}

#[test]
fn the_loader_refuses_broken_quests() {
    let bad_stage = LEDGER.replace(r#"to: "kept""#, r#"to: "nowhere""#);
    let error = with_quests(&[("ledger", &bad_stage)]).unwrap_err();
    assert!(error.contains("nowhere"), "{error}");
    let error = with_quests(&[("other", LEDGER)]).unwrap_err();
    assert!(error.contains("must be named"), "{error}");
    let unknown_place = ROAD.replace(r#"EnteredPlace("falls")"#, r#"EnteredPlace("atlantis")"#);
    let error = with_quests(&[("road", &unknown_place)]).unwrap_err();
    assert!(error.contains("atlantis"), "{error}");
    let unknown_topic = ASK_HEST.replace(r#"topic: "about-gate")"#, r#"topic: "missing")"#);
    let error = with_quests(&[("ask-hest", &unknown_topic)]).unwrap_err();
    assert!(error.contains("missing"), "{error}");
}

#[test]
fn warnings_name_dead_ends_and_unreachable_stages() {
    let text = LEDGER.replace(
        r#"(key: "kept", ending: Some(Succeeded)),"#,
        r#"(key: "kept"), (key: "lost"),"#,
    );
    let world = one("ledger", &text);
    let warnings = quest_warnings(&world, world.quest("ledger").unwrap());
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("\"kept\" is a dead end")),
        "{warnings:?}"
    );
    assert!(
        warnings.iter().any(|w| w.contains("\"lost\"")),
        "{warnings:?}"
    );
}

/// The example in docs/quests loads against the real data with no errors
/// or warnings, so it stays a fair example as the code changes.
#[test]
fn the_documented_example_loads_against_the_data() {
    let text = include_str!("../../../docs/quests/example-gate-word.ron");
    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let world_text = varif_core::read_world_dir(&data.join("world")).unwrap();
    let factions = varif_core::read_factions_file(&data.join("world")).unwrap();
    let people = varif_core::read_people_dir(&data.join("people")).unwrap();
    let world = varif_core::load_world_with_quests(
        &world_text,
        factions.as_deref(),
        &people,
        &[("example-gate-word".to_string(), text.to_string())],
    )
    .unwrap();
    let quest = world.quest("example-gate-word").unwrap();
    assert_eq!(
        varif_core::quest_warnings(&world, quest),
        Vec::<String>::new()
    );
    let mut world = world;
    let state = world.quest_state("example-gate-word").unwrap();
    assert_eq!((state.stage.as_str(), state.known), ("offer", false));

    // Take up Hest's offer, then tell Syla the truth.
    let hest = at_hest(&mut world);
    world.apply(Command::Interact { person: hest }).unwrap();
    say(&mut world, hest, "Anything I can do?");
    say(&mut world, hest, "I will.");
    world.apply(Command::EndConversation).unwrap();
    let state = world.quest_state("example-gate-word").unwrap();
    assert_eq!((state.stage.as_str(), state.known), ("asked", true));
    let syla = person(&world, "syla");
    varif_core::stand_before(&mut world, syla);
    world.apply(Command::Interact { person: syla }).unwrap();
    say(&mut world, syla, "Hest sends word.");
    say(&mut world, syla, "The northern carts are late.");
    let state = world.quest_state("example-gate-word").unwrap();
    assert_eq!(state.outcome, Some(Outcome::Succeeded));
}

fn say(world: &mut World, id: PersonId, text: &str) {
    let options = world.dialogue_options(id);
    let line = options
        .iter()
        .position(|o| o.text == text)
        .unwrap_or_else(|| panic!("{text:?} is not among {options:?}"));
    world.apply(Command::Say { line }).unwrap();
}
