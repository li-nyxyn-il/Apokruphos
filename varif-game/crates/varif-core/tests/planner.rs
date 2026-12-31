//! The enemy planner (combat spec C3, NPC Combat AI first cut): legal
//! plans, independence from the party's orders, archetypes, morale and
//! determinism.

use std::collections::BTreeMap;
use varif_core::combat::{
    fnv1a64, plan_side, ActorKey, AiProfile, Archetype, Cell, CombatEvent, Combatant, DamageKind,
    Fight, FightGrid, Order, Plan, Prediction, RangeBand, ReasonTag, Side, Standing, Struck,
    Trigger, Weapon, QUIET_ROUNDS, SHOCK_QUIET, SUB_STEPS,
};
use varif_core::{
    load_world, time_on_foot, Command, Event, FactionId, GameMinutes, PersonId, World,
};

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
    let mut f = Combatant::new(key, Side(side), Cell::new(x, y));
    f.weapon = SWORD;
    f
}

/// A 12 by 12 field whose left column is the way out.
fn field() -> FightGrid {
    let mut grid = FightGrid::open(12, 12);
    for y in 0..12 {
        grid.exits.insert(Cell::new(0, y));
    }
    grid
}

fn fight(seed: u64, fighters: Vec<Combatant>) -> Fight {
    Fight::new(0, seed, field(), fighters)
}

fn with_profile(fight: &mut Fight, key: ActorKey, archetype: Archetype, morale: i32) {
    let post = fight.fighter(key).unwrap().cell;
    fight
        .ai
        .profiles
        .insert(key, AiProfile::new(archetype, morale, post));
}

fn plan_of(fight: &Fight, key: ActorKey) -> (Plan, ReasonTag) {
    let side = fight.fighter(key).unwrap().side;
    let planned = plan_side(fight, side);
    let p = &planned.plans[&key];
    (p.plan.clone(), p.reason)
}

/// Plays a round with the planner on every side, the way the world does.
fn play(fight: &mut Fight) -> Vec<CombatEvent> {
    let sides: Vec<Side> = fight
        .fighters
        .values()
        .filter(|f| f.is_up())
        .map(|f| f.side)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let planned: Vec<_> = sides.iter().map(|s| plan_side(fight, *s)).collect();
    let mut all = BTreeMap::new();
    for p in &planned {
        all.extend(p.orders());
    }
    let before = fight.clone();
    let events = fight.resolve_round(&all).expect("planned orders are legal");
    for p in &planned {
        fight.ai.apply(p);
    }
    let mut ai = std::mem::take(&mut fight.ai);
    ai.observe(&before, fight, &events);
    fight.ai = ai;
    events
}

/// Plays until the fight ends or 200 rounds pass.
fn play_out(fight: &mut Fight) -> Vec<CombatEvent> {
    let mut log = Vec::new();
    for _ in 0..200 {
        if fight.outcome.is_some() {
            break;
        }
        log.extend(play(fight));
    }
    log
}

fn skirmish(seed: u64, order: &[usize]) -> Fight {
    let mut bowman = fighter(C, 1, 9, 2);
    bowman.weapon = BOW;
    let all = [
        fighter(A, 0, 2, 4),
        fighter(B, 0, 2, 6),
        bowman,
        fighter(D, 1, 9, 6),
    ];
    let mut f = fight(seed, order.iter().map(|&i| all[i].clone()).collect());
    with_profile(&mut f, A, Archetype::Brawler, 70);
    with_profile(&mut f, B, Archetype::Guard, 70);
    with_profile(&mut f, C, Archetype::Raider, 60);
    with_profile(&mut f, D, Archetype::Beast, 60);
    f
}

// ---- legal plans --------------------------------------------------------

