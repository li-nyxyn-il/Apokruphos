//! Scatter (C2 step 32): props placed on the generated ground by biome.
//!
//! A biome rule table (`data/world/maps/scatter.ron`) lists the props and,
//! for each biome, how thickly each is scattered, in props per thousand
//! cells. Some props block: a boulder or a stump goes in the rule layer as
//! [`BLOCKED`], and a person walks round it. The rest are walk-through
//! (tufts, small stones, a low bush) and only the view draws them (Bevy
//! world page, *Decals and props: Blocking or Walk-through*).
//!
//! **Placement.** Each rule cuts the world into square tiles of
//! [`ScatterRule::spacing`] cells, and puts at most one candidate in each
//! tile, at a seeded spot inside it. A tile's candidate is kept with a
//! seeded chance that makes the density come out right. Candidates sit in
//! the first two thirds of their tile each way, so two props of one rule
//! are never closer than a third of a tile: evenly spaced, with no clumps.
//! Where two rules land on one cell, the first in the biome's list wins.
//! Everything comes from a hash of the seed and the world cell
//! ([`DOMAIN_SCATTER`]), never from `World.rng` and never from the chunk,
//! so chunks agree with their neighbours and the same seed gives the same
//! props.
//!
//! **Height bands.** A rule can be held to a band of height within its biome
//! (`from_metres`, `below_metres`): Shentzlia is one painted biome whose
//! valley floor, conifer band and bare hyls grow different plants (Biomes
//! page §3.1, ruled 6 Dec 2026).
//!
//! **Plants.** The table gives each biome its canon plants (Flora page §6.1).
//! Trees block and flowers do not. What a prop looks like, and that flowers
//! show only in spring, is the view's business: the table and the rules are
//! the same all year.
//!
//! **Where nothing goes.** No prop lands on a road cell, on water, or in a
//! town stamp's footprint or apron ([`Stamps::reserved`]), so none is ever
//! on a road, stamp or site cell.
//!
//! [`generate_chunk_stamped`]: crate::stamp::generate_chunk_stamped

use crate::chunk::{Chunk, BLOCKED, ROAD, WATER};
use crate::maps::{BiomeTable, MapError, STEP_METRES};
use crate::rng::{derive, DOMAIN_SCATTER};
use crate::space::{WorldCell, CHUNK_SIZE};
use crate::stamp::Stamps;
use serde::Deserialize;

/// The scatter table's file name in a maps folder.
pub const SCATTER_TABLE: &str = "scatter.ron";

/// One kind of prop.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Prop {
    pub key: String,
    pub name: String,
    /// True for a prop a person cannot walk through: it goes in the rule
    /// layer as [`BLOCKED`]. False for one only the view draws.
    pub blocks: bool,
}

/// How thickly one prop is scattered in one biome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScatterRule {
    /// The prop, by its place in [`ScatterTable::props`].
    pub prop: usize,
    /// Props per thousand cells.
    pub per_thousand: u32,
    /// The side of the rule's tiles, in cells: the whole square root of
    /// `1000 / per_thousand`, so each tile holds about one prop.
    pub spacing: i32,
    /// The chance, in thousandths, that a tile keeps its candidate, so the
    /// density comes out at `per_thousand`.
    pub keep: u32,
    /// The lowest ground the prop stands on, in metres above the sea.
    pub from_metres: i32,
    /// The prop stands only on ground below this, in metres above the sea.
    pub below_metres: i32,
}

impl ScatterRule {
    fn new(prop: usize, text: &RuleText) -> ScatterRule {
        let per_thousand = text.per_thousand;
        let spacing = (1000 / per_thousand).isqrt().max(1);
        let keep = (per_thousand * spacing * spacing).min(1000);
        ScatterRule {
            prop,
            per_thousand,
            spacing: spacing as i32,
            keep,
            from_metres: text.from_metres,
            below_metres: text.below_metres,
        }
    }

    /// True when the rule holds on ground `metres` above the sea.
    pub fn grows_at(&self, metres: i32) -> bool {
        (self.from_metres..self.below_metres).contains(&metres)
    }
}

/// The height band of a rule that names none: all of it.
fn lowest() -> i32 {
    i32::MIN
}
fn highest() -> i32 {
    i32::MAX
}

#[derive(Deserialize)]
struct RuleText {
    prop: String,
    per_thousand: u32,
    #[serde(default = "lowest")]
    from_metres: i32,
    #[serde(default = "highest")]
    below_metres: i32,
}

#[derive(Deserialize)]
struct BiomeText {
    biome: String,
    scatter: Vec<RuleText>,
}

#[derive(Deserialize)]
struct TableText {
    props: Vec<Prop>,
    biomes: Vec<BiomeText>,
}

/// The biome rule table: the props, and each biome's rules, by the biome's
/// place in the biome table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScatterTable {
    pub props: Vec<Prop>,
    pub rules: Vec<Vec<ScatterRule>>,
}

fn bad(message: String) -> MapError {
    MapError::Parse {
        file: SCATTER_TABLE.to_string(),
        message,
    }
}

