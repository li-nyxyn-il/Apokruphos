//! Loading dialogue trees and sprites from data, and checking them.

use varif_core::{
    check_tree, load_world, time_on_foot, unreachable_nodes, Command, Condition, DataError,
    DialogueTree, Entry, GameMinutes, Node, PersonId, TreeProblem, World,
};

mod common;
use common::FIRST_LEG;

/// First Leg with `extra` person fields added to Hest.
fn with_hest(extra: &str) -> String {
    let marker = "title: \"Gatewarden\",";
    assert_eq!(FIRST_LEG.matches(marker).count(), 1);
    FIRST_LEG.replacen(marker, &format!("{marker}\n{extra}"), 1)
}

fn bad_tree(extra: &str) -> TreeProblem {
    match load_world(&with_hest(extra)) {
        Err(DataError::BadTree { person, problem }) => {
            assert_eq!(person, "hest");
            problem
        }
        other => panic!("expected BadTree, got {other:?}"),
    }
}

/// A tree whose one node, "a", has the given choice text in RON.
fn tree_with(entries: &str, nodes: &str) -> String {
    format!("tree: Some((entries: [{entries}], nodes: [{nodes}])),")
}

const GOOD_ENTRY: &str = "(when: Always, node: \"a\")";

/// A tree with one choice that runs the given actions, in RON.
fn tree_with_actions(actions: &str) -> String {
    tree_with(
        GOOD_ENTRY,
        &format!("(key: \"a\", line: \"hi\", choices: [(text: \"x\", actions: [{actions}])])"),
    )
}

/// A good tree with sprites loads, and so do good actions of every kind.
#[test]
fn good_trees_and_sprites_load() {
    let extra = format!(
        "{}\nsprites: [(name: \"portrait\", path: \"p.png\")],",
        tree_with(
            GOOD_ENTRY,
            "(key: \"a\", line: \"hi\", sprite: Some(\"portrait\"), choices: [(text: \"ok\", when: PartyAtSite(\"gate\"), actions: [SetFlag(\"f\")], next: None)])"
        )
    );
    let world = load_world(&with_hest(&extra)).unwrap();
    let hest = world.people.iter().find(|p| p.key == "hest").unwrap();
    assert_eq!(hest.tree.as_ref().unwrap().nodes.len(), 1);
    assert_eq!(hest.sprites.len(), 1);

    let actions = "WriteJournal(\"met Hest\"), ChangeHostility(from: Bandit, toward: Ecumenci, by: 1), GiveItem(item: \"bread\", count: 1), GrantItem((name: \"lamp\", type: Goods, count: 1))";
    load_world(&with_hest(&tree_with_actions(actions))).unwrap();
}

/// Each problem a tree can have is refused when the world loads, with its
/// own reason; so is a sprite name used twice.
#[test]
fn a_bad_tree_is_refused_with_its_problem() {
    let hi = "(key: \"a\", line: \"hi\")";
    for (case, extra, problem) in [
        ("no entries", tree_with("", hi), TreeProblem::NoEntries),
        (
            "a node key twice",
            tree_with(
                GOOD_ENTRY,
                "(key: \"a\", line: \"1\"), (key: \"a\", line: \"2\")",
            ),
            TreeProblem::DuplicateNode("a".into()),
        ),
        (
            "an entry naming a missing node",
            tree_with("(when: Always, node: \"zzz\")", hi),
            TreeProblem::MissingNode("zzz".into()),
        ),
        (
            "a choice naming a missing node",
            tree_with(
                GOOD_ENTRY,
                "(key: \"a\", line: \"hi\", choices: [(text: \"x\", next: Some(\"nowhere\"))])",
            ),
            TreeProblem::MissingNode("nowhere".into()),
        ),
        (
            "an hour past 23, nested",
            tree_with(
                "(when: All([Not(HourBetween(from: 4, to: 24))]), node: \"a\")",
                hi,
            ),
            TreeProblem::BadHour(24),
        ),
        (
            "a site not in the place",
            tree_with(
                GOOD_ENTRY,
                "(key: \"a\", line: \"hi\", choices: [(text: \"x\", when: PartyAtSite(\"moat\"))])",
            ),
            TreeProblem::UnknownSite("moat".into()),
        ),
        (
            "a blank flag in a condition",
            tree_with("(when: Flag(\"  \"), node: \"a\")", hi),
            TreeProblem::BlankFlag,
        ),
        (
            "a blank flag in an action",
            tree_with_actions("ClearFlag(\"\")"),
            TreeProblem::BlankFlag,
        ),
        (
            "a blank journal entry",
            tree_with_actions("WriteJournal(\"  \")"),
            TreeProblem::BlankJournal,
        ),
        (
            "hostility toward itself",
            tree_with_actions("ChangeHostility(from: Bandit, toward: Bandit, by: 1)"),
            TreeProblem::HostilityTowardItself(varif_core::FactionId::BANDIT),
        ),
        (
            "a blank item given",
            tree_with_actions("GiveItem(item: \" \", count: 1)"),
            TreeProblem::BlankItemName,
        ),
        (
            "a blank item taken",
            tree_with_actions("TakeItem(item: \"\", count: 1)"),
            TreeProblem::BlankItemName,
        ),
        (
            "an unknown sprite",
            tree_with(
                GOOD_ENTRY,
                "(key: \"a\", line: \"hi\", sprite: Some(\"ghost\"))",
            ),
            TreeProblem::UnknownSprite("ghost".into()),
        ),
    ] {
        assert_eq!(bad_tree(&extra), problem, "{case}");
    }

    // A granted item that cannot be carried.
    for action in [
        "GrantItem((name: \" \", type: Goods, count: 1))",
        "GrantItem((name: \"lamp\", type: Goods, count: 0))",
    ] {
        assert!(
            matches!(
                bad_tree(&tree_with_actions(action)),
                TreeProblem::BadGrantedItem(_)
            ),
            "{action}"
        );
    }

    let extra =
        "sprites: [(name: \"portrait\", path: \"a.png\"), (name: \"portrait\", path: \"b.png\")],";
    assert_eq!(
        load_world(&with_hest(extra)).unwrap_err(),
        DataError::DuplicateSprite {
            person: "hest".into(),
            sprite: "portrait".into()
        }
    );
}

