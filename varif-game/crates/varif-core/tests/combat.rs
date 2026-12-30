//! The combat round resolver (combat spec C1): moves, end-of-round cells,
//! strikes, conditions, fleeing and determinism.

use std::collections::BTreeMap;
use varif_core::combat::{
    fnv1a64, to_hit, ActorKey, Cell, CombatEvent, Combatant, DamageKind, Fight, FightGrid, Order,
    Outcome, Plan, PlanError, RangeBand, Side, Standing, Trigger, Weapon, WhiffReason,
};
use varif_core::{load_world, Effect, EffectKind, EffectPayload, EquipSlot, Equipped, Item, World};

mod common;
use common::FIRST_LEG;

const A: ActorKey = ActorKey(1);
const B: ActorKey = ActorKey(2);
const C: ActorKey = ActorKey(3);
const D: ActorKey = ActorKey(4);

const SWORD: Weapon = Weapon {
    min: 10,
    max: 20,
    reach: RangeBand::Engaged,
    kind: DamageKind::Cut,
    class: varif_core::combat::WeaponClass::Blade,
    hit: 0,
};

const BOW: Weapon = Weapon {
    min: 8,
    max: 12,
    reach: RangeBand::Far,
    kind: DamageKind::Pierce,
    class: varif_core::combat::WeaponClass::Bow,
    hit: 0,
};

fn fighter(key: ActorKey, side: u8, x: i32, y: i32) -> Combatant {
    Combatant::new(key, Side(side), Cell::new(x, y))
}

fn fight(seed: u64, fighters: Vec<Combatant>) -> Fight {
    Fight::new(0, seed, FightGrid::open(12, 12), fighters)
}

fn plans(list: &[(ActorKey, Plan)]) -> BTreeMap<ActorKey, Plan> {
    list.iter().cloned().collect()
}

fn cell_of(fight: &Fight, key: ActorKey) -> Cell {
    fight.fighter(key).unwrap().cell
}

fn tile(x: i32, y: i32) -> Order {
    Order::MoveToTile {
        cell: Cell::new(x, y),
    }
}

fn blocked(events: &[CombatEvent]) -> Vec<(ActorKey, Cell)> {
    events
        .iter()
        .filter_map(|e| match e {
            CombatEvent::MoveBlocked { actor, cell } => Some((*actor, *cell)),
            _ => None,
        })
        .collect()
}

/// A brawl with a bit of everything, for the determinism tests.
fn brawl(seed: u64, order: &[usize]) -> (Fight, Vec<Vec<CombatEvent>>) {
    let mut all = vec![
        Combatant {
            weapon: SWORD,
            ..fighter(A, 0, 1, 1)
        },
        Combatant {
            weapon: BOW,
            ..fighter(B, 0, 0, 5)
        },
        Combatant {
            weapon: SWORD,
            armour: 2,
            ..fighter(C, 1, 6, 2)
        },
        fighter(D, 1, 7, 6),
    ];
    let picked: Vec<Combatant> = order.iter().map(|&i| all[i].clone()).collect();
    all.clear();
    let mut fight = fight(seed, picked);
    let mut log = Vec::new();
    for _ in 0..8 {
        if fight.outcome.is_some() {
            break;
        }
        let up = |k: ActorKey, f: &Fight| f.fighter(k).is_some_and(Combatant::is_up);
        let mut list = Vec::new();
        if up(A, &fight) {
            list.push((
                A,
                Plan::of([
                    Order::MoveToActor {
                        target: C,
                        band: RangeBand::Engaged,
                    },
                    Order::Attack {
                        target: C,
                        heavy: false,
                    },
                ])
                .when(Trigger::HealthBelow { percent: 30 }, Order::Defend),
            ));
        }
        if up(B, &fight) {
            let target = if up(D, &fight) { D } else { C };
            list.push((
                B,
                Plan::of([
                    Order::Attack {
                        target,
                        heavy: false,
                    },
                    Order::Attack {
                        target,
                        heavy: false,
                    },
                ]),
            ));
        }
        if up(C, &fight) {
            list.push((
                C,
                Plan::of([
                    Order::MoveToActor {
                        target: A,
                        band: RangeBand::Engaged,
                    },
                    Order::Attack {
                        target: A,
                        heavy: true,
                    },
                ]),
            ));
        }
        if up(D, &fight) {
            list.push((
                D,
                Plan::of([Order::MoveToActor {
                    target: B,
                    band: RangeBand::Engaged,
                }])
                .when(
                    Trigger::EnemyEngaged,
                    Order::Attack {
                        target: B,
                        heavy: false,
                    },
                ),
            ));
        }
        // Plans are given in reverse insertion order too, to show that the
        // order of the map's construction does not matter.
        let mut reversed = BTreeMap::new();
        for (k, p) in list.into_iter().rev() {
            reversed.insert(k, p);
        }
        log.push(fight.resolve_round(&reversed).unwrap());
    }
    (fight, log)
}

