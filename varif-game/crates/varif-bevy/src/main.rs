//! A Bevy front end for the world model.
//!
//! Run it from the workspace folder with `cargo bevy`, or pass a data file:
//! `cargo bevy -- data/world`.
//!
//! Add `--edit` to open the NPC editor instead of the game:
//! `cargo bevy -- --edit [data file]`.

use bevy::prelude::*;
use bevy_egui::EguiPlugin;
use std::{env, path::Path, process};
use varif_bevy::{editor, load_game_world, InsertWorld, VarifGamePlugins, DEFAULT_DATA};

fn main() {
    let mut edit = false;
    let mut path = None;
    for argument in env::args().skip(1) {
        if argument == "--edit" {
            edit = true;
        } else if path.is_none() {
            path = Some(argument);
        }
    }
    let path = path.unwrap_or_else(|| DEFAULT_DATA.to_string());

    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: if edit { "Varif editor" } else { "Varif" }.into(),
                    ..default()
                }),
                ..default()
            })
            // The workspace's own `assets/` folder, wherever the binary is run from.
            .set(AssetPlugin {
                file_path: concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets").into(),
                ..default()
            }),
    )
    .insert_resource(ClearColor(Color::srgb(0.02, 0.02, 0.06)));
    if edit {
        // The editor loads the data itself, so a broken people file does
        // not stop it from opening.
        let (state, context) = editor::EditorState::load(Path::new(&path)).unwrap_or_else(fail);
        app.insert_resource(state)
            .insert_resource(context)
            .add_plugins(EguiPlugin::default())
            .add_plugins(editor::EditorPlugin);
    } else {
        let world = load_game_world(&path).unwrap_or_else(fail);
        app.add_plugins(VarifGamePlugins).insert_world(world);
    }
    app.run();
}

/// Says why the data could not be opened, and exits.
fn fail<T>(message: String) -> T {
    eprintln!("{message}");
    process::exit(1);
}
