//! Player knowledge as world state (roadmap step 10): the crossings the
//! player knows and the map cells they have explored, changed only by a
//! reveal from a command, a dialogue action or an item.

mod common;
use common::FIRST_LEG;
use varif_core::{
    check_tree, load_world, Action, Choice, Command, CommandError, Condition, Crossing,
    CrossingKind, DialogueTree, Distance, Effect, EffectKind, EffectPayload, Entry, Event,
    GameMinutes, Item, Knowledge, MapCell, Node, PersonId, RevealSource, TreeProblem, World,
    MAX_AREA_SIDE,
};

const FORD: &str = "hollow-ford";

/// The first leg with the ford [`FORD`] on the road from the falls to
/// Sthepenhall, since only a crossing the world has can be revealed.
fn first_leg() -> World {
    let mut world = load_world(FIRST_LEG).unwrap();
    let road = (
        world.find_place("falls").unwrap(),
        world.find_place("sthepenhall").unwrap(),
    );
    world.crossings.push(Crossing::new(
        FORD,
        "Hollow Ford",
        CrossingKind::Ford,
        road,
        Distance::from_leagues(2),
    ));
    world
}

fn crossing(key: &str) -> Knowledge {
    Knowledge::Crossing(key.to_string())
}

fn area(from: (i32, i32), to: (i32, i32)) -> Knowledge {
    Knowledge::Area {
        from: MapCell::new(from.0, from.1),
        to: MapCell::new(to.0, to.1),
    }
}

fn reveal(world: &mut World, knowledge: Knowledge) -> Result<Vec<Event>, CommandError> {
    world.apply(Command::Reveal { knowledge })
}

fn donold(world: &World) -> PersonId {
    PersonId(world.people.iter().position(|p| p.key == "donold").unwrap() as u32)
}

fn player_sheet_mut(world: &mut World) -> &mut varif_core::Character {
    world
        .people
        .iter_mut()
        .find(|person| person.is_player())
        .and_then(|person| person.sheet.as_mut())
        .unwrap()
}

// --- The Reveal command -------------------------------------------------

#[test]
fn a_crossing_is_unknown_until_revealed() {
    let mut world = first_leg();
    assert!(!world.known.knows(&crossing(FORD)));

    let events = reveal(&mut world, crossing(FORD)).unwrap();

    assert_eq!(
        events,
        vec![Event::CrossingRevealed {
            crossing: FORD.to_string(),
            source: RevealSource::Direct,
        }]
    );
    assert!(world.known.knows_crossing(FORD));
    assert!(!world.known.knows_crossing("some-other-ford"));
}

#[test]
fn revealing_what_is_already_known_raises_no_event() {
    let mut world = first_leg();
    reveal(&mut world, crossing(FORD)).unwrap();
    reveal(&mut world, area((0, 0), (3, 3))).unwrap();

    assert_eq!(reveal(&mut world, crossing(FORD)).unwrap(), vec![]);
    assert_eq!(reveal(&mut world, area((1, 1), (2, 2))).unwrap(), vec![]);
}

#[test]
fn revealing_an_area_explores_every_cell_in_it_and_no_other() {
    let mut world = first_leg();

    let events = reveal(&mut world, area((10, 20), (12, 21))).unwrap();

    assert_eq!(
        events,
        vec![Event::AreaRevealed {
            from: MapCell::new(10, 20),
            to: MapCell::new(12, 21),
            cells: 6,
            source: RevealSource::Direct,
        }]
    );
    for x in 10..=12 {
        for y in 20..=21 {
            assert!(world.known.is_explored(MapCell::new(x, y)), "({x}, {y})");
        }
    }
    for (x, y) in [(9, 20), (13, 20), (10, 19), (12, 22)] {
        assert!(!world.known.is_explored(MapCell::new(x, y)), "({x}, {y})");
    }
    assert!(world.known.knows(&area((10, 20), (12, 21))));
    assert!(!world.known.knows(&area((10, 20), (13, 21))));

    // The corners may come in either order, and an overlapping area counts
    // only the cells it adds: row 21 gains 13, and row 22 gains 11 to 13.
    let events = reveal(&mut world, area((13, 22), (11, 21))).unwrap();
    assert!(matches!(
        events.as_slice(),
        [Event::AreaRevealed { from, to, cells: 4, .. }]
            if *from == MapCell::new(11, 21) && *to == MapCell::new(13, 22)
    ));
    assert!(world.known.knows(&area((10, 21), (13, 21))));
}

