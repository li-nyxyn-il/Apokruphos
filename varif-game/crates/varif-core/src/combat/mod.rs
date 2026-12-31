//! Character combat: the round resolver (combat spec milestone C1).
//!
//! Combat is semi-turn-based, after Battlestar Galactica Deadlock (Decided,
//! 8 Dec 2026). Every side plans a round of orders at once; the round then
//! resolves in [`SUB_STEPS`] sub-steps of one game second, all fighters
//! acting together. Each sub-step reads only the state at the end of the one
//! before, so nothing depends on who is processed first.
//!
//! A [`Fight`] is a plain value. [`Fight::resolve_round`] takes everyone's
//! [`Plan`]s and returns the round's [`CombatEvent`]s. The same seed and the
//! same plans always give the same events: every random draw is keyed by
//! (fight seed, round, sub-step, fighter, [`Purpose`], index) through
//! [`crate::rng::derive`], never taken off a shared stream.
//!
//! In the world (C2), a fight opens from a trigger, holds the world in
//! turn-based time, plays a round per [`crate::Command::SubmitPlans`] and is
//! written back to the sheets when it ends ([`ActiveFight`]).
//!
//! The sides the player does not command are planned by [`plan_side`]
//! (C3a), which also plays the party in [`crate::Command::AutoResolve`].
//!
//! When a fight is won, the winner decides what happens to the fallen
//! ([`Fate`], C6): the player chooses for the party, and any other side
//! draws from its faction's [`DefeatTable`]. Hard hits and going down leave
//! lasting [`Wound`]s that heal over days.
//!
//! Animals fight too (C5, [`crate::mob`]): a hunt or a hostile road
//! encounter puts a pack or herd on the other side, played by its
//! temperament, and a beaten animal is killed for its carcass or left.
//!
//! Spirits, rites and mounts (C7): a wraith's reach drains resilience,
//! ordinary weapons pass through it, and only a [`Order::Rite`], a ward
//! ([`Order::Ward`]) or a spirit-bane item answers it. A kryptid is a
//! wraith with a body that weapons can slay. A party travelling on
//! horseback fights mounted ([`Mount`]): rider and horse are one unit, a
//! strike lands on either, and a horse can be killed under its rider.
//!
//! Haunting (C8, [`Haunt`]): a spirit that beats the party, that a rite
//! is performed wrongly against, or whose kryptid body is slain with an
//! ordinary weapon haunts the player: a flat cut to maximum resilience
//! until a proper rite ends it, and a fight again after nights in the
//! mountains or whenever new wraiths are met.

mod event;
mod fate;
mod fighter;
mod grid;
mod haunt;
mod key;
pub mod live;
mod order;
mod planner;
mod resolve;
mod scene;
mod sim;
mod tactics;
mod wild;
mod wound;

