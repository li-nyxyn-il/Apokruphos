//! Fates and wounds (combat spec C6): what the winner does with the fallen,
//! whether a side takes a yield, and the lasting wounds a fight leaves.

use std::collections::BTreeMap;
use varif_core::combat::{
    accepts_yield, pick_fate, ActorKey, AiProfile, Archetype, Cell, CombatEvent, Combatant,
    DamageKind, DefeatTable, Fate, FateRule, Fight, FightGrid, Order, Outcome, Plan, RangeBand,
    Severity, Side, Standing, Weapon, Wound, DOWNED_SEVERITY,
};
use varif_core::{
    load_world, load_world_with, parse_factions_file, time_on_foot, Command, CommandError, Event,
    Faction, FactionId, GameMinutes, ItemType, PersonId, World, BASE_HEALTH,
};

mod common;
use common::FIRST_LEG;

const FACTIONS: &str = include_str!("../../../data/factions.ron");

const A: ActorKey = ActorKey(1);
const B: ActorKey = ActorKey(2);
const C: ActorKey = ActorKey(3);

const CLUB: Weapon = Weapon {
    min: 70,
    max: 70,
    reach: RangeBand::Engaged,
    kind: DamageKind::Blunt,
    class: varif_core::combat::WeaponClass::Brawl,
    hit: 0,
};

// ---- the world -----------------------------------------------------------------

fn person(world: &World, key: &str) -> PersonId {
    let index = world
        .people
        .iter()
        .position(|p| p.key == key)
        .expect("the person should exist");
    PersonId(index as u32)
}

fn walk(world: &mut World, stop: &str) {
    let to = world.find_place(stop).unwrap();
    while world.party_at != to || world.journey.is_some() {
        let left = world
            .journey
            .map(|journey| journey.left())
            .unwrap_or_else(|| world.road_between(world.party_at, to).unwrap().length);
        world
            .apply(Command::Travel {
                to,
                time: time_on_foot(left).min(GameMinutes::from_hours(8)),
            })
            .unwrap();
    }
}

/// The party in Yhlgrym, standing with Jhonnohj.
fn with_jhonnohj() -> (World, PersonId) {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    walk(&mut world, "falls");
    walk(&mut world, "yhlgrym");
    let jhonnohj = person(&world, "jhonnohj");
    let site = world.person(jhonnohj).unwrap().site.unwrap();
    if world.party_site != Some(site) {
        world.apply(Command::Walk { to: site }).unwrap();
    }
    (world, jhonnohj)
}

fn health(world: &mut World, id: PersonId) -> &mut u32 {
    &mut world.people[id.index()].sheet.as_mut().unwrap().health
}

/// The player attacks a Jhonnohj with 1 health and plays the fight out: the
/// party wins and Jhonnohj's fate waits.
fn jhonnohj_beaten() -> (World, PersonId) {
    let (mut world, jhonnohj) = with_jhonnohj();
    *health(&mut world, jhonnohj) = 1;
    world
        .apply(Command::BeginFight { person: jhonnohj })
        .unwrap();
    let events = world.apply(Command::AutoResolve).unwrap();
    assert!(
        events.contains(&Event::FatesDue {
            fighters: vec![ActorKey::person("jhonnohj")]
        }),
        "{events:?}"
    );
    (world, jhonnohj)
}

fn crimes(world: &World, kind: &str) -> usize {
    world.crimes.iter().filter(|c| c.kind == kind).count()
}

