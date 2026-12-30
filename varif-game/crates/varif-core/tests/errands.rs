//! Sending the company out to scout, forage and hunt near the party
//! (Casimir, 30 Dec 2026).

mod common;
use common::FIRST_LEG;
use varif_core::{
    load_world, mob, parse_world_file, Bubble, Command, CommandError, Distance, ErrandLeg,
    ErrandPlan, Event, Finding, ItemType, Journey, PersonId, ScatterTable, Task, TimeMode, World,
    WorldGen, WorldMaps,
};

/// The party of `people`, Donold and others like him behind the player, a
/// while down the road from Yhlgrym to Atzhaim.
fn on_the_road(people: usize, walked: u32) -> World {
    let mut world = load_world(FIRST_LEG).unwrap();
    let donold = world.person_by_key("donold").unwrap();
    world.people[donold.index()].in_party = people > 1;
    while world.party_ids().len() < people {
        let mut friend = world.person(donold).unwrap().clone();
        friend.key = format!("friend{}", world.people.len());
        friend.name = format!("Friend {}", world.people.len());
        world.people.push(friend);
    }
    let at = |world: &World, key| world.find_place(key).unwrap();
    let (from, to) = (at(&world, "yhlgrym"), at(&world, "atzhaim"));
    let road = *world.road_between(from, to).unwrap();
    world.party_at = from;
    world.party_site = None;
    world.party_pos = None;
    // Autumn: there is food to be found.
    world.date.day_of_year = 250;
    world.hour = 10;
    world.journey = Some(Journey {
        from,
        to,
        length: road.length,
        walked: Distance::from_walk_minutes(walked),
        encounter_chance: 0,
        last_encounter_roll: None,
    });
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.inventory.clear();
    }
    world
}

fn ground(world: &World) -> WorldGen {
    let maps = WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        include_str!("../../../data/world/maps/biome_table.ron"),
    )
    .unwrap();
    let text = include_str!("../../../data/world/maps/scatter.ron");
    let props = ScatterTable::from_text(text, &maps.table).unwrap();
    let file = parse_world_file(FIRST_LEG).unwrap();
    WorldGen::new(world.game_seed(), &file, maps).with_scatter(props)
}

fn followers(world: &World) -> Vec<PersonId> {
    world.party_ids().into_iter().skip(1).collect()
}

fn send(world: &mut World, people: Vec<PersonId>, task: Task) -> Result<Vec<Event>, CommandError> {
    world.apply(Command::SendOut { people, task })
}

/// Sends `people` out over the ground of `gen`, and returns the plan.
fn send_over(world: &mut World, gen: &WorldGen, people: Vec<PersonId>, task: Task) -> ErrandPlan {
    let leader = people[0];
    send(world, people, task).unwrap();
    let bubble = Bubble::drop_in(world, gen).unwrap();
    let plan = bubble.plan_errand(world, gen, leader).unwrap();
    let command = Command::PlanErrand {
        leader,
        plan: plan.clone(),
    };
    world.apply(command).unwrap();
    assert_eq!(bubble.plan_errand(world, gen, leader), None, "planned once");
    plan
}

/// Lets the game's clock run until they are back, and returns that and how
/// many minutes they were gone.
fn wait_minutes(world: &mut World) -> (Event, u64) {
    let left = world.absolute_minute();
    // Standing about takes them nowhere.
    world.let_idle(10_000);
    assert!(!world.errands_due());
    world
        .apply(Command::SetTimeMode {
            mode: TimeMode::RealTime,
        })
        .unwrap();
    for _ in 0..100 * 60 {
        let mut events = world.advance_seconds(1).events;
        events.extend(world.apply(Command::MeetErrands).unwrap());
        if let Some(at) = events
            .iter()
            .position(|e| matches!(e, Event::CameBack { .. }))
        {
            assert!(world.errands.is_empty());
            return (events.remove(at), world.absolute_minute() - left);
        }
    }
    panic!("they never came back");
}

