//! Anyone can die (Death and Capture, S2): everyone but Felydian, at any
//! time, and the game goes on. The sweeps kill every person in the real
//! data in turn, at the start and at every stage of every quest.

use varif_core::{
    combat::{ActorKey, Fate},
    load_world_with_quests, quest_problems, quest_warnings, read_quests_dir, stand_before, Command,
    CommandError, CrimeStatus, DebugCommand, Event, FactionId, GameMinutes, GameSave, Outcome,
    PersonId, RoleId, TerrainEdits, World,
};

mod common;

const SEAL: &str = "sthepenhall-tharra-seal";
const SALT: &str = "sthepenhall-salt-suspicion";
const MANIFESTS: &str = "sthepenhall-barge-manifests";

fn world() -> World {
    let factions = include_str!("../../../data/factions.ron");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/quests");
    let quests = read_quests_dir(&dir).unwrap();
    let mut world = load_world_with_quests(
        common::FIRST_LEG,
        Some(factions),
        &common::people(),
        &quests,
    )
    .unwrap();
    common::without_encounters(&mut world);
    world
}

fn person(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).expect("the person should exist")
}

fn kill(world: &mut World, key: &str, by_player: bool) -> Vec<Event> {
    let by = by_player.then(|| world.player_id().unwrap());
    let person = person(world, key);
    world.apply(Command::Kill { person, by }).unwrap()
}

fn wait_days(world: &mut World, days: u32) -> Vec<Event> {
    (0..days)
        .flat_map(|_| world.apply(Command::Wait { hours: 24 }).unwrap())
        .collect()
}

fn to_stage(world: &World, quest: &str, stage: &str) -> World {
    let mut world = world.clone();
    let (quest, stage) = (quest.to_string(), stage.to_string());
    world
        .apply(Command::SetQuestStage { quest, stage })
        .unwrap();
    world
}

/// Everyone who can be killed: all but the player and Felydian.
fn mortals(world: &World) -> Vec<PersonId> {
    (0..world.people.len() as u32)
        .map(PersonId)
        .filter(|id| Some(*id) != world.player_id() && !world.is_essential(*id))
        .collect()
}

fn no_quest_waits_for_the_dead(world: &World, after: &str) {
    for quest in &world.quests {
        assert_eq!(
            world.lost_to(&quest.key),
            None,
            "{} after {after}",
            quest.key
        );
    }
}

/// The party can still talk, travel, camp and sleep.
fn the_game_goes_on(world: &mut World, after: &str) {
    let ok = |world: &mut World, command: Command| {
        let said = format!("{command:?}");
        world
            .apply(command)
            .unwrap_or_else(|e| panic!("{said} after {after}: {e}"))
    };
    let someone = ["pell", "haskel"]
        .map(|key| person(world, key))
        .into_iter()
        .find(|id| !world.person(*id).unwrap().dead)
        .expect("one of the two is alive");
    stand_before(world, someone);
    ok(world, Command::Interact { person: someone });
    if world.fight.is_some() {
        // Whoever served the dead turns on their killer rather than talk.
        ok(world, Command::AutoResolve);
        while let Some(active) = &world.fight {
            let fighter = *active.fates_due.iter().next().expect("only fates are left");
            let fate = Fate::Leave;
            ok(world, Command::ChooseFate { fighter, fate });
        }
    } else {
        ok(world, Command::EndConversation);
    }
    let to = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(1);
    ok(world, Command::Travel { to, time });
    ok(world, Command::MakeCamp);
    // Whoever thinks it shameful says so first.
    if world.who_asks().is_some() {
        let answer = varif_core::Answer::LetGo;
        ok(world, Command::AnswerCompanion(answer));
    }
    ok(world, Command::Rest);
    no_quest_waits_for_the_dead(world, after);
}

fn kill_everyone_in_turn(world: &World, at: &str) {
    for id in mortals(world) {
        for by in [None, world.player_id()] {
            let murder = if by.is_some() { "is murdered" } else { "dies" };
            let after = format!("{} {murder} {at}", world.person(id).unwrap().key);
            let mut world = world.clone();
            world.apply(Command::Kill { person: id, by }).unwrap();
            no_quest_waits_for_the_dead(&world, &after);
            assert!(!world.party().any(|p| p.dead), "{after}");
            the_game_goes_on(&mut world, &after);
        }
    }
}

#[test]
fn everyone_can_die_on_the_first_day() {
    kill_everyone_in_turn(&world(), "on a new game");
}

