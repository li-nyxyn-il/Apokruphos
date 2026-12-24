//! Tongues in conversation (levelling, R3): who the player can talk to, what
//! is left without a shared tongue, and interpreters.

use std::collections::BTreeSet;
use varif_core::text::tongue_note;
use varif_core::tongues::hundredths_at;
use varif_core::{
    load_world_with_quests, read_quests_dir, stand_before, Command, Compare, Condition,
    DebugCommand, Event, PersonId, Tongue, Understanding, World, TALK_LEVEL,
};

mod common;

fn world() -> World {
    let factions = include_str!("../../../data/factions.ron");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/quests");
    let quests = read_quests_dir(&dir).unwrap();
    let mut world = load_world_with_quests(
        common::FIRST_LEG,
        Some(factions),
        &common::people(),
        &quests,
    )
    .unwrap();
    common::without_encounters(&mut world);
    world
}

fn person(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).expect("the person should exist")
}

/// Gives someone these tongues at these levels, and no others.
fn speaks(world: &mut World, key: &str, tongues: &[(Tongue, u32)]) {
    let id = person(world, key);
    let sheet = world.people[id.index()].sheet.as_mut().unwrap();
    sheet.tongues.clear();
    sheet.learning.clear();
    for (tongue, level) in tongues {
        sheet.set_tongue_level(*tongue, *level);
    }
}

fn meet(world: &mut World, key: &str) -> Vec<Event> {
    let id = person(world, key);
    stand_before(world, id);
    world.apply(Command::Interact { person: id }).unwrap()
}

fn offered(world: &World) -> Vec<String> {
    let id = world.conversation.expect("in a conversation");
    let options = world.dialogue_options(id);
    options.into_iter().map(|option| option.text).collect()
}

const WARES: &str = "Show me what you have.";
const CARAVANS: &str = "When does the next caravan leave?";
const GREET: &str = "(Greet them.)";

/// Hest speaks Shentz. A Pylgrym with only Koloudian can greet and no more,
/// and is told why. Donold, with both at 3, carries the talk.
#[test]
fn a_koloudian_pylgrym_needs_an_interpreter() {
    let mut world = world();
    speaks(&mut world, "pylgrym", &[(Tongue::Koloudian, 6)]);
    let hest = person(&world, "hest");
    assert_eq!(
        world.understanding(hest),
        Understanding::Pointing { level: 0 }
    );
    meet(&mut world, "hest");
    assert_eq!(offered(&world), [GREET]);
    let note = tongue_note(&world, hest).unwrap();
    assert!(note.contains("Hest speaks Shentz"), "{note}");
    // Greeting changes nothing and can be done again.
    world.apply(Command::Say { line: 0 }).unwrap();
    assert_eq!(offered(&world), [GREET]);
    world.apply(Command::EndConversation).unwrap();

    let both = [(Tongue::Koloudian, 3), (Tongue::Shentz, 3)];
    speaks(&mut world, "donold", &both);
    let donold = person(&world, "donold");
    let through = Understanding::Through {
        interpreter: donold,
        level: 3,
    };
    assert_eq!(world.understanding(hest), through);
    meet(&mut world, "hest");
    assert!(offered(&world).len() > 1);
    let note = tongue_note(&world, hest);
    assert_eq!(note.as_deref(), Some("Donold Audsen interprets."));
    world.apply(Command::EndConversation).unwrap();

    // One of the two a level short, or the interpreter gone, and it is over.
    let short = [(Tongue::Koloudian, 3), (Tongue::Shentz, 2)];
    speaks(&mut world, "donold", &short);
    assert!(!world.understanding(hest).can_talk());
    speaks(&mut world, "donold", &both);
    let leave = DebugCommand::LeaveParty { person: donold };
    world.apply(Command::Debug(leave)).unwrap();
    assert!(!world.understanding(hest).can_talk());
}

#[test]
fn a_shared_tongue_carries_a_talk_from_level_three() {
    let mut world = world();
    let hest = person(&world, "hest");
    for level in 0..=6 {
        speaks(&mut world, "pylgrym", &[(Tongue::Shentz, level)]);
        assert_eq!(world.understanding(hest).level(), level);
        assert_eq!(world.understanding(hest).can_talk(), level >= TALK_LEVEL);
    }
    // The best of several counts, by whoever holds it worse.
    let two = [(Tongue::Shentz, 3), (Tongue::Yhlgori, 5)];
    speaks(&mut world, "pylgrym", &two);
    let both = [(Tongue::Shentz, 6), (Tongue::Yhlgori, 4)];
    speaks(&mut world, "hest", &both);
    let direct = Understanding::Direct {
        tongue: Tongue::Yhlgori,
        level: 4,
    };
    assert_eq!(world.understanding(hest), direct);
    // Someone whose sheet names no tongue asks for none.
    speaks(&mut world, "hest", &[]);
    assert_eq!(world.understanding(hest), Understanding::Unwritten);
}