fn wait(world: &mut World) -> Event {
    wait_minutes(world).0
}

fn held(world: &World, kind: ItemType) -> u32 {
    let sheets = world.party().filter_map(|p| p.sheet.as_ref());
    sheets.map(|sheet| sheet.holding(kind)).sum()
}

#[test]
fn foragers_bring_back_what_stands_near_and_it_is_gone() {
    let mut world = on_the_road(3, 40);
    let gen = ground(&world);
    let people = followers(&world);
    let plan = send_over(&mut world, &gen, people.clone(), Task::Forage);
    assert!(!plan.finds.is_empty());
    assert!(plan.way.len() > 1);
    let Event::CameBack {
        people: back,
        task,
        brought,
        ..
    } = wait(&mut world)
    else {
        panic!("they came back");
    };
    assert_eq!((back, task), (people, Task::Forage));
    assert!(!brought.is_empty());
    for (supply, count) in brought {
        assert_eq!(held(&world, supply.item_type()), count);
    }
    // Nobody gathers there again.
    let bubble = Bubble::drop_in(&world, &gen).unwrap();
    for find in plan.finds {
        if let Finding::Source { cell, prop, supply } = find {
            let again = world.apply(Command::Gather { cell, prop, supply });
            assert_eq!(again, Err(CommandError::NothingToGather), "{bubble:?}");
        }
    }
}

/// Somewhere along the road there is game near. Those who bring one down
/// bring its meat, and the group is gone.
#[test]
fn hunters_bring_meat_or_tell_what_got_away() {
    let gen = ground(&on_the_road(6, 40));
    let (mut met, mut fed) = (0, 0);
    for walked in (20..400).step_by(20) {
        let mut world = on_the_road(6, walked);
        let people = followers(&world);
        let plan = send_over(&mut world, &gen, people, Task::Hunt);
        let told = wait(&mut world);
        let line = varif_core::text::event_line(&world, &told);
        let food = held(&world, ItemType::Food);
        let [Finding::Game {
            mob: kind,
            home,
            killed,
            ..
        }] = &plan.finds[..]
        else {
            assert_eq!((plan.finds.len(), food), (0, 0));
            assert!(line.contains("no game"), "{line}");
            continue;
        };
        met += 1;
        assert_eq!(food, mob(kind).unwrap().meat * killed);
        assert_eq!(world.cleared.contains_key(home), *killed > 0);
        assert_eq!(line.contains("got away"), *killed == 0, "{line}");
        fed += u32::from(*killed > 0);
    }
    assert!(met > 0 && fed > 0, "met {met}, fed {fed}");
}

#[test]
fn scouts_mark_what_they_saw_on_the_map() {
    let gen = ground(&on_the_road(2, 40));
    let mut marked = 0;
    for walked in (20..400).step_by(40) {
        let mut world = on_the_road(2, walked);
        let people = followers(&world);
        let plan = send_over(&mut world, &gen, people.clone(), Task::Scout);
        let told = wait(&mut world);
        let Event::CameBack { seen, brought, .. } = &told else {
            panic!("they came back");
        };
        assert_eq!((seen, brought.len()), (&plan.finds, 0));
        let spots = |find: &&Finding| !matches!(find, Finding::Road(_));
        assert_eq!(
            world.known.marks.len(),
            plan.finds.iter().filter(spots).count()
        );
        assert!(plan
            .finds
            .iter()
            .any(|find| matches!(find, Finding::Road(_))));
        marked += world.known.marks.len();
        // A second look moves the same marks.
        let before = world.known.marks.len();
        send_over(&mut world, &gen, people, Task::Scout);
        wait(&mut world);
        assert_eq!(world.known.marks.len(), before);
    }
    assert!(marked > 0);
}

