//! The Pylgrym's death ends the telling (Death and Capture, S1): the closing
//! page, and a world that stands still after it.

use varif_core::combat::{DefeatTable, Fate, FateRule, FOES};
use varif_core::command::AdvanceKind;
use varif_core::{
    load_world, ClosingPage, Command, CommandError, DebugCommand, Event, GameMinutes, GameSave,
    MobId, PersonId, Replay, Slayer, TerrainEdits, TimeMode, World,
};

mod common;
use common::FIRST_LEG;

fn person(world: &World, key: &str) -> PersonId {
    let index = world.people.iter().position(|p| p.key == key);
    PersonId(index.expect("the person should exist") as u32)
}

/// Everyone on the other side of the fight means to kill.
fn make_foes_lethal(world: &mut World) {
    let kill = FateRule {
        allowed: vec![Fate::Kill],
        default: Fate::Kill,
    };
    let table = DefeatTable {
        player: kill.clone(),
        followers: kill,
    };
    let fight = &mut world.fight.as_mut().unwrap().fight;
    fight.ai.defeat.insert(FOES, table);
}

/// The party so weak that any fight is lost.
fn weaken_the_party(world: &mut World) {
    for person in world.people.iter_mut().filter(|p| p.in_party) {
        if let Some(sheet) = person.sheet.as_mut() {
            sheet.health = 1;
        }
    }
}

/// The Pylgrym, with a companion, killed on the third day by the first
/// person of the town who fights back.
fn slain_by_a_person() -> (World, PersonId, Vec<Event>) {
    let mut world = load_world(FIRST_LEG).unwrap();
    for _ in 0..2 {
        world.apply(Command::Wait { hours: 24 }).unwrap();
    }
    let foe = person(&world, "jhonnohj");
    let (at, site) = (world.party_at, world.party_site);
    let jhonnohj = &mut world.people[foe.index()];
    jhonnohj.schedule = Default::default();
    (jhonnohj.at, jhonnohj.site) = (at, site);
    weaken_the_party(&mut world);
    world.apply(Command::BeginFight { person: foe }).unwrap();
    make_foes_lethal(&mut world);
    let events = world.apply(Command::AutoResolve).unwrap();
    (world, foe, events)
}

#[test]
fn the_closing_page_says_where_who_when_and_with_whom() {
    let (world, foe, events) = slain_by_a_person();
    let player = world.player_id().unwrap();
    assert!(
        events.contains(&Event::Killed {
            person: player,
            by: Some(foe)
        }),
        "{events:?}"
    );
    assert!(world.fight.is_none());
    assert_eq!(world.fallen.as_ref().unwrap().by, Slayer::Person(foe));
    let ClosingPage { name, lines } = world.closing_page().expect("the telling is over");
    assert_eq!(name, world.player().unwrap().name);
    let place = world.place_name(world.party_at);
    assert_eq!(lines[0], format!("Fell in {place}, on {}.", world.date));
    let foe_name = &world.person(foe).unwrap().name;
    assert_eq!(lines[1], format!("Killed by {foe_name}."));
    assert_eq!(lines[2], "2 days on the road.");
    assert_eq!(lines.len(), 4);
}

#[test]
fn a_companion_who_stood_there_is_named_even_if_they_fell_too() {
    let mut world = load_world(FIRST_LEG).unwrap();
    let friend = person(&world, "jhonnohj");
    world
        .apply(Command::Debug(DebugCommand::JoinParty { person: friend }))
        .unwrap();
    weaken_the_party(&mut world);
    let wolf = MobId::new("wolf");
    world
        .apply(Command::MeetMobs {
            mob: wolf.clone(),
            count: 6,
        })
        .unwrap();
    make_foes_lethal(&mut world);
    world.apply(Command::AutoResolve).unwrap();
    assert!(world.pylgrym_dead());
    let fallen = world.fallen.clone().unwrap();
    assert_eq!(fallen.by, Slayer::Mob(wolf));
    assert!(fallen.with.contains(&friend));
    let page = world.closing_page().unwrap();
    let name = &world.person(friend).unwrap().name;
    assert!(page.lines.iter().any(|line| line.contains(name.as_str())));
}

