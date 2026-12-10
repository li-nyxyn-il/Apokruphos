//! What a round of a fight reports, for the view to play back.

use super::fighter::Side;
use super::grid::Cell;
use super::key::ActorKey;
use super::order::Trigger;
use super::wound::Severity;
use serde::{Deserialize, Serialize};

/// Why a strike did not land.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WhiffReason {
    /// The target was out of the weapon's reach when the strike landed.
    OutOfReach,
}

/// How a fight ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    /// Only this side still has someone on their feet.
    Won(Side),
    /// Nobody is left on their feet on any side.
    NobodyStanding,
}

/// One thing that happened in a round. Events come out in sub-step order;
/// inside a sub-step by stage, then by [`ActorKey`], then in the order one
/// fighter caused them (combat spec 4.10).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CombatEvent {
    SubStepBegan {
        n: u8,
    },
    /// A standing condition fired and replaced the rest of the plan.
    ConditionFired {
        actor: ActorKey,
        trigger: Trigger,
    },
    /// A windup began; the strike lands on sub-step `lands_on`.
    AttackStarted {
        actor: ActorKey,
        target: ActorKey,
        heavy: bool,
        lands_on: u8,
    },
    /// The cells a fighter entered this sub-step, in order. Fighters may
    /// pass through each other; only the round's end cells are settled.
    Moved {
        actor: ActorKey,
        cells: Vec<Cell>,
    },
    /// A strike was rolled. `damage` is 0 on a miss and at least 1 on a hit.
    AttackResolved {
        attacker: ActorKey,
        target: ActorKey,
        hit: bool,
        damage: u32,
    },
    /// A strike landed on nothing (combat spec 4.8).
    StrikeWhiffed {
        attacker: ActorKey,
        target: ActorKey,
        reason: WhiffReason,
    },
    /// The target was already down or gone before the strike landed.
    TargetGone {
        attacker: ActorKey,
        target: ActorKey,
    },
    /// Health reached 0.
    Downed {
        actor: ActorKey,
    },
    /// Reached an exit and left the fight.
    Fled {
        actor: ActorKey,
    },
    /// Gave up and is out of the fight.
    Yielded {
        actor: ActorKey,
    },
    /// Tried to give up, and a side it fights would not take it (C6). It
    /// is still on its feet and goes on with its plan.
    YieldRefused {
        actor: ActorKey,
        by: Side,
    },
    /// Took a lasting wound (C6): from one hard hit, after the
    /// [`CombatEvent::AttackResolved`], or from going down, after the
    /// [`CombatEvent::Downed`].
    Wounded {
        actor: ActorKey,
        severity: Severity,
    },
    /// At the end of the round this fighter lost the cell it meant to end on
    /// and walked back along its own path to `cell`.
    MoveBlocked {
        actor: ActorKey,
        cell: Cell,
    },
    RoundEnded {
        round: u32,
    },
    FightOver {
        outcome: Outcome,
    },
}
