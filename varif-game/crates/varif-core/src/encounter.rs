//! Encounter tables by biome (Fauna 6.3 and 8.1, milestones Mob0 and Mob1),
//! started for the Act I slice's two biomes (Casimir, 16 Dec 2026).
//!
//! A road's `encounter_chance` still says whether something turns up on a
//! day ([`crate::World::road_encounter_roll`]). What turns up comes from the
//! table of the biome the party is walking through: each entry a species,
//! its weight, and the hours it is about. The biome comes from where the
//! party is along the road's drawn line, read from the biome map once by the
//! front end ([`road_biome_profiles`], [`crate::World::set_road_biomes`]),
//! the same way the map layout is given to the sun. A road with no profile,
//! or a biome with no table, falls back to the species' own `road_weight`,
//! so the world without maps plays exactly as before.
//!
//! Off the road the same tables are read at the cell the party stands on
//! ([`FieldBiomes`], [`crate::World::set_field_biomes`]), and a table's
//! `wild_chance` is the daily chance of an encounter there; a biome with no
//! table, or no `wild_chance`, keeps
//! [`crate::offroad::OFF_ROAD_ENCOUNTER_CHANCE`].
//!
//! Every draw is from the game seed, the day and the road, never from the
//! world's running random stream (Fauna 8.4).
//!
//! Not here yet: height bands, NPC pools and events as entries, and the
//! editor's table view (Mob0's simulate button).

use crate::bubble::WorldGen;
use crate::maps::{BiomeMap, WorldMaps};
use crate::mob::{mob, MobId};
use crate::space::WorldCell;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// How many stretches a road's biome profile splits it into.
pub const PROFILE_STEPS: usize = 64;

/// One line of a table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EncounterEntry {
    pub mob: MobId,
    /// Against the other entries about at the hour.
    pub weight: u32,
    /// The hours it is about, from and to on the 24-hour clock, wrapping
    /// past midnight (`(18, 6)` is the night). Any hour when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hours: Option<(u8, u8)>,
}

impl EncounterEntry {
    /// Whether it is about at `hour`.
    pub fn about_at(&self, hour: u8) -> bool {
        match self.hours {
            None => true,
            Some((from, to)) if from <= to => (from..to).contains(&hour),
            Some((from, to)) => hour >= from || hour < to,
        }
    }
}

/// The encounter table of one biome.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EncounterTable {
    /// A key of the biome table (`data/world/maps/biome_table.ron`).
    pub biome: String,
    /// The daily chance out of 100 of an encounter off the road in this
    /// biome. [`crate::offroad::OFF_ROAD_ENCOUNTER_CHANCE`] when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wild_chance: Option<u32>,
    /// The chance out of 100 that a chunk of ground here holds a band of quiet
    /// game besides ([`crate::roam::spawn_game`]).
    /// [`crate::roam::GAME_CHANCE`] when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_chance: Option<u32>,
    /// The great herds that graze here ([`crate::herds`]). None when left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub herds: Vec<HerdEntry>,
    pub entries: Vec<EncounterEntry>,
}

/// One kind of great herd of a table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdEntry {
    pub mob: MobId,
    /// The chance out of 100 that a square of [`crate::herds::HERD_SQUARE`]
    /// holds one.
    pub chance: u32,
    /// About how many animals, fewest and most.
    pub size: (u16, u16),
}

impl EncounterTable {
    /// What is wrong with the table, if anything.
    pub fn problem(&self) -> Option<String> {
        if self.entries.iter().all(|e| e.weight == 0) {
            return Some("every weight is 0".to_string());
        }
        if self.wild_chance.is_some_and(|c| c > 100) {
            return Some("wild_chance is more than 100".to_string());
        }
        if self.game_chance.is_some_and(|c| c > 100) {
            return Some("game_chance is more than 100".to_string());
        }
        if self.herds.iter().map(|h| u64::from(h.chance)).sum::<u64>() > 100 {
            return Some("the herds' chances come to more than 100".to_string());
        }
        for HerdEntry { mob: id, size, .. } in &self.herds {
            if !mob(id).is_some_and(|def| def.huntable() && !def.hostile) {
                return Some(format!("\"{id}\" does not graze in great herds"));
            }
            if size.0 == 0 || size.0 > size.1 || size.1 > crate::herds::MAX_HERD {
                return Some(format!(
                    "\"{id}\": a herd of {size:?} must run from 1 up to at most {}",
                    crate::herds::MAX_HERD
                ));
            }
        }
        for entry in &self.entries {
            let Some(def) = mob(&entry.mob) else {
                return Some(format!("no species \"{}\" in data/mobs", entry.mob));
            };
            if !def.meetable() || def.spirit.is_some() {
                return Some(format!(
                    "\"{}\" is not met as a foe on a road (a tame animal or a spirit)",
                    entry.mob
                ));
            }
            if let Some((from, to)) = entry.hours {
                if from > 23 || to > 23 || from == to {
                    return Some(format!(
                        "\"{}\": hours ({from}, {to}) are not a span of the day",
                        entry.mob
                    ));
                }
            }
        }
        None
    }

