//! The evening in camp and the work done in it (plan track T7).

mod common;
use common::FIRST_LEG;
use varif_core::combat::{Severity, Wound};
use varif_core::evening::{COOKED_MEAL, TENDED_TENTHS};
use varif_core::staying::{COLD, FIRST_SPIRITS, GOOD_NIGHT};
use varif_core::text::event_line;
use varif_core::{
    load_world, Answer, Cause, Command, CommandError, DebugCommand, Event, GameMinutes, GameSave,
    ItemType, Job, PersonId, Reason, RoadAhead, SiteId, SiteKind, TerrainEdits, Tongue, World,
};

fn debug(world: &mut World, command: DebugCommand) {
    world.apply(Command::Debug(command)).unwrap();
}

/// On the road beyond the first town, with `friends` more like Donold, all
/// they need, and the camp made.
fn camp(friends: usize) -> (World, PersonId, PersonId) {
    let mut world = load_world(FIRST_LEG).unwrap();
    common::without_encounters(&mut world);
    let donold = world.person_by_key("donold").unwrap();
    for n in 0..friends {
        let mut friend = world.person(donold).unwrap().clone();
        friend.key = format!("friend-{n}");
        world.people.push(friend);
    }
    let to = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(1);
    world.apply(Command::Travel { to, time }).unwrap();
    debug(&mut world, DebugCommand::Provision { days: 3 });
    world.apply(Command::MakeCamp).unwrap();
    let player = world.player_id().unwrap();
    (world, player, donold)
}

fn set_job(
    world: &mut World,
    person: PersonId,
    job: impl Into<Option<Job>>,
) -> Result<Vec<Event>, CommandError> {
    let job = job.into();
    world.apply(Command::SetJob { person, job })
}

fn without(world: &mut World, item: ItemType) {
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.inventory.retain(|has| has.item_type != item);
    }
}

fn set_fatigue(world: &mut World, fatigue: u32) {
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.fatigue = fatigue;
    }
}

fn fatigue(world: &World, id: PersonId) -> u32 {
    world.person(id).unwrap().sheet.as_ref().unwrap().fatigue
}

fn wounds(world: &mut World, id: PersonId) -> &mut Vec<Wound> {
    &mut world.people[id.index()].sheet.as_mut().unwrap().wounds
}

fn wound(days_left: u32) -> Wound {
    Wound {
        severity: Severity::Serious,
        days_left,
        tended: 0,
    }
}

#[test]
fn a_hot_meal_lifts_everyone_when_there_is_food_and_a_fire() {
    let (mut world, player, donold) = camp(1);
    let friend = PersonId(world.people.len() as u32 - 1);
    set_job(&mut world, player, Job::Cook).unwrap();
    let mut cold = world.clone();
    let events = world.apply(Command::Rest).unwrap();
    assert!(events.contains(&Event::Cooked { by: player }));
    for id in [donold, friend] {
        assert_eq!(
            world.spirits(id),
            Some(FIRST_SPIRITS + GOOD_NIGHT + COOKED_MEAL)
        );
    }

    without(&mut cold, ItemType::Wood);
    let events = cold.apply(Command::Rest).unwrap();
    assert!(!events.iter().any(|e| matches!(e, Event::Cooked { .. })));
    assert_eq!(cold.spirits(donold), Some(FIRST_SPIRITS - COLD));
}

#[test]
fn tending_takes_half_a_day_off_the_worst_wound() {
    let (mut world, player, donold) = camp(1);
    let friend = PersonId(world.people.len() as u32 - 1);
    // The healer's own wounds do not count.
    wounds(&mut world, player).push(wound(30));
    wounds(&mut world, donold).push(wound(10));
    wounds(&mut world, friend).push(wound(20));
    let mut untended = world.clone();
    untended.apply(Command::Rest).unwrap();
    set_job(&mut world, player, Job::Tend).unwrap();
    let events = world.apply(Command::Rest).unwrap();
    assert!(events.contains(&Event::Tended {
        by: player,
        person: friend
    }));
    let tenths = |world: &mut World, id| {
        let wound = wounds(world, id)[0];
        wound.days_left * 10 - wound.tended
    };
    for (id, sooner) in [(player, 0), (donold, 0), (friend, TENDED_TENTHS)] {
        let left = tenths(&mut world, id);
        assert_eq!(left + sooner, tenths(&mut untended, id));
    }
    // With nobody hurt there is nothing to say.
    for id in [player, donold, friend] {
        wounds(&mut world, id).clear();
    }
    let events = world.apply(Command::Rest).unwrap();
    assert!(!events.iter().any(|e| matches!(e, Event::Tended { .. })));
}

