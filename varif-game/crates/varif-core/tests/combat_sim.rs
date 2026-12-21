//! The combat AI's tuning sim and benchmark fight (NPC Combat AI 11, items
//! 11 and 13).

use varif_core::combat::{
    bench_fight, plan_side, play_planned_round, sim_fight, simulate, Archetype, Outcome, Side,
    SimTally, FOES, SIM_ROUND_CAP,
};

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

/// The PLACEHOLDER balance target is 40% to 75% of fights won by the party
/// over 1,000 fights (`sim-fights`). 200 fights are noisier, so the limits
/// here are wider.
fn balanced(archetype: Archetype) {
    let tally = simulate(archetype, 200, 1);
    let won = SimTally::percent(tally.party_won, tally.fights);
    assert!((30..=85).contains(&won), "{archetype:?} {won}%: {tally:?}");
    assert!(tally.unfinished < 20, "{archetype:?}: {tally:?}");
}

#[test]
fn brawlers_are_a_fair_fight() {
    balanced(Archetype::Brawler);
}

#[test]
fn raiders_are_a_fair_fight() {
    balanced(Archetype::Raider);
}

#[test]
fn guards_are_a_fair_fight() {
    balanced(Archetype::Guard);
}

#[test]
fn beasts_are_a_fair_fight() {
    balanced(Archetype::Beast);
}

#[test]
fn pack_hunters_are_a_fair_fight() {
    balanced(Archetype::PackHunter);
}

#[test]
fn anchors_are_a_fair_fight() {
    balanced(Archetype::Anchor);
}

#[test]
fn skittish_and_avoiding_animals_still_run() {
    for archetype in [Archetype::Skittish, Archetype::Avoider] {
        let tally = simulate(archetype, 50, 1);
        assert_eq!(tally.fled, tally.foes, "{archetype:?}: {tally:?}");
    }
}

/// Brawlers against brawlers is an even fight, so neither end of the field
/// may be the better one to start from. It once won two fights in three.
#[test]
fn neither_end_of_the_field_is_the_better_one() {
    let mut left_won = 0;
    for seed in 1..=300 {
        let mut fight = sim_fight(Archetype::Brawler, seed);
        while fight.outcome.is_none() && fight.round < SIM_ROUND_CAP {
            play_planned_round(&mut fight).unwrap();
        }
        left_won += u32::from(fight.outcome == Some(Outcome::Won(Side::PARTY)));
    }
    assert!((120..=180).contains(&left_won), "{left_won} of 300");
}
