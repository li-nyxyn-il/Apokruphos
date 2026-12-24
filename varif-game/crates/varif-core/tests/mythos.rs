//! Tales and Mythos (levelling, R6): how far a tale has got, what it does to
//! strangers and robbers, and what makes one.

use std::collections::BTreeMap;
use varif_core::combat::{Fate, Side, Standing};
use varif_core::mythos::{tale_day, FEARED_MORALE, MYTHOS_ATTITUDE, MYTHOS_STEPS};
use varif_core::{
    load_world, stand_before, Command, Compare, Condition, DebugCommand, Event, FactionId, MobId,
    PersonId, PlaceId, Tale, Tone, World,
};

mod common;
use common::FIRST_LEG;

fn first_leg() -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    world
}

fn person(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).expect("the person should exist")
}

fn place(world: &World, key: &str) -> PlaceId {
    world.find_place(key).expect("the place should exist")
}

fn attitude(world: &World, key: &str) -> u32 {
    world.standing(person(world, key)).unwrap().attitude
}

/// Tells a tale of something done at `at` today.
fn tell(world: &mut World, key: &str, at: &str, tone: Tone, size: u32) -> Tale {
    let tale = Tale {
        key: key.to_string(),
        text: "did it".to_string(),
        at: place(world, at),
        on: world.date,
        tone,
        size,
    };
    world.tales.push(tale.clone());
    tale
}

fn talk(world: &mut World, key: &str) -> Vec<Event> {
    let id = person(world, key);
    stand_before(world, id);
    let events = world.apply(Command::Interact { person: id }).unwrap();
    if world.conversation.is_some() {
        world.apply(Command::EndConversation).unwrap();
    }
    events
}

/// A tale is known at once where it happened, and elsewhere after a day for
/// each day's ride of road, however the days pass.
#[test]
fn a_tale_goes_a_days_ride_each_day() {
    let mut world = first_leg();
    let tale = tell(&mut world, "t", "falls", Tone::Honoured, 2);
    let (falls, yhlgrym) = (place(&world, "falls"), place(&world, "yhlgrym"));
    let road = world.road_between(falls, yhlgrym).unwrap().length;
    let days = road.walk_minutes().div_ceil(tale_day().walk_minutes());
    assert!(days >= 1);
    assert_eq!(world.tale_reaches(&tale, falls), Some(world.date));
    let day = world.date.plus_days(days);
    assert_eq!(world.tale_reaches(&tale, yhlgrym), Some(day));
    assert_eq!(world.mythos_at(falls).level, 1);

    // A day too soon, and the town has not heard.
    world.date = tale.on.plus_days(days - 1);
    assert_eq!(world.mythos_at(yhlgrym).total, 0);
    let mut jumped = world.clone();
    jumped.date = tale.on.plus_days(days);
    let mut waited = world;
    while waited.date < jumped.date {
        waited.apply(Command::Wait { hours: 1 }).unwrap();
    }
    for world in [&jumped, &waited] {
        assert_eq!(world.tales_at(yhlgrym), [&tale]);
        assert_eq!(world.mythos_at(yhlgrym).level, 1);
    }
    // Further along the road takes longer, and two roads add up.
    let far = place(&jumped, "atzhaim");
    assert!(jumped.tale_reaches(&tale, far).unwrap() > day);
}

#[test]
fn the_levels_follow_the_total_of_every_tale() {
    let mut world = first_leg();
    assert_eq!((world.mythos().level, world.mythos().tone), (0, None));
    let mut levels = Vec::new();
    for n in 1..=30 {
        tell(&mut world, &n.to_string(), "falls", Tone::Feared, 1);
        levels.push(world.mythos().level);
    }
    for (level, step) in MYTHOS_STEPS.iter().enumerate().skip(1) {
        assert_eq!(levels[*step as usize - 1], level as u32);
        assert_eq!(levels[*step as usize - 2], level as u32 - 1);
    }
    assert_eq!(world.mythos().tone, Some(Tone::Feared));
    // Honour and fear add up to one name, and an even weight leans nowhere.
    for n in 31..=60 {
        tell(&mut world, &n.to_string(), "falls", Tone::Honoured, 1);
    }
    assert_eq!((world.mythos().level, world.mythos().tone), (5, None));
}