/// Every stage of every quest, one quest to a test so that they run side by
/// side.
fn sweep(quest: &str) {
    let world = world();
    for stage in &world.quest(quest).unwrap().stages {
        let there = to_stage(&world, quest, &stage.key);
        kill_everyone_in_turn(&there, &format!("at {quest}/{}", stage.key));
    }
}

#[test]
fn everyone_can_die_during_the_manifests() {
    sweep(MANIFESTS);
}

#[test]
fn everyone_can_die_during_the_salt() {
    sweep(SALT);
}

#[test]
fn everyone_can_die_during_the_seal() {
    sweep(SEAL);
}

#[test]
fn everyone_can_die_during_the_augury() {
    sweep("sthepenhall-first-augury");
}

#[test]
fn everyone_can_die_during_the_initiation() {
    sweep("yhlgrym-initiation");
}

#[test]
fn everyone_can_die_during_the_letter() {
    sweep("jhonnohj-letter");
}

#[test]
fn everyone_can_die_during_the_mountain() {
    sweep("ythinyx-mountain");
}

#[test]
fn everyone_can_die_during_the_kinds() {
    sweep("maikah-kinds");
}

#[test]
fn everyone_can_die_during_the_tally() {
    sweep("lukrun-tally");
}

#[test]
fn everyone_can_die_during_the_list() {
    sweep("bleyk-list");
}

#[test]
fn everyone_can_die_during_the_two_fires() {
    sweep("two-fires");
}

/// Whoever a fireside talk needs can die before it is told, and it is then
/// not told. Nobody can be killed in the middle of one.
#[test]
fn everyone_in_a_talk_can_die() {
    let mut world = world();
    let to = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(1);
    world.apply(Command::Travel { to, time }).unwrap();
    for talk in world.talks().talks.clone() {
        let mut world = world.clone();
        let debug = |world: &mut World, command| world.apply(Command::Debug(command)).unwrap();
        for key in &talk.with {
            let person = person(&world, key);
            if !world.person(person).unwrap().in_party {
                debug(&mut world, DebugCommand::JoinParty { person });
            }
        }
        let open = DebugCommand::OpenTalk {
            talk: talk.key.clone(),
        };
        for key in &talk.with {
            for by_player in [false, true] {
                let after = format!("{key} dies before {}", talk.key);
                let mut before = world.clone();
                kill(&mut before, key, by_player);
                assert!(!before.talk_is_ready(&talk), "{after}");
                assert!(
                    before.apply(Command::Debug(open.clone())).is_err(),
                    "{after}"
                );
                the_game_goes_on(&mut before, &after);
            }
        }
    }
}

/// The sweeps above are every quest there is.
#[test]
fn every_quest_is_swept() {
    let keys: Vec<String> = world().quests.iter().map(|q| q.key.clone()).collect();
    assert_eq!(
        keys,
        [
            "bleyk-list",
            "jhonnohj-letter",
            "lukrun-tally",
            "maikah-kinds",
            MANIFESTS,
            "sthepenhall-first-augury",
            SALT,
            SEAL,
            "two-fires",
            "yhlgrym-initiation",
            "ythinyx-mountain"
        ],
        "add a sweep for the new quest"
    );
}

/// Nothing is left of the dead in a save, whoever they were, and ten days on
/// nobody dead holds an office.
#[test]
fn a_world_with_everyone_dead_saves_loads_and_goes_on() {
    let mut world = world();
    for id in mortals(&world) {
        world
            .apply(Command::Kill {
                person: id,
                by: None,
            })
            .unwrap();
    }
    let text = GameSave::new(&world, None, &TerrainEdits::new())
        .to_ron()
        .unwrap();
    assert!(GameSave::from_ron(&text).unwrap().world == world);
    wait_days(&mut world, 11);
    let dead = |id: &PersonId| world.person(*id).unwrap().dead;
    assert!(!world.heads.values().any(dead));
    let mut holders = world
        .role_holders
        .values()
        .flat_map(|r| r.values().flatten());
    assert!(!holders.any(dead));
    no_quest_waits_for_the_dead(&world, "everyone died");
}

/// The whole starting party but the Pylgrym.
#[test]
fn the_pylgrym_goes_on_alone() {
    let mut world = world();
    let companions: Vec<PersonId> = mortals(&world)
        .into_iter()
        .filter(|id| world.person(*id).unwrap().in_party)
        .collect();
    assert!(!companions.is_empty());
    for person in companions {
        world.apply(Command::Kill { person, by: None }).unwrap();
    }
    assert_eq!(world.party().count(), 1);
    the_game_goes_on(&mut world, "the party died");
}

