//! The terrain texture mapping file, `data/render/terrain_textures.ron`:
//! which 128×128 stylized texture each biome, overlay and fixed surface is
//! drawn with in the 3D view. Only the view reads it; the rules never do.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use serde::Deserialize;

use crate::maps::BiomeTable;
use crate::materials::SurfaceKind;

/// The terrain textures file, in `data/`.
pub const TERRAIN_TEXTURES_FILE: &str = "render/terrain_textures.ron";

/// The version of the format this reads.
pub const TERRAIN_TEXTURES_FORMAT: u32 = 1;

/// Expected width and height (in pixels) of every terrain texture PNG.
pub const TERRAIN_TEXTURE_SIDE: u32 = 128;

/// Default tuning values for terrain textures.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureDefaults {
    /// Default metres covered by one 128×128 tile.
    pub tile_size_m: f32,
    /// Subtle world-space macro variation strength (0 to 1).
    pub macro_strength: f32,
}

/// Per-slug texture settings in `terrain_textures.ron`.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureSpec {
    /// Metres covered by one 128×128 tile; falls back to `defaults.tile_size_m` when omitted.
    #[serde(default)]
    pub tile_size_m: Option<f32>,
}

/// The terrain texture mapping, read and checked.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainTextures {
    pub defaults: TextureDefaults,
    /// Texture slugs in deterministic sorted order (index = GPU texture-array layer).
    pub slugs: Vec<String>,
    /// Per-slug tile size in metres, aligned with `slugs`.
    pub tile_sizes_m: Vec<f32>,
    /// Biome key -> layer index into `slugs`.
    pub biomes: BTreeMap<String, usize>,
    /// Biome key -> slope layer index into `slugs` (for steeper terrain faces).
    pub biome_slopes: BTreeMap<String, usize>,
    /// Biome key -> the palette colour (`#RRGGBB`) its ground is seen in from
    /// afar, for a biome whose colour on the biome map is not its ground's.
    pub biome_grounds: BTreeMap<String, String>,
    /// Overlay key -> layer index into `slugs`.
    pub overlays: BTreeMap<String, usize>,
    /// Fixed surface kind -> layer index into `slugs`.
    pub surfaces: BTreeMap<SurfaceKind, usize>,
}

impl TerrainTextures {
    /// The layer index for `slug`, if registered.
    pub fn layer_of(&self, slug: &str) -> Option<usize> {
        self.slugs.binary_search_by(|s| s.as_str().cmp(slug)).ok()
    }

    /// Checks every key against `table` (biomes and overlays).
    pub fn biome_problems(&self, table: &BiomeTable) -> Vec<String> {
        let mut problems = Vec::new();
        for key in self.biomes.keys() {
            if !table.biomes.iter().any(|b| b.key == *key) {
                problems.push(format!("biomes: no biome is called {key:?}"));
            }
        }
        for key in self.biome_slopes.keys() {
            if !table.biomes.iter().any(|b| b.key == *key) {
                problems.push(format!("biome_slopes: no biome is called {key:?}"));
            }
        }
        for key in self.biome_grounds.keys() {
            if !table.biomes.iter().any(|b| b.key == *key) {
                problems.push(format!("biome_grounds: no biome is called {key:?}"));
            }
        }
        for key in self.overlays.keys() {
            if !table.overlays.iter().any(|o| o.key == *key) {
                problems.push(format!("overlays: no overlay is called {key:?}"));
            }
        }
        problems
    }

    /// Checks that every slug in `textures` has its folder and its 128×128
    /// albedo, normal, and roughness PNGs under `textures_dir`.
    pub fn asset_problems(&self, textures_dir: &Path) -> Vec<String> {
        let mut problems = Vec::new();
        for slug in &self.slugs {
            let folder = textures_dir.join(slug);
            if !folder.is_dir() {
                problems.push(format!(
                    "textures.{slug}: missing folder {}",
                    folder.display()
                ));
                continue;
            }
            for suffix in ["albedo_128.png", "normal_gl_128.png", "roughness_128.png"] {
                let file = folder.join(format!("{slug}_{suffix}"));
                match check_png_dimensions(&file, TERRAIN_TEXTURE_SIDE, TERRAIN_TEXTURE_SIDE) {
                    Ok(()) => {}
                    Err(msg) => problems.push(format!("textures.{slug}: {msg}")),
                }
            }
        }
        problems
    }
}

fn check_png_dimensions(path: &Path, expected_w: u32, expected_h: u32) -> Result<(), String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let decoder = png::Decoder::new(BufReader::new(file));
    let reader = decoder
        .read_info()
        .map_err(|e| format!("{}: invalid PNG: {e}", path.display()))?;
    let info = reader.info();
    if info.width != expected_w || info.height != expected_h {
        return Err(format!(
            "{}: expected {}x{}, found {}x{}",
            path.display(),
            expected_w,
            expected_h,
            info.width,
            info.height
        ));
    }
    Ok(())
}

