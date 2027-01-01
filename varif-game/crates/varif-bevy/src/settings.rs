//! The player's settings, kept between sessions in `settings.ron`.
//!
//! - **How wide the first-person view is.** The HUD's "Narrower view" and
//!   "Wider view" buttons change it while the 3D view is in first person, and
//!   [`crate::render::view3d::talk`] reads it. Third person has no setting: it
//!   is locked at 60° (Pixel Vista spec, D18).
//! - **How fast the party goes when it hurries**, with Shift or walking its way
//!   by itself, on the HUD's "Slower" and "Faster" buttons.
//! - **Whether fights go in real time** or by rounds, on the settings page.
//! - **How much of the 3D view is drawn** ([`Graphics`]), for slower machines
//!   (Casimir, 22 Dec 2026). The settings page
//!   ([`crate::render::settings_page`]) changes it, and the 3D view follows at
//!   once. The defaults draw everything.
//! - **How loud each bus is** ([`AudioSettings`]). The same page changes it,
//!   and playing sinks follow at once.
//!
//! The file is written each time a setting changes and read once as the
//! game starts. A missing file means the defaults, and so does one that
//! cannot be read, with a warning in the log. The web build keeps it in the
//! browser instead ([`crate::storage`]).

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::game::travel::{perform_actions, HudAction, HudNote};
use crate::game::GameSet;
use crate::render::view3d::far::FAR_LEVELS;
use crate::render::view3d::meadow::GRASS_REACH;
use crate::render::view3d::stream::VIEW_RADIUS;
use crate::render::view3d::woods::WOODS_REACH;
use crate::storage;

/// How wide the first-person view may be, in degrees across the shown
/// canvas (Casimir, 21 Dec 2026).
pub const FIRST_PERSON_FOV: RangeInclusive<u32> = 70..=90;

/// How wide it starts (Casimir, 21 Dec 2026).
pub const FIRST_PERSON_FOV_START: u32 = 75;

/// How much one press of a HUD button changes it, in degrees. PLACEHOLDER.
pub const FIRST_PERSON_FOV_STEP: u32 = 5;

/// How many times as fast as walking the party may go: with Shift, and when it
/// walks its way by itself ([`crate::game::auto_walk`]) (Casimir, 30 Dec 2026:
/// anything up to ten times).
pub const WALK_PACE: RangeInclusive<u32> = 1..=10;

/// How fast that starts: what Shift was before it could be set.
pub const WALK_PACE_START: u32 = 2;

/// How much one press of a volume button changes a bus, 0 to 100.
pub const AUDIO_STEP: u8 = 5;

/// The loudest a bus may be set.
pub const AUDIO_MAX: u8 = 100;

/// The shadows of the sun, the moon and the fires.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shadows {
    Off,
    /// Only near the party, and coarser.
    Near,
    #[default]
    Full,
}

/// How much of the 3D view is drawn: each costs triangles, which is what a
/// slow graphics chip runs out of on a canvas this small.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Graphics {
    /// The render distance, as levels of the far terrain: each reaches twice
    /// as far as the one before ([`crate::render::view3d::far`]).
    pub far_levels: u32,
    /// Chunks of near terrain, with its plants, round the party's own.
    pub near_radius: i32,
    /// How far trees are drawn past the near terrain, in tiles of 256 m
    /// ([`crate::render::view3d::woods`]); 0 draws none there.
    pub far_trees: i32,
    /// How far off grass stands blade by blade, in metres
    /// ([`crate::render::view3d::meadow`]); 0 draws none.
    pub grass: i32,
    pub shadows: Shadows,
}

impl Default for Graphics {
    fn default() -> Self {
        Graphics {
            far_levels: FAR_LEVELS,
            near_radius: VIEW_RADIUS,
            far_trees: WOODS_REACH,
            grass: GRASS_REACH,
            shadows: Shadows::Full,
        }
    }
}