#[test]
fn felydian_cannot_be_killed_until_the_story_lets_him() {
    let mut world = world();
    let felydian = person(&world, "felydian-reilgyn");
    assert_eq!(world.essential.len(), 1);
    let kill = Command::Kill {
        person: felydian,
        by: None,
    };
    let before = world.clone();
    let refused = world.apply(kill.clone()).unwrap_err();
    assert_eq!(refused, CommandError::Essential(felydian));
    assert_eq!(refused.to_string(), "Not here, and not by you.");
    assert!(world == before);
    let on = false;
    world
        .apply(Command::Debug(DebugCommand::SetEssential {
            person: felydian,
            on,
        }))
        .unwrap();
    world.apply(kill).unwrap();
    assert!(world.person(felydian).unwrap().dead);
}

/// Beaten in a fight he can be robbed, captured or left, but not killed.
#[test]
fn felydian_beaten_in_a_fight_lives() {
    let mut world = world();
    let felydian = person(&world, "felydian-reilgyn");
    let place = world.people[felydian.index()].at;
    world
        .apply(Command::Debug(DebugCommand::Teleport { place, site: None }))
        .unwrap();
    // PLACEHOLDER strength: one blow settles it.
    let sheet = world.people[felydian.index()].sheet.as_mut().unwrap();
    sheet.health = 1;
    stand_before(&mut world, felydian);
    world
        .apply(Command::BeginFight { person: felydian })
        .unwrap();
    world.apply(Command::AutoResolve).unwrap();
    let due = world
        .fight
        .as_ref()
        .expect("a fate is due")
        .fates_due
        .clone();
    let fighter: ActorKey = *due.iter().next().expect("a fate is due");
    let refused = world.apply(Command::ChooseFate {
        fighter,
        fate: Fate::Kill,
    });
    assert_eq!(refused, Err(CommandError::Essential(felydian)));
    world
        .apply(Command::ChooseFate {
            fighter,
            fate: Fate::Leave,
        })
        .unwrap();
    assert!(!world.person(felydian).unwrap().dead);
}

/// A save from before the mark was kept protects him.
#[test]
fn an_old_save_protects_felydian() {
    let world = world();
    let text = world.to_ron().unwrap();
    let start = text.find("essential: [").expect("it is saved");
    let end = start + text[start..].find("],").unwrap() + 2;
    let old = format!("{}{}", &text[..start], &text[end..]);
    let loaded = World::from_ron(&old).unwrap();
    assert!(loaded.is_essential(person(&loaded, "felydian-reilgyn")));
}

/// Tharra's Seal cannot be won for a dead Donold, and the journal says so.
#[test]
fn donolds_death_closes_his_quest() {
    let mut world = to_stage(&world(), SEAL, "asked");
    let events = kill(&mut world, "donold", false);
    let state = world.quest_state(SEAL).unwrap();
    assert_eq!(state.outcome, Some(Outcome::Failed));
    assert!(events.iter().any(|e| matches!(
        e,
        Event::QuestEnded { quest, reason: Some(reason), .. }
            if quest == SEAL && reason == "Donold Audsen is dead"
    )));
    let lines: Vec<&str> = world.journal.iter().map(|e| e.text.as_str()).collect();
    assert!(lines.contains(&"Donold Audsen is dead."), "{lines:?}");
    let deed = |e: &Event| matches!(e, Event::DeedDone { .. });
    assert!(!events.iter().any(deed), "a death is no deed: {events:?}");
    assert!(
        lines.contains(&"Donold Audsen is dead, and Tharra's Seal ends there."),
        "{lines:?}"
    );
}

/// A quest the player never heard of closes without a word about it.
#[test]
fn an_unseen_quest_closes_in_silence() {
    let mut world = world();
    kill(&mut world, "pell", false);
    assert!(world.quest_state(SALT).unwrap().is_over());
    assert!(!world.journal.iter().any(|e| e.text.contains("Salt")));
}

/// Someone the stage can do without does not close it.
#[test]
fn a_quest_goes_on_without_those_it_can_spare() {
    let mut world = to_stage(&world(), SALT, "heard");
    kill(&mut world, "pell", false);
    assert!(world.quest_running(SALT));
    kill(&mut world, "ishvael", false);
    assert!(!world.quest_running(SALT));
}

