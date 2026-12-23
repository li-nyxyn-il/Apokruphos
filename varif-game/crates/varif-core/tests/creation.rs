//! Character creation: the player's name and sheet are chosen by a command,
//! once, before anything else happens.

mod common;
use common::FIRST_LEG;
use varif_core::text::event_line;
use varif_core::{
    load_world, AdvanceKind, Akstada, Blood, Command, CommandError, Event, FactionId, Heritage,
    PlayerSetup, Replay, SheetError, TimeMode, Tongue, World, MAX_AGE, MIN_AGE,
};

fn first_leg() -> World {
    load_world(FIRST_LEG).expect("the first leg data should load")
}

fn ysolde(world: &World) -> PlayerSetup {
    let audsen = world
        .factions
        .iter()
        .find(|faction| faction.joinable)
        .expect("a faction is open to the player");
    PlayerSetup {
        name: "  Ysolde \n Marr ".into(),
        age: 27,
        blood: Blood::Blue,
        heritage: Heritage::Vhinhili,
        akstada: Akstada::Raven,
        tongues: vec![Tongue::Vinhili, Tongue::Yhlgori],
        background: " Kept bees above the Vin. ".into(),
        primary: FactionId::PLAYER,
        secondary: vec![audsen.id.clone()],
        perilous_roads: true,
    }
}

/// The choices land on the player. The pack, the stats and everyone else
/// stay as the data gave them.
#[test]
fn the_choices_become_the_player_and_the_pack_stays() {
    let mut world = first_leg();
    let before = world.clone();
    let setup = ysolde(&world);
    let events = world
        .apply(Command::ConfigurePlayer(setup.clone()))
        .unwrap();
    assert!(matches!(&events[0], Event::PlayerConfigured { name, .. } if name == "Ysolde Marr"));
    assert_eq!(
        event_line(&world, &events[0]),
        "Ysolde Marr sets out on the Pylgrymage."
    );

    let player = world.player().unwrap();
    assert_eq!(player.name, "Ysolde Marr");
    let mut wanted = before.player().unwrap().sheet.clone().unwrap();
    assert!(!wanted.inventory.is_empty(), "the sample pack");
    wanted.age = 27;
    wanted.blood = Blood::Blue;
    wanted.heritage = Heritage::Vhinhili;
    wanted.akstada = Akstada::Raven;
    wanted.tongues = setup.tongues;
    wanted.background = "Kept bees above the Vin.".into();
    wanted.secondary = setup.secondary;
    assert_eq!(player.sheet.as_ref(), Some(&wanted));

    let id = before.player_id().unwrap();
    for (index, person) in before.people.iter().enumerate() {
        if index != id.index() {
            assert_eq!(person, &world.people[index]);
        }
    }
}

/// The screen starts from the player in the data, which is itself a sheet
/// the world accepts.
#[test]
fn the_player_in_the_data_can_be_kept() {
    let mut world = first_leg();
    let setup = PlayerSetup::of(&world).unwrap();
    assert_eq!(setup.name, "The Pylgrym");
    let before = world.people.clone();
    world.apply(Command::ConfigurePlayer(setup)).unwrap();
    assert_eq!(world.people, before);
}

type Spoil = fn(&mut PlayerSetup);

/// A refused sheet says why and changes nothing, so it can be put right.
#[test]
fn a_blank_name_or_an_invalid_sheet_is_refused_and_changes_nothing() {
    let nowhere = FactionId::new("no-such-faction");
    let closed = FactionId::new("shut");
    let cases: Vec<(Spoil, CommandError)> = vec![
        (|s| s.name = " \n ".into(), CommandError::EmptyPlayerName),
        (
            |s| s.age = MIN_AGE - 1,
            CommandError::BadSheet(SheetError::AgeOutOfRange(MIN_AGE - 1)),
        ),
        (
            |s| s.age = MAX_AGE + 1,
            CommandError::BadSheet(SheetError::AgeOutOfRange(MAX_AGE + 1)),
        ),
        (
            |s| s.tongues.clear(),
            CommandError::BadSheet(SheetError::NoTongue),
        ),
        (
            |s| s.background = "  ".into(),
            CommandError::BadSheet(SheetError::BlankBackground),
        ),
        (
            |s| s.secondary = vec![s.primary.clone()],
            CommandError::BadSheet(SheetError::FactionRepeated(FactionId::PLAYER)),
        ),
        (
            |s| s.primary = FactionId::new("no-such-faction"),
            CommandError::UnknownFaction(nowhere),
        ),
        (
            |s| s.secondary = vec![FactionId::new("shut")],
            CommandError::NotJoinable(closed),
        ),
    ];
    let mut world = first_leg();
    world.factions.push(varif_core::Faction::new(
        FactionId::new("shut"),
        "Shut",
        false,
    ));
    let before = world.clone();
    for (spoil, error) in cases {
        let mut setup = ysolde(&world);
        spoil(&mut setup);
        assert_eq!(world.apply(Command::ConfigurePlayer(setup)), Err(error));
        assert!(world == before);
    }
    let setup = ysolde(&world);
    world.apply(Command::ConfigurePlayer(setup)).unwrap();
}

