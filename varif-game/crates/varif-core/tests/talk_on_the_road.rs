//! Followers talk wherever the party is: in camp, on the road, and off it.

mod common;

use varif_core::staying::FAR_FROM_ROAD;
use varif_core::{
    load_world_with, Command, CommandError, DebugCommand, Event, GameMinutes, OffRoad, PersonId,
    World, WorldCell, MIN_ATTITUDE,
};

const FACTIONS: &str = include_str!("../../../data/factions.ron");
const COMPANIONS: [&str; 6] = [
    "donold",
    "maikah-umbryhelm",
    "ythinyx",
    "bleyk",
    "jhonnohj",
    "lukrun",
];

/// The player with only `key` along, two hours out of town.
fn on_the_road_with(key: &str) -> (World, PersonId) {
    let mut world = load_world_with(common::FIRST_LEG, Some(FACTIONS), &common::people()).unwrap();
    common::without_encounters(&mut world);
    let person = world.person_by_key(key).unwrap();
    if !world.person(person).unwrap().in_party {
        debug(&mut world, DebugCommand::JoinParty { person });
    }
    debug(&mut world, DebugCommand::Provision { days: 5 });
    let to = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(2);
    world.apply(Command::Travel { to, time }).unwrap();
    assert!(world.away());
    (world, person)
}

fn debug(world: &mut World, command: DebugCommand) {
    world.apply(Command::Debug(command)).unwrap();
}

/// Opens a talk with `person` and ends it again.
fn talk(world: &mut World, person: PersonId) {
    let events = world.apply(Command::Interact { person });
    let events = events.unwrap_or_else(|why| panic!("{}: {why}", world.people[person.index()].key));
    let opened =
        |e: &Event| matches!(e, Event::ConversationOpened { person: p, .. } if *p == person);
    assert!(events.iter().any(opened), "{events:?}");
    assert!(!world.dialogue_options(person).is_empty());
    world.apply(Command::EndConversation).unwrap();
}

#[test]
fn every_companion_talks_on_the_road_and_in_camp() {
    for key in COMPANIONS {
        let (mut world, person) = on_the_road_with(key);
        talk(&mut world, person);
        world.apply(Command::MakeCamp).unwrap();
        talk(&mut world, person);
        // As often as the player likes.
        talk(&mut world, person);
    }
}

/// A word in camp is not the evening's talk by the fire, which is still
/// there to be had, and can be sat down to after.
#[test]
fn a_word_in_camp_does_not_spend_the_evening() {
    let (mut world, person) = on_the_road_with("donold");
    world.apply(Command::MakeCamp).unwrap();
    let before = (world.evening_page(), world.talks_told.clone());
    talk(&mut world, person);
    assert_eq!((world.evening_page(), world.talks_told.clone()), before);
}

/// However little they think of the player, someone who still follows them
/// answers, and does not draw on them.
#[test]
fn a_follower_never_fights_over_a_word() {
    let (mut world, person) = on_the_road_with("donold");
    let index = MIN_ATTITUDE;
    world.apply(Command::SetAttitude { person, index }).unwrap();
    talk(&mut world, person);
    assert!(world.fight.is_none());
}

/// Nobody but the company is there, though the last town is still where the
/// party was.
#[test]
fn nobody_else_is_near_on_the_road() {
    let (mut world, _) = on_the_road_with("donold");
    let others: Vec<PersonId> = (0..world.people.len() as u32).map(PersonId).collect();
    for person in others {
        let them = world.person(person).unwrap();
        if them.in_party || them.sheet.is_none() {
            continue;
        }
        let refused = world.apply(Command::Interact { person });
        assert_eq!(refused, Err(CommandError::NotHere));
    }
}

/// Deep in open country they talk, but can't be sent off alone.
#[test]
fn nobody_is_sent_away_in_the_wild() {
    let (mut world, person) = on_the_road_with("bleyk");
    world.off_road = Some(OffRoad {
        cell: WorldCell::new(FAR_FROM_ROAD as i32, 0),
        stepped_off: Some(WorldCell::new(0, 0)),
        left: world.journey.take().unwrap(),
        carry: 0,
        last_encounter_roll: None,
    });
    assert!(!world.can_part());
    talk(&mut world, person);
    world.apply(Command::Interact { person }).unwrap();
    // Everything he offers, down to the last word of it.
    let mut refused = false;
    let mut ways = vec![world];
    for _ in 0..4 {
        for at in std::mem::take(&mut ways) {
            for line in 0..at.dialogue_options(person).len() {
                let mut on = at.clone();
                match on.apply(Command::Say { line }) {
                    Ok(_) if on.conversation.is_some() => ways.push(on),
                    Ok(_) => assert!(on.person(person).unwrap().in_party),
                    Err(CommandError::ActionFailed(_)) => refused = true,
                    Err(why) => panic!("{why}"),
                }
            }
        }
    }
    assert!(refused, "he was never asked to go");
}
