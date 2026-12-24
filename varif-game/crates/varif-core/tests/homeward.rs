//! Dismissed followers travel home (roadmap step 12a): from where they were
//! dismissed to where their schedule puts them, in game time, and then they
//! pick their schedule up again.

mod common;
use common::FIRST_LEG;
use varif_core::{
    load_world, time_on_foot, Action, Choice, Command, Condition, CrossingState, DialogueTree,
    Distance, Entry, Event, FactionId, GameMinutes, Node, NpcPosition, PersonId, PlaceId, Replay,
    RoadLeg, Schedule, SiteId, Span, Terrain, TravelMode, Whereabouts, World,
};

fn place(world: &World, key: &str) -> PlaceId {
    world.find_place(key).unwrap()
}

fn person(world: &World, key: &str) -> PersonId {
    PersonId(world.people.iter().position(|p| p.key == key).unwrap() as u32)
}

fn site(world: &World, at: &str, key: &str) -> SiteId {
    let place = world.place(place(world, at)).unwrap();
    SiteId(place.sites.iter().position(|s| s.key == key).unwrap() as u32)
}

/// Travels to `stop`, eight hours at a time.
fn travel(world: &mut World, stop: &str) {
    let to = place(world, stop);
    while world.party_at != to || world.journey.is_some() {
        let left = world
            .journey
            .map(|journey| journey.left())
            .unwrap_or_else(|| world.road_between(world.party_at, to).unwrap().length);
        world
            .apply(Command::Travel {
                to,
                time: time_on_foot(left).min(GameMinutes::from_hours(8)),
            })
            .unwrap();
    }
}

fn wait(world: &mut World, hours: u32) {
    let mut left = hours;
    while left > 0 {
        let step = left.min(24);
        world.apply(Command::Wait { hours: step }).unwrap();
        left -= step;
    }
}

fn node(key: &str, actions: Vec<Action>) -> Node {
    Node {
        key: key.into(),
        line: format!("{key} line"),
        sprite: None,
        choices: vec![Choice {
            text: "go".into(),
            when: Condition::Always,
            actions,
            next: None,
        }],
        hub: false,
        by: None,
    }
}

/// Followers are sent home; anyone else is asked to join.
fn tree() -> DialogueTree {
    let entry = |when, node: &str| Entry {
        when,
        node: node.into(),
    };
    DialogueTree {
        entries: vec![
            entry(Condition::IsFollower, "follower"),
            entry(Condition::Always, "start"),
        ],
        nodes: vec![
            node("start", vec![Action::Recruit]),
            node("follower", vec![Action::Dismiss]),
        ],
    }
}

/// Gives `who` the test tree and makes them glad to talk.
fn ready(world: &mut World, who: PersonId) {
    world.people[who.index()].tree = Some(tree());
    world
        .apply(Command::SetAttitude {
            person: who,
            index: 100,
        })
        .unwrap();
    let faction = world
        .person(who)
        .unwrap()
        .sheet
        .as_ref()
        .unwrap()
        .primary
        .clone();
    if faction != FactionId::PLAYER {
        world
            .apply(Command::SetHostility {
                from: faction,
                toward: FactionId::PLAYER,
                index: 100,
            })
            .unwrap();
    }
}

/// Opens a conversation with `who` and takes its one choice.
fn talk(world: &mut World, who: PersonId) -> Vec<Event> {
    world.apply(Command::Interact { person: who }).unwrap();
    world.apply(Command::Say { line: 0 }).unwrap()
}

/// The party at Yhlgrym with `key` recruited there.
fn recruited_at_yhlgrym(text: &str, key: &str) -> (World, PersonId) {
    let mut world = load_world(text).unwrap();
    // No road encounters: these tests are of the walk home, not of fights.
    common::without_encounters(&mut world);
    travel(&mut world, "falls");
    travel(&mut world, "yhlgrym");
    let who = person(&world, key);
    ready(&mut world, who);
    let (_, at) = world.current_site(who).unwrap();
    if world.party_site != at {
        world.apply(Command::Walk { to: at.unwrap() }).unwrap();
    }
    talk(&mut world, who);
    assert!(world.person(who).unwrap().in_party);
    (world, who)
}

