//! The evening after one of the company dies (plan track T11).

mod common;
use varif_core::calendar::MINUTES_PER_DAY;
use varif_core::{
    load_world_with_quests, mourning_words, read_quests_dir, Command, CommandError, DebugCommand,
    Event, GameMinutes, GameSave, PersonId, TerrainEdits, World, SEAT_EMPTY_DAYS,
};

const SIX: [&str; 6] = [
    "donold",
    "maikah-umbryhelm",
    "jhonnohj",
    "ythinyx",
    "lukrun",
    "bleyk",
];

fn debug(world: &mut World, command: DebugCommand) -> Vec<Event> {
    world.apply(Command::Debug(command)).unwrap()
}

fn who(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).unwrap()
}

/// A camp on the road to the falls with these companions and no others.
fn camp_with(company: &[&str]) -> World {
    let factions = include_str!("../../../data/factions.ron");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/quests");
    let quests = read_quests_dir(&dir).unwrap();
    let people = common::people();
    let mut world =
        load_world_with_quests(common::FIRST_LEG, Some(factions), &people, &quests).unwrap();
    common::without_encounters(&mut world);
    for key in SIX {
        let person = who(&world, key);
        match (
            company.contains(&key),
            world.person(person).unwrap().in_party,
        ) {
            (true, false) => debug(&mut world, DebugCommand::JoinParty { person }),
            (false, true) => debug(&mut world, DebugCommand::LeaveParty { person }),
            _ => Vec::new(),
        };
    }
    let to = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(1);
    world.apply(Command::Travel { to, time }).unwrap();
    debug(&mut world, DebugCommand::Provision { days: 9 });
    world.apply(Command::MakeCamp).unwrap();
    world
}

fn kill(world: &mut World, key: &str, by: Option<PersonId>) {
    let person = who(world, key);
    world.apply(Command::Kill { person, by }).unwrap();
}

/// Everything said at the fire, by whom, taking the last answer each time.
fn listen(world: &mut World) -> Vec<(String, String)> {
    let mut said = Vec::new();
    let mut note = |world: &World, events: Vec<Event>| {
        for event in events {
            let (person, line) = match event {
                Event::ConversationOpened {
                    person, opening, ..
                } => (person, opening),
                Event::Said { person, reply, .. } if !reply.is_empty() => (person, reply),
                _ => continue,
            };
            said.push((world.person(person).unwrap().key.clone(), line));
        }
    };
    let events = world.apply(Command::ListenAtFire).unwrap();
    note(world, events);
    while let Some(person) = world.conversation {
        let line = world.dialogue_options(person).len() - 1;
        let events = world.apply(Command::Say { line }).unwrap();
        note(world, events);
    }
    said
}

#[test]
fn the_words_are_sound() {
    let world = camp_with(&["donold"]);
    let words = mourning_words();
    assert_eq!(words.problems(&world), Vec::<String>::new());
    let mut wrong = words.clone();
    wrong.words[0].by = "nobody".to_string();
    let twice = wrong.words[1].clone();
    wrong.words.push(twice);
    wrong.listen.clear();
    wrong.ends.clear();
    let problems = wrong.problems(&world).join("\n");
    for says in ["nobody", "speaks twice", "is empty", "\"ends\" has no"] {
        assert!(problems.contains(says), "{says}: {problems}");
    }
    // Each of the six has something to say of whoever it is.
    for key in SIX {
        assert!(words.words.iter().any(|w| w.by == key && w.of.is_none()));
    }
}

