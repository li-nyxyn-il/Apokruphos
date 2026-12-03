//! Crossings (roadmap step 12): data on roads, state that commands change,
//! and NPC trips that replan lazily when a crossing ahead closes.

mod common;
use common::FIRST_LEG;
use std::collections::BTreeSet;
use varif_core::{
    load_world, parse_world_file, world_file_text, world_warnings, Action, Choice, Command,
    CommandError, Condition, Crossing, CrossingKind, CrossingState, DataError, DataWarning,
    DialogueTree, Distance, Effect, EffectKind, EffectPayload, Entry, Event, Item, Knowledge,
    MapCell, Node, NpcPosition, PersonId, PlaceId, Replay, RoadLeg, Schedule, SiteId, Span,
    TravelMode, Whereabouts, World,
};

const YHL_ROAD: &str = r#"(from: "yhlgrym", to: "atzhaim", leagues: 60, encounter_chance: 25),"#;
const FALLS_ROAD: &str = r#"(from: "falls", to: "yhlgrym", leagues: 15, encounter_chance: 10),"#;
const HOME_ROAD: &str = r#"(from: "falls", to: "sthepenhall", leagues: 27, encounter_chance: 20),"#;

/// The first leg with `crossings` (RON list items) on the road `road`.
fn with_crossings(text: &str, road: &str, crossings: &str) -> String {
    assert!(text.contains(road), "the data has no road {road}");
    let with = road.replace("),", &format!(", crossings: [{crossings}]),"));
    text.replace(road, &with)
}

/// A bridge half way along the Yhlgrym-Atzhaim road, a bridge one league
/// out of the falls toward Yhlgrym, and a ford two leagues out of the falls
/// toward Sthepenhall.
fn bridged_text() -> String {
    let text = with_crossings(
        FIRST_LEG,
        YHL_ROAD,
        r#"(key: "yhl-bridge", name: "Bridge of the Yhl", kind: Bridge, at: 30)"#,
    );
    let text = with_crossings(
        &text,
        FALLS_ROAD,
        r#"(key: "falls-bridge", name: "Falls Bridge", kind: Bridge, at: 1)"#,
    );
    with_crossings(
        &text,
        HOME_ROAD,
        r#"(key: "home-ford", name: "Home Ford", kind: Ford, at: 2)"#,
    )
}

fn bridged() -> World {
    load_world(&bridged_text()).unwrap()
}

fn place(world: &World, key: &str) -> PlaceId {
    world.find_place(key).unwrap()
}

fn person(world: &World, key: &str) -> PersonId {
    PersonId(world.people.iter().position(|p| p.key == key).unwrap() as u32)
}

fn leagues(n: u32) -> Distance {
    Distance::from_leagues(n)
}

fn set_state(world: &mut World, crossing: &str, state: CrossingState) -> Vec<Event> {
    world
        .apply(Command::SetCrossingState {
            crossing: crossing.to_string(),
            state,
        })
        .unwrap()
}

fn wait(world: &mut World, hours: u32) {
    let mut left = hours;
    while left > 0 {
        let step = left.min(24);
        world.apply(Command::Wait { hours: step }).unwrap();
        left -= step;
    }
}

fn minute(world: &World) -> u64 {
    world.absolute_hour() * 60 + u64::from(world.minute)
}

// --- Data ---------------------------------------------------------------

#[test]
fn a_crossing_loads_on_its_road_with_the_defaults_of_its_kind() {
    let world = bridged();
    let bridge = world.crossing("yhl-bridge").unwrap();
    assert_eq!(bridge.name, "Bridge of the Yhl");
    assert_eq!(bridge.kind, CrossingKind::Bridge);
    assert_eq!(bridge.modes, TravelMode::ALL.to_vec());
    assert_eq!(bridge.state, CrossingState::Intact);
    assert_eq!(bridge.at, leagues(30));
    assert_eq!(
        bridge.road,
        (place(&world, "yhlgrym"), place(&world, "atzhaim"))
    );
    assert_eq!((bridge.toll, bridge.extra.minutes()), (0, 0));
    assert_eq!(bridge.controller, None);
    assert_eq!(bridge.edge, None);

    let ford = world.crossing("home-ford").unwrap();
    assert_eq!(ford.modes, vec![TravelMode::OnFoot, TravelMode::Horse]);
}

