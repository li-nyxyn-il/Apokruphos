use super::super::logic::{people_from, TEST_MAIN};
use super::*;
use varif_core::{check_person_file, sandbox, Command, Compare, Event, SandboxSetup};

fn node(key: &str, choices: Vec<Choice>) -> Node {
    Node {
        key: key.to_string(),
        line: format!("line of {key}"),
        sprite: None,
        choices,
        hub: false,
        by: None,
    }
}

fn go(text: &str, next: Option<&str>) -> Choice {
    Choice {
        text: text.to_string(),
        when: Condition::Always,
        actions: Vec::new(),
        next: next.map(str::to_string),
    }
}

/// entries: [a, b]; a -> b, a -> End; b -> a.
fn small_tree() -> DialogueTree {
    DialogueTree {
        entries: vec![
            Entry {
                when: Condition::Flag("x".to_string()),
                node: "b".to_string(),
            },
            Entry {
                when: Condition::Always,
                node: "a".to_string(),
            },
        ],
        nodes: vec![
            node("a", vec![go("to b", Some("b")), go("bye", None)]),
            node("b", vec![go("to a", Some("a")), go("again", Some("b"))]),
        ],
    }
}

#[test]
fn added_nodes_get_fresh_keys() {
    let mut tree = new_tree();
    assert_eq!(add_node(&mut tree), "node");
    assert_eq!(add_node(&mut tree), "node-2");
    assert_eq!(tree.nodes.len(), 3);
}

#[test]
fn rename_rewrites_entries_and_choices() {
    let mut tree = small_tree();
    assert_eq!(
        rename_node(&mut tree, "b", " beta "),
        Ok("beta".to_string())
    );
    assert!(tree.node("b").is_none());
    assert_eq!(tree.entries[0].node, "beta");
    assert_eq!(
        tree.node("a").unwrap().choices[0].next.as_deref(),
        Some("beta")
    );
    // A node's link to itself follows it.
    assert_eq!(
        tree.node("beta").unwrap().choices[1].next.as_deref(),
        Some("beta")
    );
    // Links to other nodes and to End are left alone.
    assert_eq!(
        tree.node("beta").unwrap().choices[0].next.as_deref(),
        Some("a")
    );
    assert_eq!(tree.node("a").unwrap().choices[1].next, None);
}

#[test]
fn rename_refuses_empty_taken_and_missing_and_changes_nothing() {
    let mut tree = small_tree();
    let before = tree.clone();
    assert_eq!(rename_node(&mut tree, "a", "  "), Err(RenameError::Empty));
    assert_eq!(rename_node(&mut tree, "a", "b"), Err(RenameError::Taken));
    assert_eq!(
        rename_node(&mut tree, "zzz", "c"),
        Err(RenameError::Missing)
    );
    assert_eq!(tree, before);
    assert_eq!(rename_node(&mut tree, "a", "a"), Ok("a".to_string()));
    assert_eq!(tree, before);
}

#[test]
fn delete_counts_and_ends_links_and_removes_entries() {
    let mut tree = small_tree();
    assert_eq!(
        fallout_of_delete(&tree, "b"),
        Fallout {
            links_ended: 1,
            entries_removed: 1
        },
        "b's own link to itself goes with it and is not counted"
    );
    let fallout = delete_node(&mut tree, "b");
    assert_eq!(
        fallout,
        Fallout {
            links_ended: 1,
            entries_removed: 1
        }
    );
    assert!(tree.node("b").is_none());
    assert_eq!(tree.entries.len(), 1);
    assert_eq!(tree.entries[0].node, "a");
    assert_eq!(tree.node("a").unwrap().choices[0].next, None);
}

