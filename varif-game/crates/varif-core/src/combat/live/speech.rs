//! What is spoken against spirits, in a fight in real time: a ward, a
//! friend's name, and the two halves of a rite (combat spec C7).
//!
//! The words take as many seconds as they take sub-steps by rounds, and whoever
//! speaks them can do nothing else meanwhile but walk slowly. What they do is
//! what they do by rounds.

use super::super::fighter::RiteUnmoved;
use super::super::order::{RITE_REACH, RITE_STEPS, WARD_STEPS};
use super::super::planner::RITE_ODDS_TO_TRY;
use super::*;

/// What someone says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Words {
    /// A ward, over themselves.
    Ward,
    /// The name of a friend near by, which wards them.
    Name(ActorKey),
    /// The litany over a spirit: the naming, or the reversal for one who holds
    /// it.
    Rite(ActorKey),
}

impl Words {
    pub(super) fn ticks(self) -> u32 {
        let steps = match self {
            Words::Ward | Words::Name(_) => WARD_STEPS,
            Words::Rite(_) => RITE_STEPS,
        };
        u32::from(steps) * TICKS_PER_SECOND
    }

    /// How far they carry, from body to body.
    pub(super) fn carry(self) -> i64 {
        let cells = match self {
            Words::Ward => 0,
            Words::Name(_) => rules().name_carries,
            Words::Rite(_) => RITE_REACH.max_cells(),
        };
        i64::from(cells) * CELL
    }
}

impl Fight {
    /// Whether `by` could say `words` to any purpose, wherever they stand.
    pub fn may_speak(&self, by: ActorKey, words: Words) -> bool {
        let up = |key| self.fighter(key).filter(|f| f.is_up());
        let Some(me) = up(by) else {
            return false;
        };
        match words {
            Words::Ward => true,
            Words::Name(friend) => up(friend).is_some_and(|f| f.side == me.side && friend != by),
            Words::Rite(spirit) => {
                let there = up(spirit).filter(|f| f.side != me.side && f.spirit.is_some());
                me.rites.litany && there.is_some()
            }
        }
    }

    /// The spirit `me` would speak a rite over if left to themselves, the
    /// nearest by `far`: the one they hold first, and otherwise one they are
    /// sure enough of whom nobody in `spoken_to` is being spoken to.
    pub(super) fn rite_to_speak(
        &self,
        me: &Combatant,
        spoken_to: &BTreeSet<ActorKey>,
        far: impl Fn(ActorKey) -> Option<i64>,
    ) -> Option<ActorKey> {
        let holds = |o: &Combatant| o.bound.is_some_and(|b| b.by == me.key);
        self.fighters
            .values()
            .filter(|o| self.may_speak(me.key, Words::Rite(o.key)) && me.may_strike(o.key))
            .filter(|o| me.rite_unmoved(o).is_none())
            .filter(|o| {
                let odds = me.rite_odds(o).map_or(0, |odds| odds.chance);
                let tries = odds >= RITE_ODDS_TO_TRY && !spoken_to.contains(&o.key);
                odds > 0 && (holds(o) || tries)
            })
            .filter_map(|o| Some((!holds(o), far(o.key)?, o.key)))
            .min()
            .map(|(_, _, key)| key)
    }
}

impl Live {
    /// What `key` is in the middle of saying.
    pub fn says(&self, key: ActorKey) -> Option<Words> {
        match self.bodies.get(&key)?.doing {
            Doing::Speaking { what, .. } => Some(what),
            _ => None,
        }
    }

    /// How far it is from `by` to `to`, past both bodies.
    fn between(&self, fight: &Fight, by: ActorKey, to: ActorKey) -> Option<i64> {
        let (me, them) = (fight.fighter(by)?, fight.fighter(to)?);
        let far = self.bodies.get(&by)?.at.distance(self.bodies.get(&to)?.at);
        Some(far - radius(me) - radius(them))
    }

    /// `by` has said `words` to the end.
    pub(super) fn spoken(
        &self,
        fight: &mut Fight,
        (by, words): (ActorKey, Words),
        blows: &mut Blows,
        events: &mut Vec<CombatEvent>,
    ) {
        let heard = |to| {
            let far = self.between(fight, by, to);
            far.is_some_and(|far| far <= words.carry())
        };
        match words {
            Words::Ward => fight.raise_ward(by, None, events),
            Words::Name(friend) if heard(friend) => fight.raise_ward(by, Some(friend), events),
            Words::Name(target) => events.push(CombatEvent::NameUnanswered { actor: by, target }),
            Words::Rite(target) if !fight.fighter(target).is_some_and(Combatant::is_up) => {
                events.push(CombatEvent::TargetGone {
                    attacker: by,
                    target,
                });
            }
            Words::Rite(target) if heard(target) => {
                fight.speak_rite(self.moment(), (by, target), blows, events);
            }
            Words::Rite(target) => events.push(CombatEvent::RiteUnmoved {
                actor: by,
                target,
                why: RiteUnmoved::OutOfHearing,
            }),
        }
    }
}
