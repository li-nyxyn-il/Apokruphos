//! The quests of Sthepenhall in the real data (plan track J): each one is
//! played to every ending from a new game, by trying every answer.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use varif_core::{
    load_world_with_quests, quest_warnings, read_quests_dir, stand_before, Action, Akstada,
    Command, CommandError, Condition, DebugCommand, ItemType, Outcome, PersonId, QuestDef,
    QuestKind, Tongue, Trigger, World, TALK_LEVEL,
};

mod common;

const MANIFESTS: &str = "sthepenhall-barge-manifests";
const SALT: &str = "sthepenhall-salt-suspicion";
const SEAL: &str = "sthepenhall-tharra-seal";
const AUGURY: &str = "sthepenhall-first-augury";
/// The flag of a Pylgrym who is to marry.
const BETROTHED: &str = "pylgrym-betrothed";
/// The most one answer may move anyone's attitude (PLACEHOLDER).
const MOST_ATTITUDE: i32 = 5;

fn world() -> World {
    let factions = include_str!("../../../data/factions.ron");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/quests");
    let quests = read_quests_dir(&dir).unwrap();
    load_world_with_quests(
        common::FIRST_LEG,
        Some(factions),
        &common::people(),
        &quests,
    )
    .unwrap()
}

fn person(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).expect("the person should exist")
}

fn attitude(world: &World, key: &str) -> u32 {
    world.standing(person(world, key)).unwrap().attitude
}

fn stage(world: &World, quest: &str) -> String {
    world.quest_state(quest).expect("started").stage.clone()
}

fn outcome(world: &World, quest: &str) -> Option<Outcome> {
    world.quest_state(quest).and_then(|s| s.outcome.clone())
}

fn known(world: &World, quest: &str) -> bool {
    world.journal().iter().any(|q| q.key == quest)
}

/// Goes to someone and starts talking, waiting for them if they are on their
/// way somewhere.
fn meet(world: &mut World, key: &str) {
    let id = person(world, key);
    for _ in 0..24 * 10 {
        stand_before(world, id);
        // Someone in the party is already here, whoever else is talking.
        if world.conversation.is_some() {
            world.apply(Command::EndConversation).unwrap();
        }
        match world.apply(Command::Interact { person: id }) {
            Err(CommandError::NotHere) => {
                world.apply(Command::Wait { hours: 1 }).unwrap();
            }
            met => {
                met.unwrap();
                return;
            }
        }
    }
    panic!("{key} is nowhere to be found");
}

fn offered(world: &World) -> Vec<String> {
    let id = world.conversation.expect("in a conversation");
    let options = world.dialogue_options(id);
    options.into_iter().map(|o| o.text).collect()
}

/// Gives these answers in turn.
fn say(world: &mut World, answers: &[&str]) {
    for answer in answers {
        let options = offered(world);
        let line = options
            .iter()
            .position(|text| text == answer)
            .unwrap_or_else(|| panic!("\"{answer}\" is not offered: {options:?}"));
        world.apply(Command::Say { line }).unwrap();
    }
}

/// Everything the player can say in the quest's dialogue.
fn answers_of(quest: &QuestDef) -> BTreeSet<String> {
    let topics = quest.dialogue.iter().flat_map(|d| &d.topics);
    let nodes = quest.dialogue.iter().flat_map(|d| &d.nodes);
    topics
        .map(|t| t.choice.text.clone())
        .chain(nodes.flat_map(|n| n.choices.iter().map(|c| c.text.clone())))
        .collect()
}

/// [`play_from`], for a Pylgrym with nobody and for a betrothed one, which
/// no story makes them yet.
fn play_every_way(start: &World, key: &str) -> BTreeMap<String, World> {
    let mut endings = play_from(start, key);
    let quest = format!("{:?}", start.quest(key).unwrap());
    if quest.contains(BETROTHED) {
        let mut start = start.clone();
        start.flags.insert(BETROTHED.to_string());
        for (ending, world) in play_from(&start, key) {
            endings.entry(ending).or_insert(world);
        }
    }
    endings
}