#[test]
fn a_scout_gets_half_a_nights_rest() {
    let (mut world, player, donold) = camp(0);
    set_fatigue(&mut world, 20);
    let mut slept = world.clone();
    slept.apply(Command::Rest).unwrap();
    set_job(&mut world, donold, Job::Scout).unwrap();
    let events = world.apply(Command::Rest).unwrap();
    assert_eq!(fatigue(&world, player), fatigue(&slept, player));
    let whole = fatigue(&slept, donold) - 20;
    assert_eq!(fatigue(&world, donold) - 20, whole / 2);
    let report = events.iter().find(|e| matches!(e, Event::Scouted { .. }));
    let line = event_line(&world, report.unwrap());
    assert!(line.contains("back from scouting"), "{line}");
}

/// What the scout says of the road is what the day brings on it.
#[test]
fn the_scout_tells_the_truth_about_the_road() {
    let (mut start, _, donold) = camp(0);
    start.apply(Command::PackUp).unwrap();
    let (from, to) = (
        start.find_place("falls").unwrap(),
        start.find_place("yhlgrym").unwrap(),
    );
    let mut seen = Vec::new();
    for day in 0..60 {
        let mut world = start.clone();
        world.date = world.date.plus_days(day);
        debug(
            &mut world,
            DebugCommand::Teleport {
                place: from,
                site: None,
            },
        );
        set_fatigue(&mut world, 100);
        world.hour = 21;
        let walked = varif_core::Distance::from_walk_minutes(10);
        world.apply(Command::WalkRoad { to, walked }).unwrap();
        world.apply(Command::MakeCamp).unwrap();
        world.journey.as_mut().unwrap().encounter_chance = 50;
        set_job(&mut world, donold, Job::Scout).unwrap();
        let mut events = world.apply(Command::Rest).unwrap();
        while world.who_asks().is_some() {
            world
                .apply(Command::AnswerCompanion(Answer::Promise))
                .unwrap();
            events = world.apply(Command::Rest).unwrap();
        }
        let road = events.iter().find_map(|event| match event {
            Event::Scouted { road, .. } => Some(road.unwrap()),
            _ => None,
        });
        world.apply(Command::PackUp).unwrap();
        assert!((6..12).contains(&world.hour), "by day");
        let time = GameMinutes::new(30);
        let events = world.apply(Command::Travel { to, time }).unwrap();
        let met = events
            .iter()
            .any(|e| matches!(e, Event::RoadEncounter { .. }));
        let truth = if world.is_held_up() {
            RoadAhead::Robbers
        } else if met {
            RoadAhead::Stirring
        } else {
            RoadAhead::Quiet
        };
        assert_eq!(road, Some(truth), "day {day}: {events:?}");
        seen.push(truth);
    }
    for road in [RoadAhead::Quiet, RoadAhead::Stirring, RoadAhead::Robbers] {
        assert!(seen.contains(&road), "{road:?} never came up");
    }
}

#[test]
fn everyone_has_one_job_and_a_job_has_one_person() {
    let (mut world, player, donold) = camp(0);
    set_job(&mut world, player, Job::Cook).unwrap();
    set_job(&mut world, player, Job::Tend).unwrap();
    assert!(world.working(Job::Cook).is_empty());
    set_job(&mut world, donold, Job::Tend).unwrap();
    assert_eq!(world.working(Job::Tend), [donold]);
    set_job(&mut world, donold, None).unwrap();
    assert!(world.working(Job::Tend).is_empty());
}

#[test]
fn a_camp_is_watched_when_every_fire_is() {
    let (mut world, player, donold) = camp(8);
    assert_eq!(world.mouths(), 10);
    let needed = world.watchers_needed();
    assert_eq!(needed, 2);
    set_job(&mut world, player, Job::Watch).unwrap();
    assert!(!world.camp_is_warded());
    set_job(&mut world, donold, Job::Watch).unwrap();
    assert!(world.camp_is_warded());
    // A third takes over from one of them.
    let friend = PersonId(world.people.len() as u32 - 1);
    set_job(&mut world, friend, Job::Watch).unwrap();
    assert_eq!(world.watchers().len(), 2);
    set_fatigue(&mut world, 40);
    let watchers = world.watchers();
    world.apply(Command::Rest).unwrap();
    for id in world.party_ids() {
        assert_eq!(fatigue(&world, id) > 40, !watchers.contains(&id));
    }
}