/// The same seed and plans give the same log and the same fight, in
/// whatever order the fighters are listed; another seed gives another fight.
#[test]
fn a_brawl_depends_on_its_seed_and_plans_alone() {
    let (fight_a, log_a) = brawl(5, &[0, 1, 2, 3]);
    for order in [[0, 1, 2, 3], [3, 2, 1, 0], [2, 0, 3, 1], [1, 3, 0, 2]] {
        let (fight_b, log_b) = brawl(5, &order);
        assert_eq!(log_a, log_b, "{order:?}");
        assert_eq!(fight_a, fight_b, "{order:?}");
    }

    let logs: Vec<_> = (0..8).map(|seed| brawl(seed, &[0, 1, 2, 3]).1).collect();
    assert!(logs.iter().any(|log| log != &logs[0]));
}

#[test]
fn a_golden_brawl_keeps_its_log() {
    // If this fails, the rules or the draws changed. Check the change was
    // meant, then update the hash (and bump COMBAT_RNG_VERSION if the draws
    // changed).
    let (_, log) = brawl(2026, &[0, 1, 2, 3]);
    let text = ron::to_string(&log).unwrap();
    assert_eq!(fnv1a64(text.as_bytes()), GOLDEN_BRAWL, "{text}");
}

const GOLDEN_BRAWL: u64 = 1_729_428_482_597_018_608;

/// Two fighters can swap cells, and three can rotate, with no one blocked.
#[test]
fn fighters_can_swap_and_rotate_cells() {
    let mut swap = fight(1, vec![fighter(A, 0, 3, 3), fighter(B, 0, 4, 3)]);
    let events = swap
        .resolve_round(&plans(&[
            (A, Plan::of([tile(4, 3)])),
            (B, Plan::of([tile(3, 3)])),
        ]))
        .unwrap();
    assert!(blocked(&events).is_empty());
    assert_eq!(cell_of(&swap, A), Cell::new(4, 3));
    assert_eq!(cell_of(&swap, B), Cell::new(3, 3));

    let mut rotate = fight(
        1,
        vec![
            fighter(A, 0, 3, 3),
            fighter(B, 0, 4, 3),
            fighter(C, 0, 4, 4),
        ],
    );
    rotate
        .resolve_round(&plans(&[
            (A, Plan::of([tile(4, 3)])),
            (B, Plan::of([tile(4, 4)])),
            (C, Plan::of([tile(3, 3)])),
        ]))
        .unwrap();
    assert_eq!(cell_of(&rotate, A), Cell::new(4, 3));
    assert_eq!(cell_of(&rotate, B), Cell::new(4, 4));
    assert_eq!(cell_of(&rotate, C), Cell::new(3, 3));
}

#[test]
fn a_fighter_who_stays_put_keeps_their_cell() {
    let mut fight = fight(1, vec![fighter(A, 0, 3, 0), fighter(B, 1, 0, 0)]);
    let events = fight
        .resolve_round(&plans(&[(B, Plan::of([tile(3, 0)]))]))
        .unwrap();
    assert_eq!(cell_of(&fight, A), Cell::new(3, 0));
    assert_eq!(cell_of(&fight, B), Cell::new(2, 0));
    assert_eq!(blocked(&events), vec![(B, Cell::new(2, 0))]);
}