#[test]
fn every_plan_is_legal_and_fits_the_round() {
    for seed in 0..40 {
        let mut f = skirmish(seed, &[0, 1, 2, 3]);
        for _ in 0..60 {
            if f.outcome.is_some() {
                break;
            }
            for side in [Side(0), Side(1)] {
                for (key, p) in plan_side(&f, side).plans {
                    let me = f.fighter(key).unwrap();
                    assert!(me.is_up(), "no plan for someone down or gone");
                    assert_eq!(me.side, side);
                    let steps: u32 = p
                        .plan
                        .orders
                        .iter()
                        .filter_map(|o| o.fixed_steps(me.weapon.is_ranged()))
                        .map(u32::from)
                        .sum();
                    assert!(steps <= u32::from(SUB_STEPS));
                }
            }
            // `play` panics if the resolver refuses a planned order.
            play(&mut f);
        }
    }
}

#[test]
fn nobody_down_or_gone_gets_a_plan() {
    let mut f = fight(
        1,
        vec![
            fighter(A, 0, 2, 2),
            fighter(B, 1, 3, 2),
            fighter(C, 1, 0, 0),
        ],
    );
    f.fighters.get_mut(&B).unwrap().standing = Standing::Downed;
    f.fighters.get_mut(&C).unwrap().standing = Standing::Fled;
    assert!(plan_side(&f, Side(1)).plans.is_empty());
}

// ---- independence and determinism ----------------------------------------

#[test]
fn the_foes_plan_the_same_whatever_the_party_orders() {
    let (mut world, jhonnohj) = hostile_jhonnohj();
    world.apply(Command::Interact { person: jhonnohj }).unwrap();
    let base = world.clone();
    let party: Vec<ActorKey> = party_keys(&world);

    let mut seen = Vec::new();
    for orders in [
        vec![Order::Hold],
        vec![Order::Flee],
        vec![Order::Defend, Order::Defend],
    ] {
        let mut w = base.clone();
        let plans = party
            .iter()
            .map(|k| (*k, Plan::of(orders.clone())))
            .collect();
        let events = w.apply(Command::SubmitPlans { plans }).unwrap();
        let reasons = events
            .iter()
            .find_map(|e| match e {
                Event::FightRound { reasons, .. } => Some(reasons.clone()),
                _ => None,
            })
            .unwrap();
        seen.push(reasons);
    }
    assert!(!seen[0].is_empty());
    assert!(seen.iter().all(|r| r == &seen[0]));
}

/// Planning the same fight twice gives the same plans, and so does the same
/// fight with its fighters in another order.
#[test]
fn shuffling_the_fighters_changes_no_plan() {
    let base = skirmish(9, &[0, 1, 2, 3]);
    assert_eq!(plan_side(&base, Side(1)), plan_side(&base, Side(1)));
    for order in [[3, 2, 1, 0], [2, 0, 3, 1]] {
        let other = skirmish(9, &order);
        for side in [Side(0), Side(1)] {
            assert_eq!(plan_side(&base, side), plan_side(&other, side));
        }
    }
    let (mut a, mut b) = (skirmish(9, &[0, 1, 2, 3]), skirmish(9, &[1, 3, 0, 2]));
    assert_eq!(play_out(&mut a), play_out(&mut b));
    assert_eq!(a, b);
}

#[test]
fn a_golden_skirmish_keeps_its_log() {
    // If this fails, the planner, the rules or the draws changed. Check the
    // change was meant, then update the hash.
    let mut f = skirmish(2026, &[0, 1, 2, 3]);
    let log = play_out(&mut f);
    assert!(f.outcome.is_some());
    let text = ron::to_string(&log).unwrap();
    assert_eq!(fnv1a64(text.as_bytes()), GOLDEN_SKIRMISH, "{text}");
}

// C6 added the Wounded event; the log is otherwise unchanged.
const GOLDEN_SKIRMISH: u64 = 17_647_000_043_946_833_223;

// ---- archetypes, first stage (Prediction::Off) --------------------------

/// Plays the first stage's fixed scripts (the design's Option A).
fn scripted(fight: &mut Fight) {
    fight.ai.difficulty.prediction = Prediction::Off;
}

