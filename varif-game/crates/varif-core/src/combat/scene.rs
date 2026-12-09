//! Fights in the world (combat spec milestone C2): opening a fight from a
//! trigger, playing its rounds through [`crate::Command::SubmitPlans`], and
//! writing the result back.

use super::{
    ActorKey, Cell, CombatEvent, Combatant, Fight, FightGrid, Order, Outcome, Plan, RangeBand,
    Side, Standing,
};
use crate::command::{AdvanceKind, CommandError, Event};
use crate::faction::FactionId;
use crate::ids::PersonId;
use crate::world::{TimeMode, World};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Game seconds in a round: 6 sub-steps of 1 second (Decided, 8 Dec 2026).
pub const ROUND_SECONDS: u32 = 6;

/// The most rounds [`crate::Command::AutoResolve`] plays in one go: an
/// hour of the clock. PLACEHOLDER.
pub const MAX_AUTO_ROUNDS: u32 = 600;

/// The side the party's foes fight on.
pub const FOES: Side = Side(1);

/// PLACEHOLDER scene: a field this many cells wide and high. The real scene
/// comes from where the fight happens, with the view (combat spec C4).
pub const SCENE_WIDTH: u32 = 12;
pub const SCENE_HEIGHT: u32 = 9;

/// What opened a fight.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FightCause {
    /// The player tried to talk to someone too hostile to talk to.
    TooHostileToTalk { person: PersonId },
    /// A dialogue choice ended the conversation in a fight.
    Dialogue { person: PersonId },
    /// The player attacked someone ([`crate::Command::BeginFight`]).
    PlayerAttack { person: PersonId },
}

impl FightCause {
    /// The side that opened the fight. The other side fights in self-defence
    /// (combat spec 9, crimes in fights).
    pub fn opened_by(&self) -> Side {
        match self {
            FightCause::TooHostileToTalk { .. } | FightCause::Dialogue { .. } => FOES,
            FightCause::PlayerAttack { .. } => Side::PARTY,
        }
    }
}

/// The fight the world is in, with what the world needs to write it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveFight {
    pub fight: Fight,
    pub cause: FightCause,
    /// Which person each fighter is.
    pub people: BTreeMap<ActorKey, PersonId>,
    /// The time mode to go back to when the fight ends.
    pub resume_mode: TimeMode,
    /// Seconds played that have not yet made a whole minute on the clock.
    pub seconds: u32,
    /// Attacker and target pairs already reported as [`Event::Attacked`],
    /// so a fight reports each pair once.
    #[serde(default)]
    pub reported: BTreeSet<(ActorKey, ActorKey)>,
}

impl ActiveFight {
    pub fn person_of(&self, key: ActorKey) -> Option<PersonId> {
        self.people.get(&key).copied()
    }
}

impl World {
    /// Opens a fight between the party and `foes`, and switches the clock
    /// to turn-based until it ends. Returns [`Event::FightBegan`].
    ///
    /// COMBAT: PLACEHOLDER scene. The party lines up on the left of an open
    /// field and the foes on the right; the left edge is the way out.
    pub(crate) fn begin_fight(
        &mut self,
        cause: FightCause,
        foes: &[PersonId],
    ) -> Result<Vec<Event>, CommandError> {
        if self.fight.is_some() {
            return Err(CommandError::InFight);
        }
        let mut party: Vec<PersonId> = self.player_id().into_iter().collect();
        for (index, person) in self.people.iter().enumerate() {
            let id = PersonId(index as u32);
            if person.in_party && !person.dead && !party.contains(&id) {
                party.push(id);
            }
        }
        let mut grid = FightGrid::open(SCENE_WIDTH, SCENE_HEIGHT);
        for y in 0..SCENE_HEIGHT as i32 {
            grid.exits.insert(Cell::new(0, y));
        }
        let mut people = BTreeMap::new();
        let mut fighters = Vec::new();
        for (sides, x) in [(&party[..], 2), (foes, SCENE_WIDTH as i32 - 3)] {
            let side = if x == 2 { Side::PARTY } else { FOES };
            for (i, &id) in sides.iter().enumerate() {
                let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
                let key = ActorKey::person(&person.key);
                let cell = Cell::new(x, line_up(i));
                let fighter = match &person.sheet {
                    Some(sheet) => Combatant::from_sheet(key, side, cell, sheet),
                    None => Combatant::new(key, side, cell),
                };
                people.insert(key, id);
                fighters.push(fighter);
            }
        }
        let (id, seed) = self.open_fight_seed();
        let fight = Fight::new(id, seed, grid, fighters);
        self.fight = Some(ActiveFight {
            fight,
            cause: cause.clone(),
            people,
            resume_mode: self.time_mode,
            seconds: 0,
            reported: BTreeSet::new(),
        });
        self.time_mode = TimeMode::TurnBased;
        Ok(vec![Event::FightBegan { fight: id, cause }])
    }

