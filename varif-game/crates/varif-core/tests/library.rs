//! Texts and level 7 of a tongue (levelling, R9): what is read at each level,
//! what a Scholar finds, and becoming one.

use std::collections::BTreeMap;
use varif_core::combat::{ActorKey, CombatEvent, Order, Plan, RiteHalf, Side, Standing};
use varif_core::tongues::hundredths_at;
use varif_core::{
    load_world, scholar_needs, text_book, Beyond, Character, Command, CommandError, Condition,
    DebugCommand, Event, MobId, PageAct, PersonId, Text, TextBook, Tongue, World, FLUENT, FORSAKEN,
    SCHOLAR, SCHOLAR_ATTITUDE, TRANSLATION_TEACHES,
};

mod common;
use common::FIRST_LEG;

const YHLGORI: &str = "stand-in-yhlgori";
const TRANSLATED: &str = "stand-in-aphlian";

fn first_leg() -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    world
}

fn debug(world: &mut World, command: DebugCommand) -> Vec<Event> {
    world.apply(Command::Debug(command)).unwrap()
}

fn find(world: &mut World, text: &str) -> Vec<Event> {
    let text = text.to_string();
    debug(world, DebugCommand::FindText { text })
}

fn level(world: &mut World, person: PersonId, tongue: Tongue, level: u32) {
    debug(
        world,
        DebugCommand::SetTongue {
            person,
            tongue,
            level,
        },
    );
}

fn sheet(world: &World) -> &Character {
    world.player().unwrap().sheet.as_ref().unwrap()
}

fn text(key: &str) -> &'static Text {
    text_book().text(key).unwrap()
}

fn study(key: &str) -> Command {
    Command::StudyText {
        text: key.to_string(),
    }
}

/// A Scholar of `tongue` beside the party who thinks this of the player.
fn teacher(world: &mut World, tongue: Tongue, attitude: u32) -> PersonId {
    let id = PersonId(
        world
            .people
            .iter()
            .position(|p| !p.is_player() && !p.in_party && p.sheet.is_some())
            .unwrap() as u32,
    );
    level(world, id, tongue, SCHOLAR);
    let person = &mut world.people[id.index()];
    person.in_party = true;
    if let varif_core::Role::Npc { attitude: now, .. } = &mut person.sheet.as_mut().unwrap().role {
        *now = attitude;
    }
    id
}

#[test]
fn the_book_is_sound() {
    assert_eq!(text_book().check(), Ok(()));
    let bad = r#"(texts: [(key: "a", name: "", tongue: Shentz,
        english: "x", foreign: "one two", gloss: "one")])"#;
    assert!(TextBook::parse(bad).unwrap_err().contains("2 foreign"));
    let bad = r#"(texts: [(key: "a", name: "", tongue: Shentz, scholarly: "",
        english: "x", foreign: "one", gloss: "one", insight: "none")])"#;
    assert!(TextBook::parse(bad).unwrap_err().contains("Insight"));
}

/// A word learned stays learned, everywhere it stands, and each level turns
/// about its own share of the words into English.
#[test]
fn words_come_with_the_level() {
    let words: Vec<String> = (0..1000).map(|i| format!("w{i}")).collect();
    let long = Text {
        foreign: words.join(" "),
        gloss: vec!["known"; 1000].join(" "),
        ..text("stand-in-shentz").clone()
    };
    let known = |learned| -> Vec<bool> {
        let read = long.as_known(learned);
        read.split(' ').map(|word| word == "known").collect()
    };
    let mut before = known(0);
    assert!(!before.contains(&true));
    for level in 1..=5 {
        let learned = hundredths_at(level);
        let now = known(learned);
        assert!(before.iter().zip(&now).all(|(then, now)| now >= then));
        let share = now.iter().filter(|known| **known).count();
        assert!(share.abs_diff(learned as usize * 10) < 50, "{share}");
        before = now;
    }
    assert!(known(100).iter().all(|known| *known));

    // The case and the marks around a word make no difference.
    let again = Text {
        foreign: "w1 W1, (w1) w1.".to_string(),
        gloss: "known known known known".to_string(),
        ..long.clone()
    };
    for learned in 0..=100 {
        let read = again.as_known(learned);
        let count = read.matches("known").count();
        assert!(count == 0 || count == 4, "{read}");
    }
}

#[test]
fn a_native_speaker_reads_the_english_pass() {
    let text = text(YHLGORI);
    assert_eq!(text.read(0), text.foreign);
    assert_ne!(text.read(hundredths_at(5)), text.english);
    assert_eq!(text.read(hundredths_at(FLUENT)), text.english);
}