pub use event::{CombatEvent, Contact, Grasp, Outcome, RiteHalf, Struck, WhiffReason};
pub use fate::{
    accepts_yield, pick_fate, DefeatTable, Fate, FateRule, ACCEPT_BELOW_AGGRESSION,
    ACCEPT_LETHAL_PCT, DEFAULT_FATE_PCT, D_ACCEPT,
};
pub use fighter::{
    speed_for_vitality, Binding, Combatant, DamageKind, Mount, MountState, RiteUnmoved, Side,
    Standing, Weapon, WeaponClass, MOUNTED_PACE_BONUS, SPEED_BRISK, SPEED_NORMAL, SPEED_SLOW,
};
pub use grid::{Cell, FightGrid, RangeBand, DIAGONAL_COST, STEP_COST};
pub use haunt::{
    CampRite, Haunt, HauntSource, HauntState, HAUNT_RESILIENCE_PENALTY, MAX_HAUNT_PENALTY,
    MOUNTAIN_ELEVATION, MOUNTAIN_NIGHTS_TO_RETURN,
};
pub use key::{fnv1a64, ActorKey, ActorKind};
pub use order::{
    Condition, Order, Plan, PlanError, Trigger, DEFEND_STEPS, DISMOUNT_STEPS, HEAVY_ATTACK_STEPS,
    HOLD_STEPS, LIGHT_ATTACK_STEPS, RANGED_ATTACK_STEPS, RITE_REACH, RITE_STEPS, SUB_STEPS,
    WARD_STEPS, YIELD_STEPS,
};
pub use planner::{
    health_band, morale_now, parse_archetypes, parse_difficulty, plan_side, pool_band, ActorPlan,
    AiMemory, AiProfile, Archetype, ArchetypeDef, BreakResponse, Coordination, Difficulty,
    DifficultyLevel, Focus, Move, Perception, Prediction, ReasonTag, SidePlans, Weights,
    ALLY_ON_TARGET, BREAK_CHANCE, BREAK_CHANCE_PER_POINT, CORNERED_SUB_STEPS, DEFAULT_MORALE,
    D_JITTER_BASE, D_MORALE, D_RETREAT_BASE, D_TARGET_TIE, D_YIELD, HEAVY_FATIGUE_FLOOR, LEADER_UP,
    MAX_MORALE, MAX_OUTNUMBERED, OUTNUMBERED, QUIET_ROUNDS, RALLY, RALLY_ROUNDS, RITE_ODDS_TO_TRY,
    SHOCK_ALLY_DOWNED, SHOCK_BAND_DROP, SHOCK_DOWNED_OPPONENT, SHOCK_LEADER_FELL, SHOCK_QUIET,
    SHOCK_RITE, SHOCK_TOOK_DAMAGE, SHOCK_WARD,
};
pub use resolve::{
    defend_bonus, fatigue_penalty, level_bonus, mount_hit_pct, soaked, strike_chance, to_hit,
    BASE_HIT, BOUND_ROUNDS, DEFEND_BONUS, HEAVY_FATIGUE_COST, MOUNT_HIT_PCT, WARD_BONUS,
    WARD_ROUNDS,
};
pub(crate) use scene::winner_person;
pub use scene::{
    ActiveFight, FightCause, Stands, FOES, MAX_AUTO_ROUNDS, ROUND_SECONDS, SCENE_HEIGHT,
    SCENE_WIDTH,
};
pub use sim::{
    bench_fight, play_planned_round, sim_fight, simulate, simulate_all, SimTally, SIM_ARCHETYPES,
    SIM_ROUND_CAP,
};
pub use tactics::{
    as_seen, follow_through, preview, safest_cell, strike_value, trace, walk, way_out, zone, Trace,
    Trajectory, WayOut, Zone,
};
pub use wound::{
    Severity, Wound, DOWNED_SEVERITY, GRAVE_DAMAGE, MIN_MAX_HEALTH, SERIOUS_DAMAGE, WOUND_DAMAGE,
};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The version of the combat draw scheme. A fight saved under another
/// version would not replay the same, so a change to [`crate::rng::derive`]
/// or to how draws are keyed must bump this.
pub const COMBAT_RNG_VERSION: u32 = 1;

/// What a random draw is for. Never reorder or renumber: the number is part
/// of every draw's key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Purpose {
    Hit = 0,
    Damage = 1,
    TieBreak = 2,
    Morale = 3,
    Ai = 4,
    HitLocation = 5,
    Fate = 6,
    /// Whether a rite is performed correctly, and what it does (C7).
    Rite = 7,
}

/// The sub-step number used for draws made outside the sub-steps: planning
/// and the end-of-round settling.
pub const OUTSIDE_SUB_STEPS: u8 = 0xFF;

/// One fight in progress.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fight {
    pub id: u32,
    /// Every draw of the fight is keyed from this.
    pub seed: u64,
    pub combat_rng_version: u32,
    /// The round about to be played, from 1.
    pub round: u32,
    pub grid: FightGrid,
    pub fighters: BTreeMap<ActorKey, Combatant>,
    /// Set once the fight is over. No more rounds are played.
    #[serde(default)]
    pub outcome: Option<Outcome>,
    /// What the planner remembers between rounds (AI design R3).
    #[serde(default)]
    pub ai: AiMemory,
}

impl Fight {
    /// A fight about to play its first round. Fighters given twice keep the
    /// last; the order they are given in does not matter.
    pub fn new(
        id: u32,
        seed: u64,
        grid: FightGrid,
        fighters: impl IntoIterator<Item = Combatant>,
    ) -> Fight {
        Fight {
            id,
            seed,
            combat_rng_version: COMBAT_RNG_VERSION,
            round: 1,
            grid,
            fighters: fighters.into_iter().map(|f| (f.key, f)).collect(),
            outcome: None,
            ai: AiMemory::default(),
        }
    }

    pub fn fighter(&self, key: ActorKey) -> Option<&Combatant> {
        self.fighters.get(&key)
    }

    /// One keyed draw: `derive(seed, DOMAIN_FIGHT, [round, sub-step, actor,
    /// purpose, index])`.
    pub fn draw(&self, sub_step: u8, actor: ActorKey, purpose: Purpose, index: u64) -> u64 {
        crate::rng::derive(
            self.seed,
            crate::rng::DOMAIN_FIGHT,
            &[
                u64::from(self.round),
                u64::from(sub_step),
                actor.0,
                purpose as u64,
                index,
            ],
        )
    }

    /// Who has won, if the fight is over: one side or none still has a
    /// fighter on their feet.
    pub fn check_outcome(&self) -> Option<Outcome> {
        let mut sides = self.fighters.values().filter(|f| f.is_up()).map(|f| f.side);
        match sides.next() {
            None => Some(Outcome::NobodyStanding),
            Some(first) if sides.all(|side| side == first) => Some(Outcome::Won(first)),
            Some(_) => None,
        }
    }
}