#[test]
fn out_of_reach_a_fighter_pursues_then_strikes_and_in_reach_a_fresh_brawler_opens_heavy() {
    let mut f = fight(1, vec![fighter(A, 0, 2, 2), fighter(B, 1, 8, 2)]);
    scripted(&mut f);
    let (plan, reason) = plan_of(&f, B);
    assert_eq!(reason, ReasonTag::Pursue);
    assert_eq!(
        plan.orders[0],
        Order::MoveToActor {
            target: A,
            band: RangeBand::Engaged
        }
    );
    assert!(matches!(plan.orders[1], Order::Attack { target: A, .. }));

    f.fighters.get_mut(&B).unwrap().cell = Cell::new(3, 2);
    let (plan, reason) = plan_of(&f, B);
    assert_eq!(reason, ReasonTag::Strike);
    assert_eq!(
        plan.orders[0],
        Order::Attack {
            target: A,
            heavy: true
        }
    );
}

#[test]
fn an_archer_keeps_its_distance() {
    let mut archer = fighter(B, 1, 8, 2);
    archer.weapon = BOW;
    let mut f = fight(1, vec![fighter(A, 0, 2, 2), archer]);
    scripted(&mut f);
    let (plan, reason) = plan_of(&f, B);
    // Six cells is inside Far: it shoots from where it stands.
    assert_eq!(reason, ReasonTag::Strike);
    assert!(plan.orders.iter().all(|o| *o
        == Order::Attack {
            target: A,
            heavy: false
        }));
}

#[test]
fn a_raider_goes_for_the_weakest() {
    let mut hurt = fighter(C, 0, 2, 8);
    hurt.health = 20;
    let mut f = fight(1, vec![fighter(A, 0, 7, 2), hurt, fighter(B, 1, 8, 2)]);
    scripted(&mut f);
    with_profile(&mut f, B, Archetype::Raider, 80);
    let (plan, _) = plan_of(&f, B);
    assert_eq!(plan.orders[0].target(), Some(C));

    with_profile(&mut f, B, Archetype::Brawler, 80);
    let (plan, _) = plan_of(&f, B);
    assert_eq!(plan.orders[0].target(), Some(A));
}

#[test]
fn a_guard_holds_its_post_and_goes_back_to_it() {
    let mut f = fight(1, vec![fighter(A, 0, 2, 2), fighter(B, 1, 9, 9)]);
    scripted(&mut f);
    with_profile(&mut f, B, Archetype::Guard, 80);
    let (plan, reason) = plan_of(&f, B);
    assert_eq!(reason, ReasonTag::Hold);
    assert_eq!(plan.orders, vec![Order::Hold]);

    // Moved off its post with nobody near: it walks back.
    f.fighters.get_mut(&B).unwrap().cell = Cell::new(6, 6);
    let (plan, reason) = plan_of(&f, B);
    assert_eq!(reason, ReasonTag::Reposition);
    assert_eq!(
        plan.orders,
        vec![Order::MoveToTile {
            cell: Cell::new(9, 9)
        }]
    );

    // Someone inside the leash: it goes for them.
    f.fighters.get_mut(&A).unwrap().cell = Cell::new(8, 7);
    let (_, reason) = plan_of(&f, B);
    assert_eq!(reason, ReasonTag::Pursue);
}

#[test]
fn a_hurt_brawler_in_the_thick_of_it_defends() {
    let mut hurt = fighter(B, 1, 3, 2);
    hurt.health = 20;
    let mut f = fight(1, vec![fighter(A, 0, 2, 2), hurt]);
    scripted(&mut f);
    with_profile(&mut f, B, Archetype::Brawler, 100);
    let (plan, reason) = plan_of(&f, B);
    assert_eq!(reason, ReasonTag::Defend);
    assert_eq!(plan.orders[0], Order::Defend);
    assert!(plan.orders.iter().any(|o| o.target() == Some(A)));
}

