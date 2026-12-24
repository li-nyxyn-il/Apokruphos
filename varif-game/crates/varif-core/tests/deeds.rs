//! Deeds and Character Level (levelling, R4): what counts as a deed, that it
//! counts once, who gets it, and how deeds become levels.

use std::collections::BTreeMap;
use varif_core::combat::{level_bonus, Archetype, Side, Standing};
use varif_core::text::event_line;
use varif_core::{
    deeds_to_reach, load_world, step_cost, Command, Date, Deed, DeedDone, Event, FactionId,
    FoeKind, GameMinutes, MobId, PersonId, Replay, SiteId, SiteKind, World, MAX_LEVEL,
};

mod common;
use common::FIRST_LEG;

fn first_leg() -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    world
}

fn person(world: &World, key: &str) -> PersonId {
    PersonId(world.people.iter().position(|p| p.key == key).unwrap() as u32)
}

fn sheet<'a>(world: &'a World, key: &str) -> &'a varif_core::Character {
    world.people[person(world, key).0 as usize]
        .sheet
        .as_ref()
        .unwrap()
}

fn deeds(world: &World, key: &str) -> Vec<Deed> {
    let done = &sheet(world, key).deeds;
    done.iter().map(|done| done.deed.clone()).collect()
}

/// Gives `key` this many deeds that nothing else in a test does.
fn give_deeds(world: &mut World, key: &str, count: u32) {
    let on = world.date;
    let id = person(world, key);
    let sheet = world.people[id.0 as usize].sheet.as_mut().unwrap();
    for _ in 0..count {
        let deed = Deed::Quest(format!("made-up-{}", sheet.deeds.len()));
        sheet.deeds.push(DeedDone { deed, worth: 1, on });
    }
}

fn travel(world: &mut World, stop: &str) -> Vec<Event> {
    let to = world.find_place(stop).unwrap();
    let mut events = Vec::new();
    while world.party_at != to || world.journey.is_some() {
        let time = GameMinutes::from_hours(8);
        events.extend(world.apply(Command::Travel { to, time }).unwrap());
    }
    events
}

fn walk_to(world: &mut World, kind: SiteKind) {
    let place = world.place(world.party_at).unwrap();
    let at = place.sites.iter().position(|site| site.kind == kind);
    let to = SiteId(at.unwrap() as u32);
    world.apply(Command::Walk { to }).unwrap();
}

fn meet(world: &mut World, mob: &str) {
    let mob = MobId::new(mob);
    world.apply(Command::MeetMobs { mob, count: 1 }).unwrap();
}

/// Stands every fighter on `side` as `standing`.
fn stand(world: &mut World, side: Side, standing: Standing) {
    let fight = &mut world.fight.as_mut().unwrap().fight;
    for f in fight.fighters.values_mut().filter(|f| f.side == side) {
        f.standing = standing;
        if standing == Standing::Downed {
            f.health = 0;
        }
    }
}

/// Plays a round in which nobody is told anything, then leaves every fallen
/// foe alive.
fn finish(world: &mut World) -> Vec<Event> {
    let plans = BTreeMap::new();
    let mut events = world.apply(Command::SubmitPlans { plans }).unwrap();
    while let Some(active) = &world.fight {
        let fighter = *active.fates_due.first().expect("the fight is decided");
        let fate = varif_core::combat::Fate::Leave;
        let more = world.apply(Command::ChooseFate { fighter, fate });
        events.extend(more.unwrap());
    }
    events
}

fn foe(mob: &str) -> Deed {
    Deed::Foe(FoeKind::Mob(MobId::new(mob)))
}

const FOES: Side = Side(1);

#[test]
fn the_steps_add_up_to_the_designs_table() {
    for (level, deeds) in [
        (1, 0),
        (2, 3),
        (5, 12),
        (10, 37),
        (15, 62),
        (20, 87),
        (30, 137),
    ] {
        assert_eq!(deeds_to_reach(level), deeds, "level {level}");
    }
    assert_eq!(step_cost(MAX_LEVEL - 1), Some(5));
    assert_eq!(step_cost(MAX_LEVEL), None);
}

/// Two points a level up to 6, as before this, then one every second level.
#[test]
fn a_level_adds_what_it_did_up_to_six_and_less_after() {
    for level in 0..=6u32 {
        assert_eq!(level_bonus(level), level.saturating_sub(1) * 2);
    }
    for (level, bonus) in [(7, 10), (8, 11), (9, 11), (10, 12), (30, 22)] {
        assert_eq!(level_bonus(level), bonus, "level {level}");
    }
}

