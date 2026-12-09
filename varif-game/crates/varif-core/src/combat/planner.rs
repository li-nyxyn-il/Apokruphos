//! The enemy planner (combat spec C3, NPC Combat AI design, first cut C3a).
//!
//! [`plan_side`] plans one side's round from the fight as it stands at the
//! start of the round (S0) and the side's saved memory ([`AiMemory`]). It is
//! a pure function of the [`Fight`]: a `Fight` holds no plans, so the party's
//! orders cannot be read (Decided: enemy orders are planned from S0, never
//! from the player's orders). Every random draw is keyed by (fight seed,
//! round, [`OUTSIDE_SUB_STEPS`], actor, [`Purpose::Ai`], a named draw index),
//! so a skipped branch never shifts another decision's draw.
//!
//! Each fighter has an [`Archetype`] that says whom it goes for, what it
//! values, when it breaks and what it does then, and a morale that the
//! round's events move. A fighter that has not broken is planned by the
//! second stage in [`super::tactics`] (C3b): reach zones, predicted
//! positions, a side intent with a focus target, and candidate plans scored
//! by expected damage against risk. With [`Prediction::Off`] the first
//! stage's fixed scripts plan it instead (the design's Option A, C3a).
//! Habit memory, Yield and packs come with C3c.
//!
//! PLACEHOLDER: every number here, and the archetypes and the difficulty
//! are built into the code. They move to `data/ai/archetypes.ron` and
//! `difficulty.ron` with C3c.

use super::fighter::{Combatant, Side};
use super::grid::{Cell, RangeBand};
use super::key::ActorKey;
use super::order::{Order, Plan, Trigger};
use super::{CombatEvent, Fight, Purpose, OUTSIDE_SUB_STEPS};
use crate::rng::roll_chance;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Draw index of the tie-break between equally good targets.
pub const D_TARGET_TIE: u64 = 0;
/// Draw index of the break check.
pub const D_MORALE: u64 = 1;
/// Draw index of the yield decision (C3c).
pub const D_YIELD: u64 = 2;
/// Draw index of the fate pick (C6).
pub const D_FATE: u64 = 3;
/// First draw index of the per-candidate jitter (C3b): the base plus the
/// candidate's number.
pub const D_JITTER_BASE: u64 = 16;

/// Morale, from 0 to 100.
pub const MAX_MORALE: i32 = 100;
/// Morale of a fighter the fight has no profile for.
pub const DEFAULT_MORALE: i32 = 60;

/// Morale shocks, read from a round's events. PLACEHOLDERS from the AI
/// design, 6.2.
pub const SHOCK_TOOK_DAMAGE: i32 = -5;
pub const SHOCK_BAND_DROP: i32 = -10;
pub const SHOCK_ALLY_DOWNED: i32 = -8;
pub const SHOCK_DOWNED_OPPONENT: i32 = 8;
/// Situational morale at planning, not stored: per opponent above the
/// side's own count, up to [`MAX_OUTNUMBERED`].
pub const OUTNUMBERED: i32 = -10;
pub const MAX_OUTNUMBERED: i32 = 3;
/// Situational morale for each ally on its feet Engaged with the fighter's
/// target.
pub const ALLY_ON_TARGET: i32 = 5;
/// What a broken fighter gains when it rallies.
pub const RALLY: i32 = 15;
/// Rounds a broken fighter must go with no opponent within Near to rally.
pub const RALLY_ROUNDS: u8 = 2;
/// The break chance at the break value, and what each point below it adds.
pub const BREAK_CHANCE: i32 = 25;
pub const BREAK_CHANCE_PER_POINT: i32 = 4;
/// Fatigue a fighter keeps in hand before it opens with a heavy strike.
pub const HEAVY_FATIGUE_FLOOR: u32 = 40;

/// Why a fighter was given its plan. A closed list (AI design 6.6); the tag
/// reaches the view with the round's events, after the round is played.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ReasonTag {
    Pursue,
    Intercept,
    Flank,
    Strike,
    Defend,
    Protect,
    Hold,
    Reposition,
    BreakOff,
    Flee,
    Withdraw,
    Yield,
    Rally,
    Search,
}