#[test]
fn a_beast_at_half_health_runs_or_with_no_way_out_defends() {
    let mut beast = fighter(B, 1, 3, 2);
    beast.health = 40;
    // A stands beside it, on the far side from the way out.
    let mut f = fight(1, vec![fighter(A, 0, 4, 2), beast]);
    with_profile(&mut f, B, Archetype::Beast, 100);
    let planned = plan_side(&f, Side(1));
    assert_eq!(planned.plans[&B].reason, ReasonTag::Flee);
    assert_eq!(planned.plans[&B].plan.orders, vec![Order::Flee]);
    assert!(planned.broke.contains(&B));

    // With no way out, the broken beast stands and defends.
    let mut beast = fighter(B, 1, 5, 2);
    beast.health = 40;
    let mut f = Fight::new(0, 1, FightGrid::open(12, 12), [fighter(A, 0, 4, 2), beast]);
    with_profile(&mut f, B, Archetype::Beast, 100);
    let (plan, reason) = plan_of(&f, B);
    assert_eq!(reason, ReasonTag::Defend);
    assert!(plan.orders.iter().all(|o| *o == Order::Defend));
}

#[test]
fn a_raider_carries_a_standing_order_to_run() {
    let mut f = fight(1, vec![fighter(A, 0, 2, 2), fighter(B, 1, 8, 2)]);
    with_profile(&mut f, B, Archetype::Raider, 80);
    let (plan, _) = plan_of(&f, B);
    let condition = plan.condition.expect("a raider plans to run when hurt");
    assert!(matches!(condition.trigger, Trigger::HealthBelow { .. }));
    assert_eq!(condition.then, Order::Flee);
}

// ---- morale --------------------------------------------------------------

#[test]
fn low_morale_breaks_and_the_break_is_remembered_but_high_morale_never_breaks() {
    let mut f = fight(1, vec![fighter(A, 0, 4, 2), fighter(B, 1, 3, 2)]);
    // Morale 0 against a break value of 25: a 100% chance.
    with_profile(&mut f, B, Archetype::Brawler, 0);
    let planned = plan_side(&f, Side(1));
    assert!(planned.broke.contains(&B));
    assert_eq!(planned.plans[&B].reason, ReasonTag::Flee);
    f.ai.apply(&planned);
    assert!(f.ai.broken.contains(&B));
    // Once broken, the next planning needs no new roll.
    assert!(plan_side(&f, Side(1)).broke.is_empty());
    assert_eq!(plan_side(&f, Side(1)).plans[&B].reason, ReasonTag::Flee);

    // High morale never breaks.
    for seed in 0..50 {
        let mut f = fight(seed, vec![fighter(A, 0, 2, 2), fighter(B, 1, 3, 2)]);
        with_profile(&mut f, B, Archetype::Brawler, 100);
        assert!(plan_side(&f, Side(1)).broke.is_empty());
    }
}

#[test]
fn being_outnumbered_lowers_morale() {
    let mut f = fight(
        1,
        vec![
            fighter(A, 0, 2, 2),
            fighter(C, 0, 2, 4),
            fighter(D, 0, 2, 6),
            fighter(B, 1, 9, 4),
        ],
    );
    with_profile(&mut f, B, Archetype::Brawler, 60);
    let me = f.fighter(B).unwrap().clone();
    assert_eq!(varif_core::combat::morale_now(&f, &f.ai, &me), 40);
}

#[test]
fn hits_and_fallen_allies_cost_morale() {
    let mut f = fight(
        4,
        vec![
            fighter(A, 0, 2, 2),
            fighter(B, 1, 3, 2),
            fighter(C, 1, 3, 3),
        ],
    );
    with_profile(&mut f, B, Archetype::Guard, 90);
    with_profile(&mut f, C, Archetype::Guard, 90);
    let before = f.clone();
    let mut after = f.clone();
    after.fighters.get_mut(&B).unwrap().health = 70;
    after.fighters.get_mut(&C).unwrap().standing = Standing::Downed;
    let events = vec![
        CombatEvent::AttackResolved {
            attacker: A,
            target: B,
            hit: true,
            damage: 30,
            struck: Struck::Health,
            contact: Default::default(),
        },
        CombatEvent::Downed { actor: C },
    ];
    let mut ai = f.ai.clone();
    ai.observe(&before, &after, &events);
    let b = after.fighter(B).unwrap();
    // 100 start (90 + Guard's 10), -5 for the hit, -10 for a band, -8 for
    // the fallen ally.
    assert_eq!(ai.morale_of(b), 77);
    // The other side took heart.
    assert_eq!(ai.morale_of(after.fighter(A).unwrap()), 68);
}

