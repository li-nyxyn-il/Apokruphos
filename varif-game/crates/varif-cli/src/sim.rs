//! `sim-fights` and `bench-ai`: the combat AI's tuning sim and benchmark
//! (NPC Combat AI 11, items 11 and 13).

use std::time::{Duration, Instant};

use varif_core::combat::live::bouts::{bout, weigh, Band, ARMS};
use varif_core::combat::{
    bench_fight, plan_side, play_planned_round, simulate_all, Side, SimTally, DEFAULT_MORALE, FOES,
    SIM_ARCHETYPES, SIM_ROUND_CAP,
};

/// One frame at 60 frames a second, the budget a side's planning must sit
/// well under (AI design R4).
const FRAME: Duration = Duration::from_micros(16_667);

/// `sim-fights [fights] [first seed]`: plays that many fights (1,000 by
/// default) against each archetype and prints how they went.
pub fn run_sim(args: &[String]) -> i32 {
    let (Some(count), Some(seed)) = (number(args, 0, 1_000), number(args, 1, 1)) else {
        eprintln!("usage: sim-fights [fights per archetype] [first seed]");
        return 2;
    };
    println!("{count} fights per archetype: 3 party brawlers against 3 foes, same swords.");
    println!(
        "{:<11} {:>6} {:>6} {:>6} {:>7} {:>7} {:>6} {:>6} {:>6} {:>6}",
        "archetype", "party", "foes", "none", "unfin.", "rounds", "broke", "fled", "yield", "down"
    );
    for (archetype, t) in simulate_all(count as u32, seed) {
        let foe = |n| format!("{}%", SimTally::percent(n, t.foes));
        let fight = |n| format!("{}%", SimTally::percent(n, t.fights));
        let rounds = t.rounds_per_fight_tenths();
        println!(
            "{:<11} {:>6} {:>6} {:>6} {:>7} {:>7} {:>6} {:>6} {:>6} {:>6}",
            format!("{archetype:?}"),
            fight(t.party_won),
            fight(t.foes_won),
            fight(t.nobody_standing),
            fight(t.unfinished),
            format!("{}.{}", rounds / 10, rounds % 10),
            foe(t.broke),
            foe(t.fled),
            foe(t.yielded),
            foe(t.downed),
        );
    }
    println!("Fight columns are shares of fights (unfinished: still going at {SIM_ROUND_CAP} rounds); broke, fled, yield and down are shares of foes.");
    0
}

/// `sim-arms [fights] [a side]`: weighs every kind of weapon against every
/// other in fights in real time, that many from each end of the ground (50 by
/// default) and that many a side (3), and then the ways foes fight.
pub fn run_arms(args: &[String]) -> i32 {
    let (Some(fights), Some(many)) = (number(args, 0, 50), number(args, 1, 3)) else {
        eprintln!("usage: sim-arms [fights] [a side]");
        return 2;
    };
    let (fights, many) = (fights.max(1) as u32, many.max(1) as u32);
    println!("{many} a side with common weapons. How often the row beats the column, out of 100:");
    let row = |name: &str, cells: Vec<String>| {
        let cells: String = cells.iter().map(|cell| format!("{cell:>10}")).collect();
        println!("{name:<11}{cells}");
    };
    let names = ARMS.iter().map(|arm| arm.to_string());
    row("", names.chain(["mean".to_string()]).collect());
    for a in ARMS {
        let won = ARMS.map(|b| weigh(a, b, many, fights));
        // Against itself it always comes to 50.
        let mean = (won.iter().sum::<u32>() - 50) / (ARMS.len() as u32 - 1);
        let cells = won.iter().chain([&mean]).map(u32::to_string);
        row(a, cells.collect());
    }
    println!("How often {many} of the party beat so many foes, all with swords, out of 100:");
    let against = [many, many + 1, many + 2];
    row("", against.map(|n| n.to_string()).to_vec());
    let party = Band::of(many, "sword");
    for archetype in SIM_ARCHETYPES {
        let won = against.map(|many| {
            let foes = Band {
                many,
                archetype,
                morale: DEFAULT_MORALE,
                ..party
            };
            let won = |seed: &u64| bout(party, foes, *seed) == Some(Side::PARTY);
            (0..u64::from(fights)).filter(won).count() as u32 * 100 / fights
        });
        row(
            &format!("{archetype:?}"),
            won.map(|n| n.to_string()).to_vec(),
        );
    }
    0
}

/// `bench-ai [fights]`: times the foes' planning in the 16-against-6
/// benchmark fight, every round of that many fights (10 by default).
pub fn run_bench(args: &[String]) -> i32 {
    let Some(count) = number(args, 0, 10) else {
        eprintln!("usage: bench-ai [fights]");
        return 2;
    };
    let mut times = Vec::new();
    for seed in 0..count {
        let mut fight = bench_fight(seed);
        while fight.outcome.is_none() && fight.round <= SIM_ROUND_CAP {
            let start = Instant::now();
            std::hint::black_box(plan_side(&fight, FOES));
            times.push(start.elapsed());
            if play_planned_round(&mut fight).is_err() {
                break;
            }
        }
    }
    if times.is_empty() {
        println!("No rounds were planned.");
        return 1;
    }
    times.sort();
    let mean = times.iter().sum::<Duration>() / times.len() as u32;
    let worst = times[times.len() - 1];
    println!(
        "16 AI foes against a party of 6: {} rounds planned over {count} fights.",
        times.len()
    );
    println!(
        "Foes' planning per round: mean {:?}, median {:?}, worst {:?} (one frame is {:?}).",
        mean,
        times[times.len() / 2],
        worst,
        FRAME
    );
    if worst < FRAME {
        println!("Every round planned inside one frame.");
    } else {
        println!("Some rounds took longer than one frame.");
    }
    0
}

/// The `index`th argument as a number, or `default` when it is missing;
/// `None` when it is not a number.
fn number(args: &[String], index: usize, default: u64) -> Option<u64> {
    match args.get(index) {
        None => Some(default),
        Some(text) => text.parse().ok(),
    }
}
