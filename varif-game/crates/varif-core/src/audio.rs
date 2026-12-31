//! The audio file, `data/render/audio.ron`: tracks, buses, and which music
//! plays when. Only the view reads it. The rules never do.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Component, Path};

use serde::Deserialize;

use crate::maps::BiomeTable;
use crate::rng::{derive, mix};

/// The audio file, in `data/`.
pub const AUDIO_FILE: &str = "render/audio.ron";

/// The version of the format this reads.
pub const AUDIO_FORMAT: u32 = 1;

/// The loudest a track may be mixed. PLACEHOLDER.
pub const MAX_GAIN: f32 = 2.0;

/// The domain of ambient music picks. Kept apart so a change of song never
/// moves a fight or an encounter.
pub const DOMAIN_MUSIC: u64 = 0x4D55_5349_4300_0001;

/// Default weight of an ambient song tagged for the current region.
pub const DEFAULT_IN_REGION_WEIGHT: u32 = 4;
/// Default weight of an ambient song not tagged for the current region.
pub const DEFAULT_OUT_OF_REGION_WEIGHT: u32 = 1;
/// Default multiplier when an ambient song is tagged for a current situation.
pub const DEFAULT_IN_SITUATION_WEIGHT: u32 = 4;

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

/// Situations whose `modes` entry is exclusive: the named track, or silence.
pub const DEDICATED_SITUATIONS: [&str; 8] = [
    "Title",
    "TitleAct2",
    "TitleAct3",
    "Editor",
    "Closing",
    "Fight",
    "Place",
    "Mourning",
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

/// One ambient song: where it belongs, if anywhere.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmbientTrack {
    /// Biome keys from `world/maps/biome_table.ron`. The Aphlian country is
    /// `aphlora_lowlands`.
    #[serde(default)]
    pub biomes: Vec<String>,
    /// Situation or biome keys this song is tagged for.
    #[serde(default)]
    pub situations: Vec<String>,
}

fn default_in_region_weight() -> u32 {
    DEFAULT_IN_REGION_WEIGHT
}
fn default_out_of_region_weight() -> u32 {
    DEFAULT_OUT_OF_REGION_WEIGHT
}
fn default_in_situation_weight() -> u32 {
    DEFAULT_IN_SITUATION_WEIGHT
}

/// The ambient pool and its weights.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmbientPool {
    #[serde(default = "default_in_region_weight")]
    pub in_region_weight: u32,
    #[serde(default = "default_out_of_region_weight")]
    pub out_of_region_weight: u32,
    #[serde(default = "default_in_situation_weight")]
    pub in_situation_weight: u32,
    #[serde(default)]
    pub tracks: BTreeMap<String, AmbientTrack>,
}

impl Default for AmbientPool {
    fn default() -> Self {
        AmbientPool {
            in_region_weight: DEFAULT_IN_REGION_WEIGHT,
            out_of_region_weight: DEFAULT_OUT_OF_REGION_WEIGHT,
            in_situation_weight: DEFAULT_IN_SITUATION_WEIGHT,
            tracks: BTreeMap::new(),
        }
    }
}