impl Graphics {
    /// These, each held to what the view can draw.
    fn held(self) -> Graphics {
        Graphics {
            far_levels: self.far_levels.clamp(1, FAR_LEVELS),
            near_radius: self.near_radius.clamp(1, VIEW_RADIUS),
            far_trees: self.far_trees.clamp(0, WOODS_REACH),
            grass: self.grass.clamp(0, GRASS_REACH),
            ..self
        }
    }
}

/// One choice on the settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphicsChoice {
    FarLevels(u32),
    NearRadius(i32),
    FarTrees(i32),
    Grass(i32),
    Shadows(Shadows),
}

impl GraphicsChoice {
    /// `graphics` with this chosen.
    pub fn applied(self, graphics: Graphics) -> Graphics {
        match self {
            GraphicsChoice::FarLevels(far_levels) => Graphics {
                far_levels,
                ..graphics
            },
            GraphicsChoice::NearRadius(near_radius) => Graphics {
                near_radius,
                ..graphics
            },
            GraphicsChoice::FarTrees(far_trees) => Graphics {
                far_trees,
                ..graphics
            },
            GraphicsChoice::Grass(grass) => Graphics { grass, ..graphics },
            GraphicsChoice::Shadows(shadows) => Graphics {
                shadows,
                ..graphics
            },
        }
        .held()
    }
}

/// How loud each bus is, each 0 to 100. Missing from an older `settings.ron`,
/// the defaults stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub master: u8,
    pub music: u8,
    pub ambience: u8,
    pub sfx: u8,
    pub muted: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        AudioSettings {
            master: 80,
            music: 70,
            ambience: 80,
            sfx: 85,
            muted: false,
        }
    }
}

impl AudioSettings {
    /// These, each slider held to `0..=100`.
    pub fn held(self) -> AudioSettings {
        AudioSettings {
            master: self.master.min(AUDIO_MAX),
            music: self.music.min(AUDIO_MAX),
            ambience: self.ambience.min(AUDIO_MAX),
            sfx: self.sfx.min(AUDIO_MAX),
            muted: self.muted,
        }
    }
}

/// One audio choice on the settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioChoice {
    MasterDown,
    MasterUp,
    MusicDown,
    MusicUp,
    AmbienceDown,
    AmbienceUp,
    SfxDown,
    SfxUp,
    Mute(bool),
}

impl AudioChoice {
    /// `audio` with this chosen, held to `0..=100`.
    pub fn applied(self, audio: AudioSettings) -> AudioSettings {
        let step = |level: u8, up: bool| {
            if up {
                level.saturating_add(AUDIO_STEP).min(AUDIO_MAX)
            } else {
                level.saturating_sub(AUDIO_STEP)
            }
        };
        match self {
            AudioChoice::MasterDown => AudioSettings {
                master: step(audio.master, false),
                ..audio
            },
            AudioChoice::MasterUp => AudioSettings {
                master: step(audio.master, true),
                ..audio
            },
            AudioChoice::MusicDown => AudioSettings {
                music: step(audio.music, false),
                ..audio
            },
            AudioChoice::MusicUp => AudioSettings {
                music: step(audio.music, true),
                ..audio
            },
            AudioChoice::AmbienceDown => AudioSettings {
                ambience: step(audio.ambience, false),
                ..audio
            },
            AudioChoice::AmbienceUp => AudioSettings {
                ambience: step(audio.ambience, true),
                ..audio
            },
            AudioChoice::SfxDown => AudioSettings {
                sfx: step(audio.sfx, false),
                ..audio
            },
            AudioChoice::SfxUp => AudioSettings {
                sfx: step(audio.sfx, true),
                ..audio
            },
            AudioChoice::Mute(muted) => AudioSettings { muted, ..audio },
        }
        .held()
    }
}

/// What the player has set.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Always in [`FIRST_PERSON_FOV`]: set it with
    /// [`Settings::set_first_person_fov`].
    first_person_fov: u32,
    graphics: Graphics,
    audio: AudioSettings,
    /// Always in [`WALK_PACE`]: set it with [`Settings::set_walk_pace`].
    walk_pace: u32,
    /// Whether fights on the ground go in real time, and not by rounds.
    fights_live: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            first_person_fov: FIRST_PERSON_FOV_START,
            graphics: Graphics::default(),
            audio: AudioSettings::default(),
            walk_pace: WALK_PACE_START,
            fights_live: true,
        }
    }
}

