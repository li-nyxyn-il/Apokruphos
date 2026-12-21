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
//!
//! A broken fighter runs, freezes, backs off or, if it is a person whose
//! faction allows it and it is cornered, yields (C3c). A run that an
//! opponent can cut becomes a step back to the safest cell first. Sides
//! have leaders, and pack animals stalk, hunt together and break together.
//!
//! The archetypes and the difficulty dials are data: `data/ai/archetypes.ron`
//! and `data/ai/difficulty.ron`, built into the program. A fight copies them
//! into its memory when it opens. PLACEHOLDER: the numbers in those files
//! and the constants here.

use super::fighter::{Combatant, Side, Standing};
use super::grid::{Cell, RangeBand};
use super::key::ActorKey;
use super::order::{Order, Plan, Trigger, SUB_STEPS};
use super::{CombatEvent, DefeatTable, Fight, Purpose, OUTSIDE_SUB_STEPS};
use crate::rng::roll_chance;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// Draw index of the tie-break between equally good targets.
pub const D_TARGET_TIE: u64 = 0;
/// Draw index of the break check.
pub const D_MORALE: u64 = 1;
/// Draw index of the yield decision (C3c).
pub const D_YIELD: u64 = 2;
// Draw index 3 was reserved for the fate pick. It stays unused, so it is
// never given to another draw: the fate pick (C6, `pick_fate`) draws on its
// own `Purpose::Fate` instead.
/// First draw index of the per-candidate jitter (C3b): the base plus the
/// candidate's number.
pub const D_JITTER_BASE: u64 = 16;
/// First draw index of the tie-break between cells an opponent may step
/// back to: the base plus the cell's key. Keyed to the opponent.
pub const D_RETREAT_BASE: u64 = 1 << 20;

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
/// What the rest of a side lose when its leader is Downed or yields,
/// instead of [`SHOCK_ALLY_DOWNED`] (AI design 7).
pub const SHOCK_LEADER_FELL: i32 = -25;
/// What a spirit loses when a correct rite lands on it, on top of
/// [`SHOCK_TOOK_DAMAGE`] (C7; AI design 8.1: wraiths fear rites, not
/// weapons). PLACEHOLDER.
pub const SHOCK_RITE: i32 = -20;
/// What every spirit on another side loses when a ward is raised (C7).
/// PLACEHOLDER.
pub const SHOCK_WARD: i32 = -5;
/// Rounds in a row with nobody hurt before fighters start to lose heart.
/// PLACEHOLDER.
pub const QUIET_ROUNDS: u32 = 5;
/// What every fighter that is free to leave loses for each round past
/// [`QUIET_ROUNDS`] with nobody hurt. A fight that neither side will press
/// ends with someone walking away from it. One that holds a post (a leash)
/// loses nothing: standing there is what it came to do. PLACEHOLDER.
pub const SHOCK_QUIET: i32 = -5;
/// Situational morale at planning while the side's leader is on its feet.
pub const LEADER_UP: i32 = 10;
/// A broken fighter whose way out can be cut within this many sub-steps
/// is cornered (AI design 6.2).
pub const CORNERED_SUB_STEPS: u8 = 3;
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
    /// Had not noticed the party yet: a hunted animal's first round (C5).
    Unaware,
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
    /// A hunting animal: stalks, goes for the weakest with its pack,
    /// breaks with its pack or when outnumbered.
    PackHunter,
    /// A skittish animal: runs from the start and never turns (C5).
    Skittish,
    /// A passive or hunted animal: keeps away until it is hurt, then
    /// fights as a [`Archetype::Beast`] (C5).
    Avoider,
    /// A bound being: holds its place and never breaks (C5).
    Anchor,
    /// A wraith or a kryptid (C7): goes for whoever has the least
    /// resilience, fears only rites and wards, and a plain wraith withdraws
    /// at daylight. Spirits never yield.
    Wraith,
}

/// Whom an archetype goes for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Focus {
    /// The opponent nearest by path.
    Nearest,
    /// The opponent in the lowest health band, then the nearest.
    Weakest,
}

