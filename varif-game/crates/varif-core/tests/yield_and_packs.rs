//! The last part of the enemy planner (NPC Combat AI design, C3c): the
//! data files, yielding, leaders and packs, and runs that an opponent can
//! cut.

use std::collections::BTreeMap;
use varif_core::combat::{
    morale_now, parse_archetypes, parse_difficulty, plan_side, way_out, ActorKey, AiMemory,
    AiProfile, Archetype, Cell, CombatEvent, Combatant, Coordination, DamageKind, Difficulty,
    DifficultyLevel, Fight, FightGrid, Order, Outcome, Plan, Prediction, RangeBand, ReasonTag,
    Side, Standing, WayOut, Weapon, LEADER_UP, SHOCK_LEADER_FELL,
};
use varif_core::{factions_file_text, parse_factions_file};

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

fn profile(fight: &mut Fight, key: ActorKey, archetype: Archetype, morale: i32) -> &mut AiProfile {
    let post = fight.fighter(key).unwrap().cell;
    fight
        .ai
        .profiles
        .insert(key, AiProfile::new(archetype, morale, post));
    fight.ai.profiles.get_mut(&key).unwrap()
}

fn plans(list: &[(ActorKey, Plan)]) -> BTreeMap<ActorKey, Plan> {
    list.iter().cloned().collect()
}

// ---- the data files ----------------------------------------------------------

/// The data files read and name everything; a file missing an archetype is
/// refused.
#[test]
fn the_data_files_read_and_name_everything() {
    let archetypes = parse_archetypes(include_str!("../../../data/ai/archetypes.ron")).unwrap();
    for archetype in Archetype::ALL {
        assert_eq!(archetypes[&archetype], archetype.def());
    }
    let levels = parse_difficulty(include_str!("../../../data/ai/difficulty.ron")).unwrap();
    assert_eq!(levels[&DifficultyLevel::Normal], Difficulty::default());
    // A file missing an archetype is refused, and names it.
    let error = parse_archetypes("{}").unwrap_err();
    assert!(error.contains("Brawler"), "{error}");
    assert!(parse_difficulty("{}").is_err());
}

#[test]
fn the_presets_are_the_designs() {
    let normal = Difficulty::preset(DifficultyLevel::Normal);
    assert_eq!(normal.prediction, Prediction::ReachHabit);
    assert_eq!(normal.habit_window, 2);
    assert_eq!(normal.worst_case_pct, 25);
    assert_eq!(normal.jitter_pct, 5);
    assert_eq!(normal.focus_discipline, 70);
    assert_eq!(normal.coordination, Coordination::Side);
    assert_eq!(normal.yield_willingness_pct, 50);
    assert_eq!(normal.max_candidates, 24);

    let easy = Difficulty::preset(DifficultyLevel::Easy);
    assert_eq!(easy.prediction, Prediction::Reach);
    assert_eq!(easy.jitter_pct, 15);
    assert_eq!(easy.coordination, Coordination::Pairs);

    let hard = Difficulty::preset(DifficultyLevel::Hard);
    assert_eq!(hard.prediction, Prediction::ReachHabit);
    assert_eq!(hard.worst_case_pct, 50);
    assert_eq!(hard.coordination, Coordination::Side);
    assert_eq!(hard.jitter_pct, 0);
}

/// A saved fight keeps its own copy of the numbers; a memory saved without
/// the tables takes the built-in ones.
#[test]
fn a_fight_keeps_its_own_copy_of_the_numbers() {
    let mut f = Fight::new(0, 1, field(), [fighter(A, 0, 2, 2), fighter(B, 1, 6, 2)]);
    f.ai.archetypes
        .get_mut(&Archetype::Brawler)
        .unwrap()
        .break_at = 99;
    let reloaded: Fight = ron::from_str(&ron::to_string(&f).unwrap()).unwrap();
    assert_eq!(reloaded.ai.def(Archetype::Brawler).break_at, 99);
    // A memory saved without the tables takes the built-in ones.
    let memory: AiMemory = ron::from_str("(profiles: {})").unwrap();
    assert_eq!(memory, AiMemory::default());
    assert_eq!(memory.def(Archetype::Guard), Archetype::Guard.def());
}

#[test]
fn the_dials_shift_every_archetype() {
    let mut memory = AiMemory::default();
    memory.difficulty.break_shift = 10;
    memory.difficulty.aggression_shift = -20;
    let built_in = Archetype::Raider.def();
    let shifted = memory.def(Archetype::Raider);
    assert_eq!(shifted.break_at, built_in.break_at + 10);
    assert_eq!(shifted.weights.aggression, built_in.weights.aggression - 20);
}

