//! The faction tree, roles, the active flag and crimes (design,
//! "Faction hierarchy, roles and crimes", 5 Dec 2026).

use std::collections::BTreeMap;

use varif_core::{
    factions_file_text, load_world_with, Command, CommandError, Compare, Condition, CrimeId,
    CrimeReport, CrimeStatus, DataError, Event, FactionId, FactionKind, FactionRole, FactionsFile,
    PersonId, PlaceId, Role, RoleId, World,
};

mod common;
const MAIN: &str = common::FIRST_LEG;
const FACTIONS: &str = include_str!("../../../data/factions.ron");

fn role(key: &str, unique: bool, weight: u32, head: bool, default: bool) -> FactionRole {
    FactionRole {
        key: RoleId::new(key),
        name: key.to_string(),
        unique,
        weight,
        head,
        default,
        notes: String::new(),
    }
}

/// The game's own factions file. Klate and Rythen sit under Floyde, under
/// Maphlia, under the Umbara, with the default shares: 50 % up, 25 % down.
fn file() -> FactionsFile {
    ron::from_str(FACTIONS).unwrap()
}

fn load(file: &FactionsFile) -> Result<World, DataError> {
    load_world_with(MAIN, Some(&factions_file_text(file)), &common::people())
}

fn id(key: &str) -> FactionId {
    FactionId::new(key)
}

fn person(world: &World, key: &str) -> PersonId {
    PersonId(world.people.iter().position(|p| p.key == key).unwrap() as u32)
}

/// Makes the person a member of `primary` and of `secondary`.
fn join(world: &mut World, who: PersonId, primary: &str, secondary: &[&str]) {
    let sheet = world.people[who.0 as usize].sheet.as_mut().unwrap();
    sheet.primary = id(primary);
    sheet.secondary = secondary.iter().map(|k| id(k)).collect();
}

fn player(world: &World) -> PersonId {
    world.player_id().unwrap()
}

/// A world where Hest is a citizen of Klate and Syla of Rythen.
fn world() -> World {
    let mut world = load(&file()).unwrap();
    let hest = person(&world, "hest");
    let syla = person(&world, "syla");
    join(&mut world, hest, "county-klate", &[]);
    join(&mut world, syla, "county-rythen", &[]);
    world
}

fn murder(world: &mut World, victim: PersonId) -> Vec<Event> {
    let offender = player(world);
    world
        .apply(Command::RecordCrime(CrimeReport {
            kind: "murder".to_string(),
            offender,
            victim: Some(victim),
            place: Some(PlaceId(0)),
        }))
        .unwrap()
}

fn toward_player(world: &World, key: &str) -> u32 {
    world.hostility_toward(&id(key), &FactionId::PLAYER)
}

// ---- loading ------------------------------------------------------------

#[test]
fn roles_come_from_the_set_and_extras_replace_by_key() {
    let mut file = file();
    let klate = file
        .factions
        .iter_mut()
        .find(|f| f.key == "county-klate")
        .unwrap();
    klate.roles = vec![
        role("guard", false, 175, false, false),
        role("senate-voice", true, 200, false, false),
    ];
    let world = load(&file).unwrap();
    let klate = world.faction(&id("county-klate")).unwrap();
    let keys: Vec<&str> = klate.roles.iter().map(|r| r.key.key()).collect();
    assert_eq!(
        keys,
        ["prefect", "magistrate", "guard", "citizen", "senate-voice"]
    );
    assert_eq!(klate.role(&RoleId::new("guard")).unwrap().weight, 175);
    assert_eq!(klate.head_role(), RoleId::new("prefect"));
    assert_eq!(klate.default_role(), Some(&RoleId::new("citizen")));
    assert_eq!(klate.parent, Some(id("province-floyde")));
    assert_eq!(klate.kind, FactionKind::County);
    assert!(klate.active);
}

#[test]
fn a_faction_without_roles_still_has_a_head_role() {
    let world = load(&file()).unwrap();
    let ecumenci = world.faction(&FactionId::ECUMENCI).unwrap();
    assert_eq!(ecumenci.head_role(), RoleId::new("head"));
    assert!(ecumenci.role(&RoleId::new("head")).unwrap().unique);
}