fn node(key: &str, next: Option<&str>) -> Node {
    use varif_core::Choice;
    Node {
        key: key.into(),
        line: "x".into(),
        sprite: None,
        choices: vec![Choice {
            text: "t".into(),
            when: Condition::Always,
            actions: vec![],
            next: next.map(String::from),
        }],
        hub: false,
        by: None,
    }
}

#[test]
fn unreachable_nodes_are_reported() {
    let tree = DialogueTree {
        entries: vec![Entry {
            when: Condition::Always,
            node: "a".into(),
        }],
        nodes: vec![
            node("a", Some("b")),
            node("b", Some("a")),
            node("lost", Some("b")),
        ],
    };
    assert_eq!(unreachable_nodes(&tree), vec!["lost".to_string()]);
    assert_eq!(check_tree(&tree, &[], &[], &[]), Ok(()));
}

fn hest_id(world: &World) -> PersonId {
    PersonId(world.people.iter().position(|p| p.key == "hest").unwrap() as u32)
}

/// A tree, its sprites and the world's flags round-trip through a save, and
/// an old save without them still loads, and Hest still talks.
#[test]
fn trees_and_sprites_save_and_old_saves_without_them_load() {
    let extra = format!(
        "{}\nsprites: [(name: \"portrait\", path: \"p.png\", frame: Some((columns: 2, rows: 2, index: 3)))],",
        tree_with(GOOD_ENTRY, "(key: \"a\", line: \"hi\", sprite: Some(\"portrait\"))")
    );
    let mut world = load_world(&with_hest(&extra)).unwrap();
    world.flags.insert("met_hest".to_string());
    let text = world.to_ron().unwrap();
    let back = World::from_ron(&text).unwrap();
    let (a, b) = (hest_id(&world), hest_id(&back));
    assert_eq!(world.people[a.index()].tree, back.people[b.index()].tree);
    assert!(back.people[b.index()].tree.is_some());
    assert_eq!(
        world.people[a.index()].sprites,
        back.people[b.index()].sprites
    );
    assert_eq!(back.people[b.index()].sprites.len(), 1);
    assert_eq!(back.flags, world.flags);

    let world = load_world(FIRST_LEG).unwrap();
    let text = world.to_ron().unwrap();
    let old: String = text
        .lines()
        .filter(|line| {
            let t = line.trim_start();
            !(t.starts_with("flags:")
                || t.starts_with("conversation_node:")
                || t.starts_with("tree:")
                || t.starts_with("sprites:"))
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        old.len() < text.len(),
        "the new keys should have been stripped"
    );
    let mut back = World::from_ron(&old).expect("an old save should load");
    assert!(back.flags.is_empty());
    let hest = hest_id(&back);
    assert!(back.people[hest.index()].tree.is_none());
    assert!(back.people[hest.index()].sprites.is_empty());
    // Hest still talks, from the old general dialogue.
    let mut at = |stop: &str| {
        let to = back.find_place(stop).unwrap();
        while back.party_at != to || back.journey.is_some() {
            let left = back
                .journey
                .map(|j| j.left())
                .unwrap_or_else(|| back.road_between(back.party_at, to).unwrap().length);
            back.apply(Command::Travel {
                to,
                time: time_on_foot(left).min(GameMinutes::from_hours(8)),
            })
            .unwrap();
        }
    };
    at("falls");
    at("yhlgrym");
    assert!(back.apply(Command::Interact { person: hest }).is_ok());
}