#[test]
fn the_cook_and_the_healer_keep_their_work_and_the_others_do_not() {
    let (mut world, player, donold) = camp(2);
    let friends = [2, 1].map(|back| PersonId(world.people.len() as u32 - back));
    let jobs = [
        (player, Job::Cook),
        (donold, Job::Tend),
        (friends[0], Job::Watch),
        (friends[1], Job::Scout),
    ];
    for (person, job) in jobs {
        set_job(&mut world, person, job).unwrap();
    }
    let text = GameSave::new(&world, None, &TerrainEdits::default());
    let text = text.to_ron().unwrap();
    assert_eq!(GameSave::from_ron(&text).unwrap().world, world);
    world.apply(Command::PackUp).unwrap();
    world.apply(Command::MakeCamp).unwrap();
    for (person, job) in jobs {
        let kept = matches!(job, Job::Cook | Job::Tend);
        assert_eq!(world.working(job).contains(&person), kept, "{job:?}");
    }
}

#[test]
fn an_evening_goes_on_one_thing() {
    let (mut world, player, _) = camp(0);
    let study = Command::Study {
        tongue: Tongue::Aphlian,
    };
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    sheet.tongues = vec![Tongue::Shentz];
    sheet.learning.clear();
    assert!(!world.evening_is_spent());
    world.apply(study.clone()).unwrap();
    assert!(world.evening_is_spent());
    assert!(world.lessons().is_empty());
    // Past midnight, so that only the evening stands in the way.
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    sheet.studied_on = None;
    let refused = world.apply(study.clone());
    assert_eq!(refused, Err(CommandError::EveningSpent));
    world.apply(Command::Rest).unwrap();
    assert!(!world.evening_is_spent());
    assert!(!world.lessons().is_empty());
}

#[test]
fn someone_with_a_grievance_takes_the_evening_before_anyone_sleeps() {
    let (mut world, _, donold) = camp(0);
    let reason = Some(Reason::Renown);
    let person = donold;
    debug(&mut world, DebugCommand::SetReason { person, reason });
    world.people[donold.index()]
        .service
        .as_mut()
        .unwrap()
        .defeats = 9;
    let (date, hour) = (world.date, world.hour);
    let events = world.apply(Command::Rest).unwrap();
    assert_eq!(
        events,
        [Event::AsksToSpeak {
            person: donold,
            cause: Cause::Defeats,
            back: false
        }]
    );
    assert_eq!((world.date, world.hour), (date, hour), "nobody has slept");
    world
        .apply(Command::AnswerCompanion(Answer::Explain))
        .unwrap();
    assert!(world.evening_is_spent());
    world.apply(Command::Rest).unwrap();
    assert!((world.date, world.hour) != (date, hour));
}

#[test]
fn an_inn_has_an_evening_and_a_rough_halt_has_none() {
    let mut world = load_world(FIRST_LEG).unwrap();
    let place = world.party_at;
    let sites = &world.place(place).unwrap().sites;
    let inn = sites.iter().position(|site| site.kind == SiteKind::Inn);
    let site = Some(SiteId(inn.unwrap() as u32));
    debug(&mut world, DebugCommand::Teleport { place, site });
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    sheet.tongues = vec![Tongue::Shentz];
    sheet.learning.clear();
    let tongue = Tongue::Aphlian;
    world.apply(Command::Study { tongue }).unwrap();
    assert!(world.has_evening() && world.evening_is_spent());

    let (mut world, player, _) = camp(0);
    world.rough_halt = true;
    assert!(!world.has_evening() && world.evening_page().is_none());
    let refused = set_job(&mut world, player, Job::Cook);
    assert_eq!(refused, Err(CommandError::NoEvening));
}

/// Every choice on the page can be taken, and each job goes round to
/// everyone free and back to nobody.
#[test]
fn the_page_passes_each_job_round() {
    let (world, _, _) = camp(9);
    for job in Job::ALL {
        let mut world = world.clone();
        let mut had = Vec::new();
        for _ in 0..40 {
            let page = world.evening_page().unwrap();
            for choice in page.choices.iter().filter(|c| c.why_not.is_none()) {
                world.clone().apply(choice.command.clone()).unwrap();
            }
            let passes = |command: &Command| match command {
                Command::SetJob { person, job: takes } => {
                    *takes == Some(job) || world.working(job).contains(person)
                }
                _ => false,
            };
            let choice = page.choices.iter().find(|c| passes(&c.command));
            let command = choice.unwrap().command.clone();
            world.apply(command).unwrap();
            if world.working(job).is_empty() {
                break;
            }
            had.extend(world.working(job));
        }
        assert!(world.working(job).is_empty(), "{job:?} never ends");
        had.sort();
        had.dedup();
        assert_eq!(had.len(), world.party_ids().len(), "{job:?}");
    }
}