/// Tries every answer of the quest from `start`, by talk alone, and returns
/// a world for each ending reached, by the ending's stage. Panics if some
/// point on the way can no longer reach an ending by talk.
fn play_from(start: &World, key: &str) -> BTreeMap<String, World> {
    explore(start, key).0
}

/// A world for each point the quest can be at before it ends, by talk alone.
fn every_point(start: &World, key: &str) -> Vec<World> {
    explore(start, key).1
}

/// What [`play_from`] and [`every_point`] find.
fn explore(start: &World, key: &str) -> (BTreeMap<String, World>, Vec<World>) {
    let quest = start.quest(key).unwrap().clone();
    let answers = answers_of(&quest);
    // Where a world stands, as far as this quest is concerned.
    let spot = |world: &World| {
        let state = world.quest_state(key).unwrap();
        // Someone who joined and then left has still met the objective.
        let beside = |someone: &str| {
            let id = person(world, someone);
            world.people[id.index()].in_party
        };
        let with: Vec<bool> = quest.dialogue.iter().map(|d| beside(&d.person)).collect();
        (
            with,
            state.stage.clone(),
            state.objectives.clone(),
            world.conversation,
            world.conversation_node.clone(),
            world.party_purse(),
        )
    };
    let mut seen = vec![spot(start)];
    let mut worlds = VecDeque::from([(0, start.clone())]);
    let mut ways: Vec<(usize, usize)> = Vec::new();
    let mut over: BTreeSet<usize> = BTreeSet::new();
    let mut endings = BTreeMap::new();
    let mut points = Vec::new();
    while let Some((at, world)) = worlds.pop_front() {
        if outcome(&world, key).is_some() {
            over.insert(at);
            endings.entry(stage(&world, key)).or_insert(world);
            continue;
        }
        points.push(world.clone());
        let mut next = Vec::new();
        // Someone can always be left mid-talk for someone else.
        for someone in &quest.dialogue {
            let mut world = world.clone();
            meet(&mut world, &someone.person);
            next.push(world);
        }
        if world.conversation.is_some() {
            for (line, text) in offered(&world).iter().enumerate() {
                if answers.contains(text) {
                    let mut world = world.clone();
                    world.apply(Command::Say { line }).unwrap();
                    next.push(world);
                }
            }
        }
        for world in next {
            let found = spot(&world);
            let to = seen.iter().position(|s| *s == found).unwrap_or_else(|| {
                seen.push(found);
                worlds.push_back((seen.len() - 1, world));
                seen.len() - 1
            });
            ways.push((at, to));
        }
    }
    // Back from the endings, along the ways taken.
    let mut alive = over;
    loop {
        let more: Vec<usize> = ways
            .iter()
            .filter(|(from, to)| alive.contains(to) && !alive.contains(from))
            .map(|(from, _)| *from)
            .collect();
        if more.is_empty() {
            break;
        }
        alive.extend(more);
    }
    for (at, spot) in seen.iter().enumerate() {
        assert!(alive.contains(&at), "{key} is stuck at {spot:?}");
    }
    (endings, points)
}

/// The quest's endings that only time leads to.
fn endings_by_time(quest: &QuestDef) -> BTreeSet<String> {
    let into = |stage: &str| {
        let exits = quest.stages.iter().flat_map(|s| &s.exits);
        let mut into = exits.filter(|e| e.to == stage);
        into.all(|e| matches!(e.trigger, Trigger::StageAge { .. }))
    };
    let endings = quest.stages.iter().filter(|s| s.ending.is_some());
    endings
        .map(|s| s.key.clone())
        .filter(|key| into(key))
        .collect()
}

/// The quest's endings that only someone's death leads to.
fn endings_by_death(quest: &QuestDef) -> BTreeSet<String> {
    let into = |stage: &str| {
        let exits = quest.stages.iter().flat_map(|s| &s.exits);
        let mut into = exits.filter(|e| e.to == stage);
        into.all(|e| matches!(e.trigger, Trigger::When(Condition::PersonDead(_))))
    };
    let endings = quest.stages.iter().filter(|s| s.ending.is_some());
    endings
        .map(|s| s.key.clone())
        .filter(|key| into(key))
        .collect()
}

