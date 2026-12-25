//! Fireside talks (plan track T9).

mod common;
use varif_core::calendar::MINUTES_PER_DAY;
use varif_core::talks::{Happening, LATELY_DAYS};
use varif_core::{
    load_world_with_quests, read_quests_dir, Command, CommandError, Compare, Condition,
    DebugCommand, Event, GameSave, ItemType, Journey, Land, Manner, PersonId, Setting, SkyState,
    Talk, TalkPool, TerrainEdits, World,
};

const FULL_MOON: u32 = 20;

fn debug(world: &mut World, command: DebugCommand) -> Vec<Event> {
    world.apply(Command::Debug(command)).unwrap()
}

/// The real people and quests, in a camp on the road to the falls, with
/// Maikah along.
fn camp() -> World {
    let factions = include_str!("../../../data/factions.ron");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/quests");
    let quests = read_quests_dir(&dir).unwrap();
    let people = common::people();
    let mut world =
        load_world_with_quests(common::FIRST_LEG, Some(factions), &people, &quests).unwrap();
    common::without_encounters(&mut world);
    let maikah = who(&world, "maikah-umbryhelm");
    debug(&mut world, DebugCommand::JoinParty { person: maikah });
    let to = world.find_place("falls").unwrap();
    let time = varif_core::GameMinutes::from_hours(1);
    world.apply(Command::Travel { to, time }).unwrap();
    debug(&mut world, DebugCommand::Provision { days: 9 });
    world.apply(Command::MakeCamp).unwrap();
    // What it took to come here is old news.
    world.lately.clear();
    world
}

fn who(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).unwrap()
}

/// A talk with one line to each of `says` in turn, the first of whom it is.
fn talk(key: &str, manner: Manner, with: &[&str], when: Condition) -> Talk {
    let nodes = with.iter().enumerate().map(|(n, by)| {
        let next = with.get(n + 1).map(|_| format!("Some(\"{}\")", n + 1));
        let next = next.unwrap_or_else(|| "None".to_string());
        format!("(key: \"{n}\", by: Some(\"{by}\"), line: \"{key} {n}\", choices: [(text: \"Yes.\", next: {next})])")
    });
    let nodes: Vec<String> = nodes.collect();
    let text = format!(
        "(key: \"{key}\", manner: {manner:?}, with: {with:?}, nodes: [{}])",
        nodes.join(",")
    );
    let pool = TalkPool::parse(&[(key, text.as_str())]).unwrap();
    let mut talk = pool.talks.into_iter().next().unwrap();
    talk.when = when;
    talk
}

fn told(world: &World) -> Vec<&str> {
    world.talks_told.iter().map(String::as_str).collect()
}

/// Listens, or sits with someone, and gives the key of the talk that opened.
fn hear(world: &mut World, command: Command) -> String {
    let before = world.talks_told.clone();
    world.apply(command).unwrap();
    let mut new = world.talks_told.difference(&before);
    new.next().cloned().unwrap()
}

/// Says the first thing on offer until the talk is over.
fn talk_out(world: &mut World) -> Vec<Event> {
    let mut events = Vec::new();
    while world.conversation.is_some() {
        events.extend(world.apply(Command::Say { line: 0 }).unwrap());
    }
    events
}

/// Makes `condition` true. Extend it when a talk asks for something new.
fn arrange(world: &mut World, condition: &Condition, of: PersonId) {
    match condition {
        Condition::Always | Condition::InParty | Condition::IsFollower => {}
        Condition::All(all) => all.iter().for_each(|one| arrange(world, one, of)),
        Condition::Any(any) => arrange(world, &any[0], of),
        Condition::About { person, cond } => {
            let person = who(world, person);
            arrange(world, cond, person);
        }
        Condition::Flag(flag) => {
            world.flags.insert(flag.clone());
        }
        Condition::Attitude(cmp) => {
            let index = match *cmp {
                Compare::AtLeast(x) | Compare::AtMost(x) | Compare::Between(x, _) => x,
            };
            world
                .apply(Command::SetAttitude { person: of, index })
                .unwrap();
        }
        // Not come about yet, on a new game.
        Condition::Not(_) => {}
        Condition::QuestAt { quest, stage } => {
            let (quest, stage) = (quest.clone(), stage.clone());
            world
                .apply(Command::SetQuestStage { quest, stage })
                .unwrap();
        }
        Condition::QuestEnded {
            quest,
            outcome: Some(outcome),
        } => {
            let quest = quest.clone();
            let mut stages = world.quest(&quest).unwrap().stages.iter();
            let ends_so = stages.find(|stage| stage.ending.as_ref() == Some(outcome));
            let stage = ends_so.unwrap().key.clone();
            world
                .apply(Command::SetQuestStage { quest, stage })
                .unwrap();
        }
        Condition::Camp(setting) => arrange_camp(world, setting),
        other => panic!("teach this test how to bring about {other:?}"),
    }
}