#[test]
fn reaching_a_temple_city_is_a_deed_the_first_time_only() {
    let mut world = first_leg();
    let yhlgrym = Deed::TempleCity("yhlgrym".into());
    travel(&mut world, "falls");
    assert!(deeds(&world, "pylgrym").is_empty(), "the falls are no city");
    let events = travel(&mut world, "yhlgrym");
    let done = events
        .iter()
        .find(|e| matches!(e, Event::DeedDone { .. }))
        .expect("a deed was done");
    let party = vec![person(&world, "pylgrym"), person(&world, "donold")];
    assert_eq!(
        done,
        &Event::DeedDone {
            people: party,
            deed: yhlgrym.clone(),
            worth: 1
        }
    );
    let line = event_line(&world, done);
    assert!(
        line.contains("reached the temple city of Yhlgrym"),
        "{line}"
    );
    let written = world.journal.last().unwrap();
    assert_eq!(written.text, "A deed: reached the temple city of Yhlgrym.");

    travel(&mut world, "falls");
    let events = travel(&mut world, "yhlgrym");
    assert!(!events.iter().any(|e| matches!(e, Event::DeedDone { .. })));
    assert_eq!(deeds(&world, "pylgrym"), [yhlgrym]);
}

#[test]
fn a_companion_who_was_not_there_gets_nothing() {
    let mut world = first_leg();
    let donold = person(&world, "donold");
    world.people[donold.0 as usize].in_party = false;
    travel(&mut world, "falls");
    travel(&mut world, "yhlgrym");
    assert_eq!(deeds(&world, "pylgrym").len(), 1);
    assert!(deeds(&world, "donold").is_empty());

    // Donold has the deed still to do when he comes along later.
    world.people[donold.0 as usize].in_party = true;
    travel(&mut world, "falls");
    let events = travel(&mut world, "yhlgrym");
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::DeedDone { people, .. } if *people == [donold])));
    assert_eq!(deeds(&world, "donold").len(), 1);
}

#[test]
fn a_kind_of_foe_counts_once_however_many_are_beaten() {
    let mut world = first_leg();
    for _ in 0..3 {
        meet(&mut world, "wolf");
        stand(&mut world, FOES, Standing::Downed);
        finish(&mut world);
    }
    assert_eq!(deeds(&world, "pylgrym"), [foe("wolf")]);
    assert_eq!(deeds(&world, "donold"), [foe("wolf")]);
}

#[test]
fn a_lost_fight_counts_for_those_who_got_away_from_it() {
    let mut world = first_leg();
    meet(&mut world, "wolf");
    stand(&mut world, Side::PARTY, Standing::Downed);
    let pylgrym = world.player_id().unwrap();
    let active = world.fight.as_mut().unwrap();
    let key = *active
        .people
        .iter()
        .find(|(_, id)| **id == pylgrym)
        .unwrap()
        .0;
    active.fight.fighters.get_mut(&key).unwrap().standing = Standing::Fled;
    finish(&mut world);
    assert_eq!(deeds(&world, "pylgrym"), [foe("wolf")]);
    assert!(deeds(&world, "donold").is_empty(), "he was beaten down");
}

/// People are told apart by how they fight, so a second faction's brawler is
/// no new kind of foe and a bandit is.
#[test]
fn a_person_is_a_kind_of_foe_by_how_they_fight() {
    let mut world = first_leg();
    let donold = person(&world, "donold");
    world.people[donold.0 as usize].in_party = false;
    travel(&mut world, "falls");
    travel(&mut world, "yhlgrym");
    for (primary, expected) in [
        (FactionId::ECUMENCI, 1),
        (FactionId::PLAYER, 1),
        (FactionId::BANDIT, 2),
    ] {
        let jhonnohj = person(&world, "jhonnohj");
        let site = world.person(jhonnohj).unwrap().site.unwrap();
        if world.party_site != Some(site) {
            world.apply(Command::Walk { to: site }).unwrap();
        }
        let sheet = world.people[jhonnohj.0 as usize].sheet.as_mut().unwrap();
        sheet.primary = primary;
        sheet.secondary.clear();
        world
            .apply(Command::BeginFight { person: jhonnohj })
            .unwrap();
        stand(&mut world, FOES, Standing::Downed);
        finish(&mut world);
        let foes = deeds(&world, "pylgrym")
            .into_iter()
            .filter(|deed| matches!(deed, Deed::Foe(_)))
            .collect::<Vec<_>>();
        assert_eq!(foes.len(), expected);
        assert_eq!(foes[0], Deed::Foe(FoeKind::Person(Archetype::Brawler)));
    }
}

#[test]
fn banishing_a_kind_of_spirit_is_a_deed_and_so_is_ending_its_haunt() {
    let mahni = Deed::Spirit(MobId::new("mahni"));
    let mut world = first_leg();
    meet(&mut world, "mahni");
    stand(&mut world, FOES, Standing::Downed);
    for f in world.fight.as_mut().unwrap().fight.fighters.values_mut() {
        f.banished = f.side == FOES;
    }
    finish(&mut world);
    // The fight was a first of its own.
    let mut both = deeds(&world, "pylgrym");
    both.sort();
    assert_eq!(both, [foe("mahni"), mahni.clone()]);

    let mut world = first_leg();
    world.hour = 23;
    meet(&mut world, "mahni");
    stand(&mut world, Side::PARTY, Standing::Downed);
    finish(&mut world);
    assert!(deeds(&world, "pylgrym").is_empty(), "beaten and haunted");
    let spirit = world.haunts[0].spirit;
    world.apply(Command::LiftHaunt { spirit }).unwrap();
    assert_eq!(deeds(&world, "pylgrym"), [mahni]);
}

