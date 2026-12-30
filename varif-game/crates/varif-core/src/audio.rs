//! The audio file, `data/render/audio.ron`: tracks, buses, and which music
//! plays when. Only the view reads it. The rules never do.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path};

use serde::Deserialize;

use crate::maps::BiomeTable;

/// The audio file, in `data/`.
pub const AUDIO_FILE: &str = "render/audio.ron";

/// The version of the format this reads.
pub const AUDIO_FORMAT: u32 = 1;

/// The loudest a track may be mixed. PLACEHOLDER.
pub const MAX_GAIN: f32 = 2.0;

/// The situations [`AudioConfig::modes`] may give music to, besides the keys
/// of the biomes. `audio.ron` says what each means.
pub const MUSIC_SITUATIONS: [&str; 13] = [
    "Title",
    "TitleAct2",
    "TitleAct3",
    "Editor",
    "Closing",
    "Fight",
    "Place",
    "Mourning",
    "Leaguestone",
    "Snow",
    "ClearNight",
    "Camp",
    "Strategic",
];

/// Which logical bus a track plays on. Master is the mix of all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
pub enum AudioBus {
    Music,
    Ambience,
    Sfx,
}

/// One track in the file.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioTrack {
    /// Path under `assets/`.
    pub path: String,
    pub bus: AudioBus,
    pub looping: bool,
    pub gain: f32,
}

/// The audio file, read and checked.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioConfig {
    pub format: u32,
    pub crossfade_secs: f32,
    /// How long a new situation must last before its music starts.
    pub settle_secs: f32,
    pub tracks: BTreeMap<String, AudioTrack>,
    /// One of [`MUSIC_SITUATIONS`] or a biome's key to a track key, or
    /// `None` for no music of its own.
    pub modes: BTreeMap<String, Option<String>>,
}

impl AudioConfig {
    /// The track `mode` plays, if it names one that is in [`Self::tracks`].
    pub fn track_for_mode(&self, mode: &str) -> Option<&str> {
        self.modes.get(mode).and_then(|track| track.as_deref())
    }

    /// The track of the first of `situations` that has one.
    pub fn first_track(&self, situations: &[&str]) -> Option<&str> {
        situations
            .iter()
            .find_map(|&name| self.track_for_mode(name))
    }

    /// The track called `key`.
    pub fn track(&self, key: &str) -> Option<&AudioTrack> {
        self.tracks.get(key)
    }
}

/// What is wrong with an audio file.
#[derive(Clone, Debug, PartialEq)]
pub enum AudioError {
    Parse(String),
    Format(u32),
    Crossfade(f32),
    Settle(f32),
    Gain { track: String, gain: f32 },
    Path { track: String, path: String },
    UnknownTrack { mode: String, track: String },
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AudioError::Parse(e) => write!(f, "{e}"),
            AudioError::Format(n) => {
                write!(f, "format {n}, but this reads format {AUDIO_FORMAT}")
            }
            AudioError::Crossfade(secs) => {
                write!(f, "crossfade_secs {secs} must be 0 or more")
            }
            AudioError::Settle(secs) => {
                write!(f, "settle_secs {secs} must be 0 or more")
            }
            AudioError::Gain { track, gain } => {
                write!(f, "{track}.gain {gain} must be from 0 to {MAX_GAIN}")
            }
            AudioError::Path { track, path } => {
                write!(f, "{track}.path {path:?} must be a file under assets/")
            }
            AudioError::UnknownTrack { mode, track } => {
                write!(f, "mode {mode:?} names unknown track {track:?}")
            }
        }
    }
}

impl std::error::Error for AudioError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    format: u32,
    crossfade_secs: f32,
    settle_secs: f32,
    tracks: BTreeMap<String, AudioTrack>,
    modes: BTreeMap<String, Option<String>>,
}

