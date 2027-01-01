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
//! are never closer than a third of a tile: evenly spaced where they grow.
//! A rule for something rarer than one in a thousand cells, such as a spring,
//! gives the side of its tiles instead (`every_cells`), and each tile keeps
//! its candidate.
//! Where two rules land on one cell, the first in the biome's list wins.
//! Everything comes from a hash of the seed and the world cell
//! ([`DOMAIN_SCATTER`]), never from `World.rng` and never from the chunk,
//! so chunks agree with their neighbours and the same seed gives the same
//! props.
//!
//! **Patches.** Spread evenly over a whole biome, everything looks the same for
//! hundreds of miles (Casimir, 31 Dec 2026: groves and clusters, not an even
//! spread). So a rule may be held to patches of the ground ([`ScatterPatch`]): a field
//! of smooth noise lies over the world, and the rule holds only where the noise
//! ranks between two percentages. Rules that name the same field and size share
//! its patches, whatever biome they are in: trees of two kinds that ask for the
//! same share stand in one grove, one that asks for the share below it rings
//! the grove, and a forest goes on over a border. A density is the density
//! inside the patch. Two patches on one rule hold it to where both do: small
//! groves, but only in some stretches of country.
//!
//! **Height bands.** A rule can be held to a band of height within its biome
//! (`from_metres`, `below_metres`): Shentzlia is one painted biome whose
//! valley floor, conifer band and hyls grow different plants (Biomes
//! page §3.1, ruled 6 Dec 2026).
//!
//! **Plants.** The table gives each biome its canon plants (Flora page §6.1).
//! Trees block and flowers do not. What a prop looks like, and that flowers
//! show only in spring, is the view's business: the table and the rules are
//! the same all year.
//!
//! **Overlays.** Where farmland or marsh lies over a biome
//! ([`crate::maps::OverlayMap`]), the overlay's rules hold in place of the
//! biome's. They may differ by the biome underneath, as the crops of Maphlia
//! and the Ptormyk valley do. With `field_cells`, the ground is cut into square
//! fields of that side and each grows one of the rules, by a seeded draw, so a
//! field of corn is all corn.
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
use std::collections::BTreeSet;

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
    /// Props per thousand cells. 0 for a rule that gives its tiles' side.
    pub per_thousand: u32,
    /// The side of the rule's tiles, in cells: as given, or else the whole
    /// square root of `1000 / per_thousand`, so each tile holds about one
    /// prop.
    pub spacing: i32,
    /// The chance, in thousandths, that a tile keeps its candidate, so the
    /// density comes out at `per_thousand`.
    pub keep: u32,
    /// The lowest ground the prop stands on, in metres above the sea.
    pub from_metres: i32,
    /// The prop stands only on ground below this, in metres above the sea.
    pub below_metres: i32,
    /// The patches of ground the rule is held to: all of them.
    pub patches: [Option<ScatterPatch>; MAX_PATCHES],
}

/// The most patches one rule can be held to.
pub const MAX_PATCHES: usize = 2;

/// A share of the ground, in patches: where a field of smooth noise ranks from
/// `from` up to `to` per cent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct ScatterPatch {
    /// Which field of noise: any number. Rules that give the same field and
    /// `cells` have the same patches.
    pub field: u32,
    /// About how wide a patch is, in cells.
    pub cells: i32,
    #[serde(default)]
    pub from: u32,
    #[serde(default = "whole")]
    pub to: u32,
}

fn whole() -> u32 {
    100
}

/// In place of a rule's list, for the draws of the patches' noise.
const PATCH_DRAW: u64 = u64::MAX;

/// The noise's value, 0 to 1023, that each 5 per cent of the ground lies
/// below, measured over two million places. Smooth noise keeps to the middle
/// of its range, so a share of the range is not that share of the ground.
const NOISE_RANKS: [i64; 21] = [
    0, 226, 279, 318, 351, 382, 409, 436, 461, 486, 511, 535, 560, 586, 612, 640, 670, 703, 743,
    795, 1024,
];

impl ScatterPatch {
    /// Whether `cell` is in the patch.
    pub fn holds(&self, seed: u64, cell: WorldCell) -> bool {
        let rank = self.rank(seed, cell);
        (i64::from(self.from) * 10..i64::from(self.to) * 10).contains(&rank)
    }

    /// The share of the ground in the patch, in per cent.
    pub fn share(&self) -> u32 {
        self.to - self.from
    }

