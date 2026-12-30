//! The models file, `data/render/models.ron`: the models made in Blender
//! that the 3D view can draw, what each is and how it is placed.
//! Only the view reads it; the rules never do.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use serde::Deserialize;

/// The models file, in `data/`.
pub const MODELS_FILE: &str = "render/models.ron";

/// The folder the models are in, in `assets/`.
pub const MODELS_DIR: &str = "models";

/// The version of the format this reads.
pub const MODELS_FORMAT: u32 = 1;

/// What a model is, which is also where its middle point is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum ModelKind {
    /// Held in a hand: its middle point is the middle of the grip.
    HeldItem,
    /// Stands on the ground, which its middle point is on.
    Prop,
    /// Stands on the ground, which its middle point is on.
    Building,
}

/// One model.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelEntry {
    pub kind: ModelKind,
    /// How far up it is moved from where it is placed, in metres.
    #[serde(default)]
    pub lift: f32,
    /// How far it is turned about its x, y (up) and z, in degrees.
    #[serde(default)]
    pub turn: (f32, f32, f32),
}

/// The models file, read and checked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Models(BTreeMap<String, ModelEntry>);

impl Models {
    pub fn get(&self, key: &str) -> Option<&ModelEntry> {
        self.0.get(key)
    }

    /// Every model and its key, in the order of their keys.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &ModelEntry)> {
        self.0.iter().map(|(key, entry)| (key.as_str(), entry))
    }

    /// The path of `key`'s file in `assets/`.
    pub fn asset_path(key: &str) -> String {
        format!("{MODELS_DIR}/{key}.glb")
    }

    /// The listed models with no file in `assets`, and the files there that
    /// no line lists.
    pub fn asset_problems(&self, assets: &Path) -> Vec<String> {
        let mut problems: Vec<String> = (self.0.keys())
            .map(|key| Models::asset_path(key))
            .filter(|path| !assets.join(path).is_file())
            .map(|path| format!("there is no {path}"))
            .collect();
        let files = std::fs::read_dir(assets.join(MODELS_DIR));
        let mut unlisted: Vec<String> = (files.into_iter().flatten().flatten())
            .map(|file| file.path())
            .filter(|path| path.extension().is_some_and(|end| end == "glb"))
            .filter_map(|path| Some(path.file_stem()?.to_str()?.to_string()))
            .filter(|key| !self.0.contains_key(key))
            .map(|key| format!("{} is not listed", Models::asset_path(&key)))
            .collect();
        unlisted.sort();
        problems.extend(unlisted);
        problems
    }
}

/// What is wrong with a models file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelsError {
    Parse(String),
    Format(u32),
    /// A key that is not a plain file name.
    Key(String),
    /// A lift or a turn that is not a number.
    Placing(String),
}

impl fmt::Display for ModelsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ModelsError::Parse(e) => write!(f, "{e}"),
            ModelsError::Format(n) => {
                write!(f, "format {n}, but this reads format {MODELS_FORMAT}")
            }
            ModelsError::Key(key) => write!(
                f,
                "{key:?} must be small letters, numbers and underscores, as its file is"
            ),
            ModelsError::Placing(key) => write!(f, "{key}: its lift and turn must be numbers"),
        }
    }
}

impl std::error::Error for ModelsError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    format: u32,
    models: BTreeMap<String, ModelEntry>,
}

/// Reads and checks the text of a models file.
pub fn parse_models(text: &str) -> Result<Models, ModelsError> {
    let raw: RawFile = ron::from_str(text).map_err(|e| ModelsError::Parse(e.to_string()))?;
    if raw.format != MODELS_FORMAT {
        return Err(ModelsError::Format(raw.format));
    }
    for (key, entry) in &raw.models {
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
        if key.is_empty() || !key.chars().all(plain) {
            return Err(ModelsError::Key(key.clone()));
        }
        let (x, y, z) = entry.turn;
        if ![entry.lift, x, y, z].iter().all(|n| n.is_finite()) {
            return Err(ModelsError::Placing(key.clone()));
        }
    }
    Ok(Models(raw.models))
}
