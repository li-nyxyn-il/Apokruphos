//! Animals and other beings that are not people: their definitions
//! (Fauna design 8.1 and 8.2), as far as fights need them (combat spec
//! milestone C5, which is Fauna's Mob6).
//!
//! A [`MobDef`] is one species. The definitions are data, one file per
//! species in `data/mobs/`, built into the program like the AI archetypes,
//! and every number in them is a PLACEHOLDER. A fight copies what it needs
//! from a definition when it opens, so a saved fight plays the same after
//! the files change.
//!
//! Spirits are mobs too (combat spec C7): a definition with a [`Spirit`]
//! is a wraith, and a sprait or daemon is a kryptid, a wraith with a body.
//! A working animal's definition (the horse) gives a mount its numbers.
//!
//! Encounter tables by biome are in [`crate::encounter`]. Not here yet:
//! habitat, senses and the AI states of mobs out of a fight (Fauna Mob2 and
//! Mob3), and tracking, taming, hides and ownership (Mob7). Where a road
//! has no biome table, a definition's `road_weight` stands in for one. Wraiths
//! spawn by height, mist and hour (Fauna 6.8), which is not built either,
//! so they are only met through [`crate::Command::MeetMobs`].

use crate::combat::{Archetype, DamageKind, DefeatTable, Fate, SPEED_NORMAL};
use crate::faction::FactionId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::OnceLock;

/// A species' key, the name of its file in `data/mobs/`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MobId(pub String);

impl MobId {
    pub fn new(key: &str) -> MobId {
        MobId(key.to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The species' name, or its key when no file defines it.
    pub fn name(&self) -> &str {
        mob(self).map_or(self.as_str(), |def| def.name.as_str())
    }
}

impl fmt::Display for MobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Fauna section 3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Family {
    Grazer,
    Predator,
    SmallGame,
    SmallPredator,
    Bird,
    /// Domesticated: owned, never tamed or hunted (Decided, 3 Dec 2026).
    WorkingAnimal,
    /// Mahni and spraits (Fauna section 3). Its definition names which
    /// [`Spirit`] it is.
    Spirit,
}

/// How a mob behaves (Fauna 6.5). In a fight it picks the planner's
/// archetype (AI design 6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Temperament {
    /// Keeps away; fights only once hurt.
    Passive,
    /// Runs from the start.
    Skittish,
    /// Defends its ground; breaks at half health.
    Territorial,
    /// Hunts, in packs where it has one; breaks when outnumbered.
    Hunting,
    /// Never leaves its place and never breaks.
    Bound,
    /// Owned or tamed: never a foe.
    Tame,
}

/// What kind of spirit a mob is (Fauna 6.8; Decided, Casimir 3 Dec 2026):
/// every kryptid is a wraith, a sprait or a daemon, and the mahni are
/// wraiths that are not kryptids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Spirit {
    /// A plain wraith with no body: ordinary weapons pass through it
    /// (Decided, 8 Dec 2026).
    Wraith,
    /// A kryptid that is not hostile (Ursulus). It never starts a fight.
    Sprait,
    /// A hostile kryptid (the whyndigo).
    Daemon,
}

impl Spirit {
    /// A wraith with a body that ordinary weapons can damage and slay
    /// (Decided, 8 Dec 2026).
    pub fn is_kryptid(self) -> bool {
        self != Spirit::Wraith
    }

    /// Ordinary weapons pass through it.
    pub fn is_immaterial(self) -> bool {
        self == Spirit::Wraith
    }
}

/// Who cares when a protected animal is harmed (Fauna 6.10; Decided,
/// 3 Dec 2026: the cost is god-specific or faction-specific). The mob data
/// names the patron only; the god's favour or the faction's standing reads
/// the [`crate::Event::Offence`] and applies its own cost.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Patron {
    /// COMBAT: no table of gods exists yet, so the name is not checked.
    God(String),
    Faction(FactionId),
}

/// What offends a patron (Fauna 6.10). Only Kill can happen yet; harm,
/// harvest, tame and sacrifice wait for Mob7.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Offend {
    Kill,
}

/// One patron's protection of a species.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Protection {
    pub patron: Patron,
    pub triggers: Vec<Offend>,
    /// The standing change the patron's own rules apply. Carried on the
    /// event; nothing applies it yet (favour and standing are not built).
    pub standing: i32,
}

