//! What each companion cares about (plan track T8).

mod common;
use common::FIRST_LEG;
use varif_core::cares::{bad_care, Done, MOST_CARE};
use varif_core::combat::{Fate, Haunt, HauntSource, HauntState, Side, Standing};
use varif_core::staying::PROMISE_DAYS;
use varif_core::text::event_line;
use varif_core::{
    load_world_with, Act, Answer, Care, Cause, Command, CrimeReport, DebugCommand, Event, GameSave,
    Job, MobId, PersonId, TerrainEdits, World,
};

const FACTIONS: &str = include_str!("../../../data/factions.ron");

/// The first leg with Donold, who cares about `cares` and thinks 50 of the
/// player.
fn with(cares: &[(Act, i32)]) -> (World, PersonId) {
    let mut world = load_world_with(FIRST_LEG, Some(FACTIONS), &common::people()).unwrap();
    common::without_encounters(&mut world);
    let donold = world.person_by_key("donold").unwrap();
    care(&mut world, donold, cares);
    (world, donold)
}

fn care(world: &mut World, id: PersonId, cares: &[(Act, i32)]) {
    let cares = cares.iter().map(|&(act, by)| Care { act, by }).collect();
    world.people[id.index()].cares = cares;
    world
        .apply(Command::SetAttitude {
            person: id,
            index: 50,
        })
        .unwrap();
}

/// Someone else who follows, and is like Donold.
fn friend(world: &mut World, cares: &[(Act, i32)]) -> PersonId {
    let donold = world.person_by_key("donold").unwrap();
    let mut friend = world.person(donold).unwrap().clone();
    friend.key = "friend".to_string();
    world.people.push(friend);
    let id = PersonId(world.people.len() as u32 - 1);
    care(world, id, cares);
    id
}

fn regard(world: &World, id: PersonId) -> u32 {
    let sheet = world.person(id).unwrap().sheet.as_ref().unwrap();
    sheet.role.attitude().unwrap()
}

fn debug(world: &mut World, command: DebugCommand) -> Vec<Event> {
    world.apply(Command::Debug(command)).unwrap()
}

fn show(world: &mut World, act: Act, to: PersonId) -> Vec<Event> {
    debug(world, DebugCommand::ShowAct { act, to })
}

/// A spirit's haunt is ended, where a town sees it and tells of it.
fn lift_a_haunt(world: &mut World) -> Vec<Event> {
    world.haunts.push(Haunt {
        spirit: 1,
        mob: MobId::new("wraith"),
        source: HauntSource::WraithDefeat,
        state: HauntState::Dormant,
        mountain_nights: 0,
        started_on: world.date,
        rite_night: None,
    });
    world.apply(Command::LiftHaunt { spirit: 1 }).unwrap()
}

/// Who minded what, how much, and whether they saw it.
fn minded(events: &[Event]) -> Vec<(PersonId, Act, i32, bool)> {
    let one = |event: &Event| match event {
        Event::ActMinded {
            person,
            act,
            by,
            seen,
        } => Some((*person, *act, *by, *seen)),
        _ => None,
    };
    events.iter().filter_map(one).collect()
}

#[test]
fn regard_moves_by_what_the_file_says_and_the_game_says_so() {
    let (mut world, donold) = with(&[(Act::Spared, 5), (Act::BrokeWord, -10)]);
    let events = show(&mut world, Act::Spared, donold);
    assert_eq!(minded(&events), [(donold, Act::Spared, 5, true)]);
    assert_eq!(regard(&world, donold), 55);
    let lines: Vec<String> = events.iter().map(|e| event_line(&world, e)).collect();
    let said = "Donold Audsen saw that, and thinks better of you.".to_string();
    assert!(lines.contains(&said), "{lines:?}");
    show(&mut world, Act::BrokeWord, donold);
    assert_eq!(regard(&world, donold), 45);
    // Nothing they do not care about.
    assert!(minded(&show(&mut world, Act::ProfaneRite, donold)).is_empty());
}

#[test]
fn the_same_good_act_pleases_once_a_week_and_a_bad_one_always_hurts() {
    let (mut world, donold) = with(&[(Act::Spared, 5), (Act::Cruelty, -5)]);
    for _ in 0..3 {
        show(&mut world, Act::Spared, donold);
    }
    assert_eq!(regard(&world, donold), 55);
    world.date = world.date.plus_days(5);
    show(&mut world, Act::Spared, donold);
    assert_eq!(regard(&world, donold), 60);
    for _ in 0..3 {
        show(&mut world, Act::Cruelty, donold);
    }
    assert_eq!(regard(&world, donold), 45);
}