#[test]
fn a_won_fight_waits_for_the_fates() {
    let (mut world, jhonnohj) = jhonnohj_beaten();
    let key = ActorKey::person("jhonnohj");
    let active = world.fight.as_ref().expect("the fight waits");
    assert_eq!(active.fight.outcome, Some(Outcome::Won(Side::PARTY)));
    assert!(active.fates_due.contains(&key));

    // No more rounds, nothing else, and no fate for anyone else.
    assert!(matches!(
        world.apply(Command::SubmitPlans {
            plans: BTreeMap::new()
        }),
        Err(CommandError::BadPlan(_))
    ));
    assert_eq!(world.apply(Command::Step), Err(CommandError::InFight));
    let player = ActorKey::person(&world.people[world.player_id().unwrap().index()].key);
    assert_eq!(
        world.apply(Command::ChooseFate {
            fighter: player,
            fate: Fate::Kill
        }),
        Err(CommandError::NoFateDue(player))
    );

    // A wait is saved like a round.
    let reloaded = World::from_ron(&world.to_ron().unwrap()).unwrap();
    assert_eq!(reloaded.fight, world.fight);

    let events = world
        .apply(Command::ChooseFate {
            fighter: key,
            fate: Fate::Leave,
        })
        .unwrap();
    assert!(events.contains(&Event::Spared {
        person: jhonnohj,
        by: world.player_id()
    }));
    assert!(events.iter().any(|e| matches!(e, Event::FightEnded { .. })));
    assert!(world.fight.is_none());
    let left = world.person(jhonnohj).unwrap();
    assert!(!left.dead);
    assert_eq!(left.sheet.as_ref().unwrap().health, 1);
}

#[test]
fn killing_the_one_you_attacked_is_murder() {
    let (mut world, jhonnohj) = jhonnohj_beaten();
    let events = world
        .apply(Command::ChooseFate {
            fighter: ActorKey::person("jhonnohj"),
            fate: Fate::Kill,
        })
        .unwrap();
    assert!(events.contains(&Event::Killed {
        person: jhonnohj,
        by: world.player_id()
    }));
    assert!(world.person(jhonnohj).unwrap().dead);
    assert_eq!(crimes(&world, "murder"), 1);
}

#[test]
fn killing_the_one_who_attacked_you_is_no_murder() {
    let (mut world, jhonnohj) = with_jhonnohj();
    *health(&mut world, jhonnohj) = 1;
    world
        .apply(Command::SetHostility {
            from: FactionId::ECUMENCI,
            toward: FactionId::PLAYER,
            index: 1,
        })
        .unwrap();
    world.apply(Command::Interact { person: jhonnohj }).unwrap();
    world.apply(Command::AutoResolve).unwrap();
    world
        .apply(Command::ChooseFate {
            fighter: ActorKey::person("jhonnohj"),
            fate: Fate::Kill,
        })
        .unwrap();
    assert!(world.person(jhonnohj).unwrap().dead);
    assert_eq!(crimes(&world, "murder"), 0);
}

#[test]
fn robbing_takes_the_copper_and_is_theft() {
    let (mut world, jhonnohj) = jhonnohj_beaten();
    let player = world.player_id().unwrap();
    world.people[jhonnohj.index()]
        .sheet
        .as_mut()
        .unwrap()
        .carry(varif_core::Item::supply(ItemType::Copper, 12));
    let before = world
        .person(player)
        .unwrap()
        .sheet
        .as_ref()
        .unwrap()
        .holding(ItemType::Copper);
    let events = world
        .apply(Command::ChooseFate {
            fighter: ActorKey::person("jhonnohj"),
            fate: Fate::Rob,
        })
        .unwrap();
    assert!(events.contains(&Event::Robbed {
        person: jhonnohj,
        by: Some(player),
        copper: 12,
        goods: Vec::new(),
        horses: Vec::new(),
    }));
    let sheet = |id: PersonId| world.person(id).unwrap().sheet.as_ref().unwrap();
    assert_eq!(sheet(jhonnohj).holding(ItemType::Copper), 0);
    assert_eq!(sheet(player).holding(ItemType::Copper), before + 12);
    assert_eq!(crimes(&world, "theft"), 1);
}