/// What is wrong with a terrain textures file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerrainTexturesError {
    Parse(String),
    Format(u32),
    InvalidDefaultTileSize,
    InvalidMacroStrength,
    InvalidTileSize(String),
    EmptySlug,
    /// A biome's ground colour that is not `#RRGGBB`.
    InvalidColour(String),
    UnknownSurface(String),
    UnknownSlug {
        section: &'static str,
        key: String,
        slug: String,
    },
}

impl fmt::Display for TerrainTexturesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TerrainTexturesError::Parse(e) => write!(f, "{e}"),
            TerrainTexturesError::Format(n) => write!(
                f,
                "format {n}, but this reads format {TERRAIN_TEXTURES_FORMAT}"
            ),
            TerrainTexturesError::InvalidDefaultTileSize => {
                write!(f, "defaults.tile_size_m must be finite and greater than 0")
            }
            TerrainTexturesError::InvalidMacroStrength => {
                write!(f, "defaults.macro_strength must be from 0 to 1")
            }
            TerrainTexturesError::InvalidTileSize(slug) => {
                write!(
                    f,
                    "textures.{slug}.tile_size_m must be finite and greater than 0"
                )
            }
            TerrainTexturesError::EmptySlug => write!(f, "texture slug must not be empty"),
            TerrainTexturesError::InvalidColour(key) => {
                write!(f, "biome_grounds.{key} must be a colour such as #4F681E")
            }
            TerrainTexturesError::UnknownSurface(name) => {
                write!(f, "surfaces: no surface is called {name:?}")
            }
            TerrainTexturesError::UnknownSlug { section, key, slug } => {
                write!(f, "{section}.{key}: unknown texture slug {slug:?}")
            }
        }
    }
}

impl std::error::Error for TerrainTexturesError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    format: u32,
    defaults: TextureDefaults,
    textures: BTreeMap<String, TextureSpec>,
    #[serde(default)]
    biomes: BTreeMap<String, String>,
    #[serde(default)]
    biome_slopes: BTreeMap<String, String>,
    #[serde(default)]
    biome_grounds: BTreeMap<String, String>,
    #[serde(default)]
    overlays: BTreeMap<String, String>,
    #[serde(default)]
    surfaces: BTreeMap<String, String>,
}