#[test]
fn what_is_done_to_one_of_them_is_minded_by_that_one() {
    let (mut world, donold) = with(&[(Act::TrustedThem, 5)]);
    let friend = friend(&mut world, &[(Act::TrustedThem, 5)]);
    world.camped = true;
    let events = world
        .apply(Command::SetJob {
            person: friend,
            job: Some(Job::Cook),
        })
        .unwrap();
    assert_eq!(minded(&events), [(friend, Act::TrustedThem, 5, true)]);
    assert_eq!(regard(&world, donold), 50);
}

#[test]
fn a_crime_against_their_own_people_hurts_more_than_one_against_others() {
    for (same, by) in [(true, -10), (false, 0)] {
        let (mut world, donold) = with(&[(Act::WrongedTheirKin, -10)]);
        let kin = world.person(donold).unwrap().sheet.clone().unwrap();
        let victim = world.people.iter().position(|person| {
            let sheet = person.sheet.as_ref();
            !person.in_party && sheet.is_some_and(|s| (s.heritage == kin.heritage) == same)
        });
        let report = CrimeReport {
            offender: world.player_id().unwrap(),
            victim: Some(PersonId(victim.unwrap() as u32)),
            kind: "theft".to_string(),
            place: None,
        };
        world.apply(Command::RecordCrime(report)).unwrap();
        assert_eq!(i64::from(regard(&world, donold)) - 50, by);
    }
}

#[test]
fn those_who_wait_elsewhere_hear_only_what_a_tale_is_told_of() {
    let cares = [(Act::Courage, 5), (Act::Cruelty, -10)];
    let (mut world, donold) = with(&cares);
    let friend = friend(&mut world, &cares);
    // Inside the town, with only Donold.
    world.people[friend.index()].stays_back = true;
    let market = world.place(world.party_at).unwrap().sites.iter();
    let market = { market }.position(|site| site.kind == varif_core::SiteKind::Market);
    world.party_site = Some(varif_core::SiteId(market.unwrap() as u32));
    assert!(!world.company_here().contains(&friend));
    assert_eq!(
        minded(&show(&mut world, Act::Courage, donold)),
        [(donold, Act::Courage, 5, true)]
    );

    // A town that sees a haunt lifted tells of it.
    for id in [donold, friend] {
        care(&mut world, id, &[(Act::LiftedAHaunt, 5)]);
    }
    let events = lift_a_haunt(&mut world);
    let told = |e: &Event| matches!(e, Event::TaleStarted { .. });
    assert!(events.iter().any(told));
    assert_eq!(
        minded(&events),
        [
            (donold, Act::LiftedAHaunt, 5, true),
            (friend, Act::LiftedAHaunt, 5, false)
        ]
    );
}

#[test]
fn those_with_the_camp_hear_of_it_when_the_player_is_back() {
    let cares = [(Act::LiftedAHaunt, 5)];
    let (mut world, donold) = with(&cares);
    let friend = friend(&mut world, &cares);
    let with_the_camp = |world: &mut World, stays: bool| {
        world.people[friend.index()].in_party = !stays;
        world.people[friend.index()].at_camp = stays;
    };
    with_the_camp(&mut world, true);
    let events = lift_a_haunt(&mut world);
    let seen = [(donold, Act::LiftedAHaunt, 5, true)];
    assert_eq!(minded(&events), seen);
    assert_eq!(regard(&world, friend), 50);
    let text = GameSave::new(&world, None, &TerrainEdits::default());
    let text = text.to_ron().unwrap();
    assert_eq!(GameSave::from_ron(&text).unwrap().world, world);

    with_the_camp(&mut world, false);
    let events = show(&mut world, Act::KeptWord, donold);
    assert_eq!(minded(&events), [(friend, Act::LiftedAHaunt, 5, false)]);
    assert!(minded(&show(&mut world, Act::KeptWord, donold)).is_empty());
}

/// A promise to someone who wanted to leave is kept when its time is up and
/// nothing is amiss, and that is seen once.
#[test]
fn a_promise_kept_is_seen_once() {
    let (mut world, donold) = with(&[(Act::KeptWord, 5)]);
    world.camped = true;
    let days = PROMISE_DAYS + 3;
    debug(&mut world, DebugCommand::Provision { days });
    world.asking = Some(varif_core::Asking {
        person: donold,
        cause: Cause::Spirits,
        back: false,
    });
    let promise = Command::AnswerCompanion(Answer::Promise);
    world.apply(promise).unwrap();
    let mut seen = Vec::new();
    for night in 0..days {
        // Enough to eat, whatever a night takes.
        for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
            (sheet.health, sheet.fatigue) = (100, 100);
        }
        world.date = world.date.plus_days(1);
        let events = world.apply(Command::Rest).unwrap();
        assert!(world.who_asks().is_none(), "night {night}");
        seen.extend(minded(&events));
    }
    assert_eq!(seen, [(donold, Act::KeptWord, 5, true)]);
}