/// One species, from `data/mobs/<id>.ron`. PLACEHOLDER numbers throughout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobDef {
    pub id: MobId,
    pub name: String,
    pub family: Family,
    pub temperament: Temperament,
    /// How many come together, fewest and most (Fauna 6.11).
    pub group: (u8, u8),
    /// How many stand together on the ground ([`crate::roam`]), when that is
    /// more than come to a fight: the rest run. `group` when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub herd: Option<(u8, u8)>,
    /// 1 to 5, 0 for harmless (Fauna section 5).
    pub threat: u8,
    /// Stats on the definition (Fauna 6.11).
    pub health: u32,
    /// The bite, claw, horn or kick: least and most damage, always at
    /// Engaged reach.
    pub damage: (u32, u32),
    pub damage_kind: DamageKind,
    /// Flat damage taken off each hit: hide, fur.
    #[serde(default)]
    pub armour: u32,
    /// How fast it runs, in sixteenths of a cell per sub-step, where 16 is
    /// someone hale, in [`RUNS`] (Casimir, 31 Dec 2026: different animals,
    /// different speeds). PLACEHOLDER.
    pub combat_speed: u32,
    /// How fast it goes about its day, in sixteenths of a person's walk.
    /// PLACEHOLDER.
    #[serde(default = "as_people_walk")]
    pub walk: u32,
    /// Morale at the start of a fight, 0 to 100 (combat spec 8).
    pub morale: i32,
    /// Size class for who keeps a contested cell: 1 for a person or
    /// smaller. Larger footprints are not built.
    #[serde(default = "one")]
    pub size: u8,
    /// Comes at the party when met on the road (AI design 10).
    pub hostile: bool,
    /// The planner's archetype, when the temperament's default will not do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archetype: Option<Archetype>,
    /// What it does with a party it beats. Animals only Kill or Leave.
    /// Missing means Leave for everyone (Decided: the default is
    /// non-lethal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defeat: Option<DefeatTable>,
    /// Game hours a carcass keeps before it spoils (Fauna 6.10). A spirit
    /// leaves no carcass and has none.
    #[serde(default)]
    pub spoil_hours: u32,
    /// How many rations its carcass gives ([`crate::gather`]). 0 for an
    /// animal nobody eats: predators and small predators (Fauna 6.10).
    #[serde(default)]
    pub meat: u32,
    /// How often it is met on a road, against the other species' weights.
    /// 0 for never. PLACEHOLDER for Fauna's encounter tables (Mob1).
    #[serde(default)]
    pub road_weight: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protections: Vec<Protection>,
    /// Set for a wraith or a kryptid (C7). Its strikes drain resilience,
    /// not health, and a plain wraith takes no harm from ordinary weapons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spirit: Option<Spirit>,
    /// Whoever owns one can ride it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ridden: bool,
    /// What it takes to tame a wild one ([`crate::taming`]). Left out for
    /// those nobody can tame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taming: Option<Taming>,
}

/// What it takes to tame a wild animal (Fauna 6.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taming {
    /// The rank of [`crate::Skill::AnimalHandling`] it asks for.
    pub rank: u32,
    /// How many times it must take food from the hand. Each rank past the one
    /// it asks for saves one.
    pub meals: u32,
}

fn one() -> u8 {
    1
}

fn as_people_walk() -> u32 {
    SPEED_NORMAL
}

/// The slowest and the fastest [`MobDef::combat_speed`]. Someone who sprints
/// goes at about 29 in a fight in real time.
pub const RUNS: std::ops::RangeInclusive<u32> = 8..=28;

/// The most a group may hold, so that it lines up in the scene.
pub const MAX_GROUP: u8 = 8;

/// The most that may stand together on the ground ([`MobDef::herd`]).
pub const MAX_STANDING: u8 = 24;

