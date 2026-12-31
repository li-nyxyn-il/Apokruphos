use super::*;
use crate::game::playback::{Beat, PlaybackPlugin};
use crate::game::testing::first_leg;
use crate::game::travel::TravelPlugin;
use crate::game::{GamePlugin, InsertWorld};
use bevy::window::WindowResolution;
use varif_core::{DebugCommand, HORSE};

const IDLE: HudState = HudState {
    camped: false,
    no_room: false,
    outlined: false,
    can_speak_rite: false,
    evening: false,
    busy: false,
    card: false,
    in_town: false,
    three_d: false,
    no_map: false,
    map_held: false,
    goal: false,
    on_ground: false,
    auto_walks: false,
    pin: false,
    mark: false,
    can_sight: false,
    sighting: false,
    first_person: false,
    stars: false,
    gazing: false,
    penance: false,
    lessons: [false; Tongue::ALL.len()],
    talking: false,
    riding: false,
    company: false,
    can_leave_camp: false,
    camp_stands: false,
    captives: false,
    dead: false,
    ways: [false; 3],
};

/// The buttons shown follow the state: idle, camped, busy, a card, in a
/// town, and talking.
#[test]
fn the_buttons_follow_the_state() {
    let shown = |state| -> Vec<HudAction> {
        bar_buttons()
            .chain([HudAction::Continue])
            .filter(|action| shows(*action, state))
            .collect()
    };
    assert_eq!(
        shown(IDLE),
        vec![
            HudAction::Travel,
            HudAction::MakeCamp,
            HudAction::Journal,
            HudAction::Pylgrym,
            HudAction::Pack,
            HudAction::ToggleClock
        ]
    );
    let stuck = HudState {
        no_room: true,
        ..IDLE
    };
    assert!(shown(stuck).contains(&HudAction::RoughHalt));
    let camped = HudState {
        camped: true,
        ..IDLE
    };
    assert_eq!(
        shown(camped),
        vec![
            HudAction::Rest,
            HudAction::PackUp,
            HudAction::Journal,
            HudAction::Pylgrym,
            HudAction::Pack,
            HudAction::ToggleClock
        ]
    );
    // Each tongue taught here has a button of its own.
    let mut lessons = IDLE.lessons;
    lessons[Tongue::ALL
        .iter()
        .position(|t| *t == Tongue::Aphlian)
        .unwrap()] = true;
    assert!(shown(HudState { lessons, ..camped }).contains(&HudAction::Study(Tongue::Aphlian)));
    assert_eq!(
        shown(HudState { lessons, ..camped }).len(),
        shown(camped).len() + 1
    );
    let haunted = HudState {
        can_speak_rite: true,
        ..camped
    };
    assert!(shown(haunted).contains(&HudAction::SpeakRite));
    assert!(!shown(camped).contains(&HudAction::Evening));
    let evening = HudState {
        evening: true,
        ..camped
    };
    assert!(shown(evening).contains(&HudAction::Evening));
    let packed = HudState {
        camped: false,
        ..haunted
    };
    assert!(!shown(packed).contains(&HudAction::SpeakRite));
    let riding = HudState {
        riding: true,
        ..IDLE
    };
    assert!(shown(riding).contains(&HudAction::LeaveCaravan));
    let busy = HudState { busy: true, ..IDLE };
    assert_eq!(shown(busy), vec![HudAction::Skip]);
    let card = HudState {
        busy: true,
        card: true,
        ..IDLE
    };
    assert_eq!(shown(card), vec![HudAction::Continue]);

    // Looking up at the stars, only the way down and an hour's wait show.
    let night = HudState {
        stars: true,
        ..IDLE
    };
    assert!(shown(night).contains(&HudAction::Stargaze));
    let gazing = HudState {
        gazing: true,
        ..night
    };
    assert_eq!(
        shown(gazing),
        vec![HudAction::Stargaze, HudAction::PassHour]
    );

    // In a town the Map button shows, first on the bar, unless busy.
    let town = HudState {
        in_town: true,
        ..IDLE
    };
    assert!(shows(HudAction::ToggleMap, town));
    assert!(!shows(HudAction::ToggleMap, IDLE));
    assert!(!shows(
        HudAction::ToggleMap,
        HudState { busy: true, ..town }
    ));
    assert_eq!(BAR[0], HudAction::ToggleMap);
    // On the ground a journey is planned on the map, and with it in hand the
    // bar keeps to what goes with it.
    let put_away = HudState {
        no_map: true,
        ..town
    };
    assert!(!shows(HudAction::Travel, put_away));
    assert!(shows(HudAction::MakeCamp, put_away));
    let held = HudState {
        map_held: true,
        ..town
    };
    assert_eq!(shown(held), vec![HudAction::ToggleMap, HudAction::Travel]);
    // The first-person view's width is set only while it shows.
    let first_person = HudState {
        first_person: true,
        ..IDLE
    };
    for action in [HudAction::NarrowView, HudAction::WidenView] {
        assert!(shows(action, first_person));
        assert!(!shows(action, IDLE));
        assert!(!shows(
            action,
            HudState {
                busy: true,
                ..first_person
            }
        ));
    }
    // The settings are the 3D view's.
    let in_3d = HudState {
        three_d: true,
        ..IDLE
    };
    assert!(shows(HudAction::Settings, in_3d) && !shows(HudAction::Settings, IDLE));
    // While talking the bar offers nothing.
    let talking = HudState {
        talking: true,
        three_d: true,
        first_person: true,
        ..town
    };
    assert!(BAR.into_iter().all(|action| !shows(action, talking)));

    // The Map button says where it goes.
    assert_eq!(
        label(HudAction::ToggleMap, TimeMode::TurnBased, false),
        "Map"
    );
    assert_eq!(
        label(HudAction::ToggleMap, TimeMode::TurnBased, true),
        "Town"
    );
}

