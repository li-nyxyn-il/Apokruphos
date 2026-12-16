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
//! Every draw is from the game seed, the day and the road, never from the
//! world's running random stream (Fauna 8.4).
//!
//! Not here yet: off-road tables and `wild_chance`, height bands, NPC pools
//! and events as entries, and the editor's table view (Mob0's simulate
//! button).

use crate::bubble::WorldGen;
use crate::mob::{mob, MobId};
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
    pub entries: Vec<EncounterEntry>,
}

impl EncounterTable {
    /// What is wrong with the table, if anything.
    pub fn problem(&self) -> Option<String> {
        if self.entries.iter().all(|e| e.weight == 0) {
            return Some("every weight is 0".to_string());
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
        let about = || self.entries.iter().filter(|e| e.about_at(hour));
        let total: u64 = about().map(|e| u64::from(e.weight)).sum();
        if total == 0 {
            return None;
        }
        let mut left = draw % total;
        about()
            .find(|e| {
                let weight = u64::from(e.weight);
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
/// a line here.
const TABLE_FILES: &[(&str, &str)] = &[
    (
        "shentzlia",
        include_str!("../../../data/encounters/shentzlia.ron"),
    ),
    (
        "yhlvyn_gorge",
        include_str!("../../../data/encounters/yhlvyn_gorge.ron"),
    ),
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