/// How a fighter fights (AI design 6.1). PROPOSED names, not canon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Archetype {
    /// Melee. Closes and strikes, opens heavy when fresh, defends when hurt.
    Brawler,
    /// A bandit. Goes for the weakest, breaks early.
    Raider,
    /// Holds its post and does not chase past its leash. Steady.
    Guard,
    /// A territorial animal: closes and strikes, breaks at half health.
    /// Animals never yield (Decided, 8 Dec 2026).
    Beast,
}

/// Whom an archetype goes for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Focus {
    /// The opponent nearest by path.
    Nearest,
    /// The opponent in the lowest health band, then the nearest.
    Weakest,
}

/// What a broken fighter does (AI design 6.2). Yield and Withdraw come with
/// C3c.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum BreakResponse {
    /// Run for the nearest exit.
    Flee,
    /// Stand and defend.
    Freeze,
}

/// An archetype's numbers. PLACEHOLDERS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchetypeDef {
    pub focus: Focus,
    /// Added to the morale the fighter starts with.
    pub morale_shift: i32,
    /// At or below this morale the fighter rolls to break.
    pub break_at: i32,
    /// Below this share of its health (out of 100) the fighter breaks
    /// whatever its morale. 0 for none.
    pub break_below_health: u32,
    pub on_break: BreakResponse,
    /// Below this share of its health the fighter defends between strikes
    /// when an opponent is Engaged. 0 for never.
    pub defend_below_health: u32,
    /// Opens with a heavy strike when fresh enough.
    pub heavy_opener: bool,
    /// Does not go after anyone further than this many cells from its post.
    pub leash: Option<u32>,
    /// Standing condition: below this share of health, flee mid-round.
    /// 0 for none.
    pub flee_below_health: u32,
    /// What the scored planner values (C3b).
    pub weights: Weights,
}

/// The weights of the utility terms, out of 100 (AI design 6.6).
/// PLACEHOLDERS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Weights {
    /// Expected damage dealt.
    pub damage: i64,
    /// Expected damage taken.
    pub risk: i64,
    /// Per cell away from the post, for a leashed fighter.
    pub position: i64,
    /// Finishing a target that is already hurt.
    pub ally: i64,
    /// Pulls toward breaking off and defending as morale falls.
    pub morale: i64,
    /// Per cell of ground gained on the target. Without it two careful
    /// sides would wait each other out.
    pub aggression: i64,
}

/// How much the planner predicts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Prediction {
    /// The first stage's fixed scripts (Option A).
    Off,
    /// Reach zones and scored candidates (C3b).
    Reach,
    /// Reach, with each opponent's recent habit weighting how it is
    /// expected to move (Decided, 8 Dec 2026: the normal setting).
    ReachHabit,
}

/// What a fighter did with its round, as the other side saw it: measured
/// by how its distance to the nearest opponent changed, with the
/// opponents held where they stood at the start of the round.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Move {
    Held,
    Closed,
    Retreated,
}

/// The designer's dials (AI design 9; Decided: designer-only). Normal is
/// the default. PLACEHOLDERS; they move to `difficulty.ron` in C3c.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Difficulty {
    pub prediction: Prediction,
    /// Rounds of habit remembered for each opponent.
    pub habit_window: u8,
    /// How much of a plan's score is its worst scenario rather than the
    /// weighted average, out of 100.
    pub worst_case_pct: u32,
    /// Keyed noise on each candidate's score, in percent either way.
    pub jitter_pct: u32,
    /// How strictly the side keeps to its focus and its overkill cutoff.
    pub focus_discipline: u32,
    /// Whether the side picks a focus and flank slots at all.
    pub coordination: bool,
    /// Expected damage committed to the focus, as a share of its health
    /// as seen, past which the rest go elsewhere.
    pub overkill_pct: u32,
    pub max_candidates: usize,
}

impl Default for Difficulty {
    fn default() -> Difficulty {
        Difficulty::NORMAL
    }
}

impl Difficulty {
    pub const NORMAL: Difficulty = Difficulty {
        prediction: Prediction::ReachHabit,
        habit_window: 2,
        worst_case_pct: 25,
        jitter_pct: 5,
        focus_discipline: 70,
        coordination: true,
        overkill_pct: 130,
        max_candidates: 24,
    };
}

