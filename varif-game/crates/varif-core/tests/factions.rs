//! Hostility between the factions, and an NPC's own attitude.
//!
//! Both start from a fixed table and can change as the world goes on.

use varif_core::{
    legacy_factions, load_world, Command, CommandError, Event, FactionId, Hostility, PersonId,
    Role, SheetError, World, BASE_ATTITUDE, MAX_ATTITUDE, MAX_HOSTILITY, MIN_HOSTILITY,
};

mod common;
use common::FIRST_LEG;

fn world() -> World {
    load_world(FIRST_LEG).unwrap()
}

#[test]
fn hostility_starts_from_the_table() {
    let (ecumenci, bandit, audsen, player) = (
        FactionId::ECUMENCI,
        FactionId::BANDIT,
        FactionId::AUDSEN,
        FactionId::PLAYER,
    );
    let world = world();
    assert_eq!(world.hostility_toward(&ecumenci, &player), 50);
    assert_eq!(world.hostility_toward(&ecumenci, &bandit), 0);
    assert_eq!(world.hostility_toward(&ecumenci, &audsen), 50);

    assert_eq!(world.hostility_toward(&audsen, &player), 70);
    assert_eq!(world.hostility_toward(&audsen, &bandit), 0);
    assert_eq!(world.hostility_toward(&audsen, &ecumenci), 50);

    for other in [&player, &ecumenci, &audsen] {
        assert_eq!(world.hostility_toward(&bandit, other), 0);
    }
    for other in [&ecumenci, &bandit, &audsen] {
        assert_eq!(world.hostility_toward(&player, other), 50);
    }
    for faction in legacy_factions() {
        let id = &faction.id;
        assert_eq!(world.hostility_toward(id, id), MAX_HOSTILITY);
        let toward_player = world.hostility_toward(id, &player);
        assert!((MIN_HOSTILITY..=MAX_HOSTILITY).contains(&toward_player));
    }
}

#[test]
fn hostility_can_change_and_the_other_direction_stays() {
    let (ecumenci, bandit, audsen, player) = (
        FactionId::ECUMENCI,
        FactionId::BANDIT,
        FactionId::AUDSEN,
        FactionId::PLAYER,
    );
    let mut world = world();
    let before = world.clone();

    let events = world
        .apply(Command::SetHostility {
            from: audsen.clone(),
            toward: player.clone(),
            index: 40,
        })
        .unwrap();
    assert_eq!(
        events,
        [Event::HostilityChanged {
            from: audsen.clone(),
            toward: player.clone(),
            index: 40
        }]
    );
    assert_eq!(world.hostility_toward(&audsen, &player), 40);
    // The player's hostility toward the Line is a different number.
    assert_eq!(world.hostility_toward(&player, &audsen), 50);

    let loaded = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(loaded.hostility_toward(&audsen, &player), 40);

    let out_of_range = world.apply(Command::SetHostility {
        from: audsen.clone(),
        toward: player.clone(),
        index: MAX_HOSTILITY + 1,
    });
    assert_eq!(out_of_range, Err(CommandError::IndexOutOfRange));
    assert_eq!(world.hostility_toward(&audsen, &player), 40);

    let itself = world.apply(Command::SetHostility {
        from: bandit.clone(),
        toward: bandit.clone(),
        index: 10,
    });
    assert_eq!(itself, Err(CommandError::HostilityTowardItself));
    assert_eq!(world.hostility_toward(&bandit, &bandit), MAX_HOSTILITY);
    // A refused command leaves every other index as it was, apart from the
    // change that was accepted above.
    assert_eq!(
        before.hostility_toward(&ecumenci, &player),
        world.hostility_toward(&ecumenci, &player)
    );
}

#[test]
fn hostility_toward_or_from_an_unknown_faction_is_refused() {
    let nope = FactionId::new("nope");
    let mut world = world();
    let before = world.clone();
    for (from, toward) in [
        (nope.clone(), FactionId::PLAYER),
        (FactionId::PLAYER, nope.clone()),
    ] {
        let result = world.apply(Command::SetHostility {
            from,
            toward,
            index: 10,
        });
        assert_eq!(result, Err(CommandError::UnknownFaction(nope.clone())));
    }
    assert_eq!(world.hostility, before.hostility);
}

#[test]
fn the_player_faction_is_not_joinable() {
    let world = world();
    assert!(!world.joinable(&FactionId::PLAYER));
    assert!(world.joinable(&FactionId::ECUMENCI));
    assert!(world.joinable(&FactionId::BANDIT));
    assert!(world.joinable(&FactionId::AUDSEN));
    assert!(!world.joinable(&FactionId::new("unknown")));
}