/// A named way to spoil a factions file, for the loader to refuse.
type BadCase = (&'static str, Box<dyn Fn(&mut FactionsFile)>);

#[test]
fn the_loader_refuses_bad_trees_and_roles() {
    let cases: Vec<BadCase> = vec![
        (
            "unknown parent",
            Box::new(|f| f.factions.last_mut().unwrap().parent = Some("atlantis".into())),
        ),
        (
            "loop",
            Box::new(|f| {
                let umbara = f.factions.iter_mut().find(|e| e.key == "umbara").unwrap();
                umbara.parent = Some("county-klate".into());
            }),
        ),
        (
            "missing role set",
            Box::new(|f| f.factions.last_mut().unwrap().role_set = Some("nope".into())),
        ),
        (
            "two heads",
            Box::new(|f| {
                f.factions.last_mut().unwrap().roles =
                    vec![role("other-head", true, 100, true, false)]
            }),
        ),
        (
            "head not unique",
            Box::new(|f| {
                f.factions.last_mut().unwrap().roles = vec![role("patron", false, 100, true, false)]
            }),
        ),
        (
            "holder of a missing role",
            Box::new(|f| {
                f.factions.last_mut().unwrap().holders =
                    BTreeMap::from([("nope".to_string(), vec!["hest".to_string()])])
            }),
        ),
        (
            "two holders of a unique role",
            Box::new(|f| {
                f.factions.last_mut().unwrap().holders = BTreeMap::from([(
                    "patron".to_string(),
                    vec!["hest".to_string(), "syla".to_string()],
                )])
            }),
        ),
        (
            "share over 100",
            Box::new(|f| f.factions.last_mut().unwrap().parent_share = Some(101)),
        ),
    ];
    for (name, change) in cases {
        let mut file = file();
        change(&mut file);
        assert!(load(&file).is_err(), "{name} should be refused");
    }
}

#[test]
fn a_holder_must_be_a_member() {
    let mut file = file();
    let dane = file
        .factions
        .iter_mut()
        .find(|f| f.key == "line-dane")
        .unwrap();
    dane.holders = BTreeMap::from([("hylvaer".to_string(), vec!["hest".to_string()])]);
    assert!(matches!(load(&file), Err(DataError::FactionProblem { .. })));
}

#[test]
fn the_factions_file_round_trips_compactly() {
    let file = file();
    let text = factions_file_text(&file);
    let back: FactionsFile = ron::from_str(&text).unwrap();
    assert_eq!(back, file);
    // An Other faction writes none of the new fields.
    let player_entry = text.split("key: \"player\"").nth(1).unwrap();
    let player_entry = &player_entry[..player_entry.find("hostility").unwrap()];
    assert!(!player_entry.contains("kind"));
    assert!(!player_entry.contains("active"));
}

// ---- membership and roles -------------------------------------------------

#[test]
fn members_hold_the_default_role_and_count_as_within_ancestors() {
    let world = world();
    let hest = person(&world, "hest");
    assert_eq!(
        world.roles_of(hest, &id("county-klate")),
        [RoleId::new("citizen")]
    );
    assert!(world.is_within(hest, &id("county-klate")));
    assert!(world.is_within(hest, &id("province-floyde")));
    assert!(world.is_within(hest, &id("umbara")));
    assert!(!world.is_within(hest, &id("county-rythen")));
    assert!(world.roles_of(hest, &id("province-floyde")).is_empty());
}

#[test]
fn roles_are_assigned_and_removed_and_unique_roles_refuse_a_second() {
    let mut world = world();
    let hest = person(&world, "hest");
    let syla = person(&world, "syla");
    join(&mut world, syla, "county-klate", &[]);
    let klate = id("county-klate");
    let events = world
        .apply(Command::AssignRole {
            faction: klate.clone(),
            role: RoleId::new("guard"),
            person: hest,
        })
        .unwrap();
    assert_eq!(
        events,
        [Event::RoleAssigned {
            faction: klate.clone(),
            role: RoleId::new("guard"),
            person: hest
        }]
    );
    assert_eq!(world.roles_of(hest, &klate), [RoleId::new("guard")]);

    // The head role is the prefect, and names the head.
    world
        .apply(Command::AssignRole {
            faction: klate.clone(),
            role: RoleId::new("prefect"),
            person: hest,
        })
        .unwrap();
    assert_eq!(world.head_of(&klate), Some(hest));
    assert_eq!(world.holders(&klate, &RoleId::new("prefect")), [hest]);
    assert!(world.has_role(hest, &klate, &RoleId::new("prefect")));

    // A second holder of a unique role is refused.
    world
        .apply(Command::AssignRole {
            faction: klate.clone(),
            role: RoleId::new("senate-voice"),
            person: hest,
        })
        .unwrap();
    assert!(matches!(
        world.apply(Command::AssignRole {
            faction: klate.clone(),
            role: RoleId::new("senate-voice"),
            person: syla,
        }),
        Err(CommandError::RoleTaken { .. })
    ));

    world
        .apply(Command::RemoveRole {
            faction: klate.clone(),
            role: RoleId::new("guard"),
            person: hest,
        })
        .unwrap();
    assert!(!world.has_role(hest, &klate, &RoleId::new("guard")));
    assert!(matches!(
        world.apply(Command::RemoveRole {
            faction: klate.clone(),
            role: RoleId::new("guard"),
            person: hest,
        }),
        Err(CommandError::DoesNotHoldRole { .. })
    ));

    // Non-members and unknown roles are refused.
    let player = player(&world);
    assert!(matches!(
        world.apply(Command::AssignRole {
            faction: klate.clone(),
            role: RoleId::new("guard"),
            person: player,
        }),
        Err(CommandError::NotAMember { .. })
    ));
    assert!(matches!(
        world.apply(Command::AssignRole {
            faction: klate,
            role: RoleId::new("king"),
            person: hest,
        }),
        Err(CommandError::UnknownRole { .. })
    ));
}

#[test]
fn roles_and_crimes_survive_a_save() {
    let mut world = world();
    let hest = person(&world, "hest");
    world
        .apply(Command::AssignRole {
            faction: id("county-klate"),
            role: RoleId::new("guard"),
            person: hest,
        })
        .unwrap();
    murder(&mut world, hest);
    let text = ron::to_string(&world).unwrap();
    let back: World = ron::from_str(&text).unwrap();
    assert_eq!(back.role_holders, world.role_holders);
    assert_eq!(back.crimes, world.crimes);
    assert_eq!(back.factions, world.factions);
}

// ---- the active flag -----------------------------------------------------

#[test]
fn an_inactive_faction_records_nothing_and_comes_back_as_it_was() {
    let mut world = world();
    let hest = person(&world, "hest");
    let klate = id("county-klate");
    let events = world
        .apply(Command::SetFactionActive {
            faction: klate.clone(),
            active: false,
        })
        .unwrap();
    assert_eq!(
        events,
        [Event::FactionActiveChanged {
            faction: klate.clone(),
            active: false
        }]
    );
    assert!(!world.is_active(&klate));
    assert!(murder(&mut world, hest).is_empty());
    world
        .apply(Command::SetFactionActive {
            faction: klate.clone(),
            active: true,
        })
        .unwrap();
    assert_eq!(murder(&mut world, hest).len(), 1);
}

#[test]
fn grievance_passes_through_an_inactive_faction() {
    let mut world = world();
    let hest = person(&world, "hest");
    world
        .apply(Command::SetFactionActive {
            faction: id("province-floyde"),
            active: false,
        })
        .unwrap();
    murder(&mut world, hest);
    assert_eq!(toward_player(&world, "pynumbra-maphlia"), 50 - 5);
}

// ---- crimes ----------------------------------------------------------------

#[test]
fn killing_a_citizen_of_klate_climbs_the_tree_at_half_each_step() {
    let mut world = world();
    let hest = person(&world, "hest");
    let events = murder(&mut world, hest);
    assert_eq!(events.len(), 1);
    assert!(
        matches!(&events[0], Event::CrimeRecorded { faction, weight: 20, .. } if *faction == id("county-klate"))
    );
    assert_eq!(toward_player(&world, "county-klate"), 50 - 20);
    assert_eq!(toward_player(&world, "province-floyde"), 50 - 10);
    assert_eq!(toward_player(&world, "pynumbra-maphlia"), 50 - 5);
    assert_eq!(toward_player(&world, "umbara"), 50 - 2);
    // Only Klate records it.
    assert!(world.crimes.iter().all(|c| c.faction == id("county-klate")));
    // A sibling does not feel it.
    assert_eq!(toward_player(&world, "county-rythen"), 50);
    // The table itself is untouched.
    assert_eq!(
        world.base_hostility_toward(&id("county-klate"), &FactionId::PLAYER),
        50
    );
}

#[test]
fn killing_the_prefect_weighs_three_times() {
    let mut world = world();
    let hest = person(&world, "hest");
    world
        .apply(Command::SetFactionHead {
            faction: id("county-klate"),
            person: Some(hest),
        })
        .unwrap();
    murder(&mut world, hest);
    assert_eq!(toward_player(&world, "county-klate"), 0); // 50 - 60, clamped
    assert_eq!(toward_player(&world, "province-floyde"), 50 - 30);
    assert_eq!(toward_player(&world, "pynumbra-maphlia"), 50 - 15);
    assert_eq!(world.crimes[0].victim_role, Some(RoleId::new("prefect")));
    assert_eq!(world.crimes[0].weight, 60);
}

#[test]
fn a_crime_against_floyde_flows_down_but_is_recorded_only_by_floyde() {
    let mut world = world();
    let hest = person(&world, "hest");
    join(&mut world, hest, "province-floyde", &[]);
    world
        .apply(Command::SetFactionHead {
            faction: id("province-floyde"),
            person: Some(hest),
        })
        .unwrap();
    // Somewhere with no county, so only Floyde records it.
    world.places[0].county = None;
    murder(&mut world, hest);
    assert!(world
        .crimes
        .iter()
        .all(|c| c.faction == id("province-floyde")));
    assert_eq!(toward_player(&world, "province-floyde"), 0); // 50 - 80, clamped
    assert_eq!(
        world.grievance_up(&id("province-floyde"), &FactionId::PLAYER),
        80
    );
    assert_eq!(toward_player(&world, "county-klate"), 50 - 20);
    assert_eq!(toward_player(&world, "county-rythen"), 50 - 20);
    assert_eq!(toward_player(&world, "pynumbra-maphlia"), 50 - 40);
    assert_eq!(
        world.open_crimes_within(&id("county-klate"), player(&world)),
        0
    );
    assert_eq!(world.open_crimes_within(&id("umbara"), player(&world)), 1);
}

#[test]
fn hostility_fades_but_the_crime_stays_open() {
    let mut world = world();
    let hest = person(&world, "hest");
    murder(&mut world, hest);
    // Murder halves every 60 days.
    world.crimes[0].at -= 60 * 24;
    assert_eq!(toward_player(&world, "county-klate"), 50 - 10);
    world.crimes[0].at -= 60 * 24;
    assert_eq!(toward_player(&world, "county-klate"), 50 - 5);
    assert_eq!(world.crimes[0].status, CrimeStatus::Open);
    assert_eq!(
        world.open_crimes_within(&id("pynumbra-maphlia"), player(&world)),
        1
    );
}

#[test]
fn a_pardoned_crime_stops_counting_at_once() {
    let mut world = world();
    let hest = person(&world, "hest");
    murder(&mut world, hest);
    let events = world
        .apply(Command::ResolveCrime {
            id: CrimeId(0),
            status: CrimeStatus::Pardoned,
        })
        .unwrap();
    assert_eq!(
        events,
        [Event::CrimeResolved {
            id: CrimeId(0),
            status: CrimeStatus::Pardoned
        }]
    );
    assert_eq!(toward_player(&world, "county-klate"), 50);
    assert!(matches!(
        world.apply(Command::ResolveCrime {
            id: CrimeId(0),
            status: CrimeStatus::Paid,
        }),
        Err(CommandError::CrimeNotOpen(_))
    ));
}

#[test]
fn every_faction_of_the_victim_records_it_and_the_county_of_the_place_too() {
    let mut world = world();
    let hest = person(&world, "hest");
    join(&mut world, hest, "county-klate", &["line-jhoryll"]);
    // The crime happens in a place of Rythen.
    world.places[0].county = Some(id("county-rythen"));
    murder(&mut world, hest);
    let recorded: Vec<&str> = world.crimes.iter().map(|c| c.faction.key()).collect();
    assert_eq!(recorded, ["county-klate", "line-jhoryll", "county-rythen"]);
    // Rythen holds them an outsider; the Line a nivaer.
    assert_eq!(world.crimes[2].victim_role, None);
    assert_eq!(world.crimes[1].victim_role, Some(RoleId::new("nivaer")));
    assert_eq!(toward_player(&world, "county-rythen"), 50 - 20);
    // Floyde feels both counties: 10 + 10.
    assert_eq!(toward_player(&world, "province-floyde"), 50 - 20);
}

#[test]
fn a_crime_with_no_victim_is_recorded_by_the_county_alone() {
    let mut world = world();
    world.places[0].county = Some(id("county-klate"));
    let offender = player(&world);
    let events = world
        .apply(Command::RecordCrime(CrimeReport {
            kind: "theft".to_string(),
            offender,
            victim: None,
            place: Some(PlaceId(0)),
        }))
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(world.crimes[0].faction, id("county-klate"));
    assert_eq!(world.crimes[0].weight, 4);
}

#[test]
fn a_followers_crime_does_not_count_against_the_player() {
    let mut world = world();
    let hest = person(&world, "hest");
    let syla = person(&world, "syla");
    // Syla follows the party, as an Ecumenci.
    if let Some(sheet) = world.people[syla.0 as usize].sheet.as_mut() {
        sheet.primary = FactionId::ECUMENCI;
        sheet.secondary = vec![FactionId::PLAYER];
        sheet.role = Role::Npc {
            follower: true,
            attitude: 50,
        };
    }
    world
        .apply(Command::RecordCrime(CrimeReport {
            kind: "murder".to_string(),
            offender: syla,
            victim: Some(hest),
            place: Some(PlaceId(0)),
        }))
        .unwrap();
    assert_eq!(toward_player(&world, "county-klate"), 50);
    assert_eq!(
        world.hostility_toward(&id("county-klate"), &FactionId::ECUMENCI),
        50 - 20
    );
    // A follower who answers only to the player is charged to no one.
    if let Some(sheet) = world.people[syla.0 as usize].sheet.as_mut() {
        sheet.primary = FactionId::PLAYER;
        sheet.secondary = vec![];
    }
    assert_eq!(world.charged_to(syla), None);
}

#[test]
fn an_unknown_crime_kind_is_refused() {
    let mut world = world();
    let offender = player(&world);
    assert_eq!(
        world.apply(Command::RecordCrime(CrimeReport {
            kind: "heresy".to_string(),
            offender,
            victim: None,
            place: None,
        })),
        Err(CommandError::UnknownCrimeKind("heresy".to_string()))
    );
}

// ---- dialogue --------------------------------------------------------------

#[test]
fn dialogue_reads_roles_membership_activity_and_open_crimes() {
    let mut world = world();
    let hest = person(&world, "hest");
    let holds = |world: &World, c: Condition| c.holds(world, hest);
    assert!(holds(
        &world,
        Condition::HasRole {
            faction: id("county-klate"),
            role: RoleId::new("citizen")
        }
    ));
    assert!(holds(&world, Condition::IsWithin(id("pynumbra-maphlia"))));
    assert!(holds(&world, Condition::FactionActive(id("county-klate"))));
    let wanted = Condition::OpenCrimes {
        faction: id("pynumbra-maphlia"),
        cmp: Compare::AtLeast(1),
    };
    assert!(!holds(&world, wanted.clone()));
    let syla = person(&world, "syla");
    murder(&mut world, syla);
    assert!(holds(&world, wanted));
}