/// Whoever is out is not near, does not fight, and keeps their place.
#[test]
fn those_who_are_out_are_away_until_they_are_back() {
    let mut world = on_the_road(8, 40);
    let company = followers(&world);
    let (one, going) = (company[0], world.going());
    send(&mut world, vec![one], Task::Scout).unwrap();
    assert!(!world.going().contains(&one) && !world.fighting().contains(&one));
    assert_eq!(
        world.going().len(),
        going.len() - 1,
        "nobody takes the place"
    );
    assert!(!world.company_here().contains(&one) && !world.nearby_npcs().contains(&one));
    assert_eq!(world.company().people, 8, "they still eat");
    assert_eq!(
        world.apply(Command::Interact { person: one }),
        Err(CommandError::NotHere)
    );
    assert_eq!(
        send(&mut world, vec![one], Task::Forage),
        Err(CommandError::OnAnErrand(one))
    );
    let page = world.company_page().unwrap();
    assert!(page.lines.iter().any(|line| line.contains("out scouting")));
    // The time of any command counts, and brings them back by itself.
    let mut world = World::from_ron(&world.to_ron().unwrap()).unwrap();
    let events = world.apply(Command::Wait { hours: 2 }).unwrap();
    assert!(events.iter().any(|e| matches!(e, Event::CameBack { .. })));
    assert_eq!(world.going(), going);
}

#[test]
fn not_everyone_can_be_sent_and_not_from_everywhere() {
    let mut world = on_the_road(3, 40);
    let [one, other] = followers(&world)[..] else {
        panic!("two follow");
    };
    world.people[one.index()].noncombatant = true;
    let player = world.player_id().unwrap();
    assert_eq!(
        send(&mut world, vec![other, one], Task::Hunt),
        Err(CommandError::DoesNotHunt(one))
    );
    assert_eq!(
        send(&mut world, vec![player], Task::Scout),
        Err(CommandError::NotInParty(player))
    );
    assert_eq!(
        send(&mut world, vec![], Task::Scout),
        Err(CommandError::NobodySent)
    );
    assert!(world.errands.is_empty());
    world.journey = None;
    assert_eq!(
        send(&mut world, vec![one], Task::Scout),
        Err(CommandError::NotInTheWild)
    );
}

/// They can be asked in a talk, which ends with it.
#[test]
fn a_follower_is_asked_in_a_talk() {
    let mut world = on_the_road(2, 40);
    let donold = followers(&world)[0];
    world.apply(Command::Interact { person: donold }).unwrap();
    let options = world.dialogue_options(donold);
    let line = options.iter().position(|o| o.text.contains("forage"));
    let line = line.expect("it is on offer");
    let events = world.apply(Command::Say { line }).unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::SentOut {
            task: Task::Forage,
            ..
        }
    )));
    assert_eq!(world.conversation, None);
    assert_eq!(world.errands.len(), 1);
    // With no ground to ask they find nothing, but they do come back.
    let told = wait(&mut world);
    let line = varif_core::text::event_line(&world, &told);
    assert!(line.contains("They brought nothing"), "{line}");
}

#[test]
fn they_run_there_are_busy_and_run_back() {
    let mut world = on_the_road(2, 40);
    let gen = ground(&world);
    let people = followers(&world);
    send_over(&mut world, &gen, people, Task::Forage);
    let left = world.errands[0].left_at as f64;
    let leg = |world: &World, clock: f64| world.errands[0].whereabouts(clock);
    assert_eq!(leg(&world, left), ErrandLeg::Going(0.0));
    assert!(matches!(leg(&world, left + 600.0), ErrandLeg::There(_)));
    world.let_idle(600);
    let errand = &mut world.errands[0];
    errand.done = errand.set_out;
    // Done, they come in sight, and are back once they have run in.
    assert!(world.errands_due());
    assert_eq!(world.apply(Command::MeetErrands), Ok(vec![]));
    assert!(!world.errands_due());
    let now = world.idle_clock as f64;
    let ErrandLeg::Returning(to_go) = leg(&world, now) else {
        panic!("they are on the way back");
    };
    assert!(to_go > 0.0);
    assert_eq!(leg(&world, now + 60.0), ErrandLeg::Returning(0.0));
    world.let_idle(20);
    let events = world.apply(Command::MeetErrands).unwrap();
    assert!(matches!(events[..], [Event::CameBack { .. }]));
}