#[test]
fn a_bandit_can_be_killed_and_robbed_with_no_crime() {
    let (mut world, jhonnohj) = with_jhonnohj();
    *health(&mut world, jhonnohj) = 1;
    world.people[jhonnohj.index()]
        .sheet
        .as_mut()
        .unwrap()
        .primary = FactionId::BANDIT;
    world
        .apply(Command::BeginFight { person: jhonnohj })
        .unwrap();
    // A raider would run; this one stands, so the party can beat it.
    let ai = &mut world.fight.as_mut().unwrap().fight.ai;
    let profile = ai.profiles.get_mut(&ActorKey::person("jhonnohj")).unwrap();
    profile.archetype = Archetype::Guard;
    profile.morale = 100;
    world.apply(Command::AutoResolve).unwrap();
    world
        .apply(Command::ChooseFate {
            fighter: ActorKey::person("jhonnohj"),
            fate: Fate::Kill,
        })
        .unwrap();
    assert_eq!(crimes(&world, "murder") + crimes(&world, "assault"), 0);
}

#[test]
fn a_beaten_party_gets_its_fates_from_the_winner() {
    let (mut world, jhonnohj) = with_jhonnohj();
    let party: Vec<PersonId> = (0..world.people.len())
        .map(|i| PersonId(i as u32))
        .filter(|id| world.person(*id).unwrap().in_party)
        .collect();
    for id in &party {
        *health(&mut world, *id) = 1;
    }
    world
        .apply(Command::BeginFight { person: jhonnohj })
        .unwrap();
    // Jhonnohj's side may Kill no one: the player is robbed. A companion is
    // never taken without the player, so theirs are left.
    world.fight.as_mut().unwrap().fight.ai.defeat.insert(
        Side(1),
        DefeatTable {
            player: FateRule {
                allowed: vec![Fate::Rob],
                default: Fate::Rob,
            },
            followers: FateRule {
                allowed: vec![Fate::Capture],
                default: Fate::Capture,
            },
        },
    );
    let events = world.apply(Command::AutoResolve).unwrap();
    let ended = events
        .iter()
        .position(|e| matches!(e, Event::FightEnded { .. }));
    assert!(ended.is_some(), "the party's fates need no choice");
    assert!(world.fight.is_none());
    let player = world.player_id().unwrap();
    for e in &events {
        match e {
            Event::Robbed { person, by, .. } => {
                assert_eq!(*person, player);
                assert_eq!(*by, Some(jhonnohj));
            }
            Event::Spared { person, .. } => assert_ne!(*person, player),
            Event::Captured { .. } | Event::Killed { .. } => panic!("not theirs to do: {e:?}"),
            _ => {}
        }
    }
    assert!(events.iter().any(|e| matches!(e, Event::Robbed { .. })));
    assert!(!world.is_held());
    for id in party {
        assert!(!world.person(id).unwrap().dead);
    }
}

// ---- the defeat table --------------------------------------------------------------

#[test]
fn bandits_rob_by_default_others_go_by_the_placeholder_or_their_parents_table() {
    let file = parse_factions_file(FACTIONS).unwrap();
    let mut world = load_world(FIRST_LEG).unwrap();
    for faction in world.factions.iter_mut() {
        if let Some(entry) = file.factions.iter().find(|e| e.key == faction.id.key()) {
            faction.defeat = entry.defeat.clone();
        }
    }
    let bandit = world.defeat_table(&FactionId::BANDIT);
    assert_eq!(bandit.player.default, Fate::Rob);
    assert!(!bandit.player.allowed.contains(&Fate::Kill));
    assert_eq!(
        world.defeat_table(&FactionId::ECUMENCI),
        DefeatTable::default()
    );
    assert_eq!(DefeatTable::default().player.default, Fate::Leave);

    // A faction without a table takes its parent's.
    let mut realm = Faction::new(FactionId::new("realm"), "Realm", false);
    realm.defeat = Some(DefeatTable {
        player: FateRule {
            allowed: vec![Fate::Capture, Fate::Kill],
            default: Fate::Capture,
        },
        followers: FateRule {
            allowed: vec![Fate::Kill],
            default: Fate::Kill,
        },
    });
    let mut march = Faction::new(FactionId::new("march"), "March", false);
    march.parent = Some(FactionId::new("realm"));
    world.factions.extend([realm, march]);
    let table = world.defeat_table(&FactionId::new("march"));
    assert_eq!(table.player.default, Fate::Capture);
    assert_eq!(table.followers.default, Fate::Kill);
}

