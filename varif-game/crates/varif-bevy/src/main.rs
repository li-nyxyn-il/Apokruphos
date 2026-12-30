//! A Bevy front end for the world model.
//!
//! Run it from the workspace folder with `cargo bevy`, or pass a data file:
//! `cargo bevy -- data/world`.
//!
//! Add `--edit` to open the NPC editor instead of the game:
//! `cargo bevy -- --edit [data file]`.
//!
//! Add `--view 3d` to draw the world with the 3D view instead of the 2D
//! one (Pixel Vista roadmap step 41; from step 44 it draws the near
//! terrain, and W or S walks the view along a road):
//! `cargo bevy -- --view 3d [data file]`.
//!
//! Add `--capture <folder>` to measure the 3D view: it plays fixed camera
//! paths, writes frame times, pictures and a shimmer score to the folder,
//! and closes. Use a release build for real frame times:
//! `cargo run --release -p varif-bevy -- --capture out`.
//!
//! Add `--trials <folder>` to find what a graphics card draws wrong: it runs
//! a short capture several times, each drawn another way, and closes.
//!
//! Add `--portrait <model> <folder>` to see a model made in Blender in the
//! game's own light: it keeps a picture of it by day, at golden hour and at
//! night, and closes. `cargo bevy -- --portrait item_niaviopti out`.
//!
//! The web build (`trunk build` in this crate's folder) has no editor and no
//! files: it plays the data built into the program, and keeps its saves in
//! the browser ([`varif_bevy::storage`]).

use bevy::app::PluginGroupBuilder;
use bevy::prelude::*;
use std::{env, process};
use varif_bevy::render::minimise_dx12::MinimiseDx12FixPlugin;
use varif_bevy::render::trial::Trial;
use varif_bevy::render::view2d::sprite_dx12::SpriteDx12FixPlugin;
#[cfg(not(target_arch = "wasm32"))]
use varif_bevy::render::view2d::strategic_view::GameLayout;
use varif_bevy::{InsertWorld, VarifGamePlugins, View, DEFAULT_DATA};

fn main() {
    let Arguments {
        edit,
        view,
        capture,
        trials,
        trial,
        portrait,
        path,
    } = arguments().unwrap_or_else(fail);
    if let Some(folder) = trials {
        run_the_trials(&path, &folder);
        return;
    }
    let mut app = App::new();
    app.add_plugins(default_plugins(edit, trial.unwrap_or_default()))
        // After Bevy's plugins, so this overwrites the sprite shader they embedded.
        .add_plugins(SpriteDx12FixPlugin)
        .add_plugins(MinimiseDx12FixPlugin)
        .insert_resource(ClearColor(Color::srgb(0.02, 0.02, 0.06)));
    // Desktop window / taskbar icon (Ecumenci Golden Tree). No-op on the web.
    #[cfg(not(target_arch = "wasm32"))]
    app.add_plugins(varif_bevy::window_icon::WindowIconPlugin);
    if edit {
        open_editor(&mut app, &path);
    } else if let Some(folder) = capture {
        capture_view(&mut app, &path, &folder, trial);
    } else if let Some((model, folder)) = portrait {
        take_the_portrait(&mut app, &path, &model, &folder);
    } else {
        app.add_plugins(VarifGamePlugins { view })
            .insert_world(game_world(&path));
        app.insert_resource(varif_bevy::game::save::AutosaveFiles);
        insert_map_layout(&mut app, &path);
    }
    app.run();
}

/// What the command line asked for.
struct Arguments {
    /// `--edit`: open the editor instead of the game.
    edit: bool,
    /// `--view 2d` or `--view 3d`: which view draws the world.
    view: View,
    /// `--capture <folder>`: measure the 3D view and close.
    capture: Option<String>,
    /// `--trials <folder>`: run a short capture drawn each way there is.
    trials: Option<String>,
    /// `--trial <name>`: capture the short paths, drawn this way.
    trial: Option<Trial>,
    /// `--portrait <model> <folder>`: take pictures of a model and close.
    portrait: Option<(String, String)>,
    /// The data path, or the default.
    path: String,
}

