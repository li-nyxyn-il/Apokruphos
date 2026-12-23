//! Robbers on the road (Death and Capture, S5): when they turn up, what
//! they ask, and how long they stay away.

use varif_core::captivity::CaptorKind;
use varif_core::combat::{Fate, FightCause, FOES};
use varif_core::robbers::robbers;
use varif_core::{
    load_world_with, Command, CommandError, DebugCommand, Distance, Event, FactionId, GameMinutes,
    GameSave, Item, ItemType, PersonId, PlaceId, RobberChoice, TerrainEdits, World,
};

mod common;

const FACTIONS: &str = include_str!("../../../data/factions.ron");

/// On the road from the Falls to Yhlgrym, with this much copper.
fn on_the_road(copper: u32) -> World {
    let mut world = load_world_with(common::FIRST_LEG, Some(FACTIONS), &common::people()).unwrap();
    common::without_encounters(&mut world);
    set_purse(&mut world, copper);
    let place = place(&world, "falls");
    let go = DebugCommand::Teleport { place, site: None };
    world.apply(Command::Debug(go)).unwrap();
    set_out(&mut world);
    world
}

fn set_out(world: &mut World) {
    let to = place(world, "yhlgrym");
    let walked = Distance::ZERO;
    world.apply(Command::WalkRoad { to, walked }).unwrap();
}

fn place(world: &World, key: &str) -> PlaceId {
    world.find_place(key).unwrap()
}

fn set_purse(world: &mut World, copper: u32) {
    let player = world.player_id().unwrap();
    for person in world.people.iter_mut().filter(|p| p.in_party) {
        if let Some(sheet) = person.sheet.as_mut() {
            for coin in ItemType::COINS {
                sheet.take(coin, u32::MAX);
            }
        }
    }
    if copper > 0 {
        let sheet = world.people[player.index()].sheet.as_mut().unwrap();
        sheet.carry(Item::supply(ItemType::Copper, copper));
    }
}

fn meet(world: &mut World) -> Vec<Event> {
    let events = world.apply(Command::Debug(DebugCommand::MeetRobbers));
    let events = events.unwrap();
    assert!(world.is_held_up());
    events
}

fn answer(world: &mut World, choice: RobberChoice) -> Result<Vec<Event>, CommandError> {
    world.apply(Command::AnswerRobbers(choice))
}

fn band(world: &World) -> Vec<PersonId> {
    world.holdup.as_ref().unwrap().people.clone()
}

/// The first day this road's robbers may be met again, from today.
fn quiet_for(world: &World) -> u32 {
    world.bands[0].back_on.days_since(world.date)
}

/// Leaves everyone on one side of the fight with 1 health.
fn weaken(world: &mut World, party: bool) {
    let active = world.fight.as_mut().unwrap();
    for (key, id) in &active.people {
        if world.people[id.index()].in_party == party {
            active.fight.fighters.get_mut(key).unwrap().health = 1;
        }
    }
}

fn play_out(world: &mut World, fate: Fate) -> Vec<Event> {
    let mut events = world.apply(Command::AutoResolve).unwrap();
    let due = events.iter().find_map(|event| match event {
        Event::FatesDue { fighters } => Some(fighters.clone()),
        _ => None,
    });
    for fighter in due.unwrap_or_default() {
        let choose = Command::ChooseFate { fighter, fate };
        events.extend(world.apply(choose).unwrap());
    }
    assert!(world.fight.is_none() && world.holdup.is_none());
    events
}