fn arrange_camp(world: &mut World, setting: &Setting) {
    let road = world.journey.unwrap();
    match setting {
        Setting::RoadTo(place) => {
            let to = world.find_place(place).unwrap();
            set_road(world, |road| road.to = to);
        }
        Setting::Near(place) => {
            let near = world.find_place(place).unwrap();
            set_road(world, |road| {
                road.from = near;
                road.walked = Default::default();
            });
        }
        Setting::Leaguestone => {
            let (a, b, at) = (road.from, road.to, road.walked);
            world
                .leaguestones
                .push(varif_core::world::Leaguestone { a, b, at });
        }
        Setting::Pitched => assert!(world.camped && !world.rough_halt),
        Setting::UnderRoof => {
            let place = world.find_place("falls").unwrap();
            let site = world.place(place).unwrap().find_site("inn");
            debug(world, DebugCommand::Teleport { place, site });
            assert!(world.has_evening() && !world.camped);
        }
        Setting::Sky(sky) => world.weather_override = Some(*sky),
        Setting::FullMoon => world.date.day_of_year = FULL_MOON,
        Setting::NoFire => without(world, ItemType::Wood),
        Setting::FoodDays(_) => without(world, ItemType::Food),
        Setting::Lately(what) => {
            let now = world.absolute_minute();
            world.lately.insert(*what, now);
        }
        Setting::Land(land) => {
            let biomes = [
                "greenwood",
                "vin_vonelhyl",
                "yhlvyn_gorge",
                "koloudian_desert",
                "marsh",
                "farmland",
            ];
            let at = Land::ALL.iter().position(|one| one == land).unwrap();
            let key = |id| world.place(id).unwrap().key.clone();
            let ends = (key(road.from), key(road.to));
            let mut roads = varif_core::encounter::RoadBiomes::default();
            roads.insert(ends, vec![Some(biomes[at].to_string())]);
            world.set_road_biomes(roads);
        }
        Setting::Captive => {
            let person = who(world, "haskel");
            debug(world, DebugCommand::TakeCaptive { person });
        }
    }
}

fn set_road(world: &mut World, change: impl FnOnce(&mut Journey)) {
    change(world.journey.as_mut().unwrap());
}

fn without(world: &mut World, item: ItemType) {
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.inventory.retain(|has| has.item_type != item);
    }
}

/// `data/camp` is sound, and the program has the same talks built in.
#[test]
fn the_talks_are_sound() {
    let world = camp();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/camp");
    let pool = TalkPool::parse(&read_quests_dir(&dir).unwrap()).unwrap();
    assert!(!pool.talks.is_empty());
    assert_eq!(pool.problems(&world), Vec::<String>::new());
    assert_eq!(world.talks(), &pool);
}

/// Ythinyx is secretive (Casimir, 23 Dec 2026): nothing said at a fire may
/// tell who she is.
#[test]
fn no_talk_gives_ythinyx_away() {
    let talks = &varif_core::talk_pool().talks;
    let nodes = talks.iter().flat_map(|talk| &talk.nodes);
    let answers = nodes.clone().flat_map(|node| &node.choices);
    let mut said: Vec<&str> = nodes.map(|node| node.line.as_str()).collect();
    said.extend(answers.map(|choice| choice.text.as_str()));
    let words = &varif_core::mourning_words().words;
    said.extend(words.iter().map(|word| word.says.as_str()));
    let quest = include_str!("../../../data/quests/ythinyx-mountain.ron");
    said.push(quest);
    for line in said {
        let line = line.to_lowercase();
        for name in ["dane", "alynare", "mehania", "phionyx", "cold flame"] {
            assert!(!line.contains(name), "{line}");
        }
    }
}