impl Archetype {
    pub fn def(self) -> ArchetypeDef {
        match self {
            Archetype::Brawler => ArchetypeDef {
                focus: Focus::Nearest,
                morale_shift: 0,
                break_at: 25,
                break_below_health: 0,
                on_break: BreakResponse::Flee,
                defend_below_health: 25,
                heavy_opener: true,
                leash: None,
                flee_below_health: 0,
                weights: Weights {
                    damage: 100,
                    risk: 60,
                    position: 0,
                    ally: 100,
                    morale: 100,
                    aggression: 100,
                },
            },
            Archetype::Raider => ArchetypeDef {
                focus: Focus::Weakest,
                morale_shift: -10,
                break_at: 40,
                break_below_health: 0,
                on_break: BreakResponse::Flee,
                defend_below_health: 0,
                heavy_opener: false,
                leash: None,
                flee_below_health: 30,
                weights: Weights {
                    damage: 100,
                    risk: 100,
                    position: 0,
                    ally: 150,
                    morale: 150,
                    aggression: 60,
                },
            },
            Archetype::Guard => ArchetypeDef {
                focus: Focus::Nearest,
                morale_shift: 10,
                break_at: 15,
                break_below_health: 0,
                on_break: BreakResponse::Freeze,
                defend_below_health: 50,
                heavy_opener: false,
                leash: Some(4),
                flee_below_health: 0,
                weights: Weights {
                    damage: 80,
                    risk: 80,
                    position: 150,
                    ally: 100,
                    morale: 50,
                    aggression: 0,
                },
            },
            Archetype::Beast => ArchetypeDef {
                focus: Focus::Nearest,
                morale_shift: 0,
                break_at: 30,
                break_below_health: 50,
                on_break: BreakResponse::Flee,
                defend_below_health: 0,
                heavy_opener: false,
                leash: None,
                flee_below_health: 50,
                weights: Weights {
                    damage: 110,
                    risk: 50,
                    position: 0,
                    ally: 100,
                    morale: 100,
                    aggression: 120,
                },
            },
        }
    }
}

/// What the planner knows about one fighter from the start of the fight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiProfile {
    pub archetype: Archetype,
    /// Morale at the start of the fight, before the archetype's shift.
    pub morale: i32,
    /// Where a leashed fighter holds.
    pub post: Cell,
}

impl AiProfile {
    /// A profile for a fighter the fight was opened without one for.
    pub fn default_for(fighter: &Combatant) -> AiProfile {
        AiProfile {
            archetype: Archetype::Brawler,
            morale: DEFAULT_MORALE,
            post: fighter.cell,
        }
    }

    fn starting_morale(&self) -> i32 {
        (self.morale + self.archetype.def().morale_shift).clamp(0, MAX_MORALE)
    }
}

/// What the planner remembers between rounds. It lives in the saved
/// [`Fight`], because a save can fall between rounds and a replay must plan
/// the same (AI design R3). Small and printable.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiMemory {
    pub profiles: BTreeMap<ActorKey, AiProfile>,
    /// Stored morale, 0 to 100. Missing means the profile's start.
    #[serde(default)]
    pub morale: BTreeMap<ActorKey, i32>,
    /// Fighters that broke and have not rallied.
    #[serde(default)]
    pub broken: BTreeSet<ActorKey>,
    /// Rounds in a row each broken fighter has had no opponent within Near.
    #[serde(default)]
    pub calm: BTreeMap<ActorKey, u8>,
    /// Who dealt each fighter the most damage last round.
    #[serde(default)]
    pub hurt_by: BTreeMap<ActorKey, ActorKey>,
    /// What each fighter did in its last rounds, oldest first.
    #[serde(default)]
    pub habit: BTreeMap<ActorKey, Vec<Move>>,
    #[serde(default)]
    pub difficulty: Difficulty,
}

impl AiMemory {
    pub fn profile(&self, fighter: &Combatant) -> AiProfile {
        self.profiles
            .get(&fighter.key)
            .copied()
            .unwrap_or_else(|| AiProfile::default_for(fighter))
    }

    /// Stored morale, without the situation at planning.
    pub fn morale_of(&self, fighter: &Combatant) -> i32 {
        self.morale
            .get(&fighter.key)
            .copied()
            .unwrap_or_else(|| self.profile(fighter).starting_morale())
    }

