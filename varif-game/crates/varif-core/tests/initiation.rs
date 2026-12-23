//! The rite of initiation at Yhlgrym (Rites and Wards design, step P7).
//! `sthepenhall_quests.rs` plays it, as it does every quest, to every ending
//! that talk leads to.

use varif_core::combat::{Severity, Wound};
use varif_core::{
    load_world_with_quests, read_quests_dir, stand_before, Command, Event, FactionId, Outcome,
    PersonId, World,
};

mod common;

const RITE: &str = "yhlgrym-initiation";
const PAIR: [&str; 2] = ["elyssa-jhoryll", "keit-price"];
const PRIEST: &str = "hylvannus-ohtys";
const WALK: &str = "Walk with us.";
const ASK: &str = "Tell me about the rite of initiation.";
const OATH: &str = "So begins the rites of initiation.";
const WITNESS: &str = "With Elyssa Jhoryll and Keit Price. I am here to witness.";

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

fn stage(world: &World) -> &str {
    &world.quest_state(RITE).unwrap().stage
}

fn outcome(world: &World) -> Option<Outcome> {
    world.quest_state(RITE).unwrap().outcome.clone()
}

fn meet(world: &mut World, key: &str) {
    let id = person(world, key);
    stand_before(world, id);
    // Someone in the party is already here, whoever else is talking.
    if world.conversation.is_some() {
        world.apply(Command::EndConversation).unwrap();
    }
    world.apply(Command::Interact { person: id }).unwrap();
}

fn offered(world: &World) -> Vec<String> {
    let id = world.conversation.expect("in a conversation");
    let options = world.dialogue_options(id);
    options.into_iter().map(|o| o.text).collect()
}

fn say(world: &mut World, answers: &[&str]) -> Vec<Event> {
    let mut events = Vec::new();
    for answer in answers {
        let options = offered(world);
        let line = options
            .iter()
            .position(|text| text == answer)
            .unwrap_or_else(|| panic!("\"{answer}\" is not offered: {options:?}"));
        events.extend(world.apply(Command::Say { line }).unwrap());
    }
    events
}

fn wounds(world: &World) -> Vec<Wound> {
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_ref().unwrap();
    sheet.wounds.clone()
}

fn knows_litany(world: &World) -> bool {
    let player = world.player_id().unwrap();
    world.people[player.index()].sheet.as_ref().unwrap().litany
}

fn ecumenci(world: &World) -> u32 {
    world.hostility_toward(&FactionId::ECUMENCI, &FactionId::PLAYER)
}

/// Dies, and the quests hear of it.
fn dies(world: &mut World, key: &str) {
    let id = person(world, key);
    world.people[id.index()].dead = true;
    world.people[id.index()].in_party = false;
    world.run_quests(&[]);
}

/// The pair walk with the party.
fn with_the_pair() -> World {
    let mut world = world();
    meet(&mut world, PAIR[0]);
    let come = "Then come with us. We can go by Yhlgrym.";
    say(&mut world, &["Where are you bound?", come, WALK]);
    meet(&mut world, PAIR[1]);
    say(&mut world, &["Will you walk to Yhlgrym with us?", WALK]);
    for key in PAIR {
        assert!(world.people[person(&world, key).index()].in_party);
    }
    world
}

fn witness(world: &mut World) {
    meet(world, PRIEST);
    say(world, &[ASK, WITNESS, OATH]);
}

fn betrothed() -> World {
    let mut world = world();
    world.flags.insert("pylgrym-betrothed".to_string());
    world
}

fn swear(world: &mut World) {
    meet(world, PRIEST);
    say(
        world,
        &[ASK, "With my betrothed.", "Here is my hand.", OATH],
    );
}

fn feasts(world: &mut World) {
    for (night, which) in ["first", "second", "third", "fourth", "last"]
        .into_iter()
        .enumerate()
    {
        assert_eq!(stage(world), format!("night-{}", night + 1));
        let day = world.date;
        meet(world, PRIEST);
        let answer = if which == "third" {
            "I will not forget it."
        } else {
            "I am listening."
        };
        say(
            world,
            &[&format!("I will sit at the {which} feast."), answer],
        );
        assert_eq!(world.hour, 22);
        assert_eq!(world.date.days_since(day), u32::from(night > 0));
        assert_eq!(knows_litany(world), night >= 2, "after the {which} feast");
    }
}

#[test]
fn a_witness_takes_no_wound_and_learns_the_litany_on_the_third_night() {
    let mut world = with_the_pair();
    let before = ecumenci(&world);
    witness(&mut world);
    assert_eq!(world.hour, 8);
    assert_eq!(wounds(&world), []);
    assert_eq!(ecumenci(&world), before + 5);
    assert!(!world.flags.contains("pylgrym-sworn"));
    feasts(&mut world);
    assert_eq!(stage(&world), "witnessed");
    assert!(outcome(&world).is_some());
    // The pair go their own way when told to.
    for key in PAIR {
        meet(&mut world, key);
        say(
            &mut world,
            &["What will you do now?", "Go well, both of you."],
        );
        assert!(!world.people[person(&world, key).index()].in_party);
    }
}