#[test]
fn a_crossing_may_set_every_field() {
    let text = with_crossings(
        FIRST_LEG,
        YHL_ROAD,
        r#"(key: "ferry", name: "Yhl Ferry", kind: Ferry, at: 0.5, modes: [OnFoot],
            extra_minutes: 90, toll: 3, controller: "ecumenci", state: Damaged,
            edge: ((x: 4, y: 5), (x: 5, y: 5)))"#,
    );
    let world = load_world(&text).unwrap();
    let ferry = world.crossing("ferry").unwrap();
    assert_eq!(ferry.at, Distance::from_walk_minutes(30));
    assert_eq!(ferry.modes, vec![TravelMode::OnFoot]);
    assert_eq!(ferry.extra.minutes(), 90);
    assert_eq!(ferry.toll, 3);
    assert_eq!(ferry.controller.as_ref().map(|f| f.key()), Some("ecumenci"));
    assert_eq!(ferry.state, CrossingState::Damaged);
    assert_eq!(ferry.edge, Some((MapCell::new(4, 5), MapCell::new(5, 5))));
}

#[test]
fn crossings_survive_writing_the_world_file() {
    let file = parse_world_file(&bridged_text()).unwrap();
    let again = parse_world_file(&world_file_text(&file)).unwrap();
    assert_eq!(again, file);
}