/// Any ending counts, a failure or giving up included, a main quest's twice
/// over, and an unseen one's not at all.
#[test]
fn ending_a_quest_is_a_deed() {
    for (rules, worth) in [
        ("kind: Side", Some(1)),
        ("kind: Main", Some(2)),
        ("kind: Side, hidden: true", None),
    ] {
        let text = format!(
            "(key: \"errand\", name: \"An Errand\", {rules}, first: \"start\", start: Manual,
              stages: [(key: \"start\", exits: [(trigger: StageAge(days: 9, hours: 0), to: \"lost\")]),
                       (key: \"lost\", ending: Some(Failed))])"
        );
        let mut world = first_leg();
        world.quests = vec![varif_core::quest::parse_quest_file(&text).unwrap()];
        let quest = "errand".to_string();
        world
            .apply(Command::StartQuest {
                quest: quest.clone(),
            })
            .unwrap();
        assert!(deeds(&world, "pylgrym").is_empty(), "only begun");
        world
            .apply(Command::SetQuestStage {
                quest: quest.clone(),
                stage: "lost".into(),
            })
            .unwrap();
        let done = &sheet(&world, "pylgrym").deeds;
        assert_eq!(done.first().map(|d| d.worth), worth, "{rules}");
        assert!(done.len() <= 1);
    }
}

#[test]
fn a_level_is_taken_after_sleep_and_not_before() {
    let mut world = first_leg();
    give_deeds(&mut world, "pylgrym", 7);
    give_deeds(&mut world, "donold", 2);
    world.apply(Command::Wait { hours: 5 }).unwrap();
    assert_eq!(sheet(&world, "pylgrym").level, 1, "waiting is not sleep");
    assert!(sheet(&world, "pylgrym").level_due());

    walk_to(&mut world, SiteKind::Inn);
    let events = world.apply(Command::Sleep).unwrap();
    // Two steps of 3, and one deed carried over.
    let pylgrym = sheet(&world, "pylgrym");
    assert_eq!((pylgrym.level, pylgrym.deeds_in_hand()), (3, 1));
    assert_eq!(sheet(&world, "donold").level, 1);
    let taken: Vec<&Event> = events
        .iter()
        .filter(|e| matches!(e, Event::LevelTaken { .. }))
        .collect();
    let person = world.player_id().unwrap();
    assert_eq!(taken, [&Event::LevelTaken { person, level: 3 }]);
    assert!(event_line(&world, taken[0]).ends_with("wakes at level 3."));

    // A night in camp will do as well.
    give_deeds(&mut world, "donold", 1);
    let to = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(1);
    world.apply(Command::Travel { to, time }).unwrap();
    world.apply(Command::MakeCamp).unwrap();
    assert_eq!(sheet(&world, "donold").level, 1);
    world.apply(Command::Rest).unwrap();
    assert_eq!(sheet(&world, "donold").level, 2);
}

/// Someone who starts above level 1 pays for their next step only, and
/// nobody goes past the top.
#[test]
fn a_level_given_by_the_data_is_where_the_steps_go_on_from() {
    for (start, deeds, end) in [(5, 4, 5), (5, 5, 6), (29, 40, MAX_LEVEL)] {
        let mut world = first_leg();
        let id = person(&world, "donold");
        world.people[id.0 as usize].sheet.as_mut().unwrap().level = start;
        give_deeds(&mut world, "donold", deeds);
        walk_to(&mut world, SiteKind::Inn);
        world.apply(Command::Sleep).unwrap();
        assert_eq!(sheet(&world, "donold").level, end);
    }
}

#[test]
fn a_save_keeps_deeds_and_one_from_before_them_loads() {
    let mut world = first_leg();
    let old = world.to_ron().unwrap();
    assert!(!old.contains("deeds"), "a sheet with none says nothing");
    assert_eq!(World::from_ron(&old).unwrap(), world);
    give_deeds(&mut world, "pylgrym", 4);
    walk_to(&mut world, SiteKind::Inn);
    world.apply(Command::Sleep).unwrap();
    assert_eq!(World::from_ron(&world.to_ron().unwrap()).unwrap(), world);
}

#[test]
fn a_replay_does_the_same_deeds() {
    let mut world = first_leg();
    let mut replay = Replay::new(&world);
    let mob = MobId::new("wolf");
    for command in [Command::MeetMobs { mob, count: 1 }, Command::AutoResolve] {
        replay.apply(&mut world, command).unwrap();
    }
    assert!(replay.replay().unwrap().people == world.people);
}

#[test]
fn a_deed_keeps_the_day_it_was_done() {
    let mut world = first_leg();
    world.date = Date {
        year: 192,
        day_of_year: 100,
    };
    travel(&mut world, "falls");
    travel(&mut world, "yhlgrym");
    assert!(sheet(&world, "pylgrym").deeds[0].on.day_of_year >= 100);
}