#[test]
fn the_world_names_its_factions() {
    let world = world();
    assert_eq!(world.factions, legacy_factions());
    assert_eq!(world.faction_name(&FactionId::AUDSEN), "Audsen Line");
    assert_eq!(world.faction_name(&FactionId::new("unknown")), "unknown");
    assert_eq!(
        world.faction(&FactionId::ECUMENCI).map(|f| f.name.as_str()),
        Some("Ecumenci")
    );
    assert!(world.faction(&FactionId::new("unknown")).is_none());
    assert!(world.heads.is_empty());
}

#[test]
fn old_and_new_faction_names_both_load() {
    #[derive(serde::Deserialize)]
    struct S {
        a: FactionId,
        b: FactionId,
        c: Vec<FactionId>,
    }
    let s: S = ron::from_str(r#"(a: Audsen, b: "audsen", c: [Player, "reilgyn"])"#).unwrap();
    assert_eq!(s.a, FactionId::AUDSEN);
    assert_eq!(s.b, FactionId::AUDSEN);
    assert_eq!(s.c, vec![FactionId::PLAYER, FactionId::new("reilgyn")]);
    assert_eq!(
        ron::to_string(&FactionId::AUDSEN).unwrap(),
        "\"line-audsen\""
    );
}

/// Removes the top-level field `name` from a pretty-printed world. Returns
/// the text and where the field began.
fn remove_field(text: &str, name: &str) -> (String, usize) {
    let start = text
        .find(&format!("\n    {name}: "))
        .unwrap_or_else(|| panic!("no {name} field"))
        + 1;
    let mut depth = 0i32;
    let mut end = text.len();
    for (i, c) in text[start..].char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                end = start + i + 1;
                break;
            }
            _ => {}
        }
    }
    // Take the line break after the comma with the field.
    let end = if text[end..].starts_with('\n') {
        end + 1
    } else {
        end
    };
    (format!("{}{}", &text[..start], &text[end..]), start)
}

#[test]
fn an_old_save_keeps_its_hostility_and_factions() {
    let new = world().to_ron().unwrap();
    let (text, at) = remove_field(&new, "hostility");
    let old_table = [
        [100, 1, 2, 3],
        [4, 100, 5, 6],
        [7, 8, 100, 9],
        [10, 11, 12, 100],
    ];
    // The old table was a `[[u32; 4]; 4]`, which ron writes as tuples.
    let text = format!(
        "{}    hostility: (indexes: {}),\n{}",
        &text[..at],
        ron::to_string(&old_table).unwrap(),
        &text[at..]
    );
    assert!(text.contains("hostility: (indexes: ((100,1,2,3),"));
    let (text, _) = remove_field(&text, "factions");
    let (text, _) = remove_field(&text, "heads");
    assert!(!text.contains("factions:") && !text.contains("heads:"));

    let world = World::from_ron(&text).unwrap();
    let order = [
        FactionId::ECUMENCI,
        FactionId::BANDIT,
        FactionId::AUDSEN,
        FactionId::PLAYER,
    ];
    for (i, from) in order.iter().enumerate() {
        for (j, toward) in order.iter().enumerate() {
            assert_eq!(world.hostility_toward(from, toward), old_table[i][j]);
        }
    }
    assert_eq!(world.hostility.default_index(), 50);
    assert_eq!(world.factions, legacy_factions());
    assert!(world.heads.is_empty());
}

#[test]
fn legacy_hostility_is_todays_table() {
    let h = Hostility::legacy();
    let (e, b, a, p) = (
        FactionId::ECUMENCI,
        FactionId::BANDIT,
        FactionId::AUDSEN,
        FactionId::PLAYER,
    );
    assert_eq!(h.get(&e, &p), 50);
    assert_eq!(h.get(&e, &b), 0);
    assert_eq!(h.get(&e, &a), 50);
    assert_eq!(h.get(&a, &p), 70);
    assert_eq!(h.get(&a, &b), 0);
    assert_eq!(h.get(&a, &e), 50);
    for other in [&p, &e, &a] {
        assert_eq!(h.get(&b, other), 0);
    }
    for other in [&e, &b, &a] {
        assert_eq!(h.get(&p, other), 50);
    }
    for f in [&e, &b, &a, &p] {
        assert_eq!(h.get(f, f), 100);
    }
    assert_eq!(Hostility::default(), h);
}