/// Entries move and stop at the ends of the list; they are added and
/// removed, and an out-of-range index does nothing.
#[test]
fn entries_move_stop_at_the_ends_add_and_remove() {
    let mut tree = small_tree();
    assert!(!move_entry(&mut tree, 0, -1));
    assert!(!move_entry(&mut tree, 1, 1));
    assert!(!move_entry(&mut tree, 5, 1));
    assert!(move_entry(&mut tree, 0, 1));
    assert_eq!(tree.entries[0].node, "a");
    assert_eq!(tree.entries[1].node, "b");
    assert!(move_entry(&mut tree, 1, -1));
    assert_eq!(tree.entries[0].node, "b");

    // Adding and removing; removing past the end does nothing.
    let mut tree = small_tree();
    assert!(add_entry(&mut tree));
    assert_eq!(tree.entries.len(), 3);
    assert_eq!(tree.entries[2].node, "a");
    remove_entry(&mut tree, 0);
    remove_entry(&mut tree, 9);
    assert_eq!(tree.entries.len(), 2);
    let mut empty = DialogueTree {
        entries: Vec::new(),
        nodes: Vec::new(),
    };
    assert!(!add_entry(&mut empty));
}

#[test]
fn choices_add_and_remove() {
    let mut node = node("n", Vec::new());
    add_choice(&mut node);
    add_choice(&mut node);
    assert_eq!(node.choices.len(), 2);
    assert_eq!(node.choices[0].next, None);
    remove_choice(&mut node, 0);
    remove_choice(&mut node, 4);
    assert_eq!(node.choices.len(), 1);
}

/// The three-node tree the brief asks to be built on Hest, made with
/// the editor's own operations.
fn hest_tree() -> DialogueTree {
    let mut tree = new_tree();
    // greet: rename start, add the other two.
    rename_node(&mut tree, "start", "greet").unwrap();
    let hostile = add_node(&mut tree);
    let hostile = rename_node(&mut tree, &hostile, "hostile").unwrap();
    let thanks = add_node(&mut tree);
    let thanks = rename_node(&mut tree, &thanks, "thanks").unwrap();

    // The hostile greeting is tried first.
    assert!(add_entry(&mut tree));
    tree.entries[1].node = hostile.clone();
    tree.entries[1].when = Condition::Hostility(Compare::AtMost(30));
    assert!(move_entry(&mut tree, 1, -1));

    for n in &mut tree.nodes {
        n.line = match n.key.as_str() {
            "greet" => "Halt. State your business.".to_string(),
            "hostile" => "Not you again.".to_string(),
            _ => "Pass, friend.".to_string(),
        };
    }
    let greet = tree.nodes.iter_mut().find(|n| n.key == "greet").unwrap();
    add_choice(greet);
    greet.choices[0] = Choice {
        text: "I vouch for myself.".to_string(),
        when: Condition::Attitude(Compare::AtLeast(70)),
        actions: vec![
            Action::ChangeAttitude(5),
            Action::SetFlag("met_hest".to_string()),
        ],
        next: Some(thanks),
    };
    add_choice(greet);
    greet.choices[1].text = "Never mind.".to_string();
    let hostile_node = tree.nodes.iter_mut().find(|n| n.key == hostile).unwrap();
    add_choice(hostile_node);
    hostile_node.choices[0].text = "Back off.".to_string();
    let thanks_node = tree.nodes.iter_mut().find(|n| n.key == "thanks").unwrap();
    add_choice(thanks_node);
    thanks_node.choices[0].text = "Farewell.".to_string();
    tree
}

#[test]
fn create_tree_from_the_default_converts_the_flat_lines() {
    let mut hest = people_from(TEST_MAIN, None, &[])
        .unwrap()
        .into_iter()
        .find(|p| p.key == "hest")
        .unwrap();
    let general = vec![DialogueLine {
        bucket: varif_core::Bucket::Follower,
        text: "General".to_string(),
        reply: "Aye".to_string(),
    }];
    hest.dialogue = vec![DialogueLine {
        bucket: varif_core::Bucket::Follower,
        text: "Own".to_string(),
        reply: String::new(),
    }];
    tree_from_default(&mut hest, &general);
    assert!(
        hest.dialogue.is_empty(),
        "the flat lines moved into the tree"
    );
    let tree = hest.tree.as_ref().unwrap();
    let start = tree.node("start").unwrap();
    let texts: Vec<&str> = start.choices.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts, ["General", "Own"]);
    check_person_file(TEST_MAIN, None, &[], &hest).expect("the converted tree loads");

    let mut empty = hest.clone();
    empty.tree = None;
    tree_from_default(&mut empty, &[]);
    assert_eq!(empty.tree, Some(new_tree()));
}