    /// How high the field's noise ranks at `cell`, in thousandths of the
    /// ground. Whole numbers only, so every machine and `wasm32` agree.
    fn rank(&self, seed: u64, cell: WorldCell) -> i64 {
        // The finer one frays the patches' edges.
        let fine = (self.cells / 3).max(2);
        let noise =
            (self.octave(seed, self.cells, 0, cell) * 3 + self.octave(seed, fine, 1, cell)) / 4;
        let i = NOISE_RANKS[1..20].partition_point(|&below| below <= noise);
        let (low, high) = (NOISE_RANKS[i], NOISE_RANKS[i + 1]);
        let part = (noise - low).max(0) * 50 / (high - low);
        (i as i64 * 50 + part).min(999)
    }

    /// Smooth noise from 0 to 1023, with a corner every `spacing` cells.
    fn octave(&self, seed: u64, spacing: i32, octave: u64, cell: WorldCell) -> i64 {
        let (cx, cy) = (cell.x.div_euclid(spacing), cell.y.div_euclid(spacing));
        let corner = |x: i32, y: i32| {
            let place = [
                PATCH_DRAW,
                u64::from(self.field),
                spacing as u64 * 2 + octave,
                key(cx.wrapping_add(x)),
                key(cy.wrapping_add(y)),
            ];
            (derive(seed, DOMAIN_SCATTER, &place) % 1024) as i64
        };
        // How far across the square, eased, in 256ths.
        let across = |c: i32| {
            let t = i64::from(c.rem_euclid(spacing)) * 256 / i64::from(spacing);
            (t * t * (3 * 256 - 2 * t)) >> 16
        };
        let (tx, ty) = (across(cell.x), across(cell.y));
        let top = corner(0, 0) * (256 - tx) + corner(1, 0) * tx;
        let bottom = corner(0, 1) * (256 - tx) + corner(1, 1) * tx;
        (top * (256 - ty) + bottom * ty) >> 16
    }
}

impl ScatterRule {
    fn new(prop: usize, text: &RuleText) -> ScatterRule {
        let per_thousand = text.per_thousand;
        let (spacing, keep) = match text.every_cells {
            0 => {
                let spacing = (1000 / per_thousand).isqrt().max(1);
                (spacing, (per_thousand * spacing * spacing).min(1000))
            }
            side => (side, 1000),
        };
        ScatterRule {
            prop,
            per_thousand,
            spacing: spacing as i32,
            keep,
            from_metres: text.from_metres,
            below_metres: text.below_metres,
            patches: std::array::from_fn(|i| text.patches.get(i).copied()),
        }
    }

    /// Whether the rule's patches hold `cell`.
    pub fn holds_at(&self, seed: u64, cell: WorldCell) -> bool {
        (self.patches.iter().flatten()).all(|patch| patch.holds(seed, cell))
    }

    /// The share of the ground the rule's patches leave it, in ten thousandths.
    pub fn share(&self) -> u32 {
        (self.patches.iter().flatten()).fold(10_000, |share, patch| share * patch.share() / 100)
    }

    /// The cell the rule's candidate in tile `(tx, ty)` stands on. `group`
    /// and `place` are the rule's list and its place in it.
    fn spot(&self, seed: u64, (group, place): (u64, usize), (tx, ty): (i32, i32)) -> WorldCell {
        let s = self.spacing;
        // Candidates keep to the first two thirds of a tile each way.
        let room = (s - s / 3).max(1) as u64;
        let draw = |what: u64| {
            derive(
                seed,
                DOMAIN_SCATTER,
                &[group, place as u64, what, key(tx), key(ty)],
            )
        };
        WorldCell::new(
            tx * s + (draw(0) % room) as i32,
            ty * s + (draw(1) % room) as i32,
        )
    }

    /// Whether the rule's candidate in tile `(tx, ty)` is kept.
    fn keeps(&self, seed: u64, (group, place): (u64, usize), (tx, ty): (i32, i32)) -> bool {
        let draw = derive(
            seed,
            DOMAIN_SCATTER,
            &[group, place as u64, 2, key(tx), key(ty)],
        );
        draw % 1000 < u64::from(self.keep)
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
    #[serde(default)]
    per_thousand: u32,
    #[serde(default)]
    every_cells: u32,
    #[serde(default = "lowest")]
    from_metres: i32,
    #[serde(default = "highest")]
    below_metres: i32,
    #[serde(default)]
    patches: Vec<ScatterPatch>,
}

#[derive(Deserialize)]
struct BiomeText {
    biome: String,
    scatter: Vec<RuleText>,
}

#[derive(Deserialize)]
struct OverlayText {
    overlay: String,
    /// The biomes these rules hold in. Empty is every biome no other entry
    /// of the overlay names.
    #[serde(default)]
    biomes: Vec<String>,
    #[serde(default)]
    field_cells: i32,
    scatter: Vec<RuleText>,
}

#[derive(Deserialize)]
struct TableText {
    props: Vec<Prop>,
    biomes: Vec<BiomeText>,
    #[serde(default)]
    overlays: Vec<OverlayText>,
}

/// What an overlay grows, over one biome or over every other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayRules {
    /// The overlay, by its place in [`BiomeTable::overlays`].
    pub overlay: usize,
    /// The biome underneath, or `None` for every biome with no rules of its
    /// own for this overlay.
    pub biome: Option<usize>,
    /// The side of the fields, in cells, that each grow one of the rules. 0
    /// for no fields: every rule holds everywhere.
    pub field_cells: i32,
    pub rules: Vec<ScatterRule>,
}