/// A stranger's attitude moves once, at the first meeting, up or down.
#[test]
fn a_stranger_goes_by_what_the_town_has_heard() {
    for (tone, sign) in [(Tone::Honoured, 1), (Tone::Feared, -1)] {
        let mut world = first_leg();
        let before = attitude(&world, "hest");
        tell(&mut world, "t", "yhlgrym", tone, 3);
        tell(&mut world, "u", "yhlgrym", tone, 3);
        talk(&mut world, "hest");
        let moved = attitude(&world, "hest") as i32 - before as i32;
        assert_eq!(moved, sign * 2 * MYTHOS_ATTITUDE as i32);
        // More fame does not move them again.
        let now = attitude(&world, "hest");
        for n in 0..5 {
            tell(&mut world, &n.to_string(), "yhlgrym", tone, 3);
        }
        assert!(world.mythos_at(place(&world, "yhlgrym")).level > 2);
        talk(&mut world, "hest");
        assert_eq!(attitude(&world, "hest"), now);
    }
}

#[test]
fn someone_who_knows_the_player_is_not_moved_by_tales() {
    let mut world = first_leg();
    let (hest, donold) = (attitude(&world, "hest"), attitude(&world, "donold"));
    talk(&mut world, "hest");
    for n in 0..5 {
        tell(&mut world, &n.to_string(), "yhlgrym", Tone::Honoured, 3);
    }
    talk(&mut world, "hest");
    let id = person(&world, "donold");
    world.apply(Command::Interact { person: id }).unwrap();
    assert_eq!(attitude(&world, "hest"), hest);
    assert_eq!(attitude(&world, "donold"), donold, "a companion was there");
}

/// Fights Jhonnohj, made a bandit, and deals with him by `fate`.
fn beat_a_bandit(world: &mut World, fate: Fate) -> Vec<Event> {
    let id = person(world, "jhonnohj");
    let sheet = world.people[id.index()].sheet.as_mut().unwrap();
    sheet.primary = FactionId::BANDIT;
    sheet.secondary.clear();
    stand_before(world, id);
    world.apply(Command::BeginFight { person: id }).unwrap();
    let fight = &mut world.fight.as_mut().unwrap().fight;
    for f in fight.fighters.values_mut().filter(|f| f.side == Side(1)) {
        f.standing = Standing::Downed;
        f.health = 0;
    }
    let plans = BTreeMap::new();
    let mut events = world.apply(Command::SubmitPlans { plans }).unwrap();
    let fighter = *world.fight.as_ref().unwrap().fates_due.first().unwrap();
    let fate = Command::ChooseFate { fighter, fate };
    events.extend(world.apply(fate).unwrap());
    events
}

fn told(world: &World) -> Vec<(&str, Tone)> {
    let tales = world.tales.iter();
    tales.map(|t| (t.key.as_str(), t.tone)).collect()
}

/// The player alone, with nobody else in the world to see.
fn alone(world: &mut World) {
    for person in &mut world.people {
        if !person.is_player() && person.key != "jhonnohj" {
            person.in_party = false;
            person.dead = true;
        }
    }
}

#[test]
fn a_fight_makes_a_tale_when_somebody_is_left_to_tell_it() {
    let bandits = ("beat-bandits", Tone::Honoured);
    let mut world = first_leg();
    beat_a_bandit(&mut world, Fate::Kill);
    let tales = told(&world);
    assert_eq!(tales[0], bandits);
    assert_eq!((tales.len(), tales[1].1), (2, Tone::Feared));

    // Nobody there, and the only foe dead: no tale.
    let mut world = first_leg();
    alone(&mut world);
    beat_a_bandit(&mut world, Fate::Kill);
    assert_eq!(told(&world), []);

    // The foe who was let go tells it himself.
    let mut world = first_leg();
    alone(&mut world);
    beat_a_bandit(&mut world, Fate::Leave);
    assert_eq!(told(&world), [bandits]);
}