/// Reads and checks the text of a terrain textures file.
pub fn parse_terrain_textures(text: &str) -> Result<TerrainTextures, TerrainTexturesError> {
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    let raw: RawFile = options
        .from_str(text)
        .map_err(|e| TerrainTexturesError::Parse(e.to_string()))?;
    if raw.format != TERRAIN_TEXTURES_FORMAT {
        return Err(TerrainTexturesError::Format(raw.format));
    }
    if !(raw.defaults.tile_size_m.is_finite() && raw.defaults.tile_size_m > 0.0) {
        return Err(TerrainTexturesError::InvalidDefaultTileSize);
    }
    if !(0.0..=1.0).contains(&raw.defaults.macro_strength) {
        return Err(TerrainTexturesError::InvalidMacroStrength);
    }

    let mut slugs = Vec::with_capacity(raw.textures.len());
    let mut tile_sizes_m = Vec::with_capacity(raw.textures.len());
    let mut slug_index: BTreeMap<String, usize> = BTreeMap::new();
    for (slug, spec) in raw.textures {
        if slug.is_empty() {
            return Err(TerrainTexturesError::EmptySlug);
        }
        let tile_size = spec.tile_size_m.unwrap_or(raw.defaults.tile_size_m);
        if !(tile_size.is_finite() && tile_size > 0.0) {
            return Err(TerrainTexturesError::InvalidTileSize(slug));
        }
        let index = slugs.len();
        slug_index.insert(slug.clone(), index);
        slugs.push(slug);
        tile_sizes_m.push(tile_size);
    }

    let resolve = |section: &'static str, key: &str, slug: &str| {
        slug_index
            .get(slug)
            .copied()
            .ok_or_else(|| TerrainTexturesError::UnknownSlug {
                section,
                key: key.to_string(),
                slug: slug.to_string(),
            })
    };

    let mut biomes = BTreeMap::new();
    for (key, slug) in raw.biomes {
        let layer = resolve("biomes", &key, &slug)?;
        biomes.insert(key, layer);
    }

    let mut biome_slopes = BTreeMap::new();
    for (key, slug) in raw.biome_slopes {
        let layer = resolve("biome_slopes", &key, &slug)?;
        biome_slopes.insert(key, layer);
    }

    for (key, colour) in &raw.biome_grounds {
        let digits = colour.strip_prefix('#').unwrap_or_default();
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(TerrainTexturesError::InvalidColour(key.clone()));
        }
    }

    let mut overlays = BTreeMap::new();
    for (key, slug) in raw.overlays {
        let layer = resolve("overlays", &key, &slug)?;
        overlays.insert(key, layer);
    }

    let mut surfaces = BTreeMap::new();
    for (name, slug) in raw.surfaces {
        let kind = SurfaceKind::ALL
            .into_iter()
            .find(|kind| kind.name() == name)
            .ok_or_else(|| TerrainTexturesError::UnknownSurface(name.clone()))?;
        let layer = resolve("surfaces", &name, &slug)?;
        surfaces.insert(kind, layer);
    }

    Ok(TerrainTextures {
        defaults: raw.defaults,
        slugs,
        tile_sizes_m,
        biomes,
        biome_slopes,
        biome_grounds: raw.biome_grounds,
        overlays,
        surfaces,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn repo_data() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
    }

    fn repo_textures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/textures")
    }

    #[test]
    fn the_real_terrain_textures_file_parses_and_matches_biome_table_and_assets() {
        let text = std::fs::read_to_string(repo_data().join(TERRAIN_TEXTURES_FILE)).unwrap();
        let textures = parse_terrain_textures(&text).unwrap();
        assert_eq!(textures.slugs.len(), 37);
        assert_eq!(textures.biomes.len(), 13);
        assert_eq!(textures.overlays.len(), 2);

        let table_text =
            std::fs::read_to_string(repo_data().join("world/maps/biome_table.ron")).unwrap();
        let table = BiomeTable::from_text(&table_text).unwrap();
        assert!(
            textures.biome_problems(&table).is_empty(),
            "{:?}",
            textures.biome_problems(&table)
        );
        assert!(
            textures.asset_problems(&repo_textures()).is_empty(),
            "{:?}",
            textures.asset_problems(&repo_textures())
        );

        // Verify the 5 gap textures and Iyve's swaps are mapped as specified.
        let slug_of = |layer: usize| textures.slugs[layer].as_str();
        assert_eq!(
            slug_of(textures.biomes["ptormyk_valley"]),
            "grass_meadow_004"
        );
        assert_eq!(
            slug_of(textures.biomes["aphlora_lowlands"]),
            "grass_meadow_004"
        );
        assert_eq!(slug_of(textures.biomes["yhlmahn"]), "gray_rocks");
        assert_eq!(slug_of(textures.biomes["vin_vonelhyl"]), "snow_02");
        assert_eq!(
            slug_of(textures.biome_slopes["vin_vonelhyl"]),
            "snow_rock_012"
        );
        assert_eq!(slug_of(textures.biomes["yhlgrym_valley"]), "valley_meadow");
        assert_eq!(slug_of(textures.biomes["yhlvyn_gorge"]), "mossy_pebbles");
        assert_eq!(slug_of(textures.biomes["upper_shentz"]), "sage_flats");
        assert_eq!(slug_of(textures.biomes["kamlor"]), "dark_rock_02");
        assert!(textures.layer_of("bronze_hammered_008").is_some());
        assert!(textures.layer_of("rock_embedded_floor").is_some());
    }

    #[test]
    fn invalid_terrain_textures_files_are_refused() {
        let valid = r#"(
            format: 1,
            defaults: (tile_size_m: 3.0, macro_strength: 0.08),
            textures: { "withered_grass": (tile_size_m: 3.0) },
            biomes: { "shentzlia": "withered_grass" },
            overlays: {},
            surfaces: { "cliff": "withered_grass" },
        )"#;
        assert!(parse_terrain_textures(valid).is_ok());

        // Bad format
        assert!(matches!(
            parse_terrain_textures(&valid.replace("format: 1", "format: 2")),
            Err(TerrainTexturesError::Format(2))
        ));
        // Non-positive tile size
        assert!(matches!(
            parse_terrain_textures(
                &valid
                    .replace("tile_size_m: 3.0 )", "tile_size_m: 0.0 )")
                    .replace(
                        "textures: { \"withered_grass\": (tile_size_m: 3.0) }",
                        "textures: { \"withered_grass\": (tile_size_m: 0.0) }"
                    )
            ),
            Err(TerrainTexturesError::InvalidTileSize(_))
        ));
        // Out-of-range macro strength
        assert!(matches!(
            parse_terrain_textures(&valid.replace("macro_strength: 0.08", "macro_strength: 1.5")),
            Err(TerrainTexturesError::InvalidMacroStrength)
        ));
        // Unknown slug
        assert!(matches!(
            parse_terrain_textures(&valid.replace(
                "\"shentzlia\": \"withered_grass\"",
                "\"shentzlia\": \"no_such_slug\""
            )),
            Err(TerrainTexturesError::UnknownSlug {
                section: "biomes",
                ..
            })
        ));
        // Unknown surface
        assert!(matches!(
            parse_terrain_textures(&valid.replace("\"cliff\":", "\"lava\":")),
            Err(TerrainTexturesError::UnknownSurface(_))
        ));
    }
}
