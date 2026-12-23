//! Orders and plans: what a fighter is told to do in one round.
//!
//! The list is closed, with no scripting, the same as item effects.

use super::grid::{Cell, RangeBand};
use super::key::ActorKey;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Sub-steps in a round. Each is one game second (combat spec 4.5,
/// Decided 8 Dec 2026).
pub const SUB_STEPS: u8 = 6;

/// Sub-step costs of the fixed-length orders. PLACEHOLDERS inside the
/// Decided band of 1 to 3.
pub const LIGHT_ATTACK_STEPS: u8 = 2;
pub const HEAVY_ATTACK_STEPS: u8 = 3;
pub const RANGED_ATTACK_STEPS: u8 = 2;
pub const DEFEND_STEPS: u8 = 1;
pub const HOLD_STEPS: u8 = 1;
pub const YIELD_STEPS: u8 = 1;
/// Sub-step costs of the C7 orders. PLACEHOLDERS inside the same band.
pub const WARD_STEPS: u8 = 2;
pub const RITE_STEPS: u8 = 3;
pub const DISMOUNT_STEPS: u8 = 1;
/// How far a rite carries: it is spoken, so it reaches Near. PLACEHOLDER.
pub const RITE_REACH: RangeBand = RangeBand::Near;

/// One order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    /// Walk to a fixed cell. The path is planned once, when the order
    /// starts. Runs until the fighter arrives or the round ends.
    MoveToTile { cell: Cell },
    /// Follow a fighter until within `band` of them, re-aiming every
    /// sub-step at where they stood at the end of the last one. Never stops
    /// on the target's own cell. Runs until in band or the round ends.
    MoveToActor { target: ActorKey, band: RangeBand },
    /// A windup, then one strike on the last sub-step. A heavy strike takes
    /// longer and costs fatigue. With a ranged weapon this is a shot, and
    /// `heavy` must be false.
    Attack { target: ActorKey, heavy: bool },
    /// Raise defence for one sub-step. Repeat it to keep it up.
    Defend,
    /// Do nothing for one sub-step. Spare sub-steps at the end of a plan
    /// are holds too.
    Hold,
    /// Walk to the nearest exit cell of the scene. Reaching it leaves the
    /// fight.
    Flee,
    /// Give up: at the end of the sub-step the fighter is out of the fight
    /// and keeps its cell, unless a strike Downed it first. What the winner
    /// does with it is the fight's fate (combat spec 7, C6).
    Yield,
    /// Raise a ward against spirits (C7). When it completes it holds for
    /// the rest of this round and the next, and spirits strike the warded
    /// fighter less often. Anyone can ward. PLACEHOLDER: the rites
    /// mechanic is separate and undesigned (combat spec 9.1).
    Ward,
    /// Call the name of a companion beside this fighter, who answers with it
    /// and holds the same ward as [`Order::Ward`] (Rites and Wards design,
    /// "a called name"). Out of reach when it completes, it does nothing.
    CallName { target: ActorKey },
    /// Speak a rite against a spirit within [`RITE_REACH`] (C7): it lands
    /// on the last sub-step like a strike. The speaker must know the litany
    /// ([`crate::rites`]), or the plan is refused. Performed correctly, it harms
    /// the spirit and a spirit it brings down is banished; performed
    /// wrongly, it does nothing and is reported, for haunting (C8) to start
    /// a haunt from. On anything but a spirit it does nothing.
    Rite { target: ActorKey },
    /// Get down from the horse (C7). The horse is led out of the fight and
    /// the fighter goes on foot from the next round.
    Dismount,
}

impl Order {
    /// The sub-steps a fixed-length order takes. `None` for a move, which
    /// runs by distance (combat spec 4.3).
    ///
    /// ASSUMPTION: moves are the one exception to "orders cost 1 to 3
    /// sub-steps", because the spec's own order table costs them by
    /// distance.
    pub fn fixed_steps(&self, ranged: bool) -> Option<u8> {
        match self {
            Order::MoveToTile { .. } | Order::MoveToActor { .. } | Order::Flee => None,
            Order::Attack { heavy: true, .. } => Some(HEAVY_ATTACK_STEPS),
            Order::Attack { .. } if ranged => Some(RANGED_ATTACK_STEPS),
            Order::Attack { .. } => Some(LIGHT_ATTACK_STEPS),
            Order::Defend => Some(DEFEND_STEPS),
            Order::Hold => Some(HOLD_STEPS),
            Order::Yield => Some(YIELD_STEPS),
            Order::Ward | Order::CallName { .. } => Some(WARD_STEPS),
            Order::Rite { .. } => Some(RITE_STEPS),
            Order::Dismount => Some(DISMOUNT_STEPS),
        }
    }