/// Anything that has happened is the journey's start: a choice already made,
/// any other command, or time on the clock. A refused command is nothing.
#[test]
fn it_is_refused_once_the_journey_has_started() {
    let refused = |mut world: World| {
        let before = world.clone();
        let setup = ysolde(&world);
        assert_eq!(
            world.apply(Command::ConfigurePlayer(setup)),
            Err(CommandError::JourneyStarted)
        );
        assert!(world == before);
    };

    let mut world = first_leg();
    let setup = ysolde(&world);
    world.apply(Command::ConfigurePlayer(setup)).unwrap();
    refused(world);

    let mut world = first_leg();
    let falls = world.find_place("falls").unwrap();
    world
        .apply(Command::Travel {
            to: falls,
            time: varif_core::GameMinutes::from_hours(1),
        })
        .unwrap();
    refused(world);

    let mut world = first_leg();
    world.advance(1, AdvanceKind::Spend);
    refused(world);

    let mut world = first_leg();
    world.time_mode = TimeMode::RealTime;
    world.advance_seconds(1);
    refused(world);

    let mut world = first_leg();
    assert!(world.apply(Command::Wait { hours: 0 }).is_err());
    assert_eq!(world.advance(1, AdvanceKind::Elapsed).minutes, 0);
    let setup = ysolde(&world);
    world.apply(Command::ConfigurePlayer(setup)).unwrap();
}

/// The log starts from the world as loaded, and holds the choice.
#[test]
fn a_replay_rebuilds_the_same_pylgrym() {
    let mut world = first_leg();
    let mut replay = Replay::new(&world);
    let setup = ysolde(&world);
    replay
        .apply(&mut world, Command::ConfigurePlayer(setup))
        .unwrap();
    replay
        .apply(&mut world, Command::Wait { hours: 3 })
        .unwrap();
    let read = Replay::from_ron(&replay.to_ron().unwrap()).unwrap();
    let again = read.replay().unwrap();
    assert_eq!(again.player().unwrap().name, "Ysolde Marr");
    assert!(again.people == world.people);
    assert_eq!(again.absolute_minute(), world.absolute_minute());
}

/// A save from before this was kept is of a journey under way.
#[test]
fn an_old_save_counts_as_started() {
    let world = first_leg();
    let text = ron::to_string(&world).unwrap();
    assert!(!World::from_ron(&text).unwrap().journey_started);
    let old = text.replace("journey_started:false,", "");
    assert_ne!(old, text);
    assert!(World::from_ron(&old).unwrap().journey_started);
}

/// Ecumene was a tongue until 22 Dec 2026. A save that names it reads it as
/// Yhlgori, and someone listed with both has Yhlgori once.
#[test]
fn an_old_save_reads_ecumene_as_yhlgori_once() {
    let mut world = first_leg();
    let id = world.player_id().unwrap();
    let sheet = |world: &World| world.people[id.index()].sheet.clone().unwrap();
    for (now, before) in [
        // Both listed, in each order.
        (
            vec![Tongue::Yhlgori, Tongue::Koloudian],
            "Yhlgori,Ecumene,Koloudian",
        ),
        (
            vec![Tongue::Yhlgori, Tongue::Koloudian],
            "Ecumene,Yhlgori,Koloudian",
        ),
        // Ecumene alone.
        (
            vec![Tongue::Yhlgori, Tongue::Koloudian],
            "Ecumene,Koloudian",
        ),
    ] {
        world.people[id.index()].sheet.as_mut().unwrap().tongues = now.clone();
        let text = ron::to_string(&world).unwrap();
        let old = text.replace(
            "tongues:[Yhlgori,Koloudian]",
            &format!("tongues:[{before}]"),
        );
        assert_ne!(old, text);
        let read = World::from_ron(&old).unwrap();
        assert_eq!(sheet(&read).tongues, now, "{before}");
        sheet(&read).check().unwrap();
        assert!(!ron::to_string(&read).unwrap().contains("Ecumene"));
    }
}

/// A replay whose player chose both tongues still plays.
#[test]
fn an_old_replay_that_chose_ecumene_still_plays() {
    let mut world = first_leg();
    let mut replay = Replay::new(&world);
    let mut setup = ysolde(&world);
    setup.tongues = vec![Tongue::Yhlgori, Tongue::Koloudian];
    replay
        .apply(&mut world, Command::ConfigurePlayer(setup))
        .unwrap();
    let text = ron::to_string(&replay).unwrap();
    let old = text.replace("[Yhlgori,Koloudian]", "[Yhlgori,Ecumene,Koloudian]");
    assert_ne!(old, text);
    let again = Replay::from_ron(&old).unwrap().replay().unwrap();
    assert!(again.people == world.people);
}

/// It is off until it is chosen.
#[test]
fn perilous_roads_are_chosen_at_the_start() {
    let mut world = first_leg();
    assert!(!PlayerSetup::of(&world).unwrap().perilous_roads);
    let setup = ysolde(&world);
    world.apply(Command::ConfigurePlayer(setup)).unwrap();
    assert!(world.perilous_roads);
}