/// Puts the party in `key`, as if it had walked there with its followers.
fn arrive_at(world: &mut World, key: &str) {
    let at = place(world, key);
    world.party_at = at;
    for member in world.people.iter_mut().filter(|p| p.in_party) {
        member.at = at;
    }
    world.party_site = None;
    world.party_pos = None;
    world.town_walk = None;
}

fn on_road(world: &World, from: &str, to: &str, along: Distance) -> NpcPosition {
    NpcPosition::OnRoad {
        from: place(world, from),
        to: place(world, to),
        along,
    }
}

fn leagues(n: u32) -> Distance {
    Distance::from_leagues(n)
}

/// Where Bren's schedule alone puts him now.
fn scheduled(world: &World, who: PersonId) -> Option<(PlaceId, Option<SiteId>)> {
    let at = world
        .person(who)
        .unwrap()
        .schedule
        .at(world.absolute_hour())?;
    Some((at.place, at.site))
}

#[test]
fn bren_dismissed_in_atzhaim_is_on_the_road_home_then_in_yhlgrym() {
    let (mut world, bren) = recruited_at_yhlgrym(FIRST_LEG, "bren");
    arrive_at(&mut world, "atzhaim");
    let atzhaim = world.party_at;
    common::travel_by(&mut world, TravelMode::Horse);
    assert!(world.animals.iter().any(|animal| animal.owner == bren));

    let events = talk(&mut world, bren);
    // The horses belong to the party (trade plan, Q6).
    assert!(world.animals.iter().all(|animal| animal.owner != bren));
    assert_eq!(world.travel_mode, TravelMode::Horse);
    assert!(events.iter().any(|event| matches!(
        event,
        Event::Dismissed { person, at, home, .. }
            if *person == bren && *at == atzhaim && *home == place(&world, "yhlgrym")
    )));
    assert_eq!(
        world.current_site(bren),
        Some((atzhaim, None)),
        "at the minute he is dismissed he is still where the party is"
    );

    wait(&mut world, 10);
    assert_eq!(
        world.npc_position(bren),
        Some(on_road(&world, "atzhaim", "yhlgrym", leagues(10)))
    );
    assert_eq!(world.current_site(bren), None);
    assert!(!world.nearby_npcs().contains(&bren));

    wait(&mut world, 75);
    assert_eq!(
        world.npc_position(bren),
        Some(on_road(&world, "atzhaim", "yhlgrym", leagues(85)))
    );

    wait(&mut world, 1);
    assert_eq!(world.current_site(bren), scheduled(&world, bren));
    assert_eq!(
        world.current_site(bren).map(|(at, _)| at),
        Some(place(&world, "yhlgrym"))
    );
}

#[test]
fn every_replay_of_the_walk_home_agrees() {
    let (mut world, bren) = recruited_at_yhlgrym(FIRST_LEG, "bren");
    arrive_at(&mut world, "atzhaim");
    let mut replay = Replay::new(&world);
    replay
        .apply(&mut world, Command::Interact { person: bren })
        .unwrap();
    replay.apply(&mut world, Command::Say { line: 0 }).unwrap();
    for _ in 0..3 {
        replay
            .apply(&mut world, Command::Wait { hours: 24 })
            .unwrap();
    }

    let again = replay.replay().unwrap();
    assert_eq!(again, world);
    let now = world.absolute_minute();
    for back in [0, 600, 1800, 3000, 3600, 4000] {
        assert_eq!(
            again.npc_position_at(bren, now - back),
            world.npc_position_at(bren, now - back)
        );
    }
}

/// The travel mode is read from the data, on foot by default, and a rider
/// gets home sooner.
#[test]
fn a_rider_gets_home_sooner() {
    let text = FIRST_LEG.replacen(
        "key: \"bren\",",
        "key: \"bren\",\n        travel_mode: Horse,",
        1,
    );
    assert_ne!(text, FIRST_LEG);
    let (mut world, bren) = recruited_at_yhlgrym(&text, "bren");
    assert_eq!(world.person(bren).unwrap().travel_mode, TravelMode::Horse);
    assert_eq!(
        world
            .person(person(&world, "jhonnohj"))
            .unwrap()
            .travel_mode,
        TravelMode::OnFoot
    );
    arrive_at(&mut world, "atzhaim");
    talk(&mut world, bren);

    wait(&mut world, 10);

    let ridden = TravelMode::Horse.distance_in(Terrain::Road, GameMinutes::from_hours(10));
    assert_eq!(ridden, leagues(20));
    assert_eq!(
        world.npc_position(bren),
        Some(on_road(&world, "atzhaim", "yhlgrym", ridden))
    );
    // 86 leagues at 2 an hour: 43 hours in all.
    wait(&mut world, 33);
    assert_eq!(
        world.current_site(bren).map(|(at, _)| at),
        Some(place(&world, "yhlgrym"))
    );
}