/// They want payment before they strike, and have it.
#[test]
fn they_ask_before_they_strike() {
    let mut world = on_the_road(1000);
    meet(&mut world);
    assert!(world.fight.is_none());
    let people = band(&world);
    let (fewest, most) = robbers().group;
    assert!((fewest..=most).contains(&(people.len() as u32)));
    for id in &people {
        let robber = world.person(*id).unwrap();
        let sheet = robber.sheet.as_ref().unwrap();
        assert_eq!(sheet.primary, FactionId::BANDIT);
        assert!(sheet.age >= 18);
        assert_eq!(world.current_site_of(robber), None, "in no town");
    }
    // Nothing else happens until they have an answer.
    let wait = Command::Wait { hours: 1 };
    assert_eq!(world.apply(wait.clone()), Err(CommandError::Stopped));
    let text = GameSave::new(&world, None, &TerrainEdits::default());
    let text = text.to_ron().unwrap();
    assert_eq!(GameSave::from_ron(&text).unwrap().world, world);

    answer(&mut world, RobberChoice::Pay).unwrap();
    assert_eq!(world.party_purse(), 750, "a quarter");
    let leader = world.people[people[0].index()].sheet.as_ref().unwrap();
    assert_eq!(leader.purse(), 250);
    assert!(!world.is_barred() && world.journey.is_some());
    assert_eq!(quiet_for(&world), robbers().paid_days);
    world.apply(wait).unwrap();
}

/// They ask for all of a thin purse, and an empty one can still give in.
#[test]
fn an_empty_purse_has_a_way_past() {
    let mut poor = on_the_road(60);
    meet(&mut poor);
    answer(&mut poor, RobberChoice::Pay).unwrap();
    assert_eq!(poor.party_purse(), 0);

    let mut world = on_the_road(0);
    meet(&mut world);
    let page = world.pressing_page().unwrap();
    assert_eq!(page.choices.len(), 2);
    assert_eq!(
        answer(&mut world, RobberChoice::Pay),
        Err(CommandError::CannotAfford)
    );
    let events = answer(&mut world, RobberChoice::GiveIn).unwrap();
    let robbed = |e: &Event| matches!(e, Event::Robbed { .. });
    assert!(events.iter().any(robbed));
    assert!(!world.is_barred() && world.journey.is_some());
    assert!(world.crimes.is_empty(), "nobody's crime but theirs");
}

/// Beaten, they stay away a hundred days, and harming them is no crime.
#[test]
fn beaten_robbers_stay_away() {
    let mut world = on_the_road(1000);
    meet(&mut world);
    let people = band(&world);
    let events = answer(&mut world, RobberChoice::Fight).unwrap();
    let cause = FightCause::Robbers { person: people[0] };
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::FightBegan { cause: c, .. } if *c == cause)));
    weaken(&mut world, false);
    play_out(&mut world, Fate::Kill);
    assert!(world.crimes.is_empty());
    assert_eq!(quiet_for(&world), 100);

    // Every day something turns up, and for a hundred it is never robbers.
    for road in &mut world.roads {
        road.encounter_chance = 100;
    }
    world.journey.as_mut().unwrap().encounter_chance = 100;
    let beaten_on = world.date;
    for _ in 0..400 {
        let events = wait_a_day(&mut world);
        if events.iter().any(is_robbery) {
            break;
        }
    }
    assert!(world.is_held_up(), "they do come back");
    assert!(world.date.days_since(beaten_on) >= 100);
    // Others, in place of the dead.
    for id in band(&world) {
        assert!(!world.person(id).unwrap().dead);
    }
}

fn is_robbery(event: &Event) -> bool {
    matches!(event, Event::StoppedByRobbers { .. })
}

/// Stands on the road for a day. Whatever animals come are left at once.
fn wait_a_day(world: &mut World) -> Vec<Event> {
    let events = world.apply(Command::Wait { hours: 24 }).unwrap();
    if world.fight.take().is_some() {
        world.time_mode = varif_core::TimeMode::TurnBased;
    }
    for person in world.people.iter_mut().filter(|p| p.in_party) {
        if let Some(sheet) = person.sheet.as_mut() {
            sheet.rest_fully();
        }
    }
    events
}