fn hud_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        GamePlugin,
        PlaybackPlugin,
        TravelPlugin,
        HudPlugin,
    ))
    .insert_world(first_leg());
    app.world_mut().spawn((
        Window {
            resolution: WindowResolution::new(800, 600),
            ..default()
        },
        PrimaryWindow,
    ));
    app.update();
    app.world_mut()
        .resource_mut::<NextState<Mode>>()
        .set(Mode::Strategic);
    app.update();
    app.update();
    app
}

fn displayed(app: &mut App) -> Vec<HudAction> {
    let world = app.world_mut();
    world
        .query::<(&HudButton, &Node)>()
        .iter(world)
        .filter(|(_, node)| node.display != Display::None)
        .map(|(button, _)| button.0)
        .collect()
}

#[test]
fn leaving_the_title_shows_the_idle_buttons() {
    let mut app = hud_app();
    let mut shown = displayed(&mut app);
    shown.sort_by_key(|action| BAR.iter().position(|bar| bar == action));
    // The party starts in Sthepenhall, a town: the Map button shows,
    // and Donold follows.
    assert_eq!(
        shown,
        vec![
            HudAction::ToggleMap,
            HudAction::Travel,
            HudAction::MakeCamp,
            HudAction::Journal,
            HudAction::Pylgrym,
            HudAction::Pack,
            HudAction::Company,
            HudAction::ToggleClock
        ]
    );
}

#[test]
fn an_encounter_shows_the_card_with_its_road() {
    let mut app = hud_app();
    let world = &app.world().resource::<GameWorld>().0;
    let (from, to) = (world.party_at, world.find_place("falls").unwrap());
    app.world_mut()
        .resource_mut::<PlaybackQueue>()
        .0
        .push([Beat::Encounter { from, to }]);
    app.update();
    assert_eq!(displayed(&mut app), vec![HudAction::Continue]);
    let world = app.world_mut();
    let card = world
        .query_filtered::<&Node, With<EncounterCard>>()
        .single(world)
        .unwrap();
    assert_eq!(card.display, Display::Flex);
    let text = world
        .query_filtered::<&Text, With<CardText>>()
        .single(world)
        .unwrap();
    assert!(
        text.0.contains("Sthepenhall") && text.0.contains("Falls"),
        "{}",
        text.0
    );

    // It does not lie across the fight that follows.
    let wolf = Some(varif_core::mob::MobId::new("wolf"));
    let fight = varif_core::command::DebugCommand::ForceEncounter { mob: wolf };
    let game = &mut world.resource_mut::<GameWorld>().0;
    game.apply(varif_core::Command::Debug(fight)).unwrap();
    app.update();
    let world = app.world_mut();
    let mut cards = world.query_filtered::<&Node, With<EncounterCard>>();
    assert_eq!(cards.single(world).unwrap().display, Display::None);
}

