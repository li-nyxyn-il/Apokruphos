//! Faction heads at runtime: set by command, saved, and read by dialogue.

use varif_core::{
    factions_file_text, load_world_with, Command, CommandError, Condition, DialogueTree, Entry,
    Event, FactionId, FactionsFile, Node, PersonId, TreeProblem, World,
};

mod common;
const MAIN: &str = common::FIRST_LEG;
const FACTIONS: &str = include_str!("../../../data/factions.ron");

fn person(world: &World, key: &str) -> PersonId {
    let index = world.people.iter().position(|p| p.key == key).unwrap();
    PersonId(index as u32)
}

fn world() -> World {
    load_world_with(MAIN, Some(FACTIONS), &common::people()).unwrap()
}

#[test]
fn a_head_can_be_set_cleared_and_saved() {
    let mut world = world();
    let audsen = FactionId::AUDSEN;
    let donold = person(&world, "donold");
    let events = world
        .apply(Command::SetFactionHead {
            faction: audsen.clone(),
            person: Some(donold),
        })
        .unwrap();
    assert_eq!(
        events,
        [Event::FactionHeadChanged {
            faction: audsen.clone(),
            head: Some(donold)
        }]
    );
    assert_eq!(world.head_of(&audsen), Some(donold));
    let loaded = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(loaded.head_of(&audsen), Some(donold));
    let events = world
        .apply(Command::SetFactionHead {
            faction: audsen.clone(),
            person: None,
        })
        .unwrap();
    assert_eq!(
        events,
        [Event::FactionHeadChanged {
            faction: audsen.clone(),
            head: None
        }]
    );
    assert_eq!(world.head_of(&audsen), None);
}

#[test]
fn a_head_must_be_a_member_of_a_known_faction() {
    let mut world = world();
    let hest = person(&world, "hest"); // Ecumenci, so not Audsen
    let donold = person(&world, "donold");
    let before = world.heads.clone();

    assert_eq!(
        world.apply(Command::SetFactionHead {
            faction: FactionId::AUDSEN,
            person: Some(hest)
        }),
        Err(CommandError::NotAMember {
            faction: FactionId::AUDSEN,
            person: hest
        })
    );
    assert_eq!(
        world.apply(Command::SetFactionHead {
            faction: FactionId::new("nobody"),
            person: Some(donold)
        }),
        Err(CommandError::UnknownFaction(FactionId::new("nobody")))
    );
    assert_eq!(
        world.apply(Command::SetFactionHead {
            faction: FactionId::AUDSEN,
            person: Some(PersonId(9999))
        }),
        Err(CommandError::UnknownPerson(PersonId(9999)))
    );
    assert_eq!(
        world.apply(Command::SetFactionHead {
            faction: FactionId::new("nobody"),
            person: None
        }),
        Err(CommandError::UnknownFaction(FactionId::new("nobody")))
    );
    assert_eq!(world.heads, before);
}

fn boss_tree() -> DialogueTree {
    DialogueTree {
        entries: vec![Entry {
            when: Condition::IsFactionHead(FactionId::AUDSEN),
            node: "boss".to_string(),
        }],
        nodes: vec![Node {
            key: "boss".to_string(),
            line: "I lead here.".to_string(),
            sprite: None,
            choices: vec![],
            hub: false,
            by: None,
        }],
    }
}

#[test]
fn is_faction_head_holds_only_for_the_live_head() {
    let mut world = world();
    let donold = person(&world, "donold");
    let hest = person(&world, "hest");
    world.people[donold.index()].tree = Some(boss_tree());

    assert!(!Condition::IsFactionHead(FactionId::AUDSEN).holds(&world, donold));
    assert_eq!(
        world.apply(Command::Interact { person: donold }),
        Err(CommandError::NothingToSay)
    );

    world
        .apply(Command::SetFactionHead {
            faction: FactionId::AUDSEN,
            person: Some(donold),
        })
        .unwrap();
    assert!(Condition::IsFactionHead(FactionId::AUDSEN).holds(&world, donold));
    assert!(!Condition::IsFactionHead(FactionId::AUDSEN).holds(&world, hest));
    assert!(!Condition::IsFactionHead(FactionId::new("nobody")).holds(&world, donold));
    let events = world.apply(Command::Interact { person: donold }).unwrap();
    assert_eq!(world.npc_line().as_deref(), Some("I lead here."));
    assert!(!events.is_empty());
}

#[test]
fn check_tree_refuses_an_unknown_faction_in_is_faction_head() {
    let mut tree = boss_tree();
    tree.entries[0].when = Condition::IsFactionHead(FactionId::new("nobody"));
    assert_eq!(
        varif_core::check_tree(&tree, &[], &[], &[FactionId::AUDSEN]),
        Err(TreeProblem::UnknownFaction("nobody".to_string()))
    );
    assert_eq!(
        varif_core::check_tree(&boss_tree(), &[], &[], &[FactionId::AUDSEN]),
        Ok(())
    );
}

#[test]
fn a_head_in_the_factions_file_is_live_on_load() {
    let mut file: FactionsFile = ron::from_str(FACTIONS).unwrap();
    file.factions
        .iter_mut()
        .find(|f| f.key == "line-audsen")
        .unwrap()
        .head = Some("donold".to_string());
    let world = load_world_with(MAIN, Some(&factions_file_text(&file)), &common::people()).unwrap();
    let donold = person(&world, "donold");
    assert_eq!(world.head_of(&FactionId::AUDSEN), Some(donold));
}