#[test]
fn without_conditions_a_raider_plans_no_run() {
    let mut f = Fight::new(0, 1, field(), [fighter(A, 0, 2, 2), fighter(B, 1, 8, 2)]);
    profile(&mut f, B, Archetype::Raider, 80);
    assert!(plan_side(&f, Side(1)).plans[&B].plan.condition.is_some());
    f.ai.difficulty.use_conditions = false;
    assert!(plan_side(&f, Side(1)).plans[&B].plan.condition.is_none());
}

#[test]
fn in_pairs_no_more_than_two_go_for_one() {
    let mut weak = fighter(A, 0, 2, 4);
    weak.health = 30;
    let mut f = Fight::new(
        0,
        3,
        field(),
        [
            weak,
            fighter(D, 0, 2, 9),
            fighter(B, 1, 5, 3),
            fighter(C, 1, 5, 4),
            fighter(ActorKey(5), 1, 5, 5),
        ],
    );
    for k in [B, C, ActorKey(5)] {
        profile(&mut f, k, Archetype::Raider, 90);
    }
    f.ai.difficulty.coordination = Coordination::Pairs;
    f.ai.difficulty.overkill_pct = 1000;
    f.ai.difficulty.jitter_pct = 0;
    let on_a = plan_side(&f, Side(1))
        .plans
        .values()
        .filter(|p| p.plan.orders.iter().any(|o| o.target() == Some(A)))
        .count();
    assert!(on_a <= 2, "{on_a} went for the same fighter");
}

#[test]
fn a_surrender_setting_round_trips_through_the_factions_file() {
    let text = r#"(
        default_hostility: 50,
        factions: [
            (key: "wolves", name: "Wolves", surrender: Some(false)),
            (key: "folk", name: "Folk"),
        ],
    )"#;
    let file = parse_factions_file(text).unwrap();
    assert_eq!(file.factions[0].surrender, Some(false));
    assert_eq!(file.factions[1].surrender, None);
    let again = parse_factions_file(&factions_file_text(&file)).unwrap();
    assert_eq!(again, file);
}

// ---- yielding in the resolver ---------------------------------------------

/// A yield takes a fighter out where it stands, a side that has all
/// yielded has lost, and nobody strikes a fighter who yielded.
#[test]
fn a_yield_takes_a_fighter_out_where_it_stands() {
    let mut f = Fight::new(
        0,
        1,
        field(),
        [
            fighter(A, 0, 2, 2),
            fighter(B, 1, 6, 2),
            fighter(C, 1, 6, 4),
        ],
    );
    let events = f
        .resolve_round(&plans(&[(B, Plan::of([Order::Yield]))]))
        .unwrap();
    assert!(events.contains(&CombatEvent::Yielded { actor: B }));
    let b = f.fighter(B).unwrap();
    assert_eq!(b.standing, Standing::Yielded);
    assert_eq!(b.cell, Cell::new(6, 2));
    assert!(!b.is_up());
    assert_eq!(f.outcome, None);
    f.resolve_round(&plans(&[(C, Plan::of([Order::Yield]))]))
        .unwrap();
    assert_eq!(f.outcome, Some(Outcome::Won(Side(0))));

    // Nobody strikes a fighter who yielded.
    let mut f = Fight::new(0, 1, field(), [fighter(A, 0, 2, 2), fighter(B, 1, 3, 2)]);
    let strike = Order::Attack {
        target: B,
        heavy: false,
    };
    // C keeps the fight going.
    f.fighters.insert(C, fighter(C, 1, 9, 9));
    let events = f
        .resolve_round(&plans(&[
            (A, Plan::of([strike, strike])),
            (B, Plan::of([Order::Yield])),
        ]))
        .unwrap();
    assert!(events
        .iter()
        .all(|e| !matches!(e, CombatEvent::AttackResolved { target: B, .. })));
    assert!(events.contains(&CombatEvent::TargetGone {
        attacker: A,
        target: B
    }));
}

// ---- who yields --------------------------------------------------------------

/// B is broken (morale 0 against a break value of 25), in a field with no
/// way out, and yields whenever it may.
fn cornered(archetype: Archetype) -> Fight {
    let mut f = Fight::new(
        0,
        1,
        FightGrid::open(12, 12),
        [fighter(A, 0, 2, 2), fighter(B, 1, 3, 2)],
    );
    profile(&mut f, B, archetype, 0);
    f.ai.difficulty.yield_willingness_pct = 100;
    f
}

