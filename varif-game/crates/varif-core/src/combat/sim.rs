//! The combat AI's tuning sim and benchmark fight (NPC Combat AI 11, items
//! 11 and 13; tracker C3d). The sim plays many fights with the planner on
//! every side and counts how they end, so the archetypes can be tuned
//! without hand play. The benchmark fight is the largest the AI is built
//! for: 16 AI actors against a party of 6 (AI design R4).

use std::collections::{BTreeMap, BTreeSet};

use super::{
    plan_side, ActorKey, AiProfile, Archetype, Cell, CombatEvent, Combatant, DamageKind, Fight,
    FightGrid, Outcome, PlanError, RangeBand, Side, Weapon, DEFAULT_MORALE, FOES,
};
use crate::mob::{mob, MobId};

/// A fight that has not ended after this many rounds counts as unfinished.
pub const SIM_ROUND_CAP: u32 = 200;

/// The archetypes the sim pits against the party. Wraiths are left out:
/// they fight resilience and fear rites, so a plain sword fight says
/// nothing about them.
pub const SIM_ARCHETYPES: [Archetype; 8] = [
    Archetype::Brawler,
    Archetype::Raider,
    Archetype::Guard,
    Archetype::Beast,
    Archetype::PackHunter,
    Archetype::Skittish,
    Archetype::Avoider,
    Archetype::Anchor,
];

/// PLACEHOLDER: everyone in the sim but a pack of wolves fights with the common sword of
/// `data/trade.ron`, so only the archetypes differ.
const SIM_SWORD: Weapon = Weapon {
    min: 10,
    max: 20,
    reach: RangeBand::Engaged,
    kind: DamageKind::Cut,
    class: super::WeaponClass::Blade,
    hit: 10,
};

/// Plays one round with the planner on every side still standing, the way
/// auto-resolve does, and lets the planner remember it.
pub fn play_planned_round(fight: &mut Fight) -> Result<Vec<CombatEvent>, PlanError> {
    let sides: BTreeSet<Side> = fight
        .fighters
        .values()
        .filter(|f| f.is_up())
        .map(|f| f.side)
        .collect();
    let planned: Vec<_> = sides.iter().map(|&side| plan_side(fight, side)).collect();
    let orders = planned.iter().flat_map(|p| p.orders()).collect();
    let before = fight.clone();
    let events = fight.resolve_round(&orders)?;
    for p in &planned {
        fight.ai.apply(p);
    }
    let mut ai = std::mem::take(&mut fight.ai);
    ai.observe(&before, fight, &events);
    fight.ai = ai;
    Ok(events)
}

/// How a run of fights against one archetype went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SimTally {
    pub fights: u32,
    pub party_won: u32,
    pub foes_won: u32,
    pub nobody_standing: u32,
    /// Fights still going at [`SIM_ROUND_CAP`].
    pub unfinished: u32,
    /// Rounds played, over all fights.
    pub rounds: u32,
    /// Foes fielded, over all fights.
    pub foes: u32,
    /// Foes that broke at least once.
    pub broke: u32,
    pub fled: u32,
    pub yielded: u32,
    pub downed: u32,
}

impl SimTally {
    /// Rounds per fight, in tenths.
    pub fn rounds_per_fight_tenths(&self) -> u32 {
        (self.rounds * 10).checked_div(self.fights).unwrap_or(0)
    }

    /// `count` out of `of`, as a whole percentage.
    pub fn percent(count: u32, of: u32) -> u32 {
        (count * 100).checked_div(of).unwrap_or(0)
    }
}

