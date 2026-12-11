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
//! Not here yet: encounter tables by biome, habitat, senses and the AI
//! states of mobs out of a fight (Fauna Mob0 to Mob3), and tracking,
//! taming, harvest and ownership (Mob7). Until encounter tables exist, a
//! definition's `road_weight` stands in for them on every road.

use crate::combat::{
    Archetype, DamageKind, DefeatTable, Fate, SPEED_BRISK, SPEED_NORMAL, SPEED_SLOW,
};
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
    /// Sixteenths of a cell per sub-step: 12, 16 or 20 (AI design 10;
    /// PLACEHOLDER mapping from Fauna's speed multiple).
    pub combat_speed: u32,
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
    /// Game hours a carcass keeps before it spoils (Fauna 6.10).
    pub spoil_hours: u32,
    /// How often it is met on a road, against the other species' weights.
    /// 0 for never. PLACEHOLDER for Fauna's encounter tables (Mob1).
    #[serde(default)]
    pub road_weight: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protections: Vec<Protection>,
}

fn one() -> u8 {
    1
}

/// The most a group may hold, so that it lines up in the scene.
pub const MAX_GROUP: u8 = 8;

impl MobDef {
    /// What is wrong with the definition, if anything.
    pub fn problem(&self) -> Option<String> {
        let (fewest, most) = self.group;
        if fewest == 0 || fewest > most || most > MAX_GROUP {
            return Some(format!(
                "the group ({fewest}, {most}) must run from 1 up to at most {MAX_GROUP}"
            ));
        }
        if self.health == 0 {
            return Some("health is 0".to_string());
        }
        let (least, max) = self.damage;
        if least == 0 || least > max {
            return Some(format!("the damage ({least}, {max}) must run from 1 up"));
        }
        if ![SPEED_SLOW, SPEED_NORMAL, SPEED_BRISK].contains(&self.combat_speed) {
            return Some(format!(
                "combat_speed {} is not {SPEED_SLOW}, {SPEED_NORMAL} or {SPEED_BRISK}",
                self.combat_speed
            ));
        }
        if !(0..=100).contains(&self.morale) {
            return Some(format!("morale {} is not 0 to 100", self.morale));
        }
        if self.size == 0 {
            return Some("size is 0".to_string());
        }
        if self.spoil_hours == 0 {
            return Some("spoil_hours is 0".to_string());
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
            if let Some(fate) = fates
                .into_iter()
                .find(|f| !matches!(f, Fate::Kill | Fate::Leave))
            {
                return Some(format!(
                    "its defeat table allows {}, but an animal can only Kill or Leave",
                    fate.name()
                ));
            }
        }
        if self.protections.iter().any(|p| p.triggers.is_empty()) {
            return Some("a protection has no triggers".to_string());
        }
        None
    }

    /// How the planner plays it in an ordinary fight (AI design 6.1).
    pub fn archetype(&self) -> Archetype {
        if let Some(archetype) = self.archetype {
            return archetype;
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
    /// hunter; a bound one holds its place.
    pub fn hunted_archetype(&self) -> Archetype {
        match self.temperament {
            Temperament::Skittish => Archetype::Skittish,
            Temperament::Bound => Archetype::Anchor,
            _ => Archetype::Avoider,
        }
    }

    /// What it does with a party it beats.
    pub fn defeat_table(&self) -> DefeatTable {
        self.defeat.clone().unwrap_or_else(DefeatTable::leave_only)
    }

    /// Whether the party may hunt it: not a working animal (those are
    /// owned, Mob7) and not tame.
    pub fn huntable(&self) -> bool {
        self.family != Family::WorkingAnimal && self.temperament != Temperament::Tame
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
    ("deer", include_str!("../../../data/mobs/deer.ron")),
    (
        "jackalope",
        include_str!("../../../data/mobs/jackalope.ron"),
    ),
    ("lion", include_str!("../../../data/mobs/lion.ron")),
    (
        "red_falcon",
        include_str!("../../../data/mobs/red_falcon.ron"),
    ),
    ("wolf", include_str!("../../../data/mobs/wolf.ron")),
];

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

/// A dead animal left where it fell (Fauna 6.10): harvesting it is a
/// choice with a deadline. COMBAT: harvest itself is Mob7; for now a
/// carcass only lies there until it spoils.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Carcass {
    pub id: u32,
    pub mob: MobId,
    pub place: crate::ids::PlaceId,
    /// The minute it spoils, counted from the start of the calendar
    /// ([`crate::World::minute_count`]).
    pub spoils_at: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_species_parses() {
        let table = parse_built_in_mobs().unwrap();
        assert_eq!(table.len(), MOB_FILES.len());
    }

    #[test]
    fn a_group_too_large_for_the_scene_is_refused() {
        let mut def = mob(&MobId::new("wolf")).unwrap().clone();
        def.group = (2, MAX_GROUP + 1);
        assert!(def.problem().is_some());
    }

    #[test]
    fn an_animal_defeat_table_only_kills_or_leaves() {
        let mut def = mob(&MobId::new("wolf")).unwrap().clone();
        def.defeat = Some(DefeatTable::default());
        assert!(def.problem().unwrap().contains("only Kill or Leave"));
    }

    #[test]
    fn a_working_animal_is_never_a_foe() {
        let mut def = mob(&MobId::new("bison")).unwrap().clone();
        def.family = Family::WorkingAnimal;
        def.hostile = true;
        assert!(def.problem().is_some());
    }

    #[test]
    fn hunted_animals_mean_to_get_away() {
        let wolf = mob(&MobId::new("wolf")).unwrap();
        assert_eq!(wolf.archetype(), Archetype::PackHunter);
        assert_eq!(wolf.hunted_archetype(), Archetype::Avoider);
        let jackalope = mob(&MobId::new("jackalope")).unwrap();
        assert_eq!(jackalope.hunted_archetype(), Archetype::Skittish);
    }
}