/// Losing to them ends in one of the bandits' own outcomes, and what they
/// kept is there to be won back.
#[test]
fn a_lost_fight_goes_by_the_bandits_table() {
    let mut seen = Vec::new();
    for days in 0..12u32 {
        let mut world = on_the_road(1000);
        world.date = world.date.plus_days(days);
        meet(&mut world);
        let leader = band(&world)[0];
        answer(&mut world, RobberChoice::Fight).unwrap();
        weaken(&mut world, true);
        let events = play_out(&mut world, Fate::Leave);
        let lost = |e: &Event| {
            matches!(e, Event::FightEnded { outcome, .. }
                if *outcome == varif_core::combat::Outcome::Won(FOES))
        };
        if !events.iter().any(lost) {
            continue;
        }
        let player = world.player_id().unwrap();
        assert!(!world.person(player).unwrap().dead);
        assert_eq!(quiet_for(&world), robbers().paid_days);
        if let Some(held) = &world.captivity {
            assert_eq!(held.kind, CaptorKind::Robbers);
            assert!(world.journey.is_some(), "a camp by the road");
            seen.push("held");
        } else if world.party_purse() < 1000 {
            let sheet = world.people[leader.index()].sheet.as_ref().unwrap();
            assert!(sheet.purse() > 0);
            seen.push("robbed");
        }
    }
    assert!(seen.contains(&"robbed"), "{seen:?}");
}

/// They are likelier at night and where two regions meet, keep away from
/// caravans' guards, and never come on a road where nothing does.
#[test]
fn night_and_borders_are_worse() {
    let mut world = on_the_road(0);
    let [hall, falls, yhlgrym] = ["sthepenhall", "falls", "yhlgrym"].map(|k| place(&world, k));
    world.hour = 12;
    assert_eq!(world.robber_share(hall, falls), 15);
    assert_eq!(world.robber_share(yhlgrym, falls), 30);
    world.hour = 23;
    assert_eq!(world.robber_share(falls, hall), 30);
    assert_eq!(world.robber_share(falls, yhlgrym), 60);
    for _ in 0..60 {
        assert!(!wait_a_day(&mut world).iter().any(is_robbery));
    }
}

/// How often it happens on the real roads, and never on the same step as
/// animals. The share goes in the pull request.
#[test]
fn robbers_and_animals_never_come_together() {
    let world = load_world_with(common::FIRST_LEG, Some(FACTIONS), &common::people()).unwrap();
    let (mut days, mut robbed, mut met) = (0u32, 0u32, 0u32);
    for (from, to) in [
        ("sthepenhall", "falls"),
        ("falls", "yhlgrym"),
        ("yhlgrym", "atzhaim"),
    ] {
        let mut world = world.clone();
        let (from, to) = (place(&world, from), place(&world, to));
        let go = DebugCommand::Teleport {
            place: from,
            site: None,
        };
        world.apply(Command::Debug(go)).unwrap();
        let walked = Distance::ZERO;
        world.apply(Command::WalkRoad { to, walked }).unwrap();
        for _ in 0..1000 {
            // The day's roll comes at the end of the first order in it: here
            // at each hour of the day in turn.
            let time = GameMinutes::from_hours(1 + days % 24);
            let hours = time.minutes() / 60;
            days += 1;
            world.hour = 0;
            world.minute = 0;
            world.date = world.date.next_day();
            let events = world.apply(Command::Wait { hours }).unwrap();
            let robbery = events.iter().any(is_robbery);
            let animals = events.iter().any(|e| matches!(e, Event::MobsMet { .. }));
            assert!(!(robbery && animals));
            robbed += u32::from(robbery);
            met += u32::from(animals);
            world.fight = None;
            world.holdup = None;
            for band in &mut world.bands {
                band.back_on = world.date;
            }
        }
    }
    println!("{days} road days: {robbed} with robbers, {met} with animals");
    let share = robbed * 1000 / days;
    assert!((5..=100).contains(&share), "{share} in 1000");
    assert!(met > robbed);
}

/// The same day on the same road brings the same band.
#[test]
fn a_robbery_replays() {
    let (mut a, mut b) = (on_the_road(500), on_the_road(500));
    assert_eq!(meet(&mut a), meet(&mut b));
    assert_eq!(a, b);
}