/// In camp, a line says who lies in the open. On the road there is none, and
/// how long the stores last is told by the status panel.
#[test]
fn a_camp_says_who_has_no_tent() {
    let mut app = hud_app();
    let line = |app: &mut App| {
        let world = app.world_mut();
        let (node, children) = world
            .query_filtered::<(&Node, &Children), With<StalkerLine>>()
            .single(world)
            .unwrap();
        let text = world.get::<Text>(children[0]).unwrap().0.clone();
        (node.display != Display::None).then_some(text)
    };
    app.update();
    assert_eq!(line(&mut app), None);
    let world = &mut app.world_mut().resource_mut::<GameWorld>().0;
    let days = DebugCommand::Provision { days: 4 };
    world.apply(varif_core::Command::Debug(days)).unwrap();
    world.camped = true;
    app.update();
    assert_eq!(line(&mut app), None, "two share a rough bed");
    let world = &mut app.world_mut().resource_mut::<GameWorld>().0;
    let others = world.people.iter_mut().filter(|p| p.sheet.is_some());
    others.take(4).for_each(|person| person.in_party = true);
    app.update();
    let said = line(&mut app).unwrap();
    assert!(said.contains("sleep in the open"), "{said}");
    assert!(!said.contains("Food"), "{said}");
}

/// In camp, the rite's button gives the speaker, the spirit and the odds,
/// and pressing it speaks the rite.
#[test]
fn a_haunted_party_in_camp_can_speak_the_rite() {
    use varif_core::combat::{Haunt, HauntSource, HauntState};
    let mut app = hud_app();
    let world = &mut app.world_mut().resource_mut::<GameWorld>().0;
    let player = world.player_id().unwrap();
    world.people[player.index()]
        .sheet
        .as_mut()
        .unwrap()
        .learn_litany();
    world.camped = true;
    world.haunts.push(Haunt {
        spirit: 7,
        mob: varif_core::MobId::new("mahni"),
        source: HauntSource::WraithDefeat,
        state: HauntState::Dormant,
        mountain_nights: 0,
        started_on: world.date,
        rite_night: None,
    });
    let odds = world.camp_rites()[0].odds.to_string();
    app.update();
    assert!(displayed(&mut app).contains(&HudAction::SpeakRite));
    let world = app.world_mut();
    let label = world
        .query::<(&HudButton, &Children)>()
        .iter(world)
        .find(|(button, _)| button.0 == HudAction::SpeakRite)
        .map(|(_, children)| children[0])
        .unwrap();
    let words = world.get::<Text>(label).unwrap().0.clone();
    assert!(words.contains("The Pylgrym: cast out the Mahni"), "{words}");
    assert!(words.contains(&odds), "{words}");

    app.world_mut().write_message(HudAction::SpeakRite);
    app.update();
    app.update();
    assert!(!displayed(&mut app).contains(&HudAction::SpeakRite));
    let note = app
        .world()
        .resource::<crate::game::travel::HudNote>()
        .0
        .clone();
    assert!(note.is_some_and(|note| note.contains("the rite")));
}