/// Every talk is told when what it asks for comes about, and each way
/// through it comes to an end.
#[test]
fn every_talk_can_be_reached_and_ends() {
    let world = camp();
    for talk in world.talks().talks.clone() {
        let mut world = world.clone();
        for key in &talk.with {
            let person = who(&world, key);
            if !world.party_ids().contains(&person) {
                debug(&mut world, DebugCommand::JoinParty { person });
            }
        }
        let first = who(&world, &talk.with[0]);
        arrange(&mut world, &talk.when, first);
        assert!(world.talk_is_ready(&talk), "{}", talk.key);
        // Whatever fits as well or better is told first, on nights before.
        for _ in 0..world.talks().talks.len() {
            let command = match talk.manner {
                Manner::Sit => Command::SitWith { person: first },
                Manner::Listen => Command::ListenAtFire,
            };
            let choices = world.evening_page().unwrap().choices;
            assert!(choices.iter().any(|c| c.command == command), "{}", talk.key);
            if hear(&mut world, command) == talk.key {
                break;
            }
            talk_out(&mut world);
            world.evening_spent_at = None;
        }
        assert!(world.at_fireside(), "{} is never told", talk.key);
        let mut open = vec![world];
        while let Some(world) = open.pop() {
            assert!(world.npc_line().is_some());
            let options = world.dialogue_options(world.conversation.unwrap());
            assert!(!options.is_empty(), "{} stops short", talk.key);
            for line in 0..options.len() {
                let mut next = world.clone();
                next.apply(Command::Say { line }).unwrap();
                if next.conversation.is_some() {
                    open.push(next);
                }
            }
        }
    }
}

/// A setting holds once it comes about, and not before.
#[test]
fn a_talk_can_ask_for_the_camp_and_the_night() {
    let mut settings = vec![
        Setting::Leaguestone,
        Setting::Near("yhlgrym".to_string()),
        Setting::RoadTo("yhlgrym".to_string()),
        Setting::UnderRoof,
        Setting::Sky(SkyState::Fog),
        Setting::FullMoon,
        Setting::NoFire,
        Setting::FoodDays(Compare::AtMost(1)),
        Setting::Captive,
    ];
    settings.extend(Land::ALL.map(Setting::Land));
    settings.extend(Happening::ALL.map(Setting::Lately));
    let mut world = camp();
    world.weather_override = Some(SkyState::Clear);
    world.date.day_of_year = 1;
    let player = world.player_id().unwrap();
    for setting in settings {
        let mut world = world.clone();
        assert!(!setting.holds(&world), "{setting:?}");
        arrange(&mut world, &Condition::Camp(setting.clone()), player);
        assert!(setting.holds(&world), "{setting:?}");
    }
}

/// The companions speak in turn, each in their own name, and the evening is
/// gone.
#[test]
fn a_talk_has_more_than_one_speaker() {
    let mut world = camp();
    let with = ["donold", "maikah-umbryhelm", "donold"];
    let mut three = talk("three", Manner::Listen, &with, Condition::Always);
    three.with.pop();
    // A node that names nobody is the first one's.
    three.nodes[2].by = None;
    let pool = TalkPool { talks: vec![three] };
    assert_eq!(pool.problems(&world), Vec::<String>::new());
    world.set_talks(pool);
    let events = world.apply(Command::ListenAtFire).unwrap();
    let [donold, maikah] = [with[0], with[1]].map(|key| who(&world, key));
    assert!(
        matches!(&events[..], [Event::ConversationOpened { person, opening, .. }]
        if *person == donold && opening == "three 0")
    );
    assert!(world.at_fireside() && world.evening_is_spent());
    let mut replies = Vec::new();
    while world.conversation.is_some() {
        // A save in the middle of it goes on where it was.
        let save = GameSave::new(&world, None, &TerrainEdits::new());
        let loaded = GameSave::from_ron(&save.to_ron().unwrap()).unwrap().world;
        assert_eq!(loaded.conversation_node, world.conversation_node);
        assert_eq!(loaded.talks_told, world.talks_told);
        let events = world.apply(Command::Say { line: 0 }).unwrap();
        for event in &events {
            if let Event::Said { person, reply, .. } = event {
                replies.push((*person, reply.clone()));
            }
        }
        let speaker = replies.last().unwrap().0;
        assert!(world.conversation.is_none_or(|now| now == speaker));
    }
    let line = |person, text: &str| (person, text.to_string());
    let expected = [
        line(maikah, "three 1"),
        line(donold, "three 2"),
        line(donold, ""),
    ];
    assert_eq!(replies, expected);
    let refused = world.apply(Command::ListenAtFire);
    assert_eq!(refused, Err(CommandError::EveningSpent));
}