#[test]
fn bad_crossings_are_refused_when_the_world_loads() {
    let bad = |crossing: &str| load_world(&with_crossings(FIRST_LEG, YHL_ROAD, crossing));

    assert_eq!(
        bad(r#"(key: " ", name: "B", kind: Bridge, at: 1)"#),
        Err(DataError::BlankCrossingKey {
            from: "yhlgrym".into(),
            to: "atzhaim".into()
        })
    );
    assert_eq!(
        bad(
            r#"(key: "b", name: "B", kind: Bridge, at: 1), (key: "b", name: "C", kind: Ford, at: 2)"#
        ),
        Err(DataError::DuplicateCrossing("b".into()))
    );
    assert_eq!(
        bad(r#"(key: "b", name: "B", kind: Bridge, at: 61)"#),
        Err(DataError::CrossingPastRoadEnd("b".into()))
    );
    assert_eq!(
        bad(r#"(key: "b", name: "B", kind: Bridge, at: 1, modes: [])"#),
        Err(DataError::NoCrossingModes("b".into()))
    );
    assert_eq!(
        bad(r#"(key: "b", name: "B", kind: Bridge, at: 1, controller: "nobody")"#),
        Err(DataError::UnknownFaction {
            owner: "the crossing b".into(),
            key: "nobody".into()
        })
    );
}

// --- State ----------------------------------------------------------------

#[test]
fn which_modes_a_crossing_lets_over_follows_its_state() {
    let mut ford = Crossing::new(
        "ford",
        "Ford",
        CrossingKind::Ford,
        (PlaceId(0), PlaceId(1)),
        leagues(1),
    );
    let open = |c: &Crossing| {
        TravelMode::ALL
            .into_iter()
            .filter(|&mode| c.open_to(mode))
            .collect::<Vec<_>>()
    };
    assert_eq!(open(&ford), vec![TravelMode::OnFoot, TravelMode::Horse]);
    ford.state = CrossingState::Damaged;
    assert_eq!(open(&ford), vec![TravelMode::OnFoot]);
    for state in [CrossingState::Destroyed, CrossingState::Closed] {
        ford.state = state;
        assert_eq!(open(&ford), vec![], "{state:?}");
    }
    ford.state = CrossingState::Damaged;
    ford.modes = vec![TravelMode::Caravan];
    assert_eq!(open(&ford), vec![], "a damaged crossing takes only walkers");
}

#[test]
fn a_crossing_changes_state_by_command_and_the_change_is_logged() {
    let mut world = bridged();
    let at = minute(&world);

    let events = set_state(&mut world, "yhl-bridge", CrossingState::Destroyed);

    assert_eq!(
        events,
        vec![Event::CrossingStateChanged {
            crossing: "yhl-bridge".into(),
            state: CrossingState::Destroyed,
        }]
    );
    assert_eq!(
        world.crossing("yhl-bridge").unwrap().state,
        CrossingState::Destroyed
    );
    let change = world.crossing_log.last().unwrap();
    assert_eq!(change.crossing, "yhl-bridge");
    assert_eq!(change.before, CrossingState::Intact);
    assert_eq!(change.after, CrossingState::Destroyed);
    assert_eq!(change.minute, at);
}

#[test]
fn setting_the_state_a_crossing_has_changes_nothing() {
    let mut world = bridged();
    assert_eq!(
        set_state(&mut world, "yhl-bridge", CrossingState::Intact),
        vec![]
    );
    assert!(world.crossing_log.is_empty());
}

#[test]
fn an_unknown_crossing_is_refused() {
    let mut world = bridged();
    assert_eq!(
        world.apply(Command::SetCrossingState {
            crossing: "nowhere".into(),
            state: CrossingState::Closed,
        }),
        Err(CommandError::UnknownCrossing("nowhere".into()))
    );
}

// --- The party --------------------------------------------------------------

#[test]
fn the_party_cannot_set_out_over_a_crossing_closed_to_its_mode() {
    let mut world = bridged();
    let falls = place(&world, "falls");
    let go = |world: &mut World| {
        world.apply(Command::Travel {
            to: falls,
            time: varif_core::GameMinutes::from_hours(1),
        })
    };

    world
        .apply(Command::SetTravelMode {
            mode: TravelMode::Caravan,
        })
        .unwrap();
    assert_eq!(
        go(&mut world.clone()),
        Err(CommandError::CrossingClosed("home-ford".into()))
    );

    world
        .apply(Command::SetTravelMode {
            mode: TravelMode::OnFoot,
        })
        .unwrap();
    assert!(go(&mut world.clone()).is_ok());

    set_state(&mut world, "home-ford", CrossingState::Destroyed);
    assert_eq!(
        go(&mut world),
        Err(CommandError::CrossingClosed("home-ford".into()))
    );
}

// --- Knowledge and the grid -------------------------------------------------------

#[test]
fn only_a_crossing_the_world_has_can_be_revealed() {
    let mut world = bridged();
    let reveal = |world: &mut World, key: &str| {
        world.apply(Command::Reveal {
            knowledge: Knowledge::Crossing(key.into()),
        })
    };
    assert_eq!(
        reveal(&mut world, "nowhere"),
        Err(CommandError::UnknownCrossing("nowhere".into()))
    );
    assert!(reveal(&mut world, "yhl-bridge").is_ok());
    assert!(world.known.knows_crossing("yhl-bridge"));
}

#[test]
fn a_crossing_with_an_edge_opens_it_on_the_grid_for_the_modes_open_now() {
    let text = with_crossings(
        FIRST_LEG,
        YHL_ROAD,
        r#"(key: "ford", name: "Ford", kind: Ford, at: 1, extra_minutes: 20,
            edge: ((x: 1, y: 1), (x: 2, y: 1)))"#,
    );
    let mut world = load_world(&text).unwrap();

    let edges = world.crossing_edges();
    assert_eq!(edges.len(), 1);
    assert_eq!(
        (edges[0].a, edges[0].b),
        (MapCell::new(1, 1), MapCell::new(2, 1))
    );
    assert_eq!(edges[0].modes, vec![TravelMode::OnFoot, TravelMode::Horse]);
    assert_eq!(edges[0].extra, 20);

    set_state(&mut world, "ford", CrossingState::Closed);
    assert_eq!(world.crossing_edges()[0].modes, vec![]);
}

#[test]
fn check_data_warns_of_dialogue_and_items_that_name_no_crossing() {
    let mut world = bridged();
    let crossing = |key: &str| Knowledge::Crossing(key.into());
    let donold = person(&world, "donold");
    world.people[donold.index()].tree = Some(DialogueTree {
        entries: vec![Entry {
            when: Condition::Not(Box::new(Condition::Knows(crossing("nowhere")))),
            node: "a".into(),
        }],
        nodes: vec![Node {
            key: "a".into(),
            line: "a".into(),
            sprite: None,
            choices: vec![Choice {
                text: "tell me".into(),
                when: Condition::Always,
                actions: vec![
                    Action::Reveal(crossing("yhl-bridge")),
                    Action::Reveal(crossing("gone")),
                ],
                next: None,
            }],
        }],
    });
    let mut chart = Item::goods("Chart", 1);
    chart.effects = vec![Effect {
        kind: EffectKind::Use,
        payload: EffectPayload::Reveal(crossing("lost")),
    }];
    let player = world.people.iter().position(|p| p.is_player()).unwrap();
    world.people[player].sheet.as_mut().unwrap().carry(chart);
    let player_key = world.people[player].key.clone();

    let named: BTreeSet<(String, String)> = world_warnings(&world)
        .into_iter()
        .filter_map(|warning| match warning {
            DataWarning::UnknownCrossing { person, crossing } => Some((person, crossing)),
            _ => None,
        })
        .collect();

    let expected: BTreeSet<(String, String)> = [
        ("donold", "nowhere"),
        ("donold", "gone"),
        (player_key.as_str(), "lost"),
    ]
    .into_iter()
    .map(|(person, crossing)| (person.to_string(), crossing.to_string()))
    .collect();
    assert_eq!(named, expected);
}

// --- NPC trips ----------------------------------------------------------------

const CYCLE: u64 = 120;

/// Waits for the clock to reach a whole cycle, then gives Iorvyn a cycle of
/// 60 hours on the road from Yhlgrym to Atzhaim (a league an hour) and 60
/// hours at Atzhaim's market. He sets out now.
fn iorvyn_sets_out(world: &mut World) -> PersonId {
    let left = (CYCLE - world.absolute_hour() % CYCLE) % CYCLE;
    wait(world, left as u32);
    let (yhlgrym, atzhaim) = (place(world, "yhlgrym"), place(world, "atzhaim"));
    let iorvyn = person(world, "iorvyn");
    world
        .apply(Command::SetSchedule {
            person: iorvyn,
            schedule: Schedule {
                spans: vec![
                    Span {
                        hours: 60,
                        whereabouts: Whereabouts {
                            place: atzhaim,
                            site: None,
                            on_the_road: Some(RoadLeg {
                                from: yhlgrym,
                                to: atzhaim,
                            }),
                        },
                    },
                    Span {
                        hours: 60,
                        whereabouts: Whereabouts {
                            place: atzhaim,
                            site: Some(market(world)),
                            on_the_road: None,
                        },
                    },
                ],
            },
        })
        .unwrap();
    iorvyn
}

fn market(world: &World) -> SiteId {
    let atzhaim = world.place(place(world, "atzhaim")).unwrap();
    SiteId(
        atzhaim
            .sites
            .iter()
            .position(|s| s.key == "market")
            .unwrap() as u32,
    )
}

/// Where on its road a position is, whichever way they face: the road's
/// ends in id order and the distance from the first.
fn spot(world: &World, position: Option<NpcPosition>) -> (PlaceId, PlaceId, Distance) {
    match position {
        Some(NpcPosition::OnRoad { from, to, along }) => {
            let length = world.road_between(from, to).unwrap().length;
            if from < to {
                (from, to, along)
            } else {
                (to, from, length - along)
            }
        }
        other => panic!("expected a place on a road, not {other:?}"),
    }
}

fn on_road(world: &World, from: &str, to: &str, along: u32) -> NpcPosition {
    NpcPosition::OnRoad {
        from: place(world, from),
        to: place(world, to),
        along: leagues(along),
    }
}

#[test]
fn with_nothing_closed_an_npc_is_where_the_schedule_puts_him() {
    let mut world = bridged();
    let iorvyn = iorvyn_sets_out(&mut world);
    wait(&mut world, 10);
    assert_eq!(
        world.npc_position(iorvyn),
        Some(on_road(&world, "yhlgrym", "atzhaim", 10))
    );
    assert_eq!(world.current_site(iorvyn), None);

    wait(&mut world, 51);
    assert_eq!(
        world.npc_position(iorvyn),
        Some(NpcPosition::At {
            place: place(&world, "atzhaim"),
            site: Some(market(&world)),
        })
    );
}

#[test]
fn a_bridge_destroyed_ahead_turns_him_back_from_that_moment_only() {
    let mut world = bridged();
    let iorvyn = iorvyn_sets_out(&mut world);
    let set_out = minute(&world);
    wait(&mut world, 10);
    let before = world.npc_position(iorvyn);
    assert_eq!(before, Some(on_road(&world, "yhlgrym", "atzhaim", 10)));

    set_state(&mut world, "yhl-bridge", CrossingState::Destroyed);
    // He turns round where he stands: the same spot, facing back.
    assert_eq!(
        spot(&world, world.npc_position(iorvyn)),
        spot(&world, before),
        "nothing moves at once"
    );

    wait(&mut world, 4);
    // Back toward Yhlgrym, a league an hour on foot: the long way round
    // by the falls and Sthepenhall is the only one left.
    assert_eq!(
        world.npc_position(iorvyn),
        Some(on_road(&world, "atzhaim", "yhlgrym", 54))
    );
    // The past is as it was.
    assert_eq!(
        world.npc_position_at(iorvyn, set_out + 5 * 60),
        Some(on_road(&world, "yhlgrym", "atzhaim", 5))
    );

    wait(&mut world, 10);
    assert_eq!(
        world.npc_position(iorvyn),
        Some(on_road(&world, "yhlgrym", "falls", 4))
    );
}

#[test]
fn a_crossing_already_behind_him_changes_nothing() {
    let mut world = bridged();
    let iorvyn = iorvyn_sets_out(&mut world);
    wait(&mut world, 40);
    set_state(&mut world, "yhl-bridge", CrossingState::Destroyed);
    wait(&mut world, 4);
    assert_eq!(
        world.npc_position(iorvyn),
        Some(on_road(&world, "yhlgrym", "atzhaim", 44))
    );
}

#[test]
fn a_crossing_closed_when_he_sets_out_sends_him_the_other_way_from_the_start() {
    let mut world = bridged();
    let left = (CYCLE - world.absolute_hour() % CYCLE) % CYCLE;
    wait(&mut world, left as u32);
    set_state(&mut world, "yhl-bridge", CrossingState::Closed);
    let iorvyn = iorvyn_sets_out(&mut world);

    wait(&mut world, 5);

    assert_eq!(
        world.npc_position(iorvyn),
        Some(on_road(&world, "yhlgrym", "falls", 5))
    );
}

#[test]
fn with_no_way_round_he_waits_and_walks_on_when_the_bridge_is_mended() {
    let mut world = bridged();
    let iorvyn = iorvyn_sets_out(&mut world);
    wait(&mut world, 10);
    set_state(&mut world, "yhl-bridge", CrossingState::Destroyed);
    set_state(&mut world, "falls-bridge", CrossingState::Destroyed);

    wait(&mut world, 6);
    assert_eq!(
        spot(&world, world.npc_position(iorvyn)),
        spot(&world, Some(on_road(&world, "yhlgrym", "atzhaim", 10))),
        "no way is open, so he waits where he was"
    );

    set_state(&mut world, "yhl-bridge", CrossingState::Intact);
    wait(&mut world, 5);
    assert_eq!(
        world.npc_position(iorvyn),
        Some(on_road(&world, "yhlgrym", "atzhaim", 15))
    );

    // 45 leagues still to go: he is on the road past his span's end...
    wait(&mut world, 41);
    assert_eq!(
        world.npc_position(iorvyn),
        Some(on_road(&world, "yhlgrym", "atzhaim", 56))
    );
    assert_eq!(world.current_site(iorvyn), None);

    // ...and at the market once he arrives, as the schedule says.
    wait(&mut world, 10);
    assert_eq!(
        world.current_site(iorvyn),
        Some((place(&world, "atzhaim"), Some(market(&world))))
    );
}

#[test]
fn the_long_way_round_runs_on_past_his_schedule() {
    let mut world = bridged();
    let iorvyn = iorvyn_sets_out(&mut world);
    wait(&mut world, 10);
    set_state(&mut world, "yhl-bridge", CrossingState::Destroyed);

    wait(&mut world, 130);

    let atzhaim = place(&world, "atzhaim");
    match world.npc_position(iorvyn) {
        Some(NpcPosition::OnRoad { from, to, .. }) => {
            assert!(from != atzhaim && to != atzhaim, "still far from Atzhaim");
        }
        other => panic!("expected him still on the road, not {other:?}"),
    }
    assert_eq!(world.current_site(iorvyn), None);
}

#[test]
fn every_replay_puts_him_in_the_same_place() {
    let start = bridged();
    let mut world = start.clone();
    let mut replay = Replay::new(&world);
    let iorvyn = person(&world, "iorvyn");
    let left = (CYCLE - world.absolute_hour() % CYCLE) % CYCLE;
    let wait_logged = |world: &mut World, replay: &mut Replay, hours: u32| {
        let mut left = hours;
        while left > 0 {
            let step = left.min(24);
            replay.apply(world, Command::Wait { hours: step }).unwrap();
            left -= step;
        }
    };
    wait_logged(&mut world, &mut replay, left as u32);
    let mut scheduled = world.clone();
    let iorvyn_again = iorvyn_sets_out(&mut scheduled);
    assert_eq!(iorvyn_again, iorvyn);
    let schedule = scheduled.person(iorvyn).unwrap().schedule.clone();
    replay
        .apply(
            &mut world,
            Command::SetSchedule {
                person: iorvyn,
                schedule,
            },
        )
        .unwrap();
    wait_logged(&mut world, &mut replay, 10);
    replay
        .apply(
            &mut world,
            Command::SetCrossingState {
                crossing: "yhl-bridge".into(),
                state: CrossingState::Destroyed,
            },
        )
        .unwrap();
    wait_logged(&mut world, &mut replay, 30);

    for _ in 0..2 {
        let again = replay.replay().unwrap();
        assert_eq!(again, world);
        let now = minute(&world);
        for back in [0, 60, 600, 1800, 2400] {
            assert_eq!(
                again.npc_position_at(iorvyn, now - back),
                world.npc_position_at(iorvyn, now - back)
            );
        }
    }
    assert!(matches!(
        world.npc_position(iorvyn),
        Some(NpcPosition::OnRoad { .. })
    ));
}

#[test]
fn crossing_closing_at_exact_npc_position_allows_turning_back() {
    let mut world = load_world(&bridged_text()).unwrap();
    let iorvyn = iorvyn_sets_out(&mut world);
    let yhlgrym = world.find_place("yhlgrym").unwrap();
    let atzhaim = world.find_place("atzhaim").unwrap();
    // Place the crossing at the exact distance Iorvyn reaches after 10 hours on
    // the 60-hour Yhlgrym -> Atzhaim leg (10 leagues = 600 walk-minutes).
    for c in &mut world.crossings {
        if c.key == "yhl-bridge" {
            c.at = Distance::from_leagues(10);
        }
    }
    world.apply(Command::Wait { hours: 10 }).unwrap();
    assert_eq!(
        world.npc_position(iorvyn),
        Some(NpcPosition::OnRoad {
            from: yhlgrym,
            to: atzhaim,
            along: Distance::from_leagues(10),
        })
    );
    world
        .apply(Command::SetCrossingState {
            crossing: "yhl-bridge".into(),
            state: CrossingState::Destroyed,
        })
        .unwrap();
    // An hour later Iorvyn should be heading back toward Yhlgrym (taking the
    // detour), not stuck waiting at 10 leagues.
    world.apply(Command::Wait { hours: 1 }).unwrap();
    assert_ne!(
        world.npc_position(iorvyn),
        Some(NpcPosition::OnRoad {
            from: yhlgrym,
            to: atzhaim,
            along: Distance::from_leagues(10),
        })
    );
}
