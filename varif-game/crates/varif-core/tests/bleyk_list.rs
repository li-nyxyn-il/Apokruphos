//! "The List", Bleyk's own quest (plan track T12), played at the fire to each
//! of its endings.

mod common;
use common::own_quest::{self, camp_with, like, move_near, nights, who};
use varif_core::{Command, Event, Outcome, Reason, World};

const QUEST: &str = "bleyk-list";
const HIM: &str = "bleyk";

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

fn spend(world: &mut World, deed: &str) {
    let command = Command::DoAtNight {
        quest: QUEST.to_string(),
        deed: deed.to_string(),
    };
    let page = world.evening_page().unwrap();
    assert!(page.choices.iter().any(|choice| choice.command == command));
    let events = world.apply(command).unwrap();
    let told = |e: &Event| matches!(e, Event::DoneAtNight { .. });
    assert!(events.iter().any(told), "{events:?}");
}

/// Sleeps until the quest is at that stage.
fn until(world: &mut World, key: &str) {
    for _ in 0..10 {
        if stage(world) == key {
            return;
        }
        nights(world, 1);
    }
    panic!("never at {key}, but at {}", stage(world));
}

/// He has shown the list, and it is the evening before he goes.
fn third() -> World {
    let mut world = camp_with(HIM, "drazihaim");
    sit(&mut world, &["Who are they?", "Why show me"]);
    assert_eq!(stage(&world), "third");
    nights(&mut world, 1);
    assert_eq!(stage(&world), "third");
    world
}

/// The evening before the fourth, having gone with him to the third.
fn fourth() -> World {
    let mut world = third();
    spend(&mut world, "went");
    until(&mut world, "fourth");
    world
}

/// The last evening, after holding him back from the fourth or not.
fn last(held: bool) -> World {
    let mut world = fourth();
    if held {
        sit(&mut world, &["Let this one go", "asking anyway"]);
    } else {
        spend(&mut world, "went");
    }
    until(&mut world, "last");
    world
}

fn ended(world: &World, key: &str, outcome: Outcome) {
    assert_eq!(stage(world), key);
    assert_eq!(world.quest_state(QUEST).unwrap().outcome, Some(outcome));
}

fn named() -> Outcome {
    Outcome::Other("your name is on the list".to_string())
}

fn with_us(world: &World) -> bool {
    world.person(who(world, HIM)).unwrap().in_party
}

#[test]
fn he_shows_it_to_those_he_thinks_well_of() {
    let mut world = camp_with(HIM, "drazihaim");
    assert!(ready(&world, QUEST));
    like(&mut world, HIM, 60);
    assert!(!ready(&world, QUEST));
    like(&mut world, HIM, 70);
    let mut far = world.clone();
    move_near(&mut far, "sthepenhall");
    assert!(!ready(&far, QUEST));
    sit(&mut world, &["Put it away"]);
    assert_eq!(stage(&world), "waiting");
}

/// He goes alone if nobody says or does anything, and ends it alone too.
#[test]
fn left_to_himself_he_finishes_it() {
    let mut world = third();
    sit(&mut world, &["I won't stop you"]);
    for key in ["after-third", "fourth", "after-fourth", "last", "finished"] {
        until(&mut world, key);
    }
    ended(&world, "finished", Outcome::Succeeded);
    assert!(with_us(&world));
}

#[test]
fn held_back_once_he_can_burn_it() {
    let mut world = last(true);
    like(&mut world, HIM, 40);
    sit(&mut world, &["Burn it", "Put it in the fire"]);
    let burned = Outcome::Other("the list was burned".to_string());
    ended(&world, "burned", burned);
    let him = world.person(who(&world, HIM)).unwrap();
    assert_eq!(him.follows_for, Some(Reason::Bond));
}

/// Someone who stood by for all of it has to be dear to him.
#[test]
fn never_held_back_he_may_not_know_how() {
    let mut world = last(false);
    let mut dear = world.clone();
    like(&mut dear, HIM, 75);
    sit(&mut dear, &["Burn it", "Put it in the fire"]);
    assert_eq!(stage(&dear), "burned");

    like(&mut world, HIM, 74);
    sit(&mut world, &["Burn it", "Then finish it"]);
    ended(&world, "finished", Outcome::Succeeded);
}

#[test]
fn standing_in_his_way_puts_your_name_on_it() {
    let mut world = last(false);
    sit(&mut world, &["you'll find me on it"]);
    assert_eq!(stage(&world), "leaving");
    nights(&mut world, 1);
    ended(&world, "named", named());
    assert!(!with_us(&world));
}

/// He takes a warning to the fourth badly. Whoever says so to his face keeps
/// his company, and goes on the list all the same.
#[test]
fn a_warning_is_found_out() {
    let mut world = fourth();
    spend(&mut world, "warned");
    assert_eq!(stage(&world), "warned");
    until(&mut world, "caught");

    let mut owned = world.clone();
    sit(&mut owned, &["It was me"]);
    ended(&owned, "sixth", named());
    nights(&mut owned, 1);
    assert!(with_us(&owned));

    let mut lied = world.clone();
    sit(&mut lied, &["He must have heard"]);
    nights(&mut lied, 1);
    ended(&lied, "named", named());
    assert!(!with_us(&lied));

    until(&mut world, "named");
    assert!(!with_us(&world));
}