/// The one that asks for most is told, a pressing one before all, and none
/// twice. Then the evening is quiet.
#[test]
fn the_closest_fit_is_told_and_none_twice() {
    let mut world = camp();
    world.weather_override = Some(SkyState::Fog);
    let fog = || Condition::Camp(Setting::Sky(SkyState::Fog));
    let road = || Condition::Camp(Setting::RoadTo("falls".to_string()));
    let storm = Condition::Camp(Setting::Sky(SkyState::Storm));
    let listen = |key, when| talk(key, Manner::Listen, &["donold"], when);
    let pressing = Talk {
        pressing: true,
        ..listen("pressing", Condition::Always)
    };
    let with_both = ["donold", "maikah-umbryhelm"];
    let talks = vec![
        listen("any", Condition::Always),
        listen("storm", Condition::All(vec![storm.clone(), fog(), road()])),
        listen("both", Condition::All(vec![fog(), road()])),
        listen("fog-or-storm", Condition::Any(vec![storm, fog()])),
        pressing,
        talk(
            "pair",
            Manner::Listen,
            &with_both,
            Condition::All(vec![fog(), road()]),
        ),
        talk("sit", Manner::Sit, &["donold"], Condition::Always),
    ];
    world.set_talks(TalkPool { talks });
    for expected in ["pressing", "pair", "both", "fog-or-storm", "any"] {
        assert_eq!(hear(&mut world, Command::ListenAtFire), expected);
        talk_out(&mut world);
        world.evening_spent_at = None;
    }
    assert!(!told(&world).contains(&"storm"));
    let refused = world.apply(Command::ListenAtFire);
    assert_eq!(refused, Err(CommandError::NothingNew));
    assert!(!world.evening_is_spent());
    let (donold, maikah) = (who(&world, "donold"), who(&world, "maikah-umbryhelm"));
    assert_eq!(world.who_would_talk(), [donold]);
    let refused = world.apply(Command::SitWith { person: maikah });
    assert_eq!(refused, Err(CommandError::NothingNew));
    assert_eq!(hear(&mut world, Command::SitWith { person: donold }), "sit");
    // Leaving in the middle is still having heard it.
    world.apply(Command::EndConversation).unwrap();
    world.evening_spent_at = None;
    let page = world.evening_page().unwrap();
    assert!(page
        .lines
        .iter()
        .any(|line| line.contains("Nobody has anything new")));
    debug(&mut world, DebugCommand::ForgetTalks);
    assert!(world.has_fireside_talk());
}

/// Which of two that fit as well is told goes by the seed and the day, and
/// does not change in the course of an evening.
#[test]
fn a_tie_goes_by_the_seed() {
    let mut world = camp();
    let listen = |key| talk(key, Manner::Listen, &["donold"], Condition::Always);
    let talks = ["one", "two", "three"].map(listen).to_vec();
    world.set_talks(TalkPool { talks });
    let first = |world: &World| hear(&mut world.clone(), Command::ListenAtFire);
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..40 {
        world.game_seed = Some(seed);
        assert_eq!(first(&world), first(&world));
        world.hour = 23;
        let late = first(&world);
        world.hour = 18;
        assert_eq!(first(&world), late);
        seen.insert(late);
    }
    assert_eq!(seen.len(), 3);
}