#[test]
fn a_table_whose_default_is_not_allowed_is_refused() {
    let text = r#"(
        factions: [
            (key: "player", name: "Player"),
            (key: "realm", name: "Realm", defeat: Some((
                player: (allowed: [Rob], default: Kill),
                followers: (allowed: [Rob], default: Rob),
            ))),
        ],
    )"#;
    let error = load_world_with(FIRST_LEG, Some(text), &[]).unwrap_err();
    assert!(error.to_string().contains("defeat table"), "{error}");
    // The real file reads and its table is good.
    let file = parse_factions_file(FACTIONS).unwrap();
    let bandit = file.factions.iter().find(|f| f.key == "bandit").unwrap();
    assert_eq!(bandit.defeat.as_ref().unwrap().problem(), None);
}

// ---- drawing a fate -------------------------------------------------------------------

fn fighter(key: ActorKey, side: u8, x: i32, y: i32) -> Combatant {
    let mut f = Combatant::new(key, Side(side), Cell::new(x, y));
    f.weapon = CLUB;
    f
}

fn field() -> FightGrid {
    let mut grid = FightGrid::open(12, 12);
    for y in 0..12 {
        grid.exits.insert(Cell::new(0, y));
    }
    grid
}

#[test]
fn a_drawn_fate_keeps_mostly_to_the_default_and_only_to_the_allowed() {
    let rule = FateRule {
        allowed: vec![Fate::Rob, Fate::Leave, Fate::Capture],
        default: Fate::Leave,
    };
    let mut counts: BTreeMap<Fate, u32> = BTreeMap::new();
    for seed in 0..400 {
        let f = Fight::new(0, seed, field(), [fighter(A, 0, 2, 2)]);
        let fate = pick_fate(&f, A, &rule);
        assert_eq!(
            fate,
            pick_fate(&f, A, &rule),
            "the same fight, the same fate"
        );
        *counts.entry(fate).or_default() += 1;
    }
    assert!(!counts.contains_key(&Fate::Kill));
    let leave = counts[&Fate::Leave];
    assert!((240..=320).contains(&leave), "{counts:?}");
    assert!(counts[&Fate::Rob] > 0 && counts[&Fate::Capture] > 0);

    let only = FateRule {
        allowed: vec![Fate::Kill],
        default: Fate::Kill,
    };
    let f = Fight::new(0, 3, field(), [fighter(A, 0, 2, 2)]);
    assert_eq!(pick_fate(&f, A, &only), Fate::Kill);
}

// ---- yields --------------------------------------------------------------------------

fn lethal() -> DefeatTable {
    let kill = FateRule {
        allowed: vec![Fate::Kill],
        default: Fate::Kill,
    };
    DefeatTable {
        player: kill.clone(),
        followers: kill,
    }
}

/// A, the party's leader, against raiders B and C.
fn outmatched(seed: u64) -> Fight {
    let mut f = Fight::new(
        0,
        seed,
        field(),
        [
            fighter(A, 0, 4, 4),
            fighter(B, 1, 5, 4),
            fighter(C, 1, 5, 5),
        ],
    );
    let mut lead = AiProfile::new(Archetype::Brawler, 60, Cell::new(4, 4));
    lead.leader = true;
    f.ai.profiles.insert(A, lead);
    for key in [B, C] {
        let post = f.fighter(key).unwrap().cell;
        f.ai.profiles
            .insert(key, AiProfile::new(Archetype::Raider, 80, post));
    }
    f
}