/// A tree says no farewell, so the lines stay in the file rather than being
/// lost, ready for the day the tree is removed.
#[test]
fn create_tree_from_the_default_keeps_the_farewells_in_the_file() {
    let mut hest = people_from(TEST_MAIN, None, &[])
        .unwrap()
        .into_iter()
        .find(|p| p.key == "hest")
        .unwrap();
    let line = |bucket, text: &str| DialogueLine {
        bucket,
        text: text.to_string(),
        reply: "Aye".to_string(),
    };
    let farewell = line(varif_core::Bucket::Farewell, "Farewell.");
    hest.dialogue = vec![line(varif_core::Bucket::Follower, "Own"), farewell.clone()];
    tree_from_default(&mut hest, &[]);
    assert_eq!(hest.dialogue, std::slice::from_ref(&farewell));
    let start = hest.tree.as_ref().unwrap().node("start").unwrap();
    assert_eq!(start.choices.len(), 1);

    // With farewells alone there is nothing to make a tree of.
    hest.tree = None;
    tree_from_default(&mut hest, &[]);
    assert_eq!(hest.tree, Some(new_tree()));
    assert_eq!(hest.dialogue, [farewell]);
}

#[test]
fn a_tree_built_with_the_ops_checks_and_plays_on_hest() {
    let mut hest = people_from(TEST_MAIN, None, &[])
        .unwrap()
        .into_iter()
        .find(|p| p.key == "hest")
        .unwrap();
    let tree = hest_tree();
    assert!(unreachable_nodes(&tree).is_empty());
    hest.tree = Some(tree);
    check_person_file(TEST_MAIN, None, &[], &hest).expect("the tree loads cleanly");

    let setup = |attitude: u32, hostility: u32| SandboxSetup {
        attitude,
        hostility,
        follower: false,
        flags: Default::default(),
        hour: 12,
    };

    // Friendly, trusting: the greeting, and the gated choice is offered.
    let (mut world, id) = sandbox(TEST_MAIN, None, &[], &hest, &setup(80, 100)).unwrap();
    let events = world.apply(Command::Interact { person: id }).unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::ConversationOpened { opening, .. } if opening == "Halt. State your business."
    )));
    let options: Vec<String> = world
        .dialogue_options(id)
        .into_iter()
        .map(|o| o.text)
        .collect();
    assert_eq!(options, ["I vouch for myself.", "Never mind."]);
    world.apply(Command::Say { line: 0 }).unwrap();
    assert!(world.flags.contains("met_hest"));
    assert_eq!(world.npc_line().as_deref(), Some("Pass, friend."));
    assert_eq!(world.standing(id).unwrap().attitude, 85);
    world.apply(Command::Say { line: 0 }).unwrap();
    assert_eq!(world.conversation, None, "Farewell ends it");

    // Lukewarm: the gated choice is not offered.
    let (mut world, id) = sandbox(TEST_MAIN, None, &[], &hest, &setup(50, 100)).unwrap();
    world.apply(Command::Interact { person: id }).unwrap();
    let options: Vec<String> = world
        .dialogue_options(id)
        .into_iter()
        .map(|o| o.text)
        .collect();
    assert_eq!(options, ["Never mind."]);

    // Hostile but still willing to talk: the hostile greeting wins.
    let (mut world, id) = sandbox(TEST_MAIN, None, &[], &hest, &setup(100, 25)).unwrap();
    let events = world.apply(Command::Interact { person: id }).unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::ConversationOpened { opening, .. } if opening == "Not you again."
    )));
}