    /// Records what a side's planning decided: who broke.
    pub fn apply(&mut self, planned: &SidePlans) {
        for key in &planned.broke {
            self.broken.insert(*key);
            self.calm.insert(*key, 0);
        }
    }

    /// Updates morale and rallying from a played round. `before` is the
    /// fight at the start of the round, `after` at its end.
    pub fn observe(&mut self, before: &Fight, after: &Fight, events: &[CombatEvent]) {
        let mut shock: BTreeMap<ActorKey, i32> = BTreeMap::new();
        let mut downed: Vec<ActorKey> = Vec::new();
        let mut dealt: BTreeMap<ActorKey, BTreeMap<ActorKey, u32>> = BTreeMap::new();
        for event in events {
            match event {
                CombatEvent::AttackResolved {
                    attacker,
                    target,
                    damage,
                    ..
                } if *damage > 0 => {
                    *shock.entry(*target).or_default() += SHOCK_TOOK_DAMAGE;
                    *dealt
                        .entry(*target)
                        .or_default()
                        .entry(*attacker)
                        .or_default() += damage;
                }
                CombatEvent::Downed { actor } => downed.push(*actor),
                _ => {}
            }
        }
        let window = usize::from(self.difficulty.habit_window);
        for was in before.fighters.values().filter(|f| f.is_up()) {
            let Some(now) = after.fighter(was.key) else {
                continue;
            };
            let nearest = |cell: Cell| {
                before
                    .fighters
                    .values()
                    .filter(|o| o.is_up() && o.side != was.side)
                    .map(|o| o.cell.distance(cell))
                    .min()
            };
            let moved = match now.standing {
                super::Standing::Downed => continue,
                super::Standing::Fled => Move::Retreated,
                super::Standing::Up => match (nearest(was.cell), nearest(now.cell)) {
                    (Some(a), Some(b)) if b < a => Move::Closed,
                    (Some(a), Some(b)) if b > a => Move::Retreated,
                    _ => Move::Held,
                },
            };
            let moves = self.habit.entry(was.key).or_default();
            moves.push(moved);
            while moves.len() > window {
                moves.remove(0);
            }
        }
        // Most damage wins, ties to the lower key.
        self.hurt_by = dealt
            .into_iter()
            .filter_map(|(target, by)| {
                by.into_iter()
                    .max_by_key(|(key, total)| (*total, std::cmp::Reverse(*key)))
                    .map(|(key, _)| (target, key))
            })
            .collect();
        for fallen in &downed {
            let Some(side) = after.fighter(*fallen).map(|f| f.side) else {
                continue;
            };
            for f in after.fighters.values().filter(|f| f.is_up()) {
                let change = if f.side == side {
                    SHOCK_ALLY_DOWNED
                } else {
                    SHOCK_DOWNED_OPPONENT
                };
                *shock.entry(f.key).or_default() += change;
            }
        }
        for f in after.fighters.values().filter(|f| f.is_up()) {
            if let Some(was) = before.fighter(f.key) {
                let drop = i32::from(health_band(was).saturating_sub(health_band(f)));
                *shock.entry(f.key).or_default() += drop * SHOCK_BAND_DROP;
            }
        }
        for (key, change) in shock {
            let Some(f) = after.fighter(key).filter(|f| f.is_up()) else {
                continue;
            };
            let morale = (self.morale_of(f) + change).clamp(0, MAX_MORALE);
            self.morale.insert(key, morale);
        }

        let broken: Vec<ActorKey> = self.broken.iter().copied().collect();
        for key in broken {
            let Some(f) = after.fighter(key).filter(|f| f.is_up()) else {
                continue;
            };
            let threatened = after
                .fighters
                .values()
                .any(|o| o.is_up() && o.side != f.side && RangeBand::Near.reaches(f.cell, o.cell));
            let calm = if threatened {
                0
            } else {
                self.calm.get(&key).copied().unwrap_or(0) + 1
            };
            if calm >= RALLY_ROUNDS {
                self.broken.remove(&key);
                self.calm.remove(&key);
                let morale = (self.morale_of(f) + RALLY).clamp(0, MAX_MORALE);
                self.morale.insert(key, morale);
            } else {
                self.calm.insert(key, calm);
            }
        }
    }
}