/// Every ending there is, apart from those that only time or a death leads
/// to.
fn endings_by_talk(quest: &QuestDef) -> BTreeSet<String> {
    let mut late = endings_by_time(quest);
    late.extend(endings_by_death(quest));
    let endings = quest.stages.iter().filter(|s| s.ending.is_some());
    endings
        .map(|s| s.key.clone())
        .filter(|key| !late.contains(key))
        .collect()
}

/// The quests that go on by talking to people. A companion's own waits on
/// evenings and miles, and has tests of its own (`tests/jhonnohj_letter.rs`).
fn by_talk(world: &World) -> impl Iterator<Item = &QuestDef> {
    let own =
        |quest: &&QuestDef| matches!(quest.kind, QuestKind::Follower(_) | QuestKind::Between(..));
    world.quests.iter().filter(move |quest| !own(quest))
}

#[test]
fn every_quest_can_be_talked_to_every_ending_and_is_never_stuck() {
    let world = world();
    for quest in by_talk(&world) {
        assert_eq!(quest_warnings(&world, quest), Vec::<String>::new());
        assert!(!known(&world, &quest.key), "{} shows too early", quest.key);
        let reached: BTreeSet<String> = play_every_way(&world, &quest.key).into_keys().collect();
        assert_eq!(reached, endings_by_talk(quest), "{}", quest.key);
    }
}

/// A Pylgrym who shares no tongue with Sthepenhall plays every quest through
/// an interpreter. Whatever point the interpreter is lost at, the player can
/// learn enough by greeting people (see `tests/interpret.rs`), and every
/// quest can then be talked to an end.
#[test]
fn losing_an_interpreter_never_leaves_a_quest_with_no_way_out() {
    let speaks = |world: &mut World, key: &str, tongues: &[Tongue]| {
        let id = person(world, key);
        let sheet = world.people[id.index()].sheet.as_mut().unwrap();
        sheet.learning.clear();
        sheet.tongues = tongues.to_vec();
    };
    let mut start = world();
    speaks(&mut start, "pylgrym", &[Tongue::Koloudian]);
    let all = [Tongue::Koloudian, Tongue::Shentz, Tongue::Maphlian];
    speaks(&mut start, "donold", &all);
    for quest in by_talk(&start) {
        let reached: BTreeSet<String> = play_every_way(&start, &quest.key).into_keys().collect();
        assert_eq!(reached, endings_by_talk(quest), "{}", quest.key);

        let mut tried = BTreeSet::new();
        for mut world in every_point(&start, &quest.key) {
            if world.conversation.is_some() {
                world.apply(Command::EndConversation).unwrap();
            }
            // Points that differed only in the talk are one point now.
            let state = world.quest_state(&quest.key).unwrap();
            let party: Vec<bool> = world.people.iter().map(|p| p.in_party).collect();
            let at = (&state.stage, &state.objectives, party, world.party_purse());
            if !tried.insert(format!("{at:?}")) {
                continue;
            }
            let leave = DebugCommand::LeaveParty {
                person: person(&world, "donold"),
            };
            world.apply(Command::Debug(leave)).unwrap();
            for someone in &quest.dialogue {
                // Waiting for a traveller on the longer Yhlgrym road can
                // expire a feast. Test the greeting itself, and keep the
                // original stage for the play-through after learning.
                let mut visit = world.clone();
                let id = person(&visit, &someone.person);
                assert!(!visit.understanding(id).can_talk());
                meet(&mut visit, &someone.person);
                let before = stage(&visit, &quest.key);
                visit.apply(Command::Say { line: 0 }).unwrap();
                visit.apply(Command::EndConversation).unwrap();
                assert_eq!(stage(&visit, &quest.key), before, "a greeting is no talk");
            }
            let player = world.player_id().unwrap();
            let sheet = world.people[player.index()].sheet.as_mut().unwrap();
            sheet.set_tongue_level(Tongue::Shentz, TALK_LEVEL);
            sheet.set_tongue_level(Tongue::Maphlian, TALK_LEVEL);
            // Panics if the quest is stuck.
            play_every_way(&world, &quest.key);
        }
    }
}