#[test]
fn a_blank_crossing_or_an_area_past_the_limit_is_refused_and_changes_nothing() {
    let mut world = first_leg();
    let before = world.clone();
    let side = MAX_AREA_SIDE as i32;

    for (knowledge, error) in [
        (crossing("  "), CommandError::BlankCrossing),
        (area((0, 0), (side, 0)), CommandError::AreaTooLarge),
        (
            area((0, i32::MIN), (0, i32::MAX)),
            CommandError::AreaTooLarge,
        ),
    ] {
        assert_eq!(reveal(&mut world, knowledge), Err(error));
        assert_eq!(world, before);
    }
    assert!(reveal(&mut world, area((0, 0), (side - 1, 0))).is_ok());
}

#[test]
fn a_reveal_is_accepted_on_the_road() {
    let mut world = first_leg();
    let falls = world.find_place("falls").unwrap();
    world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(1),
        })
        .unwrap();
    assert!(world.journey.is_some());

    assert!(reveal(&mut world, crossing(FORD)).is_ok());
}

// --- Dialogue -------------------------------------------------------------

/// Donold opens at `known` when the player knows the ford, else at `start`,
/// whose one choice runs `actions`.
fn tree(actions: Vec<Action>) -> DialogueTree {
    let node = |key: &str, actions: Vec<Action>| Node {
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
    };
    DialogueTree {
        entries: vec![
            Entry {
                when: Condition::Knows(crossing(FORD)),
                node: "known".into(),
            },
            Entry {
                when: Condition::Always,
                node: "start".into(),
            },
        ],
        nodes: vec![node("start", actions), node("known", vec![])],
    }
}

fn with_donold(actions: Vec<Action>) -> (World, PersonId) {
    let mut world = first_leg();
    let who = donold(&world);
    world.people[who.index()].tree = Some(tree(actions));
    world
        .apply(Command::SetAttitude {
            person: who,
            index: 100,
        })
        .unwrap();
    (world, who)
}

fn opening(world: &mut World, who: PersonId) -> String {
    let events = world.apply(Command::Interact { person: who }).unwrap();
    match &events[0] {
        Event::ConversationOpened { opening, .. } => opening.clone(),
        other => panic!("expected a conversation, got {other:?}"),
    }
}

#[test]
fn a_dialogue_action_reveals_a_crossing_and_then_another_branch_opens() {
    let (mut world, who) = with_donold(vec![Action::Reveal(crossing(FORD))]);
    assert_eq!(opening(&mut world, who), "start line");

    let events = world.apply(Command::Say { line: 0 }).unwrap();

    assert!(events.contains(&Event::CrossingRevealed {
        crossing: FORD.to_string(),
        source: RevealSource::Dialogue { person: who },
    }));
    assert!(world.known.knows_crossing(FORD));

    // Once the crossing is known, a condition opens another branch.
    assert_eq!(opening(&mut world, who), "known line");
}

#[test]
fn a_refused_dialogue_reveal_undoes_the_whole_choice() {
    let (mut world, who) = with_donold(vec![
        Action::SetFlag("told".to_string()),
        Action::Reveal(crossing("")),
    ]);
    opening(&mut world, who);

    assert_eq!(
        world.apply(Command::Say { line: 0 }),
        Err(CommandError::ActionFailed(
            CommandError::BlankCrossing.to_string()
        ))
    );
    assert!(!world.flags.contains("told"));
}