/// One fighter's planned round and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorPlan {
    pub plan: Plan,
    pub reason: ReasonTag,
}

/// A side's planned round.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SidePlans {
    pub plans: BTreeMap<ActorKey, ActorPlan>,
    /// Fighters that broke at this planning. [`AiMemory::apply`] records
    /// them.
    pub broke: BTreeSet<ActorKey>,
}

impl SidePlans {
    pub fn orders(&self) -> BTreeMap<ActorKey, Plan> {
        self.plans
            .iter()
            .map(|(key, p)| (*key, p.plan.clone()))
            .collect()
    }

    pub fn reasons(&self) -> BTreeMap<ActorKey, ReasonTag> {
        self.plans.iter().map(|(key, p)| (*key, p.reason)).collect()
    }
}

/// A fighter's health as the other side sees it: 4 bands, 3 the highest
/// (fair perception, Decided 8 Dec 2026). 0 is under a quarter.
pub fn health_band(fighter: &Combatant) -> u8 {
    let max = u64::from(fighter.max_health.max(1));
    let health = u64::from(fighter.health.min(fighter.max_health));
    // The band is the number of whole quarters, with full health in the top.
    ((health * 4 / max).min(3)) as u8
}

/// True when health is below `percent` of the maximum, by cross-multiplying.
fn below(fighter: &Combatant, percent: u32) -> bool {
    u64::from(fighter.health) * 100 < u64::from(fighter.max_health) * u64::from(percent)
}

/// The draw for one planning decision of `actor` this round.
pub(super) fn ai_draw(fight: &Fight, actor: ActorKey, index: u64) -> u64 {
    fight.draw(OUTSIDE_SUB_STEPS, actor, Purpose::Ai, index)
}

/// Morale at planning: stored morale plus the situation as it stands.
pub fn morale_now(fight: &Fight, memory: &AiMemory, me: &Combatant) -> i32 {
    let allies = fight
        .fighters
        .values()
        .filter(|f| f.is_up() && f.side == me.side)
        .count() as i32;
    let foes = fight
        .fighters
        .values()
        .filter(|f| f.is_up() && f.side != me.side)
        .count() as i32;
    let outnumbered = (foes - allies).clamp(0, MAX_OUTNUMBERED);
    (memory.morale_of(me) + outnumbered * OUTNUMBERED).clamp(0, MAX_MORALE)
}

/// Whether `me` breaks at this planning. Morale is checked once a round,
/// at planning, so every draw stays in the planning stream (AI design 6.2).
fn breaks(fight: &Fight, memory: &AiMemory, me: &Combatant, def: &ArchetypeDef) -> bool {
    if def.break_below_health > 0 && below(me, def.break_below_health) {
        return true;
    }
    let morale = morale_now(fight, memory, me);
    if morale > def.break_at {
        return false;
    }
    let chance = (BREAK_CHANCE + BREAK_CHANCE_PER_POINT * (def.break_at - morale)).clamp(0, 100);
    roll_chance(ai_draw(fight, me.key, D_MORALE), chance as u32)
}

/// Plans every fighter of `side` on their feet, from the fight as it stands
/// and its saved memory.
pub fn plan_side(fight: &Fight, side: Side) -> SidePlans {
    let memory = &fight.ai;
    let mut out = SidePlans::default();
    let reading = (memory.difficulty.prediction != Prediction::Off)
        .then(|| super::tactics::Reading::new(fight, side));
    for me in fight.fighters.values() {
        if !me.is_up() || me.side != side {
            continue;
        }
        let profile = memory.profile(me);
        let def = profile.archetype.def();
        let broken = memory.broken.contains(&me.key) || {
            let now = breaks(fight, memory, me, &def);
            if now {
                out.broke.insert(me.key);
            }
            now
        };
        let planned = if broken {
            plan_broken(fight, me, &def)
        } else if let Some(reading) = &reading {
            let mut planned = reading.plan(me, &profile, morale_now(fight, memory, me));
            with_condition(fight, me, &def, &mut planned);
            planned
        } else {
            plan_fighting(fight, me, &profile, &def)
        };
        out.plans.insert(me.key, planned);
    }
    out
}