/// A cornered, broken person yields; one whose faction never surrenders
/// fights on; an animal never yields; and unwilling people do not yield.
#[test]
fn a_cornered_broken_person_yields_unless_something_forbids_it() {
    let f = cornered(Archetype::Brawler);
    let planned = plan_side(&f, Side(1));
    assert!(planned.broke.contains(&B));
    assert_eq!(planned.plans[&B].reason, ReasonTag::Yield);
    assert_eq!(planned.plans[&B].plan.orders, vec![Order::Yield]);

    let mut f = cornered(Archetype::Brawler);
    f.ai.profiles.get_mut(&B).unwrap().yields = false;
    let planned = plan_side(&f, Side(1));
    assert_eq!(planned.plans[&B].reason, ReasonTag::Defend);

    for archetype in [Archetype::Beast, Archetype::PackHunter] {
        let f = cornered(archetype);
        let planned = plan_side(&f, Side(1));
        assert!(planned.broke.contains(&B), "{archetype:?}");
        assert_ne!(planned.plans[&B].reason, ReasonTag::Yield, "{archetype:?}");
        assert!(planned.plans[&B]
            .plan
            .orders
            .iter()
            .all(|o| *o != Order::Yield));
    }

    let mut f = cornered(Archetype::Brawler);
    f.ai.difficulty.yield_willingness_pct = 0;
    for seed in 0..20 {
        f.seed = seed;
        assert_ne!(plan_side(&f, Side(1)).plans[&B].reason, ReasonTag::Yield);
    }
}

#[test]
fn a_side_whose_leader_fell_and_lost_half_gives_up() {
    // The way out is open, but the leader is Downed and two of three are
    // down.
    let mut f = Fight::new(
        0,
        1,
        field(),
        [
            fighter(A, 0, 9, 2),
            fighter(B, 1, 3, 2),
            fighter(C, 1, 3, 6),
            fighter(D, 1, 3, 8),
        ],
    );
    profile(&mut f, B, Archetype::Brawler, 0);
    profile(&mut f, C, Archetype::Brawler, 60).leader = true;
    f.fighters.get_mut(&C).unwrap().standing = Standing::Downed;
    f.fighters.get_mut(&D).unwrap().standing = Standing::Downed;
    f.ai.difficulty.yield_willingness_pct = 100;
    assert_eq!(way_out(&f, f.fighter(B).unwrap()), WayOut::Free);
    assert_eq!(plan_side(&f, Side(1)).plans[&B].reason, ReasonTag::Yield);
}

// ---- runs that can be cut ------------------------------------------------------

/// A run past an opponent is cut and becomes a break-off; a clear run is a
/// run.
#[test]
fn a_run_past_an_opponent_is_cut_and_becomes_a_break_off() {
    // A stands between B and the only way out.
    let mut f = Fight::new(0, 1, field(), [fighter(A, 0, 3, 5), fighter(B, 1, 5, 5)]);
    profile(&mut f, B, Archetype::Raider, 0);
    f.ai.difficulty.yield_willingness_pct = 0;
    assert!(matches!(way_out(&f, f.fighter(B).unwrap()), WayOut::Cut(_)));
    let planned = plan_side(&f, Side(1));
    assert_eq!(planned.plans[&B].reason, ReasonTag::BreakOff);
    let Order::MoveToTile { cell } = planned.plans[&B].plan.orders[0] else {
        panic!("a break-off is a move to a cell");
    };
    assert!(cell.distance(Cell::new(3, 5)) > 2);

    // A clear run is a run.
    let mut f = Fight::new(0, 1, field(), [fighter(A, 0, 9, 5), fighter(B, 1, 5, 5)]);
    profile(&mut f, B, Archetype::Raider, 0);
    assert_eq!(way_out(&f, f.fighter(B).unwrap()), WayOut::Free);
    let planned = plan_side(&f, Side(1));
    assert_eq!(planned.plans[&B].reason, ReasonTag::Flee);
    assert_eq!(planned.plans[&B].plan.orders, vec![Order::Flee]);
}

// ---- leaders --------------------------------------------------------------------

#[test]
fn a_leader_on_its_feet_steadies_the_rest() {
    let mut f = Fight::new(
        0,
        1,
        field(),
        [
            fighter(A, 0, 2, 2),
            fighter(B, 1, 8, 2),
            fighter(C, 1, 8, 4),
        ],
    );
    profile(&mut f, B, Archetype::Brawler, 50);
    profile(&mut f, C, Archetype::Brawler, 50);
    let without = morale_now(&f, &f.ai, f.fighter(B).unwrap());
    f.ai.profiles.get_mut(&C).unwrap().leader = true;
    assert_eq!(
        morale_now(&f, &f.ai, f.fighter(B).unwrap()),
        without + LEADER_UP
    );
    // The leader does not lead itself.
    assert_eq!(morale_now(&f, &f.ai, f.fighter(C).unwrap()), 50);
}