/// A translated text can be read by anyone and teaches a little, once.
#[test]
fn a_translation_teaches_once() {
    let mut world = first_leg();
    let player = world.player_id().unwrap();
    let book = text(TRANSLATED);
    let person = world.people[player.index()].sheet.as_mut().unwrap();
    person.tongues = vec![Tongue::Shentz];
    person.learning.clear();
    assert_eq!(world.read_text(book), book.english);
    let events = find(&mut world, TRANSLATED);
    let taught = |e: &Event| matches!(e, Event::TongueLearned { .. });
    assert!(events.iter().any(taught));
    assert_eq!(
        sheet(&world).tongue_learned(book.tongue),
        TRANSLATION_TEACHES
    );
    assert!(!find(&mut world, TRANSLATED).iter().any(taught));
    assert!(Condition::HoldsText(TRANSLATED.into()).holds_for(&world, None));
}

/// Only a Scholar can study a text. It takes time, opens the scholarly pass
/// and gives its Insight.
#[test]
fn the_scholarly_pass_gives_an_insight() {
    let mut world = first_leg();
    let player = world.player_id().unwrap();
    find(&mut world, YHLGORI);
    level(&mut world, player, Tongue::Yhlgori, FLUENT);
    let refused = world.apply(study(YHLGORI)).unwrap_err();
    assert_eq!(refused, CommandError::CannotStudyText);
    level(&mut world, player, Tongue::Yhlgori, SCHOLAR);
    let (id, _) = world.library.texts().next().unwrap();
    let pages = world.text_page(id).len();
    let before = world.absolute_minute();
    let events = world.apply(study(YHLGORI)).unwrap();
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::InsightGained { .. })));
    assert!(world.absolute_minute() > before);
    assert_eq!(world.favor.standing(Beyond::Khaska), 1);
    assert_eq!(world.text_page(id).len(), pages + 1);
    let again = world.apply(study(YHLGORI)).unwrap_err();
    assert_eq!(again, CommandError::CannotStudyText);
}

/// An Insight a Beyond would not give is still there after penance.
#[test]
fn a_forsaken_scholar_can_come_back_to_a_text() {
    let mut world = first_leg();
    let player = world.player_id().unwrap();
    find(&mut world, YHLGORI);
    level(&mut world, player, Tongue::Yhlgori, SCHOLAR);
    let set = |standing| DebugCommand::SetFavor {
        beyond: Beyond::Khaska,
        standing,
    };
    debug(&mut world, set(FORSAKEN));
    world.apply(study(YHLGORI)).unwrap();
    assert!(!world.can_study_text(text(YHLGORI)));
    debug(&mut world, set(0));
    assert!(world.can_study_text(text(YHLGORI)));
    world.apply(study(YHLGORI)).unwrap();
    assert_eq!(world.favor.standing(Beyond::Khaska), 1);
}

/// Yhlgori asks for all three, and any other tongue for two.
#[test]
fn a_scholar_needs_a_teacher_a_text_and_a_task() {
    for (tongue, book) in [
        (Tongue::Yhlgori, YHLGORI),
        (Tongue::OldShentz, "stand-in-shentz"),
    ] {
        for has in 0..8 {
            let mut world = first_leg();
            let player = world.player_id().unwrap();
            level(&mut world, player, tongue, FLUENT);
            if has & 1 != 0 {
                teacher(&mut world, tongue, 0);
            }
            if has & 2 != 0 {
                find(&mut world, book);
            }
            if has & 4 != 0 {
                debug(&mut world, DebugCommand::ScholarTask { tongue });
            }
            let enough = has_count(has) >= scholar_needs(tongue);
            assert_eq!(world.can_become_scholar(tongue), enough, "{tongue:?} {has}");
            let done = world.apply(Command::BecomeScholar { tongue });
            assert_eq!(done.is_ok(), enough);
            let now = if enough { SCHOLAR } else { FLUENT };
            assert_eq!(sheet(&world).tongue_level(tongue), now);
            assert_eq!(sheet(&world).check(), Ok(()));
        }
    }
}

fn has_count(has: u32) -> usize {
    has.count_ones() as usize
}

/// Being fluent comes first, and it is the day's lesson.
#[test]
fn a_scholar_is_fluent_first_and_has_one_lesson_a_day() {
    let tongue = Tongue::Yhlgori;
    let mut world = first_leg();
    let player = world.player_id().unwrap();
    find(&mut world, YHLGORI);
    teacher(&mut world, tongue, 0);
    debug(&mut world, DebugCommand::ScholarTask { tongue });
    level(&mut world, player, tongue, 5);
    let become_one = Command::BecomeScholar { tongue };
    let early = world.apply(become_one.clone()).unwrap_err();
    assert_eq!(early, CommandError::NotYetScholar(tongue));
    level(&mut world, player, tongue, FLUENT);
    let today = Some(world.date);
    let person = world.people[player.index()].sheet.as_mut().unwrap();
    person.studied_on = today;
    let twice = world.apply(become_one).unwrap_err();
    assert_eq!(twice, CommandError::AlreadyStudied);
}

