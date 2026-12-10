//! Fights in the world (combat spec C2): what opens one, how its rounds are
//! played, what it records, and what it leaves behind.

use std::collections::BTreeMap;
use varif_core::combat::{ActorKey, CombatEvent, FightCause, Order, Plan, Side};
use varif_core::{
    load_world, time_on_foot, Command, CommandError, Event, FactionId, GameMinutes, PersonId,
    TimeMode, World,
};

mod common;
use common::FIRST_LEG;

fn person(world: &World, key: &str) -> PersonId {
    let index = world
        .people
        .iter()
        .position(|p| p.key == key)
        .expect("the person should exist");
    PersonId(index as u32)
}

fn walk(world: &mut World, stop: &str) {
    let to = world.find_place(stop).unwrap();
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

/// The party in Yhlgrym, standing with Jonnoj.
fn with_jonnoj() -> (World, PersonId) {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    walk(&mut world, "falls");
    walk(&mut world, "yhlgrym");
    let jonnoj = person(&world, "jonnoj");
    let site = world.person(jonnoj).unwrap().site.unwrap();
    if world.party_site != Some(site) {
        world.apply(Command::Walk { to: site }).unwrap();
    }
    (world, jonnoj)
}

/// Jonnoj's faction too hostile to talk, so talking opens a fight.
fn make_hostile(world: &mut World) {
    world
        .apply(Command::SetHostility {
            from: FactionId::ECUMENCI,
            toward: FactionId::PLAYER,
            index: 1,
        })
        .unwrap();
}

fn minutes(world: &World) -> u64 {
    world.absolute_hour() * 60 + u64::from(world.minute)
}

fn rounds(events: &[Event]) -> u64 {
    events
        .iter()
        .filter(|e| matches!(e, Event::FightRound { .. }))
        .count() as u64
}

fn assaults(world: &World) -> usize {
    world.crimes.iter().filter(|c| c.kind == "assault").count()
}

#[test]
fn someone_too_hostile_to_talk_to_opens_a_fight() {
    let (mut world, jonnoj) = with_jonnoj();
    make_hostile(&mut world);
    world
        .apply(Command::SetTimeMode {
            mode: TimeMode::RealTime,
        })
        .unwrap();

    let events = world.apply(Command::Interact { person: jonnoj }).unwrap();
    assert!(matches!(
        &events[..],
        [Event::TooHostileToTalk { .. }, Event::FightBegan { cause: FightCause::TooHostileToTalk { person }, .. }]
            if *person == jonnoj
    ));
    // The whole party against Jonnoj.
    let active = world.fight.as_ref().unwrap();
    let party = world.party().filter(|p| !p.dead).count().max(1);
    assert_eq!(active.fight.fighters.len(), party + 1);
    assert_eq!(
        active
            .fight
            .fighter(ActorKey::person("jonnoj"))
            .unwrap()
            .side,
        Side(1)
    );
    assert_eq!(world.time_mode, TimeMode::TurnBased);

    // While it is on, nothing but the fight is accepted.
    assert_eq!(world.apply(Command::Step), Err(CommandError::InFight));
    assert_eq!(
        world.apply(Command::Interact { person: jonnoj }),
        Err(CommandError::InFight)
    );
}

#[test]
fn a_fight_is_saved_between_rounds() {
    let (mut world, jonnoj) = with_jonnoj();
    make_hostile(&mut world);
    world.apply(Command::Interact { person: jonnoj }).unwrap();
    world
        .apply(Command::SubmitPlans {
            plans: BTreeMap::new(),
        })
        .unwrap();
    let reloaded = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(reloaded.fight, world.fight);
    assert_eq!(reloaded.fight.as_ref().unwrap().fight.round, 2);
}

#[test]
fn a_fight_played_out_ends_and_writes_back() {
    let (mut world, jonnoj) = with_jonnoj();
    make_hostile(&mut world);
    world
        .apply(Command::SetTimeMode {
            mode: TimeMode::RealTime,
        })
        .unwrap();
    world.apply(Command::Interact { person: jonnoj }).unwrap();
    let start = minutes(&world);

    let events = world.apply(Command::AutoResolve).unwrap();
    let ended = events.iter().any(|e| matches!(e, Event::FightEnded { .. }));
    assert!(ended, "the fight should end within the round limit");
    assert!(world.fight.is_none());
    assert_eq!(world.time_mode, TimeMode::RealTime);

    // Six seconds a round, on the clock in whole minutes.
    assert_eq!(minutes(&world) - start, rounds(&events) * 6 / 60);

    // Somebody went down and got up at 1 health, or broke and ran. Jonnoj
    // wins or runs here, so no fate waits for the player and nobody dies:
    // the Ecumenci's placeholder table has no Kill.
    let any = |what: fn(&CombatEvent) -> bool| {
        events
            .iter()
            .any(|e| matches!(e, Event::FightRound { events, .. } if events.iter().any(what)))
    };
    let downed = any(|c| matches!(c, CombatEvent::Downed { .. }));
    let fled = any(|c| matches!(c, CombatEvent::Fled { .. }));
    assert!(downed || fled);
    for person in &world.people {
        assert!(!person.dead);
        if let Some(sheet) = &person.sheet {
            assert!(sheet.health >= 1);
        }
    }
    if downed {
        let healths: Vec<u32> = [world.player_id().unwrap(), jonnoj]
            .iter()
            .map(|id| world.person(*id).unwrap().sheet.as_ref().unwrap().health)
            .collect();
        assert!(healths.contains(&1));
    }
}

#[test]
fn fighting_back_is_no_crime_but_each_first_strike_is_reported() {
    let (mut world, jonnoj) = with_jonnoj();
    make_hostile(&mut world);
    world.apply(Command::Interact { person: jonnoj }).unwrap();
    let events = world.apply(Command::AutoResolve).unwrap();
    let player = world.player_id().unwrap();
    let attacked: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::Attacked { person, by } => Some((*person, *by)),
            _ => None,
        })
        .collect();
    assert!(attacked.contains(&(jonnoj, Some(player))));
    assert!(attacked.iter().any(|(_, by)| *by == Some(jonnoj)));
    let mut pairs = attacked.clone();
    pairs.sort();
    pairs.dedup();
    assert_eq!(
        pairs.len(),
        attacked.len(),
        "each pair is reported once a fight"
    );
    assert_eq!(assaults(&world), 0);
}

