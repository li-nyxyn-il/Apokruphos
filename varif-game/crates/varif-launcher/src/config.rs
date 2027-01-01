//! Persistent launcher settings, stored in `launcher.ron` in the workspace
//! folder (beside `settings.ron`).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The default filename for launcher settings.
pub const SETTINGS_FILE: &str = "launcher.ron";

/// Which Cargo profile the launcher uses when building/running tools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildProfile {
    #[default]
    Debug,
    Release,
}

impl BuildProfile {
    pub const fn label(self) -> &'static str {
        match self {
            BuildProfile::Debug => "Debug",
            BuildProfile::Release => "Release",
        }
    }

    pub const fn target_dir_name(self) -> &'static str {
        match self {
            BuildProfile::Debug => "debug",
            BuildProfile::Release => "release",
        }
    }
}

/// Which renderer view `varif-bevy` launches with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameView {
    /// Pixel Vista 3D view (`--view 3d`).
    #[default]
    ThreeD,
    /// Legacy 2D isometric/strategic view (`--view 2d`).
    TwoD,
}

impl GameView {
    pub const fn label(self) -> &'static str {
        match self {
            GameView::ThreeD => "3D (Pixel Vista)",
            GameView::TwoD => "2D (Legacy)",
        }
    }

    pub const fn cli_arg(self) -> &'static str {
        match self {
            GameView::ThreeD => "3d",
            GameView::TwoD => "2d",
        }
    }
}

/// Launcher options kept between sessions. Missing fields in older files fall
/// back to their defaults.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherSettings {
    pub profile: BuildProfile,
    pub game_view: GameView,
    /// Data root folder (default `"data"`). Passing `"data/world"` also works.
    pub data_dir: String,
    /// Default place key for `gen-npcs`.
    pub gen_npcs_place: String,
    /// Default count for `gen-npcs`.
    pub gen_npcs_count: u32,
    /// Whether `road-shapes` passes `--dry-run`.
    pub road_shapes_dry_run: bool,
    /// Number of fights per archetype for `sim-fights`.
    pub sim_fights_count: u32,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            profile: BuildProfile::Debug,
            game_view: GameView::ThreeD,
            data_dir: "data".to_string(),
            gen_npcs_place: "yhlgrym".to_string(),
            gen_npcs_count: 6,
            road_shapes_dry_run: true,
            sim_fights_count: 200,
        }
    }
}

impl LauncherSettings {
    /// Loads settings from `path`, falling back to defaults if the file does
    /// not exist or cannot be parsed.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        ron::from_str(&text).unwrap_or_default()
    }

    /// Saves settings atomically via a `.ron.part` file beside `path`.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| format!("Could not format launcher settings: {e}"))?;
        let part = path.with_extension("ron.part");
        fs::write(&part, text).map_err(|e| format!("Could not write {}: {e}", part.display()))?;
        fs::rename(&part, path).map_err(|e| format!("Could not save {}: {e}", path.display()))
    }

    /// Data folder path for tools that expect the root data directory
    /// (`check-data`, `town-ground`, `road-shapes --data`).
    ///
    /// If the user typed `"data/world"`, trims the trailing `world` component.
    pub fn data_root(&self) -> PathBuf {
        let trimmed = self.data_dir.trim();
        let raw = if trimmed.is_empty() { "data" } else { trimmed };
        let path = PathBuf::from(raw);
        if path.file_name().is_some_and(|name| name == "world") {
            path.parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(Path::to_path_buf)
                .unwrap_or(path)
        } else {
            path
        }
    }

    /// World data path for `varif-bevy` and interactive `varif-cli`
    /// (`data/world` by default, or the path itself if it already points to a
    /// `world` folder or `.ron` file).
    pub fn world_path(&self) -> PathBuf {
        let trimmed = self.data_dir.trim();
        let raw = if trimmed.is_empty() { "data" } else { trimmed };
        let path = PathBuf::from(raw);
        let is_world_or_file = path.file_name().is_some_and(|name| name == "world")
            || path.extension().is_some_and(|ext| ext == "ron");
        if is_world_or_file {
            path
        } else {
            path.join("world")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_and_world_paths_normalize_consistently() {
        let cases = [
            ("default data", "data", "data", "data/world"),
            ("blank falls back", "   ", "data", "data/world"),
            ("world subdir", "data/world", "data", "data/world"),
            ("custom folder", "custom/dir", "custom/dir", "custom/dir/world"),
            ("direct ron file", "mods/test.ron", "mods/test.ron", "mods/test.ron"),
        ];
        for (name, input, expected_root, expected_world) in cases {
            let settings = LauncherSettings {
                data_dir: input.to_string(),
                ..Default::default()
            };
            assert_eq!(settings.data_root(), PathBuf::from(expected_root), "{name}");
            assert_eq!(
                settings.world_path(),
                PathBuf::from(expected_world),
                "{name}"
            );
        }
    }

    #[test]
    fn settings_round_trip_and_broken_file_falls_back() {
        let dir = std::env::temp_dir().join(format!("varif-launcher-cfg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(SETTINGS_FILE);

        assert_eq!(LauncherSettings::load(&path), LauncherSettings::default());

        let custom = LauncherSettings {
            profile: BuildProfile::Release,
            game_view: GameView::TwoD,
            data_dir: "custom_data".to_string(),
            gen_npcs_place: "sthepenhall".to_string(),
            gen_npcs_count: 12,
            road_shapes_dry_run: false,
            sim_fights_count: 500,
        };
        custom.save(&path).unwrap();
        assert_eq!(LauncherSettings::load(&path), custom);

        fs::write(&path, "not valid ron {{{").unwrap();
        assert_eq!(LauncherSettings::load(&path), LauncherSettings::default());

        let _ = fs::remove_dir_all(&dir);
    }
}