#[test]
fn a_killing_side_sometimes_refuses_and_the_refused_fight_on() {
    let (mut taken, mut refused) = (0, 0);
    for seed in 0..60 {
        let mut f = outmatched(seed);
        f.ai.defeat.insert(Side(1), lethal());
        if accepts_yield(&f, Side(1), A, 1) {
            taken += 1;
            continue;
        }
        refused += 1;
        // In a round, a refused yield leaves the fighter on its feet.
        let plans: BTreeMap<ActorKey, Plan> = [
            (A, Plan::of([Order::Yield])),
            (B, Plan::of([Order::Hold])),
            (C, Plan::of([Order::Hold])),
        ]
        .into();
        let events = f.resolve_round(&plans).unwrap();
        assert!(events.contains(&CombatEvent::YieldRefused {
            actor: A,
            by: Side(1)
        }));
        assert_eq!(f.fighter(A).unwrap().standing, Standing::Up);
    }
    assert!(
        taken > 0 && refused > taken,
        "{taken} taken, {refused} refused"
    );
}

#[test]
fn who_takes_a_yield() {
    for seed in 0..20 {
        // A side that means no harm takes it.
        let f = outmatched(seed);
        assert!(accepts_yield(&f, Side(1), A, 1));

        // A killing side that is losing takes it: C is down, so one raider
        // faces A and two allies.
        let mut f = outmatched(seed);
        f.ai.defeat.insert(Side(1), lethal());
        f.fighters.get_mut(&C).unwrap().standing = Standing::Downed;
        for (key, y) in [(ActorKey(8), 2), (ActorKey(9), 3)] {
            f.fighters.insert(key, fighter(key, 0, 3, y));
        }
        assert!(accepts_yield(&f, Side(1), A, 1));

        // So does a calm one: guards are not aggressive.
        let mut f = outmatched(seed);
        f.ai.defeat.insert(Side(1), lethal());
        for key in [B, C] {
            f.ai.profiles.get_mut(&key).unwrap().archetype = Archetype::Guard;
        }
        assert!(accepts_yield(&f, Side(1), A, 1));

        // Hunting animals never take one, and the party always does.
        let mut f = outmatched(seed);
        for key in [B, C] {
            f.ai.profiles.get_mut(&key).unwrap().archetype = Archetype::PackHunter;
        }
        assert!(!accepts_yield(&f, Side(1), A, 1));
        assert!(accepts_yield(&f, Side::PARTY, B, 1));
    }
}

// ---- wounds ----------------------------------------------------------------------------

#[test]
fn wounds_go_by_the_hit_and_heal_by_resilience() {
    assert_eq!(Severity::for_hit(24), None);
    assert_eq!(Severity::for_hit(25), Some(Severity::Light));
    assert_eq!(Severity::for_hit(40), Some(Severity::Serious));
    assert_eq!(Severity::for_hit(60), Some(Severity::Grave));
    assert_eq!(Severity::Serious.heal_days(100), 10);
    assert_eq!(
        Severity::Serious.heal_days(50),
        10,
        "low resilience is no slower"
    );
    assert_eq!(Severity::Serious.heal_days(200), 5);
    assert_eq!(Severity::Light.heal_days(1000), 1);
}

#[test]
fn a_hard_hit_wounds_and_going_down_wounds_again() {
    let mut f = Fight::new(0, 1, field(), [fighter(A, 0, 4, 4), fighter(B, 1, 5, 4)]);
    f.fighters.get_mut(&B).unwrap().weapon = Weapon::FISTS;
    let plans: BTreeMap<ActorKey, Plan> = [(
        A,
        Plan::of(
            [Order::Attack {
                target: B,
                heavy: false,
            }; 3],
        ),
    )]
    .into();
    let events = f.resolve_round(&plans).unwrap();
    let hits = events
        .iter()
        .filter(|e| matches!(e, CombatEvent::AttackResolved { hit: true, .. }))
        .count();
    let b = f.fighter(B).unwrap();
    let mut expected = vec![Severity::Grave; hits];
    if b.standing == Standing::Downed {
        expected.push(DOWNED_SEVERITY);
    }
    assert!(hits > 0);
    assert_eq!(b.wounds, expected);
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, CombatEvent::Wounded { actor, .. } if *actor == B))
            .count(),
        expected.len()
    );
}