impl MobDef {
    /// What is wrong with the definition, if anything.
    pub fn problem(&self) -> Option<String> {
        let (fewest, most) = self.group;
        if fewest == 0 || fewest > most || most > MAX_GROUP {
            return Some(format!(
                "the group ({fewest}, {most}) must run from 1 up to at most {MAX_GROUP}"
            ));
        }
        let (few, many) = self.standing();
        if few == 0 || few > many || many > MAX_STANDING {
            return Some(format!(
                "the herd ({few}, {many}) must run from 1 up to at most {MAX_STANDING}"
            ));
        }
        if self.health == 0 {
            return Some("health is 0".to_string());
        }
        let (least, max) = self.damage;
        if least == 0 || least > max {
            return Some(format!("the damage ({least}, {max}) must run from 1 up"));
        }
        if !RUNS.contains(&self.combat_speed) {
            return Some(format!(
                "combat_speed {} is not {} to {}",
                self.combat_speed,
                RUNS.start(),
                RUNS.end()
            ));
        }
        if self.walk == 0 || self.walk > self.combat_speed {
            return Some(format!(
                "walk {} is not from 1 up to its combat_speed",
                self.walk
            ));
        }
        if let Some(Taming { rank, meals }) = self.taming {
            if !self.huntable() || self.hostile {
                return Some("only a wild animal that is no foe can be tamed".to_string());
            }
            if rank > crate::skills::MAX_RANK || meals == 0 {
                return Some(format!("its taming asks for rank {rank} and {meals} meals"));
            }
        }
        if !(0..=100).contains(&self.morale) {
            return Some(format!("morale {} is not 0 to 100", self.morale));
        }
        if self.size == 0 {
            return Some("size is 0".to_string());
        }
        if self.spoil_hours == 0 && self.spirit.is_none() {
            return Some("spoil_hours is 0".to_string());
        }
        if self.meat > 0 && !self.huntable() {
            return Some("it has meat, but it is not game".to_string());
        }
        if self.spirit == Some(Spirit::Sprait) && self.hostile {
            return Some("a sprait is not hostile and never starts a fight".to_string());
        }
        if self.spirit.is_some() != (self.family == Family::Spirit) {
            return Some("a spirit's family is Spirit, and only a spirit's".to_string());
        }
        if self.spirit.is_some() && self.road_weight > 0 {
            return Some(
                "a spirit is not met by road weight: wraiths spawn by height, mist and hour"
                    .to_string(),
            );
        }
        if self.spirit.is_some() && !self.protections.is_empty() {
            return Some("a spirit is not game, so nothing protects it".to_string());
        }
        let tame = self.temperament == Temperament::Tame || self.family == Family::WorkingAnimal;
        if tame && (self.hostile || self.road_weight > 0) {
            return Some("a tame or working animal is never met as a foe".to_string());
        }
        if let Some(table) = &self.defeat {
            if let Some(problem) = table.problem() {
                return Some(format!("its defeat table: {problem}"));
            }
            let fates = table.player.allowed.iter().chain(&table.followers.allowed);
            let spirit = self.spirit.is_some();
            if let Some(fate) = fates
                .into_iter()
                .find(|f| !matches!(f, Fate::Kill | Fate::Leave) && !(spirit && **f == Fate::Haunt))
            {
                return Some(format!(
                    "its defeat table allows {}, but an animal can only Kill or Leave, and a spirit can also Haunt",
                    fate.name()
                ));
            }
        }
        if self.protections.iter().any(|p| p.triggers.is_empty()) {
            return Some("a protection has no triggers".to_string());
        }
        None
    }

    /// How many stand together on the ground, fewest and most.
    pub fn standing(&self) -> (u8, u8) {
        self.herd.unwrap_or(self.group)
    }

    /// How the planner plays it in an ordinary fight (AI design 6.1).
    pub fn archetype(&self) -> Archetype {
        if let Some(archetype) = self.archetype {
            return archetype;
        }
        if self.spirit.is_some() {
            return Archetype::Wraith;
        }
        match self.temperament {
            Temperament::Passive => Archetype::Avoider,
            Temperament::Skittish => Archetype::Skittish,
            Temperament::Territorial | Temperament::Tame => Archetype::Beast,
            Temperament::Hunting => Archetype::PackHunter,
            Temperament::Bound => Archetype::Anchor,
        }
    }