impl Settings {
    /// The first-person view's width, in degrees.
    pub fn first_person_fov(&self) -> u32 {
        self.first_person_fov
    }

    /// Sets the first-person view's width, held to [`FIRST_PERSON_FOV`].
    pub fn set_first_person_fov(&mut self, degrees: u32) {
        self.first_person_fov = degrees.clamp(*FIRST_PERSON_FOV.start(), *FIRST_PERSON_FOV.end());
    }

    /// How many times as fast as walking the party goes when it hurries.
    pub fn walk_pace(&self) -> u32 {
        self.walk_pace
    }

    /// Sets that, held to [`WALK_PACE`].
    pub fn set_walk_pace(&mut self, times: u32) {
        self.walk_pace = times.clamp(*WALK_PACE.start(), *WALK_PACE.end());
    }

    /// Whether fights on the ground go in real time (Casimir, 30 Dec 2026),
    /// and not by rounds of six seconds as they did.
    pub fn fights_live(&self) -> bool {
        self.fights_live
    }

    pub fn set_fights_live(&mut self, live: bool) {
        self.fights_live = live;
    }

    /// How much of the 3D view is drawn.
    pub fn graphics(&self) -> Graphics {
        self.graphics
    }

    /// Takes one choice of the settings page, held to what can be drawn.
    pub fn choose(&mut self, choice: GraphicsChoice) {
        self.graphics = choice.applied(self.graphics);
    }

    /// How loud each bus is.
    pub fn audio(&self) -> AudioSettings {
        self.audio
    }

    /// Takes one audio choice of the settings page, held to `0..=100`.
    pub fn choose_audio(&mut self, choice: AudioChoice) {
        self.audio = choice.applied(self.audio);
    }

    /// The settings in a file's text, each held to its range.
    pub fn from_ron(text: &str) -> Result<Settings, String> {
        let read: Settings = ron::from_str(text).map_err(|error| error.to_string())?;
        let mut settings = read;
        settings.set_first_person_fov(read.first_person_fov);
        settings.set_walk_pace(read.walk_pace);
        settings.graphics = read.graphics.held();
        settings.audio = read.audio.held();
        Ok(settings)
    }

    /// The text of a settings file.
    pub fn to_ron(&self) -> Result<String, String> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|error| error.to_string())
    }
}

/// Where the settings are kept: `settings.ron` in the folder the game runs
/// in, beside `save.ron`.
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct SettingsPath(pub PathBuf);

impl Default for SettingsPath {
    fn default() -> Self {
        SettingsPath(PathBuf::from("settings.ron"))
    }
}

/// Reads the settings as the game starts, and keeps what the player changes.
pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Settings>()
            .init_resource::<SettingsPath>()
            .init_resource::<HudNote>()
            .add_message::<HudAction>()
            .add_systems(PreStartup, read_settings)
            .add_systems(
                Update,
                change_settings
                    .in_set(GameSet::Input)
                    .after(perform_actions),
            );
    }
}

/// Takes up the kept settings, or leaves the defaults.
fn read_settings(path: Res<SettingsPath>, mut settings: ResMut<Settings>) {
    if !storage::exists(&path.0) {
        return;
    }
    match storage::read(&path.0).and_then(|text| Settings::from_ron(&text)) {
        Ok(read) => *settings = read,
        Err(error) => warn!("Could not read {}: {error}", path.0.display()),
    }
}

/// Writes `settings` to `path`.
fn keep(settings: &Settings, path: &Path) -> Result<(), String> {
    storage::write(path, &settings.to_ron()?)
}