    /// See [`crate::Command::SubmitPlans`].
    pub(crate) fn submit_plans(
        &mut self,
        plans: BTreeMap<ActorKey, Plan>,
    ) -> Result<Vec<Event>, CommandError> {
        let active = self.fight.as_ref().ok_or(CommandError::NoFight)?;
        for key in plans.keys() {
            let side = active.fight.fighter(*key).map(|f| f.side);
            if side != Some(Side::PARTY) {
                return Err(CommandError::NotYourFighter(*key));
            }
        }
        let mut all = placeholder_plans(&active.fight, Side::PARTY);
        all.extend(plans);

        let mut active = self.fight.take().expect("checked");
        let combat = match active.fight.resolve_round(&all) {
            Ok(combat) => combat,
            Err(error) => {
                self.fight = Some(active);
                return Err(CommandError::BadPlan(error));
            }
        };
        let round = active.fight.round - 1;
        let mut events = Vec::new();
        let mut crimes = Vec::new();
        for event in &combat {
            if let CombatEvent::AttackResolved {
                attacker, target, ..
            } = event
            {
                if !active.reported.insert((*attacker, *target)) {
                    continue;
                }
                let (Some(by), Some(victim)) =
                    (active.person_of(*attacker), active.person_of(*target))
                else {
                    continue;
                };
                crimes.push((by, victim, active.fight.fighter(*attacker).map(|f| f.side)));
            }
        }
        events.push(Event::FightRound {
            round,
            events: combat,
        });
        let opened_by = active.cause.opened_by();
        let outcome = active.fight.outcome;
        active.seconds += ROUND_SECONDS;
        let minutes = active.seconds / 60;
        active.seconds %= 60;
        self.fight = Some(active);

        for (by, victim, side) in crimes {
            events.push(Event::Attacked {
                person: victim,
                by: Some(by),
            });
            if self.justified(victim, side, opened_by) {
                continue;
            }
            events.extend(self.combat_crime("assault", victim, Some(by)));
        }
        if minutes > 0 {
            events.extend(self.advance(minutes, AdvanceKind::Spend).events);
        }
        if let Some(outcome) = outcome {
            events.extend(self.end_fight(outcome));
        }
        Ok(events)
    }

    /// See [`crate::Command::AutoResolve`].
    ///
    /// COMBAT: the party follows [`placeholder_plans`] too, until the enemy
    /// planner can play a side from a stance (C3).
    pub(crate) fn auto_resolve(&mut self) -> Result<Vec<Event>, CommandError> {
        if self.fight.is_none() {
            return Err(CommandError::NoFight);
        }
        let mut events = Vec::new();
        for _ in 0..MAX_AUTO_ROUNDS {
            let Some(active) = &self.fight else {
                break;
            };
            let plans = placeholder_plans(&active.fight, FOES);
            events.extend(self.submit_plans(plans)?);
        }
        Ok(events)
    }

    /// True when harming `victim` is no crime (Decided, 8 Dec 2026):
    /// fighting back against the side that opened the fight, or harming a
    /// bandit.
    fn justified(&self, victim: PersonId, attacker_side: Option<Side>, opened_by: Side) -> bool {
        if attacker_side.is_some_and(|side| side != opened_by) {
            return true;
        }
        self.person(victim)
            .and_then(|p| p.sheet.as_ref())
            .is_some_and(|sheet| sheet.primary == FactionId::BANDIT)
    }

    /// Writes the fight back to the sheets and goes back to the earlier
    /// time mode.
    ///
    /// COMBAT: until fates and wounds exist (C6), nobody dies and a Downed
    /// fighter gets up at 1 health, whichever side won.
    fn end_fight(&mut self, outcome: Outcome) -> Vec<Event> {
        let Some(active) = self.fight.take() else {
            return Vec::new();
        };
        for (key, id) in &active.people {
            let Some(fighter) = active.fight.fighter(*key) else {
                continue;
            };
            let Some(sheet) = self
                .people
                .get_mut(id.index())
                .and_then(|p| p.sheet.as_mut())
            else {
                continue;
            };
            // Equipment health is counted in the fight's health but is not
            // stored on the sheet, so only what was lost below it comes off.
            let bonus = sheet.effective_health() - sheet.health;
            let after = fighter.health.saturating_sub(bonus);
            sheet.health = if fighter.standing == Standing::Downed {
                after.max(1)
            } else {
                after
            };
            sheet.fatigue = fighter.fatigue;
        }
        self.time_mode = active.resume_mode;
        vec![Event::FightEnded {
            fight: active.fight.id,
            outcome,
        }]
    }
}

/// The row of the `i`-th fighter of a side: from the middle outward.
fn line_up(i: usize) -> i32 {
    let middle = SCENE_HEIGHT as i32 / 2;
    let step = (i as i32 + 1) / 2 * 2;
    if i.is_multiple_of(2) {
        middle + step
    } else {
        middle - step
    }
}

/// COMBAT: PLACEHOLDER orders for every side but `except`, until the enemy
/// planner exists (C3). Each fighter on its feet goes for the nearest
/// opponent on their feet (ties to the lower key) and strikes twice. A pure
/// function of the fight as it stands, so the party's orders are never read.
pub fn placeholder_plans(fight: &Fight, except: Side) -> BTreeMap<ActorKey, Plan> {
    let mut plans = BTreeMap::new();
    for me in fight.fighters.values() {
        if !me.is_up() || me.side == except {
            continue;
        }
        let target = fight
            .fighters
            .values()
            .filter(|f| f.is_up() && f.side != me.side)
            .min_by_key(|f| (me.cell.distance(f.cell), f.key));
        let Some(target) = target else {
            continue;
        };
        let band = if me.weapon.is_ranged() {
            me.weapon.reach
        } else {
            RangeBand::Engaged
        };
        let strike = Order::Attack {
            target: target.key,
            heavy: false,
        };
        plans.insert(
            me.key,
            Plan::of([
                Order::MoveToActor {
                    target: target.key,
                    band,
                },
                strike,
                strike,
            ]),
        );
    }
    plans
}
