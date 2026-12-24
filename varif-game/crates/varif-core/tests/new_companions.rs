//! Ythinyx, Bleyk, Jhonnohj and Lukrun as companions, and asking someone
//! along in a talk (plan track T10).

mod common;

use std::collections::BTreeSet;

use varif_core::cares::Done;
use varif_core::staying::Left;
use varif_core::{
    load_world_with, Act, Cause, Command, DebugCommand, Event, FactionId, GameSave, Item, ItemType,
    PersonId, Reason, Role, TerrainEdits, World,
};

const FACTIONS: &str = include_str!("../../../data/factions.ron");
const NEW: [&str; 4] = ["ythinyx", "bleyk", "jhonnohj", "lukrun"];

fn world() -> World {
    let mut world = load_world_with(common::FIRST_LEG, Some(FACTIONS), &common::people()).unwrap();
    common::without_encounters(&mut world);
    world
}

fn debug(world: &mut World, command: DebugCommand) -> Vec<Event> {
    world.apply(Command::Debug(command)).unwrap()
}

/// The party goes to where `key` waits, and speaks to them.
fn meet(world: &mut World, key: &str) -> PersonId {
    let id = world.person_by_key(key).unwrap();
    world.hour = 12;
    let (place, site) = (world.people[id.index()].at, world.people[id.index()].site);
    debug(world, DebugCommand::Teleport { place, site });
    if let Some(cell) = world.npc_cell(id) {
        debug(world, DebugCommand::TeleportCell { cell });
    }
    world.apply(Command::Interact { person: id }).unwrap();
    id
}

fn find(world: &World, id: PersonId, words: &str) -> Option<usize> {
    let options = world.dialogue_options(id);
    options
        .iter()
        .position(|option| option.text.contains(words))
}

fn say(world: &mut World, id: PersonId, words: &str) -> Vec<Event> {
    let said = find(world, id, words);
    let choice = said.unwrap_or_else(|| {
        panic!("no {words:?} in {:?}", world.dialogue_options(id));
    });
    world.apply(Command::Say { line: choice }).unwrap()
}

fn leave(world: &mut World) {
    if world.conversation.is_some() {
        world.apply(Command::EndConversation).unwrap();
    }
}

fn regard(world: &World, id: PersonId) -> u32 {
    let sheet = world.person(id).unwrap().sheet.as_ref().unwrap();
    sheet.role.attitude().unwrap()
}

fn ecumenci(world: &World) -> u32 {
    world.base_hostility_toward(&FactionId::ECUMENCI, &FactionId::PLAYER)
}

fn sleep(world: &mut World) -> Vec<Event> {
    debug(world, DebugCommand::Provision { days: 9 });
    // Enough for the inn.
    let person = world.player_id().unwrap();
    let item = Item::supply(ItemType::Copper, 50);
    debug(world, DebugCommand::GiveItem { person, item });
    let site = world.place(world.party_at).unwrap().find_site("inn");
    let place = world.party_at;
    debug(world, DebugCommand::Teleport { place, site });
    world.apply(Command::Sleep).unwrap()
}

#[test]
fn each_can_be_asked_along_in_a_talk_and_no_longer_once_they_have_come() {
    for key in NEW {
        let mut world = world();
        let id = meet(&mut world, key);
        say(&mut world, id, "Travel with me.");
        assert!(world.person(id).unwrap().in_party, "{key}");
        leave(&mut world);
        world.apply(Command::Interact { person: id }).unwrap();
        assert_eq!(find(&world, id, "Travel with me."), None, "{key}");
    }
    // Donold cannot be asked, and Maikah has words of his own for it.
    let mut world = world();
    let maikah = meet(&mut world, "maikah-umbryhelm");
    assert_eq!(find(&world, maikah, "Travel with me."), None);
}

#[test]
fn nobody_unfriendly_comes_and_nobody_who_left_is_asked_again() {
    let mut world = world();
    let id = meet(&mut world, "bleyk");
    let asked = |world: &World| find(world, id, "Travel with me.").is_some();
    let think = |world: &mut World, index| {
        world.people[id.index()].sheet.as_mut().unwrap().role = Role::Npc {
            follower: false,
            attitude: index,
        };
    };
    assert!(asked(&world));
    think(&mut world, 20);
    assert!(!asked(&world));
    think(&mut world, 50);
    world.people[id.index()].left = Some(Left {
        cause: Cause::Quiet,
        on: world.date,
        owed: 0,
        asked: false,
    });
    assert!(!asked(&world));
}