#[test]
fn a_bridge_down_on_the_way_home_sends_him_the_long_way() {
    let text = common::with_crossings(
        FIRST_LEG,
        ("yhlgrym", "atzhaim"),
        r#"(key: "yhl-bridge", name: "Bridge of the Yhl", kind: Bridge, at: 30)"#,
    );
    let (mut world, bren) = recruited_at_yhlgrym(&text, "bren");
    arrive_at(&mut world, "atzhaim");
    world
        .apply(Command::SetCrossingState {
            crossing: "yhl-bridge".into(),
            state: CrossingState::Destroyed,
        })
        .unwrap();
    talk(&mut world, bren);

    wait(&mut world, 5);

    assert_eq!(
        world.npc_position(bren),
        Some(on_road(&world, "atzhaim", "heedhaim", leagues(5)))
    );
}

#[test]
fn with_no_schedule_a_dismissed_follower_walks_back_to_their_post() {
    let (mut world, jhonnohj) = recruited_at_yhlgrym(FIRST_LEG, "jhonnohj");
    travel(&mut world, "falls");
    talk(&mut world, jhonnohj);

    wait(&mut world, 5);
    assert_eq!(
        world.npc_position(jhonnohj),
        Some(on_road(&world, "falls", "yhlgrym", leagues(5)))
    );

    wait(&mut world, 10);
    assert_eq!(
        world.current_site(jhonnohj),
        Some((
            place(&world, "yhlgrym"),
            Some(site(&world, "yhlgrym", "krypt"))
        ))
    );
}

#[test]
fn home_he_waits_for_his_schedule_to_come_back_to_him() {
    let (mut world, bren) = recruited_at_yhlgrym(FIRST_LEG, "bren");
    // A cycle of 120 hours: 30 at Yhlgrym's market, 15 on the road to the
    // falls, 75 at the falls. He is dismissed as it begins.
    let left = (120 - world.absolute_hour() % 120) % 120;
    wait(&mut world, left as u32);
    let (yhlgrym, falls) = (place(&world, "yhlgrym"), place(&world, "falls"));
    let market = site(&world, "yhlgrym", "market");
    let stay = |place, site| Span {
        hours: 0,
        whereabouts: Whereabouts {
            place,
            site,
            on_the_road: None,
        },
    };
    world
        .apply(Command::SetSchedule {
            person: bren,
            schedule: Schedule {
                spans: vec![
                    Span {
                        hours: 30,
                        ..stay(yhlgrym, Some(market))
                    },
                    Span {
                        hours: 15,
                        whereabouts: Whereabouts {
                            place: falls,
                            site: None,
                            on_the_road: Some(RoadLeg {
                                from: yhlgrym,
                                to: falls,
                            }),
                        },
                    },
                    Span {
                        hours: 75,
                        ..stay(falls, None)
                    },
                ],
            },
        })
        .unwrap();
    arrive_at(&mut world, "atzhaim");
    talk(&mut world, bren);

    // 86 hours home; by then the schedule has him at the falls.
    wait(&mut world, 96);
    assert_eq!(scheduled(&world, bren), Some((falls, None)));
    assert_eq!(
        world.current_site(bren),
        Some((yhlgrym, Some(market))),
        "he waits at home rather than jump to the falls"
    );

    // The cycle comes round to Yhlgrym's market, and he follows it again.
    wait(&mut world, 25);
    assert_eq!(world.current_site(bren), Some((yhlgrym, Some(market))));
    wait(&mut world, 30);
    assert_eq!(
        world.current_site(bren),
        None,
        "off to the falls with his schedule"
    );
}
