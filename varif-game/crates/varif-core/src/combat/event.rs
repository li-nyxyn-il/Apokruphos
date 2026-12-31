//! What a round of a fight reports, for the view to play back.

use super::fighter::{RiteUnmoved, Side};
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
    /// The naming holds the spirit to its speaker, so it could not strike
    /// anyone else.
    Bound,
}

/// The two halves of a rite (Rites and Wards design).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RiteHalf {
    /// The litany, which binds a spirit to its speaker.
    Naming,
    /// The litany turned round, which sends a bound spirit back.
    Reversal,
}

/// How well a strike that hit found its target, in a real-time fight
/// ([`super::live`]). In the rounds every hit is clean.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Contact {
    #[default]
    Clean,
    /// It slid off: part of the damage.
    Glancing,
    /// The target's guard took most of it.
    Guarded,
}

impl Contact {
    /// Clean, the ordinary case. It is left out of saved logs.
    pub fn is_clean(&self) -> bool {
        *self == Contact::Clean
    }

    /// What is left of `raw` damage, at least 1.
    pub fn share_of(self, raw: u32) -> u32 {
        let blows = &super::live::rules().blows;
        let share = match self {
            Contact::Clean => return raw,
            Contact::Glancing => blows.glancing_share,
            Contact::Guarded => blows.guarded_share,
        };
        (raw * share / 100).max(1)
    }
}

/// What came of taking hold of someone, in a real-time fight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Grasp {
    Taken,
    /// They slipped the grasp.
    Slipped,
    /// They broke out of it.
    BrokeFree,
    /// They were thrown down.
    Thrown,
    LetGo,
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
        /// How well a hit found the target.
        #[serde(default, skip_serializing_if = "Contact::is_clean")]
        contact: Contact,
    },
    /// `by` reached for `who`, or had hold of them, in a real-time fight.
    Grappled {
        by: ActorKey,
        who: ActorKey,
        how: Grasp,
    },
    /// A rite began; it lands on sub-step `lands_on` (C7).
    RiteStarted {
        actor: ActorKey,
        target: ActorKey,
        lands_on: u8,
    },
    /// Half a rite was spoken to its end (C7). `correct` is whether it was
    /// spoken correctly. A wrong one is what haunting (C8) starts a haunt
    /// from; a correct one at a spirit is followed by what it did:
    /// [`CombatEvent::Bound`], [`CombatEvent::Banished`] or
    /// [`CombatEvent::RiteUnmoved`].
    RiteResolved {
        actor: ActorKey,
        target: ActorKey,
        half: RiteHalf,
        correct: bool,
    },
    /// The naming took: `actor`, a spirit, is held by `by` for `rounds`
    /// rounds, this one included.
    Bound {
        actor: ActorKey,
        by: ActorKey,
        rounds: u8,
    },
    /// What held a spirit gave out: the rounds ran down, or the speaker is
    /// no longer on their feet.
    Unbound {
        actor: ActorKey,
    },
    /// A rite was spoken correctly and did nothing to the spirit.
    RiteUnmoved {
        actor: ActorKey,
        target: ActorKey,
        why: RiteUnmoved,
    },
    /// `actor` called the name of `target`, who answered: `target` is warded
    /// for `rounds` rounds, this one included.
    NameCalled {
        actor: ActorKey,
        target: ActorKey,
        rounds: u8,
    },
    /// `target` was not beside `actor`, or not on their feet, to answer.
    NameUnanswered {
        actor: ActorKey,
        target: ActorKey,
    },
    /// A ward was raised and holds for `rounds` rounds, this one included
    /// (C7).
    Warded {
        actor: ActorKey,
        rounds: u8,
    },
    /// A spirit was ended by a rite or brought down by a spirit-bane blow:
    /// it is banished, after its [`CombatEvent::Downed`] (C7).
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
    /// The weapon in `actor`'s hand took its last sound hit: it does half
    /// the damage from now on ([`super::Weapon::worn_out`]).
    WeaponWornOut {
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
