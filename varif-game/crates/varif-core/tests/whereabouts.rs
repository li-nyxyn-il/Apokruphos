//! NPCs are found where their schedule says (Casimir, 1 Dec 2026): who is
//! nearby, who can be talked to and who offers to join all read the
//! schedule, and fall back to the stored post only when there is none.

mod common;
use common::FIRST_LEG;
use varif_core::{
    load_world, Command, CommandError, Event, PersonId, RoadLeg, Schedule, Span, Whereabouts, World,
};

fn first_leg() -> World {
    load_world(FIRST_LEG).expect("the first leg data should load")
}

fn person(world: &World, key: &str) -> PersonId {
    PersonId(world.people.iter().position(|p| p.key == key).unwrap() as u32)
}

/// Puts the party, its members included, at a site of a place.
fn stand_at(world: &mut World, place: &str, site: &str) {
    let place = world.find_place(place).unwrap();
    let site = world.place(place).unwrap().find_site(site).unwrap();
    world.party_at = place;
    world.party_site = Some(site);
    // With no position, the party stands on the site's own cell.
    world.party_pos = None;
    world.town_walk = None;
    world.journey = None;
    for member in world.people.iter_mut().filter(|p| p.in_party) {
        member.at = place;
    }
}

/// At hour eighteen Bren's schedule puts him at the market: his current
/// site says so, he is nearby and can be talked to there, and not at his
/// stored post at the farms.
#[test]
fn at_hour_eighteen_bren_is_at_the_market_not_his_stored_post() {
    let mut world = first_leg();
    let bren = person(&world, "bren");
    let yhlgrym = world.find_place("yhlgrym").unwrap();
    let market = world.place(yhlgrym).unwrap().find_site("market").unwrap();
    world.hour = 18;
    assert_eq!(world.current_site(bren), Some((yhlgrym, Some(market))));

    stand_at(&mut world, "yhlgrym", "farms");
    assert!(!world.nearby_npcs().contains(&bren));
    assert_eq!(
        world.apply(Command::Interact { person: bren }),
        Err(CommandError::NotHere)
    );

    stand_at(&mut world, "yhlgrym", "market");
    assert!(world.nearby_npcs().contains(&bren));
    let events = world.apply(Command::Interact { person: bren }).unwrap();
    assert!(matches!(
        events.as_slice(),
        [Event::ConversationOpened { .. }] | [Event::TooHostileToTalk { .. }]
    ));
}

#[test]
fn someone_with_no_schedule_is_at_their_stored_post() {
    let world = first_leg();
    let jhonnohj = person(&world, "jhonnohj");
    assert!(world.person(jhonnohj).unwrap().schedule.spans.is_empty());
    let yhlgrym = world.find_place("yhlgrym").unwrap();
    let krypt = world.place(yhlgrym).unwrap().find_site("krypt").unwrap();
    assert_eq!(world.current_site(jhonnohj), Some((yhlgrym, Some(krypt))));
}

#[test]
fn someone_on_the_road_is_in_no_place() {
    let mut world = first_leg();
    let jhonnohj = person(&world, "jhonnohj");
    let yhlgrym = world.find_place("yhlgrym").unwrap();
    let atzhaim = world.find_place("atzhaim").unwrap();
    let on_the_road = Schedule {
        spans: vec![Span {
            hours: 24,
            whereabouts: Whereabouts {
                place: atzhaim,
                site: None,
                on_the_road: Some(RoadLeg {
                    from: yhlgrym,
                    to: atzhaim,
                }),
            },
        }],
    };
    world
        .apply(Command::SetSchedule {
            person: jhonnohj,
            schedule: on_the_road,
        })
        .unwrap();
    assert_eq!(world.current_site(jhonnohj), None);
    stand_at(&mut world, "yhlgrym", "krypt");
    assert!(!world.nearby_npcs().contains(&jhonnohj));
    assert!(!world.recruit_offers().contains(&jhonnohj));
    assert_eq!(
        world.apply(Command::Recruit { person: jhonnohj }),
        Err(CommandError::NotHere)
    );
}

#[test]
fn a_recruit_is_offered_where_their_schedule_puts_them() {
    let mut world = first_leg();
    let jhonnohj = person(&world, "jhonnohj");
    let atzhaim = world.find_place("atzhaim").unwrap();
    let docks = world.place(atzhaim).unwrap().sites[0].key.clone();
    let site = world.place(atzhaim).unwrap().find_site(&docks).unwrap();
    let in_atzhaim = Schedule {
        spans: vec![Span {
            hours: 24,
            whereabouts: Whereabouts {
                place: atzhaim,
                site: Some(site),
                on_the_road: None,
            },
        }],
    };
    world
        .apply(Command::SetSchedule {
            person: jhonnohj,
            schedule: in_atzhaim,
        })
        .unwrap();
    stand_at(&mut world, "atzhaim", &docks);
    assert!(world.recruit_offers().contains(&jhonnohj));
    stand_at(&mut world, "yhlgrym", "krypt");
    assert!(!world.recruit_offers().contains(&jhonnohj));
}

#[test]
fn progress_says_how_far_into_the_span_the_clock_is() {
    let world = first_leg();
    let yhlgrym = world.find_place("yhlgrym").unwrap();
    let atzhaim = world.find_place("atzhaim").unwrap();
    let leg = Whereabouts {
        place: atzhaim,
        site: None,
        on_the_road: Some(RoadLeg {
            from: yhlgrym,
            to: atzhaim,
        }),
    };
    let schedule = Schedule {
        spans: vec![
            Span {
                hours: 5,
                whereabouts: Whereabouts {
                    place: yhlgrym,
                    site: None,
                    on_the_road: None,
                },
            },
            Span {
                hours: 60,
                whereabouts: leg,
            },
        ],
    };
    let progress = schedule.at_with_progress(5 + 10).unwrap();
    assert_eq!(progress.whereabouts, leg);
    assert_eq!(progress.hours_in, 10);
    assert_eq!(progress.hours, 60);
    // A whole cycle later it is the same.
    assert_eq!(schedule.at_with_progress(65 + 15), Some(progress));
    assert_eq!(Schedule::default().at_with_progress(3), None);
}