/// What a broken fighter does (AI design 6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum BreakResponse {
    /// Run for the nearest exit. If an opponent can cut the way, back off
    /// to the safest cell first and run next round; if cornered, a person
    /// who may yield rolls to.
    Flee,
    /// Give up at once, when the fighter may; otherwise as Flee.
    Yield,
    /// Stand and defend.
    Freeze,
    /// Back off to the safest cell in reach and stay out of it.
    Withdraw,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

fn yes() -> bool {
    true
}

/// An archetype's numbers, from `data/ai/archetypes.ron`. PLACEHOLDERS.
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
    /// An animal never yields (Decided, 8 Dec 2026).
    #[serde(default, skip_serializing_if = "is_false")]
    pub animal: bool,
    /// Breaks as one with the other pack fighters on its side.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pack: bool,
    /// Breaks at once when its side is outnumbered.
    #[serde(default, skip_serializing_if = "is_false")]
    pub breaks_outnumbered: bool,
    /// Holds at Far from its target until every pack fighter on its side
    /// is within Far of it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub stalk: bool,
    /// Breaks at its first planning: it means to get away (C5).
    #[serde(default, skip_serializing_if = "is_false")]
    pub timid: bool,
    /// Never breaks, whatever its morale or its side's (C5).
    #[serde(default, skip_serializing_if = "is_false")]
    pub steadfast: bool,
    /// Once it takes damage it stops running and fights as this archetype
    /// for the rest of the fight (C5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provoked: Option<Archetype>,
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

/// How much the planner knows of its opponents' health.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Perception {
    /// Four bands (Decided, 8 Dec 2026: the normal setting).
    #[default]
    Fair,
    /// The exact number.
    Omniscient,
}

/// How a side works together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Coordination {
    /// Everyone picks their own target.
    Off,
    /// A shared focus, at most two on it, and no flank cells.
    Pairs,
    /// A shared focus, the overkill cutoff and flank cells.
    #[default]
    Side,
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

/// The named sets of dials in `data/ai/difficulty.ron`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DifficultyLevel {
    Easy,
    Normal,
    Hard,
}

/// The designer's dials (AI design 9; Decided: designer-only), from
/// `data/ai/difficulty.ron`, which must name every one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Difficulty {
    pub prediction: Prediction,
    /// Rounds of habit remembered for each opponent.
    pub habit_window: u8,
    /// How much of a plan's score is its worst scenario rather than the
    /// weighted average, out of 100.
    pub worst_case_pct: u32,
    pub perception: Perception,
    /// Keyed noise on each candidate's score, in percent either way.
    pub jitter_pct: u32,
    /// How strictly the side keeps to its focus and its overkill cutoff.
    pub focus_discipline: u32,
    pub coordination: Coordination,
    /// Expected damage committed to the focus, as a share of its health
    /// as seen, past which the rest go elsewhere.
    pub overkill_pct: u32,
    /// Whether fighters get their archetype's standing condition.
    pub use_conditions: bool,
    /// Scales the morale fighters start with, out of 100.
    pub morale_scale_pct: u32,
    /// Added to every archetype's break value.
    pub break_shift: i32,
    /// Added to every archetype's aggression weight.
    pub aggression_shift: i64,
    /// The chance, out of 100, that a broken, cornered person yields.
    pub yield_willingness_pct: u32,
    pub max_candidates: usize,
}

impl Default for Difficulty {
    fn default() -> Difficulty {
        Difficulty::preset(DifficultyLevel::Normal)
    }
}

/// The archetype table, built into the program from
/// `data/ai/archetypes.ron`.
const ARCHETYPES_RON: &str = include_str!("../../../../data/ai/archetypes.ron");
/// The difficulty presets, from `data/ai/difficulty.ron`.
const DIFFICULTY_RON: &str = include_str!("../../../../data/ai/difficulty.ron");

/// Reads an archetypes file: every archetype must be there.
pub fn parse_archetypes(text: &str) -> Result<BTreeMap<Archetype, ArchetypeDef>, String> {
    let table: BTreeMap<Archetype, ArchetypeDef> =
        ron::from_str(text).map_err(|e| e.to_string())?;
    match Archetype::ALL.iter().find(|a| !table.contains_key(a)) {
        Some(missing) => Err(format!("the archetype {missing:?} is missing")),
        None => Ok(table),
    }
}