/// However one quest ends, every other can still be played to every ending.
#[test]
fn no_quest_blocks_another() {
    let world = world();
    for first in by_talk(&world) {
        for (ending, after) in play_every_way(&world, &first.key) {
            for second in by_talk(&world).filter(|q| q.key != first.key) {
                let reached: BTreeSet<String> =
                    play_every_way(&after, &second.key).into_keys().collect();
                assert_eq!(
                    reached,
                    endings_by_talk(second),
                    "{} after {} ended at {ending}",
                    second.key,
                    first.key
                );
            }
        }
    }
}

#[test]
fn no_answer_moves_an_attitude_by_more_than_a_small_step() {
    let world = world();
    for quest in &world.quests {
        let topics = quest.dialogue.iter().flat_map(|d| &d.topics);
        let nodes = quest.dialogue.iter().flat_map(|d| &d.nodes);
        let choices = topics
            .map(|t| &t.choice)
            .chain(nodes.flat_map(|n| &n.choices));
        for choice in choices {
            let moved: i32 = choice
                .actions
                .iter()
                .map(|action| match action {
                    Action::ChangeAttitude(by) => by.abs(),
                    Action::SetAttitude(_) => i32::MAX,
                    _ => 0,
                })
                .sum();
            assert!(moved <= MOST_ATTITUDE, "{}: {}", quest.key, choice.text);
        }
    }
}

/// Asking after the first line leaves the way into a quest open, and coming
/// back from it does not repeat the last thing they said.
#[test]
fn a_quest_is_still_offered_after_small_talk() {
    let mut world = world();
    meet(&mut world, "haskel");
    say(&mut world, &["Is the road safe?"]);
    assert!(offered(&world).contains(&"May I see a manifest?".to_string()));
    say(&mut world, &["May I see a manifest?"]);
    let line = offered(&world)
        .iter()
        .position(|text| text == "It looks to be in order.")
        .unwrap();
    let events = world.apply(Command::Say { line }).unwrap();
    assert!(events.iter().any(|event| matches!(
        event,
        varif_core::Event::Said { reply, .. } if reply.is_empty()
    )));
    assert!(offered(&world).contains(&"Is the road safe?".to_string()));
}

const NOTICE: [&str; 4] = [
    "May I see a manifest?",
    "Eleven men, and no names?",
    "There is no seal on this page.",
    "Here.",
];

#[test]
fn holding_the_barge_costs_haskels_goodwill_and_silence_buys_it() {
    for (answer, ending, change) in [
        ("Hold the barge. It is your own rule.", "held", -5),
        ("Nothing. I misread it.", "silent", 5),
    ] {
        let mut world = world();
        let before = attitude(&world, "haskel");
        meet(&mut world, "haskel");
        say(&mut world, &NOTICE);
        assert_eq!(stage(&world, MANIFESTS), "noticed");
        assert!(known(&world, MANIFESTS));
        say(&mut world, &["About the page with no seal.", answer]);
        assert_eq!(stage(&world, MANIFESTS), ending);
        assert_eq!(
            attitude(&world, "haskel"),
            before.saturating_add_signed(change)
        );
    }
}

/// Going to Tharra frees them too. Haskel says so when next spoken to.
#[test]
fn haskel_hears_who_went_over_his_head() {
    let mut world = world();
    let (haskel, tharra) = (
        attitude(&world, "haskel"),
        attitude(&world, "tharra-jhoryll"),
    );
    meet(&mut world, "haskel");
    say(&mut world, &NOTICE);
    meet(&mut world, "tharra-jhoryll");
    say(
        &mut world,
        &[
            "A barge at your market carries people with no seal beside them.",
            "I am certain.",
        ],
    );
    assert_eq!(stage(&world, MANIFESTS), "reported");
    assert_eq!(attitude(&world, "tharra-jhoryll"), tharra + 5);
    assert_eq!(attitude(&world, "haskel"), haskel);
    meet(&mut world, "haskel");
    assert_eq!(attitude(&world, "haskel"), haskel - 5);
    assert_eq!(stage(&world, MANIFESTS), "freed");
    say(&mut world, &["I am sorry it fell on you."]);
    // Said once. The next talk opens as any other.
    meet(&mut world, "haskel");
    assert!(offered(&world).contains(&"Is the road safe?".to_string()));
}