    /// How the planner plays it when the party hunts it: its default
    /// intent is to get away (combat spec 8). A skittish animal only runs;
    /// one that has a temper runs until it is hurt and then turns on the
    /// hunter; a bound one holds its place, and a pack comes at the hunter
    /// (Casimir, 31 Dec 2026: wolves do not run while the pack stands).
    pub fn hunted_archetype(&self) -> Archetype {
        match self.temperament {
            Temperament::Skittish => Archetype::Skittish,
            Temperament::Bound => Archetype::Anchor,
            Temperament::Hunting => self.archetype(),
            _ => Archetype::Avoider,
        }
    }

    /// What it does with a party it beats.
    pub fn defeat_table(&self) -> DefeatTable {
        self.defeat.clone().unwrap_or_else(DefeatTable::leave_only)
    }

    /// Whether the party may hunt it: not a working animal (those are
    /// owned, Mob7), not tame, and not a spirit (wraiths are not game,
    /// Fauna 6.10).
    pub fn huntable(&self) -> bool {
        self.family != Family::WorkingAnimal
            && self.temperament != Temperament::Tame
            && self.spirit.is_none()
    }

    /// Whether the party can be met by it as a foe in a fight: not a
    /// working or tame animal, and not a sprait, which never starts a
    /// fight (combat spec 9).
    pub fn meetable(&self) -> bool {
        self.family != Family::WorkingAnimal
            && self.temperament != Temperament::Tame
            && self.spirit != Some(Spirit::Sprait)
    }
}

/// Reads one species file and checks it.
pub fn parse_mob(text: &str) -> Result<MobDef, String> {
    let def: MobDef = ron::from_str(text).map_err(|e| e.to_string())?;
    match def.problem() {
        Some(problem) => Err(format!("{}: {problem}", def.id)),
        None => Ok(def),
    }
}

/// The species files built into the program, by file name. A new species
/// needs a line here.
const MOB_FILES: &[(&str, &str)] = &[
    ("bear", include_str!("../../../data/mobs/bear.ron")),
    ("bison", include_str!("../../../data/mobs/bison.ron")),
    ("coyote", include_str!("../../../data/mobs/coyote.ron")),
    ("deer", include_str!("../../../data/mobs/deer.ron")),
    ("fox", include_str!("../../../data/mobs/fox.ron")),
    ("horse", include_str!("../../../data/mobs/horse.ron")),
    ("ox", include_str!("../../../data/mobs/ox.ron")),
    (
        "jackalope",
        include_str!("../../../data/mobs/jackalope.ron"),
    ),
    ("lion", include_str!("../../../data/mobs/lion.ron")),
    ("mahni", include_str!("../../../data/mobs/mahni.ron")),
    ("mirasyn", include_str!("../../../data/mobs/mirasyn.ron")),
    (
        "pronghorn",
        include_str!("../../../data/mobs/pronghorn.ron"),
    ),
    ("elk", include_str!("../../../data/mobs/elk.ron")),
    ("goat", include_str!("../../../data/mobs/goat.ron")),
    ("sheep", include_str!("../../../data/mobs/sheep.ron")),
    ("snake", include_str!("../../../data/mobs/snake.ron")),
    ("squirrel", include_str!("../../../data/mobs/squirrel.ron")),
    ("turtle", include_str!("../../../data/mobs/turtle.ron")),
    (
        "mole_squirrel",
        include_str!("../../../data/mobs/mole_squirrel.ron"),
    ),
    (
        "sabre_bear",
        include_str!("../../../data/mobs/sabre_bear.ron"),
    ),
    (
        "white_mammoth",
        include_str!("../../../data/mobs/white_mammoth.ron"),
    ),
    ("rabbit", include_str!("../../../data/mobs/rabbit.ron")),
    (
        "red_falcon",
        include_str!("../../../data/mobs/red_falcon.ron"),
    ),
    ("whyndigo", include_str!("../../../data/mobs/whyndigo.ron")),
    ("wild_ox", include_str!("../../../data/mobs/wild_ox.ron")),
    ("wolf", include_str!("../../../data/mobs/wolf.ron")),
];

/// The species stables sell to ride (C7). PLACEHOLDER: the one breed there is.
/// Others are ridden too ([`is_ridden`]).
pub const HORSE: &str = "horse";
/// The species that draws wagons.
pub const OX: &str = "ox";