/// Half an hour at the least, and by chance up to an hour and a half. A hunt
/// takes the longest.
#[test]
fn an_errand_takes_half_an_hour_or_longer() {
    let mean = |task| {
        let took = (0..200).map(|walked| {
            let mut world = on_the_road(2, 40);
            world.hour = 6 + walked / 60;
            world.minute = walked % 60;
            let people = followers(&world);
            send(&mut world, people, task).unwrap();
            let errand = &world.errands[0];
            let took = errand.done - errand.set_out;
            assert!((30..=90).contains(&took), "{took}");
            took
        });
        let took: Vec<u64> = took.collect();
        assert!(took.contains(&30) && took.iter().any(|&took| took > 40));
        took.iter().sum::<u64>() / 200
    };
    let [scout, forage, hunt] = Task::ALL.map(mean);
    assert!(forage <= scout && scout < hunt, "{forage} {scout} {hunt}");
    assert!((40..60).contains(&hunt), "{hunt}");

    // And that is how long they are gone.
    let mut world = on_the_road(2, 40);
    let people = followers(&world);
    send(&mut world, people, Task::Scout).unwrap();
    let takes = world.errands[0].done - world.errands[0].set_out;
    assert_eq!(wait_minutes(&mut world).1, takes);
}

/// The player can wait where they are until the next of them are done, in
/// either clock.
#[test]
fn the_player_waits_here_until_they_are_back() {
    let wait_here = |world: &World| {
        let page = world.company_page().unwrap();
        let mut choices = page.choices.into_iter();
        choices.find(|choice| choice.command == Command::WaitForErrand)
    };
    for mode in [TimeMode::TurnBased, TimeMode::RealTime] {
        let mut world = on_the_road(3, 40);
        world.apply(Command::SetTimeMode { mode }).unwrap();
        assert_eq!(wait_here(&world), None);
        assert_eq!(
            world.apply(Command::WaitForErrand),
            Err(CommandError::NobodyOut)
        );
        let gen = ground(&world);
        for one in followers(&world) {
            send_over(&mut world, &gen, vec![one], Task::Forage);
        }
        world.errands[0].done += 7;
        let first = world.errands.iter().min_by_key(|e| e.done).unwrap().clone();
        let choice = wait_here(&world).expect("there is someone to wait for");
        assert!(choice.label.starts_with("Wait here until"));
        let events = world.apply(choice.command).unwrap();
        assert_eq!(world.absolute_minute(), first.done);
        assert!(events.contains(&Event::WaitedFor {
            people: first.people.clone(),
            minutes: (first.done - first.set_out) as u32,
        }));
        // They are seen to run in, and the other is still out.
        let in_sight = |world: &World| world.errand_of(first.people[0]).map(|e| e.in_sight);
        assert!(matches!(in_sight(&world), Some(Some(_))));
        match mode {
            TimeMode::TurnBased => world.let_idle(20),
            TimeMode::RealTime => drop(world.advance_seconds(20)),
        }
        world.apply(Command::MeetErrands).unwrap();
        assert_eq!(in_sight(&world), None);
        assert_eq!(world.errands.len(), 1);
    }
}

/// In real time they come back to a player who stands still.
#[test]
fn in_real_time_they_come_back_while_the_player_stands_still() {
    let mut world = on_the_road(2, 40);
    let gen = ground(&world);
    let people = followers(&world);
    send_over(&mut world, &gen, people, Task::Hunt);
    let stood = (world.journey, world.party_pos);
    let takes = world.errands[0].done - world.errands[0].set_out;
    let (_, gone) = wait_minutes(&mut world);
    assert!((takes..takes + 2).contains(&gone), "{gone} of {takes}");
    assert_eq!((world.journey, world.party_pos), stood);
}