impl OverlayRules {
    /// What keeps this list's draws apart from the others'. Biomes are below
    /// 256.
    fn group(&self) -> u64 {
        (self.overlay as u64 + 1) * 256 + self.biome.map_or(255, |b| b as u64)
    }
}

/// The biome rule table: the props, and each biome's rules, by the biome's
/// place in the biome table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScatterTable {
    pub props: Vec<Prop>,
    pub rules: Vec<Vec<ScatterRule>>,
    /// The overlays' rules, which hold in place of the biome's.
    pub overlays: Vec<OverlayRules>,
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
    /// height band with no height in it, and patches of no size or share. The overlays' rules are refused for
    /// the same, and for a negative field.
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
            rules[index] = read_rules(&entry.scatter, &parsed.props, &entry.biome)?;
        }
        let mut overlays: Vec<OverlayRules> = Vec::new();
        for entry in &parsed.overlays {
            let overlay = biomes
                .find_overlay(&entry.overlay)
                .ok_or_else(|| bad(format!("no overlay has the key \"{}\"", entry.overlay)))?;
            if entry.field_cells < 0 {
                return Err(bad(format!(
                    "\"{}\" has fields of {} cells; give 0 or more",
                    entry.overlay, entry.field_cells
                )));
            }
            let mut under = Vec::new();
            for key in &entry.biomes {
                let biome = biomes
                    .find(key)
                    .ok_or_else(|| bad(format!("no biome has the key \"{key}\"")))?;
                under.push(Some(biome));
            }
            if under.is_empty() {
                under.push(None);
            }
            let rules = read_rules(&entry.scatter, &parsed.props, &entry.overlay)?;
            for biome in under {
                if overlays
                    .iter()
                    .any(|o| (o.overlay, o.biome) == (overlay, biome))
                {
                    return Err(bad(format!(
                        "the overlay \"{}\" is listed twice for one biome",
                        entry.overlay
                    )));
                }
                overlays.push(OverlayRules {
                    overlay,
                    biome,
                    field_cells: entry.field_cells,
                    rules: rules.clone(),
                });
            }
        }
        Ok(ScatterTable {
            props: parsed.props,
            rules,
            overlays,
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

    /// What `overlay` grows over `biome`: the rules for that biome, or else
    /// those for every other.
    pub fn overlay_rules(&self, overlay: usize, biome: Option<usize>) -> Option<&OverlayRules> {
        let of = |under: Option<usize>| {
            self.overlays
                .iter()
                .find(|o| o.overlay == overlay && o.biome == under)
        };
        biome.and_then(|b| of(Some(b))).or_else(|| of(None))
    }

    /// The prop the rules put on a world cell standing `metres` above the
    /// sea, if any, before the cells where nothing goes are left out (see
    /// [`scatter_chunk`]). The rules are the overlay's where one lies on the
    /// cell, and the biome's elsewhere.
    pub fn prop_at(
        &self,
        seed: u64,
        cell: WorldCell,
        biome: Option<usize>,
        overlay: Option<usize>,
        metres: i32,
    ) -> Option<usize> {
        // `group` keeps each list's draws apart. Biomes are below 256.
        let (group, rules, field) = match overlay {
            None => {
                let b = biome?;
                (b as u64, self.rules.get(b)?, None)
            }
            Some(overlay) => {
                let of = self.overlay_rules(overlay, biome)?;
                let group = of.group();
                let field = (of.field_cells > 0 && !of.rules.is_empty()).then(|| {
                    let side = of.field_cells;
                    let (fx, fy) = (cell.x.div_euclid(side), cell.y.div_euclid(side));
                    let draw = derive(
                        seed,
                        DOMAIN_SCATTER,
                        &[group, FIELD_DRAW, 0, key(fx), key(fy)],
                    );
                    (draw % of.rules.len() as u64) as usize
                });
                (group, &of.rules, field)
            }
        };
        rules.iter().enumerate().find_map(|(i, rule)| {
            if !rule.grows_at(metres) || field.is_some_and(|only| only != i) {
                return None;
            }
            let s = rule.spacing;
            let tile = (cell.x.div_euclid(s), cell.y.div_euclid(s));
            (rule.spot(seed, (group, i), tile) == cell
                && rule.keeps(seed, (group, i), tile)
                && rule.holds_at(seed, cell))
            .then_some(rule.prop)
        })
    }

    /// Every cell from `lo` up to and leaving out `hi` that the rules may put
    /// one of the props `wanted` picks on, in order: a rule's candidate stands
    /// there. Which prop stands there, if any, is for [`Self::prop_at`] to
    /// say. Far quicker than asking it of every cell when the props are thinly
    /// spread, as trees are.
    pub fn candidates(
        &self,
        seed: u64,
        (lo, hi): (WorldCell, WorldCell),
        wanted: impl Fn(usize) -> bool,
    ) -> BTreeSet<WorldCell> {
        let biomes = (self.rules.iter().enumerate()).map(|(b, rules)| (b as u64, rules));
        let overlays = self.overlays.iter().map(|of| (of.group(), &of.rules));
        let mut cells = BTreeSet::new();
        for (group, rules) in biomes.chain(overlays) {
            for (i, rule) in rules.iter().enumerate().filter(|(_, r)| wanted(r.prop)) {
                let s = rule.spacing;
                for ty in lo.y.div_euclid(s)..=(hi.y - 1).div_euclid(s) {
                    for tx in lo.x.div_euclid(s)..=(hi.x - 1).div_euclid(s) {
                        let at = rule.spot(seed, (group, i), (tx, ty));
                        if (lo.x..hi.x).contains(&at.x)
                            && (lo.y..hi.y).contains(&at.y)
                            && rule.keeps(seed, (group, i), (tx, ty))
                            && rule.holds_at(seed, at)
                        {
                            cells.insert(at);
                        }
                    }
                }
            }
        }
        cells
    }
}

/// The longest side of a rule's tiles that can be given, in cells.
const MAX_EVERY_CELLS: u32 = 10_000;

/// In place of a rule's number, for the draw of what a field grows.
const FIELD_DRAW: u64 = u64::MAX;

/// Reads the rules of the biome or overlay `owner`.
fn read_rules(
    texts: &[RuleText],
    props: &[Prop],
    owner: &str,
) -> Result<Vec<ScatterRule>, MapError> {
    let mut rules = Vec::new();
    for rule in texts {
        let prop = props
            .iter()
            .position(|p| p.key == rule.prop)
            .ok_or_else(|| bad(format!("no prop has the key \"{}\"", rule.prop)))?;
        let sides = 1..=MAX_EVERY_CELLS;
        let given = match rule.every_cells {
            0 => (1..=1000).contains(&rule.per_thousand),
            side => rule.per_thousand == 0 && sides.contains(&side),
        };
        if !given {
            return Err(bad(format!(
                "\"{}\" in \"{owner}\" has {} per thousand cells and one every {} cells; \
                 give one of them, 1 to 1000 or 1 to {MAX_EVERY_CELLS}",
                rule.prop, rule.per_thousand, rule.every_cells
            )));
        }
        let made = ScatterRule::new(prop, rule);
        if made.from_metres >= made.below_metres {
            return Err(bad(format!(
                "\"{}\" in \"{owner}\" has an empty height band: from {} to below {} metres",
                rule.prop, made.from_metres, made.below_metres
            )));
        }
        if rule.patches.len() > MAX_PATCHES {
            return Err(bad(format!(
                "\"{}\" in \"{owner}\" has {} patches; give {MAX_PATCHES} at most",
                rule.prop,
                rule.patches.len()
            )));
        }
        for patch in &rule.patches {
            let sized = (2..=MAX_EVERY_CELLS as i32).contains(&patch.cells);
            if !sized || patch.from >= patch.to || patch.to > 100 {
                return Err(bad(format!(
                    "\"{}\" in \"{owner}\" has a patch of {} cells from {} to {} per cent; \
                     give 2 to {MAX_EVERY_CELLS} cells and a share between 0 and 100",
                    rule.prop, patch.cells, patch.from, patch.to
                )));
            }
        }
        rules.push(made);
    }
    Ok(rules)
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
            let Some(prop) =
                table.prop_at(seed, cell, chunk.biome(x, y), chunk.overlay(x, y), metres)
            else {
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
