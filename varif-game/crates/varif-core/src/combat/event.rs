//! What a round of a fight reports, for the view to play back.

use super::fighter::Side;
use super::grid::Cell;
use super::key::ActorKey;
use super::order::Trigger;
use super::wound::Severity;
use serde::{Deserialize, Serialize};

/// Why a strike or a rite did not land.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WhiffReason {
    /// The target was out of the weapon's reach (or the rite's) when it
    /// landed.
    OutOfReach,
    /// An ordinary weapon passed through a wraith (Decided, 8 Dec 2026).
    PassedThrough,
}

/// What a strike that hit took its damage from (C7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Struck {
    /// The target's health: an ordinary hit.
    #[default]
    Health,
    /// The target's resilience: a spirit's strike drains it (Decided, 8
    /// Dec 2026), and 0 resilience brings the target down.
    Resilience,
    /// The health of the horse under the target.
    MountHealth,
    /// The resilience of the horse under the target.
    MountResilience,
}

impl Struck {
    /// Health, the ordinary case. It is left out of saved logs, so logs
    /// from before C7 read the same.
    pub fn is_health(&self) -> bool {
        *self == Struck::Health
    }

    pub fn on_mount(self) -> bool {
        matches!(self, Struck::MountHealth | Struck::MountResilience)
    }

    pub fn drains(self) -> bool {
        matches!(self, Struck::Resilience | Struck::MountResilience)
    }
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
    /// `struck` says what it came off: the target's health, or (C7) its
    /// resilience, or its horse's.
    AttackResolved {
        attacker: ActorKey,
        target: ActorKey,
        hit: bool,
        damage: u32,
        #[serde(default, skip_serializing_if = "Struck::is_health")]
        struck: Struck,
    },
    /// A rite began; it lands on sub-step `lands_on` (C7).
    RiteStarted {
        actor: ActorKey,
        target: ActorKey,
        lands_on: u8,
    },
    /// A rite landed (C7). `correct` is whether it was performed
    /// correctly; `damage` is what it took off a spirit's health, 0 when it
    /// was wrong or the target is no spirit. A wrong rite is what haunting
    /// (C8) starts a haunt from.
    RiteResolved {
        actor: ActorKey,
        target: ActorKey,
        correct: bool,
        damage: u32,
    },
    /// A ward was raised and holds for `rounds` rounds, this one included
    /// (C7).
    Warded {
        actor: ActorKey,
        rounds: u8,
    },
    /// A spirit was brought down by a rite or a spirit-bane blow: it is
    /// banished, after its [`CombatEvent::Downed`] (C7).
    Banished {
        actor: ActorKey,
    },
    /// The horse under `rider` was killed; the rider was thrown and goes on
    /// foot, with the rest of its orders dropped (C7).
    MountKilled {
        rider: ActorKey,
    },
    /// The horse under `rider` bolted out of the fight: its rider went
    /// down, or it was drained to nothing, and then the rider was thrown
    /// (C7).
    MountBolted {
        rider: ActorKey,
    },
    /// Got down from the horse, which was led out of the fight (C7).
    Dismounted {
        actor: ActorKey,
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
    /// Health reached 0, or (C7) resilience did under a spirit's strikes.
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