#[test]
fn a_tree_that_reveals_or_asks_about_something_unrevealable_is_refused() {
    let check = |tree: &DialogueTree| check_tree(tree, &[], &[], &[]);
    assert_eq!(check(&tree(vec![Action::Reveal(crossing(FORD))])), Ok(()));

    assert_eq!(
        check(&tree(vec![Action::Reveal(crossing(" "))])),
        Err(TreeProblem::BadKnowledge(
            CommandError::BlankCrossing.to_string()
        ))
    );
    let mut asks = tree(vec![]);
    asks.entries[0].when = Condition::Not(Box::new(Condition::Knows(area(
        (0, 0),
        (MAX_AREA_SIDE as i32, 0),
    ))));
    assert_eq!(
        check(&asks),
        Err(TreeProblem::BadKnowledge(
            CommandError::AreaTooLarge.to_string()
        ))
    );
}

// --- Items --------------------------------------------------------------

fn survey(effects: Vec<Effect>) -> Item {
    let mut item = Item::goods("Old Survey", 1);
    item.effects = effects;
    item
}

fn used(payload: EffectPayload) -> Effect {
    Effect {
        kind: EffectKind::Use,
        payload,
    }
}

#[test]
fn using_a_map_item_reveals_what_it_shows_but_a_carried_reveal_does_nothing() {
    let mut world = first_leg();
    player_sheet_mut(&mut world).carry(survey(vec![
        used(EffectPayload::Reveal(area((0, 0), (1, 1)))),
        used(EffectPayload::Reveal(crossing(FORD))),
    ]));

    let events = world
        .apply(Command::Use {
            item: "Old Survey".into(),
        })
        .unwrap();

    let source = RevealSource::Item {
        item: "Old Survey".to_string(),
    };
    assert!(events.contains(&Event::AreaRevealed {
        from: MapCell::new(0, 0),
        to: MapCell::new(1, 1),
        cells: 4,
        source: source.clone(),
    }));
    assert!(events.contains(&Event::CrossingRevealed {
        crossing: FORD.to_string(),
        source,
    }));
    assert!(world.known.knows_crossing(FORD));
    assert!(world.known.is_explored(MapCell::new(1, 0)));

    // A reveal that is only carried does nothing when the item is used.
    let mut world = first_leg();
    player_sheet_mut(&mut world).carry(survey(vec![Effect {
        kind: EffectKind::Inventory,
        payload: EffectPayload::Reveal(crossing(FORD)),
    }]));
    world
        .apply(Command::Use {
            item: "Old Survey".into(),
        })
        .unwrap();
    assert!(!world.known.knows_crossing(FORD));
}

#[test]
fn an_item_whose_reveal_is_refused_fires_none_of_its_effects() {
    let mut world = first_leg();
    player_sheet_mut(&mut world).health = 40;
    player_sheet_mut(&mut world).carry(survey(vec![
        used(EffectPayload::RestoreHealth { amount: 10 }),
        used(EffectPayload::Reveal(crossing(" "))),
    ]));
    let before = world.clone();

    assert_eq!(
        world.apply(Command::Use {
            item: "Old Survey".into()
        }),
        Err(CommandError::BlankCrossing)
    );
    assert_eq!(world, before);
}

#[test]
fn a_consumed_reveal_fires_when_the_item_is_eaten_in_camp() {
    let mut world = first_leg();
    let food = player_sheet_mut(&mut world)
        .inventory
        .iter_mut()
        .find(|item| item.name == "Food")
        .unwrap();
    food.effects.push(Effect {
        kind: EffectKind::Consumed,
        payload: EffectPayload::Reveal(crossing(FORD)),
    });
    let falls = world.find_place("falls").unwrap();
    world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(1),
        })
        .unwrap();
    world.apply(Command::MakeCamp).unwrap();

    let events = world.apply(Command::Rest).unwrap();

    assert!(events.contains(&Event::CrossingRevealed {
        crossing: FORD.to_string(),
        source: RevealSource::Item {
            item: "Food".to_string()
        },
    }));
    assert!(world.known.knows_crossing(FORD));
}