fn arguments() -> Result<Arguments, String> {
    let mut edit = false;
    let mut view = View::default();
    let mut capture = None;
    let mut trials = None;
    let mut trial = None;
    let mut portrait = None;
    let mut path = None;
    let mut args = env::args().skip(1);
    while let Some(argument) = args.next() {
        if argument == "--edit" {
            edit = true;
        } else if argument == "--view" {
            let name = args.next().unwrap_or_default();
            view = View::from_name(&name)
                .ok_or_else(|| format!("--view takes 2d or 3d, not \"{name}\"."))?;
        } else if argument == "--capture" {
            let folder = args.next().filter(|folder| !folder.starts_with("--"));
            capture = Some(folder.ok_or("--capture takes a folder to write to.")?);
        } else if argument == "--trials" {
            let folder = args.next().filter(|folder| !folder.starts_with("--"));
            trials = Some(folder.ok_or("--trials takes a folder to write to.")?);
        } else if argument == "--trial" {
            let name = args.next().unwrap_or_default();
            trial = Some(Trial::from_name(&name).ok_or(format!("There is no trial \"{name}\"."))?);
        } else if argument == "--portrait" {
            let mut next = || args.next().filter(|next| !next.starts_with("--"));
            let (Some(model), Some(folder)) = (next(), next()) else {
                return Err("--portrait takes a model and a folder to write to.".to_string());
            };
            portrait = Some((model, folder));
        } else if path.is_none() {
            path = Some(argument);
        }
    }
    Ok(Arguments {
        edit,
        view,
        capture,
        trials,
        trial,
        portrait,
        path: path.unwrap_or_else(|| DEFAULT_DATA.to_string()),
    })
}

fn default_plugins(edit: bool, trial: Trial) -> PluginGroupBuilder {
    let title = if edit {
        "Apokruphos editor"
    } else {
        "Apokruphos"
    };
    let plugins = DefaultPlugins
        .set(WindowPlugin {
            primary_window: Some(window(title)),
            ..default()
        })
        // Pixel art is sampled nearest, never smoothed.
        .set(ImagePlugin::default_nearest())
        .set(varif_bevy::render::indirect_dx12::render_plugin(trial));
    // The workspace's own `assets/` folder, wherever the binary is run from.
    // The web build is served its assets beside the page.
    #[cfg(not(target_arch = "wasm32"))]
    let plugins = plugins.set(AssetPlugin {
        file_path: concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets").into(),
        ..default()
    });
    plugins
}

#[cfg(not(target_arch = "wasm32"))]
fn window(title: &str) -> Window {
    Window {
        title: title.into(),
        ..default()
    }
}

