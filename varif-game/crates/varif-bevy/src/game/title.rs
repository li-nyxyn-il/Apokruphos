//! The title screen: the name of the game and tonight's Akstada.

use bevy::prelude::*;
use bevy::text::TextBounds;

use super::mode::Mode;
use super::world_res::GameWorld;

/// The widest a line of the title screen may run: a phone held upright
/// shows about 360 logical pixels.
const SCREEN_WIDTH: f32 = 340.0;

/// A camera, and the title screen while in [`Mode::Title`].
pub struct TitlePlugin;

impl Plugin for TitlePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_camera).add_systems(
            OnEnter(Mode::Title),
            show_title.run_if(resource_exists::<GameWorld>),
        );
    }
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn(Camera2d);
}

fn show_title(mut commands: Commands, game: Res<GameWorld>) {
    let majors: Vec<&str> = game.0.sky.majors().iter().map(|a| a.name()).collect();
    let minors: Vec<&str> = game.0.sky.minors().iter().map(|m| m.name()).collect();
    info!("Tonight the Akstada are {}.", majors.join(", "));
    info!("Among the lesser stars: {}.", minors.join(", "));

    commands.spawn((
        Text2d::new("Varif"),
        TextFont::from_font_size(64.0),
        TextColor(Color::srgb(0.85, 0.88, 0.95)),
        Transform::from_xyz(0.0, 80.0, 0.0),
        DespawnOnExit(Mode::Title),
    ));
    commands.spawn((
        Text2d::new(format!("Akstada: {}", majors.join(", "))),
        TextFont::from_font_size(22.0),
        // Wraps to fit a phone held upright.
        TextLayout::justify(Justify::Center),
        TextBounds {
            width: Some(SCREEN_WIDTH),
            height: None,
        },
        TextColor(Color::srgb(0.65, 0.7, 0.85)),
        Transform::from_xyz(0.0, 0.0, 0.0),
        DespawnOnExit(Mode::Title),
    ));
}
