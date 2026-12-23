//! The player's settings, kept between sessions in `settings.ron`.
//!
//! - **How wide the first-person view is.** The HUD's "Narrower view" and
//!   "Wider view" buttons change it while the 3D view is in first person, and
//!   [`crate::render::view3d::talk`] reads it. Third person has no setting: it
//!   is locked at 60° (Pixel Vista spec, D18).
//! - **How much of the 3D view is drawn** ([`Graphics`]), for slower machines
//!   (Casimir, 22 Dec 2026). The settings page
//!   ([`crate::render::settings_page`]) changes it, and the 3D view follows at
//!   once. The defaults draw everything.
//!
//! The file is written each time a setting changes and read once as the
//! game starts. A missing file means the defaults, and so does one that
//! cannot be read, with a warning in the log. The web build has no files,
//! and no 3D view yet, so nothing is kept there.

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::game::travel::{perform_actions, HudAction, HudNote};
use crate::game::GameSet;
use crate::render::view3d::far::FAR_LEVELS;
use crate::render::view3d::stream::VIEW_RADIUS;

/// How wide the first-person view may be, in degrees across the shown
/// canvas (Casimir, 21 Dec 2026).
pub const FIRST_PERSON_FOV: RangeInclusive<u32> = 70..=90;

/// How wide it starts (Casimir, 21 Dec 2026).
pub const FIRST_PERSON_FOV_START: u32 = 75;

/// How much one press of a HUD button changes it, in degrees. PLACEHOLDER.
pub const FIRST_PERSON_FOV_STEP: u32 = 5;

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
    pub shadows: Shadows,
}

impl Default for Graphics {
    fn default() -> Self {
        Graphics {
            far_levels: FAR_LEVELS,
            near_radius: VIEW_RADIUS,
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
            ..self
        }
    }
}

/// One choice on the settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphicsChoice {
    FarLevels(u32),
    NearRadius(i32),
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
            GraphicsChoice::Shadows(shadows) => Graphics {
                shadows,
                ..graphics
            },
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
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            first_person_fov: FIRST_PERSON_FOV_START,
            graphics: Graphics::default(),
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

    /// How much of the 3D view is drawn.
    pub fn graphics(&self) -> Graphics {
        self.graphics
    }

    /// Takes one choice of the settings page, held to what can be drawn.
    pub fn choose(&mut self, choice: GraphicsChoice) {
        self.graphics = choice.applied(self.graphics);
    }

    /// The settings in a file's text, each held to its range.
    pub fn from_ron(text: &str) -> Result<Settings, String> {
        let read: Settings = ron::from_str(text).map_err(|error| error.to_string())?;
        let mut settings = read;
        settings.set_first_person_fov(read.first_person_fov);
        settings.graphics = read.graphics.held();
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

/// Whether settings can be kept: not on the web, which has no files.
const KEPT: bool = cfg!(not(target_arch = "wasm32"));

/// Takes up the kept settings, or leaves the defaults.
fn read_settings(path: Res<SettingsPath>, mut settings: ResMut<Settings>) {
    if !KEPT || !path.0.exists() {
        return;
    }
    let read = std::fs::read_to_string(&path.0)
        .map_err(|error| error.to_string())
        .and_then(|text| Settings::from_ron(&text));
    match read {
        Ok(read) => *settings = read,
        Err(error) => warn!("Could not read {}: {error}", path.0.display()),
    }
}

/// Writes `settings` to `path`.
fn keep(settings: &Settings, path: &Path) -> Result<(), String> {
    std::fs::write(path, settings.to_ron()?).map_err(|error| error.to_string())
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
            HudAction::Choose(choice) => next.choose(*choice),
            _ => {}
        }
    }
    if !settings.set_if_neq(next) || !KEPT {
        return;
    }
    if let Err(error) = keep(&next, &path.0) {
        let shown = path.0.display();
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
            shadows: Shadows::Off,
        };
        for (text, wanted) in [
            ("(far_levels: 0, near_radius: -4, shadows: Off)", low),
            ("(far_levels: 99, near_radius: 99)", full),
        ] {
            assert_eq!(read(&format!("(graphics: {text})")), Ok(wanted), "{text}");
        }
        let mut settings = Settings::default();
        settings.choose(GraphicsChoice::FarLevels(4));
        settings.choose(GraphicsChoice::NearRadius(0));
        settings.choose(GraphicsChoice::Shadows(Shadows::Near));
        let chosen = Graphics {
            far_levels: 4,
            near_radius: 1,
            shadows: Shadows::Near,
        };
        assert_eq!(settings.graphics(), chosen);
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