#[test]
fn two_movers_for_one_cell_settle_the_same_way_every_time() {
    let run = |seed| {
        let mut fight = fight(seed, vec![fighter(A, 0, 0, 0), fighter(B, 1, 4, 0)]);
        let events = fight
            .resolve_round(&plans(&[
                (A, Plan::of([tile(2, 0)])),
                (B, Plan::of([tile(2, 0)])),
            ]))
            .unwrap();
        (cell_of(&fight, A), cell_of(&fight, B), blocked(&events))
    };
    let mut winners = Vec::new();
    for seed in 0..32 {
        let (a, b, lost) = run(seed);
        assert_eq!(run(seed), (a, b, lost.clone()));
        assert_eq!(lost.len(), 1);
        if a == Cell::new(2, 0) {
            assert_eq!(b, Cell::new(3, 0));
            winners.push(A);
        } else {
            assert_eq!(a, Cell::new(1, 0));
            assert_eq!(b, Cell::new(2, 0));
            winners.push(B);
        }
    }
    // The tie-break is a keyed draw, so neither key always wins.
    assert!(winners.contains(&A) && winners.contains(&B));
}

#[test]
fn a_late_mover_with_momentum_takes_the_cell_from_an_early_arrival() {
    // A reaches (2,0) after two sub-steps and stands there. B is two cells
    // away and starts by holding, so it is still moving in the last
    // sub-step when it enters (2,0).
    let mut fight = fight(3, vec![fighter(A, 0, 0, 0), fighter(B, 1, 4, 0)]);
    let events = fight
        .resolve_round(&plans(&[
            (A, Plan::of([tile(2, 0)])),
            (
                B,
                Plan::of([
                    Order::Hold,
                    Order::Hold,
                    Order::Hold,
                    Order::Hold,
                    tile(2, 0),
                ]),
            ),
        ]))
        .unwrap();
    assert_eq!(cell_of(&fight, B), Cell::new(2, 0));
    assert_eq!(cell_of(&fight, A), Cell::new(1, 0));
    assert_eq!(blocked(&events), vec![(A, Cell::new(1, 0))]);
}

#[test]
fn a_melee_strike_on_a_target_that_left_misses() {
    let mut fight = fight(
        4,
        vec![
            Combatant {
                weapon: SWORD,
                ..fighter(A, 0, 3, 3)
            },
            fighter(B, 1, 4, 3),
        ],
    );
    let events = fight
        .resolve_round(&plans(&[
            (
                A,
                Plan::of([Order::Attack {
                    target: B,
                    heavy: false,
                }]),
            ),
            (B, Plan::of([tile(8, 3)])),
        ]))
        .unwrap();
    assert!(events.contains(&CombatEvent::StrikeWhiffed {
        attacker: A,
        target: B,
        reason: WhiffReason::OutOfReach,
    }));
    assert_eq!(fight.fighter(B).unwrap().health, 100);
}

#[test]
fn a_shot_still_hits_a_target_that_moved_inside_the_band() {
    // Find a seed where the shot hits; the point is that it is rolled at all.
    let rolled = (0..20).any(|seed| {
        let mut fight = fight(
            seed,
            vec![
                Combatant {
                    weapon: BOW,
                    ..fighter(A, 0, 0, 0)
                },
                fighter(B, 1, 5, 0),
            ],
        );
        let events = fight
            .resolve_round(&plans(&[
                (
                    A,
                    Plan::of([Order::Attack {
                        target: B,
                        heavy: false,
                    }]),
                ),
                (B, Plan::of([tile(6, 1)])),
            ]))
            .unwrap();
        events.iter().any(|e| {
            matches!(e, CombatEvent::AttackResolved { attacker: A, hit: true, damage, .. } if *damage > 0)
        })
    });
    assert!(rolled);
}