/// Someone who does not travel with the player has to think well of them.
#[test]
fn a_stranger_teaches_only_a_friend() {
    let tongue = Tongue::OldShentz;
    let mut world = first_leg();
    let player = world.player_id().unwrap();
    level(&mut world, player, tongue, FLUENT);
    world.hour = 12;
    let everyone = (0..world.people.len()).map(|i| PersonId(i as u32));
    let id = everyone
        .filter(|id| {
            let person = &world.people[id.index()];
            !person.is_player() && !person.in_party && person.sheet.is_some()
        })
        .collect::<Vec<_>>()
        .into_iter()
        .find(|id| {
            let person = &world.people[id.index()];
            let (place, site) = (person.at, person.site);
            debug(&mut world, DebugCommand::Teleport { place, site });
            world.nearby_npcs().contains(id)
        })
        .expect("somebody can be stood beside");
    level(&mut world, id, tongue, SCHOLAR);
    for (attitude, teaches) in [(SCHOLAR_ATTITUDE - 1, false), (SCHOLAR_ATTITUDE, true)] {
        let set = Command::SetAttitude {
            person: id,
            index: attitude,
        };
        world.apply(set).unwrap();
        let steps = world.scholar_steps(tongue).unwrap();
        assert_eq!(steps.teacher == Some(id), teaches, "{attitude}");
    }
}

/// The reversal spoken correctly at a spirit is the task of Yhlgori, and the
/// naming alone is not.
#[test]
fn the_reversal_in_a_fight_is_the_task_of_yhlgori() {
    let mut done = 0;
    for day in 0..12 {
        let mut world = first_leg();
        world.hour = 23;
        world.date = world.date.plus_days(day);
        let player = world.player_id().unwrap();
        level(&mut world, player, Tongue::Yhlgori, FLUENT);
        let person = world.people[player.index()].sheet.as_mut().unwrap();
        person.learn_litany();
        let mob = MobId::new("mahni");
        world.apply(Command::MeetMobs { mob, count: 1 }).unwrap();
        for _ in 0..12 {
            let Some(active) = world.fight.as_ref() else {
                break;
            };
            let me = active.people.iter().find(|(_, id)| **id == player);
            let me = *me.unwrap().0;
            let fighters = active.fight.fighters.values();
            let foe = fighters
                .filter(|f| f.side != Side::PARTY && f.standing == Standing::Up)
                .map(|f| f.key)
                .next();
            let Some(foe) = foe else { break };
            let plans = BTreeMap::from([(me, rite_at(foe))]);
            let Ok(events) = world.apply(Command::SubmitPlans { plans }) else {
                break;
            };
            let reversed = events.iter().any(|event| match event {
                Event::FightRound { events, .. } => events.iter().any(|e| {
                    matches!(
                        e,
                        CombatEvent::RiteResolved {
                            actor,
                            half: RiteHalf::Reversal,
                            correct: true,
                            ..
                        } if *actor == me
                    )
                }),
                _ => false,
            });
            assert_eq!(world.library.tasks.contains(&Tongue::Yhlgori), reversed);
            if reversed {
                done += 1;
                break;
            }
        }
    }
    assert!(done > 0, "no rite was spoken to its end");
}

fn rite_at(target: ActorKey) -> Plan {
    Plan::of([Order::Rite { target }])
}

#[test]
fn a_save_keeps_the_library_and_an_old_one_loads() {
    let mut world = first_leg();
    let player = world.player_id().unwrap();
    let old = ron::to_string(&world).unwrap();
    assert!(!old.contains("library:") && !old.contains("scholar:"));
    assert!(ron::from_str::<World>(&old).unwrap().library.is_empty());
    find(&mut world, YHLGORI);
    let tongue = Tongue::Yhlgori;
    debug(&mut world, DebugCommand::ScholarTask { tongue });
    level(&mut world, player, tongue, SCHOLAR);
    let back = ron::from_str::<World>(&ron::to_string(&world).unwrap()).unwrap();
    assert_eq!(back.library, world.library);
    assert_eq!(sheet(&back).tongue_level(tongue), SCHOLAR);
}

/// The page lists the texts, says what a Scholar needs and offers it.
#[test]
fn the_page_offers_reading_study_and_mastery() {
    let tongue = Tongue::Yhlgori;
    let mut world = first_leg();
    let player = world.player_id().unwrap();
    find(&mut world, YHLGORI);
    level(&mut world, player, tongue, FLUENT);
    let acts = |world: &World| -> Vec<PageAct> {
        let page = world.pylgrym_page();
        let rows = page.into_iter().flat_map(|section| section.rows);
        rows.flat_map(|row| row.acts).collect()
    };
    let (id, _) = world.library.texts().next().unwrap();
    assert!(acts(&world).contains(&PageAct::Read(id)));
    assert!(!acts(&world).contains(&PageAct::Master(tongue)));
    teacher(&mut world, tongue, 0);
    debug(&mut world, DebugCommand::ScholarTask { tongue });
    assert!(acts(&world).contains(&PageAct::Master(tongue)));
    assert!(!acts(&world).contains(&PageAct::StudyText(id)));
    let master = PageAct::Master(tongue).command().unwrap();
    world.apply(master).unwrap();
    assert!(acts(&world).contains(&PageAct::StudyText(id)));
    assert_eq!(PageAct::Read(id).command(), None);
    world.library.held.clear();
    assert!(world.text_page(id).is_empty());
}
