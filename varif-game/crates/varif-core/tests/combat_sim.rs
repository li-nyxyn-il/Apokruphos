//! The combat AI's tuning sim and benchmark fight (NPC Combat AI 11, items
//! 11 and 13).

use varif_core::combat::{bench_fight, plan_side, simulate, Archetype, Side, FOES};

#[test]
fn the_sim_counts_every_fight_once_and_replays_the_same() {
    let tally = simulate(Archetype::Raider, 3, 7);
    assert_eq!(tally, simulate(Archetype::Raider, 3, 7));
    assert_eq!(tally.fights, 3);
    assert_eq!(tally.foes, 9);
    let ends = tally.party_won + tally.foes_won + tally.nobody_standing + tally.unfinished;
    assert_eq!(ends, 3);
    assert!(tally.rounds > 0 && tally.broke <= tally.foes);
}

#[test]
fn the_bench_fight_is_sixteen_ai_foes_against_six() {
    let fight = bench_fight(1);
    let count = |side| fight.fighters.values().filter(|f| f.side == side).count();
    assert_eq!((count(FOES), count(Side::PARTY)), (16, 6));
    assert_eq!(plan_side(&fight, FOES).plans.len(), 16);
}

/// Fights against someone who holds a post once stalled: a third of them
/// were still going at the round cap.
#[test]
fn fights_against_a_held_post_end() {
    for archetype in [Archetype::Guard, Archetype::Anchor] {
        let tally = simulate(archetype, 40, 1);
        assert!(tally.unfinished <= 2, "{archetype:?}: {tally:?}");
    }
}