#[test]
fn chase_then_strike() {
    let mut fight = fight(
        11,
        vec![
            Combatant {
                weapon: SWORD,
                ..fighter(A, 0, 0, 0)
            },
            fighter(B, 1, 3, 0),
        ],
    );
    let events = fight
        .resolve_round(&plans(&[(
            A,
            Plan::of([
                Order::MoveToActor {
                    target: B,
                    band: RangeBand::Engaged,
                },
                Order::Attack {
                    target: B,
                    heavy: false,
                },
            ]),
        )]))
        .unwrap();
    assert_eq!(cell_of(&fight, A), Cell::new(2, 0));
    assert!(events.iter().any(|e| matches!(
        e,
        CombatEvent::AttackResolved {
            attacker: A,
            target: B,
            ..
        }
    )));
}

#[test]
fn bodies_do_not_block_a_path() {
    // B stands in the way; A walks through B's cell and ends beyond it.
    let mut fight = fight(1, vec![fighter(A, 0, 0, 0), fighter(B, 1, 1, 0)]);
    fight
        .resolve_round(&plans(&[(A, Plan::of([tile(3, 0)]))]))
        .unwrap();
    assert_eq!(cell_of(&fight, A), Cell::new(3, 0));
    assert_eq!(cell_of(&fight, B), Cell::new(1, 0));
}

#[test]
fn a_fight_runs_to_a_downed_loser() {
    let mut fight = fight(
        21,
        vec![
            Combatant {
                weapon: SWORD,
                ..fighter(A, 0, 0, 0)
            },
            Combatant {
                health: 15,
                ..fighter(B, 1, 1, 0)
            },
        ],
    );
    let mut all = Vec::new();
    for _ in 0..30 {
        if fight.outcome.is_some() {
            break;
        }
        let attack = Order::Attack {
            target: B,
            heavy: false,
        };
        let events = fight
            .resolve_round(&plans(&[(A, Plan::of([attack, attack, attack]))]))
            .unwrap();
        all.extend(events);
    }
    assert_eq!(fight.outcome, Some(Outcome::Won(Side(0))));
    assert_eq!(fight.fighter(B).unwrap().standing, Standing::Downed);
    assert!(all.contains(&CombatEvent::Downed { actor: B }));
    assert!(matches!(all.last(), Some(CombatEvent::FightOver { .. })));
    // A finished fight takes no more rounds.
    assert_eq!(
        fight.resolve_round(&BTreeMap::new()),
        Err(PlanError::FightOver)
    );
}

#[test]
fn a_strike_on_someone_already_down_finds_nobody() {
    let found = (0..100).any(|seed| {
        let mut fight = fight(
            seed,
            vec![
                Combatant {
                    weapon: SWORD,
                    ..fighter(A, 0, 0, 0)
                },
                Combatant {
                    health: 1,
                    ..fighter(B, 1, 1, 0)
                },
            ],
        );
        let attack = Order::Attack {
            target: B,
            heavy: false,
        };
        let events = fight
            .resolve_round(&plans(&[(A, Plan::of([attack, attack, attack]))]))
            .unwrap();
        let downed = events
            .iter()
            .position(|e| *e == CombatEvent::Downed { actor: B });
        downed.is_some_and(|at| {
            events[at..].iter().any(|e| {
                matches!(
                    e,
                    CombatEvent::TargetGone {
                        attacker: A,
                        target: B
                    }
                )
            })
        })
    });
    assert!(found);
}

#[test]
fn two_fighters_can_fell_each_other_in_one_sub_step() {
    let felled_together = (0..400).any(|seed| {
        let mut fight = fight(
            seed,
            vec![
                Combatant {
                    weapon: SWORD,
                    health: 1,
                    ..fighter(A, 0, 0, 0)
                },
                Combatant {
                    weapon: SWORD,
                    health: 1,
                    ..fighter(B, 1, 1, 0)
                },
            ],
        );
        let at = |target| {
            Plan::of([Order::Attack {
                target,
                heavy: false,
            }])
        };
        fight
            .resolve_round(&plans(&[(A, at(B)), (B, at(A))]))
            .unwrap();
        fight.outcome == Some(Outcome::NobodyStanding)
    });
    assert!(felled_together);
}

