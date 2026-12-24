//! The factions file: what it loads into, and everything the loader refuses.

use varif_core::{
    check_factions_file, check_person_file, factions_file_text, legacy_factions, load_world,
    load_world_with, Action, Choice, Compare, Condition, DataError, DialogueTree, Entry,
    FactionEntry, FactionId, FactionsFile, Node, PersonFile, PersonId, TreeProblem,
};

mod common;
const MAIN: &str = common::FIRST_LEG;
const FACTIONS: &str = include_str!("../../../data/factions.ron");

fn file() -> FactionsFile {
    ron::from_str(FACTIONS).unwrap()
}

fn load(file: &FactionsFile) -> Result<varif_core::World, DataError> {
    load_world_with(MAIN, Some(&factions_file_text(file)), &common::people())
}

/// What went wrong inside a people file, without the file around it.
fn inside(result: Result<(), DataError>) -> Option<DataError> {
    match result {
        Err(DataError::PeopleFile { error, .. }) => Some(*error),
        other => other.err(),
    }
}

fn entry_mut<'a>(file: &'a mut FactionsFile, key: &str) -> &'a mut FactionEntry {
    file.factions.iter_mut().find(|f| f.key == key).unwrap()
}

/// Hest, an Ecumenci gatewarden from the main file, with a one-node tree
/// whose only choice does `actions` and is shown when `when` holds.
fn hest_with(when: Condition, actions: Vec<Action>) -> PersonFile {
    let world = load_world(MAIN).unwrap();
    let index = world.people.iter().position(|p| p.key == "hest").unwrap();
    let mut hest = varif_core::person_file_of(&world, PersonId(index as u32));
    hest.tree = Some(DialogueTree {
        entries: vec![Entry {
            when: Condition::Always,
            node: "start".to_string(),
        }],
        nodes: vec![Node {
            key: "start".to_string(),
            line: "Well?".to_string(),
            sprite: None,
            choices: vec![Choice {
                text: "Hello.".to_string(),
                when,
                actions,
                next: None,
            }],
            hub: false,
            by: None,
        }],
    });
    hest
}

fn hest_sheet_with(primary: &str, secondary: &str) -> PersonFile {
    let mut hest = hest_with(Condition::Always, vec![]);
    hest.tree = None;
    let sheet = hest.sheet.as_mut().unwrap();
    sheet.primary = FactionId::new(primary);
    sheet.secondary = if secondary.is_empty() {
        vec![]
    } else {
        vec![FactionId::new(secondary)]
    };
    hest
}

#[test]
fn the_factions_file_loads_and_keeps_the_old_numbers() {
    let world = load_world_with(MAIN, Some(FACTIONS), &common::people()).unwrap();
    let others: Vec<&str> = world
        .factions
        .iter()
        .filter(|f| f.kind == varif_core::FactionKind::Other)
        .map(|f| f.id.key())
        .collect();
    assert_eq!(
        others,
        [
            "ecumenci",
            "bandit",
            "player",
            "reilgyn",
            "khaskylil",
            "drakonyk",
            "swords"
        ]
    );
    // The Umbara, its eleven Pynumbri, 28 provinces and 73 counties, and the
    // 28 Lines of the wiki, plus Dhunkyn and the Low Line of Kharvyn (192 zdy).
    let count = |kind| world.factions.iter().filter(|f| f.kind == kind).count();
    use varif_core::FactionKind::*;
    assert_eq!(
        [
            count(Umbara),
            count(Pynumbra),
            count(Province),
            count(County),
            count(Line)
        ],
        [1, 11, 28, 73, 30]
    );
    assert!(world.faction(&FactionId::AUDSEN).is_some());
    assert_eq!(
        world.ancestors_of(&FactionId::new("county-klate")),
        [
            FactionId::new("province-floyde"),
            FactionId::new("pynumbra-maphlia"),
            FactionId::new("umbara")
        ]
    );
    assert!(varif_core::world_warnings(&world)
        .iter()
        .all(|w| !matches!(w, varif_core::DataWarning::UnexpectedParentKind { .. })));
    let old = load_world(MAIN).unwrap();
    for a in legacy_factions() {
        for b in legacy_factions() {
            assert_eq!(
                world.hostility_toward(&a.id, &b.id),
                old.hostility_toward(&a.id, &b.id)
            );
        }
    }
    let (d, e) = (FactionId::new("drakonyk"), FactionId::ECUMENCI);
    assert_eq!(
        (
            world.hostility_toward(&d, &e),
            world.hostility_toward(&e, &d)
        ),
        (0, 0)
    );
    assert_eq!(world.hostility_toward(&FactionId::BANDIT, &d), 0);
    assert_eq!(
        world.hostility_toward(&FactionId::PLAYER, &FactionId::new("swords")),
        50
    );
    assert!(!world.joinable(&FactionId::PLAYER));
    assert!(!world.joinable(&FactionId::new("khaskylil")));
    assert!(world.joinable(&FactionId::new("swords")));
    // A few of the values from the table approved on 5 Dec 2026.
    let at = |a: &str, b: &str| world.hostility_toward(&FactionId::new(a), &FactionId::new(b));
    assert_eq!(at("drakonyk", "player"), 35);
    assert_eq!(at("drakonyk", "reilgyn"), 10);
    assert_eq!(at("swords", "khaskylil"), 80);
    assert_eq!(at("ecumenci", "khaskylil"), 65);
    assert_eq!(at("khaskylil", "ecumenci"), 70);
    assert_eq!(at("line-audsen", "swords"), 60);
}