/// The barge goes without the player, but only once they have noticed it.
#[test]
fn the_barge_leaves_five_days_after_it_is_noticed() {
    let mut world = world();
    let wait = |world: &mut World, days: u32| {
        for _ in 0..days {
            world.apply(Command::Wait { hours: 24 }).unwrap();
        }
    };
    wait(&mut world, 6);
    assert_eq!(stage(&world, MANIFESTS), "offer");
    meet(&mut world, "haskel");
    say(&mut world, &NOTICE);
    world.apply(Command::EndConversation).unwrap();
    wait(&mut world, 4);
    assert_eq!(stage(&world, MANIFESTS), "noticed");
    wait(&mut world, 1);
    assert_eq!(outcome(&world, MANIFESTS), Some(Outcome::Failed));
}

/// Talk that feeds the suspicion reaches Ishvael.
#[test]
fn ishvael_hears_who_spoke_against_the_salt() {
    let mut world = world();
    let before = attitude(&world, "ishvael");
    meet(&mut world, "pell");
    say(
        &mut world,
        &[
            "What do people here say of the Yhlmahni?",
            "Do you believe it?",
            "I will ask Ishvael.",
        ],
    );
    assert!(known(&world, SALT));
    meet(&mut world, "ishvael");
    say(
        &mut world,
        &[
            "They say your salt is cursed.",
            "What would make them stop?",
        ],
    );
    meet(&mut world, "pell");
    say(
        &mut world,
        &[
            "About the salt from the Mouth.",
            "There may be something in what they say.",
        ],
    );
    meet(&mut world, "ishvael");
    assert_eq!(attitude(&world, "ishvael"), before - 5);
    assert_eq!(
        outcome(&world, SALT),
        Some(Outcome::Other("fed the suspicion".into()))
    );
}

/// Only winning Tharra sets the flag the rest of Act 1 can ask about, and
/// only terms promised in Donold's name set the other.
#[test]
fn winning_tharra_puts_the_jhoryll_behind_donold() {
    for (answer, ending, change, backs, promised) in [
        (
            "Both things. The toll is yours, and your young men stay home.",
            "promised",
            5,
            true,
            true,
        ),
        (
            "An Audsen left this table before the meat. Donold will sit until the end.",
            "seated",
            5,
            true,
            false,
        ),
        (
            "Nothing. He will not buy his friends.",
            "refused",
            -5,
            false,
            false,
        ),
    ] {
        let mut world = world();
        let before = attitude(&world, "tharra-jhoryll");
        meet(&mut world, "tharra-jhoryll");
        say(
            &mut world,
            &[
                "What would bring the Jhoryll to Donold Audsen?",
                "I walk with him. I can carry a word.",
                "I will bring you an answer.",
                "About Donold, and your seal.",
            ],
        );
        assert!(known(&world, SEAL));
        // The third way in is only there for someone who has seen the book.
        if ending == "seated" {
            assert!(!offered(&world).contains(&answer.to_string()));
            meet(&mut world, "pell");
            say(
                &mut world,
                &[
                    "Has an Audsen ever eaten in this hall?",
                    "Who underlined it?",
                ],
            );
            meet(&mut world, "tharra-jhoryll");
            say(&mut world, &["About Donold, and your seal."]);
        }
        say(&mut world, &[answer]);
        assert_eq!(stage(&world, SEAL), ending);
        assert_eq!(
            attitude(&world, "tharra-jhoryll"),
            before.saturating_add_signed(change)
        );
        assert_eq!(world.flags.contains("jhoryll-backs-donold"), backs);
        assert_eq!(world.flags.contains("jhoryll-promised-terms"), promised);
    }
}