#[test]
fn a_place_is_new_to_each_of_them_once() {
    let (mut world, donold) = with(&[(Act::SawSomewhereNew, 5)]);
    let falls = world.find_place("falls").unwrap();
    let home = world.party_at;
    let mut seen = Vec::new();
    for to in [falls, home, falls] {
        for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
            (sheet.health, sheet.fatigue) = (100, 100);
        }
        // Past the week in which the same thing pleases once.
        world.date = world.date.plus_days(6);
        let from = world.party_at;
        world.party_site = None;
        world.journey = None;
        let length = world.road_between(from, to).unwrap().length;
        let time = varif_core::GameMinutes::from_hours(12);
        for _ in 0..length.walk_minutes().div_ceil(60) {
            for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
                (sheet.health, sheet.fatigue) = (100, 100);
            }
            let events = world.apply(Command::Travel { to, time }).unwrap();
            seen.extend(minded(&events));
            if world.party_at == to && world.journey.is_none() {
                break;
            }
        }
        assert_eq!(world.party_at, to);
    }
    assert_eq!(seen, [(donold, Act::SawSomewhereNew, 5, true)]);
}

#[test]
fn a_talk_can_say_what_the_player_does() {
    let action: varif_core::Action = ron::from_str("Show(LaughedAtThem)").unwrap();
    assert_eq!(action, varif_core::Action::Show(Act::LaughedAtThem));
    let done = Done {
        act: Act::LaughedAtThem,
        to: None,
    };
    assert!(Event::ActShown { done }.unseen());
}

#[test]
fn a_list_that_makes_no_sense_is_refused() {
    let care = |act, by| Care { act, by };
    assert_eq!(
        bad_care(&[care(Act::Spared, 5), care(Act::Cruelty, -5)]),
        None
    );
    for by in [0, MOST_CARE + 1, -MOST_CARE - 1] {
        assert_eq!(bad_care(&[care(Act::Spared, by)]), Some(Act::Spared));
    }
    let twice = [care(Act::Spared, 5), care(Act::Spared, -5)];
    assert_eq!(bad_care(&twice), Some(Act::Spared));
}

#[test]
fn the_companions_of_the_game_care_about_something() {
    let (world, _) = with(&[]);
    for key in ["maikah-umbryhelm", "lukrun"] {
        let person = world.person(world.person_by_key(key).unwrap()).unwrap();
        let warm = person.cares.iter().any(|care| care.by > 0);
        let cool = person.cares.iter().any(|care| care.by < 0);
        assert!(warm && cool, "{key}");
    }
}

/// A real fight: robbers who are beaten and let go, by a party they
/// outnumber.
#[test]
fn a_companion_sees_robbers_beaten_and_let_go() {
    let (mut world, donold) = with(&[(Act::Spared, 5), (Act::Courage, 5)]);
    let to = world.find_place("falls").unwrap();
    let walked = varif_core::Distance::ZERO;
    world.party_site = None;
    world.apply(Command::WalkRoad { to, walked }).unwrap();
    debug(&mut world, DebugCommand::MeetRobbers);
    let refuse = Command::AnswerRobbers(varif_core::RobberChoice::Fight);
    world.apply(refuse).unwrap();
    let active = world.fight.as_mut().unwrap();
    let fighters = active.fight.fighters.values_mut();
    let mut foes = 0;
    for fighter in fighters.filter(|f| f.side != Side::PARTY) {
        fighter.health = 0;
        fighter.standing = Standing::Downed;
        foes += 1;
    }
    let plans = Default::default();
    let mut events = world.apply(Command::SubmitPlans { plans }).unwrap();
    let due = events.iter().find_map(|event| match event {
        Event::FatesDue { fighters } => Some(fighters.clone()),
        _ => None,
    });
    for fighter in due.unwrap() {
        let fate = Fate::Leave;
        let choose = Command::ChooseFate { fighter, fate };
        events.extend(world.apply(choose).unwrap());
    }
    assert!(foes > 2, "more than the player and Donold");
    assert_eq!(
        minded(&events),
        [
            (donold, Act::Spared, 5, true),
            (donold, Act::Courage, 5, true)
        ]
    );
}