#[test]
fn a_living_pylgrym_has_no_closing_page() {
    let world = load_world(FIRST_LEG).unwrap();
    assert!(!world.pylgrym_dead());
    assert_eq!(world.closing_page(), None);
}

/// Travel, talk, fight, camp, and the quests: a dead Pylgrym does none of
/// it, and no clock moves.
#[test]
fn a_dead_pylgrym_does_nothing_more() {
    let (mut world, foe, _) = slain_by_a_person();
    let before = world.clone();
    let falls = world.find_place("falls").unwrap();
    for command in [
        Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(1),
        },
        Command::Interact { person: foe },
        Command::BeginFight { person: foe },
        Command::SubmitPlans {
            plans: Default::default(),
        },
        Command::AutoResolve,
        Command::MakeCamp,
        Command::Sleep,
        Command::Wait { hours: 1 },
        Command::Step,
        Command::WriteJournal { text: "I".into() },
        Command::SetTimeMode {
            mode: TimeMode::RealTime,
        },
        Command::Kill {
            person: foe,
            by: None,
        },
    ] {
        assert_eq!(
            world.apply(command.clone()),
            Err(CommandError::PylgrymDead),
            "{command:?}"
        );
    }
    assert_eq!(world.advance(60, AdvanceKind::Spend).minutes, 0);
    world.time_mode = TimeMode::RealTime;
    assert_eq!(world.advance_seconds(120).minutes, 0);
    world.time_mode = before.time_mode;
    assert!(world == before, "nothing changed");
}

/// The dev menu can end a telling, in a fight or out of one, and take it
/// back, and the run still replays.
#[test]
fn the_dev_menu_ends_a_telling_and_undoes_it() {
    let mut world = load_world(FIRST_LEG).unwrap();
    let mut log = Replay::new(&world);
    let player = world.player_id().unwrap();
    let slay = Command::Debug(DebugCommand::SlayPylgrym);
    log.apply(&mut world, slay.clone()).unwrap();
    assert!(world.closing_page().is_some());
    assert_eq!(world.apply(slay.clone()), Err(CommandError::PylgrymDead));
    log.apply(
        &mut world,
        Command::Debug(DebugCommand::Revive { person: player }),
    )
    .unwrap();
    assert_eq!(world.closing_page(), None);
    assert_eq!(world.fallen, None);

    let mob = MobId::new("wolf");
    log.apply(&mut world, Command::MeetMobs { mob, count: 2 })
        .unwrap();
    log.apply(&mut world, slay).unwrap();
    assert!(world.fight.is_none());
    assert_eq!(
        world.fallen.as_ref().unwrap().by,
        Slayer::Mob(MobId::new("wolf"))
    );
    assert!(log.replay().unwrap() == world);
}

/// A save from before the fight gives back exactly that world, and a save
/// from before this step still loads.
#[test]
fn a_save_from_before_the_fight_restores_it_exactly() {
    let mut world = load_world(FIRST_LEG).unwrap();
    world.apply(Command::Wait { hours: 3 }).unwrap();
    let before = world.clone();
    let save = GameSave::new(&world, None, &TerrainEdits::new())
        .to_ron()
        .unwrap();
    let mob = MobId::new("wolf");
    world.apply(Command::MeetMobs { mob, count: 2 }).unwrap();
    world
        .apply(Command::Debug(DebugCommand::SlayPylgrym))
        .unwrap();
    let mut back = GameSave::from_ron(&save).unwrap().world;
    // What no save carries comes from the map beside the data.
    back.map_positions = before.map_positions.clone();
    assert!(back == before);

    let mut older = before;
    older.started_on = None;
    let text = GameSave::new(&older, None, &TerrainEdits::new())
        .to_ron()
        .unwrap();
    assert!(!text.contains("started_on"));
    assert_eq!(GameSave::from_ron(&text).unwrap().world.started_on, None);
}