#[test]
fn the_factions_file_round_trips() {
    let file = file();
    let again: FactionsFile = ron::from_str(&factions_file_text(&file)).unwrap();
    assert_eq!(file, again);
    // The text it writes loads, and writing that again changes nothing.
    let text = factions_file_text(&file);
    assert_eq!(factions_file_text(&again), text);
    assert!(load(&again).is_ok());
    // It writes compactly: an Other faction writes none of the tree's fields.
    let player_entry = text.split("key: \"player\"").nth(1).unwrap();
    let player_entry = &player_entry[..player_entry.find("hostility").unwrap()];
    assert!(!player_entry.contains("kind"));
    assert!(!player_entry.contains("active"));
}

#[test]
fn a_faction_with_no_entries_uses_the_default_both_ways() {
    let mut file = file();
    file.factions.push(FactionEntry {
        key: "newcomer".to_string(),
        name: "Newcomer".to_string(),
        ..FactionEntry::default()
    });
    let world = load(&file).unwrap();
    let newcomer = FactionId::new("newcomer");
    for faction in &world.factions {
        if faction.id == newcomer {
            continue;
        }
        assert_eq!(world.hostility_toward(&newcomer, &faction.id), 50);
        assert_eq!(world.hostility_toward(&faction.id, &newcomer), 50);
    }
    assert_eq!(world.hostility_toward(&newcomer, &newcomer), 100);
}

#[test]
fn check_factions_file_is_the_editor_gate() {
    assert_eq!(
        check_factions_file(MAIN, FACTIONS, &common::people()),
        Ok(())
    );
    assert!(matches!(
        check_factions_file(MAIN, "(", &[]),
        Err(DataError::FactionsParse(_))
    ));
}