/// Reads every built-in species file: each must parse, pass its checks
/// and carry the id its file is named for.
pub fn parse_built_in_mobs() -> Result<BTreeMap<MobId, MobDef>, String> {
    let mut table = BTreeMap::new();
    for (name, text) in MOB_FILES {
        let def = parse_mob(text).map_err(|e| format!("data/mobs/{name}.ron: {e}"))?;
        if def.id.as_str() != *name {
            return Err(format!(
                "data/mobs/{name}.ron: its id is \"{}\", not \"{name}\"",
                def.id
            ));
        }
        table.insert(def.id.clone(), def);
    }
    Ok(table)
}

/// Every species, from the files in `data/mobs/`.
pub fn mobs() -> &'static BTreeMap<MobId, MobDef> {
    static TABLE: OnceLock<BTreeMap<MobId, MobDef>> = OnceLock::new();
    TABLE.get_or_init(|| parse_built_in_mobs().expect("data/mobs is checked by the tests"))
}

/// One species by key.
pub fn mob(id: &MobId) -> Option<&'static MobDef> {
    mobs().get(id)
}

/// Whether people ride this species.
pub fn is_ridden(id: &MobId) -> bool {
    mob(id).is_some_and(|def| def.ridden)
}

/// Whether the species is a wraith or a kryptid.
pub fn is_spirit(id: &MobId) -> bool {
    mob(id).is_some_and(|def| def.spirit.is_some())
}

/// A dead animal left where it fell (Fauna 6.10): harvesting it is a
/// choice with a deadline ([`crate::Command::Harvest`]). Hides and other
/// parts wait for Mob7.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Carcass {
    pub id: u32,
    pub mob: MobId,
    pub place: crate::ids::PlaceId,
    /// The minute it spoils, counted from the start of the calendar
    /// ([`crate::World::absolute_minute`]).
    pub spoils_at: u64,
    /// The cell it lies on, when it fell on the generated ground.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<crate::space::WorldCell>,
    /// How many rations were cut from it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub taken: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// What an animal somebody owns has left between fights (C7). Decided
/// (Casimir, 8 Dec 2026): horses can be wounded or killed in fights, and
/// injuries heal over days, so an animal keeps its health, its resilience
/// and its wounds like a sheet does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Condition {
    pub health: u32,
    pub fatigue: u32,
    pub resilience: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wounds: Vec<crate::combat::Wound>,
    #[serde(default)]
    pub dead: bool,
}

/// An animal somebody owns, such as the horse they ride
/// ([`crate::World::animals`]). It is one animal with a name: the horse
/// ridden into a fight is the same one after it, and a dead one stays dead.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Animal {
    pub name: String,
    pub mob: MobId,
    pub owner: crate::ids::PersonId,
    pub condition: Condition,
}

/// Names for animals that come without one, in the order they are given.
/// PLACEHOLDER: invented.
const ANIMAL_NAMES: [&str; 12] = [
    "Ash", "Bramble", "Cinder", "Thistle", "Flint", "Sorrel", "Wick", "Rowan", "Smoke", "Barley",
    "Heron", "Moss",
];

/// A name none of `animals` has.
pub(crate) fn animal_name(animals: &[Animal]) -> String {
    let free = |name: &String| animals.iter().all(|animal| animal.name != *name);
    let named = |round: usize| {
        ANIMAL_NAMES.iter().map(move |name| match round {
            0 => name.to_string(),
            _ => format!("{name} {}", round + 1),
        })
    };
    (0..)
        .flat_map(named)
        .find(free)
        .expect("the rounds never end")
}

/// The share of its health an animal gets back each midnight, one part in
/// this many. PLACEHOLDER.
const HEALTH_DAYS: u32 = 10;

impl Animal {
    /// Whether it can be ridden: alive, and of a species that is.
    pub fn is_mount(&self) -> bool {
        !self.condition.dead && is_ridden(&self.mob)
    }
}

impl Condition {
    /// A fresh animal of `def`: full health, fatigue and resilience at the
    /// base a person starts with. PLACEHOLDER.
    pub fn fresh(def: &MobDef) -> Condition {
        Condition {
            health: def.health,
            fatigue: crate::BASE_FATIGUE,
            resilience: crate::BASE_RESILIENCE,
            wounds: Vec::new(),
            dead: false,
        }
    }