/// A one-shot piece the first time the party stands in a place.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArrivalCue {
    pub place: String,
    pub track: String,
    /// Flag kept in the save once the cue has played.
    pub flag: String,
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
    pub ambient: AmbientPool,
    pub cues: BTreeMap<String, ArrivalCue>,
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

    /// Exclusive music for the first dedicated situation that holds, if any.
    pub fn dedicated_track(&self, situations: &[&str]) -> Option<Option<&str>> {
        situations.iter().find_map(|&name| {
            DEDICATED_SITUATIONS
                .contains(&name)
                .then(|| self.track_for_mode(name))
        })
    }

    /// Weight of `key` on `biome` under `situations`. Always at least 1 when
    /// the song is in the pool, so every ambient track stays eligible.
    pub fn ambient_weight(&self, key: &str, biome: Option<&str>, situations: &[&str]) -> u32 {
        let Some(tag) = self.ambient.tracks.get(key) else {
            return 0;
        };
        let in_region = biome.is_some_and(|here| tag.biomes.iter().any(|name| name == here));
        let mut weight = if in_region {
            self.ambient.in_region_weight
        } else {
            self.ambient.out_of_region_weight
        };
        if tag
            .situations
            .iter()
            .any(|name| situations.iter().any(|now| now == name))
        {
            weight = weight.saturating_mul(self.ambient.in_situation_weight.max(1));
        }
        weight.max(1)
    }

    /// Picks an ambient song. The same seed, place and pick number always
    /// give the same song. `last` is skipped when another song is eligible.
    pub fn pick_ambient(
        &self,
        biome: Option<&str>,
        situations: &[&str],
        last: Option<&str>,
        seed: u64,
        pick: u64,
    ) -> Option<&str> {
        let mut choices: Vec<(&str, u32)> = self
            .ambient
            .tracks
            .keys()
            .filter(|key| self.tracks.contains_key(*key))
            .map(|key| (key.as_str(), self.ambient_weight(key, biome, situations)))
            .collect();
        if choices.is_empty() {
            return None;
        }
        if let Some(last) = last {
            if choices.len() > 1 {
                choices.retain(|(key, _)| *key != last);
            }
        }
        let total: u32 = choices.iter().map(|(_, weight)| *weight).sum();
        if total == 0 {
            return choices.first().map(|(key, _)| *key);
        }
        let roll = derive(
            seed,
            DOMAIN_MUSIC,
            &[
                hash_key(biome.unwrap_or("")),
                situations_hash(situations),
                pick,
            ],
        ) % u64::from(total);
        let mut walk = 0u64;
        for (key, weight) in &choices {
            walk += u64::from(*weight);
            if roll < walk {
                return Some(*key);
            }
        }
        choices.last().map(|(key, _)| *key)
    }

    /// The music for `situations`: exclusive when a dedicated one holds,
    /// otherwise a weighted ambient pick, otherwise the old one-track modes.
    pub fn music_for(
        &self,
        situations: &[&str],
        biome: Option<&str>,
        last: Option<&str>,
        seed: u64,
        pick: u64,
    ) -> Option<&str> {
        if let Some(track) = self.dedicated_track(situations) {
            return track;
        }
        if !self.ambient.tracks.is_empty() {
            return self.pick_ambient(biome, situations, last, seed, pick);
        }
        self.first_track(situations)
    }

    /// The cue for standing in `place`, if its flag is not yet in `heard`.
    pub fn cue_for_place(&self, place: &str, heard: &BTreeSet<String>) -> Option<&ArrivalCue> {
        self.cues
            .values()
            .find(|cue| cue.place == place && !heard.contains(&cue.flag))
    }
}

fn hash_key(key: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = mix(hash);
    }
    hash
}