#[test]
fn unset_pairs_read_the_default_and_clear_restores_it() {
    let mut h = Hostility::new(50);
    let (x, y) = (FactionId::new("x"), FactionId::new("y"));
    assert_eq!(h.get(&x, &y), 50);
    assert!(!h.is_set(&x, &y));
    h.set(&x, &y, 7);
    assert!(h.is_set(&x, &y));
    assert_eq!((h.get(&x, &y), h.get(&y, &x)), (7, 50));
    h.clear(&x, &y);
    assert_eq!(h.get(&x, &y), 50);
    assert!(!h.is_set(&x, &y));
    assert_eq!(h, Hostility::new(50));

    h.set_default(30);
    assert_eq!(
        (h.default_index(), h.get(&x, &y), h.get(&x, &x)),
        (30, 30, 100)
    );
}

#[test]
fn a_faction_can_be_renamed_or_removed_in_the_table() {
    let (x, y, z) = (
        FactionId::new("x"),
        FactionId::new("y"),
        FactionId::new("z"),
    );
    let mut h = Hostility::new(50);
    h.set(&x, &y, 7);
    h.set(&y, &x, 8);
    h.rename_faction(&x, &z);
    assert_eq!((h.get(&z, &y), h.get(&y, &z)), (7, 8));
    assert!(!h.is_set(&x, &y) && !h.is_set(&y, &x));

    h.remove_faction(&z);
    assert!(!h.is_set(&z, &y) && !h.is_set(&y, &z));
    assert_eq!(h, Hostility::new(50));
}

#[test]
fn hostility_round_trips_through_ron_in_a_fixed_order() {
    let (a, b, c) = (
        FactionId::new("a"),
        FactionId::new("b"),
        FactionId::new("c"),
    );
    let pairs = [(&c, &a, 3), (&a, &b, 1), (&b, &c, 2)];

    let mut first = Hostility::new(40);
    for (from, toward, index) in pairs {
        first.set(from, toward, index);
    }
    let mut second = Hostility::new(40);
    for (from, toward, index) in pairs.into_iter().rev() {
        second.set(from, toward, index);
    }

    let first_text = ron::to_string(&first.clone()).unwrap();
    let second_text = ron::to_string(&second.clone()).unwrap();
    assert_eq!(first_text, second_text);
    let loaded: Hostility = ron::from_str(&first_text).unwrap();
    assert_eq!(loaded, first);
    assert_eq!(loaded, second);
}

#[test]
fn a_followers_attitude_stays_inside_the_scale() {
    let mut sheet = varif_core::Character::new(varif_core::NewCharacter {
        role: Role::Npc {
            follower: true,
            attitude: BASE_ATTITUDE,
        },
        age: 30,
        blood: varif_core::Blood::Red,
        heritage: varif_core::Heritage::Shentzi,
        akstada: varif_core::Akstada::Bastion,
        tongues: vec![varif_core::Tongue::Shentz],
        background: "Sellsword".to_string(),
        primary: FactionId::AUDSEN,
        secondary: Vec::new(),
    })
    .unwrap();
    assert_eq!(sheet.secondary, vec![FactionId::PLAYER]);
    assert_eq!(sheet.role.attitude(), Some(BASE_ATTITUDE));

    sheet.role = Role::Npc {
        follower: true,
        attitude: MAX_ATTITUDE + 1,
    };
    assert_eq!(sheet.check(), Err(SheetError::AttitudeOutOfRange(101)));
}

#[test]
fn an_npcs_attitude_can_change() {
    let mut world = world();
    let donold = PersonId(
        world
            .people
            .iter()
            .position(|person| person.key == "donold")
            .unwrap() as u32,
    );
    let player_id = PersonId(
        world
            .people
            .iter()
            .position(|person| person.is_player())
            .unwrap() as u32,
    );

    let events = world
        .apply(Command::SetAttitude {
            person: donold,
            index: 80,
        })
        .unwrap();
    assert_eq!(
        events,
        [Event::AttitudeChanged {
            person: donold,
            index: 80
        }]
    );
    assert_eq!(
        world
            .person(donold)
            .unwrap()
            .sheet
            .as_ref()
            .unwrap()
            .role
            .attitude(),
        Some(80)
    );

    let loaded = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(
        loaded
            .person(donold)
            .unwrap()
            .sheet
            .as_ref()
            .unwrap()
            .role
            .attitude(),
        Some(80)
    );

    let before = world.clone();
    assert_eq!(
        world.apply(Command::SetAttitude {
            person: donold,
            index: MAX_ATTITUDE + 1,
        }),
        Err(CommandError::IndexOutOfRange)
    );
    assert_eq!(
        world.apply(Command::SetAttitude {
            person: player_id,
            index: 10,
        }),
        Err(CommandError::NoAttitude)
    );
    assert_eq!(world, before);
}