/// On the web the game draws into the page's `<canvas id="bevy">`, sized to
/// the page, and keeps the browser from scrolling or zooming under a drag.
#[cfg(target_arch = "wasm32")]
fn window(title: &str) -> Window {
    Window {
        title: title.into(),
        canvas: Some("#bevy".into()),
        fit_canvas_to_parent: true,
        prevent_default_event_handling: true,
        ..default()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn game_world(path: &str) -> varif_core::World {
    varif_bevy::load_game_world(path).unwrap_or_else(fail)
}

/// The web has no files to read: the data is built into the program.
#[cfg(target_arch = "wasm32")]
fn game_world(_path: &str) -> varif_core::World {
    varif_bevy::load_built_in_world().unwrap_or_else(fail)
}

/// Plays and measures the 3D view, in place of the game.
#[cfg(not(target_arch = "wasm32"))]
fn capture_view(app: &mut App, path: &str, folder: &str, trial: Option<Trial>) {
    use varif_bevy::render::view3d::capture::{hold_still, CapturePlugin};
    let mut world = game_world(path);
    hold_still(&mut world);
    let capture = CapturePlugin::new(folder).and_then(|capture| match trial {
        Some(trial) => capture.on_trial(trial),
        None => Ok(capture),
    });
    app.add_plugins(VarifGamePlugins { view: View::ThreeD })
        .add_plugins(capture.unwrap_or_else(fail))
        .insert_world(world);
}

/// The web has no files to write.
#[cfg(target_arch = "wasm32")]
fn capture_view(_app: &mut App, _path: &str, _folder: &str, _trial: Option<Trial>) {
    fail::<()>("This build has no capture.".to_string());
}

/// Takes pictures of a model in the 3D view, in place of the game.
#[cfg(not(target_arch = "wasm32"))]
fn take_the_portrait(app: &mut App, path: &str, model: &str, folder: &str) {
    use varif_bevy::render::view3d::capture::{hold_still, portrait::PortraitPlugin};
    let mut world = game_world(path);
    hold_still(&mut world);
    app.add_plugins(VarifGamePlugins { view: View::ThreeD })
        .add_plugins(PortraitPlugin::new(model, folder).unwrap_or_else(fail))
        .insert_world(world);
}

/// The web has no files to write.
#[cfg(target_arch = "wasm32")]
fn take_the_portrait(_app: &mut App, _path: &str, _model: &str, _folder: &str) {
    fail::<()>("This build takes no pictures.".to_string());
}

/// Runs this program once for each trial, into a folder of its own, because
/// how the graphics card is asked cannot change while the program runs. One
/// that fails (a card without Vulkan) does not stop the rest.
#[cfg(not(target_arch = "wasm32"))]
fn run_the_trials(path: &str, folder: &str) {
    let program = env::current_exe().unwrap_or_else(|error| fail(error.to_string()));
    if let Err(error) = std::fs::create_dir_all(folder) {
        fail::<()>(format!("Could not make {folder}: {error}"));
    }
    let mut text = "# Trials\n\n".to_string();
    for (n, trial) in Trial::ALL.into_iter().enumerate() {
        let name = trial.name();
        println!("Trial {} of {}: {name}.", n + 1, Trial::ALL.len());
        let into = std::path::Path::new(folder).join(name);
        let ended = process::Command::new(&program)
            .args(["--trial", name, "--capture"])
            .arg(&into)
            .arg(path)
            .status();
        let ended = match ended {
            Ok(status) if status.success() => "finished".to_string(),
            Ok(status) => format!("failed ({status})"),
            Err(error) => format!("did not start ({error})"),
        };
        text.push_str(&format!("- {name}: {ended}\n"));
    }
    println!("{text}\nThe trials are in {folder}.");
    let file = std::path::Path::new(folder).join("trials.md");
    if let Err(error) = std::fs::write(&file, text) {
        fail::<()>(format!("Could not write {}: {error}", file.display()));
    }
}

/// The web has no programs to run.
#[cfg(target_arch = "wasm32")]
fn run_the_trials(_path: &str, _folder: &str) {
    fail::<()>("This build has no capture.".to_string());
}

/// Reads `map_layout.ron` beside the data, as the data checks do. Without
/// one the built-in layout stands.
#[cfg(not(target_arch = "wasm32"))]
fn insert_map_layout(app: &mut App, path: &str) {
    let file = std::path::Path::new(path).with_file_name("map_layout.ron");
    // `MapLayout::read` gives an empty layout for a missing file, which
    // would wipe out the built-in one, so only a file that is there counts.
    if file.exists() {
        match varif_core::layout::MapLayout::read(&file) {
            Ok(layout) => {
                app.insert_resource(GameLayout(layout));
            }
            Err(error) => warn!("Could not read {}: {error}", file.display()),
        }
    }
    // Watched, so a layout saved from the editor moves the dots while the
    // game runs.
    app.insert_resource(varif_bevy::render::view2d::strategic_view::LayoutFile::new(
        file,
    ));
}

/// The web build keeps the built-in layout.
#[cfg(target_arch = "wasm32")]
fn insert_map_layout(_app: &mut App, _path: &str) {}

/// The editor loads the data itself, so a broken people file does not stop
/// it from opening.
#[cfg(feature = "editor")]
fn open_editor(app: &mut App, path: &str) {
    use bevy_egui::EguiPlugin;
    use varif_bevy::editor;
    let (state, context) =
        editor::EditorState::load(std::path::Path::new(path)).unwrap_or_else(fail);
    app.insert_resource(state)
        .insert_resource(context)
        .add_plugins(EguiPlugin::default())
        .add_plugins(editor::EditorPlugin);
}

#[cfg(not(feature = "editor"))]
fn open_editor(_app: &mut App, _path: &str) {
    fail::<()>("This build has no editor.".to_string());
}

/// Says why the game could not start, and exits.
fn fail<T>(message: String) -> T {
    error!("{message}");
    eprintln!("{message}");
    process::exit(1);
}