#[test]
fn a_fight_leaves_its_wounds_on_the_sheet_and_they_heal_over_days() {
    let (mut world, jhonnohj) = jhonnohj_beaten();
    world
        .apply(Command::ChooseFate {
            fighter: ActorKey::person("jhonnohj"),
            fate: Fate::Leave,
        })
        .unwrap();
    let sheet = world.person(jhonnohj).unwrap().sheet.clone().unwrap();
    assert!(sheet
        .wounds
        .contains(&Wound::new(DOWNED_SEVERITY, sheet.resilience)));
    let penalty: u32 = sheet.wounds.iter().map(|w| w.severity.penalty()).sum();
    assert_eq!(sheet.max_health(), BASE_HEALTH - penalty);
    assert!(sheet.health <= sheet.max_health());

    // Each midnight takes a day off; the longest closes last.
    let longest = sheet.wounds.iter().map(|w| w.days_left).max().unwrap();
    let mut healed = Vec::new();
    for _ in 0..longest {
        let moved = world.advance(24 * 60, varif_core::AdvanceKind::Spend);
        healed.extend(moved.events.into_iter().filter_map(|e| match e {
            Event::WoundHealed { person, severity } if person == jhonnohj => Some(severity),
            _ => None,
        }));
    }
    assert_eq!(healed.len(), sheet.wounds.len());
    let after = world.person(jhonnohj).unwrap().sheet.as_ref().unwrap();
    assert!(after.wounds.is_empty());
    assert_eq!(after.max_health(), BASE_HEALTH);
}

#[test]
fn a_restore_stops_at_the_wounded_maximum() {
    let mut sheet = world_sheet();
    sheet.wounds.push(Wound::new(Severity::Grave, 100));
    sheet.health = 10;
    let mut restore = varif_core::Item::goods("Salve", 1);
    restore.effects.push(varif_core::Effect {
        kind: varif_core::EffectKind::Use,
        payload: varif_core::EffectPayload::RestoreHealth { amount: 500 },
    });
    sheet.carry(restore);
    let mut world = load_world(FIRST_LEG).unwrap();
    let player = world.player_id().unwrap();
    world.people[player.index()].sheet = Some(sheet);
    world
        .apply(Command::Use {
            item: "Salve".into(),
        })
        .unwrap();
    let after = world.person(player).unwrap().sheet.as_ref().unwrap();
    assert_eq!(after.health, BASE_HEALTH - Severity::Grave.penalty());
}

fn world_sheet() -> varif_core::Character {
    let world = load_world(FIRST_LEG).unwrap();
    world
        .person(world.player_id().unwrap())
        .unwrap()
        .sheet
        .clone()
        .unwrap()
}

#[test]
fn an_old_sheet_has_no_wounds() {
    let sheet = world_sheet();
    let text = ron::to_string(&sheet).unwrap();
    assert!(!text.contains("wounds"));
    let back: varif_core::Character = ron::from_str(&text).unwrap();
    assert!(back.wounds.is_empty());
}

#[test]
fn a_wounded_fighter_starts_with_the_wounded_maximum() {
    let mut sheet = world_sheet();
    sheet.wounds.push(Wound::new(Severity::Grave, 100));
    sheet.health = sheet.max_health();
    let fighter = Combatant::from_sheet(ActorKey(1), Side::PARTY, Cell::new(0, 0), &sheet);
    assert_eq!(fighter.max_health, BASE_HEALTH - Severity::Grave.penalty());
    assert_eq!(fighter.health, fighter.max_health);
}
