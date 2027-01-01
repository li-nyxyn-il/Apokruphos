//! The greenery file, `data/render/greenery.ron`: how thick, how tall and what
//! colour the grass of each biome is, blade by blade, round the camera.
//! Only the view reads it; the rules never do. What stands on a cell of its own
//! (flowers, bushes, trees) is [`crate::scatter`]'s.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;

use crate::maps::BiomeTable;

/// The greenery file, in `data/`.
pub const GREENERY_FILE: &str = "render/greenery.ron";

/// The version of the format this reads.
pub const GREENERY_FORMAT: u32 = 1;

/// The most blades a square metre may have: each costs triangles.
pub const MOST_BLADES: u32 = 40;

/// The tallest a blade may be, in centimetres: over a person's head.
pub const TALLEST_BLADE_CM: u32 = 250;

/// The grass of a biome or an overlay.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grass {
    /// Blades a square metre, where it grows thickest.
    pub blades: u32,
    /// The shortest and the tallest of them, in centimetres.
    pub height_cm: (u32, u32),
    /// How much of the ground has grass, in hundredths. The rest is bare, in
    /// patches of their own.
    pub cover: u32,
    /// Palette names of the tips, one patch in each. A name twice is twice as
    /// common.
    pub colours: Vec<String>,
}

/// The greenery file, read and checked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Greenery {
    /// By biome key. One that is not here has no grass.
    pub biomes: BTreeMap<String, Grass>,
    /// By overlay key, in place of the biome's. One that is not here has none.
    pub overlays: BTreeMap<String, Grass>,
}

impl Greenery {
    /// The biomes and overlays named that `table` does not have.
    pub fn biome_problems(&self, table: &BiomeTable) -> Vec<String> {
        let biomes = (self.biomes.keys())
            .filter(|key| table.find(key).is_none())
            .map(|key| format!("no biome is called {key:?}"));
        let overlays = (self.overlays.keys())
            .filter(|key| table.find_overlay(key).is_none())
            .map(|key| format!("no overlay is called {key:?}"));
        biomes.chain(overlays).collect()
    }
}

/// What is wrong with a greenery file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GreeneryError {
    Parse(String),
    Format(u32),
    Blades(String),
    Height(String),
    Cover(String),
    NoColours(String),
}

impl fmt::Display for GreeneryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GreeneryError::Parse(e) => write!(f, "{e}"),
            GreeneryError::Format(n) => {
                write!(f, "format {n}, but this reads format {GREENERY_FORMAT}")
            }
            GreeneryError::Blades(key) => {
                write!(f, "{key}.blades must be from 1 to {MOST_BLADES}")
            }
            GreeneryError::Height(key) => write!(
                f,
                "{key}.height_cm must go from 1 or more up to {TALLEST_BLADE_CM} or less"
            ),
            GreeneryError::Cover(key) => write!(f, "{key}.cover must be from 1 to 100"),
            GreeneryError::NoColours(key) => write!(f, "{key}.colours is empty"),
        }
    }
}

impl std::error::Error for GreeneryError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    format: u32,
    biomes: BTreeMap<String, Grass>,
    overlays: BTreeMap<String, Grass>,
}

/// Reads and checks the text of a greenery file.
pub fn parse_greenery(text: &str) -> Result<Greenery, GreeneryError> {
    let raw: RawFile = ron::from_str(text).map_err(|e| GreeneryError::Parse(e.to_string()))?;
    if raw.format != GREENERY_FORMAT {
        return Err(GreeneryError::Format(raw.format));
    }
    for (key, grass) in raw.biomes.iter().chain(&raw.overlays) {
        let (low, high) = grass.height_cm;
        if !(1..=MOST_BLADES).contains(&grass.blades) {
            return Err(GreeneryError::Blades(key.clone()));
        }
        if low == 0 || low > high || high > TALLEST_BLADE_CM {
            return Err(GreeneryError::Height(key.clone()));
        }
        if !(1..=100).contains(&grass.cover) {
            return Err(GreeneryError::Cover(key.clone()));
        }
        if grass.colours.is_empty() {
            return Err(GreeneryError::NoColours(key.clone()));
        }
    }
    Ok(Greenery {
        biomes: raw.biomes,
        overlays: raw.overlays,
    })
}