#[test]
fn when_the_leader_falls_the_rest_are_shaken() {
    let mut f = Fight::new(
        0,
        1,
        field(),
        [
            fighter(A, 0, 2, 2),
            fighter(B, 1, 8, 2),
            fighter(C, 1, 8, 4),
            fighter(D, 1, 8, 6),
        ],
    );
    for k in [B, C, D] {
        profile(&mut f, k, Archetype::Brawler, 60);
    }
    f.ai.profiles.get_mut(&C).unwrap().leader = true;
    let before = f.clone();
    let events = f
        .resolve_round(&plans(&[(C, Plan::of([Order::Yield]))]))
        .unwrap();
    let mut ai = std::mem::take(&mut f.ai);
    ai.observe(&before, &f, &events);
    f.ai = ai;
    assert!(f.ai.shaken.contains(&Side(1)));
    assert_eq!(f.ai.morale[&B], 60 + SHOCK_LEADER_FELL);
    assert_eq!(f.ai.morale[&D], 60 + SHOCK_LEADER_FELL);
    // A shaken side rolls even at a morale that would never break: over
    // enough seeds someone goes.
    let broke = (0..40)
        .filter(|seed| {
            let mut g = f.clone();
            g.seed = *seed;
            !plan_side(&g, Side(1)).broke.is_empty()
        })
        .count();
    assert!(broke > 0);
    // The roll is for the round after the fall only.
    let before = f.clone();
    let events = f.resolve_round(&BTreeMap::new()).unwrap();
    let mut ai = std::mem::take(&mut f.ai);
    ai.observe(&before, &f, &events);
    f.ai = ai;
    assert!(f.ai.shaken.is_empty());
}

// ---- packs ------------------------------------------------------------------------

/// Three wolves against one, of whom `down` have fallen; every one still up
/// is badly hurt.
fn pack(down: &[ActorKey]) -> Fight {
    let wolf = |key, y| {
        let mut wolf = fighter(key, 1, 7, y);
        wolf.health = 10;
        if down.contains(&key) {
            (wolf.health, wolf.standing) = (0, Standing::Downed);
        }
        wolf
    };
    let mut f = Fight::new(
        0,
        1,
        field(),
        [fighter(A, 0, 2, 2), wolf(B, 2), wolf(C, 4), wolf(D, 6)],
    );
    for k in [B, C, D] {
        profile(&mut f, k, Archetype::PackHunter, 80);
    }
    f
}

/// Casimir, 31 Dec 2026: "Wolves should not run away unless you kill their
/// alpha or over half their pack."
#[test]
fn a_pack_breaks_as_one_when_its_leader_or_most_of_it_is_down() {
    let broke = |f: &Fight| plan_side(f, Side(1)).broke.len();
    assert_eq!(broke(&pack(&[])), 0, "hurt, and it holds");
    assert_eq!(broke(&pack(&[C])), 0, "one of three is down");
    assert_eq!(broke(&pack(&[C, D])), 1, "two of three are");
    let mut led = pack(&[C]);
    led.ai.profiles.get_mut(&B).unwrap().leader = true;
    assert_eq!(broke(&led), 0, "another than the leader is down");
    let mut led = pack(&[C]);
    led.ai.profiles.get_mut(&C).unwrap().leader = true;
    assert_eq!(broke(&led), 2, "the leader is");
}

#[test]
fn hunting_animals_break_when_outnumbered() {
    let mut f = Fight::new(
        0,
        1,
        field(),
        [
            fighter(A, 0, 2, 2),
            fighter(D, 0, 2, 4),
            fighter(B, 1, 7, 2),
        ],
    );
    profile(&mut f, B, Archetype::PackHunter, 100);
    assert!(plan_side(&f, Side(1)).broke.contains(&B));
    // A beast that is not a hunter stands its ground.
    profile(&mut f, B, Archetype::Beast, 100);
    assert!(plan_side(&f, Side(1)).broke.is_empty());
}

#[test]
fn a_pack_stalks_until_every_hunter_is_in_position() {
    // A 30-wide field: one hunter is close, the other far behind.
    let mut grid = FightGrid::open(30, 12);
    for y in 0..12 {
        grid.exits.insert(Cell::new(0, y));
    }
    let mut f = Fight::new(
        0,
        1,
        grid,
        [
            fighter(A, 0, 2, 5),
            fighter(B, 1, 9, 5),
            fighter(C, 1, 26, 5),
        ],
    );
    profile(&mut f, B, Archetype::PackHunter, 100);
    profile(&mut f, C, Archetype::PackHunter, 100);
    let planned = plan_side(&f, Side(1));
    // B is within Far already and waits; C closes to Far.
    assert_eq!(planned.plans[&B].plan.orders, vec![Order::Hold]);
    assert_eq!(
        planned.plans[&C].plan.orders,
        vec![Order::MoveToActor {
            target: A,
            band: RangeBand::Far
        }]
    );
    // Once both are within Far they hunt.
    f.fighters.get_mut(&C).unwrap().cell = Cell::new(10, 7);
    let planned = plan_side(&f, Side(1));
    assert!(planned
        .plans
        .values()
        .all(|p| p.reason != ReasonTag::Reposition));
}
