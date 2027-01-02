//! The ground transitions file, `data/render/transitions.ron`: shores and
//! banks, biome borders, regional rock, and the depth and look of water in the
//! 3D view. Only the view reads it; the rules never do.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::maps::{BiomeTable, WaterKind};
use crate::terrain_textures::TerrainTextures;

/// The transitions file, in `data/`.
pub const TRANSITIONS_FILE: &str = "render/transitions.ron";

/// The version of the format this reads.
pub const TRANSITIONS_FORMAT: u32 = 1;

/// The key of the lakes of [`PTORMYK_VALLEY`] in `water_colours`.
pub const PTORMYK_LAKE: &str = "ptormyk_lake";

/// The biome whose lakes are [`PTORMYK_LAKE`]s.
pub const PTORMYK_VALLEY: &str = "ptormyk_valley";

/// How water is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum WaterAppearance {
    /// Shallow water shows its bed, through an ordered dither.
    ClarityByDepth,
    /// Solid water, in steps of colour by its depth.
    OpaqueDepthBands,
}

/// How deep the water's bed lies, and what the depth does.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaterDepth {
    pub appearance: WaterAppearance,
    /// Water this shallow is clear.
    pub clear_above_m: f32,
    /// Water this deep hides its bed.
    pub opaque_below_m: f32,
    /// The bed of water that can be waded, by the bank and in midstream.
    pub shallow_m: (f32, f32),
    /// The range the bed of deep water wanders in, and its usual depth.
    pub deep_m: (f32, f32),
    pub deep_bed_m: f32,
    /// Wading slows a walker most in water this deep.
    pub wade_full_m: f32,
    /// Their speed there, of their speed on dry ground: on foot and mounted.
    pub wade_min_speed_scale: f32,
    pub wade_min_speed_scale_mounted: f32,
}

impl WaterDepth {
    /// The speed of a walker in water `depth` metres deep, of their speed on
    /// dry ground.
    pub fn wading_speed(&self, depth: f32, mounted: bool) -> f32 {
        let least = match mounted {
            true => self.wade_min_speed_scale_mounted,
            false => self.wade_min_speed_scale,
        };
        1.0 - (1.0 - least) * (depth / self.wade_full_m).clamp(0.0, 1.0)
    }
}

/// How far a band of shore reaches from the water, and how high above it.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reach {
    pub out_m: f32,
    pub up_m: f32,
}

impl Reach {
    /// How much of the reach a point `out` metres from the water and `up`
    /// metres over it uses: 1 at its edge.
    pub fn used(&self, out: f32, up: f32) -> f32 {
        (out / self.out_m).max(up / self.up_m)
    }
}

/// A band of shore and the ground it is.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShoreBand {
    pub colour: String,
    pub texture: String,
    pub out_m: f32,
    pub up_m: f32,
}

impl ShoreBand {
    pub fn reach(&self) -> Reach {
        Reach {
            out_m: self.out_m,
            up_m: self.up_m,
        }
    }
}

/// The shore of one kind of water.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shore {
    pub wet: ShoreBand,
    pub dry: ShoreBand,
    pub fade: Reach,
}

/// How far two biomes' grounds mix where it is not the usual.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlendPair {
    pub between: (String, String),
    pub half_width_m: f32,
}

/// How the biomes' grounds run into each other.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiomeBlends {
    pub half_width_m: f32,
    pub wander_m: f32,
    #[serde(default)]
    pub pairs: Vec<BlendPair>,
}

impl BiomeBlends {
    /// How far either side of their border the grounds of two biomes mix.
    pub fn half_width(&self, a: &str, b: &str) -> f32 {
        let named = |pair: &&BlendPair| {
            let (x, y) = (pair.between.0.as_str(), pair.between.1.as_str());
            (x, y) == (a, b) || (y, x) == (a, b)
        };
        (self.pairs.iter().find(named)).map_or(self.half_width_m, |pair| pair.half_width_m)
    }
}

/// The transitions file, read and checked.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transitions {
    format: u32,
    pub water_depth: WaterDepth,
    /// Shallow and deep, by [`WaterKind::key`] or [`PTORMYK_LAKE`].
    pub water_colours: BTreeMap<String, (String, String)>,
    /// By [`WaterKind::key`].
    pub water_bands: BTreeMap<String, Shore>,
    pub biome_blends: BiomeBlends,
    /// Each biome's rock and the accent of its strata, by its key.
    pub rocks: BTreeMap<String, (String, String)>,
}

impl Transitions {
    /// What in it does not fit `table`'s biomes or the `textures`.
    pub fn problems(&self, table: &BiomeTable, textures: &TerrainTextures) -> Vec<String> {
        let mut problems = Vec::new();
        let known = |key: &String| table.biomes.iter().any(|biome| biome.key == *key);
        for key in self.rocks.keys().filter(|key| !known(key)) {
            problems.push(format!("rocks: no biome is called {key:?}"));
        }
        for biome in &table.biomes {
            if !self.rocks.contains_key(&biome.key) {
                problems.push(format!("rocks: {:?} has none", biome.key));
            }
        }
        for pair in &self.biome_blends.pairs {
            for key in [&pair.between.0, &pair.between.1] {
                if !known(key) {
                    problems.push(format!("biome_blends: no biome is called {key:?}"));
                }
            }
        }
        for (kind, shore) in &self.water_bands {
            for band in [&shore.wet, &shore.dry] {
                if textures.layer_of(&band.texture).is_none() {
                    let slug = &band.texture;
                    problems.push(format!("water_bands.{kind}: unknown texture {slug:?}"));
                }
            }
        }
        problems
    }