/// Nobody is waited for who is not there: one who stayed behind, or whom the
/// player cannot understand.
#[test]
fn a_talk_needs_everyone_it_names() {
    let mut world = camp();
    let pair = ["donold", "maikah-umbryhelm"];
    let pair = talk("pair", Manner::Listen, &pair, Condition::Always);
    world.set_talks(TalkPool {
        talks: vec![pair.clone()],
    });
    assert!(world.has_fireside_talk());
    let maikah = who(&world, "maikah-umbryhelm");
    let mut gone = world.clone();
    debug(&mut gone, DebugCommand::LeaveParty { person: maikah });
    assert!(!gone.has_fireside_talk());
    let forced = DebugCommand::OpenTalk {
        talk: "pair".to_string(),
    };
    assert!(gone.apply(Command::Debug(forced)).is_err());
    world
        .apply(Command::Kill {
            person: maikah,
            by: None,
        })
        .unwrap();
    // What is told instead is about him.
    assert!(!world.talk_is_ready(&pair));
    assert_eq!(world.mourned_tonight(), Some(maikah));
    assert!(Setting::Lately(Happening::Death).holds(&world));
}

/// What happens to the company is talked of for a few days.
#[test]
fn news_grows_old() {
    let mut world = camp();
    let maikah = who(&world, "maikah-umbryhelm");
    debug(&mut world, DebugCommand::LeaveParty { person: maikah });
    let joined = Setting::Lately(Happening::Joined);
    assert!(!joined.holds(&world));
    debug(&mut world, DebugCommand::JoinParty { person: maikah });
    let minutes = LATELY_DAYS * MINUTES_PER_DAY;
    debug(&mut world, DebugCommand::AdvanceMinutes { minutes });
    assert!(joined.holds(&world));
    debug(&mut world, DebugCommand::AdvanceMinutes { minutes: 1 });
    assert!(!joined.holds(&world));
}

/// A rough halt has no evening, and an inn has.
#[test]
fn an_inn_has_talks_and_a_rough_halt_none() {
    let mut world = camp();
    arrange_camp(&mut world, &Setting::UnderRoof);
    let page = world.evening_page().unwrap();
    let sits = |c: &Command| matches!(c, Command::SitWith { .. });
    assert!(page.choices.iter().any(|c| sits(&c.command)));
    let jobs = |c: &Command| matches!(c, Command::SetJob { .. });
    assert!(!page.choices.iter().any(|c| jobs(&c.command)));
    let mut world = camp();
    world.rough_halt = true;
    let refused = world.apply(Command::ListenAtFire);
    assert_eq!(refused, Err(CommandError::NoEvening));
}

/// Each mistake a talk can hold is told of.
#[test]
fn mistakes_in_a_talk_are_found() {
    let world = camp();
    let sound = || talk("sound", Manner::Sit, &["donold"], Condition::Always);
    type Spoil = fn(&mut Talk);
    let mistakes: [(&str, Spoil); 9] = [
        ("needs nobody", |t| t.with.clear()),
        ("who is not there", |t| t.with.push("nobody".into())),
        ("does not need them", |t| {
            t.nodes[0].by = Some("haskel".into())
        }),
        ("says nothing", |t| t.nodes[0].line.clear()),
        ("has no answer", |t| t.nodes[0].choices.clear()),
        ("out of the talk", |t| {
            t.nodes[0].choices[0].next = Some("<back>".into())
        }),
        ("there is no place", |t| {
            t.when = Condition::Camp(Setting::Near("nowhere".into()))
        }),
        ("never comes to", |t| {
            let mut lost = t.nodes[0].clone();
            lost.key = "lost".into();
            t.nodes.push(lost);
        }),
        ("not sound", |t| t.nodes.clear()),
    ];
    for (says, spoil) in mistakes {
        let mut talk = sound();
        spoil(&mut talk);
        let problems = TalkPool { talks: vec![talk] }.problems(&world);
        assert!(
            problems.iter().any(|p| p.contains(says)),
            "{says}: {problems:?}"
        );
    }
    let wrong = TalkPool::parse(&[("other", "(key: \"one\", manner: Sit, with: [], nodes: [])")]);
    assert!(wrong.unwrap_err().contains("must be named"));
}
