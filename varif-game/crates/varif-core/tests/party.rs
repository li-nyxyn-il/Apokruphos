//! Tests for followers: who travels with the party, and recruiting more.

use varif_core::{
    load_world, time_on_foot, Command, CommandError, Event, FactionId, GameMinutes, PersonId, World,
};

mod common;
use common::FIRST_LEG;

/// The real data, with no road encounters to stop the walks these tests
/// take.
fn first_leg() -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    world
}

fn person(world: &World, key: &str) -> PersonId {
    let index = world
        .people
        .iter()
        .position(|p| p.key == key)
        .expect("the person should exist");
    PersonId(index as u32)
}

/// Walks to each stop in turn, eight hours at a time.
fn walk(world: &mut World, stops: &[&str]) -> Vec<Event> {
    let mut events = Vec::new();
    for stop in stops {
        let to = world.find_place(stop).expect("the stop should exist");
        loop {
            let left = if let Some(journey) = world.journey {
                journey.left()
            } else if world.party_at == to {
                break;
            } else {
                world
                    .road_between(world.party_at, to)
                    .expect("the road should exist")
                    .length
            };
            if left.is_zero() {
                break;
            }
            events.extend(
                world
                    .apply(Command::Travel {
                        to,
                        time: time_on_foot(left).min(GameMinutes::from_hours(8)),
                    })
                    .expect("the road should exist"),
            );
            if world.journey.is_none() {
                break;
            }
        }
    }
    events
}

fn offers(events: &[Event]) -> Vec<PersonId> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::RecruitOffered { person, .. } => Some(*person),
            _ => None,
        })
        .collect()
}

#[test]
fn donold_audsen_travels_with_the_party_from_the_start() {
    let mut world = first_leg();
    let donold = person(&world, "donold");
    let sheet = world.person(donold).unwrap().sheet.as_ref().unwrap();
    assert_eq!(world.person(donold).unwrap().name, "Donold Audsen");
    assert!(world.person(donold).unwrap().in_party);
    assert!(sheet.role.is_follower());
    assert_eq!(sheet.primary, FactionId::AUDSEN);
    assert!(sheet.belongs_to(&FactionId::PLAYER));

    walk(&mut world, &["falls"]);
    assert_eq!(world.person(donold).unwrap().at, world.party_at);
}

#[test]
fn kraiark_jhonnohj_waits_in_yhlgrym() {
    let world = first_leg();
    let jhonnohj = person(&world, "jhonnohj");
    let him = world.person(jhonnohj).unwrap();
    assert_eq!(him.name, "Kraiark Jhonnohj");
    assert!(!him.in_party);
    assert!(him.recruitable);
    assert_eq!(him.at, world.find_place("yhlgrym").unwrap());
    let krypt = world.place(him.at).unwrap().find_site("krypt").unwrap();
    assert_eq!(him.site, Some(krypt));
    assert!(!him.sheet.as_ref().unwrap().role.is_follower());
}

#[test]
fn entering_yhlgrym_asks_about_jhonnohj_each_time() {
    let mut world = first_leg();
    let jhonnohj = person(&world, "jhonnohj");

    // Nobody at the falls can join.
    let events = walk(&mut world, &["falls"]);
    assert!(offers(&events).is_empty());

    // Coming back into Yhlgrym, the offer comes after the gate, and only
    // the deed of reaching the city after it.
    let events = walk(&mut world, &["yhlgrym"]);
    assert_eq!(offers(&events), [jhonnohj]);
    assert!(matches!(
        events[events.len() - 3..],
        [
            Event::EnteredBy { .. },
            Event::RecruitOffered { .. },
            Event::DeedDone { .. }
        ]
    ));

    // Answering no needs no command: he stays, and is asked again next time.
    let events = walk(&mut world, &["falls", "yhlgrym"]);
    assert_eq!(offers(&events), [jhonnohj]);
    assert!(!world.person(jhonnohj).unwrap().in_party);
}

#[test]
fn recruiting_jhonnohj_makes_him_a_follower() {
    let mut world = first_leg();
    let jhonnohj = person(&world, "jhonnohj");
    walk(&mut world, &["falls", "yhlgrym"]);

    let events = world.apply(Command::Recruit { person: jhonnohj }).unwrap();
    assert_eq!(
        events,
        [Event::Recruited {
            person: jhonnohj,
            at: world.party_at,
            on: world.date
        }]
    );
    let him = world.person(jhonnohj).unwrap();
    assert!(him.in_party);
    assert!(!him.recruitable);
    let sheet = him.sheet.as_ref().unwrap();
    assert!(sheet.role.is_follower());
    assert_eq!(sheet.primary, FactionId::ECUMENCI);
    assert!(sheet.belongs_to(&FactionId::PLAYER));
    assert_eq!(world.party().count(), 3);

    // He walks with the party, and is not offered again.
    let events = walk(&mut world, &["falls", "yhlgrym"]);
    assert!(offers(&events).is_empty());
    assert_eq!(world.person(jhonnohj).unwrap().at, world.party_at);

    // A save keeps him in the party.
    let loaded = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(loaded, world);
}

#[test]
fn a_bad_recruit_is_refused() {
    let mut world = first_leg();
    let jhonnohj = person(&world, "jhonnohj");
    let donold = person(&world, "donold");

    walk(&mut world, &["falls"]);
    let before = world.clone();
    assert_eq!(
        world.apply(Command::Recruit { person: jhonnohj }),
        Err(CommandError::NotHere)
    );
    assert_eq!(
        world.apply(Command::Recruit { person: donold }),
        Err(CommandError::AlreadyInParty)
    );
    assert_eq!(
        world.apply(Command::Recruit {
            person: PersonId(99)
        }),
        Err(CommandError::UnknownPerson(PersonId(99)))
    );
    assert_eq!(world, before, "a refused command must change nothing");
}

#[test]
fn someone_who_will_not_join_is_refused() {
    let text = r#"(
        start: (year: 192, month: 1, day: 1, seed: 1, party_at: "inn"),
        places: [(key: "inn", name: "Inn", kind: Town)],
        people: [(key: "keeper", name: "Keeper", title: "Innkeeper", at: "inn")],
    )"#;
    let mut world = load_world(text).unwrap();
    assert!(world.recruit_offers().is_empty());
    assert_eq!(
        world.apply(Command::Recruit {
            person: PersonId(0)
        }),
        Err(CommandError::NotRecruitable)
    );
}
