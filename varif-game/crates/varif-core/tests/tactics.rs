//! The enemy planner's second stage (NPC Combat AI design 4.4, C3b): reach
//! zones and traces that match the resolver, intercepting a fighter who
//! steps back, focus fire with an overkill cutoff, habit memory, and fights
//! that end.

use std::collections::BTreeMap;
use varif_core::combat::{
    follow_through, plan_side, preview, trace, zone, ActorKey, AiProfile, Archetype, Cell,
    CombatEvent, Combatant, DamageKind, Fight, FightGrid, Move, Order, Plan, Prediction, RangeBand,
    ReasonTag, Side, Weapon,
};

const A: ActorKey = ActorKey(1);
const B: ActorKey = ActorKey(2);
const C: ActorKey = ActorKey(3);
const D: ActorKey = ActorKey(4);
const E: ActorKey = ActorKey(5);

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
    let mut f = Combatant::new(key, Side(side), Cell::new(x, y));
    f.weapon = SWORD;
    f
}

fn field() -> FightGrid {
    let mut grid = FightGrid::open(12, 12);
    for y in 0..12 {
        grid.exits.insert(Cell::new(0, y));
        grid.exits.insert(Cell::new(11, y));
    }
    grid
}

fn with_profile(fight: &mut Fight, key: ActorKey, archetype: Archetype, morale: i32) {
    let post = fight.fighter(key).unwrap().cell;
    fight
        .ai
        .profiles
        .insert(key, AiProfile::new(archetype, morale, post));
}

/// Resolves a round with `plans` and keeps the planner's memory up to
/// date, the way the world does.
fn round(fight: &mut Fight, plans: BTreeMap<ActorKey, Plan>) -> Vec<CombatEvent> {
    let before = fight.clone();
    let events = fight.resolve_round(&plans).expect("legal plans");
    let mut ai = std::mem::take(&mut fight.ai);
    ai.observe(&before, fight, &events);
    fight.ai = ai;
    events
}

/// Plays both sides with the planner until the fight ends or 200 rounds.
fn play_out(fight: &mut Fight) -> u32 {
    let mut rounds = 0;
    while fight.outcome.is_none() && rounds < 200 {
        let party = plan_side(fight, Side(0));
        let foes = plan_side(fight, Side(1));
        let mut all = party.orders();
        all.extend(foes.orders());
        fight.ai.apply(&party);
        fight.ai.apply(&foes);
        round(fight, all);
        rounds += 1;
    }
    rounds
}

/// Each cell `actor` entered, with the sub-step it entered it on.
fn entered(events: &[CombatEvent], actor: ActorKey) -> Vec<(u8, Cell)> {
    let mut n = 0;
    let mut out = Vec::new();
    for e in events {
        match e {
            CombatEvent::SubStepBegan { n: step } => n = *step,
            CombatEvent::Moved { actor: a, cells } if *a == actor => {
                out.extend(cells.iter().map(|c| (n, *c)));
            }
            _ => {}
        }
    }
    out
}

// ---- the planner's arithmetic is the resolver's ---------------------------

#[test]
fn a_reach_zone_says_when_the_resolver_gets_there() {
    let me = fighter(A, 0, 2, 2);
    let grid = field();
    let z = zone(&grid, &me);
    let mut checked = 0;
    for cell in [
        Cell::new(3, 2),
        Cell::new(5, 2),
        Cell::new(5, 5),
        Cell::new(7, 3),
        Cell::new(9, 9),
        Cell::new(2, 9),
    ] {
        let mut fight = Fight::new(0, 1, grid.clone(), [me.clone(), fighter(B, 1, 11, 11)]);
        let plans = BTreeMap::from([(A, Plan::of([Order::MoveToTile { cell }]))]);
        let events = fight.resolve_round(&plans).unwrap();
        let reached = entered(&events, A)
            .into_iter()
            .find(|(_, c)| *c == cell)
            .map(|(n, _)| n);
        assert_eq!(z.arrive.get(&cell).copied(), reached, "{cell:?}");
        checked += usize::from(reached.is_some());
    }
    assert!(checked >= 3, "some cells should be in reach this round");
}