/// Whoever is left speaks once, whoever knew them best last, and there is
/// nothing else to do that evening. The next is like any other.
#[test]
fn the_evening_is_about_the_dead() {
    let mut world = camp_with(&SIX);
    assert_eq!(world.mourned_tonight(), None);
    assert!(!world.who_would_talk().is_empty() && !world.lessons().is_empty());
    kill(&mut world, "bleyk", None);
    assert_eq!(world.mourned_tonight(), Some(who(&world, "bleyk")));
    assert!(world.who_would_talk().is_empty() && world.lessons().is_empty());
    let page = world.evening_page().unwrap();
    let remember = |c: &varif_core::CaptiveOption| c.label.contains("remember Bleyk");
    assert!(page.choices.iter().any(remember));
    let donold = who(&world, "donold");
    let refused = world.apply(Command::SitWith { person: donold });
    assert_eq!(refused, Err(CommandError::NothingNew));

    // A save in between forgets nothing.
    let save = GameSave::new(&world, None, &TerrainEdits::new());
    let loaded = GameSave::from_ron(&save.to_ron().unwrap()).unwrap().world;
    assert_eq!(loaded.mourned_tonight(), world.mourned_tonight());

    let said = listen(&mut world);
    let mut speakers: Vec<&str> = said.iter().map(|(by, _)| by.as_str()).collect();
    // He still lies there, so the last goes on to speak of that.
    let (_, bury) = said.last().unwrap();
    assert!(bury.contains("lying out there"), "{bury}");
    assert_eq!(speakers.pop(), speakers.last().copied());
    assert!(["donold", "jhonnohj"].contains(speakers.last().unwrap()));
    speakers.sort_unstable();
    let mut left: Vec<&str> = SIX.into_iter().filter(|key| *key != "bleyk").collect();
    left.sort_unstable();
    assert_eq!(speakers, left);
    assert!(said.iter().all(|(_, line)| !line.contains("{name}")));
    assert!(world.evening_is_spent());

    world.evening_spent_at = None;
    assert_eq!(world.mourned_tonight(), None);
    assert!(!world.who_would_talk().is_empty() && !world.lessons().is_empty());
}

/// Any one of them can be the only one left to speak of any other.
#[test]
fn any_two_of_them_have_words() {
    for dead in SIX {
        for left in SIX.into_iter().filter(|key| *key != dead) {
            let mut world = camp_with(&[dead, left]);
            // Someone must be able to follow what is said.
            let person = who(&world, left);
            if !world.understanding(person).can_talk() {
                continue;
            }
            kill(&mut world, dead, None);
            world.bodies.clear();
            let said = listen(&mut world);
            assert_eq!(said.len(), 1, "{left} of {dead}");
            assert_eq!(said[0].0, left);
        }
    }
}

/// Someone with no words of their own finds a few, and the player alone has
/// a quiet evening.
#[test]
fn a_stranger_speaks_too_and_nobody_alone() {
    let mut world = camp_with(&["donold"]);
    let hest = who(&world, "hest");
    debug(&mut world, DebugCommand::JoinParty { person: hest });
    kill(&mut world, "donold", None);
    let alone = {
        let mut world = world.clone();
        debug(&mut world, DebugCommand::LeaveParty { person: hest });
        world
    };
    assert_eq!(alone.mourned_tonight(), None);
    assert!(!alone.has_fireside_talk());
    if world.understanding(hest).can_talk() {
        let said = listen(&mut world);
        assert_eq!(said[0].0, "hest");
        assert!(said[0].1.contains("Donold"));
    } else {
        assert_eq!(world.mourned_tonight(), None);
    }
}

/// Two dead have an evening each, news grows old, and nobody sits down to
/// remember someone with the one who killed them.
#[test]
fn each_has_an_evening_while_it_is_fresh() {
    let mut world = camp_with(&SIX);
    let mut murder = world.clone();
    let player = murder.player_id();
    kill(&mut murder, "bleyk", player);
    assert_eq!(murder.mourned_tonight(), None);

    kill(&mut world, "bleyk", None);
    debug(&mut world, DebugCommand::AdvanceMinutes { minutes: 5 });
    kill(&mut world, "lukrun", None);
    let mut late = world.clone();
    for key in ["bleyk", "lukrun"] {
        assert_eq!(world.mourned_tonight(), Some(who(&world, key)));
        listen(&mut world);
        world.evening_spent_at = None;
    }
    assert_eq!(world.mourned_tonight(), None);
    let minutes = SEAT_EMPTY_DAYS * MINUTES_PER_DAY;
    debug(&mut late, DebugCommand::AdvanceMinutes { minutes });
    assert_eq!(late.mourned_tonight(), None);
}