/// A named way to spoil the factions file, and the error the loader gives.
type BadFile = (&'static str, fn(&mut FactionsFile), DataError);

#[test]
fn the_loader_refuses_a_bad_factions_file_and_names_the_problem() {
    fn s(text: &str) -> String {
        text.to_string()
    }
    let cases: Vec<BadFile> = vec![
        (
            "duplicate key",
            |f| {
                let again = f.factions[0].clone();
                f.factions.push(again);
            },
            DataError::DuplicateFaction(s("ecumenci")),
        ),
        (
            "bad key",
            |f| entry_mut(f, "swords").key = s("Bad Key"),
            DataError::BadFactionKey(s("Bad Key")),
        ),
        (
            "blank name",
            |f| entry_mut(f, "swords").name = s("  "),
            DataError::BlankFactionName(s("swords")),
        ),
        (
            "no player faction",
            |f| {
                f.factions.retain(|e| e.key != "player");
                for entry in &mut f.factions {
                    entry.hostility.remove("player");
                }
            },
            DataError::NoPlayerFaction,
        ),
        (
            "joinable player faction",
            |f| entry_mut(f, "player").joinable = true,
            DataError::PlayerJoinable,
        ),
        (
            "hostility entry naming nobody",
            |f| {
                entry_mut(f, "swords").hostility.insert(s("nobody"), 10);
            },
            DataError::UnknownFaction {
                owner: s("swords hostility"),
                key: s("nobody"),
            },
        ),
        (
            "hostility of 101",
            |f| {
                entry_mut(f, "swords")
                    .hostility
                    .insert(s("line-audsen"), 101);
            },
            DataError::HostilityOutOfRange {
                from: s("swords"),
                toward: s("line-audsen"),
                index: 101,
            },
        ),
        (
            "default hostility of 101",
            |f| f.default_hostility = 101,
            DataError::HostilityOutOfRange {
                from: s("the default"),
                toward: s("the default"),
                index: 101,
            },
        ),
        (
            "head naming an unknown person",
            |f| entry_mut(f, "ecumenci").head = Some(s("nobody")),
            DataError::UnknownHead {
                faction: s("ecumenci"),
                person: s("nobody"),
            },
        ),
        (
            "head who is not in that faction",
            |f| entry_mut(f, "line-audsen").head = Some(s("hest")),
            DataError::HeadNotMember {
                faction: s("line-audsen"),
                person: s("hest"),
            },
        ),
    ];
    for (name, change, expected) in cases {
        let mut file = file();
        change(&mut file);
        assert_eq!(load(&file).err(), Some(expected), "{name}");
    }
}

#[test]
fn refuses_a_sheet_whose_primary_is_a_bare_unknown_name() {
    let text = "(key: \"hest\", name: \"Hest\", title: \"Gatewarden\", at: \"yhlgrym\", site: Some(\"gate\"),
        sheet: Some((role: Npc(follower: false), age: 34, blood: Red, heritage: Shentzi,
                     akstada: Bastion, tongues: [Shentz], background: \"x\", primary: Nope)))";
    let result = load_world_with(
        MAIN,
        Some(FACTIONS),
        &[("hest".to_string(), text.to_string())],
    );
    assert!(matches!(
        result,
        Err(DataError::PeopleFile { error, .. })
            if matches!(*error, DataError::UnknownFaction { ref key, .. } if key == "Nope")
    ));
}

#[test]
fn a_person_file_naming_an_unknown_faction_is_refused() {
    let nobody = || FactionId::new("nobody");
    let cases = [
        ("sheet primary", hest_sheet_with("nobody", ""), "hest"),
        (
            "sheet secondary",
            hest_sheet_with("ecumenci", "nobody"),
            "hest",
        ),
        (
            "tree condition",
            hest_with(
                Condition::FactionHostility {
                    from: nobody(),
                    toward: FactionId::PLAYER,
                    cmp: Compare::AtLeast(0),
                },
                vec![],
            ),
            "Hest's dialogue",
        ),
        (
            "tree action",
            hest_with(
                Condition::Always,
                vec![Action::ChangeHostility {
                    from: FactionId::PLAYER,
                    toward: nobody(),
                    by: 5,
                }],
            ),
            "Hest's dialogue",
        ),
    ];
    for (name, hest, owner) in cases {
        assert_eq!(
            inside(check_person_file(
                MAIN,
                Some(FACTIONS),
                &common::people(),
                &hest
            )),
            Some(DataError::UnknownFaction {
                owner: owner.to_string(),
                key: "nobody".to_string()
            }),
            "{name}"
        );
    }
}

#[test]
fn a_tree_naming_a_new_faction_is_fine_and_check_tree_names_the_problem() {
    let hest = hest_with(
        Condition::FactionHostility {
            from: FactionId::new("swords"),
            toward: FactionId::PLAYER,
            cmp: Compare::AtLeast(0),
        },
        vec![],
    );
    assert_eq!(
        check_person_file(MAIN, Some(FACTIONS), &common::people(), &hest),
        Ok(())
    );
    let tree = hest.tree.unwrap();
    assert_eq!(
        varif_core::check_tree(&tree, &[], &[], &[FactionId::PLAYER]),
        Err(TreeProblem::UnknownFaction("swords".to_string()))
    );
}

#[test]
fn every_new_error_names_its_place() {
    let errors = [
        DataError::FactionsParse("x".to_string()),
        DataError::DuplicateFaction("dup".to_string()),
        DataError::BadFactionKey("bad".to_string()),
        DataError::BlankFactionName("blank".to_string()),
        DataError::NoPlayerFaction,
        DataError::PlayerJoinable,
        DataError::UnknownFaction {
            owner: "owner".to_string(),
            key: "key".to_string(),
        },
        DataError::HostilityOutOfRange {
            from: "from".to_string(),
            toward: "toward".to_string(),
            index: 101,
        },
        DataError::UnknownHead {
            faction: "faction".to_string(),
            person: "person".to_string(),
        },
        DataError::HeadNotMember {
            faction: "faction".to_string(),
            person: "person".to_string(),
        },
    ];
    let named = [
        "x", "dup", "bad", "blank", "player", "player", "owner", "from", "person", "person",
    ];
    for (error, name) in errors.iter().zip(named) {
        assert!(error.to_string().contains(name), "{error}");
    }
}