/// The bar offers a way of travelling once the party owns a part of what
/// it takes, and never the one it goes by.
#[test]
fn the_bar_offers_the_ways_the_party_owns_something_for() {
    use varif_core::{Animal, AnimalCondition, MobId, Wagon};
    let mut world = first_leg();
    assert_eq!(ways(&world), [false; 3]);
    let mob = MobId::new(HORSE);
    world.animals.push(Animal {
        name: "Ash".into(),
        condition: AnimalCondition::fresh(varif_core::mob(&mob).unwrap()),
        mob,
        owner: world.player_id().unwrap(),
    });
    assert_eq!(ways(&world), [false, true, false]);
    world.wagons.push(Wagon {
        stands: Some(world.party_spot()),
        ..Wagon::default()
    });
    assert_eq!(ways(&world), [false, true, true]);
    world.travel_mode = TravelMode::Horse;
    let state = HudState {
        ways: ways(&world),
        ..IDLE
    };
    assert!(shows(HudAction::Go(TravelMode::OnFoot), state));
    assert!(shows(HudAction::Go(TravelMode::Caravan), state));
    assert!(!shows(HudAction::Go(TravelMode::Horse), state));
}

/// An encounter forced in a town has the town at both ends of its road.
#[test]
fn an_encounter_in_a_town_names_the_town_once() {
    let world = first_leg();
    let (town, falls) = (world.party_at, world.find_place("falls").unwrap());
    assert_eq!(
        card_words(&world, town, town),
        "Something meets the party in Sthepenhall."
    );
    assert_eq!(
        card_words(&world, town, falls),
        "Something meets the party on the road from Sthepenhall to Hylvynhani Falls."
    );
}

#[test]
fn a_tap_on_a_button_presses_it() {
    let mut app = hud_app();
    // Lay the Make camp button out by hand: no UI layout runs here.
    let world = app.world_mut();
    let button = world
        .query::<(Entity, &HudButton)>()
        .iter(world)
        .find(|(_, button)| button.0 == HudAction::MakeCamp)
        .map(|(entity, _)| entity)
        .unwrap();
    let mut entity = world.entity_mut(button);
    entity.get_mut::<ComputedNode>().unwrap().size = Vec2::new(100.0, 40.0);
    *entity.get_mut::<UiGlobalTransform>().unwrap() =
        UiGlobalTransform::from_translation(Vec2::new(200.0, 500.0));
    *entity.get_mut::<InheritedVisibility>().unwrap() = InheritedVisibility::VISIBLE;

    world.write_message(PointerGesture::Tap {
        at: Vec2::new(230.0, 510.0),
    });
    app.update();
    // The core refuses a camp inside a town: the press reached it.
    let note = app
        .world()
        .resource::<crate::game::travel::HudNote>()
        .0
        .clone();
    assert!(note.is_some_and(|note| note.contains("camp")));
}

#[test]
fn a_hidden_panel_does_not_block_taps() {
    let mut world = World::new();
    let node = ComputedNode {
        size: Vec2::new(200.0, 100.0),
        ..default()
    };
    let transform = UiGlobalTransform::from(bevy::math::Affine2::from_translation(Vec2::new(
        100.0, 50.0,
    )));
    world.spawn((node, transform, InheritedVisibility::HIDDEN, BlocksTaps));

    let mut query =
        world.query_filtered::<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), With<BlocksTaps>>();
    let panels = query.iter(&world);
    assert!(!panels
        .into_iter()
        .any(|(n, t, v)| v.get() && n.contains_point(*t, Vec2::new(100.0, 50.0))));

    // And once visible, the same rect does block.
    world.spawn((node, transform, InheritedVisibility::VISIBLE, BlocksTaps));
    let mut query =
        world.query_filtered::<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), With<BlocksTaps>>();
    let panels = query.iter(&world);
    assert!(panels
        .into_iter()
        .any(|(n, t, v)| v.get() && n.contains_point(*t, Vec2::new(100.0, 50.0))));
}