/// Reads a difficulty file: every level must be there, with every dial.
pub fn parse_difficulty(text: &str) -> Result<BTreeMap<DifficultyLevel, Difficulty>, String> {
    let table: BTreeMap<DifficultyLevel, Difficulty> =
        ron::from_str(text).map_err(|e| e.to_string())?;
    let levels = [
        DifficultyLevel::Easy,
        DifficultyLevel::Normal,
        DifficultyLevel::Hard,
    ];
    match levels.iter().find(|l| !table.contains_key(l)) {
        Some(missing) => Err(format!("the level {missing:?} is missing")),
        None => Ok(table),
    }
}

fn built_in_archetypes() -> &'static BTreeMap<Archetype, ArchetypeDef> {
    static TABLE: OnceLock<BTreeMap<Archetype, ArchetypeDef>> = OnceLock::new();
    TABLE.get_or_init(|| {
        parse_archetypes(ARCHETYPES_RON).expect("data/ai/archetypes.ron is checked by the tests")
    })
}

fn built_in_difficulty() -> &'static BTreeMap<DifficultyLevel, Difficulty> {
    static TABLE: OnceLock<BTreeMap<DifficultyLevel, Difficulty>> = OnceLock::new();
    TABLE.get_or_init(|| {
        parse_difficulty(DIFFICULTY_RON).expect("data/ai/difficulty.ron is checked by the tests")
    })
}

impl Difficulty {
    /// A named set of dials from the built-in difficulty file.
    pub fn preset(level: DifficultyLevel) -> Difficulty {
        built_in_difficulty()[&level]
    }
}

impl Archetype {
    pub const ALL: [Archetype; 9] = [
        Archetype::Brawler,
        Archetype::Raider,
        Archetype::Guard,
        Archetype::Beast,
        Archetype::PackHunter,
        Archetype::Skittish,
        Archetype::Avoider,
        Archetype::Anchor,
        Archetype::Wraith,
    ];

    /// The archetype's numbers from the built-in archetypes file, before
    /// the difficulty's shifts.
    pub fn def(self) -> ArchetypeDef {
        built_in_archetypes()[&self]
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
    /// Leads its side: its allies take heart while it stands and lose it
    /// when it falls.
    #[serde(default, skip_serializing_if = "is_false")]
    pub leader: bool,
    /// May yield, from its faction (Decided: surrender is set per faction).
    /// An animal never yields, whatever this says.
    #[serde(default = "yes")]
    pub yields: bool,
}

impl AiProfile {
    pub fn new(archetype: Archetype, morale: i32, post: Cell) -> AiProfile {
        AiProfile {
            archetype,
            morale,
            post,
            leader: false,
            yields: true,
        }
    }

    /// A profile for a fighter the fight was opened without one for.
    pub fn default_for(fighter: &Combatant) -> AiProfile {
        AiProfile::new(Archetype::Brawler, DEFAULT_MORALE, fighter.cell)
    }
}

fn built_in_table() -> BTreeMap<Archetype, ArchetypeDef> {
    built_in_archetypes().clone()
}

/// What the planner remembers between rounds. It lives in the saved
/// [`Fight`], because a save can fall between rounds and a replay must plan
/// the same (AI design R3). It carries its own copy of the archetypes and
/// the dials, so a save plays the same after the data files change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Rounds in a row in which nobody was hurt.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub quiet: u32,
    /// Who dealt each fighter the most damage last round.
    #[serde(default)]
    pub hurt_by: BTreeMap<ActorKey, ActorKey>,
    /// What each fighter did in its last rounds, oldest first.
    #[serde(default)]
    pub habit: BTreeMap<ActorKey, Vec<Move>>,
    /// Sides whose leader fell, or whose group fell to half, last round:
    /// everyone left rolls morale at the next planning.
    #[serde(default)]
    pub shaken: BTreeSet<Side>,
    #[serde(default)]
    pub difficulty: Difficulty,
    #[serde(default = "built_in_table")]
    pub archetypes: BTreeMap<Archetype, ArchetypeDef>,
    /// Each side's defeat table, copied from its faction when the fight
    /// opens (C6). A side missing here goes by [`DefeatTable::default`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub defeat: BTreeMap<Side, DefeatTable>,
    /// Fighters that have not noticed their foes yet: they hold for the
    /// first round, the hunter's opening (C5).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub unaware: BTreeSet<ActorKey>,
    /// It is daylight where the fight is: plain wraiths withdraw (Fauna
    /// 6.8, C7). The world sets it before each planning.
    #[serde(default, skip_serializing_if = "is_false")]
    pub daylight: bool,
}