    fn check(&self) -> Result<(), String> {
        if self.format != TRANSITIONS_FORMAT {
            return Err(format!(
                "format {}, but this reads format {TRANSITIONS_FORMAT}",
                self.format
            ));
        }
        let water = &self.water_depth;
        let rising = |what: &str, all: &[f32]| {
            let good = all[0] >= 0.0 && all.windows(2).all(|pair| pair[0] < pair[1]);
            good.then_some(())
                .ok_or(format!("{what}: {all:?} must rise from 0 or more"))
        };
        rising(
            "water_depth: clear_above_m, opaque_below_m",
            &[water.clear_above_m, water.opaque_below_m],
        )?;
        rising(
            "water_depth: shallow_m, deep_m",
            &[
                water.shallow_m.0,
                water.shallow_m.1,
                water.deep_m.0,
                water.deep_m.1,
            ],
        )?;
        if !(water.deep_m.0..=water.deep_m.1).contains(&water.deep_bed_m) {
            return Err("water_depth.deep_bed_m must be within deep_m".into());
        }
        let share = |x: f32| x > 0.0 && x <= 1.0;
        if !share(water.wade_min_speed_scale)
            || !share(water.wade_min_speed_scale_mounted)
            || !(water.wade_full_m > 0.0)
        {
            return Err(
                "water_depth: wading speeds must be over 0 and at most 1, and wade_full_m over 0"
                    .into(),
            );
        }
        for kind in WaterKind::ALL {
            let key = kind.key();
            if !self.water_colours.contains_key(key) {
                return Err(format!("water_colours: {key:?} is missing"));
            }
            let shore =
                (self.water_bands.get(key)).ok_or(format!("water_bands: {key:?} is missing"))?;
            let (wet, dry, fade) = (&shore.wet, &shore.dry, &shore.fade);
            rising(
                &format!("water_bands.{key}: out_m"),
                &[0.0, wet.out_m, dry.out_m, fade.out_m],
            )?;
            rising(
                &format!("water_bands.{key}: up_m"),
                &[0.0, wet.up_m, dry.up_m, fade.up_m],
            )?;
        }
        if !self.water_colours.contains_key(PTORMYK_LAKE) {
            return Err(format!("water_colours: {PTORMYK_LAKE:?} is missing"));
        }
        let widths = self.biome_blends.pairs.iter().map(|pair| pair.half_width_m);
        for width in widths.chain([self.biome_blends.half_width_m, self.biome_blends.wander_m]) {
            if !(width > 0.0 && width <= 120.0) {
                return Err("biome_blends: widths must be over 0 and at most 120".into());
            }
        }
        let pairs = self.water_colours.values().chain(self.rocks.values());
        let bands = (self.water_bands.values())
            .flat_map(|shore| [&shore.wet, &shore.dry])
            .map(|band| &band.colour);
        for colour in pairs.flat_map(|(a, b)| [a, b]).chain(bands) {
            let digits = colour.strip_prefix('#').unwrap_or_default();
            if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!("{colour:?} must be a colour such as #4F681E"));
            }
        }
        Ok(())
    }
}

/// Reads and checks the text of a transitions file.
pub fn parse_transitions(text: &str) -> Result<Transitions, String> {
    let read: Transitions = ron::from_str(text).map_err(|e| e.to_string())?;
    read.check()?;
    Ok(read)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain_textures::{parse_terrain_textures, TERRAIN_TEXTURES_FILE};

    fn real(file: &str) -> String {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        std::fs::read_to_string(data.join(file)).unwrap()
    }

    #[test]
    fn the_real_file_fits_the_biomes_and_the_textures() {
        let transitions = parse_transitions(&real(TRANSITIONS_FILE)).unwrap();
        let table = BiomeTable::from_text(&real("world/maps/biome_table.ron")).unwrap();
        let textures = parse_terrain_textures(&real(TERRAIN_TEXTURES_FILE)).unwrap();
        assert_eq!(transitions.problems(&table, &textures), [""; 0]);
    }

    #[test]
    fn mistakes_are_named() {
        let good = real(TRANSITIONS_FILE);
        for (from, to, says) in [
            ("format: 1", "format: 2", "format 2"),
            ("opaque_below_m: 1.50", "opaque_below_m: 0.10", "must rise"),
            ("deep_bed_m: 2.50", "deep_bed_m: 9.0", "within deep_m"),
            ("\"sea\": (\"", "\"see\": (\"", "\"sea\" is missing"),
            ("\"#1E465C\"", "\"blue\"", "must be a colour"),
            ("half_width_m: 90.0", "half_width_m: 900.0", "at most 120"),
        ] {
            assert!(good.contains(from), "{from}");
            let error = parse_transitions(&good.replace(from, to)).unwrap_err();
            assert!(error.contains(says), "{error}");
        }
    }

    /// Casimir, 2 Jan 2027: horses wade faster than people.
    #[test]
    fn wading_slows_a_walker_more_than_a_horse() {
        let depth = parse_transitions(&real(TRANSITIONS_FILE))
            .unwrap()
            .water_depth;
        for mounted in [false, true] {
            assert_eq!(depth.wading_speed(0.0, mounted), 1.0);
            assert_eq!(depth.wading_speed(-1.0, mounted), 1.0);
        }
        assert!((depth.wading_speed(0.8, false) - 0.6).abs() < 1e-6);
        assert!((depth.wading_speed(5.0, true) - 0.8).abs() < 1e-6);
        assert!((depth.wading_speed(0.4, false) - 0.8).abs() < 1e-6);
    }
}