#[test]
fn every_line_of_their_trees_is_said_somewhere() {
    let world = world();
    for key in NEW {
        let id = world.person_by_key(key).unwrap();
        let Some(tree) = &world.person(id).unwrap().tree else {
            continue;
        };
        let mut seen: BTreeSet<&str> = tree.entries.iter().map(|e| e.node.as_str()).collect();
        let mut next: Vec<&str> = seen.iter().copied().collect();
        while let Some(at) = next.pop() {
            let node = tree.node(at).unwrap();
            let ends = node.choices.iter().any(|choice| choice.next.is_none());
            let on = node
                .choices
                .iter()
                .filter_map(|choice| choice.next.as_deref());
            let on: Vec<&str> = on.collect();
            assert!(ends || !on.is_empty(), "{key}: {at} goes nowhere");
            next.extend(on.into_iter().filter(|key| seen.insert(key)));
        }
        assert_eq!(seen.len(), tree.nodes.len(), "{key}");
    }
}

#[test]
fn ythinyx_gives_no_other_name() {
    let world = world();
    let id = world.person_by_key("ythinyx").unwrap();
    let her = world.person(id).unwrap();
    assert_eq!(her.name, "Ythinyx");
    let sheet = her.sheet.as_ref().unwrap();
    assert_ne!(sheet.primary, FactionId::new("line-dane"));
    // Nothing the player can read of her says it.
    let mut read = format!("{} {} {:?}", her.title, sheet.background, her.tree);
    read.make_ascii_lowercase();
    for word in ["dane", "alynare", "mehania", "phionyx", "cold flame"] {
        assert!(!read.contains(word), "{word}");
    }
}

#[test]
fn ythinyx_minds_what_she_is_asked() {
    let mut world = world();
    let id = meet(&mut world, "ythinyx");
    say(&mut world, id, "Travel with me.");
    leave(&mut world);
    let before = regard(&world, id);
    world.apply(Command::Interact { person: id }).unwrap();
    say(&mut world, id, "before Yhlgrym");
    assert_eq!(regard(&world, id), before - 5);
    leave(&mut world);
    world.apply(Command::Interact { person: id }).unwrap();
    let events = say(&mut world, id, "I won't ask");
    let done = Done {
        act: Act::LeftItUnasked,
        to: Some(id),
    };
    assert!(events.contains(&Event::ActShown { done }));
    assert_eq!(regard(&world, id), before);
}

#[test]
fn bleyk_costs_the_player_with_the_ecumenci_and_only_once() {
    let mut world = world();
    let before = ecumenci(&world);
    let id = meet(&mut world, "bleyk");
    let warned = find(&world, id, "The Ecumenci will think less of you.");
    assert_eq!(warned, find(&world, id, "Travel with me."));
    let events = say(&mut world, id, "Travel with me.");
    assert_eq!(ecumenci(&world), before - 15);
    assert!(events.contains(&Event::HostilityChanged {
        from: FactionId::ECUMENCI,
        toward: FactionId::PLAYER,
        index: before - 15,
    }));

    // Sending him away does not win it back, and he costs no more after.
    leave(&mut world);
    world.apply(Command::Interact { person: id }).unwrap();
    say(&mut world, id, "This is where we part.");
    say(&mut world, id, "Go, Bleyk.");
    assert!(!world.person(id).unwrap().in_party);
    assert_eq!(ecumenci(&world), before - 15);
    world.apply(Command::Interact { person: id }).unwrap();
    assert_eq!(find(&world, id, "will think less"), None);
    say(&mut world, id, "Travel with me.");
    assert_eq!(ecumenci(&world), before - 15);
}