/// Reads and checks the text of an audio file.
pub fn parse_audio(text: &str) -> Result<AudioConfig, AudioError> {
    let raw: RawFile = ron::from_str(text).map_err(|e| AudioError::Parse(e.to_string()))?;
    if raw.format != AUDIO_FORMAT {
        return Err(AudioError::Format(raw.format));
    }
    if !raw.crossfade_secs.is_finite() || raw.crossfade_secs < 0.0 {
        return Err(AudioError::Crossfade(raw.crossfade_secs));
    }
    if !raw.settle_secs.is_finite() || raw.settle_secs < 0.0 {
        return Err(AudioError::Settle(raw.settle_secs));
    }
    for (key, track) in &raw.tracks {
        if !track.gain.is_finite() || !(0.0..=MAX_GAIN).contains(&track.gain) {
            return Err(AudioError::Gain {
                track: key.clone(),
                gain: track.gain,
            });
        }
        if !asset_path_ok(&track.path) {
            return Err(AudioError::Path {
                track: key.clone(),
                path: track.path.clone(),
            });
        }
    }
    for (mode, track) in &raw.modes {
        if let Some(track) = track {
            if !raw.tracks.contains_key(track) {
                return Err(AudioError::UnknownTrack {
                    mode: mode.clone(),
                    track: track.clone(),
                });
            }
        }
    }
    Ok(AudioConfig {
        format: raw.format,
        crossfade_secs: raw.crossfade_secs,
        settle_secs: raw.settle_secs,
        tracks: raw.tracks,
        modes: raw.modes,
    })
}

/// Each track whose file is missing under `assets_dir`.
pub fn audio_asset_problems(config: &AudioConfig, assets_dir: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    for (key, track) in &config.tracks {
        let path = assets_dir.join(&track.path);
        if !path.is_file() {
            problems.push(format!(
                "{key}.path {:?} is not a file under assets/",
                track.path
            ));
        }
    }
    problems
}

/// Each name in `modes` that is no situation and no biome of `table`, so its
/// music would never play.
pub fn audio_situation_problems(config: &AudioConfig, table: &BiomeTable) -> Vec<String> {
    config
        .modes
        .keys()
        .filter(|name| !MUSIC_SITUATIONS.contains(&name.as_str()))
        .filter(|name| !table.biomes.iter().any(|biome| biome.key == **name))
        .map(|name| format!("modes names {name:?}, which is no situation and no biome"))
        .collect()
}

/// A relative path with no `..`, so it stays under `assets/`.
fn asset_path_ok(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let path = Path::new(path);
    if path.is_absolute() {
        return false;
    }
    path.components().all(|part| match part {
        Component::Normal(_) | Component::CurDir => true,
        Component::ParentDir | Component::RootDir | Component::Prefix(_) => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = include_str!("../../../data/render/audio.ron");

    fn error(from: &str, to: &str) -> AudioError {
        assert!(FILE.contains(from), "{from}");
        parse_audio(&FILE.replacen(from, to, 1)).unwrap_err()
    }

    #[test]
    fn only_situations_and_biomes_may_have_music() {
        let table = include_str!("../../../data/world/maps/biome_table.ron");
        let table = BiomeTable::from_text(table).unwrap();
        let audio = parse_audio(FILE).unwrap();
        assert!(audio_situation_problems(&audio, &table).is_empty());
        let audio = parse_audio(&FILE.replacen("\"Snow\": Some", "\"Snwo\": Some", 1)).unwrap();
        assert_eq!(
            audio_situation_problems(&audio, &table),
            ["modes names \"Snwo\", which is no situation and no biome"]
        );
    }

    #[test]
    fn the_audio_file_wires_the_title_to_the_main_theme() {
        let audio = parse_audio(FILE).unwrap();
        assert_eq!(audio.format, AUDIO_FORMAT);
        assert_eq!(audio.crossfade_secs, 1.5);
        let theme = audio.track("main_theme").unwrap();
        assert_eq!(theme.path, "audio/music/main_theme.ogg");
        assert_eq!(theme.bus, AudioBus::Music);
        assert!(theme.looping);
        assert_eq!(theme.gain, 1.0);
        assert_eq!(audio.track_for_mode("Title"), Some("main_theme"));
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        assert!(
            audio_asset_problems(&audio, &assets).is_empty(),
            "{:?}",
            audio_asset_problems(&audio, &assets)
        );
    }

    #[test]
    fn a_broken_audio_file_is_refused_and_says_why() {
        assert_eq!(
            error("format: 1", "format: 2").to_string(),
            "format 2, but this reads format 1"
        );
        assert_eq!(
            error("gain: 1.0", "gain: 2.5").to_string(),
            "main_theme.gain 2.5 must be from 0 to 2"
        );
        assert_eq!(
            error("Some(\"main_theme\")", "Some(\"missing\")").to_string(),
            "mode \"Title\" names unknown track \"missing\""
        );
        assert!(parse_audio(&FILE.replacen("format: 1,", "format: 1, extra: 1,", 1)).is_err());
        assert_eq!(
            error(
                "path: \"audio/music/main_theme.ogg\"",
                "path: \"../secret.ogg\""
            )
            .to_string(),
            "main_theme.path \"../secret.ogg\" must be a file under assets/"
        );
    }
}
