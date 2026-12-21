//! The dev menu's commands ([`DebugCommand`]): each bends one rule so play
//! can be set up by hand, and a run that used them still replays.

use varif_core::combat::Severity;
use varif_core::mob::MobId;
use varif_core::{
    load_world, Command, CommandError, Date, DebugCommand, Event, Item, ItemType, PersonId, Replay,
    SkyState, Stat, World,
};

mod common;
use common::FIRST_LEG;

fn debug(world: &mut World, log: &mut Replay, command: DebugCommand) -> Vec<Event> {
    log.apply(world, Command::Debug(command))
        .expect("the debug command is taken")
}

#[test]
fn the_dev_menu_sets_up_play_and_the_run_still_replays() {
    let mut world = load_world(FIRST_LEG).unwrap();
    let mut log = Replay::new(&world);
    let player = world.player_id().unwrap();

    // The clock, run forward to a time: the date rolls on.
    let tomorrow = world.date.next_day();
    let events = debug(
        &mut world,
        &mut log,
        DebugCommand::SetClock {
            date: tomorrow,
            hour: 6,
            minute: 30,
            simulate: true,
        },
    );
    assert!(matches!(&events[0], Event::DebugApplied { .. }));
    assert!(events.iter().any(|e| matches!(e, Event::DayPassed { .. })));
    assert_eq!((world.date, world.hour, world.minute), (tomorrow, 6, 30));

    // Set back outright: nothing between happens.
    let start = Date::new(tomorrow.year, 1, 1).unwrap();
    let events = debug(
        &mut world,
        &mut log,
        DebugCommand::SetClock {
            date: start,
            hour: 23,
            minute: 0,
            simulate: true,
        },
    );
    assert_eq!(events.len(), 1, "a raw set reports only itself");
    assert!(
        matches!(&events[0], Event::DebugApplied { what } if !what.contains("simulated")),
        "going back is not simulated"
    );
    assert_eq!((world.date, world.hour), (start, 23));

    // Anywhere on the map, off any road.
    let falls = world.find_place("falls").unwrap();
    debug(
        &mut world,
        &mut log,
        DebugCommand::Teleport {
            place: falls,
            site: None,
        },
    );
    assert_eq!(world.party_at, falls);
    assert!(world.journey.is_none() && !world.camped);
    assert_eq!(world.person(player).unwrap().at, falls);

    // Stats, wounds, healing and items.
    debug(
        &mut world,
        &mut log,
        DebugCommand::SetStat {
            person: player,
            stat: Stat::Fatigue,
            value: 7,
        },
    );
    debug(
        &mut world,
        &mut log,
        DebugCommand::AddWound {
            person: player,
            severity: Severity::Grave,
        },
    );
    let sheet = world.person(player).unwrap().sheet.as_ref().unwrap();
    assert_eq!(sheet.fatigue, 7);
    assert_eq!(sheet.wounds.len(), 1);
    assert!(sheet.health <= sheet.max_health());
    debug(&mut world, &mut log, DebugCommand::Heal { person: None });
    let sheet = world.person(player).unwrap().sheet.as_ref().unwrap();
    assert!(sheet.wounds.is_empty());
    assert_eq!(sheet.health, sheet.max_health());
    assert_eq!(sheet.fatigue, varif_core::BASE_FATIGUE);

    let copper = sheet.holding(ItemType::Copper);
    debug(
        &mut world,
        &mut log,
        DebugCommand::GiveItem {
            person: player,
            item: Item::supply(ItemType::Copper, 50),
        },
    );
    debug(
        &mut world,
        &mut log,
        DebugCommand::TakeItem {
            person: player,
            name: "Copper".into(),
            count: 20,
        },
    );
    let sheet = world.person(player).unwrap().sheet.as_ref().unwrap();
    assert_eq!(sheet.holding(ItemType::Copper), copper + 30);

    // Flags and the sky.
    debug(
        &mut world,
        &mut log,
        DebugCommand::SetFlag {
            flag: "met_the_abbot".into(),
            on: true,
        },
    );
    assert!(world.flags.contains("met_the_abbot"));
    debug(
        &mut world,
        &mut log,
        DebugCommand::SetWeather {
            sky: Some(SkyState::Storm),
        },
    );
    let climates =
        varif_core::Climates::parse(include_str!("../../../data/world/weather.ron")).unwrap();
    assert_eq!(world.party_weather(&climates).unwrap().sky, SkyState::Storm);

    // A fight on demand, and out of it again: the debug menu is taken in
    // a fight, where nothing else but the fight's own commands is.
    let events = debug(
        &mut world,
        &mut log,
        DebugCommand::ForceEncounter {
            mob: Some(MobId::new("wolf")),
        },
    );
    assert!(events.iter().any(|e| matches!(e, Event::FightBegan { .. })));
    assert!(world.fight.is_some());
    assert_eq!(world.apply(Command::Step), Err(CommandError::InFight));
    debug(&mut world, &mut log, DebugCommand::AbortFight);
    assert!(world.fight.is_none());

    assert_eq!(log.replay().unwrap(), world, "the run replays");
}

#[test]
fn the_dev_menu_refuses_what_cannot_be_done() {
    let mut world = load_world(FIRST_LEG).unwrap();
    let player = world.player_id().unwrap();
    let start = world.date;
    let cases = [
        (
            "an hour past the day",
            DebugCommand::SetClock {
                date: start,
                hour: 24,
                minute: 0,
                simulate: false,
            },
        ),
        (
            "a day past the end of the year",
            DebugCommand::SetClock {
                date: Date {
                    year: start.year,
                    day_of_year: 400,
                },
                hour: 6,
                minute: 0,
                simulate: false,
            },
        ),
        ("no fight to end", DebugCommand::AbortFight),
        (
            "an item with no name",
            DebugCommand::GiveItem {
                person: player,
                item: Item::goods(" ", 1),
            },
        ),
        (
            "a cell off the town grid",
            DebugCommand::TeleportCell { cell: (100_000, 0) },
        ),
        (
            "an unknown beast",
            DebugCommand::ForceEncounter {
                mob: Some(MobId::new("dragon")),
            },
        ),
    ];
    for (case, command) in cases {
        let before = world.clone();
        assert!(
            world.apply(Command::Debug(command)).is_err(),
            "{case} is refused"
        );
        assert!(world == before, "{case} changes nothing");
    }
}

#[test]
fn joining_by_the_dev_menu_keeps_their_post_and_schedule() {
    let mut world = load_world(FIRST_LEG).unwrap();
    let index = world
        .people
        .iter()
        .position(|p| !p.is_player() && !p.in_party && !p.dead)
        .expect("an NPC to take on");
    let id = PersonId(index as u32);
    let npc = &world.people[index];
    let (at, site, schedule) = (npc.at, npc.site, npc.schedule.clone());
    let join = || Command::Debug(DebugCommand::JoinParty { person: id });

    world.apply(join()).unwrap();
    let p = world.person(id).unwrap();
    assert!(p.in_party);
    assert_eq!(
        p.schedule, schedule,
        "their round is kept while they follow"
    );
    let before = p.before_joining.as_ref().unwrap();
    assert_eq!(
        (before.at, before.site),
        (at, site),
        "their own post is set aside"
    );

    let was = world.clone();
    assert_eq!(world.apply(join()), Err(CommandError::AlreadyInParty));
    assert!(world == was, "a refused join changes nothing");
}