#[test]
fn a_trace_plays_a_plan_the_way_the_resolver_does() {
    let me = fighter(A, 0, 2, 2);
    let still = fighter(B, 1, 6, 3);
    let strike = Order::Attack {
        target: B,
        heavy: false,
    };
    let plans = [
        vec![
            Order::MoveToActor {
                target: B,
                band: RangeBand::Engaged,
            },
            strike,
            strike,
        ],
        vec![strike, strike, strike],
        vec![Order::Defend, strike, strike, Order::Defend],
        vec![
            Order::MoveToTile {
                cell: Cell::new(5, 2),
            },
            strike,
            strike,
        ],
        vec![
            Order::Hold,
            Order::MoveToActor {
                target: B,
                band: RangeBand::Engaged,
            },
            Order::Attack {
                target: B,
                heavy: true,
            },
        ],
    ];
    let grid = field();
    for orders in plans {
        let mut fight = Fight::new(0, 7, grid.clone(), [me.clone(), still.clone()]);
        let events = fight
            .resolve_round(&BTreeMap::from([(A, Plan::of(orders.clone()))]))
            .unwrap();
        let lands: Vec<u8> = events
            .iter()
            .filter_map(|e| match e {
                CombatEvent::AttackStarted {
                    actor, lands_on, ..
                } if *actor == A => Some(*lands_on),
                _ => None,
            })
            .collect();
        let tr = trace(&grid, &me, &orders, &[still.cell; 7]);
        assert_eq!(tr.landings, lands, "{orders:?}");
        assert_eq!(tr.cells[6], fight.fighter(A).unwrap().cell, "{orders:?}");
        // At the end of each sub-step it moved in, the trace stands on the
        // last cell the resolver entered in it.
        let moves = entered(&events, A);
        for (n, _) in &moves {
            let last = moves.iter().rev().find(|(m, _)| m == n).unwrap().1;
            assert_eq!(tr.cells[usize::from(*n)], last, "{orders:?} at {n}");
        }
    }
}

// ---- prediction -----------------------------------------------------------

/// A party fighter who steps back two cells every round and then swings;
/// returns how many of the foe's strikes were rolled and how many whiffed.
fn against_a_stepper(prediction: Prediction, seed: u64) -> (u32, u32, Vec<ReasonTag>) {
    let mut fight = Fight::new(
        0,
        seed,
        FightGrid::open(30, 9),
        [fighter(A, 0, 20, 4), fighter(B, 1, 21, 4)],
    );
    fight.ai.difficulty.prediction = prediction;
    let (mut rolled, mut whiffed, mut reasons) = (0, 0, Vec::new());
    for _ in 0..4 {
        if fight.outcome.is_some() {
            break;
        }
        let a = fight.fighter(A).unwrap().cell;
        let foes = plan_side(&fight, Side(1));
        reasons.push(foes.plans[&B].reason);
        let mut plans = foes.orders();
        plans.insert(
            A,
            Plan::of([
                Order::MoveToTile {
                    cell: Cell::new(a.x - 2, a.y),
                },
                Order::Attack {
                    target: B,
                    heavy: false,
                },
            ]),
        );
        fight.ai.apply(&foes);
        for e in round(&mut fight, plans) {
            match e {
                CombatEvent::AttackResolved { attacker, .. } if attacker == B => rolled += 1,
                CombatEvent::StrikeWhiffed { attacker, .. } if attacker == B => whiffed += 1,
                _ => {}
            }
        }
    }
    (rolled, whiffed, reasons)
}

#[test]
fn a_fighter_who_keeps_stepping_back_gets_caught() {
    let (mut scripted, mut predictive) = (0, 0);
    for seed in 0..20 {
        scripted += against_a_stepper(Prediction::Off, seed).0;
        predictive += against_a_stepper(Prediction::ReachHabit, seed).0;
    }
    assert!(
        predictive > scripted,
        "with habit the foe should land more strikes on a stepper ({predictive} against {scripted})"
    );
    // Once it has seen the stepping back, it goes after the stepper.
    let (_, _, reasons) = against_a_stepper(Prediction::ReachHabit, 0);
    assert!(reasons[1..]
        .iter()
        .any(|r| matches!(r, ReasonTag::Intercept | ReasonTag::Pursue)));
}

