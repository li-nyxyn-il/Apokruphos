//! "The Tally", Lukrun's own quest (plan track T12), played at the fire to
//! both of its endings.

mod common;
use common::own_quest::{self, camp_with, like, move_near, nights, who};
use varif_core::{Command, Event, Outcome, Reason, World};

const QUEST: &str = "lukrun-tally";
const HIM: &str = "lukrun";

fn stage(world: &World) -> &str {
    own_quest::stage(world, QUEST)
}

fn sit(world: &mut World, answers: &[&str]) {
    own_quest::sit(world, HIM, answers);
}

fn ready(world: &World, talk: &str) -> bool {
    let mut pool = world.talks().talks.iter();
    world.talk_is_ready(pool.find(|one| one.key == talk).unwrap())
}

fn deed(key: &str) -> Command {
    Command::DoAtNight {
        quest: QUEST.to_string(),
        deed: key.to_string(),
    }
}

fn offered(world: &World, key: &str) -> bool {
    let page = world.evening_page().unwrap();
    page.choices
        .iter()
        .any(|choice| choice.command == deed(key))
}

fn asked() -> World {
    let mut world = camp_with(HIM, "khoratzh");
    sit(&mut world, &["Furs?", "What, then?", "I'll find out"]);
    assert_eq!(stage(&world), "counting");
    world
}

/// All three things found out, an evening each.
fn known() -> World {
    let mut world = asked();
    for key in ["cord", "notches"] {
        nights(&mut world, 1);
        assert!(offered(&world, key));
        let events = world.apply(deed(key)).unwrap();
        let told = |e: &Event| matches!(e, Event::DoneAtNight { .. });
        assert!(events.iter().any(told), "{events:?}");
        assert_eq!(stage(&world), "counting");
    }
    nights(&mut world, 1);
    assert!(!offered(&world, "cord") && !offered(&world, "notches"));
    sit(
        &mut world,
        &["Who did you trap", "When did you last", "Let it be"],
    );
    assert_eq!(stage(&world), "known");
    nights(&mut world, 1);
    world
}

fn reason(world: &World) -> Option<Reason> {
    let him = world.person(who(world, HIM)).unwrap();
    assert!(him.in_party);
    him.follows_for.clone()
}

#[test]
fn he_asks_in_trapping_country_and_can_be_put_off() {
    let mut world = camp_with(HIM, "khoratzh");
    assert!(ready(&world, QUEST));
    like(&mut world, HIM, 60);
    assert!(!ready(&world, QUEST));
    like(&mut world, HIM, 70);
    sit(
        &mut world,
        &["You don't remember?", "What did they", "only a stick"],
    );
    assert_eq!(stage(&world), "waiting");
    nights(&mut world, 1);
    move_near(&mut world, "khoratzh");
    assert!(ready(&world, QUEST));
}

#[test]
fn told_he_cuts_the_notch_and_stays_for_the_player() {
    let through = "I know. And I don't";
    for first in [
        vec!["It counts the times"],
        vec![through, "You asked me to find out"],
    ] {
        let mut world = known();
        assert_eq!(reason(&world), Some(Reason::Wage));
        let mut answers = first;
        answers.extend(["Stay with him", "I'll be here"]);
        sit(&mut world, &answers);
        assert_eq!(stage(&world), "told");
        let outcome = &world.quest_state(QUEST).unwrap().outcome;
        assert_eq!(outcome, &Some(Outcome::Succeeded));
        assert_eq!(reason(&world), Some(Reason::Bond));
    }
}

/// A lie leaves things as they were. Keeping it openly does not.
#[test]
fn he_can_be_spared_it() {
    for (answers, follows) in [
        (vec!["It's only furs"], Reason::Wage),
        (
            vec![
                "I know. And I don't",
                "Tonight you wouldn't",
                "I'll keep it",
            ],
            Reason::Bond,
        ),
    ] {
        let mut world = known();
        sit(&mut world, &answers);
        assert_eq!(stage(&world), "kept");
        let kept = Outcome::Other("he was not told".to_string());
        assert_eq!(world.quest_state(QUEST).unwrap().outcome, Some(kept));
        assert_eq!(reason(&world), Some(follows));
    }
}

/// Nothing is settled by saying nothing, or by breaking off in the middle.
#[test]
fn it_can_wait() {
    let mut world = known();
    sit(&mut world, &["Say nothing yet"]);
    nights(&mut world, 1);
    sit(&mut world, &["It counts the times"]);
    assert_eq!(stage(&world), "known");
    nights(&mut world, 1);
    assert!(ready(&world, "lukrun-tally-known"));
}