#[test]
fn defending_lowers_the_chance_to_be_hit() {
    let a = fighter(A, 0, 0, 0);
    let b = fighter(B, 1, 1, 0);
    assert_eq!(to_hit(&a, &b, false), 60);
    assert_eq!(to_hit(&a, &b, true), 40);
    let tired = Combatant {
        fatigue: 20,
        ..a.clone()
    };
    assert_eq!(to_hit(&tired, &b, false), 54);
    // The best person there can be, and one past the ceiling.
    let master = Combatant { level: 30, ..a };
    assert_eq!(to_hit(&master, &b, false), 82);
    let beyond = Combatant {
        level: 90,
        ..master
    };
    assert_eq!(to_hit(&beyond, &b, false), 95);
}

#[test]
fn a_condition_replaces_the_rest_of_the_plan() {
    let mut fight = fight(2, vec![fighter(A, 0, 0, 0), fighter(B, 1, 5, 0)]);
    let events = fight
        .resolve_round(&plans(&[
            (
                A,
                Plan::of([tile(0, 6)]).when(
                    Trigger::TargetInBand {
                        target: B,
                        band: RangeBand::Near,
                    },
                    Order::Defend,
                ),
            ),
            (B, Plan::of([tile(0, 0)])),
        ]))
        .unwrap();
    let fired_at = events
        .iter()
        .position(|e| matches!(e, CombatEvent::ConditionFired { actor: A, .. }))
        .expect("the condition fires once B is Near");
    // After it fires, A no longer walks.
    assert!(!events[fired_at..]
        .iter()
        .any(|e| matches!(e, CombatEvent::Moved { actor: A, .. })));
}

#[test]
fn a_fleeing_fighter_leaves_and_holds_no_cell() {
    let mut grid = FightGrid::open(10, 10);
    grid.exits.insert(Cell::new(0, 5));
    let mut fight = Fight::new(0, 1, grid, vec![fighter(A, 0, 3, 5), fighter(B, 1, 9, 9)]);
    let events = fight
        .resolve_round(&plans(&[(A, Plan::of([Order::Flee]))]))
        .unwrap();
    assert!(events.contains(&CombatEvent::Fled { actor: A }));
    assert_eq!(fight.fighter(A).unwrap().standing, Standing::Fled);
    assert_eq!(fight.outcome, Some(Outcome::Won(Side(1))));
}

#[test]
fn a_bad_plan_changes_nothing() {
    let start = fight(
        1,
        vec![
            Combatant {
                weapon: BOW,
                ..fighter(A, 0, 0, 0)
            },
            Combatant {
                standing: Standing::Downed,
                ..fighter(B, 1, 1, 0)
            },
            fighter(C, 1, 2, 2),
        ],
    );
    let attack = |target, heavy| Order::Attack { target, heavy };
    let cases = [
        (
            plans(&[(A, Plan::of([attack(C, false); 4]))]),
            PlanError::TooLong { actor: A, steps: 8 },
        ),
        (
            plans(&[(A, Plan::of([attack(A, false)]))]),
            PlanError::TargetsSelf(A),
        ),
        (
            plans(&[(B, Plan::of([Order::Hold]))]),
            PlanError::NotStanding(B),
        ),
        (
            plans(&[(A, Plan::of([attack(C, true)]))]),
            PlanError::HeavyShot(A),
        ),
        (
            plans(&[(A, Plan::of([tile(40, 0)]))]),
            PlanError::Unwalkable {
                actor: A,
                cell: Cell::new(40, 0),
            },
        ),
        (plans(&[(A, Plan::of([Order::Flee]))]), PlanError::NoExit(A)),
        (
            plans(&[(D, Plan::of([Order::Hold]))]),
            PlanError::UnknownFighter(D),
        ),
        (
            plans(&[(A, Plan::of([attack(D, false)]))]),
            PlanError::UnknownTarget {
                actor: A,
                target: D,
            },
        ),
    ];
    for (bad, error) in cases {
        let mut fight = start.clone();
        assert_eq!(fight.resolve_round(&bad), Err(error));
        assert_eq!(fight, start);
    }
}

