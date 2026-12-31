//! The runners that carry each fighter's action through a round, and the timed effects they fire.

use super::*;

#[derive(Clone, Debug)]
pub(super) enum Active {
    /// A move to a fixed cell, or to the nearest exit when `flee` is set.
    /// `route` is what is left of the path planned when it started.
    Route { route: VecDeque<Cell>, flee: bool },
    /// Following a fighter until within `band`.
    Follow { target: ActorKey, band: RangeBand },
    /// A fixed-length order with `left` sub-steps to run, this one included.
    Fixed { order: Order, left: u8 },
}

#[derive(Clone, Debug)]
pub(super) struct Runner {
    pub(super) queue: VecDeque<Order>,
    pub(super) active: Option<Active>,
    pub(super) condition: Option<Condition>,
    /// Speed for the round, read at its start.
    pub(super) speed: u32,
    pub(super) credit: u32,
    /// The start cell, then every cell entered this round, in order.
    pub(super) path: Vec<Cell>,
    pub(super) moved_last: bool,
    /// Reached an exit this sub-step.
    pub(super) arrived_at_exit: bool,
    /// Gives up at the end of this sub-step.
    pub(super) yielding: bool,
}

/// True when `trigger` holds for `actor` at the end of the last sub-step.
pub(super) fn fires(
    trigger: Trigger,
    actor: ActorKey,
    prev: &BTreeMap<ActorKey, Combatant>,
    last_attacked: &BTreeSet<ActorKey>,
    last_downed: &BTreeSet<ActorKey>,
) -> bool {
    let Some(me) = prev.get(&actor) else {
        return false;
    };
    match trigger {
        Trigger::Attacked => last_attacked.contains(&actor),
        Trigger::EnemyEngaged => prev.values().any(|other| {
            other.key != actor
                && other.is_up()
                && other.side != me.side
                && RangeBand::Engaged.reaches(me.cell, other.cell)
        }),
        Trigger::TargetInBand { target, band } => prev
            .get(&target)
            .is_some_and(|t| t.is_up() && band.reaches(me.cell, t.cell)),
        Trigger::HealthBelow { percent } => {
            u64::from(me.health) * 100 < u64::from(percent) * u64::from(me.max_health)
        }
        Trigger::AllyDowned => last_downed
            .iter()
            .any(|downed| *downed != actor && prev.get(downed).is_some_and(|d| d.side == me.side)),
    }
}

/// What a sub-step's strikes and rites did, before it lands (stage 6).
#[derive(Default)]
pub(in crate::combat) struct Blows {
    pub(super) harm: BTreeMap<(ActorKey, Struck), u32>,
    /// Spirits taking harm from a spirit-bane blow this sub-step: brought
    /// down now, they are banished.
    pub(super) spirit_blows: BTreeSet<ActorKey>,
    /// Spirits named correctly this sub-step, and who holds each.
    pub(super) named: BTreeMap<ActorKey, ActorKey>,
    /// Bound spirits whose reversal was spoken correctly this sub-step.
    pub(super) sent_back: BTreeSet<ActorKey>,
    pub(super) wounds: Vec<(ActorKey, Severity, bool)>,
    pub(in crate::combat) attacked: BTreeSet<ActorKey>,
}

/// Stage 1: conditions that fire replace the rest of their fighter's plan.
pub(super) fn fire_conditions(
    runners: &mut BTreeMap<ActorKey, Runner>,
    prev: &BTreeMap<ActorKey, Combatant>,
    last_attacked: &BTreeSet<ActorKey>,
    last_downed: &BTreeSet<ActorKey>,
    events: &mut Vec<CombatEvent>,
) {
    // 1. Conditions.
    for (&key, runner) in runners.iter_mut() {
        let Some(condition) = runner.condition else {
            continue;
        };
        if fires(condition.trigger, key, prev, last_attacked, last_downed) {
            runner.condition = None;
            runner.queue = VecDeque::from([condition.then]);
            runner.active = None;
            runner.credit = 0;
            events.push(CombatEvent::ConditionFired {
                actor: key,
                trigger: condition.trigger,
            });
        }
    }
}

/// Counts every fixed order down one sub-step, and returns the wards and
/// dismounts that finish now.
pub(super) fn tick_windups(runners: &mut BTreeMap<ActorKey, Runner>) -> Vec<(ActorKey, Order)> {
    // Wards and dismounts that finish this sub-step.
    let finishing: Vec<(ActorKey, Order)> = runners
        .iter()
        .filter_map(|(&key, r)| match r.active {
            Some(Active::Fixed {
                order: order @ (Order::Ward | Order::CallName { .. } | Order::Dismount),
                left: 1,
            }) => Some((key, order)),
            _ => None,
        })
        .collect();
    for runner in runners.values_mut() {
        if let Some(Active::Fixed { left, .. }) = &mut runner.active {
            *left -= 1;
            if *left == 0 {
                runner.active = None;
            }
        }
    }
    finishing
}

/// A thrown rider drops the rest of its orders and plans on foot next
/// round.
pub(super) fn throw_riders(runners: &mut BTreeMap<ActorKey, Runner>, thrown: BTreeSet<ActorKey>) {
    // A thrown rider drops the rest of its orders, like a Downed
    // fighter, and plans on foot next round (AI design 8.5).
    for key in thrown {
        if let Some(runner) = runners.get_mut(&key) {
            runner.queue.clear();
            runner.active = None;
            runner.condition = None;
        }
    }
}
