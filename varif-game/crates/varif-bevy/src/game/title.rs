//! The title screen: the name of the game and tonight's Akstada.

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;
use bevy::text::TextBounds;

use super::mode::{wanted_mode, Mode};
use super::world_res::GameWorld;
use super::GameSet;
use crate::input::PointerGesture;
use crate::render::camera::SCREEN_LAYER;

/// The widest a line of the title screen may run: a phone held upright
/// shows about 360 logical pixels.
const SCREEN_WIDTH: f32 = 340.0;

/// The title screen while in [`Mode::Title`], drawn by the screen camera
/// of [`crate::render::camera`].
pub struct TitlePlugin;

impl Plugin for TitlePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PointerGesture>()
            .add_systems(
                OnEnter(Mode::Title),
                show_title.run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                leave_title
                    .in_set(GameSet::Input)
                    .after(crate::input::read_pointer)
                    .run_if(in_state(Mode::Title))
                    .run_if(resource_exists::<GameWorld>),
            );
    }
}

/// A tap, a click, Enter or Space leaves the title for the mode the core
/// calls for, avoiding a one-frame flash of the wrong view.
fn leave_title(
    game: Res<GameWorld>,
    mut gestures: MessageReader<PointerGesture>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut next: ResMut<NextState<Mode>>,
) {
    let tapped = gestures
        .read()
        .any(|gesture| matches!(gesture, PointerGesture::Tap { .. }));
    let pressed = keys.is_some_and(|keys| keys.any_just_pressed([KeyCode::Enter, KeyCode::Space]));
    if tapped || pressed {
        next.set(wanted_mode(&game.0));
    }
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
        RenderLayers::layer(SCREEN_LAYER),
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
        RenderLayers::layer(SCREEN_LAYER),
        DespawnOnExit(Mode::Title),
    ));
    commands.spawn((
        Text2d::new("Tap to begin"),
        TextFont::from_font_size(22.0),
        TextColor(Color::srgb(0.93, 0.87, 0.7)),
        // Under the display check.
        Transform::from_xyz(0.0, -300.0, 0.0),
        RenderLayers::layer(SCREEN_LAYER),
        DespawnOnExit(Mode::Title),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::first_leg;
    use crate::game::{GamePlugin, InsertWorld};

    fn title_app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, GamePlugin, TitlePlugin))
            .insert_world(first_leg());
        app.update();
        app
    }

    #[test]
    fn the_title_is_drawn_by_the_screen_camera_not_into_the_canvas() {
        let mut app = title_app();
        let world = app.world_mut();
        let layers: Vec<Option<RenderLayers>> = world
            .query_filtered::<Option<&RenderLayers>, With<Text2d>>()
            .iter(world)
            .map(|layers| layers.cloned())
            .collect();
        assert_eq!(layers.len(), 3, "the name, the Akstada and the prompt");
        for layers in layers {
            assert_eq!(layers, Some(RenderLayers::layer(SCREEN_LAYER)));
        }
    }

    #[test]
    fn the_title_brings_no_camera_of_its_own() {
        let mut app = title_app();
        let world = app.world_mut();
        assert_eq!(world.query::<&Camera>().iter(world).count(), 0);
    }

    fn mode(app: &App) -> Mode {
        *app.world().resource::<State<Mode>>().get()
    }

    #[test]
    fn the_title_waits_for_the_player() {
        let mut app = title_app();
        app.update();
        app.update();
        assert_eq!(mode(&app), Mode::Title);
    }

    #[test]
    fn a_tap_leaves_the_title_for_the_mode_the_core_calls_for() {
        let mut app = title_app();
        app.world_mut().write_message(PointerGesture::Tap {
            at: Vec2::new(10.0, 10.0),
        });
        app.update();
        app.update();
        app.update();
        // The start is Sthepenhall, a place with sites.
        assert_eq!(mode(&app), Mode::Place);
    }

    #[test]
    fn enter_leaves_the_title() {
        let mut app = title_app();
        app.init_resource::<ButtonInput<KeyCode>>();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Enter);
        app.update();
        app.update();
        assert_ne!(mode(&app), Mode::Title);
    }
}