#[test]
fn a_fighter_from_a_sheet_carries_their_weapon_and_armour() {
    let world = load_world(FIRST_LEG).unwrap();
    let mut sheet = world.player().unwrap().sheet.clone().unwrap();
    sheet.equipped.clear();
    let mut sword = Item::goods("Test Sword", 1);
    sword.slot = Some(EquipSlot::MainHand);
    sword.effects = vec![Effect {
        kind: EffectKind::Equipment,
        payload: EffectPayload::Weapon(SWORD),
    }];
    let mut coat = Item::goods("Test Mail", 1);
    coat.slot = Some(EquipSlot::Body);
    coat.effects = vec![Effect {
        kind: EffectKind::Equipment,
        payload: EffectPayload::Armour { reduce: 3 },
    }];
    sheet.equipped.push(Equipped {
        slot: EquipSlot::MainHand,
        item: sword,
    });
    sheet.equipped.push(Equipped {
        slot: EquipSlot::Body,
        item: coat,
    });
    sheet.check().unwrap();

    let me = Combatant::from_sheet(
        ActorKey::person("player"),
        Side::PARTY,
        Cell::new(0, 0),
        &sheet,
    );
    assert_eq!(me.weapon, SWORD);
    assert_eq!(me.armour, 3);
    assert_eq!(me.health, sheet.effective_health());
    assert_eq!(me.vitality(), sheet.vitality());

    // A weapon carried in the pack is not wielded.
    let mut packed = sheet.clone();
    let worn = packed.equipped.remove(0);
    packed.inventory.push(worn.item);
    let me = Combatant::from_sheet(
        ActorKey::person("player"),
        Side::PARTY,
        Cell::new(0, 0),
        &packed,
    );
    assert_eq!(me.weapon, Weapon::FISTS);
}

/// A world keeps its seed and counts its fights, through a save; an old save
/// without a seed gets one once and keeps it.
#[test]
fn a_world_keeps_its_seed_and_counts_its_fights() {
    let mut world: World = load_world(FIRST_LEG).unwrap();
    let seed = world.game_seed();
    let (first, first_seed) = world.open_fight_seed();
    let (second, second_seed) = world.open_fight_seed();
    assert_eq!((first, second), (0, 1));
    assert_ne!(first_seed, second_seed);
    // Opening a fight takes nothing off the shared stream.
    let before = world.rng.clone();
    world.open_fight_seed();
    assert_eq!(world.rng, before);

    let mut text = world.to_ron().unwrap();
    let reloaded = World::from_ron(&text).unwrap();
    assert_eq!(reloaded.game_seed(), seed);
    assert_eq!(reloaded.next_fight_id, 3);

    // Remove the game seed, as a save from before it was kept.
    let start = text.find("game_seed:").unwrap();
    let end = start + text[start..].find('\n').unwrap() + 1;
    text.replace_range(start..end, "");
    let old = World::from_ron(&text).unwrap();
    let seed = old.game_seed();
    let again = World::from_ron(&old.to_ron().unwrap()).unwrap();
    assert_eq!(again.game_seed(), seed);
}

#[test]
fn two_fighters_starting_on_one_cell_do_not_hang_the_round() {
    // A sound fight never does this, but a bad save or a spawn bug might:
    // the round must still end, leaving them on the cell they share.
    let mut fight = fight(1, vec![fighter(A, 0, 3, 3), fighter(B, 0, 3, 3)]);
    fight
        .resolve_round(&plans(&[(A, Plan::default()), (B, Plan::default())]))
        .unwrap();
    assert_eq!(cell_of(&fight, A), Cell::new(3, 3));
    assert_eq!(cell_of(&fight, B), Cell::new(3, 3));
}