#[test]
fn lukrun_forgets_the_day_and_not_what_he_thinks() {
    let mut world = world();
    let id = meet(&mut world, "lukrun");
    say(&mut world, id, "We haven't met.");
    leave(&mut world);
    world.apply(Command::Interact { person: id }).unwrap();
    say(&mut world, id, "Travel with me.");
    assert!(world.flags.contains("lukrun-today"));
    leave(&mut world);
    // There is no inn where he waits.
    let at = |world: &World, key| world.find_place(key).unwrap();
    let place = at(&world, "yhlgrym");
    debug(&mut world, DebugCommand::Teleport { place, site: None });
    world
        .apply(Command::SetAttitude {
            person: id,
            index: 70,
        })
        .unwrap();

    let events = sleep(&mut world);
    assert!(events.contains(&Event::Forgot { person: id }));
    assert!(!world.flags.contains("lukrun-today"));
    assert!(world.flags.contains("lukrun-met"));
    assert_eq!(regard(&world, id), 70);

    // Being patient with him pleases him, and he keeps it until he sleeps.
    world.apply(Command::Interact { person: id }).unwrap();
    say(&mut world, id, "I'll tell you who we are.");
    assert_eq!(regard(&world, id), 75);
    leave(&mut world);
    world.apply(Command::Interact { person: id }).unwrap();
    assert!(find(&world, id, "How are the furs?").is_some());
    leave(&mut world);
    sleep(&mut world);
    // With nothing to lose, nothing is said of it.
    let events = sleep(&mut world);
    assert!(!events.contains(&Event::Forgot { person: id }));

    // His one fur can be had of him by a lie, and it tells.
    world.apply(Command::Interact { person: id }).unwrap();
    say(&mut world, id, "You owe me a fur");
    assert_eq!(regard(&world, id), 65);
    leave(&mut world);
    sleep(&mut world);
    world.apply(Command::Interact { person: id }).unwrap();
    assert_eq!(find(&world, id, "You owe me a fur"), None);
}

#[test]
fn lukrun_forgets_a_stranger_by_the_next_day() {
    let mut world = world();
    let id = meet(&mut world, "lukrun");
    say(&mut world, id, "We haven't met.");
    leave(&mut world);
    world.apply(Command::Interact { person: id }).unwrap();
    assert!(find(&world, id, "Good day, Lukrun.").is_some());
    leave(&mut world);
    world.apply(Command::Wait { hours: 24 }).unwrap();
    assert!(!world.flags.contains("lukrun-today"));
    world.apply(Command::Interact { person: id }).unwrap();
    assert!(find(&world, id, "Take your time.").is_some());
}

#[test]
fn a_road_off_the_map_is_neither_reached_nor_left() {
    let mut world = world();
    let id = meet(&mut world, "jhonnohj");
    say(&mut world, id, "Travel with me.");
    leave(&mut world);
    let to = Some("Aldyngrad".to_string());
    let far = Reason::FarRoad { to };
    assert_eq!(world.person(id).unwrap().follows_for, Some(far));
    for key in ["atzhaim", "sthepenhall", "heedhaim"] {
        let place = world.find_place(key).unwrap();
        debug(&mut world, DebugCommand::Teleport { place, site: None });
        assert_eq!(world.why_leave(id), None, "{key}");
    }
    let page = format!("{:?}", world.company_page());
    assert!(
        page.contains("Kraiark Jhonnohj, bound for Aldyngrad"),
        "{page}"
    );
}

#[test]
fn a_save_that_spells_him_jonnoj_still_loads() {
    let mut world = world();
    let id = meet(&mut world, "jhonnohj");
    say(&mut world, id, "Travel with me.");
    leave(&mut world);
    let old = |text: String| {
        let text = text.replace("\"jhonnohj\"", "\"jonnoj\"");
        let text = text.replace("Kraiark Jhonnohj", "Kraiark Jonnoj");
        assert!(text.contains("jonnoj") && !text.contains("honnohj"));
        text
    };
    let save = GameSave::new(&world, None, &TerrainEdits::default());
    let read = GameSave::from_ron(&old(save.to_ron().unwrap())).unwrap();
    assert_eq!(read.world, world);
    let bare = old(world.to_ron().unwrap());
    assert_eq!(World::from_ron(&bare).unwrap(), world);
    assert_eq!(GameSave::from_ron(&bare).unwrap().world, world);
}