    /// The species a draw picks at `hour`, by weight among the entries
    /// about then; `None` when none is about.
    pub fn pick(&self, hour: u8, draw: u64) -> Option<&MobId> {
        self.pick_among(hour, draw, |_| true)
    }

    /// As [`EncounterTable::pick`], among the species `fits` allows.
    pub fn pick_among(&self, hour: u8, draw: u64, fits: impl Fn(&MobId) -> bool) -> Option<&MobId> {
        self.pick_weighed(hour, draw, |id| u64::from(fits(id)))
    }

    /// As [`EncounterTable::pick`], each species' weight as many times over as
    /// `times` says.
    pub fn pick_weighed(
        &self,
        hour: u8,
        draw: u64,
        times: impl Fn(&MobId) -> u64,
    ) -> Option<&MobId> {
        let weigh = |e: &EncounterEntry| u64::from(e.weight) * times(&e.mob);
        let about = || self.entries.iter().filter(|e| e.about_at(hour));
        let total: u64 = about().map(weigh).sum();
        if total == 0 {
            return None;
        }
        let mut left = draw % total;
        about()
            .find(|e| {
                let weight = weigh(e);
                if left < weight {
                    true
                } else {
                    left -= weight;
                    false
                }
            })
            .map(|e| &e.mob)
    }
}

/// The table files built into the program, by biome key. A new table needs
/// a line here. Yhlmahn and Kamlor have none yet: Yhlmahn's only animals are
/// wraiths, which are spirits and never table entries, and canon names no
/// animals in Kamlor, so both keep the old pick from every species.
macro_rules! tables {
    ($($biome:literal),* $(,)?) => {
        &[$(($biome, include_str!(concat!("../../../data/encounters/", $biome, ".ron")))),*]
    };
}
const TABLE_FILES: &[(&str, &str)] = tables![
    "aphlora_lowlands",
    "greenwood",
    "koloudian_desert",
    "maphlia_piedmont",
    "ptormyk_valley",
    "shentz_ptormia_belt",
    "shentzlia",
    "upper_shentz",
    "vin_vonelhyl",
    "yhlgrym_valley",
    "yhlvyn_gorge",
];

/// Reads and checks every built-in table.
pub fn parse_built_in_tables() -> Result<BTreeMap<String, EncounterTable>, String> {
    let mut tables = BTreeMap::new();
    for (name, text) in TABLE_FILES {
        let table: EncounterTable =
            ron::from_str(text).map_err(|e| format!("data/encounters/{name}.ron: {e}"))?;
        if table.biome != *name {
            return Err(format!(
                "data/encounters/{name}.ron: its biome is \"{}\", not \"{name}\"",
                table.biome
            ));
        }
        if let Some(problem) = table.problem() {
            return Err(format!("data/encounters/{name}.ron: {problem}"));
        }
        tables.insert(table.biome.clone(), table);
    }
    Ok(tables)
}

/// Every biome's table, from the files in `data/encounters/`.
pub fn encounter_tables() -> &'static BTreeMap<String, EncounterTable> {
    static TABLES: OnceLock<BTreeMap<String, EncounterTable>> = OnceLock::new();
    TABLES.get_or_init(|| parse_built_in_tables().expect("data/encounters is checked by the tests"))
}

/// A road's biomes along its line, from its `from` end: the biome key at
/// the middle of each of [`PROFILE_STEPS`] equal stretches, or `None`
/// where the map has none. Keyed by the road's two place keys as its line
/// runs.
pub type RoadBiomes = BTreeMap<(String, String), Vec<Option<String>>>;

/// The biome profile of every road with a drawn line in `gen`.
pub fn road_biome_profiles(gen: &WorldGen) -> RoadBiomes {
    gen.roads
        .lines
        .iter()
        .map(|line| {
            let track = crate::bubble::RoadTrack::of(line);
            let length = track.length();
            let steps = PROFILE_STEPS as i64;
            let profile = (0..steps)
                .map(|i| {
                    let cell = track.cell_at((2 * i + 1) * length / (2 * steps));
                    gen.maps.biome_at(cell).map(str::to_string)
                })
                .collect();
            ((line.from.clone(), line.to.clone()), profile)
        })
        .collect()
}

/// The biome map and its keys, for finding the biome under a party off the
/// road. Built from the maps by the front end, like [`RoadBiomes`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldBiomes {
    map: BiomeMap,
    keys: Vec<String>,
}

impl FieldBiomes {
    /// The biomes of `maps`.
    pub fn of(maps: &WorldMaps) -> FieldBiomes {
        FieldBiomes {
            map: maps.biome.clone(),
            keys: maps.table.biomes.iter().map(|b| b.key.clone()).collect(),
        }
    }

    /// The key of the biome at `cell`, or `None` for sea, unpainted land or
    /// a cell the map does not cover.
    pub fn biome_at(&self, cell: WorldCell) -> Option<&str> {
        let (x, y) = self.map.grid.pixel_of(cell)?;
        let index = self.map.biome(x, y)?;
        self.keys.get(index).map(String::as_str)
    }
}