/// Changes the settings as the HUD and the settings page say, and keeps them. A change
/// that could not be kept still holds until the game is closed.
fn change_settings(
    mut actions: MessageReader<HudAction>,
    path: Res<SettingsPath>,
    mut settings: ResMut<Settings>,
    mut note: ResMut<HudNote>,
) {
    let mut next = *settings;
    for action in actions.read() {
        let fov = next.first_person_fov();
        match action {
            HudAction::NarrowView => next.set_first_person_fov(fov - FIRST_PERSON_FOV_STEP),
            HudAction::WidenView => next.set_first_person_fov(fov + FIRST_PERSON_FOV_STEP),
            HudAction::SlowerWalk => next.set_walk_pace(next.walk_pace() - 1),
            HudAction::FasterWalk => next.set_walk_pace(next.walk_pace() + 1),
            HudAction::Choose(choice) => next.choose(*choice),
            HudAction::Audio(choice) => next.choose_audio(*choice),
            HudAction::FightsLive(live) => next.set_fights_live(*live),
            _ => {}
        }
    }
    if !settings.set_if_neq(next) {
        return;
    }
    if let Err(error) = keep(&next, &path.0) {
        let shown = storage::name(&path.0);
        note.0 = Some(format!("Could not keep the settings in {shown}: {error}."));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game's settings alone, kept in `path`.
    fn settings_app(path: &Path) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, SettingsPlugin))
            .insert_resource(SettingsPath(path.to_path_buf()));
        app.update();
        app
    }

    /// A file of this test's own, not there yet.
    fn fresh_file(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("varif-{name}-{}.ron", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    fn fov(app: &App) -> u32 {
        app.world().resource::<Settings>().first_person_fov()
    }

    fn press(app: &mut App, action: HudAction) {
        app.world_mut().write_message(action);
        app.update();
    }

    #[test]
    fn the_first_person_view_is_held_between_70_and_90_degrees() {
        let mut settings = Settings::default();
        assert_eq!(settings.first_person_fov(), 75);
        for (asked, given) in [(0, 70), (69, 70), (70, 70), (82, 82), (90, 90), (400, 90)] {
            settings.set_first_person_fov(asked);
            assert_eq!(settings.first_person_fov(), given, "asked for {asked}");
        }
        // A file edited by hand is held to the range too, and one with
        // nothing in it has the defaults.
        let read = |text| Settings::from_ron(text).map(|s| s.first_person_fov());
        assert_eq!(read("(first_person_fov: 179)"), Ok(90));
        assert_eq!(read("(first_person_fov: 5)"), Ok(70));
        assert_eq!(read("()"), Ok(75));
        assert!(read("(first_person_fov: -80)").is_err());
        assert!(read("nonsense").is_err());
    }

    /// How fast the party hurries starts at what Shift was, goes up to ten
    /// times a walk and no further, and is kept.
    #[test]
    fn the_walk_is_held_between_one_and_ten_times_and_kept() {
        let path = fresh_file("pace");
        let mut app = settings_app(&path);
        let pace = |app: &App| app.world().resource::<Settings>().walk_pace();
        assert_eq!(pace(&app), 2);
        for _ in 0..12 {
            press(&mut app, HudAction::FasterWalk);
        }
        assert_eq!(pace(&app), 10);
        press(&mut app, HudAction::SlowerWalk);
        assert_eq!(pace(&settings_app(&path)), 9);
        for _ in 0..12 {
            press(&mut app, HudAction::SlowerWalk);
        }
        assert_eq!(pace(&app), 1);
        let read = |text| Settings::from_ron(text).map(|s| s.walk_pace());
        assert_eq!(read("(walk_pace: 60)"), Ok(10));
        assert_eq!(read("()"), Ok(2));
        let _ = std::fs::remove_file(path);
    }

    /// The graphics start with everything drawn, which a file from before
    /// they were there leaves alone, and are held to what can be drawn.
    #[test]
    fn the_graphics_are_held_to_what_the_view_draws() {
        let full = Graphics::default();
        let read = |text: &str| Settings::from_ron(text).map(|s| s.graphics());
        assert_eq!(read("(first_person_fov: 80)"), Ok(full));
        let low = Graphics {
            far_levels: 1,
            near_radius: 1,
            far_trees: 0,
            grass: 0,
            shadows: Shadows::Off,
        };
        for (text, wanted) in [
            (
                "(far_levels: 0, near_radius: -4, far_trees: -1, grass: -1, shadows: Off)",
                low,
            ),
            (
                "(far_levels: 99, near_radius: 99, far_trees: 99, grass: 99)",
                full,
            ),
        ] {
            assert_eq!(read(&format!("(graphics: {text})")), Ok(wanted), "{text}");
        }
        let mut settings = Settings::default();
        settings.choose(GraphicsChoice::FarLevels(4));
        settings.choose(GraphicsChoice::NearRadius(0));
        settings.choose(GraphicsChoice::FarTrees(4));
        settings.choose(GraphicsChoice::Grass(20));
        settings.choose(GraphicsChoice::Shadows(Shadows::Near));
        let chosen = Graphics {
            far_levels: 4,
            near_radius: 1,
            far_trees: 4,
            grass: 20,
            shadows: Shadows::Near,
        };
        assert_eq!(settings.graphics(), chosen);
        let kept = Settings::from_ron(&settings.to_ron().unwrap());
        assert_eq!(kept, Ok(settings));
    }

    /// Older files have no audio block, so the defaults stand. Levels over
    /// 100 are held, and a round trip keeps what was set.
    #[test]
    fn audio_settings_are_held_and_round_trip() {
        let defaults = AudioSettings::default();
        assert_eq!(defaults.master, 80);
        assert_eq!(defaults.music, 70);
        assert_eq!(defaults.ambience, 80);
        assert_eq!(defaults.sfx, 85);
        assert!(!defaults.muted);

        let read = |text: &str| Settings::from_ron(text).map(|s| s.audio());
        assert_eq!(read("(first_person_fov: 80)"), Ok(defaults));
        assert_eq!(
            read("(audio: (master: 200, music: 0, ambience: 101, sfx: 85, muted: true))"),
            Ok(AudioSettings {
                master: 100,
                music: 0,
                ambience: 100,
                sfx: 85,
                muted: true,
            })
        );

        let mut settings = Settings::default();
        settings.choose_audio(AudioChoice::MusicDown);
        settings.choose_audio(AudioChoice::Mute(true));
        assert_eq!(settings.audio().music, 65);
        assert!(settings.audio().muted);
        let kept = Settings::from_ron(&settings.to_ron().unwrap());
        assert_eq!(kept, Ok(settings));
    }

    #[test]
    fn the_buttons_set_the_view_and_the_next_session_keeps_it() {
        let path = fresh_file("settings-kept");
        let mut app = settings_app(&path);
        assert_eq!(fov(&app), 75);
        app.update();
        assert!(!path.exists(), "nothing changed, so nothing is written");
        for wanted in [80, 85, 90, 90] {
            press(&mut app, HudAction::WidenView);
            assert_eq!(fov(&app), wanted);
        }
        press(&mut app, HudAction::NarrowView);
        assert_eq!(fov(&app), 85);
        assert_eq!(fov(&settings_app(&path)), 85, "the next session");
        for _ in 0..5 {
            press(&mut app, HudAction::NarrowView);
        }
        assert_eq!(fov(&app), 70);
        assert_eq!(fov(&settings_app(&path)), 70);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_broken_file_gives_the_defaults_and_a_folder_that_is_not_there_is_said() {
        let path = fresh_file("settings-broken");
        std::fs::write(&path, "(first_person_fov: wide)").unwrap();
        assert_eq!(fov(&settings_app(&path)), 75);
        std::fs::remove_file(&path).unwrap();

        let mut app = settings_app(&path.join("settings.ron"));
        press(&mut app, HudAction::WidenView);
        assert_eq!(fov(&app), 80, "it still holds for this session");
        let note = app.world().resource::<HudNote>().0.clone();
        assert!(
            note.is_some_and(|note| note.contains("settings")),
            "the player is told"
        );
    }
}