/// Two copper buys the four signs in tonight's sky, all of them and no more.
#[test]
fn mother_wenna_reads_tonights_four_signs_for_two_copper() {
    let mut world = world();
    let purse = world.party_purse();
    meet(&mut world, "mother-wenna");
    say(
        &mut world,
        &["What does a reading cost?", "Here are two coppers."],
    );
    assert_eq!(world.party_purse(), purse - 2);
    assert!(known(&world, AUGURY));
    let signs: Vec<String> = offered(&world)
        .into_iter()
        .filter(|text| text.starts_with("What do you make of"))
        .collect();
    assert_eq!(signs.len(), 4);
    for sign in &signs {
        say(&mut world, &[sign, "And the others?"]);
    }
    say(&mut world, &[&signs[0], "I will take your reading."]);
    assert_eq!(outcome(&world, AUGURY), Some(Outcome::Succeeded));
    assert_eq!(world.party_purse(), purse - 2);
}

/// Whichever reading the player keeps, she gives them one Star Chart, and no
/// second one however often they come back.
#[test]
fn mother_wenna_gives_one_star_chart() {
    let charts = |world: &World| -> u32 {
        let sheets = world.people.iter().filter(|p| p.in_party);
        let items = sheets
            .filter_map(|p| p.sheet.as_ref())
            .flat_map(|s| &s.inventory);
        items
            .filter(|i| i.name == "Star Chart")
            .map(|i| i.count)
            .sum()
    };
    for answer in ["I will take your reading.", "I will keep to the priest's."] {
        let mut world = world();
        assert_eq!(charts(&world), 0);
        meet(&mut world, "mother-wenna");
        say(
            &mut world,
            &["What does a reading cost?", "Here are two coppers."],
        );
        assert_eq!(charts(&world), 0, "not before she has read");
        let sign = offered(&world)
            .into_iter()
            .find(|text| text.starts_with("What do you make of"))
            .unwrap();
        say(&mut world, &[&sign, answer]);
        assert_eq!(charts(&world), 1, "{answer}");
        assert!(world.carries_star_chart());
        meet(&mut world, "mother-wenna");
        assert!(!offered(&world).contains(&"What does a reading cost?".to_string()));
        assert!(!offered(&world).contains(&"I would have my reading now.".to_string()));
        world.apply(Command::EndConversation).unwrap();
        world.apply(Command::Wait { hours: 24 }).unwrap();
        assert_eq!(charts(&world), 1);
    }
}

/// She can read any sign that comes up.
#[test]
fn mother_wenna_has_a_reading_for_every_sign() {
    let world = world();
    let quest = world.quest(AUGURY).unwrap();
    let node = |key: &str| {
        let mut nodes = quest.dialogue.iter().flat_map(|d| &d.nodes);
        nodes.find(|n| n.key == key).unwrap()
    };
    for sign in Akstada::ALL {
        let up = Condition::AkstadaUp(sign);
        let asked: Vec<_> = node("signs")
            .choices
            .iter()
            .filter(|c| c.when == up)
            .collect();
        assert_eq!(asked.len(), 1, "{sign:?}");
        assert!(!node(asked[0].next.as_ref().unwrap()).line.is_empty());
    }
}

/// With no coins there is no reading, and the way in stays open.
#[test]
fn mother_wenna_turns_away_an_empty_purse() {
    let mut world = world();
    for person in &mut world.people {
        if let Some(sheet) = person.sheet.as_mut() {
            sheet
                .inventory
                .retain(|item| !ItemType::COINS.contains(&item.item_type));
        }
    }
    meet(&mut world, "mother-wenna");
    say(&mut world, &["What does a reading cost?"]);
    assert_eq!(offered(&world), ["I cannot spare it."]);
    say(&mut world, &["I cannot spare it."]);
    assert!(offered(&world).contains(&"What does a reading cost?".to_string()));
    assert!(!known(&world, AUGURY));
}
