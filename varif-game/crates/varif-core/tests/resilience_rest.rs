//! A night's rest restores drained resilience: 5 beside a camp fire, 15 in a
//! bed, and never past the most a person can have (rites and wards, P1).

use varif_core::text::event_line;
use varif_core::{
    load_world, Command, Event, GameMinutes, ItemType, MemberResilience, PersonId, Replay, SiteId,
    SiteKind, World,
};

mod common;
use common::FIRST_LEG;

fn first_leg() -> World {
    load_world(FIRST_LEG).expect("the first leg data should load")
}

fn drain(world: &mut World, pylgrym: u32, donold: u32) {
    for (key, value) in [("pylgrym", pylgrym), ("donold", donold)] {
        let person = world.people.iter_mut().find(|p| p.key == key).unwrap();
        person.sheet.as_mut().unwrap().resilience = value;
    }
}

fn resilience(world: &World) -> (u32, u32) {
    let of = |key: &str| {
        let person = world.people.iter().find(|p| p.key == key).unwrap();
        person.sheet.as_ref().unwrap().resilience
    };
    (of("pylgrym"), of("donold"))
}

fn restored(events: &[Event]) -> Option<&Vec<MemberResilience>> {
    events.iter().find_map(|event| match event {
        Event::ResilienceRestored { resilience } => Some(resilience),
        _ => None,
    })
}

fn camp_on_the_road(world: &mut World) {
    let falls = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(1);
    world.apply(Command::Travel { to: falls, time }).unwrap();
    world.apply(Command::MakeCamp).unwrap();
}

fn walk_to(world: &mut World, kind: SiteKind) {
    let place = world.place(world.party_at).unwrap();
    let index = place.sites.iter().position(|site| site.kind == kind);
    let to = SiteId(index.unwrap() as u32);
    world.apply(Command::Walk { to }).unwrap();
}

#[test]
fn a_night_by_the_fire_restores_five_up_to_the_most() {
    let mut world = first_leg();
    camp_on_the_road(&mut world);
    drain(&mut world, 40, 97);
    let events = world.apply(Command::Rest).unwrap();
    assert_eq!(resilience(&world), (45, 100));
    let members = restored(&events).expect("the night restored resilience");
    assert_eq!(
        members,
        &vec![
            MemberResilience {
                person: PersonId(0),
                resilience: 45
            },
            MemberResilience {
                person: PersonId(1),
                resilience: 100
            },
        ]
    );
    let event = Event::ResilienceRestored {
        resilience: members.clone(),
    };
    let line = event_line(&world, &event);
    assert!(
        line.contains("The Pylgrym 45") && line.contains("Audsen 100"),
        "{line}"
    );

    // Only those who gained are named, and a night that restores nothing
    // says nothing. The Hearth Stone lets the Pylgrym's go to 110.
    drain(&mut world, 110, 60);
    let events = world.apply(Command::Rest).unwrap();
    assert_eq!(restored(&events).unwrap().len(), 1);
    drain(&mut world, 110, 100);
    let events = world.apply(Command::Rest).unwrap();
    assert_eq!(restored(&events), None);
}

#[test]
fn a_camp_without_a_fire_still_costs_five() {
    let mut world = first_leg();
    for person in &mut world.people {
        if let Some(sheet) = person.sheet.as_mut() {
            sheet
                .inventory
                .retain(|item| item.item_type != ItemType::Wood);
        }
    }
    camp_on_the_road(&mut world);
    drain(&mut world, 40, 3);
    let events = world.apply(Command::Rest).unwrap();
    assert_eq!(resilience(&world), (35, 0));
    assert_eq!(restored(&events), None);
}

#[test]
fn a_night_in_a_bed_restores_fifteen_up_to_the_most() {
    let mut world = first_leg();
    walk_to(&mut world, SiteKind::Inn);
    drain(&mut world, 40, 90);
    let events = world.apply(Command::Sleep).unwrap();
    assert_eq!(resilience(&world), (55, 100));
    assert_eq!(restored(&events).unwrap().len(), 2);

    // A residence is a bed too.
    let site = world.party_site.unwrap();
    let at = world.party_at.index();
    world.places[at].sites[site.0 as usize].kind = SiteKind::Residence;
    world.apply(Command::Sleep).unwrap();
    assert_eq!(resilience(&world), (70, 100));
}

#[test]
fn a_replayed_rest_matches() {
    let mut world = first_leg();
    drain(&mut world, 40, 50);
    let mut replay = Replay::new(&world);
    let falls = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(1);
    for command in [
        Command::Travel { to: falls, time },
        Command::MakeCamp,
        Command::Rest,
        Command::Rest,
    ] {
        replay.apply(&mut world, command).unwrap();
    }
    assert_eq!(resilience(&world), (50, 60));
    assert_eq!(replay.replay().unwrap(), world);
}