/// A quest with its own way on from a death takes it.
#[test]
fn a_quest_takes_its_own_exit_for_a_death() {
    let mut world = to_stage(&world(), MANIFESTS, "reported");
    kill(&mut world, "haskel", false);
    let state = world.quest_state(MANIFESTS).unwrap();
    assert_eq!(state.stage, "ashore");
    assert_eq!(state.outcome, Some(Outcome::Succeeded));
}

/// The checks catch a stage that leaves somebody out, one that names
/// somebody twice, and one that everyone it can spare could strand.
#[test]
fn the_checks_know_who_a_stage_leaves_out() {
    let world = world();
    let mut quest = world.quest(SALT).unwrap().clone();
    assert_eq!(quest_warnings(&world, &quest), Vec::<String>::new());
    let heard = quest.stages.iter_mut().find(|s| s.key == "heard").unwrap();
    heard.needs.clear();
    let warnings = quest_warnings(&world, &quest);
    assert!(warnings[0].contains("ishvael"), "{warnings:?}");

    let heard = quest.stages.iter_mut().find(|s| s.key == "heard").unwrap();
    heard.without.push("ishvael".into());
    let warnings = quest_warnings(&world, &quest);
    assert!(warnings[0].contains("no way out"), "{warnings:?}");

    let heard = quest.stages.iter_mut().find(|s| s.key == "heard").unwrap();
    heard.needs = vec!["ishvael".into(), "nobody".into()];
    let problems = quest_problems(&world, &quest, &world.quests);
    assert!(problems.iter().any(|p| p.contains("twice")), "{problems:?}");
    assert!(
        problems.iter().any(|p| p.contains("nobody")),
        "{problems:?}"
    );
}

#[test]
fn an_heir_follows_after_ten_days() {
    let mut world = world();
    let line = FactionId::AUDSEN;
    let (old, heir) = (
        world.head_of(&line).unwrap(),
        person(&world, "havil-audsen-192"),
    );
    let friendly = world.standing(heir).unwrap().friendliness;
    let key = world.person(old).unwrap().key.clone();
    kill(&mut world, &key, true);
    wait_days(&mut world, 9);
    assert_eq!(world.head_of(&line), Some(old));
    let events = wait_days(&mut world, 1);
    assert_eq!(world.head_of(&line), Some(heir));
    assert!(events.contains(&Event::FactionHeadChanged {
        faction: line.clone(),
        head: Some(heir)
    }));
    assert!(world.holders(&line, &RoleId::new("heir")).is_empty());
    // They start with the grievance the player earned.
    assert!(world.own_grievance(&line, &FactionId::PLAYER) > 0);
    assert!(world.standing(heir).unwrap().friendliness < friendly);
}

#[test]
fn a_seat_with_no_living_heir_stands_empty() {
    let mut world = world();
    let line = FactionId::AUDSEN;
    let old = world.head_of(&line).unwrap();
    let key = world.person(old).unwrap().key.clone();
    kill(&mut world, "havil-audsen-192", false);
    kill(&mut world, &key, false);
    wait_days(&mut world, 10);
    assert_eq!(world.head_of(&line), None);
}

/// The Audsens record a murder when the player killed Donold, and something
/// smaller when he only died in the player's company.
#[test]
fn the_audsens_want_an_answer_for_donold() {
    let grievance = |by_player: bool| {
        let mut world = world();
        kill(&mut world, "donold", by_player);
        assert!(world.crimes.iter().all(|c| c.status == CrimeStatus::Open));
        let kinds: Vec<(String, FactionId)> = world
            .crimes
            .iter()
            .map(|c| (c.kind.clone(), c.faction.clone()))
            .collect();
        let felt = world.own_grievance(&FactionId::AUDSEN, &FactionId::PLAYER);
        (kinds, felt)
    };
    let (murder, much) = grievance(true);
    let (lost, less) = grievance(false);
    assert!(murder.contains(&("murder".into(), FactionId::AUDSEN)));
    assert_eq!(lost, [("lost".to_string(), FactionId::AUDSEN)]);
    assert!(0 < less && less < much, "{less} {much}");
}

/// Someone who dies outside the party is nobody's lost companion.
#[test]
fn a_strangers_death_is_not_held_against_the_player() {
    let mut world = world();
    kill(&mut world, "pell", false);
    assert!(world.crimes.is_empty());
}

/// Nobody goes on talking to the dead.
#[test]
fn a_dead_merchants_stall_closes() {
    let mut world = world();
    let ishvael = person(&world, "ishvael");
    kill(&mut world, "ishvael", false);
    assert!(world.trade_view(ishvael).is_err());
    assert!(!world.nearby_npcs().contains(&ishvael));
}