#[test]
fn attacking_someone_is_an_assault() {
    let (mut world, jonnoj) = with_jonnoj();
    let events = world.apply(Command::BeginFight { person: jonnoj }).unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::FightBegan {
            cause: FightCause::PlayerAttack { .. },
            ..
        }
    )));
    world.apply(Command::AutoResolve).unwrap();
    assert!(assaults(&world) > 0);
}

#[test]
fn attacking_a_bandit_is_no_crime() {
    let (mut world, jonnoj) = with_jonnoj();
    world.people[jonnoj.index()].sheet.as_mut().unwrap().primary = FactionId::BANDIT;
    world.apply(Command::BeginFight { person: jonnoj }).unwrap();
    world.apply(Command::AutoResolve).unwrap();
    assert_eq!(assaults(&world), 0);
}

#[test]
fn the_party_plans_only_its_own() {
    let (mut world, jonnoj) = with_jonnoj();
    assert_eq!(
        world.apply(Command::SubmitPlans {
            plans: BTreeMap::new()
        }),
        Err(CommandError::NoFight)
    );
    assert_eq!(
        world.apply(Command::AutoResolve),
        Err(CommandError::NoFight)
    );

    world.apply(Command::BeginFight { person: jonnoj }).unwrap();
    let foe = ActorKey::person("jonnoj");
    let before = world.clone();
    assert_eq!(
        world.apply(Command::SubmitPlans {
            plans: [(foe, Plan::of([Order::Hold]))].into(),
        }),
        Err(CommandError::NotYourFighter(foe))
    );
    assert_eq!(world, before);
}

#[test]
fn the_party_can_run() {
    let (mut world, jonnoj) = with_jonnoj();
    world.apply(Command::BeginFight { person: jonnoj }).unwrap();
    let party: BTreeMap<ActorKey, Plan> = world
        .fight
        .as_ref()
        .unwrap()
        .fight
        .fighters
        .values()
        .filter(|f| f.side == Side::PARTY)
        .map(|f| (f.key, Plan::of([Order::Flee])))
        .collect();
    let events = world.apply(Command::SubmitPlans { plans: party }).unwrap();
    assert!(events.iter().any(|e| matches!(e, Event::FightEnded { .. })));
    assert!(world.fight.is_none());
}

#[test]
fn the_same_fight_plays_the_same_way() {
    let play = || {
        let (mut world, jonnoj) = with_jonnoj();
        world.apply(Command::BeginFight { person: jonnoj }).unwrap();
        let events = world.apply(Command::AutoResolve).unwrap();
        (world, events)
    };
    let (world_a, events_a) = play();
    let (world_b, events_b) = play();
    assert_eq!(events_a, events_b);
    assert_eq!(world_a, world_b);
}

#[test]
fn the_player_cannot_attack_themself() {
    let (mut world, _) = with_jonnoj();
    let player = world.player_id().unwrap();
    assert_eq!(
        world.apply(Command::BeginFight { person: player }),
        Err(CommandError::NotAnNpc)
    );
}