/// The planner's memory: habit keeps the last two rounds, and who hurt whom
/// is kept for a round.
#[test]
fn the_planner_remembers_habits_and_who_hurt_whom() {
    let mut fight = Fight::new(0, 1, field(), [fighter(A, 0, 5, 5), fighter(B, 1, 8, 5)]);
    let step = |fight: &mut Fight, to: Cell| {
        round(
            fight,
            BTreeMap::from([(A, Plan::of([Order::MoveToTile { cell: to }]))]),
        );
    };
    step(&mut fight, Cell::new(4, 5));
    step(&mut fight, Cell::new(5, 5));
    step(&mut fight, Cell::new(5, 5));
    assert_eq!(fight.ai.habit[&A], vec![Move::Closed, Move::Held]);
    // B never moved.
    assert_eq!(fight.ai.habit[&B], vec![Move::Held, Move::Held]);

    // Who hurt whom is remembered for a round.
    let mut fight = Fight::new(0, 5, field(), [fighter(A, 0, 2, 2), fighter(B, 1, 3, 2)]);
    let strike = Order::Attack {
        target: B,
        heavy: false,
    };
    // Six light strikes at 60%: some land.
    for _ in 0..3 {
        round(
            &mut fight,
            BTreeMap::from([(A, Plan::of([strike, strike, strike]))]),
        );
        if fight.ai.hurt_by.contains_key(&B) {
            break;
        }
    }
    assert_eq!(fight.ai.hurt_by.get(&B), Some(&A));
    round(&mut fight, BTreeMap::new());
    assert!(fight.ai.hurt_by.is_empty());
}

// ---- the side ---------------------------------------------------------------

fn three_raiders_on_one_weakling(overkill_pct: u32) -> BTreeMap<ActorKey, Option<ActorKey>> {
    let mut weak = fighter(A, 0, 2, 4);
    weak.health = 12;
    let mut fight = Fight::new(
        0,
        3,
        field(),
        [
            weak,
            fighter(E, 0, 2, 7),
            fighter(B, 1, 5, 4),
            fighter(C, 1, 5, 5),
            fighter(D, 1, 5, 6),
        ],
    );
    for k in [B, C, D] {
        with_profile(&mut fight, k, Archetype::Raider, 90);
    }
    fight.ai.difficulty.overkill_pct = overkill_pct;
    plan_side(&fight, Side(1))
        .plans
        .into_iter()
        .map(|(k, p)| (k, p.plan.orders.iter().find_map(|o| o.target())))
        .collect()
}

#[test]
fn the_side_does_not_pile_onto_a_target_already_dead() {
    let targets = three_raiders_on_one_weakling(130);
    assert_eq!(targets.values().filter(|t| **t == Some(A)).count(), 1);
    assert!(targets.values().any(|t| *t == Some(E)));

    // With no cutoff, every raider goes for the weakest.
    let targets = three_raiders_on_one_weakling(100_000);
    assert!(targets.values().all(|t| *t == Some(A)));
}

#[test]
fn a_hurt_fighter_breaks_off() {
    let mut hurt = fighter(B, 1, 3, 2);
    hurt.health = 20;
    let mut fight = Fight::new(0, 1, field(), [fighter(A, 0, 2, 2), hurt]);
    with_profile(&mut fight, B, Archetype::Brawler, 100);
    let planned = plan_side(&fight, Side(1));
    assert_eq!(planned.plans[&B].reason, ReasonTag::BreakOff);
    let Order::MoveToTile { cell } = planned.plans[&B].plan.orders[0] else {
        panic!("breaking off is a move to a cell");
    };
    assert!(cell.distance(Cell::new(2, 2)) > 1);
}

/// Backing off once cost nothing while closing was paid for, so a fighter
/// could close and back off for ever without striking.
#[test]
fn a_fresh_fighter_that_has_closed_stays_to_strike() {
    for seed in 1..=20 {
        let mut frozen = fighter(C, 1, 10, 10);
        frozen.health = 34;
        let mut other = fighter(D, 1, 9, 11);
        other.health = 73;
        let mut fight = Fight::new(0, seed, field(), [fighter(A, 0, 9, 10), frozen, other]);
        with_profile(&mut fight, A, Archetype::Brawler, 60);
        with_profile(&mut fight, C, Archetype::Guard, 60);
        with_profile(&mut fight, D, Archetype::Guard, 60);
        let planned = plan_side(&fight, Side(0));
        assert_ne!(planned.plans[&A].reason, ReasonTag::BreakOff, "seed {seed}");
    }
}