#[test]
fn banishing_a_spirit_is_a_tale_only_with_company() {
    for company in [true, false] {
        let mut world = first_leg();
        if !company {
            alone(&mut world);
        }
        let mob = MobId::new("mahni");
        world.apply(Command::MeetMobs { mob, count: 1 }).unwrap();
        for f in world.fight.as_mut().unwrap().fight.fighters.values_mut() {
            if f.side == Side(1) {
                f.standing = Standing::Downed;
                f.banished = true;
            }
        }
        let plans = BTreeMap::new();
        world.apply(Command::SubmitPlans { plans }).unwrap();
        assert_eq!(world.tales.len(), usize::from(company));
    }
}

/// A robber who has heard fearful tales breaks sooner. Nobody else does.
#[test]
fn feared_tales_take_the_heart_out_of_robbers() {
    let morale = |tone: Option<Tone>, primary: FactionId| {
        let mut world = first_leg();
        if let Some(tone) = tone {
            tell(&mut world, "t", "yhlgrym", tone, 3);
            tell(&mut world, "u", "yhlgrym", tone, 3);
        }
        let id = person(&world, "jhonnohj");
        let sheet = world.people[id.index()].sheet.as_mut().unwrap();
        sheet.primary = primary;
        sheet.secondary.clear();
        stand_before(&mut world, id);
        world.apply(Command::BeginFight { person: id }).unwrap();
        let active = world.fight.as_ref().unwrap();
        let key = active.people.iter().find(|(_, who)| **who == id).unwrap().0;
        active.fight.ai.profiles[key].morale
    };
    let calm = morale(None, FactionId::BANDIT);
    let feared = morale(Some(Tone::Feared), FactionId::BANDIT);
    assert_eq!(calm - feared, 2 * FEARED_MORALE);
    assert_eq!(morale(Some(Tone::Honoured), FactionId::BANDIT), calm);
    let priest = morale(None, FactionId::ECUMENCI);
    assert_eq!(morale(Some(Tone::Feared), FactionId::ECUMENCI), priest);
}

#[test]
fn conditions_read_the_level_the_tone_and_one_tale() {
    let mut world = first_leg();
    let id = person(&world, "hest");
    stand_before(&mut world, id);
    let asks = [
        Condition::Mythos(Compare::AtLeast(1)),
        Condition::KnownFor(Tone::Honoured),
        Condition::HeardTale("t".to_string()),
    ];
    assert!(asks.iter().all(|ask| !ask.holds(&world, id)));
    tell(&mut world, "t", "yhlgrym", Tone::Honoured, 2);
    assert!(asks.iter().all(|ask| ask.holds(&world, id)));
    // Not where the tale has yet to come.
    world.party_at = place(&world, "atzhaim");
    assert!(asks.iter().all(|ask| !ask.holds(&world, id)));
}

#[test]
fn the_dev_menu_starts_and_forgets_tales() {
    let mut world = first_leg();
    let tone = Tone::Feared;
    let start = DebugCommand::StartTale { tone, size: 2 };
    let events = world.apply(Command::Debug(start)).unwrap();
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::TaleStarted { size: 2, .. })));
    assert_eq!(world.mythos().level, 1);
    let forget = DebugCommand::ForgetTales;
    world.apply(Command::Debug(forget)).unwrap();
    assert_eq!(world.mythos().total, 0);
}

#[test]
fn a_world_saves_its_tales_and_an_older_one_has_none() {
    let mut world = first_leg();
    let old = ron::to_string(&world).unwrap();
    assert!(!old.contains("tales") && !old.contains("met:"));
    tell(&mut world, "t", "yhlgrym", Tone::Honoured, 2);
    talk(&mut world, "hest");
    let text = ron::to_string(&world).unwrap();
    let back: World = ron::from_str(&text).unwrap();
    assert_eq!(back, world);
    assert!(back.people[person(&back, "hest").index()].met);
}