impl Default for AiMemory {
    fn default() -> AiMemory {
        AiMemory {
            profiles: BTreeMap::new(),
            morale: BTreeMap::new(),
            broken: BTreeSet::new(),
            calm: BTreeMap::new(),
            quiet: 0,
            hurt_by: BTreeMap::new(),
            habit: BTreeMap::new(),
            shaken: BTreeSet::new(),
            difficulty: Difficulty::default(),
            archetypes: built_in_table(),
            defeat: BTreeMap::new(),
            unaware: BTreeSet::new(),
            daylight: false,
        }
    }
}

impl AiMemory {
    /// What `side` does with those it beats (C6).
    pub fn defeat_table(&self, side: Side) -> DefeatTable {
        self.defeat.get(&side).cloned().unwrap_or_default()
    }

    pub fn profile(&self, fighter: &Combatant) -> AiProfile {
        self.profiles
            .get(&fighter.key)
            .copied()
            .unwrap_or_else(|| AiProfile::default_for(fighter))
    }

    /// An archetype's numbers as this fight plays them: its own table, with
    /// the difficulty's shifts.
    pub fn def(&self, archetype: Archetype) -> ArchetypeDef {
        let mut def = self
            .archetypes
            .get(&archetype)
            .copied()
            .unwrap_or_else(|| archetype.def());
        def.break_at += self.difficulty.break_shift;
        def.weights.aggression = (def.weights.aggression + self.difficulty.aggression_shift).max(0);
        def
    }

    /// The numbers `fighter` plays by.
    pub fn def_of(&self, fighter: &Combatant) -> ArchetypeDef {
        self.def(self.profile(fighter).archetype)
    }

    fn starting_morale(&self, profile: &AiProfile) -> i32 {
        let scaled = profile.morale * self.difficulty.morale_scale_pct as i32 / 100;
        (scaled + self.def(profile.archetype).morale_shift).clamp(0, MAX_MORALE)
    }

    /// Stored morale, without the situation at planning.
    pub fn morale_of(&self, fighter: &Combatant) -> i32 {
        self.morale
            .get(&fighter.key)
            .copied()
            .unwrap_or_else(|| self.starting_morale(&self.profile(fighter)))
    }