    /// `days` of rest: its wounds close, health comes back by a tenth a
    /// day, and it is no longer tired or afraid. Nothing brings back a dead
    /// one. Each day heals `tended` tenths of a day more of its wounds.
    pub(crate) fn rest(&mut self, def: &MobDef, days: u32, tended: u32) {
        if self.dead || days == 0 {
            return;
        }
        self.wounds.retain_mut(|wound| wound.heal(days, tended));
        let back = def.health.div_ceil(HEALTH_DAYS).saturating_mul(days);
        self.health = self.health.saturating_add(back).min(self.max_health(def));
        self.fatigue = self.fatigue.max(crate::BASE_FATIGUE);
        self.resilience = self.resilience.max(crate::BASE_RESILIENCE);
    }

    /// The most health it can hold: its species' health less what open
    /// wounds take, as for a person.
    pub fn max_health(&self, def: &MobDef) -> u32 {
        let penalty: u32 = self.wounds.iter().map(|w| w.severity.penalty()).sum();
        def.health
            .saturating_sub(penalty)
            .max(crate::combat::MIN_MAX_HEALTH)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_species_parses() {
        let table = parse_built_in_mobs().unwrap();
        assert_eq!(table.len(), MOB_FILES.len());
    }

    /// A species is refused when its group is too large for the scene, an
    /// animal's defeat table does more than kill or leave, a working animal
    /// is hostile, or a sprait is hostile.
    #[test]
    fn a_species_breaking_the_rules_is_refused() {
        // Each case: its name, the species, the change and what the
        // problem says.
        type Case = (&'static str, &'static str, fn(&mut MobDef), &'static str);
        let cases: [Case; 4] = [
            (
                "group too large",
                "wolf",
                |def| def.group = (2, MAX_GROUP + 1),
                "",
            ),
            (
                "animal defeat table",
                "wolf",
                |def| def.defeat = Some(DefeatTable::default()),
                "only Kill or Leave",
            ),
            (
                "hostile working animal",
                "bison",
                |def| {
                    def.family = Family::WorkingAnimal;
                    def.hostile = true;
                },
                "",
            ),
            (
                "hostile sprait",
                "whyndigo",
                |def| def.spirit = Some(Spirit::Sprait),
                "sprait",
            ),
        ];
        for (name, id, change, says) in cases {
            let mut def = mob(&MobId::new(id)).unwrap().clone();
            change(&mut def);
            let problem = def.problem().unwrap_or_else(|| panic!("{name} passed"));
            assert!(problem.contains(says), "{name}: {problem}");
        }
        // A sprait that is not hostile is allowed, but never met.
        let mut def = mob(&MobId::new("whyndigo")).unwrap().clone();
        def.spirit = Some(Spirit::Sprait);
        def.hostile = false;
        assert!(def.problem().is_none());
        assert!(!def.meetable());
    }

    /// Spirits and the horse are not game; the horse is never met as a foe.
    #[test]
    fn spirits_are_not_game() {
        let mahni = mob(&MobId::new("mahni")).unwrap();
        assert_eq!(mahni.spirit, Some(Spirit::Wraith));
        assert!(!mahni.huntable());
        assert!(mahni.meetable());
        assert_eq!(mahni.archetype(), Archetype::Wraith);
        let whyndigo = mob(&MobId::new("whyndigo")).unwrap();
        assert!(whyndigo.spirit.unwrap().is_kryptid());
        assert!(!whyndigo.spirit.unwrap().is_immaterial());
        // Nor is the horse, which is never a foe either.
        let horse = mob(&MobId::new(HORSE)).unwrap();
        assert!(!horse.huntable());
        assert!(!horse.meetable());
    }

    #[test]
    fn hunted_animals_mean_to_get_away() {
        let wolf = mob(&MobId::new("wolf")).unwrap();
        assert_eq!(wolf.archetype(), Archetype::PackHunter);
        // But a pack stands by its own.
        assert_eq!(wolf.hunted_archetype(), Archetype::PackHunter);
        let bison = mob(&MobId::new("bison")).unwrap();
        assert_eq!(bison.hunted_archetype(), Archetype::Avoider);
        let jackalope = mob(&MobId::new("jackalope")).unwrap();
        assert_eq!(jackalope.hunted_archetype(), Archetype::Skittish);
    }
}