/// The sample Pylgrym's Shentz and Maphlian are enough, alone, for Donold,
/// everyone a quest talks to, and everyone who lives along the first leg.
#[test]
fn the_sample_pylgrym_can_talk_to_everyone_on_the_way() {
    let world = world();
    let mut asked: BTreeSet<PersonId> = BTreeSet::from([person(&world, "donold")]);
    for quest in &world.quests {
        asked.extend(quest.dialogue.iter().map(|d| person(&world, &d.person)));
    }
    for (index, someone) in world.people.iter().enumerate() {
        let place = &world.place(someone.at).unwrap().key;
        let on_the_way = ["sthepenhall", "falls", "yhlgrym", "khoratzh"];
        if on_the_way.contains(&place.as_str()) && !someone.is_player() {
            asked.insert(PersonId(index as u32));
        }
    }
    for id in asked {
        let direct = matches!(
            world.understanding(id),
            Understanding::Direct { .. } | Understanding::Unwritten
        );
        assert!(direct, "{}", world.person(id).unwrap().name);
    }
    let donold = &world.people[person(&world, "donold").index()];
    let sheet = donold.sheet.as_ref().unwrap();
    assert_eq!(sheet.tongue_level(Tongue::Aphlian), 6);
    assert_eq!(sheet.tongue_level(Tongue::Maphlian), 4);
}

#[test]
fn a_merchant_still_trades_by_pointing() {
    let mut world = world();
    let merchant = world
        .people
        .iter()
        .map(|p| p.key.clone())
        .find(|key| {
            let mut world = world.clone();
            let id = world.person_by_key(key).unwrap();
            stand_before(&mut world, id);
            world.apply(Command::Interact { person: id }).is_ok()
                && offered(&world).contains(&WARES.to_string())
        })
        .expect("a merchant");
    speaks(&mut world, "pylgrym", &[(Tongue::Kamloran, 6)]);
    meet(&mut world, &merchant);
    assert_eq!(offered(&world), [GREET, WARES, CARAVANS]);
    let events = world.apply(Command::Say { line: 1 }).unwrap();
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::WaresShown { .. } | Event::StallShut { .. })));
    // The stall is seen to without leaving the talk, and so is the question
    // about caravans, which comes back to pointing.
    assert_eq!(offered(&world), [GREET, WARES, CARAVANS]);
    world.apply(Command::Say { line: 2 }).unwrap();
    let last = offered(&world).len() - 1;
    world.apply(Command::Say { line: last }).unwrap();
    assert_eq!(offered(&world), [GREET, WARES, CARAVANS]);
}

/// Nobody can be shut out for good: the first talk of each day teaches,
/// understood or not, and the talk that brings level 3 is one.
#[test]
fn greeting_someone_every_day_ends_in_a_conversation() {
    let mut world = world();
    speaks(&mut world, "pylgrym", &[(Tongue::Koloudian, 6)]);
    speaks(&mut world, "donold", &[(Tongue::Aphlian, 6)]);
    for day in 1.. {
        assert!(day <= 40, "still pointing");
        meet(&mut world, "pell");
        let pointing = offered(&world).contains(&GREET.to_string());
        let id = person(&world, "pell");
        assert_eq!(pointing, !world.understanding(id).can_talk());
        world.apply(Command::EndConversation).unwrap();
        if !pointing {
            break;
        }
        world.date = world.date.plus_days(1);
    }
    let sheet = world.player().unwrap().sheet.as_ref().unwrap();
    let taught = sheet.tongues.len() == 1 && sheet.learning.len() == 1;
    assert!(taught && sheet.learning[0].learned >= hundredths_at(3));
}

/// Lines for the learned, and a quest that knows who overheard.
#[test]
fn conditions_ask_how_well_and_through_whom() {
    let mut world = world();
    let hest = person(&world, "hest");
    let learned = Condition::Tongue(Compare::AtLeast(5));
    let heard = |by: Option<&str>| Condition::Interpreted {
        by: by.map(str::to_string),
    };
    assert!(learned.holds(&world, hest));
    assert!(!heard(None).holds(&world, hest));
    speaks(&mut world, "pylgrym", &[(Tongue::Shentz, 4)]);
    assert!(!learned.holds(&world, hest));
    speaks(&mut world, "pylgrym", &[(Tongue::Koloudian, 6)]);
    let both = [(Tongue::Koloudian, 5), (Tongue::Shentz, 6)];
    speaks(&mut world, "donold", &both);
    assert!(learned.holds(&world, hest));
    assert!(heard(None).holds(&world, hest));
    assert!(heard(Some("donold")).holds(&world, hest));
    assert!(!heard(Some("jhonnohj")).holds(&world, hest));
    // Nobody is there to ask in a quest's own guard.
    assert!(!learned.holds_for(&world, None));
}