    /// The leader of `side`, if it has one.
    pub fn leader_of(&self, fight: &Fight, side: Side) -> Option<ActorKey> {
        fight
            .fighters
            .values()
            .filter(|f| f.side == side)
            .find(|f| self.profiles.get(&f.key).is_some_and(|p| p.leader))
            .map(|f| f.key)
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
        let mut fallen: Vec<ActorKey> = Vec::new();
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
                CombatEvent::RiteResolved {
                    actor,
                    target,
                    damage,
                    ..
                } if *damage > 0 => {
                    *shock.entry(*target).or_default() += SHOCK_TOOK_DAMAGE + SHOCK_RITE;
                    *dealt.entry(*target).or_default().entry(*actor).or_default() += damage;
                }
                CombatEvent::Warded { actor, .. } => {
                    let side = after.fighter(*actor).map(|f| f.side);
                    for spirit in after.fighters.values() {
                        if spirit.spirit.is_some() && Some(spirit.side) != side {
                            *shock.entry(spirit.key).or_default() += SHOCK_WARD;
                        }
                    }
                }
                CombatEvent::Downed { actor } | CombatEvent::Yielded { actor } => {
                    fallen.push(*actor)
                }
                _ => {}
            }
        }
        self.quiet = if dealt.is_empty() {
            self.quiet.saturating_add(1)
        } else {
            0
        };
        if self.quiet > QUIET_ROUNDS {
            for f in after.fighters.values().filter(|f| f.is_up()) {
                if self.def_of(f).leash.is_none() {
                    *shock.entry(f.key).or_default() += SHOCK_QUIET;
                }
            }
        }
        // Everyone has noticed the fight by the end of its first round.
        self.unaware.clear();
        // A fighter that runs until hurt turns once it is (C5).
        for target in dealt.keys() {
            let Some(f) = after.fighter(*target).filter(|f| f.is_up()) else {
                continue;
            };
            let mut profile = self.profile(f);
            if let Some(turned) = self.def(profile.archetype).provoked {
                profile.archetype = turned;
                self.profiles.insert(f.key, profile);
                self.broken.remove(&f.key);
                self.calm.remove(&f.key);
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
                Standing::Downed | Standing::Yielded => continue,
                Standing::Fled => Move::Retreated,
                Standing::Up => match (nearest(was.cell), nearest(now.cell)) {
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
        self.shaken.clear();
        for key in &fallen {
            let Some(side) = after.fighter(*key).map(|f| f.side) else {
                continue;
            };
            let leader = self.profiles.get(key).is_some_and(|p| p.leader);
            if leader {
                self.shaken.insert(side);
            }
            for f in after.fighters.values().filter(|f| f.is_up()) {
                let change = match (f.side == side, leader) {
                    (true, true) => SHOCK_LEADER_FELL,
                    (true, false) => SHOCK_ALLY_DOWNED,
                    (false, _) => SHOCK_DOWNED_OPPONENT,
                };
                *shock.entry(f.key).or_default() += change;
            }
        }
        // Half the group down this round: the rest roll.
        let sides: BTreeSet<Side> = after.fighters.values().map(|f| f.side).collect();
        for side in sides {
            let half_down = |fight: &Fight| {
                let group = fight.fighters.values().filter(|f| f.side == side);
                let (all, out) = group.fold((0, 0), |(all, out), f| {
                    let down = matches!(f.standing, Standing::Downed | Standing::Yielded);
                    (all + 1, out + usize::from(down))
                });
                all > 1 && 2 * out >= all
            };
            if half_down(after) && !half_down(before) {
                self.shaken.insert(side);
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

/// How worn down `target` looks to `attacker`, in the same 4 bands as
/// [`health_band`]: its resilience when the attacker drains it (a spirit,
/// C7; AI design 8.1), else its health. Resilience is taken against the
/// base, or more when the target has more.
pub fn pool_band(attacker: &Combatant, target: &Combatant) -> u8 {
    if !attacker.drains() {
        return health_band(target);
    }
    let max = u64::from(target.resilience.max(crate::BASE_RESILIENCE).max(1));
    ((u64::from(target.resilience) * 4 / max).min(3)) as u8
}

/// True when health is below `percent` of the maximum, by cross-multiplying.
fn below(fighter: &Combatant, percent: u32) -> bool {
    u64::from(fighter.health) * 100 < u64::from(fighter.max_health) * u64::from(percent)
}

/// The draw for one planning decision of `actor` this round.
pub(super) fn ai_draw(fight: &Fight, actor: ActorKey, index: u64) -> u64 {
    fight.draw(OUTSIDE_SUB_STEPS, actor, Purpose::Ai, index)
}

/// Opponents on their feet beyond `side`'s own count.
fn outnumbered_by(fight: &Fight, side: Side) -> i32 {
    let (allies, foes) = fight
        .fighters
        .values()
        .filter(|f| f.is_up())
        .fold((0, 0), |(a, o), f| {
            if f.side == side {
                (a + 1, o)
            } else {
                (a, o + 1)
            }
        });
    (foes - allies).max(0)
}

/// Morale at planning: stored morale plus the situation as it stands.
pub fn morale_now(fight: &Fight, memory: &AiMemory, me: &Combatant) -> i32 {
    let outnumbered = outnumbered_by(fight, me.side).min(MAX_OUTNUMBERED);
    let led = memory
        .leader_of(fight, me.side)
        .filter(|leader| *leader != me.key)
        .and_then(|leader| fight.fighter(leader))
        .is_some_and(Combatant::is_up);
    let lead = if led { LEADER_UP } else { 0 };
    (memory.morale_of(me) + outnumbered * OUTNUMBERED + lead).clamp(0, MAX_MORALE)
}

/// Whether `me` breaks at this planning. Morale is checked once a round,
/// at planning, so every draw stays in the planning stream (AI design 6.2).
fn breaks(fight: &Fight, memory: &AiMemory, me: &Combatant, def: &ArchetypeDef) -> bool {
    if def.steadfast {
        return false;
    }
    if def.timid {
        return true;
    }
    if def.break_below_health > 0 && below(me, def.break_below_health) {
        return true;
    }
    if def.breaks_outnumbered && outnumbered_by(fight, me.side) > 0 {
        return true;
    }
    let morale = morale_now(fight, memory, me);
    let mut chance = if morale <= def.break_at {
        BREAK_CHANCE + BREAK_CHANCE_PER_POINT * (def.break_at - morale)
    } else {
        0
    };
    if memory.shaken.contains(&me.side) {
        // The leader fell or half the group is down: everyone rolls, the
        // steadier the less likely to go. PLACEHOLDER.
        chance = chance.max((MAX_MORALE - morale) / 2);
    }
    chance > 0
        && roll_chance(
            ai_draw(fight, me.key, D_MORALE),
            chance.clamp(0, 100) as u32,
        )
}

/// Plans every fighter of `side` on their feet, from the fight as it stands
/// and its saved memory.
pub fn plan_side(fight: &Fight, side: Side) -> SidePlans {
    let memory = &fight.ai;
    let mut out = SidePlans::default();
    let mine: Vec<&Combatant> = fight
        .fighters
        .values()
        .filter(|f| f.is_up() && f.side == side)
        .collect();
    let mut broken = BTreeSet::new();
    for me in &mine {
        if memory.broken.contains(&me.key) {
            broken.insert(me.key);
        } else if breaks(fight, memory, me, &memory.def_of(me)) {
            broken.insert(me.key);
            out.broke.insert(me.key);
        }
    }
    // A pack breaks as one.
    let pack: Vec<ActorKey> = mine
        .iter()
        .filter(|f| memory.def_of(f).pack && !memory.def_of(f).steadfast)
        .map(|f| f.key)
        .collect();
    if pack.iter().any(|key| broken.contains(key)) {
        for key in pack {
            if broken.insert(key) {
                out.broke.insert(key);
            }
        }
    }
    let reading = (memory.difficulty.prediction != Prediction::Off)
        .then(|| super::tactics::Reading::new(fight, side));
    for me in mine {
        let profile = memory.profile(me);
        let def = memory.def(profile.archetype);
        let planned = if memory.daylight && me.is_immaterial() {
            // Wraiths withdraw at dawn (Fauna 6.8): out of the fight. A
            // kryptid fights on (AI design 8.3).
            ActorPlan {
                plan: if fight.grid.exits.is_empty() {
                    Plan::of([Order::Defend])
                } else {
                    Plan::of([Order::Flee])
                },
                reason: ReasonTag::Withdraw,
            }
        } else if memory.unaware.contains(&me.key) {
            ActorPlan {
                plan: Plan::of([Order::Hold; SUB_STEPS as usize]),
                reason: ReasonTag::Unaware,
            }
        } else if broken.contains(&me.key) {
            plan_broken(fight, me, &profile, &def)
        } else if let Some(stalk) = stalking(fight, reading.as_ref(), me, &def, &broken) {
            stalk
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

/// True when `me`'s side has lost its leader (Downed or yielded) and fewer
/// than half of it are still on their feet (AI design 6.2).
fn routed(fight: &Fight, me: &Combatant) -> bool {
    let Some(leader) = fight.ai.leader_of(fight, me.side) else {
        return false;
    };
    let fell = fight
        .fighter(leader)
        .is_some_and(|f| matches!(f.standing, Standing::Downed | Standing::Yielded));
    let group = fight.fighters.values().filter(|f| f.side == me.side);
    let (all, up) = group.fold((0, 0), |(all, up), f| {
        (all + 1, up + usize::from(f.is_up()))
    });
    fell && 2 * up < all
}

fn plan_broken(
    fight: &Fight,
    me: &Combatant,
    profile: &AiProfile,
    def: &ArchetypeDef,
) -> ActorPlan {
    use super::tactics::{safest_cell, way_out, WayOut};
    let way = way_out(fight, me);
    if profile.yields && !def.animal {
        let cornered = match way {
            WayOut::None => true,
            WayOut::Cut(n) => n <= CORNERED_SUB_STEPS,
            WayOut::Free => false,
        } || routed(fight, me);
        let willing = fight.ai.difficulty.yield_willingness_pct;
        if def.on_break == BreakResponse::Yield
            || (cornered && roll_chance(ai_draw(fight, me.key, D_YIELD), willing))
        {
            return ActorPlan {
                plan: Plan::of([Order::Yield]),
                reason: ReasonTag::Yield,
            };
        }
    }
    let defend = ActorPlan {
        plan: Plan::of([Order::Defend; 6]),
        reason: ReasonTag::Defend,
    };
    let back_off = |reason: ReasonTag| {
        safest_cell(fight, me)
            .filter(|cell| *cell != me.cell)
            .map(|cell| ActorPlan {
                plan: Plan::of([Order::MoveToTile { cell }]),
                reason,
            })
    };
    match def.on_break {
        BreakResponse::Freeze => defend,
        BreakResponse::Withdraw => back_off(ReasonTag::Withdraw).unwrap_or(defend),
        BreakResponse::Flee | BreakResponse::Yield => match way {
            WayOut::Free => ActorPlan {
                plan: Plan::of([Order::Flee]),
                reason: ReasonTag::Flee,
            },
            // The way can be cut: get clear first and run next round. With
            // nowhere clearer to go, run for it anyway.
            WayOut::Cut(_) => back_off(ReasonTag::BreakOff).unwrap_or(ActorPlan {
                plan: Plan::of([Order::Flee]),
                reason: ReasonTag::Flee,
            }),
            WayOut::None => defend,
        },
    }
}

/// A stalker's plan while its pack is not yet in position: close to Far
/// of the target and wait there. `None` once every pack fighter is within
/// Far, or when an opponent is already on it.
fn stalking(
    fight: &Fight,
    reading: Option<&super::tactics::Reading>,
    me: &Combatant,
    def: &ArchetypeDef,
    broken: &BTreeSet<ActorKey>,
) -> Option<ActorPlan> {
    if !def.stalk {
        return None;
    }
    let opponents = || {
        fight
            .fighters
            .values()
            .filter(|o| o.is_up() && o.side != me.side)
    };
    if opponents().any(|o| RangeBand::Near.reaches(me.cell, o.cell)) {
        return None;
    }
    let target = reading
        .and_then(|r| r.intent.focus)
        .and_then(|key| fight.fighter(key))
        .or_else(|| opponents().min_by_key(|o| (me.cell.distance(o.cell), o.key)))?;
    let in_position = fight
        .fighters
        .values()
        .filter(|f| f.is_up() && f.side == me.side && !broken.contains(&f.key))
        .filter(|f| fight.ai.def_of(f).pack)
        .all(|f| RangeBand::Far.reaches(f.cell, target.cell));
    if in_position {
        return None;
    }
    let plan = if RangeBand::Far.reaches(me.cell, target.cell) {
        Plan::of([Order::Hold])
    } else {
        Plan::of([Order::MoveToActor {
            target: target.key,
            band: RangeBand::Far,
        }])
    };
    Some(ActorPlan {
        plan,
        reason: ReasonTag::Reposition,
    })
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
        .filter(|o| o.is_up() && o.side != me.side && me.can_harm(o))
        .filter(|o| {
            def.leash
                .is_none_or(|leash| profile.post.distance(o.cell) <= leash)
        })
        .map(|o| {
            let distance = me.cell.distance(o.cell);
            let key = match def.focus {
                Focus::Nearest => (0, distance),
                Focus::Weakest => (pool_band(me, o), distance),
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
    if fight.ai.difficulty.use_conditions
        && def.flee_below_health > 0
        && fight.grid.nearest_exit(me.cell).is_some()
    {
        planned.plan = std::mem::take(&mut planned.plan).when(
            Trigger::HealthBelow {
                percent: def.flee_below_health,
            },
            Order::Flee,
        );
    }
}