/// A sim fight: three party brawlers against three foes of `archetype`, or four
/// wolves, across a 12 by 12 field whose left and right columns are ways out.
pub fn sim_fight(archetype: Archetype, seed: u64) -> Fight {
    let mut grid = FightGrid::open(12, 12);
    for y in 0..12 {
        grid.exits.insert(Cell::new(0, y));
        grid.exits.insert(Cell::new(11, y));
    }
    // A pack fights to the end while its leader stands, so it is weighed with
    // wolves' own teeth, and four of them.
    let wolf = mob(&MobId::new("wolf")).filter(|_| archetype == Archetype::PackHunter);
    let mut fighters = Vec::new();
    for i in 0..3 {
        fighters.push(sword(
            ActorKey(1 + i),
            Side::PARTY,
            Cell::new(2, 3 + 3 * i as i32),
        ));
        let (key, cell) = (ActorKey(11 + i), Cell::new(9, 3 + 3 * i as i32));
        fighters.push(match wolf {
            Some(wolf) => Combatant::from_mob(key, FOES, cell, wolf),
            None => sword(key, FOES, cell),
        });
    }
    let fourth = (ActorKey(14), Cell::new(10, 5));
    if let Some(wolf) = wolf {
        fighters.push(Combatant::from_mob(fourth.0, FOES, fourth.1, wolf));
    }
    let mut fight = Fight::new(0, seed, grid, fighters);
    for f in fight.fighters.values().filter(|f| f.side == FOES) {
        fight
            .ai
            .profiles
            .insert(f.key, AiProfile::new(archetype, DEFAULT_MORALE, f.cell));
    }
    if archetype == Archetype::PackHunter {
        let mut pack = fight.ai.profiles.values_mut();
        pack.next()
            .into_iter()
            .for_each(|first| first.leader = true);
    }
    fight
}

/// Plays `count` sim fights against `archetype`, with seeds from
/// `first_seed` on. The same arguments always give the same tally.
pub fn simulate(archetype: Archetype, count: u32, first_seed: u64) -> SimTally {
    let mut tally = SimTally::default();
    for n in 0..u64::from(count) {
        let mut fight = sim_fight(archetype, first_seed.wrapping_add(n));
        let foes: BTreeSet<ActorKey> = fight
            .fighters
            .values()
            .filter(|f| f.side == FOES)
            .map(|f| f.key)
            .collect();
        let mut broke = BTreeSet::new();
        let mut rounds = 0;
        while fight.outcome.is_none() && rounds < SIM_ROUND_CAP {
            let Ok(events) = play_planned_round(&mut fight) else {
                break;
            };
            rounds += 1;
            broke.extend(fight.ai.broken.intersection(&foes).copied());
            for event in &events {
                match event {
                    CombatEvent::Fled { actor } if foes.contains(actor) => tally.fled += 1,
                    CombatEvent::Yielded { actor } if foes.contains(actor) => tally.yielded += 1,
                    CombatEvent::Downed { actor } if foes.contains(actor) => tally.downed += 1,
                    _ => {}
                }
            }
        }
        tally.fights += 1;
        tally.rounds += rounds;
        tally.foes += foes.len() as u32;
        tally.broke += broke.len() as u32;
        match fight.outcome {
            Some(Outcome::Won(side)) if side == Side::PARTY => tally.party_won += 1,
            Some(Outcome::Won(_)) => tally.foes_won += 1,
            Some(Outcome::NobodyStanding) => tally.nobody_standing += 1,
            None => tally.unfinished += 1,
        }
    }
    tally
}

/// Every archetype of [`SIM_ARCHETYPES`], `count` fights each.
pub fn simulate_all(count: u32, first_seed: u64) -> BTreeMap<Archetype, SimTally> {
    SIM_ARCHETYPES
        .iter()
        .map(|&a| (a, simulate(a, count, first_seed)))
        .collect()
}

/// The benchmark fight: 16 AI foes, a mix of every sim archetype, against
/// a party of 6, on a 24 by 24 field.
pub fn bench_fight(seed: u64) -> Fight {
    let mut grid = FightGrid::open(24, 24);
    for y in 0..24 {
        grid.exits.insert(Cell::new(0, y));
    }
    let mut fighters = Vec::new();
    for i in 0..6 {
        fighters.push(sword(
            ActorKey(1 + i),
            Side::PARTY,
            Cell::new(4, 4 + 3 * i as i32),
        ));
    }
    for i in 0..16 {
        let cell = Cell::new(16 + (i % 2) as i32 * 3, 1 + 3 * (i / 2) as i32);
        fighters.push(sword(ActorKey(101 + i), FOES, cell));
    }
    let mut fight = Fight::new(0, seed, grid, fighters);
    for (i, f) in fight
        .fighters
        .values()
        .filter(|f| f.side == FOES)
        .enumerate()
    {
        let archetype = SIM_ARCHETYPES[i % SIM_ARCHETYPES.len()];
        fight
            .ai
            .profiles
            .insert(f.key, AiProfile::new(archetype, DEFAULT_MORALE, f.cell));
    }
    fight
}

fn sword(key: ActorKey, side: Side, cell: Cell) -> Combatant {
    let mut f = Combatant::new(key, side, cell);
    f.weapon = SIM_SWORD;
    f
}