impl ScatterTable {
    /// Reads a scatter table against the biome table it names biomes from.
    /// Refuses an unknown biome or prop, a biome listed twice, two props
    /// with one key, more than 255 props, a density outside 1 to 1000, and a
    /// height band with no height in it.
    pub fn from_text(text: &str, biomes: &BiomeTable) -> Result<ScatterTable, MapError> {
        let parsed: TableText = ron::from_str(text).map_err(|e| bad(e.to_string()))?;
        if parsed.props.len() > usize::from(u8::MAX) {
            return Err(bad("more than 255 props".into()));
        }
        for (i, prop) in parsed.props.iter().enumerate() {
            if parsed.props[..i].iter().any(|p| p.key == prop.key) {
                return Err(bad(format!("two props have the key \"{}\"", prop.key)));
            }
        }
        let mut rules = vec![Vec::new(); biomes.biomes.len()];
        let mut seen = vec![false; biomes.biomes.len()];
        for entry in &parsed.biomes {
            let index = biomes
                .find(&entry.biome)
                .ok_or_else(|| bad(format!("no biome has the key \"{}\"", entry.biome)))?;
            if std::mem::replace(&mut seen[index], true) {
                return Err(bad(format!(
                    "the biome \"{}\" is listed twice",
                    entry.biome
                )));
            }
            for rule in &entry.scatter {
                let prop = parsed
                    .props
                    .iter()
                    .position(|p| p.key == rule.prop)
                    .ok_or_else(|| bad(format!("no prop has the key \"{}\"", rule.prop)))?;
                if !(1..=1000).contains(&rule.per_thousand) {
                    return Err(bad(format!(
                        "\"{}\" in \"{}\" has {} per thousand cells; give 1 to 1000",
                        rule.prop, entry.biome, rule.per_thousand
                    )));
                }
                let made = ScatterRule::new(prop, rule);
                if made.from_metres >= made.below_metres {
                    return Err(bad(format!(
                        "\"{}\" in \"{}\" has an empty height band: from {} to below {} metres",
                        rule.prop, entry.biome, made.from_metres, made.below_metres
                    )));
                }
                rules[index].push(made);
            }
        }
        Ok(ScatterTable {
            props: parsed.props,
            rules,
        })
    }

    /// Reads `scatter.ron` from a maps folder, such as `data/world/maps`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read(dir: &std::path::Path, biomes: &BiomeTable) -> Result<ScatterTable, MapError> {
        let text = std::fs::read_to_string(dir.join(SCATTER_TABLE)).map_err(|e| MapError::Io {
            file: SCATTER_TABLE.to_string(),
            message: e.to_string(),
        })?;
        ScatterTable::from_text(&text, biomes)
    }

    /// The prop with this key, and its place in the table.
    pub fn find(&self, key: &str) -> Option<usize> {
        self.props.iter().position(|p| p.key == key)
    }

    /// The prop a biome's rules put on a world cell standing `metres` above
    /// the sea, if any, before the cells where nothing goes are left out
    /// (see [`scatter_chunk`]).
    pub fn prop_at(
        &self,
        seed: u64,
        cell: WorldCell,
        biome: Option<usize>,
        metres: i32,
    ) -> Option<usize> {
        let b = biome?;
        let rules = self.rules.get(b)?;
        rules.iter().enumerate().find_map(|(i, rule)| {
            if !rule.grows_at(metres) {
                return None;
            }
            let s = rule.spacing;
            let (tx, ty) = (cell.x.div_euclid(s), cell.y.div_euclid(s));
            let draw = |what: u64| {
                derive(
                    seed,
                    DOMAIN_SCATTER,
                    &[b as u64, i as u64, what, key(tx), key(ty)],
                )
            };
            // Candidates keep to the first two thirds of a tile each way.
            let room = (s - s / 3).max(1) as u64;
            let spot = (
                tx * s + (draw(0) % room) as i32,
                ty * s + (draw(1) % room) as i32,
            );
            (spot == (cell.x, cell.y) && draw(2) % 1000 < u64::from(rule.keep)).then_some(rule.prop)
        })
    }
}

fn key(v: i32) -> u64 {
    u64::from(v as u32)
}

/// Scatters props on a chunk built with the same seed's ground, roads and
/// stamps: each cell its biome's rules give a prop to, except road cells,
/// water, and town footprints and aprons, gets it, and a blocking prop
/// marks the cell [`BLOCKED`].
pub fn scatter_chunk(chunk: &mut Chunk, seed: u64, stamps: &Stamps, table: &ScatterTable) {
    let side = CHUNK_SIZE as u32;
    for y in 0..side {
        for x in 0..side {
            if chunk.flags(x, y) & (ROAD | WATER) != 0 {
                continue;
            }
            let cell = chunk.coord.cell(x, y);
            let metres = i32::from(chunk.height(x, y)) * STEP_METRES as i32;
            let Some(prop) = table.prop_at(seed, cell, chunk.biome(x, y), metres) else {
                continue;
            };
            if stamps.reserved(cell) {
                continue;
            }
            chunk.set_prop(x, y, prop);
            if table.props[prop].blocks {
                chunk.add_flags(x, y, BLOCKED);
            }
        }
    }
}

/// One chunk of the generated world with everything the core lays on it:
/// ground, roads, town stamps ([`generate_chunk_stamped`]) and scatter.
pub fn generate_world_chunk(
    coord: crate::space::ChunkCoord,
    maps: &crate::maps::WorldMaps,
    roads: &crate::road_raster::RoadNet,
    stamps: &Stamps,
    table: &ScatterTable,
) -> Chunk {
    let mut chunk = crate::stamp::generate_chunk_stamped(coord, maps, roads, stamps);
    scatter_chunk(&mut chunk, stamps.seed, stamps, table);
    chunk
}