#[test]
fn a_betrothed_pylgrym_swears_and_carries_a_light_wound_for_three_days() {
    let mut world = betrothed();
    let before = ecumenci(&world);
    swear(&mut world);
    let cut = Wound {
        severity: Severity::Light,
        days_left: 3,
        tended: 0,
    };
    assert_eq!(wounds(&world), [cut]);
    assert_eq!(ecumenci(&world), before + 10);
    assert!(world.flags.contains("pylgrym-sworn"));
    assert_eq!(stage(&world), "night-1");
    feasts(&mut world);
    assert_eq!(wounds(&world), [], "four midnights on");
    assert_eq!(stage(&world), "sworn");
    assert_eq!(outcome(&world), Some(Outcome::Succeeded));
    // Once is enough.
    meet(&mut world, PRIEST);
    assert!(!offered(&world).contains(&ASK.to_string()));
}

#[test]
fn someone_alone_has_no_place_in_the_rite() {
    let mut world = world();
    meet(&mut world, PRIEST);
    say(&mut world, &[ASK]);
    assert_eq!(offered(&world), ["I have come alone."]);
    say(&mut world, &["I have come alone.", "I understand."]);

    // Nor does one of the pair without the other.
    let mut world = with_the_pair();
    meet(&mut world, PAIR[1]);
    say(&mut world, &["We should part here.", "Go back, then."]);
    meet(&mut world, PRIEST);
    say(&mut world, &[ASK]);
    assert!(!offered(&world).contains(&WITNESS.to_string()));
}

/// Forswearing works at a feast and long after them.
#[test]
fn forswearing_turns_the_ecumenci_against_the_player() {
    for late in [false, true] {
        let mut world = betrothed();
        swear(&mut world);
        if late {
            feasts(&mut world);
        }
        meet(&mut world, PRIEST);
        say(
            &mut world,
            &["I want to be free of my oath.", "I forswear the oath."],
        );
        assert_eq!(ecumenci(&world), 0);
        assert!(!world.flags.contains("pylgrym-sworn"));
        assert!(world.flags.contains("pylgrym-anathema"));
        assert_eq!(stage(&world), if late { "sworn" } else { "forsworn" });
    }
    // Someone who only stood witness has no oath to break.
    let mut world = with_the_pair();
    witness(&mut world);
    meet(&mut world, PRIEST);
    assert!(!offered(&world).contains(&"I want to be free of my oath.".to_string()));
}

#[test]
fn feasts_left_alone_for_two_days_are_over() {
    let mut world = with_the_pair();
    witness(&mut world);
    world.apply(Command::Wait { hours: 24 }).unwrap();
    assert_eq!(stage(&world), "night-1");
    world.apply(Command::Wait { hours: 24 }).unwrap();
    assert_eq!(stage(&world), "witnessed");
}

/// Nobody who never goes near the pair or the Krypt hears of any of it.
#[test]
fn staying_away_leaves_no_trace() {
    let mut world = world();
    for _ in 0..30 {
        world.apply(Command::Wait { hours: 24 }).unwrap();
    }
    assert_eq!(stage(&world), "waiting");
    assert!(world.journal().iter().all(|q| q.key != RITE));
}

/// Either of the pair may die, before or after they join.
#[test]
fn a_death_in_the_pair_ends_their_quest_and_not_the_rite() {
    for start in [world as fn() -> World, with_the_pair] {
        for (dead, left) in [(PAIR[0], PAIR[1]), (PAIR[1], PAIR[0])] {
            let mut world = start();
            dies(&mut world, dead);
            assert_eq!(stage(&world), "parted");
            assert!(outcome(&world).is_some());
            let joined = world.people[person(&world, left).index()].in_party;
            meet(&mut world, left);
            say(&mut world, &["I am sorry for your loss."]);
            assert_eq!(offered(&world).contains(&"Go home.".to_string()), joined);
            // A betrothed Pylgrym still has their own rite, feasts and all.
            world.flags.insert("pylgrym-betrothed".to_string());
            swear(&mut world);
            feasts(&mut world);
            assert_eq!(outcome(&world), Some(Outcome::Succeeded));
        }
    }
}

#[test]
fn without_the_hylvannus_there_is_no_rite_but_an_oath_stands() {
    for start in [world as fn() -> World, with_the_pair] {
        let mut world = start();
        dies(&mut world, PRIEST);
        assert_eq!(stage(&world), "empty-seat");
        meet(&mut world, PAIR[0]);
        say(&mut world, &["The Hylvannus is dead. What will you do?"]);
    }
    let mut world = betrothed();
    swear(&mut world);
    dies(&mut world, PRIEST);
    assert_eq!(stage(&world), "sworn");
    assert!(world.flags.contains("pylgrym-sworn"));
}