fn situations_hash(situations: &[&str]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325;
    for name in situations {
        hash ^= hash_key(name);
        hash = mix(hash);
    }
    hash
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
    Weight { name: String, weight: u32 },
    Cue { cue: String, why: String },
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
            AudioError::Weight { name, weight } => {
                write!(f, "{name} {weight} must be 1 or more")
            }
            AudioError::Cue { cue, why } => write!(f, "cue {cue:?}: {why}"),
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
    #[serde(default)]
    ambient: AmbientPool,
    #[serde(default)]
    cues: BTreeMap<String, ArrivalCue>,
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
    for (name, weight) in [
        ("in_region_weight", raw.ambient.in_region_weight),
        ("out_of_region_weight", raw.ambient.out_of_region_weight),
        ("in_situation_weight", raw.ambient.in_situation_weight),
    ] {
        if weight == 0 {
            return Err(AudioError::Weight {
                name: name.to_string(),
                weight,
            });
        }
    }
    for key in raw.ambient.tracks.keys() {
        if !raw.tracks.contains_key(key) {
            return Err(AudioError::UnknownTrack {
                mode: "ambient".to_string(),
                track: key.clone(),
            });
        }
    }
    for (key, cue) in &raw.cues {
        if cue.place.trim().is_empty() || cue.flag.trim().is_empty() {
            return Err(AudioError::Cue {
                cue: key.clone(),
                why: "place and flag must be named".to_string(),
            });
        }
        if !raw.tracks.contains_key(&cue.track) {
            return Err(AudioError::UnknownTrack {
                mode: key.clone(),
                track: cue.track.clone(),
            });
        }
    }
    Ok(AudioConfig {
        format: raw.format,
        crossfade_secs: raw.crossfade_secs,
        settle_secs: raw.settle_secs,
        tracks: raw.tracks,
        modes: raw.modes,
        ambient: raw.ambient,
        cues: raw.cues,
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
    let known = |name: &str| {
        MUSIC_SITUATIONS.contains(&name) || table.biomes.iter().any(|biome| biome.key == name)
    };
    let mut problems: Vec<String> = config
        .modes
        .keys()
        .filter(|name| !known(name))
        .map(|name| format!("modes names {name:?}, which is no situation and no biome"))
        .collect();
    for (key, tag) in &config.ambient.tracks {
        for name in &tag.situations {
            if !known(name) {
                problems.push(format!(
                    "ambient {key:?} names {name:?}, which is no situation and no biome"
                ));
            }
        }
        for biome in &tag.biomes {
            if !table.biomes.iter().any(|entry| entry.key == *biome) {
                problems.push(format!(
                    "ambient {key:?} names biome {biome:?}, which is no biome"
                ));
            }
        }
    }
    problems
}

/// Cue places that the world does not have.
pub fn audio_world_problems(config: &AudioConfig, places: &BTreeSet<String>) -> Vec<String> {
    let mut problems = Vec::new();
    for (key, cue) in &config.cues {
        if !places.contains(&cue.place) {
            problems.push(format!(
                "cue {key:?} names place {:?}, which the world does not have",
                cue.place
            ));
        }
    }
    problems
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

    fn audio() -> AudioConfig {
        parse_audio(FILE).unwrap()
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
        assert_eq!(audio.crossfade_secs, 6.5);
        let theme = audio.track("main_theme").unwrap();
        assert_eq!(theme.path, "audio/music/main_theme.ogg");
        assert_eq!(theme.bus, AudioBus::Music);
        assert!(theme.looping);
        assert_eq!(theme.gain, 1.0);
        assert_eq!(audio.track_for_mode("Title"), Some("main_theme"));
        let triumph = audio.track("aphlian_triumph").unwrap();
        assert!(!triumph.looping);
        assert_eq!(audio.ambient.in_region_weight, 4);
        assert_eq!(audio.ambient.out_of_region_weight, 1);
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

    #[test]
    fn ambient_songs_are_eligible_everywhere_and_heavier_in_their_region() {
        let audio = audio();
        let road = ["Strategic"];
        let wood = "heart_of_the_wood";
        assert_eq!(
            audio.ambient_weight(wood, Some("aphlora_lowlands"), &road),
            4
        );
        assert_eq!(
            audio.ambient_weight(wood, Some("maphlia_piedmont"), &road),
            1
        );
        for key in audio.ambient.tracks.keys() {
            assert!(
                audio.ambient_weight(key, Some("maphlia_piedmont"), &road) >= 1,
                "{key} must stay eligible outside its biome"
            );
        }

        let mut in_aphlora = 0;
        let mut out_of_aphlora = 0;
        let mut seen_away = BTreeSet::new();
        for seed in 0..400 {
            let here = audio
                .pick_ambient(Some("aphlora_lowlands"), &road, None, seed, 0)
                .unwrap();
            if here == wood {
                in_aphlora += 1;
            }
            let away = audio
                .pick_ambient(Some("maphlia_piedmont"), &road, None, seed, 0)
                .unwrap();
            if away == wood {
                out_of_aphlora += 1;
            }
            seen_away.insert(away.to_string());
        }
        assert!(
            in_aphlora > out_of_aphlora * 2,
            "in the Aphlora lowlands {in_aphlora}, elsewhere {out_of_aphlora}"
        );
        assert_eq!(
            seen_away.len(),
            audio.ambient.tracks.len(),
            "every ambient song should turn up outside the lowlands: {seen_away:?}"
        );
        assert_eq!(
            audio.pick_ambient(Some("aphlora_lowlands"), &road, None, 7, 0),
            audio.pick_ambient(Some("aphlora_lowlands"), &road, None, 7, 0)
        );
        let first = audio
            .pick_ambient(Some("maphlia_piedmont"), &road, None, 11, 0)
            .unwrap();
        let next = audio
            .pick_ambient(Some("maphlia_piedmont"), &road, Some(first), 11, 1)
            .unwrap();
        assert_ne!(first, next, "the same song should not follow itself");
    }

    #[test]
    fn the_first_visit_to_penhyla_asks_for_aphlian_triumph() {
        let audio = audio();
        let mut heard = BTreeSet::new();
        let cue = audio.cue_for_place("penhyla", &heard).unwrap();
        assert_eq!(cue.track, "aphlian_triumph");
        assert_eq!(cue.flag, "heard-aphlian-triumph");
        heard.insert(cue.flag.clone());
        assert!(audio.cue_for_place("penhyla", &heard).is_none());
        assert!(audio
            .cue_for_place("sthepenhall", &BTreeSet::new())
            .is_none());
        assert_eq!(
            audio.music_for(&["Title"], None, None, 1, 0),
            Some("main_theme")
        );
        assert_eq!(audio.music_for(&["Place"], None, None, 1, 0), None);
        assert_eq!(
            audio.music_for(&["Fight", "Strategic"], None, None, 1, 0),
            Some("darkest_sun")
        );
    }
}