fn plan_broken(fight: &Fight, me: &Combatant, def: &ArchetypeDef) -> ActorPlan {
    if def.on_break == BreakResponse::Flee && fight.grid.nearest_exit(me.cell).is_some() {
        return ActorPlan {
            plan: Plan::of([Order::Flee]),
            reason: ReasonTag::Flee,
        };
    }
    ActorPlan {
        plan: Plan::of([Order::Defend; 6]),
        reason: ReasonTag::Defend,
    }
}

/// The opponent `me` goes for, if any: by the archetype's focus, inside its
/// leash, with ties broken by one keyed draw.
fn pick_target<'a>(
    fight: &'a Fight,
    me: &Combatant,
    profile: &AiProfile,
    def: &ArchetypeDef,
) -> Option<&'a Combatant> {
    let mut scored: Vec<((u8, u32), &Combatant)> = fight
        .fighters
        .values()
        .filter(|o| o.is_up() && o.side != me.side)
        .filter(|o| {
            def.leash
                .is_none_or(|leash| profile.post.distance(o.cell) <= leash)
        })
        .map(|o| {
            let distance = me.cell.distance(o.cell);
            let key = match def.focus {
                Focus::Nearest => (0, distance),
                Focus::Weakest => (health_band(o), distance),
            };
            (key, o)
        })
        .collect();
    let best = scored.iter().map(|(score, _)| *score).min()?;
    scored.retain(|(score, _)| *score == best);
    // `scored` is in ActorKey order, so the draw picks the same fighter on
    // every machine.
    let pick = ai_draw(fight, me.key, D_TARGET_TIE) % scored.len() as u64;
    Some(scored[pick as usize].1)
}

fn plan_fighting(
    fight: &Fight,
    me: &Combatant,
    profile: &AiProfile,
    def: &ArchetypeDef,
) -> ActorPlan {
    let Some(target) = pick_target(fight, me, profile, def) else {
        // Nobody to go for: a leashed fighter goes back to its post, the
        // rest wait.
        if me.cell != profile.post && fight.grid.walkable(profile.post) {
            return ActorPlan {
                plan: Plan::of([Order::MoveToTile { cell: profile.post }]),
                reason: ReasonTag::Reposition,
            };
        }
        return ActorPlan {
            plan: Plan::of([Order::Hold]),
            reason: ReasonTag::Hold,
        };
    };
    let ranged = me.weapon.is_ranged();
    let light = Order::Attack {
        target: target.key,
        heavy: false,
    };
    let in_reach = me.weapon.reach.reaches(me.cell, target.cell);
    let engaged = fight
        .fighters
        .values()
        .any(|o| o.is_up() && o.side != me.side && RangeBand::Engaged.reaches(me.cell, o.cell));

    let mut planned =
        if def.defend_below_health > 0 && engaged && below(me, def.defend_below_health) {
            // Hurt and in the thick of it: guard between strikes.
            ActorPlan {
                plan: Plan::of([Order::Defend, light, Order::Defend, Order::Defend]),
                reason: ReasonTag::Defend,
            }
        } else if in_reach {
            let heavy = !ranged && def.heavy_opener && me.fatigue >= HEAVY_FATIGUE_FLOOR;
            let orders = if heavy {
                vec![
                    Order::Attack {
                        target: target.key,
                        heavy: true,
                    },
                    light,
                ]
            } else {
                vec![light, light, light]
            };
            ActorPlan {
                plan: Plan::of(orders),
                reason: ReasonTag::Strike,
            }
        } else {
            let band = if ranged {
                me.weapon.reach
            } else {
                RangeBand::Engaged
            };
            ActorPlan {
                plan: Plan::of([
                    Order::MoveToActor {
                        target: target.key,
                        band,
                    },
                    light,
                    light,
                ]),
                reason: ReasonTag::Pursue,
            }
        };
    with_condition(fight, me, def, &mut planned);
    planned
}

/// The archetype's standing condition, if it has one and there is a way
/// out.
fn with_condition(fight: &Fight, me: &Combatant, def: &ArchetypeDef, planned: &mut ActorPlan) {
    if def.flee_below_health > 0 && fight.grid.nearest_exit(me.cell).is_some() {
        planned.plan = std::mem::take(&mut planned.plan).when(
            Trigger::HealthBelow {
                percent: def.flee_below_health,
            },
            Order::Flee,
        );
    }
}