/// Walking there by itself is offered on the ground once there is somewhere to
/// go, with the map in hand or away, and how fast only while it walks.
#[test]
fn the_auto_walk_is_offered_on_the_ground_with_somewhere_to_go() {
    let ground = HudState {
        three_d: true,
        on_ground: true,
        no_map: true,
        ..IDLE
    };
    let bound = HudState {
        goal: true,
        ..ground
    };
    let held = HudState {
        no_map: false,
        map_held: true,
        ..bound
    };
    let walks = HudState {
        auto_walks: true,
        ..bound
    };
    let all = [
        HudAction::AutoWalk,
        HudAction::SlowerWalk,
        HudAction::FasterWalk,
    ];
    let shown = |state| all.map(|action| shows(action, state));
    assert_eq!(shown(ground), [false; 3]);
    assert_eq!(shown(bound), [true, false, false]);
    assert_eq!(shown(held), [true, false, false]);
    assert_eq!(shown(walks), [true; 3]);
    for state in [
        HudState {
            camped: true,
            ..bound
        },
        HudState {
            on_ground: false,
            ..bound
        },
        HudState {
            busy: true,
            ..walks
        },
    ] {
        assert_eq!(shown(state), [false; 3]);
    }
}

/// The panel over the buttons gives the player's stats and the company's
/// stores as they stand, tells what is low by its ink, waits for a journey to
/// play out, and leaves the screen to a page.
#[test]
fn the_status_panel_tells_stats_and_stores() {
    use super::status::{StatusPanel, StatusText};
    let written = |app: &mut App| -> Vec<(String, Color)> {
        let world = app.world_mut();
        let mut panels = world.query_filtered::<&Node, With<StatusPanel>>();
        if panels.single(world).unwrap().display == Display::None {
            return Vec::new();
        }
        world
            .query_filtered::<(&Text, &TextColor), With<StatusText>>()
            .iter(world)
            .map(|(text, colour)| (text.0.clone(), colour.0))
            .collect()
    };
    let ink = |lines: &[(String, Color)], words: &str| {
        lines
            .iter()
            .find(|(line, _)| line == words)
            .unwrap_or_else(|| panic!("no {words:?} in {lines:?}"))
            .1
    };
    let mut app = hud_app();
    let world = &mut app.world_mut().resource_mut::<GameWorld>().0;
    let days = DebugCommand::Provision { days: 4 };
    world.apply(varif_core::Command::Debug(days)).unwrap();
    let people = world.mouths();
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    (sheet.health, sheet.fatigue, sheet.resilience) = (100, 25, 64);
    app.update();
    let lines = written(&mut app);
    for words in [
        "Level 1",
        "100/100",
        "64/110",
        "Vitality 50  Willpower 40  Fortitude 80",
        "Food: 4 days",
        "Water: 4 days",
        "Wood: 4 nights",
        &format!("Supplies for {people} people"),
    ] {
        assert_eq!(ink(&lines, words), INK, "{words}");
    }
    assert_ne!(ink(&lines, "25/100"), INK);

    let take = |app: &mut App, kind, leave: u32| {
        let world = &mut app.world_mut().resource_mut::<GameWorld>().0;
        for person in &mut world.people {
            if let Some(sheet) = person.sheet.as_mut() {
                sheet.take(kind, u32::MAX);
            }
        }
        let sheet = world.people[player.index()].sheet.as_mut().unwrap();
        if leave > 0 {
            sheet.carry(varif_core::Item::supply(kind, leave));
        }
    };
    let idle = app.world().resource::<PlaybackQueue>().clone();
    let from = app.world().resource::<GameWorld>().0.party_at;
    let beat = Beat::Encounter { from, to: from };
    app.world_mut()
        .resource_mut::<PlaybackQueue>()
        .0
        .push([beat]);
    take(&mut app, varif_core::ItemType::Food, people);
    take(&mut app, varif_core::ItemType::Water, people - 1);
    take(&mut app, varif_core::ItemType::Wood, 0);
    app.update();
    assert_eq!(written(&mut app), lines, "still playing out");
    app.insert_resource(idle);
    app.update();
    let lines = written(&mut app);
    for words in ["Food: 1 day", "Water: under a day", "Wood: none"] {
        assert_ne!(ink(&lines, words), INK, "{words}");
    }

    app.insert_resource(crate::game::travel::JournalOpen(true));
    app.update();
    assert!(written(&mut app).is_empty());
}