#[test]
fn a_guard_stays_on_its_leash() {
    for seed in 0..15 {
        let mut archer = fighter(C, 1, 9, 2);
        archer.weapon = BOW;
        let mut fight = Fight::new(
            0,
            seed,
            field(),
            [
                fighter(A, 0, 2, 4),
                fighter(B, 0, 2, 6),
                archer,
                fighter(D, 1, 9, 6),
            ],
        );
        with_profile(&mut fight, B, Archetype::Guard, 90);
        let post = Cell::new(2, 6);
        for _ in 0..30 {
            if fight.outcome.is_some() {
                break;
            }
            let party = plan_side(&fight, Side(0));
            let foes = plan_side(&fight, Side(1));
            let mut all = party.orders();
            all.extend(foes.orders());
            fight.ai.apply(&party);
            fight.ai.apply(&foes);
            round(&mut fight, all);
            let guard = fight.fighter(B).unwrap();
            if guard.is_up() {
                assert!(guard.cell.distance(post) <= 4, "seed {seed}");
            }
        }
    }
}

#[test]
fn planned_fights_end() {
    for seed in 0..30 {
        let mut archer = fighter(C, 1, 9, 2);
        archer.weapon = BOW;
        let mut fight = Fight::new(
            0,
            seed,
            field(),
            [
                fighter(A, 0, 2, 4),
                fighter(B, 0, 2, 6),
                archer,
                fighter(D, 1, 9, 6),
            ],
        );
        with_profile(&mut fight, C, Archetype::Raider, 60);
        with_profile(&mut fight, D, Archetype::Beast, 60);
        let rounds = play_out(&mut fight);
        assert!(fight.outcome.is_some(), "seed {seed} ran {rounds} rounds");
        assert!(rounds <= 60, "seed {seed} took {rounds} rounds");
    }
}

// ---- the planning screen's preview ------------------------------------------

#[test]
fn the_preview_says_which_order_runs_on_each_sub_step() {
    let fight = Fight::new(0, 1, field(), [fighter(A, 0, 2, 4), fighter(B, 1, 5, 4)]);
    let orders = [
        Order::Defend,
        Order::MoveToTile {
            cell: Cell::new(4, 4),
        },
        Order::Attack {
            target: B,
            heavy: false,
        },
    ];
    let shown = preview(&fight, A, &orders).unwrap();
    // Defend, two steps of the move, the move handing over, then the
    // strike's windup and landing, and the start of a second that the
    // round has no room for.
    assert_eq!(
        shown.running[1..],
        [Some(0), Some(1), Some(1), Some(2), Some(2), Some(2)]
    );
    assert_eq!(shown.cells[6], Cell::new(4, 4));
    assert_eq!(shown.landings, vec![5]);
    assert!(preview(&fight, ActorKey(99), &orders).is_none());
}

/// One order to strike is a round of strikes, unless another comes after it:
/// a fighter given one tap used to swing once in six seconds.
#[test]
fn a_fighter_told_to_strike_goes_on_striking() {
    let strike = Order::Attack {
        target: B,
        heavy: false,
    };
    let near = Order::MoveToActor {
        target: B,
        band: RangeBand::Engaged,
    };
    let stay = Order::MoveToTile {
        cell: Cell::new(2, 4),
    };
    for (foe_x, orders, lands) in [
        (3, vec![strike], vec![2, 4, 6]),
        (5, vec![near, strike], vec![4, 6]),
        (3, vec![Order::Defend, strike], vec![3, 5]),
        (3, vec![strike, Order::Hold], vec![2]),
        (3, vec![strike, stay], vec![2]),
    ] {
        let mut fight = Fight::new(
            0,
            1,
            field(),
            [fighter(A, 0, 2, 4), fighter(B, 1, foe_x, 4)],
        );
        fight.fighters.get_mut(&B).unwrap().health = 900;
        let shown = preview(&fight, A, &orders).unwrap();
        assert_eq!(shown.landings, lands, "{orders:?}");
        let last = shown.running.iter().flatten().max().unwrap();
        assert!(usize::from(*last) < orders.len(), "{orders:?}");
        let orders = follow_through(fight.fighter(A).unwrap(), &orders);
        let events = round(&mut fight, BTreeMap::from([(A, Plan::of(orders))]));
        let struck = |e: &&CombatEvent| matches!(e, CombatEvent::AttackResolved { .. });
        assert_eq!(events.iter().filter(struck).count(), lands.len());
    }
}