#[test]
fn a_broken_fighter_left_alone_rallies() {
    let mut f = fight(1, vec![fighter(A, 0, 1, 1), fighter(B, 1, 10, 10)]);
    with_profile(&mut f, B, Archetype::Guard, 50);
    f.ai.broken.insert(B);
    let quiet = f.clone();
    f.ai.observe(&quiet, &quiet, &[]);
    assert!(f.ai.broken.contains(&B));
    f.ai.observe(&quiet, &quiet, &[]);
    assert!(!f.ai.broken.contains(&B));
    assert_eq!(f.ai.morale_of(f.fighter(B).unwrap()), 75);
}

/// A fight nobody presses wears down those free to leave it, and a blow
/// that lands starts the count again.
#[test]
fn a_quiet_fight_costs_heart_unless_one_holds_a_post() {
    let mut f = fight(1, vec![fighter(A, 0, 1, 1), fighter(B, 1, 10, 10)]);
    with_profile(&mut f, A, Archetype::Brawler, 60);
    with_profile(&mut f, B, Archetype::Guard, 60);
    let morale = |f: &Fight, key| f.ai.morale_of(f.fighter(key).unwrap());
    let still = f.clone();
    for _ in 0..QUIET_ROUNDS {
        f.ai.observe(&still, &still, &[]);
    }
    assert_eq!((morale(&f, A), morale(&f, B)), (60, 70));
    f.ai.observe(&still, &still, &[]);
    f.ai.observe(&still, &still, &[]);
    assert_eq!((morale(&f, A), morale(&f, B)), (60 + 2 * SHOCK_QUIET, 70));
    let hit = CombatEvent::AttackResolved {
        attacker: A,
        target: B,
        hit: true,
        damage: 3,
        struck: Struck::Health,
        contact: Default::default(),
    };
    f.ai.observe(&still, &still, &[hit]);
    assert_eq!(f.ai.quiet, 0);
    assert_eq!(morale(&f, A), 60 + 2 * SHOCK_QUIET);
}

// ---- in the world --------------------------------------------------------

fn person(world: &World, key: &str) -> PersonId {
    PersonId(world.people.iter().position(|p| p.key == key).unwrap() as u32)
}

fn party_keys(world: &World) -> Vec<ActorKey> {
    let fight = &world.fight.as_ref().unwrap().fight;
    fight
        .fighters
        .values()
        .filter(|f| f.side == Side::PARTY)
        .map(|f| f.key)
        .collect()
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

/// Jhonnohj, too hostile to talk to, at the party's site.
fn hostile_jhonnohj() -> (World, PersonId) {
    let mut world = load_world(FIRST_LEG).unwrap();
    walk(&mut world, "falls");
    walk(&mut world, "yhlgrym");
    let jhonnohj = person(&world, "jhonnohj");
    let site = world.person(jhonnohj).unwrap().site.unwrap();
    if world.party_site != Some(site) {
        world.apply(Command::Walk { to: site }).unwrap();
    }
    world
        .apply(Command::SetHostility {
            from: FactionId::ECUMENCI,
            toward: FactionId::PLAYER,
            index: 1,
        })
        .unwrap();
    (world, jhonnohj)
}

#[test]
fn a_bandit_fights_as_a_raider() {
    let (mut world, jhonnohj) = hostile_jhonnohj();
    world.people[jhonnohj.index()]
        .sheet
        .as_mut()
        .unwrap()
        .primary = FactionId::BANDIT;
    world
        .apply(Command::BeginFight { person: jhonnohj })
        .unwrap();
    let key = ActorKey::person("jhonnohj");
    let fight = &world.fight.as_ref().unwrap().fight;
    assert_eq!(fight.ai.profiles[&key].archetype, Archetype::Raider);
    for k in party_keys(&world) {
        assert_eq!(fight.ai.profiles[&k].archetype, Archetype::Brawler);
    }
}