    /// The fighter this order names, if any.
    pub fn target(&self) -> Option<ActorKey> {
        match self {
            Order::MoveToActor { target, .. }
            | Order::Attack { target, .. }
            | Order::CallName { target }
            | Order::Rite { target } => Some(*target),
            _ => None,
        }
    }
}

/// What a standing condition waits for (combat spec 4.9). Checked at the
/// start of each sub-step against the end of the one before, so a reaction
/// takes one sub-step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trigger {
    /// A strike was rolled against this fighter last sub-step.
    Attacked,
    /// A standing enemy is Engaged with this fighter.
    EnemyEngaged,
    /// The named fighter is within `band`.
    TargetInBand { target: ActorKey, band: RangeBand },
    /// Health is below this share of the maximum, out of 100. Compared by
    /// cross-multiplying, with no division.
    HealthBelow { percent: u32 },
    /// An ally went Downed last sub-step.
    AllyDowned,
}

/// One standing condition: when `trigger` fires, `then` replaces the rest
/// of the plan. It fires at most once a round.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Condition {
    pub trigger: Trigger,
    pub then: Order,
}

/// A fighter's orders for one round, in order, and at most one standing
/// condition (PLACEHOLDER: one a round).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub orders: Vec<Order>,
    #[serde(default)]
    pub condition: Option<Condition>,
}

impl Plan {
    pub fn of(orders: impl Into<Vec<Order>>) -> Plan {
        Plan {
            orders: orders.into(),
            condition: None,
        }
    }

    pub fn when(mut self, trigger: Trigger, then: Order) -> Plan {
        self.condition = Some(Condition { trigger, then });
        self
    }
}

/// Why a set of plans was refused. A refused round changes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    /// The fight is already over.
    FightOver,
    /// A plan for someone not in the fight.
    UnknownFighter(ActorKey),
    /// A plan for a fighter who is Downed or has fled.
    NotStanding(ActorKey),
    /// An order or trigger names someone not in the fight.
    UnknownTarget { actor: ActorKey, target: ActorKey },
    /// An order names the fighter themself.
    TargetsSelf(ActorKey),
    /// A move to a cell nobody can stand on.
    Unwalkable { actor: ActorKey, cell: Cell },
    /// A heavy strike with a ranged weapon.
    HeavyShot(ActorKey),
    /// The fixed-length orders take more than a round.
    TooLong { actor: ActorKey, steps: u32 },
    /// A flee order in a scene with no exits.
    NoExit(ActorKey),
    /// A dismount order for a fighter who is not on a horse.
    NotMounted(ActorKey),
    /// A name called to someone on another side.
    NotAnAlly { actor: ActorKey, target: ActorKey },
    /// A rite from a fighter who does not know the litany.
    NoLitany(ActorKey),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanError::FightOver => write!(f, "the fight is over"),
            PlanError::UnknownFighter(a) => write!(f, "{a:?} is not in the fight"),
            PlanError::NotStanding(a) => write!(f, "{a:?} is not on their feet"),
            PlanError::UnknownTarget { actor, target } => {
                write!(f, "{actor:?} names {target:?}, who is not in the fight")
            }
            PlanError::TargetsSelf(a) => write!(f, "{a:?} targets themself"),
            PlanError::Unwalkable { actor, cell } => {
                write!(f, "{actor:?} is sent to {cell:?}, where nobody can stand")
            }
            PlanError::HeavyShot(a) => {
                write!(f, "{a:?} has a ranged weapon and cannot strike heavy")
            }
            PlanError::TooLong { actor, steps } => write!(
                f,
                "{actor:?}'s orders take {steps} sub-steps, more than the round's {SUB_STEPS}"
            ),
            PlanError::NoExit(a) => write!(f, "{a:?} is told to flee, but the scene has no exit"),
            PlanError::NotMounted(a) => write!(f, "{a:?} is told to dismount, but rides nothing"),
            PlanError::NotAnAlly { actor, target } => {
                write!(f, "{actor:?} calls a name to {target:?}, who is no ally")
            }
            PlanError::NoLitany(a) => {
                write!(
                    f,
                    "{a:?} is told to speak a rite, but does not know the litany"
                )
            }
        }
    }
}

impl std::error::Error for PlanError {}
